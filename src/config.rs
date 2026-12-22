use crate::discord::Need;
use anyhow::{Context, Result, bail};
use url::Url;

pub struct Config {
    /// Public origin, without a trailing slash.
    pub public_url: String,
    pub bind: String,
    pub database_path: String,
    pub client_id: u64,
    pub client_secret: String,
    pub public_key: Vec<u8>,
    pub bot_token: String,
    pub shard_count: Option<u32>,
    /// Shown on the privacy page, so that people can report problems.
    pub contact: Option<String>,
    /// Lets server owners allow AI apps to read messages. Off unless whoever runs the service
    /// wants it: it sends what members write to an AI service.
    pub message_reading: bool,
    /// Folder for daily database backups.
    pub backup_path: Option<String>,
    /// Address of a fake Discord for tests. Loopback only.
    pub test_discord: Option<String>,
}

fn var(name: &str) -> Result<String> {
    std::env::var(name)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .with_context(|| format!("{name} is not set (see .env.example)"))
}

fn optional(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

pub fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(d)) => d == "localhost",
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let public_url = var("PUBLIC_URL")?.trim_end_matches('/').to_owned();
        let parsed = Url::parse(&public_url).context("PUBLIC_URL is not a valid URL")?;
        if parsed.scheme() != "https" && !is_loopback(&parsed) {
            bail!("PUBLIC_URL must use https unless it is localhost");
        }
        if parsed.path() != "/" || parsed.query().is_some() {
            bail!("PUBLIC_URL must be an origin without a path, such as https://mcp.example.com");
        }
        let test_discord = std::env::var("DISCORD_TEST_URL").ok();
        if let Some(url) = &test_discord
            && !is_loopback(&Url::parse(url)?)
        {
            bail!("DISCORD_TEST_URL may only point at this computer");
        }
        let shard_count = match std::env::var("SHARD_COUNT").ok().filter(|v| !v.is_empty()) {
            Some(v) => match v.parse()? {
                0 => bail!("SHARD_COUNT must be at least 1"),
                n => Some(n),
            },
            None => None,
        };
        let public_key = decode_hex(&var("DISCORD_PUBLIC_KEY")?)
            .filter(|k| k.len() == 32)
            .context("DISCORD_PUBLIC_KEY must be 64 hex characters")?;
        Ok(Self {
            public_url,
            bind: std::env::var("BIND").unwrap_or_else(|_| "127.0.0.1:8080".into()),
            database_path: std::env::var("DATABASE_PATH")
                .unwrap_or_else(|_| "guildwright.db".into()),
            client_id: var("DISCORD_CLIENT_ID")?
                .parse()
                .ok()
                .filter(|id| *id != 0)
                .context("DISCORD_CLIENT_ID must be a number")?,
            client_secret: var("DISCORD_CLIENT_SECRET")?,
            public_key,
            bot_token: var("DISCORD_BOT_TOKEN")?,
            shard_count,
            contact: optional("CONTACT"),
            message_reading: optional("ALLOW_MESSAGE_READING").as_deref() == Some("true"),
            backup_path: optional("BACKUP_PATH"),
            test_discord,
        })
    }

    /// Every permission an app can ask for. Which ones it gets is the user's choice.
    pub fn scopes(&self) -> Vec<&'static str> {
        Need::ALL
            .into_iter()
            .filter(|n| self.message_reading || *n != Need::ReadMessages)
            .map(Need::scope)
            .collect()
    }

    pub fn mcp_url(&self) -> String {
        format!("{}/mcp", self.public_url)
    }

    pub fn panel_url(&self) -> String {
        format!("{}/panel", self.public_url)
    }

    pub fn is_https(&self) -> bool {
        self.public_url.starts_with("https://")
    }

    /// Everything documented by Discord except Administrator.
    pub fn install_url(&self) -> String {
        format!(
            "https://discord.com/oauth2/authorize?client_id={}&scope=bot+applications.commands&permissions=8866461766385655",
            self.client_id
        )
    }
}

pub fn decode_hex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if !s.is_ascii() || !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}
