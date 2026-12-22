use anyhow::Result;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::{digest, rand::SecureRandom, rand::SystemRandom};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub const ACCESS_TTL: i64 = 15 * 60;
pub const PLAN_TTL: i64 = 30 * 60;
pub const SESSION_TTL: i64 = 30 * 60;
const DAY: i64 = 24 * 3600;
const REFRESH_TTL: i64 = 30 * 24 * 3600;
const CODE_TTL: i64 = 60;
pub const LOGIN_TTL: i64 = 10 * 60;

const SCHEMA: &str = "
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS clients (
    id TEXT PRIMARY KEY, name TEXT NOT NULL, redirect_uris TEXT NOT NULL, created INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS logins (
    id TEXT PRIMARY KEY, browser TEXT NOT NULL, csrf TEXT NOT NULL, stage INTEGER NOT NULL DEFAULT 0,
    client_id TEXT NOT NULL, client_name TEXT NOT NULL, redirect_uri TEXT NOT NULL,
    state TEXT, challenge TEXT NOT NULL, scope TEXT NOT NULL,
    user_id TEXT, guilds TEXT, expires INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS connections (
    id INTEGER PRIMARY KEY, user_id TEXT NOT NULL, client_id TEXT NOT NULL, client_name TEXT NOT NULL,
    scope TEXT NOT NULL, guilds TEXT NOT NULL, consented INTEGER NOT NULL, revoked INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS codes (
    hash TEXT PRIMARY KEY, connection INTEGER NOT NULL REFERENCES connections(id),
    redirect_uri TEXT NOT NULL, challenge TEXT NOT NULL, expires INTEGER NOT NULL, used INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS tokens (
    hash TEXT PRIMARY KEY, connection INTEGER NOT NULL REFERENCES connections(id),
    kind TEXT NOT NULL, expires INTEGER NOT NULL, used INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS paused (guild_id TEXT PRIMARY KEY, by_user TEXT NOT NULL, at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS actions (
    id INTEGER PRIMARY KEY, at INTEGER NOT NULL, user_id TEXT NOT NULL, client_name TEXT NOT NULL,
    guild_id TEXT NOT NULL, tool TEXT NOT NULL, detail TEXT NOT NULL, outcome TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS actions_guild ON actions (guild_id, id);
CREATE TABLE IF NOT EXISTS grants (
    guild_id TEXT NOT NULL, user_id TEXT NOT NULL, level TEXT NOT NULL, granted_by TEXT NOT NULL,
    created INTEGER NOT NULL, expires INTEGER, PRIMARY KEY (guild_id, user_id));
CREATE TABLE IF NOT EXISTS plans (
    id TEXT PRIMARY KEY, connection INTEGER NOT NULL REFERENCES connections(id),
    guild_id TEXT NOT NULL, user_id TEXT NOT NULL, client_name TEXT NOT NULL, status TEXT NOT NULL,
    risky INTEGER NOT NULL, items TEXT NOT NULL, steps TEXT NOT NULL, results TEXT NOT NULL DEFAULT '[]',
    current INTEGER NOT NULL DEFAULT -1, step_at INTEGER NOT NULL DEFAULT 0, error TEXT, roles TEXT NOT NULL DEFAULT '[]', created INTEGER NOT NULL, expires INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS plans_guild ON plans (guild_id, user_id);
CREATE INDEX IF NOT EXISTS plans_user ON plans (user_id, created);
CREATE TABLE IF NOT EXISTS users (user_id TEXT PRIMARY KEY, uses_2fa INTEGER NOT NULL, at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS snapshots (
    id INTEGER PRIMARY KEY, guild_id TEXT NOT NULL, plan TEXT NOT NULL, at INTEGER NOT NULL, data TEXT NOT NULL);
DROP TABLE IF EXISTS sessions;
CREATE TABLE IF NOT EXISTS signins (
    hash TEXT PRIMARY KEY, user_id TEXT NOT NULL, name TEXT NOT NULL, csrf TEXT NOT NULL, expires INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS message_reading (guild_id TEXT PRIMARY KEY, by_user TEXT NOT NULL, at INTEGER NOT NULL);
DROP TABLE IF EXISTS gateway_sessions;
CREATE TABLE IF NOT EXISTS interfaces (
    guild_id TEXT NOT NULL, message_id TEXT NOT NULL, channel_id TEXT NOT NULL, user_id TEXT NOT NULL,
    title TEXT NOT NULL, design TEXT NOT NULL, controls TEXT NOT NULL, at INTEGER NOT NULL,
    PRIMARY KEY (guild_id, message_id));
CREATE TABLE IF NOT EXISTS interfaces_off (guild_id TEXT PRIMARY KEY, by_user TEXT NOT NULL, at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS requests (
    id INTEGER PRIMARY KEY AUTOINCREMENT, guild_id TEXT NOT NULL, interface_id TEXT NOT NULL,
    name TEXT NOT NULL, user_id TEXT NOT NULL, ticket INTEGER NOT NULL, staff TEXT NOT NULL,
    roles TEXT NOT NULL, channel_id TEXT, message_id TEXT, state TEXT NOT NULL DEFAULT 'open',
    reason TEXT, created INTEGER NOT NULL, changed INTEGER NOT NULL);
CREATE UNIQUE INDEX IF NOT EXISTS requests_open
    ON requests (guild_id, interface_id, name, user_id) WHERE state = 'open';
CREATE INDEX IF NOT EXISTS requests_user ON requests (guild_id, interface_id, user_id);
";

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock is after 1970")
        .as_secs() as i64
}

/// 256 random bits, safe to use in a URL.
pub fn secret() -> String {
    let mut bytes = [0u8; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .expect("system random source");
    URL_SAFE_NO_PAD.encode(bytes)
}

/// SHA-256, base64url. Also exactly the PKCE S256 transform.
pub fn hash(value: &str) -> String {
    URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, value.as_bytes()))
}

#[derive(Clone)]
pub struct Client {
    pub id: String,
    pub name: String,
    pub redirect_uris: Vec<String>,
}

/// Stands in for the app's ID when somebody signs in to our own panel.
pub const PANEL: &str = "panel";

pub struct Login {
    pub csrf: String,
    pub stage: i64,
    pub client_id: String,
    pub client_name: String,
    pub redirect_uri: String,
    pub state: Option<String>,
    pub challenge: String,
    pub scope: String,
    pub user_id: Option<String>,
    pub guilds: Vec<(String, String)>,
}

/// Who is calling the MCP endpoint, taken from a validated access token.
#[derive(Clone, Debug)]
pub struct Caller {
    pub connection: i64,
    pub user_id: u64,
    pub client_name: String,
    pub scope: String,
    pub guilds: Vec<u64>,
}

impl Caller {
    pub fn has_scope(&self, need: crate::discord::Need) -> bool {
        self.scope.split(' ').any(|s| s == need.scope())
    }
}

/// An app as its user sees it on the panel.
pub struct OwnConnection {
    pub caller: Caller,
    /// The name that the user gave it, or empty.
    pub label: String,
    pub connected: i64,
    pub active: i64,
}

impl OwnConnection {
    pub fn name(&self) -> &str {
        if self.label.is_empty() {
            &self.caller.client_name
        } else {
            &self.label
        }
    }
}

/// Somebody signed in on our own pages.
pub struct Session {
    pub user: u64,
    pub name: String,
    pub csrf: String,
}

pub struct Grant {
    pub user_id: u64,
    pub level: String,
    pub granted_by: u64,
    pub expires: Option<i64>,
}

impl Grant {
    /// Not expired, and given by the person who owns the server now.
    pub fn counts(&self, owner: u64) -> bool {
        self.granted_by == owner && self.expires.is_none_or(|t| t > now())
    }
}

/// A stored set of changes. See plan.rs for the life of one.
pub struct PlanRow {
    pub id: String,
    pub connection: i64,
    pub guild: u64,
    pub user: u64,
    pub client_name: String,
    pub status: String,
    pub risky: bool,
    pub items: String,
    pub steps: String,
    pub results: String,
    pub current: i64,
    pub step_at: i64,
    pub error: Option<String>,
    /// The user's roles when the plan started, as a JSON list.
    pub roles: String,
    pub expires: i64,
}

/// A message with buttons or menus for members. See interfaces.rs.
pub struct InterfaceRow {
    pub message: u64,
    pub channel: u64,
    /// Who made it.
    pub user: u64,
    pub title: String,
    /// What the AI asked for, so that it can be read and changed later.
    pub design: String,
    /// What each control does.
    pub controls: String,
}

/// A form that somebody has to decide about, or a ticket. See requests.rs.
pub struct NewRequest<'a> {
    pub interface: u64,
    pub name: &'a str,
    pub user: u64,
    pub ticket: bool,
    /// Roles that may decide, and roles that an accepted member gets.
    pub staff: &'a [u64],
    pub roles: &'a [u64],
    /// The channel for a copy of the ticket's conversation.
    pub transcript: Option<u64>,
}

pub struct RequestRow {
    pub id: i64,
    pub server: u64,
    pub name: String,
    pub user: u64,
    pub ticket: bool,
    pub staff: Vec<u64>,
    pub roles: Vec<u64>,
    /// The ticket, or the channel with the answers. None until Discord has made it.
    pub channel: Option<u64>,
    pub message: Option<u64>,
    /// open, accepted, declined, closed, deleted, or gone when it never arrived or was removed by
    /// hand.
    pub state: String,
    pub reason: Option<String>,
    pub created: i64,
    /// The staff member who takes care of a ticket.
    pub claimed_by: Option<u64>,
    /// The channel that still has to get a copy of the ticket's conversation.
    pub transcript: Option<u64>,
}

const REQUEST: &str = "SELECT id, guild_id, name, user_id, ticket, staff, roles, channel_id,
    message_id, state, reason, created, claimed_by, transcript FROM requests";

pub struct Action {
    pub at: i64,
    pub user_id: u64,
    pub client_name: String,
    pub detail: String,
    pub outcome: String,
}

pub struct Tokens {
    pub access: String,
    pub refresh: String,
    pub scope: String,
}

pub struct Db(Mutex<Connection>);

impl Db {
    pub fn open(path: &str) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(SCHEMA)?;
        // Added later: the name that a user gave to a connection.
        if conn.prepare("SELECT label FROM connections").is_err() {
            conn.execute_batch(
                "ALTER TABLE connections ADD COLUMN label TEXT NOT NULL DEFAULT ''",
            )?;
        }
        // Added later: which staff member takes care of a ticket.
        if conn.prepare("SELECT claimed_by FROM requests").is_err() {
            conn.execute_batch("ALTER TABLE requests ADD COLUMN claimed_by TEXT")?;
        }
        // Added later: where a copy of the ticket's conversation goes when it ends.
        if conn.prepare("SELECT transcript FROM requests").is_err() {
            conn.execute_batch("ALTER TABLE requests ADD COLUMN transcript TEXT")?;
        }
        Ok(Self(Mutex::new(conn)))
    }

    fn with<T>(&self, f: impl FnOnce(&Transaction) -> rusqlite::Result<T>) -> Result<T> {
        let mut conn = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn.transaction()?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    pub fn cleanup(&self) -> Result<()> {
        self.with(|c| {
            c.execute("DELETE FROM logins WHERE expires < ?1", [now()])?;
            // Used refresh tokens stay until they expire, so that a replay is still recognised.
            c.execute("DELETE FROM codes WHERE expires < ?1 - 3600", [now()])?;
            c.execute("DELETE FROM tokens WHERE expires < ?1", [now()])?;
            c.execute("DELETE FROM signins WHERE expires < ?1", [now()])?;
            c.execute("DELETE FROM actions WHERE at < ?1", [now() - 90 * DAY])?;
            c.execute("DELETE FROM snapshots WHERE at < ?1", [now() - 30 * DAY])?;
            c.execute(
                "DELETE FROM plans WHERE created < ?1 AND status != 'running'",
                [now() - 30 * DAY],
            )?;
            c.execute(
                "DELETE FROM requests WHERE changed < ?1 AND state != 'open'",
                [now() - 90 * DAY],
            )?;
            // Nobody will decide about these any more.
            c.execute("DELETE FROM requests WHERE created < ?1", [now() - 365 * DAY])?;
            // Plans that never ran.
            c.execute(
                "DELETE FROM plans WHERE expires < ?1 - 3600 AND status IN ('preview', 'waiting', 'rejected')",
                [now()],
            )?;
            c.execute(
                "DELETE FROM users WHERE at < ?1 AND NOT EXISTS
                 (SELECT 1 FROM connections n WHERE n.user_id = users.user_id)",
                [now() - DAY],
            )?;
            // Connections and self-registered apps that can no longer be used.
            c.execute(
                "DELETE FROM connections WHERE consented < ?1 - 3600
                 AND NOT EXISTS (SELECT 1 FROM tokens t WHERE t.connection = connections.id)
                 AND NOT EXISTS (SELECT 1 FROM codes o WHERE o.connection = connections.id)
                 AND NOT EXISTS (SELECT 1 FROM plans p WHERE p.connection = connections.id)",
                [now()],
            )?;
            c.execute(
                "DELETE FROM clients WHERE created < ?1
                 AND NOT EXISTS (SELECT 1 FROM connections n WHERE n.client_id = clients.id)",
                [now() - DAY],
            )?;
            Ok(())
        })
    }

    /// Returns false when too many clients registered recently.
    pub fn add_client(&self, client: &Client) -> Result<bool> {
        let uris = serde_json::to_string(&client.redirect_uris)?;
        self.with(|c| {
            let recent: i64 = c.query_row(
                "SELECT count(*) FROM clients WHERE created > ?1 - 3600",
                [now()],
                |r| r.get(0),
            )?;
            if recent >= 5000 {
                return Ok(false);
            }
            c.execute(
                "INSERT INTO clients VALUES (?1, ?2, ?3, ?4)",
                params![client.id, client.name, uris, now()],
            )?;
            Ok(true)
        })
    }

    pub fn client(&self, id: &str) -> Result<Option<Client>> {
        self.with(|c| {
            c.query_row(
                "SELECT id, name, redirect_uris FROM clients WHERE id = ?1",
                [id],
                |r| {
                    Ok(Client {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        redirect_uris: json(r.get(2)?),
                    })
                },
            )
            .optional()
        })
    }

    /// Returns false when far too many logins are open already.
    pub fn start_login(&self, id: &str, browser: &str, login: &Login) -> Result<bool> {
        self.with(|c| {
            // Approvals, the panel and apps are counted apart, so that none can block the others.
            let open: i64 = c.query_row(
                "SELECT count(*) FROM logins WHERE CASE WHEN ?1 IN ('', ?2) THEN client_id = ?1
                 ELSE client_id NOT IN ('', ?2) END",
                [&login.client_id, PANEL],
                |r| r.get(0),
            )?;
            if open >= 20_000 {
                return Ok(false);
            }
            c.execute(
                "INSERT INTO logins (id, browser, csrf, client_id, client_name, redirect_uri, state, challenge, scope, expires, stage)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![hash(id), hash(browser), login.csrf, login.client_id, login.client_name,
                    login.redirect_uri, login.state, login.challenge, login.scope, now() + LOGIN_TTL, login.stage],
            )?;
            Ok(true)
        })
    }

    /// Finds a login and moves it from one stage to the next. Each step works once,
    /// and only in the browser that started it.
    pub fn advance_login(&self, id: &str, browser: &str, stage: i64) -> Result<Option<Login>> {
        self.with(|c| {
            let changed = c.execute(
                "UPDATE logins SET stage = stage + 1
                 WHERE id = ?1 AND browser = ?2 AND stage = ?3 AND expires > ?4",
                params![hash(id), hash(browser), stage, now()],
            )?;
            if changed == 0 {
                return Ok(None);
            }
            read_login(c, id)
        })
    }

    pub fn login(&self, id: &str, browser: &str) -> Result<Option<Login>> {
        self.with(|c| {
            let ok: bool = c.query_row(
                "SELECT EXISTS(SELECT 1 FROM logins WHERE id = ?1 AND browser = ?2 AND expires > ?3)",
                params![hash(id), hash(browser), now()],
                |r| r.get(0),
            )?;
            if ok { read_login(c, id) } else { Ok(None) }
        })
    }

    pub fn identify_login(&self, id: &str, user: &str, guilds: &[(String, String)]) -> Result<()> {
        let guilds = serde_json::to_string(guilds)?;
        self.with(|c| {
            c.execute(
                "UPDATE logins SET user_id = ?2, guilds = ?3 WHERE id = ?1",
                params![hash(id), user, guilds],
            )?;
            Ok(())
        })
    }

    /// Stores the consent and returns a one-time authorization code.
    pub fn connect(
        &self,
        login: &Login,
        user: &str,
        guilds: &[String],
        scope: &str,
    ) -> Result<String> {
        let code = secret();
        let guilds = serde_json::to_string(guilds)?;
        self.with(|c| {
            c.execute(
                "INSERT INTO connections (user_id, client_id, client_name, scope, guilds, consented)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![user, login.client_id, login.client_name, scope, guilds, now()],
            )?;
            c.execute(
                "INSERT INTO codes (hash, connection, redirect_uri, challenge, expires) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![hash(&code), c.last_insert_rowid(), login.redirect_uri, login.challenge, now() + CODE_TTL],
            )?;
            Ok(())
        })?;
        Ok(code)
    }

    /// Exchanges a code. A second use of the same code ends the connection.
    pub fn redeem_code(
        &self,
        code: &str,
        client_id: &str,
        redirect_uri: &str,
        verifier: &str,
    ) -> Result<Option<Tokens>> {
        self.with(|c| {
            let row = c
                .query_row(
                    "SELECT o.connection, o.redirect_uri, o.challenge, o.expires, o.used, n.client_id
                     FROM codes o JOIN connections n ON n.id = o.connection
                     WHERE o.hash = ?1 AND n.revoked = 0",
                    [hash(code)],
                    |r| {
                        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?,
                            r.get::<_, i64>(3)?, r.get::<_, bool>(4)?, r.get::<_, String>(5)?))
                    },
                )
                .optional()?;
            let Some((connection, redirect, challenge, expires, used, client)) = row else {
                return Ok(None);
            };
            if client != client_id || redirect != redirect_uri || challenge != hash(verifier) {
                return Ok(None);
            }
            if used {
                revoke(c, connection)?;
                return Ok(None);
            }
            if expires < now() {
                return Ok(None);
            }
            c.execute("UPDATE codes SET used = 1 WHERE hash = ?1", [hash(code)])?;
            issue(c, connection).map(Some)
        })
    }

    /// Rotates a refresh token. Reusing an old one ends the connection.
    pub fn refresh(&self, token: &str, client_id: &str) -> Result<Option<Tokens>> {
        self.with(|c| {
            let row = c
                .query_row(
                    "SELECT t.connection, t.used FROM tokens t JOIN connections n ON n.id = t.connection
                     WHERE t.hash = ?1 AND t.kind = 'refresh' AND t.expires > ?2 AND n.revoked = 0 AND n.client_id = ?3",
                    params![hash(token), now(), client_id],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?)),
                )
                .optional()?;
            let Some((connection, used)) = row else {
                return Ok(None);
            };
            if used {
                revoke(c, connection)?;
                return Ok(None);
            }
            c.execute("UPDATE tokens SET used = 1 WHERE hash = ?1", [hash(token)])?;
            issue(c, connection).map(Some)
        })
    }

    pub fn revoke_token(&self, token: &str) -> Result<()> {
        self.with(|c| {
            let id: Option<i64> = c
                .query_row(
                    "SELECT connection FROM tokens WHERE hash = ?1",
                    [hash(token)],
                    |r| r.get(0),
                )
                .optional()?;
            id.map_or(Ok(()), |id| revoke(c, id))
        })
    }

    pub fn caller(&self, access_token: &str) -> Result<Option<Caller>> {
        self.with(|c| {
            c.query_row(
                "SELECT n.id, n.user_id, n.client_name, n.scope, n.guilds FROM tokens t JOIN connections n ON n.id = t.connection
                 WHERE t.hash = ?1 AND t.kind = 'access' AND t.expires > ?2 AND n.revoked = 0",
                params![hash(access_token), now()],
                read_caller,
            )
            .optional()
        })
    }

    /// The same person and app as before, unless the connection has been ended.
    pub fn caller_by_connection(&self, connection: i64) -> Result<Option<Caller>> {
        self.with(|c| {
            c.query_row(
                "SELECT id, user_id, client_name, scope, guilds FROM connections WHERE id = ?1 AND revoked = 0",
                [connection],
                read_caller,
            )
            .optional()
        })
    }

    pub fn set_2fa(&self, user: u64, on: bool) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT OR REPLACE INTO users VALUES (?1, ?2, ?3)",
                params![user.to_string(), on, now()],
            )?;
            Ok(())
        })
    }

    /// Whether the user had two-factor authentication when they last signed in.
    pub fn uses_2fa(&self, user: u64) -> Result<bool> {
        self.with(|c| {
            c.query_row(
                "SELECT EXISTS(SELECT 1 FROM users WHERE user_id = ?1 AND uses_2fa)",
                [user.to_string()],
                |r| r.get(0),
            )
        })
    }

    pub fn is_paused(&self, guild: u64) -> Result<bool> {
        self.with(|c| {
            c.query_row(
                "SELECT EXISTS(SELECT 1 FROM paused WHERE guild_id = ?1)",
                [guild.to_string()],
                |r| r.get(0),
            )
        })
    }

    pub fn set_paused(&self, guild: u64, user: u64, paused: bool) -> Result<()> {
        let (guild, user) = (guild.to_string(), user.to_string());
        self.with(|c| {
            if paused {
                c.execute(
                    "INSERT OR IGNORE INTO paused VALUES (?1, ?2, ?3)",
                    params![guild, user, now()],
                )?;
            } else {
                c.execute("DELETE FROM paused WHERE guild_id = ?1", [guild])?;
            }
            Ok(())
        })
    }

    pub fn record(
        &self,
        caller: &Caller,
        guild: u64,
        tool: &str,
        detail: &str,
        outcome: &str,
    ) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO actions (at, user_id, client_name, guild_id, tool, detail, outcome)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    now(),
                    caller.user_id.to_string(),
                    caller.client_name,
                    guild.to_string(),
                    tool,
                    detail,
                    outcome
                ],
            )?;
            Ok(())
        })
    }

    /// Adds a change of access to the history that AI changes are listed in.
    pub fn note(&self, guild: u64, user: u64, via: &str, detail: &str) -> Result<()> {
        let caller = Caller {
            connection: 0,
            user_id: user,
            client_name: via.into(),
            scope: String::new(),
            guilds: Vec::new(),
        };
        self.record(&caller, guild, "access", detail, "ok")
    }

    // ---------- a person's own connections ----------

    /// Apps that this user connected and that can still be used, the latest first.
    pub fn user_connections(&self, user: u64) -> Result<Vec<OwnConnection>> {
        self.with(|c| {
            c.prepare(
                "SELECT n.id, n.user_id, n.client_name, n.scope, n.guilds, n.consented,
                   (SELECT max(t.expires) FROM tokens t WHERE t.connection = n.id AND t.kind = 'refresh' AND t.used = 0) AS until, n.label
                 FROM connections n WHERE n.user_id = ?1 AND n.revoked = 0 AND until > ?2
                 ORDER BY until DESC LIMIT 50",
            )?
            .query_map(params![user.to_string(), now()], |r| {
                Ok(OwnConnection {
                    caller: read_caller(r)?,
                    connected: r.get(5)?,
                    // Apps get a new token about every 15 minutes while they are in use.
                    active: r.get::<_, i64>(6)? - REFRESH_TTL,
                    label: r.get(7)?,
                })
            })?
            .collect()
        })
    }

    pub fn update_connection(
        &self,
        id: i64,
        user: u64,
        guilds: &[u64],
        scope: &str,
    ) -> Result<bool> {
        let guilds: Vec<_> = guilds.iter().map(u64::to_string).collect();
        let guilds = serde_json::to_string(&guilds)?;
        self.with(|c| {
            Ok(c.execute(
                "UPDATE connections SET guilds = ?3, scope = ?4 WHERE id = ?1 AND user_id = ?2 AND revoked = 0",
                params![id, user.to_string(), guilds, scope],
            )? == 1)
        })
    }

    pub fn rename_connection(&self, id: i64, user: u64, label: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE connections SET label = ?3 WHERE id = ?1 AND user_id = ?2",
                params![id, user.to_string(), label],
            )?;
            Ok(())
        })
    }

    pub fn disconnect(&self, id: i64, user: u64) -> Result<bool> {
        self.with(|c| {
            Ok(c.execute(
                "UPDATE connections SET revoked = 1 WHERE id = ?1 AND user_id = ?2 AND revoked = 0",
                params![id, user.to_string()],
            )? == 1)
        })
    }

    /// Changes that wait for this user's approval.
    pub fn waiting_plans(&self, user: u64) -> Result<Vec<PlanRow>> {
        self.with(|c| {
            c.prepare(&format!(
                "SELECT {PLAN_COLUMNS} FROM plans WHERE user_id = ?1 AND status = 'waiting' AND expires > ?2
                 AND connection IN (SELECT id FROM connections WHERE revoked = 0) ORDER BY created DESC LIMIT 20"
            ))?
            .query_map(params![user.to_string(), now()], read_plan)?
            .collect()
        })
    }

    /// Changes that this user decided on, the latest first, with the time they were asked for.
    pub fn decided_plans(&self, user: u64) -> Result<Vec<(PlanRow, i64)>> {
        self.with(|c| {
            c.prepare(&format!(
                "SELECT {PLAN_COLUMNS}, created FROM plans WHERE user_id = ?1 AND risky = 1
                 AND status IN ('running', 'done', 'failed', 'rejected') ORDER BY created DESC LIMIT 20"
            ))?
            .query_map([user.to_string()], |r| Ok((read_plan(r)?, r.get(15)?)))?
            .collect()
        })
    }

    // ---------- access by others ----------

    pub fn grant(&self, guild: u64, user: u64) -> Result<Option<Grant>> {
        self.with(|c| {
            c.query_row(
                "SELECT user_id, level, granted_by, expires FROM grants WHERE guild_id = ?1 AND user_id = ?2",
                [guild.to_string(), user.to_string()],
                read_grant,
            )
            .optional()
        })
    }

    pub fn grants(&self, guild: u64) -> Result<Vec<Grant>> {
        self.with(|c| {
            c.prepare("SELECT user_id, level, granted_by, expires FROM grants WHERE guild_id = ?1 ORDER BY created")?
                .query_map([guild.to_string()], read_grant)?
                .collect()
        })
    }

    /// Servers where someone else gave this user access, whether or not it is still valid.
    pub fn granted_servers(&self, user: u64) -> Result<Vec<u64>> {
        self.with(|c| {
            c.prepare("SELECT guild_id FROM grants WHERE user_id = ?1")?
                .query_map([user.to_string()], |r| Ok(number(r.get(0)?)))?
                .collect()
        })
    }

    pub fn set_grant(&self, guild: u64, grant: &Grant) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT OR REPLACE INTO grants (guild_id, user_id, level, granted_by, created, expires)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![guild.to_string(), grant.user_id.to_string(), grant.level,
                    grant.granted_by.to_string(), now(), grant.expires],
            )?;
            Ok(())
        })
    }

    pub fn remove_grant(&self, guild: u64, user: u64) -> Result<bool> {
        self.with(|c| {
            Ok(c.execute(
                "DELETE FROM grants WHERE guild_id = ?1 AND user_id = ?2",
                [guild.to_string(), user.to_string()],
            )? > 0)
        })
    }

    /// A new owner takes over the access that the previous one gave.
    pub fn confirm_grants(&self, guild: u64, owner: u64) -> Result<usize> {
        self.with(|c| {
            c.execute(
                "UPDATE grants SET granted_by = ?2 WHERE guild_id = ?1 AND granted_by != ?2",
                [guild.to_string(), owner.to_string()],
            )
        })
    }

    pub fn clear_grants(&self, guild: u64) -> Result<()> {
        self.with(|c| {
            c.execute(
                "DELETE FROM grants WHERE guild_id = ?1",
                [guild.to_string()],
            )?;
            Ok(())
        })
    }

    /// Apps that may still act on a server: user and app name.
    pub fn connected_apps(&self, guild: u64) -> Result<Vec<(u64, String)>> {
        self.with(|c| {
            c.prepare(
                "SELECT DISTINCT n.user_id, n.client_name FROM connections n, json_each(n.guilds) g
                 WHERE g.value = ?1 AND n.revoked = 0
                 AND EXISTS (SELECT 1 FROM tokens t WHERE t.connection = n.id AND t.used = 0 AND t.expires > ?2)",
            )?
            .query_map(params![guild.to_string(), now()], |r| {
                Ok((number(r.get(0)?), r.get(1)?))
            })?
            .collect()
        })
    }

    pub fn disconnect_user(&self, user: u64) -> Result<usize> {
        self.with(|c| {
            c.execute(
                "UPDATE connections SET revoked = 1 WHERE user_id = ?1 AND revoked = 0",
                [user.to_string()],
            )
        })
    }

    pub fn message_reading(&self, guild: u64) -> Result<bool> {
        self.with(|c| {
            c.query_row(
                "SELECT EXISTS(SELECT 1 FROM message_reading WHERE guild_id = ?1)",
                [guild.to_string()],
                |r| r.get(0),
            )
        })
    }

    pub fn set_message_reading(&self, guild: u64, user: u64, on: bool) -> Result<()> {
        self.with(|c| {
            if on {
                c.execute(
                    "INSERT OR REPLACE INTO message_reading VALUES (?1, ?2, ?3)",
                    params![guild.to_string(), user.to_string(), now()],
                )?;
            } else {
                c.execute(
                    "DELETE FROM message_reading WHERE guild_id = ?1",
                    [guild.to_string()],
                )?;
            }
            Ok(())
        })
    }

    /// Deletes everything stored about a server, and takes it out of every connection.
    pub fn forget_server(&self, guild: u64) -> Result<()> {
        let id = guild.to_string();
        self.with(|c| {
            for table in [
                "grants",
                "actions",
                "plans",
                "snapshots",
                "paused",
                "message_reading",
                "interfaces",
                "interfaces_off",
                "requests",
            ] {
                c.execute(&format!("DELETE FROM {table} WHERE guild_id = ?1"), [&id])?;
            }
            c.execute(
                "UPDATE connections SET guilds =
                   (SELECT json_group_array(value) FROM json_each(connections.guilds) WHERE value != ?1)
                 WHERE EXISTS (SELECT 1 FROM json_each(connections.guilds) WHERE value = ?1)",
                [&id],
            )?;
            Ok(())
        })
    }

    pub fn recent_actions(&self, guild: u64, limit: u32) -> Result<Vec<Action>> {
        self.with(|c| {
            c.prepare(
                "SELECT at, user_id, client_name, detail, outcome FROM actions
                 WHERE guild_id = ?1 ORDER BY id DESC LIMIT ?2",
            )?
            .query_map(params![guild.to_string(), limit], |r| {
                Ok(Action {
                    at: r.get(0)?,
                    user_id: number(r.get(1)?),
                    client_name: r.get(2)?,
                    detail: r.get(3)?,
                    outcome: r.get(4)?,
                })
            })?
            .collect()
        })
    }

    // ---------- plans ----------

    /// Returns false when this user already has too many open plans for the server.
    pub fn add_plan(&self, plan: &PlanRow) -> Result<bool> {
        self.with(|c| {
            let open: i64 = c.query_row(
                "SELECT count(*) FROM plans WHERE guild_id = ?1 AND user_id = ?2
                 AND status IN ('preview', 'waiting', 'running') AND expires > ?3",
                params![plan.guild.to_string(), plan.user.to_string(), now()],
                |r| r.get(0),
            )?;
            let today: i64 = c.query_row(
                "SELECT count(*) FROM plans WHERE user_id = ?1 AND created > ?2",
                params![plan.user.to_string(), now() - DAY],
                |r| r.get(0),
            )?;
            if open >= 30 || today >= 2000 {
                return Ok(false);
            }
            c.execute(
                "INSERT INTO plans (id, connection, guild_id, user_id, client_name, status, risky, items, steps, created, expires)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![plan.id, plan.connection, plan.guild.to_string(), plan.user.to_string(),
                    plan.client_name, plan.status, plan.risky, plan.items, plan.steps, now(), plan.expires],
            )?;
            Ok(true)
        })
    }

    pub fn plan(&self, id: &str) -> Result<Option<PlanRow>> {
        self.with(|c| {
            c.query_row(
                &format!("SELECT {PLAN_COLUMNS} FROM plans WHERE id = ?1"),
                [id],
                read_plan,
            )
            .optional()
        })
    }

    pub fn running_plans(&self) -> Result<Vec<String>> {
        self.with(|c| {
            c.prepare("SELECT id FROM plans WHERE status = 'running' ORDER BY created")?
                .query_map([], |r| r.get(0))?
                .collect()
        })
    }

    /// Moves a plan from one status to another. Only one caller can win, so a plan runs once.
    pub fn claim_plan(&self, id: &str, from: &str, to: &str) -> Result<bool> {
        self.with(|c| {
            Ok(c.execute(
                "UPDATE plans SET status = ?3 WHERE id = ?1 AND status = ?2 AND expires > ?4",
                params![id, from, to, now()],
            )? == 1)
        })
    }

    pub fn start_step(&self, id: &str, step: usize) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE plans SET current = ?2, step_at = ?3 WHERE id = ?1",
                params![id, step as i64, now()],
            )?;
            Ok(())
        })
    }

    pub fn save_results(&self, id: &str, results: &str) -> Result<()> {
        self.with(|c| {
            c.execute("UPDATE plans SET results = ?2 WHERE id = ?1", [id, results])?;
            Ok(())
        })
    }

    pub fn save_plan_roles(&self, id: &str, roles: &str) -> Result<()> {
        self.with(|c| {
            c.execute("UPDATE plans SET roles = ?2 WHERE id = ?1", [id, roles])?;
            Ok(())
        })
    }

    pub fn finish_plan(
        &self,
        id: &str,
        status: &str,
        error: Option<&str>,
        steps: &str,
    ) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE plans SET status = ?2, error = ?3, steps = ?4, items = '[]' WHERE id = ?1",
                params![id, status, error, steps],
            )?;
            Ok(())
        })
    }

    /// Whether one of this user's plans created the thing with this ID, in the last 30 days.
    pub fn was_created_by(&self, guild: u64, user: u64, id: u64) -> Result<bool> {
        self.with(|c| {
            c.query_row(
                "SELECT EXISTS(SELECT 1 FROM plans, json_each(plans.results) r
                 WHERE guild_id = ?1 AND user_id = ?2 AND r.value ->> 'id' = ?3)",
                [guild.to_string(), user.to_string(), id.to_string()],
                |r| r.get(0),
            )
        })
    }

    pub fn add_snapshot(&self, guild: u64, plan: &str, data: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO snapshots (guild_id, plan, at, data) VALUES (?1, ?2, ?3, ?4)",
                params![guild.to_string(), plan, now(), data],
            )?;
            c.execute(
                "DELETE FROM snapshots WHERE guild_id = ?1 AND id NOT IN
                 (SELECT id FROM snapshots WHERE guild_id = ?1 ORDER BY id DESC LIMIT 20)",
                [guild.to_string()],
            )?;
            Ok(())
        })
    }

    pub fn snapshots(&self, guild: u64) -> Result<Vec<(i64, i64)>> {
        self.with(|c| {
            c.prepare("SELECT id, at FROM snapshots WHERE guild_id = ?1 ORDER BY id DESC")?
                .query_map([guild.to_string()], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect()
        })
    }

    pub fn snapshot(&self, guild: u64, id: i64) -> Result<Option<String>> {
        self.with(|c| {
            c.query_row(
                "SELECT data FROM snapshots WHERE guild_id = ?1 AND id = ?2",
                params![guild.to_string(), id],
                |r| r.get(0),
            )
            .optional()
        })
    }

    // ---------- people signed in on our own pages ----------

    pub fn start_session(&self, user: u64, name: &str) -> Result<String> {
        let token = secret();
        self.with(|c| {
            c.execute(
                "INSERT INTO signins VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    hash(&token),
                    user.to_string(),
                    name,
                    secret(),
                    now() + SESSION_TTL
                ],
            )?;
            Ok(())
        })?;
        Ok(token)
    }

    pub fn session(&self, token: &str) -> Result<Option<Session>> {
        self.with(|c| {
            c.query_row(
                "SELECT user_id, name, csrf FROM signins WHERE hash = ?1 AND expires > ?2",
                params![hash(token), now()],
                |r| {
                    Ok(Session {
                        user: number(r.get(0)?),
                        name: r.get(1)?,
                        csrf: r.get(2)?,
                    })
                },
            )
            .optional()
        })
    }

    pub fn end_session(&self, token: &str) -> Result<()> {
        self.with(|c| {
            c.execute("DELETE FROM signins WHERE hash = ?1", [hash(token)])?;
            Ok(())
        })
    }

    // ---------- interfaces ----------

    /// Adds an interface, or changes an existing one. It stays with the person who made it.
    pub fn save_interface(&self, guild: u64, row: &InterfaceRow) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO interfaces VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT (guild_id, message_id) DO UPDATE SET
                 title = excluded.title, design = excluded.design, controls = excluded.controls, at = excluded.at",
                params![
                    guild.to_string(),
                    row.message.to_string(),
                    row.channel.to_string(),
                    row.user.to_string(),
                    row.title,
                    row.design,
                    row.controls,
                    now()
                ],
            )?;
            Ok(())
        })
    }

    pub fn interface(&self, guild: u64, message: u64) -> Result<Option<InterfaceRow>> {
        self.with(|c| {
            c.query_row(
                "SELECT message_id, channel_id, user_id, title, design, controls FROM interfaces
                 WHERE guild_id = ?1 AND message_id = ?2",
                [guild.to_string(), message.to_string()],
                read_interface,
            )
            .optional()
        })
    }

    pub fn interfaces(&self, guild: u64) -> Result<Vec<InterfaceRow>> {
        self.with(|c| {
            c.prepare(
                "SELECT message_id, channel_id, user_id, title, design, controls FROM interfaces
                 WHERE guild_id = ?1 ORDER BY rowid",
            )?
            .query_map([guild.to_string()], read_interface)?
            .collect()
        })
    }

    pub fn delete_interface(&self, guild: u64, message: u64) -> Result<()> {
        self.with(|c| {
            c.execute(
                "DELETE FROM interfaces WHERE guild_id = ?1 AND message_id = ?2",
                [guild.to_string(), message.to_string()],
            )?;
            Ok(())
        })
    }

    /// Whether members' clicks are ignored in a server for now.
    pub fn interfaces_off(&self, guild: u64) -> Result<bool> {
        self.with(|c| {
            c.query_row(
                "SELECT EXISTS(SELECT 1 FROM interfaces_off WHERE guild_id = ?1)",
                [guild.to_string()],
                |r| r.get(0),
            )
        })
    }

    pub fn set_interfaces_off(&self, guild: u64, user: u64, off: bool) -> Result<()> {
        self.with(|c| {
            if off {
                c.execute(
                    "INSERT OR REPLACE INTO interfaces_off VALUES (?1, ?2, ?3)",
                    params![guild.to_string(), user.to_string(), now()],
                )?;
            } else {
                c.execute(
                    "DELETE FROM interfaces_off WHERE guild_id = ?1",
                    [guild.to_string()],
                )?;
            }
            Ok(())
        })
    }

    /// Remembers a request before it is sent. None if the member already has the same one open.
    pub fn add_request(&self, guild: u64, new: &NewRequest) -> Result<Option<i64>> {
        self.with(|c| {
            let added = c.execute(
                "INSERT INTO requests (guild_id, interface_id, name, user_id, ticket, staff, roles, created, changed, transcript)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?9) ON CONFLICT DO NOTHING",
                params![
                    guild.to_string(),
                    new.interface.to_string(),
                    new.name,
                    new.user.to_string(),
                    new.ticket,
                    ids(new.staff),
                    ids(new.roles),
                    now(),
                    new.transcript.map(|c| c.to_string())
                ],
            )?;
            Ok((added == 1).then(|| c.last_insert_rowid()))
        })
    }

    /// Where Discord put it.
    pub fn place_request(&self, id: i64, channel: u64, message: u64) -> Result<()> {
        self.with(|c| {
            c.execute(
                "UPDATE requests SET channel_id = ?2, message_id = ?3 WHERE id = ?1",
                params![id, channel.to_string(), message.to_string()],
            )?;
            Ok(())
        })
    }

    /// Moves a request from one state to another. False if someone else was faster.
    pub fn end_request(&self, id: i64, from: &str, to: &str, reason: Option<&str>) -> Result<bool> {
        self.with(|c| {
            // Going back to open fails if the member has sent a new one meanwhile.
            let done = c.execute(
                "UPDATE OR IGNORE requests SET state = ?3, reason = ?4, changed = ?5 WHERE id = ?1 AND state = ?2",
                params![id, from, to, reason, now()],
            )?;
            Ok(done == 1)
        })
    }

    /// Hands an open ticket from one staff member, or nobody, to another. False if that changed
    /// meanwhile.
    pub fn claim_request(&self, id: i64, from: Option<u64>, to: Option<u64>) -> Result<bool> {
        self.with(|c| {
            let done = c.execute(
                "UPDATE requests SET claimed_by = ?3 WHERE id = ?1 AND claimed_by IS ?2 AND state = 'open'",
                params![id, from.map(|u| u.to_string()), to.map(|u| u.to_string())],
            )?;
            Ok(done == 1)
        })
    }

    /// The copy of the conversation is there, or the staff know that it is not.
    pub fn end_transcript(&self, id: i64) -> Result<()> {
        self.with(|c| {
            c.execute("UPDATE requests SET transcript = NULL WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    pub fn request(&self, guild: u64, id: i64) -> Result<Option<RequestRow>> {
        self.with(|c| {
            c.query_row(
                &format!("{REQUEST} WHERE id = ?1 AND guild_id = ?2"),
                params![id, guild.to_string()],
                read_request,
            )
            .optional()
        })
    }

    /// The member's latest request from one control. An open one comes first.
    pub fn last_request(
        &self,
        guild: u64,
        interface: u64,
        name: &str,
        user: u64,
    ) -> Result<Option<RequestRow>> {
        self.with(|c| {
            c.query_row(
                &format!(
                    "{REQUEST} WHERE guild_id = ?1 AND interface_id = ?2 AND name = ?3 AND user_id = ?4
                     ORDER BY state = 'open' DESC, id DESC LIMIT 1"
                ),
                params![guild.to_string(), interface.to_string(), name, user.to_string()],
                read_request,
            )
            .optional()
        })
    }

    // ---------- backups ----------

    /// Writes a complete, consistent copy of the database.
    pub fn backup(&self, path: &str) -> Result<()> {
        let conn = self.0.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute("VACUUM INTO ?1", [path])?;
        Ok(())
    }

    /// Row counts for /metrics.
    pub fn counts(&self) -> Result<Vec<(&'static str, i64)>> {
        self.with(|c| {
            [
                (
                    "connections_active",
                    "SELECT count(*) FROM connections WHERE revoked = 0",
                ),
                ("grants", "SELECT count(*) FROM grants"),
                ("interfaces", "SELECT count(*) FROM interfaces"),
                (
                    "requests_open",
                    "SELECT count(*) FROM requests WHERE state = 'open'",
                ),
                (
                    "plans_running",
                    "SELECT count(*) FROM plans WHERE status = 'running'",
                ),
                (
                    "plans_waiting",
                    "SELECT count(*) FROM plans WHERE status = 'waiting'",
                ),
                (
                    "plans_failed_total",
                    "SELECT count(*) FROM plans WHERE status = 'failed'",
                ),
            ]
            .into_iter()
            .map(|(name, sql)| Ok((name, c.query_row(sql, [], |r| r.get(0))?)))
            .collect()
        })
    }
}

fn number(text: String) -> u64 {
    text.parse().unwrap_or(0)
}

fn read_caller(r: &rusqlite::Row) -> rusqlite::Result<Caller> {
    let guilds: Vec<String> = json(r.get(4)?);
    Ok(Caller {
        connection: r.get(0)?,
        user_id: number(r.get(1)?),
        client_name: r.get(2)?,
        scope: r.get(3)?,
        guilds: guilds.iter().filter_map(|g| g.parse().ok()).collect(),
    })
}

fn read_grant(r: &rusqlite::Row) -> rusqlite::Result<Grant> {
    Ok(Grant {
        user_id: number(r.get(0)?),
        level: r.get(1)?,
        granted_by: number(r.get(2)?),
        expires: r.get(3)?,
    })
}

fn read_interface(r: &rusqlite::Row) -> rusqlite::Result<InterfaceRow> {
    Ok(InterfaceRow {
        message: number(r.get(0)?),
        channel: number(r.get(1)?),
        user: number(r.get(2)?),
        title: r.get(3)?,
        design: r.get(4)?,
        controls: r.get(5)?,
    })
}

fn ids(list: &[u64]) -> String {
    let list: Vec<_> = list.iter().map(u64::to_string).collect();
    list.join(",")
}

fn read_ids(text: String) -> Vec<u64> {
    text.split(',').filter_map(|i| i.parse().ok()).collect()
}

fn read_request(r: &rusqlite::Row) -> rusqlite::Result<RequestRow> {
    let place = |text: Option<String>| text.map(number);
    Ok(RequestRow {
        id: r.get(0)?,
        server: number(r.get(1)?),
        name: r.get(2)?,
        user: number(r.get(3)?),
        ticket: r.get(4)?,
        staff: read_ids(r.get(5)?),
        roles: read_ids(r.get(6)?),
        channel: place(r.get(7)?),
        message: place(r.get(8)?),
        state: r.get(9)?,
        reason: r.get(10)?,
        created: r.get(11)?,
        claimed_by: place(r.get(12)?),
        transcript: place(r.get(13)?),
    })
}

fn read_plan(r: &rusqlite::Row) -> rusqlite::Result<PlanRow> {
    Ok(PlanRow {
        id: r.get(0)?,
        connection: r.get(1)?,
        guild: number(r.get(2)?),
        user: number(r.get(3)?),
        client_name: r.get(4)?,
        status: r.get(5)?,
        risky: r.get(6)?,
        items: r.get(7)?,
        steps: r.get(8)?,
        results: r.get(9)?,
        current: r.get(10)?,
        step_at: r.get(11)?,
        error: r.get(12)?,
        roles: r.get(13)?,
        expires: r.get(14)?,
    })
}

const PLAN_COLUMNS: &str = "id, connection, guild_id, user_id, client_name, status, risky, items, steps, results, current, step_at, error, roles, expires";

fn json<T: serde::de::DeserializeOwned + Default>(text: String) -> T {
    serde_json::from_str(&text).unwrap_or_default()
}

fn read_login(c: &Transaction, id: &str) -> rusqlite::Result<Option<Login>> {
    c.query_row(
        "SELECT csrf, stage, client_id, client_name, redirect_uri, state, challenge, scope, user_id, guilds
         FROM logins WHERE id = ?1",
        [hash(id)],
        |r| {
            Ok(Login {
                csrf: r.get(0)?,
                stage: r.get(1)?,
                client_id: r.get(2)?,
                client_name: r.get(3)?,
                redirect_uri: r.get(4)?,
                state: r.get(5)?,
                challenge: r.get(6)?,
                scope: r.get(7)?,
                user_id: r.get(8)?,
                guilds: json(r.get::<_, Option<String>>(9)?.unwrap_or_default()),
            })
        },
    )
    .optional()
}

fn revoke(c: &Transaction, connection: i64) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE connections SET revoked = 1 WHERE id = ?1",
        [connection],
    )?;
    Ok(())
}

fn issue(c: &Transaction, connection: i64) -> rusqlite::Result<Tokens> {
    let (access, refresh) = (secret(), secret());
    for (token, kind, ttl) in [
        (&access, "access", ACCESS_TTL),
        (&refresh, "refresh", REFRESH_TTL),
    ] {
        c.execute(
            "INSERT INTO tokens (hash, connection, kind, expires) VALUES (?1, ?2, ?3, ?4)",
            params![hash(token), connection, kind, now() + ttl],
        )?;
    }
    let scope = c.query_row(
        "SELECT scope FROM connections WHERE id = ?1",
        [connection],
        |r| r.get(0),
    )?;
    Ok(Tokens {
        access,
        refresh,
        scope,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_databases_keep_their_tickets() {
        let path = std::env::temp_dir().join(format!("guildwright-{}.db", secret()));
        let path = path.to_str().unwrap();
        let before = SCHEMA.to_owned()
            + "INSERT INTO requests (guild_id, interface_id, name, user_id, ticket, staff, roles, channel_id, message_id, created, changed)
               VALUES ('1', '2', 'Help', '3', 1, '4,5', '', '6', '7', 0, 0);";
        for later in ["claimed_by", "transcript"] {
            assert!(!before.contains(later), "it was added later");
        }
        Connection::open(path)
            .unwrap()
            .execute_batch(&before)
            .unwrap();
        for _ in 0..2 {
            let db = Db::open(path).unwrap();
            let row = db.last_request(1, 2, "Help", 3).unwrap().unwrap();
            assert_eq!((&*row.staff, row.channel), (&[4, 5][..], Some(6)));
            assert_eq!(row.transcript, None);
            assert!(db.claim_request(row.id, row.claimed_by, Some(9)).unwrap());
            let row = db.request(1, row.id).unwrap().unwrap();
            assert_eq!(row.claimed_by, Some(9));
        }
        for end in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{path}{end}"));
        }
    }
}
