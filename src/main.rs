mod approve;
mod cache;
mod config;
mod db;
mod discord;
mod files;
mod gateway;
mod interactions;
mod interfaces;
mod mcp;
mod model;
mod oauth;
mod pages;
mod panel;
mod plan;
mod requests;
mod rest;
mod time;
mod tools;
mod transcript;
mod web;

use anyhow::{Context, Result};
use axum::{
    Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    middleware,
    routing::{any_service, get, post},
};
use discord::{App, SharedApp};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::never::NeverSessionManager,
};
use std::{sync::Arc, time::Duration};

async fn health(State(app): State<SharedApp>) -> (StatusCode, String) {
    let (online, total) = app.shards_online();
    let status = if total > 0 && online == total {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, format!("shards online: {online}/{total}"))
}

/// Numbers for monitoring, only for programs on the server itself.
async fn metrics(State(app): State<SharedApp>, headers: HeaderMap) -> Result<String, StatusCode> {
    let proxied = [
        "x-forwarded-for",
        "x-real-ip",
        "forwarded",
        "cf-connecting-ip",
    ];
    if proxied.iter().any(|h| headers.contains_key(*h)) {
        return Err(StatusCode::NOT_FOUND);
    }
    let (online, total) = app.shards_online();
    let mut out = format!(
        "guildwright_shards_online {online}\nguildwright_shards {total}\nguildwright_cached_servers {}\n\
         guildwright_discord_requests_total {}\nguildwright_discord_invalid_requests {}\n",
        app.cache.len(),
        app.rest.requests.load(std::sync::atomic::Ordering::Relaxed),
        app.rest.invalid_requests(),
    );
    for (name, value) in app
        .db
        .counts()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        out.push_str(&format!("guildwright_{name} {value}\n"));
    }
    Ok(out)
}

fn router(app: SharedApp) -> Result<Router> {
    let public = url::Url::parse(&app.config.public_url)?;
    let host = public
        .host_str()
        .context("PUBLIC_URL has no host")?
        .to_owned();
    let authority = public
        .port()
        .map_or(host.clone(), |p| format!("{host}:{p}"));
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_cancellation_token(app.stop.clone())
        .with_max_request_body_bytes(256 * 1024)
        .with_allowed_hosts([authority])
        .with_allowed_origins([
            public.origin().ascii_serialization(),
            "https://claude.ai:443".into(),
        ]);
    let tools = mcp::Tools(app.clone());
    let service = StreamableHttpService::new(
        move || Ok(tools.clone()),
        Arc::new(NeverSessionManager::default()),
        config,
    );
    let mcp = Router::new()
        .route("/mcp", any_service(service))
        .route_layer(middleware::from_fn_with_state(
            app.clone(),
            oauth::require_token,
        ));
    Ok(Router::new()
        .route(
            "/",
            get(|State(app): State<SharedApp>| async move { pages::home(&app.config) }),
        )
        .route(
            "/privacy",
            get(|State(app): State<SharedApp>| async move { pages::privacy(&app.config) }),
        )
        .route("/web/{file}", get(web::file))
        .route("/health", get(health))
        .route("/metrics", get(metrics))
        .route("/panel", get(panel::show).post(panel::sign_out))
        .route("/panel/login", get(panel::login))
        .route("/panel/reviews", get(panel::reviews))
        .route("/panel/connections", get(panel::connections))
        .route(
            "/panel/connections/{id}",
            get(panel::connection).post(panel::change_connection),
        )
        .route("/panel/servers", get(panel::servers))
        .route(
            "/panel/servers/{id}",
            get(panel::server_access).post(panel::change_server),
        )
        .route("/panel/servers/{id}/{part}", get(panel::server_part))
        .route("/approve/{id}", get(approve::show).post(approve::decide))
        .route(
            "/.well-known/oauth-protected-resource",
            get(oauth::resource_metadata),
        )
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(oauth::resource_metadata),
        )
        .route(
            "/.well-known/oauth-authorization-server",
            get(oauth::server_metadata),
        )
        .route("/oauth/register", post(oauth::register))
        .route("/oauth/authorize", get(oauth::authorize))
        .route("/oauth/consent", post(oauth::consent))
        .route("/oauth/discord/callback", get(oauth::discord_callback))
        .route("/oauth/servers", post(oauth::choose_servers))
        .route("/oauth/token", post(oauth::token))
        .route("/oauth/revoke", post(oauth::revoke))
        .route("/discord/interactions", post(interactions::handle))
        .merge(mcp)
        .fallback(|| async {
            pages::notice(
                StatusCode::NOT_FOUND,
                "This page does not exist",
                "The address may be mistyped, or the page has moved.",
                Some(("/", "Open the start page")),
            )
        })
        .layer(DefaultBodyLimit::max(256 * 1024))
        .with_state(app))
}

#[tokio::main]
async fn main() -> Result<()> {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,twilight_gateway=warn,rmcp=warn".into()),
        )
        .init();
    // ring needs no C toolchain. It lacks post-quantum key exchange, hence the deprecation.
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    provider
        .install_default()
        .map_err(|_| anyhow::anyhow!("TLS provider already set"))?;

    let config = config::Config::from_env()?;
    let mut client = twilight_http::Client::builder().token(config.bot_token.clone());
    if let Some(address) = &config.test_discord {
        client = client.proxy(address.trim_start_matches("http://").to_owned(), true);
    }
    let app = Arc::new(App::new(
        db::Db::open(&config.database_path).context("could not open the database")?,
        rest::Rest::new(client.build()),
        reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()?,
        oauth::untrusted_client()?,
        config,
    ));
    let listener = tokio::net::TcpListener::bind(&app.config.bind)
        .await
        .with_context(|| format!("could not listen on {}", app.config.bind))?;

    interactions::register(&app)
        .await
        .context("could not register slash commands")?;
    tracing::info!(
        mcp = app.config.mcp_url(),
        install = app.config.install_url(),
        "ready"
    );

    // Building the tool list takes a moment, so do it before the first request.
    tools::all();
    let mut gateway = tokio::spawn(gateway::run(app.clone()));
    tokio::spawn(housekeeping(app.clone()));
    let server = tokio::spawn({
        let router = router(app.clone())?;
        let stop = app.stop.clone();
        async move {
            axum::serve(listener, router)
                .with_graceful_shutdown(stop.cancelled_owned())
                .await
        }
    });
    plan::resume_all(&app)?;

    let result = tokio::select! {
        _ = tokio::signal::ctrl_c() => Ok(()),
        ended = &mut gateway => ended?.and(Err(anyhow::anyhow!("all shards stopped; check the bot token"))),
    };
    // Plans stop after their current step and continue after the restart.
    app.stop.cancel();
    app.tasks.close();
    let _ = tokio::time::timeout(Duration::from_secs(15), app.tasks.wait()).await;
    let _ = tokio::time::timeout(Duration::from_secs(5), server).await;
    app.gateway_stop.cancel();
    if !gateway.is_finished() {
        let _ = tokio::time::timeout(Duration::from_secs(5), &mut gateway).await;
    }
    result
}

const DAY: i64 = 24 * 3600;
const BACKUPS: usize = 7;

/// Deletes what is no longer needed, and writes one backup a day.
async fn housekeeping(app: SharedApp) {
    let mut timer = tokio::time::interval(Duration::from_secs(600));
    loop {
        timer.tick().await;
        if let Err(error) = app.db.cleanup() {
            tracing::error!(%error, "cleanup failed");
        }
        let Some(folder) = app.config.backup_path.clone() else {
            continue;
        };
        let app = app.clone();
        let result = tokio::task::spawn_blocking(move || back_up(&app, &folder)).await;
        if let Ok(Err(error)) = result {
            tracing::error!(%error, "backup failed");
        }
    }
}

fn back_up(app: &App, folder: &str) -> Result<()> {
    std::fs::create_dir_all(folder)?;
    let day = &time::format(db::now() / DAY * DAY)[..10];
    let target = std::path::Path::new(folder).join(format!("guildwright-{day}.db"));
    if !target.exists() {
        // Written under another name first, so that a file with the final name is complete.
        let part = target.with_extension("part");
        let _ = std::fs::remove_file(&part);
        app.db
            .backup(part.to_str().context("backup path is not text")?)?;
        std::fs::rename(&part, &target)?;
        tracing::info!("backup written");
    }
    let mut old: Vec<_> = std::fs::read_dir(folder)?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            name.starts_with("guildwright-") && name.ends_with(".db")
        })
        .collect();
    old.sort();
    for path in old.iter().rev().skip(BACKUPS) {
        std::fs::remove_file(path)?;
    }
    Ok(())
}
