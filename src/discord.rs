//! Shared state, and the checks that decide whether a caller may touch a server.

use crate::{
    cache::Cache,
    config::Config,
    db::{Caller, Db, Grant, now},
    model::{Actor, Channel, Member, Server, kind, perm},
    rest::{self, ApiError, Rest, found},
};
use anyhow::{Result, bail};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use twilight_gateway::MessageSender;

/// Reads may use member data this old. Writes never do.
const MEMBER_AGE: Duration = Duration::from_secs(30);
const NAME_AGE: Duration = Duration::from_secs(3600);

#[derive(Default)]
pub struct ShardState {
    /// True while its cached servers are being kept current.
    pub live: AtomicBool,
    /// Every server of this shard, or None while that is unknown.
    pub servers: Mutex<Option<HashSet<u64>>>,
    pub sender: Mutex<Option<MessageSender>>,
}

type Allowance = HashMap<u64, (f64, Instant)>;

/// Uses up one of `burst`, which come back over time. False if none is left.
fn spend(all: &Mutex<Allowance>, user: u64, burst: f64, per_second: f64) -> bool {
    let mut all = all.lock().unwrap_or_else(|e| e.into_inner());
    let left =
        |(left, at): &(f64, Instant)| (left + at.elapsed().as_secs_f64() * per_second).min(burst);
    if all.len() > 1000 {
        all.retain(|_, c| left(c) < burst);
    }
    let left = all.get(&user).map_or(burst, left);
    let ok = left >= 1.0;
    let left = if ok { left - 1.0 } else { left };
    all.insert(user, (left, Instant::now()));
    ok
}

pub struct App {
    pub config: Config,
    pub db: Db,
    pub rest: Rest,
    pub web: reqwest::Client,
    /// Client for addresses supplied by strangers. Refuses private networks.
    pub untrusted_web: reqwest::Client,
    pub cache: Cache,
    pub shards: OnceLock<Vec<ShardState>>,
    members: Mutex<HashMap<(u64, u64), (Instant, Member)>>,
    /// One plan at a time per server.
    pub plan_locks: Mutex<HashMap<u64, Arc<tokio::sync::Mutex<()>>>>,
    /// Steps that may hold a downloaded file in memory at the same time.
    pub files: tokio::sync::Semaphore,
    /// Tool calls each user has left, and when that was counted.
    calls: Mutex<Allowance>,
    /// The same for members who use buttons and menus.
    clicks: Mutex<Allowance>,
    /// The same for forms they send and tickets they open.
    requests: Mutex<Allowance>,
    /// Names of people, only for showing them on the panel.
    names: Mutex<HashMap<u64, (Instant, String)>>,
    /// Member lists that owners look at now. None when Discord does not let us list members.
    people: Mutex<HashMap<u64, KnownPeople>>,
    pub stop: tokio_util::sync::CancellationToken,
    /// Cancelled last, so that a plan's final step can still use the Gateway.
    pub gateway_stop: tokio_util::sync::CancellationToken,
    /// Running plans, so that a shutdown can wait for the current step.
    pub tasks: tokio_util::task::TaskTracker,
}

/// A server that somebody can choose on the panel.
pub struct UsableServer {
    pub id: u64,
    pub name: String,
    pub icon: Option<String>,
    pub owner: bool,
}

/// The unique username, because display names can be copied.
pub fn member_name(member: &Value) -> Option<String> {
    member["user"]["username"].as_str().map(str::to_owned)
}

pub type SharedApp = Arc<App>;

/// What kind of access a tool needs. Each maps to one OAuth scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    Read,
    Config,
    Moderation,
    Messages,
    ReadMessages,
}

impl Need {
    pub const ALL: [Need; 5] = [
        Need::Read,
        Need::Config,
        Need::Moderation,
        Need::Messages,
        Need::ReadMessages,
    ];

    pub const fn scope(self) -> &'static str {
        match self {
            Need::Read => "config:read",
            Need::Config => "config:write",
            Need::Moderation => "moderation:write",
            Need::Messages => "messages:write",
            Need::ReadMessages => "messages:read",
        }
    }

    pub fn is_write(self) -> bool {
        matches!(self, Need::Config | Need::Moderation | Need::Messages)
    }
}

/// What the owner lets somebody do through AI, besides looking.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Level {
    pub config: bool,
    pub moderation: bool,
    pub messages: bool,
}

impl Level {
    pub const FULL: Level = Level {
        config: true,
        moderation: true,
        messages: true,
    };

    /// Reads one of the names that `/mcp grant` offers, or a list such as "config+messages".
    pub fn parse(name: &str) -> Option<Self> {
        let mut level = Level::default();
        for part in name.split('+') {
            match part {
                "viewer" => {}
                "builder" => (level.config, level.messages) = (true, true),
                "moderator" => (level.moderation, level.messages) = (true, true),
                "full" => level = Level::FULL,
                "config" => level.config = true,
                "moderation" => level.moderation = true,
                "messages" => level.messages = true,
                _ => return None,
            }
        }
        Some(level)
    }

    /// The parts that are allowed, by the names that forms and the database use.
    pub fn parts(self) -> Vec<&'static str> {
        [
            (self.config, "config"),
            (self.moderation, "moderation"),
            (self.messages, "messages"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect()
    }

    /// The short name, or the parts when there is none.
    pub fn name(self) -> String {
        match (self.config, self.moderation, self.messages) {
            (false, false, false) => "viewer".into(),
            (true, false, true) => "builder".into(),
            (false, true, true) => "moderator".into(),
            (true, true, true) => "full".into(),
            _ => self.parts().join("+"),
        }
    }

    fn allows(self, need: Need) -> bool {
        match need {
            Need::Read | Need::ReadMessages => true,
            Need::Config => self.config,
            Need::Moderation => self.moderation,
            Need::Messages => self.messages,
        }
    }
}

/// A member as shown on the panel.
#[derive(Clone)]
pub struct Person {
    pub id: u64,
    /// The unique username, because display names can be copied.
    pub name: String,
    pub shown: Option<String>,
    pub avatar: Option<String>,
    pub roles: Vec<u64>,
}

impl Person {
    /// None for bots.
    fn read(member: &Value) -> Option<Self> {
        let user = &member["user"];
        if user["bot"] == true {
            return None;
        }
        let text = |v: &Value| v.as_str().map(str::to_owned);
        let id = user["id"].as_str()?.parse().ok()?;
        Some(Person {
            id,
            name: member_name(member)?,
            shown: text(&member["nick"]).or_else(|| text(&user["global_name"])),
            avatar: text(&user["avatar"]),
            roles: member["roles"]
                .as_array()?
                .iter()
                .filter_map(|r| r.as_str()?.parse().ok())
                .collect(),
        })
    }
}

/// Everybody in a server, as far as we read it.
pub struct People {
    pub list: Vec<Person>,
    /// False when the server has more members than we load.
    pub complete: bool,
}

type KnownPeople = (Instant, Option<Arc<People>>);

/// How long the panel uses a member list before reading it again.
const PEOPLE_AGE: Duration = Duration::from_secs(120);

/// A caller who passed the gate, with everything needed to judge what they may do.
#[derive(Clone)]
pub struct Access {
    pub caller: Caller,
    pub server: Server,
    pub level: Level,
    pub user: Actor,
    pub bot: Actor,
}

impl Access {
    /// Checks scope and level again, for plans that mix several kinds of change.
    pub fn allows(&self, need: Need) -> Result<()> {
        if !self.caller.has_scope(need) {
            return deny(format!(
                "This connection does not have the {} permission. You can allow it on the Guildwright panel.",
                need.scope()
            ));
        }
        if !self.level.allows(need) {
            return deny(
                "Your access level does not include this. The owner can change it with /mcp grant.",
            );
        }
        Ok(())
    }

    /// The channel itself, or for a thread the channel it belongs to.
    fn base<'a>(&'a self, channel: &'a Channel) -> &'a Channel {
        if channel.is_thread() {
            channel
                .parent_id
                .and_then(|p| self.server.channel(p))
                .unwrap_or(channel)
        } else {
            channel
        }
    }

    pub fn user_in(&self, channel: &Channel) -> u64 {
        self.user.within(self.server.id, self.base(channel))
    }

    pub fn bot_in(&self, channel: &Channel) -> u64 {
        self.bot.within(self.server.id, self.base(channel))
    }

    pub fn can_see(&self, channel: &Channel) -> bool {
        !channel.is_obfuscated() && self.user_in(channel) & perm::VIEW_CHANNEL != 0
    }

    /// Both the user and the bot need the permission: the bot because Discord checks it, the
    /// user because Discord cannot.
    pub fn require(&self, bits: u64, channel: Option<&Channel>) -> Result<()> {
        let (user, bot) = match channel {
            Some(c) => (self.user_in(c), self.bot_in(c)),
            None => (self.user.base, self.bot.base),
        };
        let place = channel.map_or(String::new(), |c| format!(" in #{}", c.name));
        let missing = perm::names(bits & !user);
        if !missing.is_empty() {
            if self.user.lacks_2fa(bits) {
                return deny(
                    "This server requires two-factor authentication for that. Turn it on in your Discord account, then sign out of the Guildwright panel and in again.",
                );
            }
            return deny(format!(
                "You do not have {}{place} in Discord yourself, so this cannot be done for you.",
                missing.join(", ")
            ));
        }
        let missing = perm::names(bits & !bot);
        if !missing.is_empty() {
            return deny(format!(
                "The bot needs {}{place}. Give it to the Guildwright role in Discord first.",
                missing.join(", ")
            ));
        }
        Ok(())
    }
}

/// A refusal that is safe and useful to show to the AI.
#[derive(Debug)]
pub struct Denied(pub String);

impl std::fmt::Display for Denied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Denied {}

pub fn deny<T>(message: impl Into<String>) -> Result<T> {
    Err(Denied(message.into()).into())
}

fn read<T: serde::de::DeserializeOwned>(value: Value) -> Result<T> {
    // The details would contain server data, so they are not kept.
    serde_json::from_value(value).map_err(|_| anyhow::anyhow!("Discord sent an unexpected answer"))
}

impl App {
    pub fn new(
        db: Db,
        rest: Rest,
        web: reqwest::Client,
        untrusted_web: reqwest::Client,
        config: Config,
    ) -> Self {
        Self {
            config,
            db,
            rest,
            web,
            untrusted_web,
            cache: Cache::default(),
            shards: OnceLock::new(),
            members: Mutex::default(),
            plan_locks: Mutex::default(),
            files: tokio::sync::Semaphore::new(3),
            calls: Mutex::default(),
            clicks: Mutex::default(),
            requests: Mutex::default(),
            names: Mutex::default(),
            people: Mutex::default(),
            stop: Default::default(),
            gateway_stop: Default::default(),
            tasks: Default::default(),
        }
    }

    pub fn shards_online(&self) -> (usize, usize) {
        let shards = self.shards.get().map_or(&[][..], Vec::as_slice);
        let online = shards
            .iter()
            .filter(|s| s.live.load(Ordering::Relaxed))
            .count();
        (online, shards.len())
    }

    pub fn shard_for(&self, server: u64) -> Option<&ShardState> {
        let shards = self.shards.get()?;
        shards.get(((server >> 22) % shards.len() as u64) as usize)
    }

    /// Whether the bot is in a server, if the Gateway knows.
    pub fn bot_is_in(&self, id: u64) -> Option<bool> {
        let servers = &self.shard_for(id)?.servers;
        let servers = servers.lock().unwrap_or_else(|e| e.into_inner());
        servers.as_ref().map(|s| s.contains(&id))
    }

    /// Allows bursts of 300 tool calls and 2 per second in the long run.
    pub fn allow_call(&self, user: u64) -> bool {
        spend(&self.calls, user, 300.0, 2.0)
    }

    /// Allows bursts of 10 clicks and one every 2 seconds in the long run.
    pub fn allow_click(&self, user: u64) -> bool {
        spend(&self.clicks, user, 10.0, 0.5)
    }

    /// Allows 5 forms or tickets at once and one every 2 minutes in the long run.
    pub fn allow_request(&self, user: u64) -> bool {
        spend(&self.requests, user, 5.0, 1.0 / 120.0)
    }

    /// The server as the Gateway keeps it up to date, or else as Discord describes it now.
    pub async fn current_server(&self, id: u64) -> Result<Option<Server>> {
        match self.cached_server(id) {
            Some(server) => Ok(Some(server)),
            None => self.fetch_server(id).await,
        }
    }

    fn cached_server(&self, id: u64) -> Option<Server> {
        // Only while its shard is connected can the cache be trusted.
        self.shard_for(id)?
            .live
            .load(Ordering::Relaxed)
            .then(|| self.cache.get(id))?
            .map(|s| (*s).clone())
    }

    async fn fetch_server(&self, id: u64) -> Result<Option<Server>> {
        let version = self.cache.version();
        let (server, channels) = tokio::join!(
            self.rest.get(id, format!("guilds/{id}")),
            self.rest.get(id, format!("guilds/{id}/channels"))
        );
        let (Some(server), Some(channels)) = (found(server)?, found(channels)?) else {
            return Ok(None);
        };
        let mut server: Server = read(server)?;
        server.channels = read(channels)?;
        if self
            .shard_for(id)
            .is_some_and(|s| s.live.load(Ordering::Relaxed))
        {
            self.cache.fill(&server, version);
        }
        Ok(Some(server))
    }

    /// Current name and owner, or None when the bot is not in the server.
    pub async fn live_owner(&self, id: u64, login: bool) -> Result<Option<(String, u64)>> {
        // Slash commands have to be answered within 3 seconds, even while a plan keeps the
        // server's requests busy. Discord tells the Gateway about a new owner at once.
        if !login && let Some(server) = self.cached_server(id) {
            return Ok(Some((server.name.into(), server.owner_id)));
        }
        // Not counted for the server itself, so that an owner can still revoke access while it
        // is paused because of failing requests. Logins cannot slow slash commands down.
        let lane = if login { rest::LOGINS } else { rest::COMMANDS };
        let Some(value) = found(self.rest.get(lane, format!("guilds/{id}")).await)? else {
            return Ok(None);
        };
        let server: Server = read(value)?;
        Ok(Some((server.name.into(), server.owner_id)))
    }

    /// The server's name if this user may manage it now: as its owner, or because the owner
    /// gave them access and they are still a member. Always asks Discord.
    pub async fn may_use(&self, user: u64, id: u64) -> Result<Option<String>> {
        if self.bot_is_in(id) == Some(false) {
            return Ok(None);
        }
        let Some((name, owner)) = self.live_owner(id, true).await? else {
            return Ok(None);
        };
        let allowed = owner == user
            || (self.db.grant(id, user)?.is_some_and(|g| g.counts(owner))
                && self.member(id, user, true).await?.is_some());
        Ok(allowed.then_some(name))
    }

    /// The same from memory, for lists. Returns whether the user owns the server.
    pub fn usable_servers(&self, user: u64) -> Result<Vec<UsableServer>> {
        let mut out: Vec<_> = self
            .cache
            .owned_by(user)
            .into_iter()
            .map(|s| UsableServer {
                id: s.id,
                name: s.name.to_string(),
                icon: s.icon.as_deref().map(str::to_owned),
                owner: true,
            })
            .collect();
        for id in self.db.granted_servers(user)? {
            if let Some(server) = self.cache.get(id)
                && server.owner_id != user
                && self
                    .db
                    .grant(id, user)?
                    .is_some_and(|g| g.counts(server.owner_id))
            {
                out.push(UsableServer {
                    id,
                    name: server.name.to_string(),
                    icon: server.icon.as_deref().map(str::to_owned),
                    owner: false,
                });
            }
        }
        out.sort_by_key(|s| (s.name.to_lowercase(), s.id));
        Ok(out)
    }

    /// Gives a member access, or changes it. `expires` is a time, or None for no end.
    /// The caller has to make sure that `owner` really asked for this.
    pub async fn give_access(
        &self,
        id: u64,
        owner: u64,
        member: u64,
        level: &str,
        expires: Option<i64>,
        via: &str,
    ) -> Result<()> {
        let Some(level) = Level::parse(level).map(Level::name) else {
            return deny("Unknown level.");
        };
        if member == owner {
            return deny("You are the owner and always have full access.");
        }
        let path = format!("guilds/{id}/members/{member}");
        let Some(found) = found(self.rest.get(id, path).await)? else {
            return deny("That user is not a member of this server.");
        };
        if found["user"]["bot"] == true {
            return deny("Bots cannot be given access.");
        }
        self.db.set_grant(
            id,
            &Grant {
                user_id: member,
                level: level.clone(),
                granted_by: owner,
                expires,
            },
        )?;
        let until = expires.map_or(String::new(), |t| {
            format!(" until {}", &crate::time::format(t)[..10])
        });
        self.db.note(
            id,
            owner,
            via,
            &format!("Gave member {member} {level} access{until}"),
        )
    }

    pub fn remember_name(&self, user: u64, name: &str) {
        let mut names = self.names.lock().unwrap_or_else(|e| e.into_inner());
        if names.len() >= 2000 {
            names.retain(|_, (at, _)| at.elapsed() < NAME_AGE);
        }
        if names.len() < 2000 {
            names.insert(user, (Instant::now(), name.to_owned()));
        }
    }

    /// Names of members, as far as Discord tells them quickly. Others are left out.
    pub async fn names(&self, id: u64, users: &HashSet<u64>) -> HashMap<u64, String> {
        let mut out = HashMap::new();
        {
            let names = self.names.lock().unwrap_or_else(|e| e.into_inner());
            for user in users {
                if let Some((at, name)) = names.get(user)
                    && at.elapsed() < NAME_AGE
                {
                    out.insert(*user, name.clone());
                }
            }
        }
        let ask = users
            .iter()
            .filter(|u| !out.contains_key(u))
            .take(25)
            .map(|user| async move {
                let path = format!("guilds/{id}/members/{user}");
                let found = tokio::time::timeout(Duration::from_secs(3), self.rest.get(id, path));
                let name = member_name(&found.await.ok()?.ok()?)?;
                Some((*user, name))
            });
        let asked: Vec<_> = futures_util::future::join_all(ask).await;
        for (user, name) in asked.into_iter().flatten() {
            self.remember_name(user, &name);
            out.insert(user, name);
        }
        out
    }

    /// Everybody in a server, read at most every two minutes and never stored. None when Discord
    /// refuses, because the Server Members Intent is off for our bot.
    pub async fn people(&self, id: u64) -> Result<Option<Arc<People>>> {
        const PAGE: usize = 1000;
        const PAGES: usize = 10;
        {
            let mut people = self.people.lock().unwrap_or_else(|e| e.into_inner());
            people.retain(|_, (at, _)| at.elapsed() < PEOPLE_AGE);
            if let Some((_, known)) = people.get(&id) {
                return Ok(known.clone());
            }
        }
        let (mut list, mut after, mut complete) = (Vec::new(), "0".to_owned(), false);
        for _ in 0..PAGES {
            let path = format!("guilds/{id}/members?limit={PAGE}&after={after}");
            let Some(Value::Array(page)) = found(self.rest.get(id, path).await)? else {
                self.keep_people(id, None);
                return Ok(None);
            };
            list.extend(page.iter().filter_map(Person::read));
            complete = page.len() < PAGE;
            match page.last().and_then(|m| m["user"]["id"].as_str()) {
                Some(last) if !complete => after = last.to_owned(),
                _ => break,
            }
        }
        list.sort_by_cached_key(|p| p.name.to_lowercase());
        let people = Arc::new(People { list, complete });
        self.keep_people(id, Some(people.clone()));
        Ok(Some(people))
    }

    fn keep_people(&self, id: u64, list: Option<Arc<People>>) {
        let mut people = self.people.lock().unwrap_or_else(|e| e.into_inner());
        if people.len() < 20 {
            people.insert(id, (Instant::now(), list));
        }
    }

    /// Asks Discord for members whose name starts with the text, or for the one with that ID.
    pub async fn search_people(&self, id: u64, text: &str) -> Result<Vec<Person>> {
        let list = if text.len() >= 15 && text.bytes().all(|b| b.is_ascii_digit()) {
            let path = format!("guilds/{id}/members/{text}");
            found(self.rest.get(id, path).await)?.into_iter().collect()
        } else {
            let query = rest::encode(text);
            let path = format!("guilds/{id}/members/search?query={query}&limit=25");
            match self.rest.get(id, path).await? {
                Value::Array(list) => list,
                _ => Vec::new(),
            }
        };
        Ok(list.iter().filter_map(Person::read).collect())
    }

    /// None when that user is not a member.
    pub async fn member(&self, server: u64, user: u64, live: bool) -> Result<Option<Member>> {
        if !live {
            let members = self.members.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((at, member)) = members.get(&(server, user))
                && at.elapsed() < MEMBER_AGE
            {
                return Ok(Some(member.clone()));
            }
        }
        let path = format!("guilds/{server}/members/{user}");
        let Some(value) = found(self.rest.get(server, path).await)? else {
            return Ok(None);
        };
        let member: Member = read(value)?;
        let mut members = self.members.lock().unwrap_or_else(|e| e.into_inner());
        members.retain(|_, (at, _)| at.elapsed() < MEMBER_AGE);
        members.insert((server, user), (Instant::now(), member.clone()));
        Ok(Some(member))
    }

    /// The level the owner gave this user, if it still counts.
    fn granted_level(&self, id: u64, user: u64, owner: u64) -> Result<Level> {
        let Some(grant) = self.db.grant(id, user)? else {
            return deny(
                "You do not have access to that server. Its owner can give it with /mcp grant.",
            );
        };
        if grant.granted_by != owner {
            return deny(
                "The server has a new owner, so earlier access is suspended until they run /mcp confirm.",
            );
        }
        if grant.expires.is_some_and(|t| t <= now()) {
            return deny(
                "Your access to that server has expired. Its owner can renew it with /mcp grant.",
            );
        }
        Ok(Level::parse(&grant.level).unwrap_or_default())
    }

    /// The part of `authorize` that needs no request to Discord, for use between two steps.
    pub fn recheck(&self, access: &mut Access, need: Need) -> Result<()> {
        let id = access.server.id;
        if self.db.is_paused(id)? {
            return deny("AI access to this server was paused before the plan finished.");
        }
        let Some(caller) = self.db.caller_by_connection(access.caller.connection)? else {
            return deny("The AI app was disconnected before the plan finished.");
        };
        if !caller.guilds.contains(&id) {
            return deny("Access to this server was removed before the plan finished.");
        }
        if !access.user.owner {
            access.level = self.granted_level(id, caller.user_id, access.server.owner_id)?;
        }
        access.caller = caller;
        access.allows(need)
    }

    /// The gate every tool goes through. Writes always look at Discord's current state;
    /// reads may use the cache that the Gateway keeps up to date.
    pub async fn authorize(&self, caller: &Caller, id: u64, need: Need) -> Result<Access> {
        if need == Need::ReadMessages && !self.config.message_reading {
            return deny("Guildwright does not read messages.");
        }
        if !caller.has_scope(need) {
            return deny(format!(
                "This connection does not have the {} permission. You can allow it at {} (sign in with Discord).",
                need.scope(),
                self.config.panel_url()
            ));
        }
        if !caller.guilds.contains(&id) {
            return deny(format!(
                "This connection has no access to that server. Use list_servers to see the available ones. You can add more at {} (sign in with Discord).",
                self.config.panel_url()
            ));
        }
        if self.db.is_paused(id)? {
            return deny(
                "AI access to this server is paused. The owner can run /mcp resume in Discord.",
            );
        }
        let live = need.is_write();
        let gone = "The bot is not in that server. The owner needs to invite it again.";
        let bot_id = self.config.client_id;
        // An owner is a member by definition; anyone else has to be one still.
        let (server, bot, user) = tokio::try_join!(
            async {
                match (!live).then(|| self.cached_server(id)).flatten() {
                    Some(server) => Ok(Some(server)),
                    None => self.fetch_server(id).await,
                }
            },
            self.member(id, bot_id, live),
            async {
                if self.db.grant(id, caller.user_id)?.is_some() {
                    self.member(id, caller.user_id, live).await
                } else {
                    Ok(None)
                }
            }
        )?;
        let (Some(server), Some(bot)) = (server, bot) else {
            return deny(gone);
        };
        let (level, user) = if server.owner_id == caller.user_id {
            (Level::FULL, user.unwrap_or_default())
        } else {
            let level = self.granted_level(id, caller.user_id, server.owner_id)?;
            let Some(user) = user else {
                return deny("You are no longer a member of that server.");
            };
            (level, user)
        };
        let mut actor = Actor::new(&server, caller.user_id, &user, now());
        if server.settings.mfa_level == 1 && !self.db.uses_2fa(caller.user_id)? {
            actor.without_2fa();
        }
        let access = Access {
            user: actor,
            bot: Actor::new(&server, bot_id, &bot, now()),
            caller: caller.clone(),
            level,
            server,
        };
        access.allows(need)?;
        Ok(access)
    }

    /// Finds a channel or thread of this server that the user may see.
    /// Without this, an ID from someone else's server would be accepted.
    pub async fn channel(&self, access: &Access, id: u64) -> Result<Channel> {
        let missing = "That channel is not in this server, or you or the bot cannot see it.";
        if let Some(channel) = access.server.channel(id) {
            if !access.can_see(channel) {
                return deny(missing);
            }
            return Ok(channel.clone());
        }
        // Threads are not part of the channel list.
        let server = access.server.id;
        let Some(value) = found(self.rest.get(server, format!("channels/{id}")).await)? else {
            return deny(missing);
        };
        if value["guild_id"].as_str() != Some(server.to_string().as_str()) {
            return deny(missing);
        }
        let thread: Channel = read(value)?;
        let parent_known = thread
            .parent_id
            .is_some_and(|p| access.server.channel(p).is_some());
        if !thread.is_thread() || !parent_known || !access.can_see(&thread) {
            return deny(missing);
        }
        if thread.kind == kind::PRIVATE_THREAD
            && access.user_in(&thread) & perm::MANAGE_THREADS == 0
        {
            let path = format!("channels/{id}/thread-members/{}", access.user.id);
            if found(self.rest.get(server, path).await)?.is_none() {
                return deny(missing);
            }
        }
        Ok(thread)
    }
}

/// Turns any failure into text for the AI without leaking internals.
pub fn explain(error: &anyhow::Error) -> String {
    if let Some(Denied(message)) = error.downcast_ref() {
        return message.clone();
    }
    if let Some(error) = error.downcast_ref::<ApiError>() {
        return match error.status {
            403 => format!(
                "Discord refused: the bot lacks a permission, or its role is too low. ({})",
                error.message
            ),
            404 => format!("Discord could not find that. ({})", error.message),
            429 => "Discord is limiting requests. Try again shortly.".into(),
            400 => format!("Discord rejected a value: {}", error.message),
            500.. => "Discord has a problem at the moment. Try again shortly.".into(),
            code => format!("Discord rejected the request ({code}): {}", error.message),
        };
    }
    if error.downcast_ref::<twilight_http::Error>().is_some() {
        return "Discord could not be reached. Try again shortly.".into();
    }
    "Internal error. The action may not have completed.".into()
}

/// Text for our own log. Discord errors can carry server data, so those are summarised.
pub fn log_text(error: &anyhow::Error) -> String {
    if let Some(error) = error.downcast_ref::<ApiError>() {
        return error.to_string();
    }
    if error.downcast_ref::<twilight_http::Error>().is_some() {
        return explain(error);
    }
    format!("{error:#}")
}

pub fn parse_id(text: &str, what: &str) -> Result<u64> {
    match text.trim().parse::<u64>() {
        Ok(id) if id != 0 => Ok(id),
        _ => bail!(Denied(format!(
            "{what} must be a Discord ID, which is a long number."
        ))),
    }
}
