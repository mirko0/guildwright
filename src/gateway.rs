//! Keeps the bot online and the small configuration cache up to date.

use crate::discord::{App, SharedApp, deny};
use anyhow::{Context, Result};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, value::RawValue};
use std::{sync::atomic::Ordering, time::Duration};
use tokio::task::JoinSet;
use twilight_gateway::{CloseFrame, ConfigBuilder, Intents, Message, Shard, queue::InMemoryQueue};
use twilight_model::{
    gateway::{
        payload::outgoing::{UpdateVoiceState, update_presence::UpdatePresencePayload},
        presence::{ActivityType, MinimalActivity, Status},
    },
    id::{Id, marker::GuildMarker},
};

pub async fn run(app: SharedApp) -> Result<()> {
    let info = app
        .rest
        .client()
        .gateway()
        .authed()
        .await
        .context("Discord did not accept the bot token")?
        .model()
        .await?;
    let count = app.config.shard_count.unwrap_or(info.shards).max(1);
    let limit = info.session_start_limit;
    tracing::info!(
        shards = count,
        recommended = info.shards,
        sessions_left = limit.remaining,
        "starting gateway"
    );
    app.shards
        .set((0..count).map(|_| Default::default()).collect())
        .map_err(|_| anyhow::anyhow!("gateway started twice"))?;

    // The queue spaces out logins so that max_concurrency is respected.
    let queue = InMemoryQueue::new(
        limit.max_concurrency,
        limit.remaining,
        Duration::from_millis(limit.reset_after),
        limit.total,
    );
    let presence = UpdatePresencePayload::new(
        [MinimalActivity {
            kind: ActivityType::Watching,
            name: "/mcp status".into(),
            url: None,
        }
        .into()],
        false,
        None,
        Status::Online,
    )?;

    let mut tasks = JoinSet::new();
    for id in twilight_gateway::bucket(0, 1, count) {
        let mut config = ConfigBuilder::new(app.config.bot_token.clone(), Intents::GUILDS)
            .presence(presence.clone())
            .queue(queue.clone());
        if app.config.test_discord.is_some() {
            config = config.proxy_url(info.url.clone());
        }
        tasks.spawn(run_shard(
            app.clone(),
            Shard::with_config(id, config.build()),
        ));
    }
    while tasks.join_next().await.is_some() {}
    Ok(())
}

/// The outer layer of a Gateway message. The content stays unparsed until it is needed.
#[derive(Deserialize)]
struct Envelope<'a> {
    op: u8,
    t: Option<&'a str>,
    #[serde(borrow)]
    d: Option<&'a RawValue>,
}

async fn run_shard<Q: twilight_gateway::queue::Queue + Unpin>(app: SharedApp, mut shard: Shard<Q>) {
    let number = shard.id().number();
    let total = shard.id().total();
    let state = &app.shards.get().expect("set before shards start")[number as usize];
    *state.sender.lock().unwrap_or_else(|e| e.into_inner()) = Some(shard.sender());
    // Every start is a new session, because only that makes Discord send all servers. The panel
    // and the owner checks need the complete list.
    let mut closing = false;
    loop {
        let item = tokio::select! {
            () = app.gateway_stop.cancelled(), if !closing => {
                closing = true;
                shard.close(CloseFrame::NORMAL);
                continue;
            }
            item = shard.next() => item,
        };
        match item {
            Some(Ok(Message::Text(text))) => {
                if closing {
                    continue;
                }
                match serde_json::from_str::<Envelope>(&text) {
                    Ok(Envelope {
                        op: 0,
                        t: Some(event),
                        d: Some(data),
                    }) => {
                        track_servers(state, event, data);
                        match event {
                            "READY" => app.cache.clear_shard(number.into(), total.into()),
                            "RESUMED" => {}
                            _ => match app.cache.apply(event, data) {
                                Ok(Some(gone)) => bot_removed(&app, gone),
                                Ok(None) => {}
                                // Without the details: they would be other people's data.
                                Err(_) => tracing::warn!(shard = number, event, "unreadable event"),
                            },
                        }
                        if matches!(event, "READY" | "RESUMED") {
                            state.live.store(true, Ordering::Release);
                            tracing::info!(
                                shard = number,
                                resumed = event == "RESUMED",
                                "shard online"
                            );
                        }
                    }
                    Ok(_) => {}
                    Err(_) => tracing::warn!(shard = number, "unreadable gateway message"),
                }
            }
            Some(Ok(Message::Close(frame))) => {
                state.live.store(false, Ordering::Release);
                let code = frame.map(|f| f.code);
                tracing::info!(shard = number, code, "shard disconnected");
                if closing {
                    break;
                }
            }
            Some(Err(_)) => {
                if !shard.state().is_identified() {
                    state.live.store(false, Ordering::Release);
                }
                tracing::warn!(shard = number, "gateway connection problem");
            }
            // Discord closed the connection for good, for example because of a bad token.
            None => {
                state.live.store(false, Ordering::Release);
                if !closing {
                    tracing::error!(shard = number, "shard stopped and will not reconnect");
                }
                break;
            }
        }
    }
}

/// Remembers which servers the bot is in, including those whose details are still to come.
fn track_servers(state: &crate::discord::ShardState, event: &str, data: &RawValue) {
    #[derive(Deserialize)]
    struct Ready {
        guilds: Vec<Guild>,
    }
    #[derive(Deserialize)]
    struct Guild {
        id: String,
        #[serde(default)]
        unavailable: Option<bool>,
    }
    let mut servers = state.servers.lock().unwrap_or_else(|e| e.into_inner());
    match event {
        "READY" => {
            *servers = serde_json::from_str::<Ready>(data.get())
                .ok()
                .map(|r| r.guilds.iter().filter_map(|g| g.id.parse().ok()).collect());
        }
        "GUILD_CREATE" | "GUILD_DELETE" => {
            if let (Some(servers), Ok(guild)) =
                (servers.as_mut(), serde_json::from_str::<Guild>(data.get()))
                && let Ok(id) = guild.id.parse()
            {
                if event == "GUILD_CREATE" || guild.unavailable == Some(true) {
                    servers.insert(id);
                } else {
                    servers.remove(&id);
                }
            }
        }
        _ => {}
    }
}

/// Access that others had must not come back if the bot is invited again later.
fn bot_removed(app: &App, server: u64) {
    tracing::info!("the bot was removed from a server");
    if let Err(error) = app.db.clear_grants(server) {
        tracing::error!(%error, "could not remove access");
    }
}

/// Runs a request while the bot is in a voice channel, then leaves again.
pub async fn in_voice(
    app: &App,
    server: u64,
    channel: u64,
    request: impl Future<Output = Result<Value>>,
) -> Result<Value> {
    let sender = app
        .shard_for(server)
        .and_then(|s| s.sender.lock().unwrap_or_else(|e| e.into_inner()).clone());
    let Some(sender) = sender else {
        return deny("The bot is not connected to Discord right now. Try again shortly.");
    };
    let guild = Id::<GuildMarker>::new(server);
    sender.command(&UpdateVoiceState::new(
        guild,
        Some(Id::new(channel)),
        false,
        false,
    ))?;
    // Discord accepts the sound only once it has registered the bot in the channel.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let result = request.await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let _ = sender.command(&UpdateVoiceState::new(guild, None, false, false));
    result
}
