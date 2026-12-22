//! Compact server data (only the fields we use) and Discord's permission rules.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::cmp::Reverse;

/// Discord sends IDs and permissions as text; we keep them as numbers.
mod text {
    use super::*;
    pub fn serialize<S: Serializer>(v: &u64, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(v)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Either {
            Text(Box<str>),
            Number(u64),
        }
        match Either::deserialize(d)? {
            Either::Text(t) => t.parse().map_err(serde::de::Error::custom),
            Either::Number(n) => Ok(n),
        }
    }
}

/// For other modules that read a single ID.
pub fn id<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    text::deserialize(d)
}

mod text_opt {
    use super::*;
    pub fn serialize<S: Serializer>(v: &Option<u64>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(v) => s.collect_str(v),
            None => s.serialize_none(),
        }
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
        #[derive(Deserialize)]
        struct Id(#[serde(with = "text")] u64);
        Ok(Option::<Id>::deserialize(d)?.map(|i| i.0))
    }
}

mod text_list {
    use super::*;
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u64>, D::Error> {
        #[derive(Deserialize)]
        struct Id(#[serde(with = "text")] u64);
        Ok(Vec::<Id>::deserialize(d)?
            .into_iter()
            .map(|i| i.0)
            .collect())
    }
}

fn or_default<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(
    d: D,
) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Overwrite {
    #[serde(with = "text")]
    pub id: u64,
    /// 0 is a role, 1 is a member.
    #[serde(rename = "type")]
    pub kind: u8,
    #[serde(with = "text")]
    pub allow: u64,
    #[serde(with = "text")]
    pub deny: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Channel {
    #[serde(with = "text")]
    pub id: u64,
    #[serde(rename = "type")]
    pub kind: u8,
    #[serde(default, deserialize_with = "or_default")]
    pub name: Box<str>,
    #[serde(default)]
    pub topic: Option<Box<str>>,
    #[serde(default, with = "text_opt")]
    pub parent_id: Option<u64>,
    #[serde(default, deserialize_with = "or_default")]
    pub position: i32,
    #[serde(default, deserialize_with = "or_default")]
    pub permission_overwrites: Box<[Overwrite]>,
    #[serde(default, deserialize_with = "or_default")]
    pub flags: u32,
}

pub mod kind {
    pub const TEXT: u8 = 0;
    pub const VOICE: u8 = 2;
    pub const CATEGORY: u8 = 4;
    pub const ANNOUNCEMENT: u8 = 5;
    pub const PRIVATE_THREAD: u8 = 12;
    pub const STAGE: u8 = 13;
    pub const FORUM: u8 = 15;
    pub const MEDIA: u8 = 16;

    pub fn name(kind: u8) -> &'static str {
        match kind {
            TEXT => "text",
            VOICE => "voice",
            CATEGORY => "category",
            ANNOUNCEMENT => "announcement",
            10 => "announcement_thread",
            11 => "public_thread",
            PRIVATE_THREAD => "private_thread",
            STAGE => "stage",
            FORUM => "forum",
            MEDIA => "media",
            _ => "other",
        }
    }
}

impl Channel {
    /// Discord marks channels the bot may not view with this flag and blanks their details.
    pub fn is_obfuscated(&self) -> bool {
        self.flags & (1 << 17) != 0
    }
    pub fn is_thread(&self) -> bool {
        (10..=12).contains(&self.kind)
    }
    pub fn is_voice(&self) -> bool {
        matches!(self.kind, kind::VOICE | kind::STAGE)
    }
    pub fn overwrite(&self, id: u64) -> Option<&Overwrite> {
        self.permission_overwrites.iter().find(|o| o.id == id)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Role {
    #[serde(with = "text")]
    pub id: u64,
    pub name: Box<str>,
    #[serde(with = "text")]
    pub permissions: u64,
    #[serde(default)]
    pub position: i32,
    #[serde(default)]
    pub color: u32,
    #[serde(default)]
    pub hoist: bool,
    #[serde(default)]
    pub mentionable: bool,
    /// Belongs to a bot or integration; cannot be assigned or deleted.
    #[serde(default)]
    pub managed: bool,
}

/// Position in the hierarchy. With equal positions, the older role is higher.
pub type Rank = (i32, Reverse<u64>);

impl Role {
    pub fn rank(&self) -> Rank {
        (self.position, Reverse(self.id))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub description: Option<Box<str>>,
    #[serde(default, deserialize_with = "or_default")]
    pub verification_level: u8,
    #[serde(default, deserialize_with = "or_default")]
    pub default_message_notifications: u8,
    #[serde(default, deserialize_with = "or_default")]
    pub explicit_content_filter: u8,
    /// 1 if moderators need two-factor authentication.
    #[serde(default, deserialize_with = "or_default")]
    pub mfa_level: u8,
    #[serde(default, deserialize_with = "or_default")]
    pub afk_timeout: u32,
    #[serde(default, with = "text_opt")]
    pub afk_channel_id: Option<u64>,
    #[serde(default, with = "text_opt")]
    pub system_channel_id: Option<u64>,
    #[serde(default, with = "text_opt")]
    pub rules_channel_id: Option<u64>,
    #[serde(default, with = "text_opt")]
    pub public_updates_channel_id: Option<u64>,
    #[serde(default, with = "text_opt")]
    pub safety_alerts_channel_id: Option<u64>,
    #[serde(default)]
    pub preferred_locale: Box<str>,
    #[serde(default, deserialize_with = "or_default")]
    pub premium_tier: u8,
    #[serde(default, deserialize_with = "or_default")]
    pub premium_progress_bar_enabled: bool,
    #[serde(default, deserialize_with = "or_default")]
    pub features: Box<[Box<str>]>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Server {
    #[serde(with = "text")]
    pub id: u64,
    pub name: Box<str>,
    #[serde(with = "text")]
    pub owner_id: u64,
    #[serde(default, skip_serializing)]
    pub icon: Option<Box<str>>,
    #[serde(flatten)]
    pub settings: Settings,
    #[serde(default)]
    pub roles: Vec<Role>,
    #[serde(default)]
    pub channels: Vec<Channel>,
}

impl Server {
    pub fn channel(&self, id: u64) -> Option<&Channel> {
        self.channels.iter().find(|c| c.id == id)
    }
    pub fn role(&self, id: u64) -> Option<&Role> {
        self.roles.iter().find(|r| r.id == id)
    }

    /// What a role adds in single channels to what everyone may do there. A role without
    /// permissions of its own can still be powerful through them.
    pub fn powers(&self, role: &Role) -> Powers<'_> {
        let everyone = self.role(self.id).map_or(0, |r| r.permissions);
        let mut out = Powers::default();
        for channel in &self.channels {
            let allow = channel.overwrite(role.id).map_or(0, |o| o.allow);
            let shared = channel.overwrite(self.id);
            let normal = everyone & !shared.map_or(0, |o| o.deny) | shared.map_or(0, |o| o.allow);
            let more = allow & !normal;
            if more & perm::POWERFUL != 0 {
                out.channels.push((channel, more & perm::POWERFUL));
            }
            out.opened += usize::from(more & perm::VIEW_CHANNEL != 0);
        }
        out
    }
}

#[derive(Default)]
pub struct Powers<'a> {
    /// Channels where the role has powerful permissions, and which.
    pub channels: Vec<(&'a Channel, u64)>,
    /// Number of private channels it opens.
    pub opened: usize,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Member {
    #[serde(default, deserialize_with = "text_list::deserialize")]
    pub roles: Vec<u64>,
    #[serde(default)]
    pub communication_disabled_until: Option<Box<str>>,
}

// ---------- permissions ----------

pub mod perm {
    pub const KICK_MEMBERS: u64 = 1 << 1;
    pub const BAN_MEMBERS: u64 = 1 << 2;
    pub const ADMINISTRATOR: u64 = 1 << 3;
    pub const MANAGE_CHANNELS: u64 = 1 << 4;
    pub const MANAGE_GUILD: u64 = 1 << 5;
    pub const ADD_REACTIONS: u64 = 1 << 6;
    pub const VIEW_AUDIT_LOG: u64 = 1 << 7;
    pub const VIEW_CHANNEL: u64 = 1 << 10;
    pub const SEND_MESSAGES: u64 = 1 << 11;
    pub const MANAGE_MESSAGES: u64 = 1 << 13;
    pub const EMBED_LINKS: u64 = 1 << 14;
    pub const ATTACH_FILES: u64 = 1 << 15;
    pub const READ_MESSAGE_HISTORY: u64 = 1 << 16;
    pub const MENTION_EVERYONE: u64 = 1 << 17;
    pub const CONNECT: u64 = 1 << 20;
    pub const SPEAK: u64 = 1 << 21;
    pub const MUTE_MEMBERS: u64 = 1 << 22;
    pub const DEAFEN_MEMBERS: u64 = 1 << 23;
    pub const MOVE_MEMBERS: u64 = 1 << 24;
    pub const CREATE_INVITE: u64 = 1;
    pub const MANAGE_NICKNAMES: u64 = 1 << 27;
    pub const MANAGE_ROLES: u64 = 1 << 28;
    pub const MANAGE_WEBHOOKS: u64 = 1 << 29;
    pub const MANAGE_EXPRESSIONS: u64 = 1 << 30;
    pub const MANAGE_EVENTS: u64 = 1 << 33;
    pub const MANAGE_THREADS: u64 = 1 << 34;
    pub const CREATE_PUBLIC_THREADS: u64 = 1 << 35;
    pub const CREATE_PRIVATE_THREADS: u64 = 1 << 36;
    pub const SEND_IN_THREADS: u64 = 1 << 38;
    pub const MODERATE_MEMBERS: u64 = 1 << 40;
    pub const USE_SOUNDBOARD: u64 = 1 << 42;
    pub const SET_VOICE_STATUS: u64 = 1 << 48;
    pub const SEND_POLLS: u64 = 1 << 49;
    pub const PIN_MESSAGES: u64 = 1 << 51;

    /// Permissions that let someone take over, spy on or damage a server.
    pub const POWERFUL: u64 = KICK_MEMBERS
        | BAN_MEMBERS
        | ADMINISTRATOR
        | MANAGE_CHANNELS
        | MANAGE_GUILD
        | VIEW_AUDIT_LOG
        | MANAGE_MESSAGES
        | MENTION_EVERYONE
        | MUTE_MEMBERS
        | DEAFEN_MEMBERS
        | MOVE_MEMBERS
        | MANAGE_NICKNAMES
        | MANAGE_ROLES
        | MANAGE_WEBHOOKS
        | MANAGE_EXPRESSIONS
        | MANAGE_EVENTS
        | MANAGE_THREADS
        | MODERATE_MEMBERS;

    /// Discord withholds these from members without two-factor authentication, in servers that
    /// ask for it.
    pub const NEEDS_2FA: u64 = KICK_MEMBERS
        | BAN_MEMBERS
        | ADMINISTRATOR
        | MANAGE_CHANNELS
        | MANAGE_GUILD
        | MANAGE_MESSAGES
        | MANAGE_ROLES
        | MANAGE_WEBHOOKS
        | MANAGE_EXPRESSIONS
        | MANAGE_THREADS;

    pub const NAMES: [&str; 53] = [
        "CREATE_INSTANT_INVITE",
        "KICK_MEMBERS",
        "BAN_MEMBERS",
        "ADMINISTRATOR",
        "MANAGE_CHANNELS",
        "MANAGE_GUILD",
        "ADD_REACTIONS",
        "VIEW_AUDIT_LOG",
        "PRIORITY_SPEAKER",
        "STREAM",
        "VIEW_CHANNEL",
        "SEND_MESSAGES",
        "SEND_TTS_MESSAGES",
        "MANAGE_MESSAGES",
        "EMBED_LINKS",
        "ATTACH_FILES",
        "READ_MESSAGE_HISTORY",
        "MENTION_EVERYONE",
        "USE_EXTERNAL_EMOJIS",
        "VIEW_GUILD_INSIGHTS",
        "CONNECT",
        "SPEAK",
        "MUTE_MEMBERS",
        "DEAFEN_MEMBERS",
        "MOVE_MEMBERS",
        "USE_VAD",
        "CHANGE_NICKNAME",
        "MANAGE_NICKNAMES",
        "MANAGE_ROLES",
        "MANAGE_WEBHOOKS",
        "MANAGE_GUILD_EXPRESSIONS",
        "USE_APPLICATION_COMMANDS",
        "REQUEST_TO_SPEAK",
        "MANAGE_EVENTS",
        "MANAGE_THREADS",
        "CREATE_PUBLIC_THREADS",
        "CREATE_PRIVATE_THREADS",
        "USE_EXTERNAL_STICKERS",
        "SEND_MESSAGES_IN_THREADS",
        "USE_EMBEDDED_ACTIVITIES",
        "MODERATE_MEMBERS",
        "VIEW_CREATOR_MONETIZATION_ANALYTICS",
        "USE_SOUNDBOARD",
        "CREATE_GUILD_EXPRESSIONS",
        "CREATE_EVENTS",
        "USE_EXTERNAL_SOUNDS",
        "SEND_VOICE_MESSAGES",
        "",
        "SET_VOICE_CHANNEL_STATUS",
        "SEND_POLLS",
        "USE_EXTERNAL_APPS",
        "PIN_MESSAGES",
        "BYPASS_SLOWMODE",
    ];

    pub fn names(bits: u64) -> Vec<&'static str> {
        NAMES
            .iter()
            .enumerate()
            .filter(|(i, n)| bits & (1 << i) != 0 && !n.is_empty())
            .map(|(_, n)| *n)
            .collect()
    }

    pub fn parse(name: &str) -> Option<u64> {
        let name = name.trim().to_ascii_uppercase().replace([' ', '-'], "_");
        // Names shown in Discord's own settings, where they differ from the API.
        let name = match name.as_str() {
            "CREATE_INVITE" => "CREATE_INSTANT_INVITE",
            "MANAGE_SERVER" => "MANAGE_GUILD",
            "USE_SLASH_COMMANDS" => "USE_APPLICATION_COMMANDS",
            "MANAGE_EXPRESSIONS" => "MANAGE_GUILD_EXPRESSIONS",
            "TIMEOUT_MEMBERS" => "MODERATE_MEMBERS",
            other => other,
        };
        NAMES
            .iter()
            .position(|n| *n == name && !n.is_empty())
            .map(|i| 1 << i)
    }
}

/// What one member (the caller, the bot or anyone else) may do in a server.
#[derive(Clone, Debug)]
pub struct Actor {
    pub id: u64,
    pub owner: bool,
    pub roles: Vec<u64>,
    pub rank: Rank,
    /// Server-wide permissions.
    pub base: u64,
    pub muted: bool,
    /// Owner or administrator.
    all: bool,
    /// Permissions Discord withholds from this member.
    withheld: u64,
}

impl Actor {
    pub fn new(server: &Server, id: u64, member: &Member, now: i64) -> Self {
        let owner = server.owner_id == id;
        let mut base = server.role(server.id).map_or(0, |r| r.permissions);
        let mut rank = (0, Reverse(server.id));
        for role in member.roles.iter().filter_map(|r| server.role(*r)) {
            base |= role.permissions;
            rank = rank.max(role.rank());
        }
        let all = owner || base & perm::ADMINISTRATOR != 0;
        let muted = !all
            && member
                .communication_disabled_until
                .as_deref()
                .and_then(crate::time::parse)
                .is_some_and(|until| until > now);
        let mut actor = Self {
            id,
            owner,
            roles: member.roles.clone(),
            rank,
            base: if all { u64::MAX } else { base },
            muted,
            all,
            withheld: 0,
        };
        actor.base = actor.limit(actor.base);
        actor
    }

    fn limit(&self, bits: u64) -> u64 {
        if self.muted {
            bits & (perm::VIEW_CHANNEL | perm::READ_MESSAGE_HISTORY)
        } else {
            bits & !self.withheld
        }
    }

    /// In servers that ask for it, Discord ignores these permissions of members without
    /// two-factor authentication. The bot must not be a way around that.
    pub fn without_2fa(&mut self) {
        self.withheld = perm::NEEDS_2FA;
        self.base = self.limit(self.base);
    }

    pub fn lacks_2fa(&self, bits: u64) -> bool {
        self.withheld & bits != 0
    }

    pub fn has(&self, bits: u64) -> bool {
        self.base & bits == bits
    }

    /// Permissions in one channel. For a thread, pass its parent.
    pub fn within(&self, server: u64, channel: &Channel) -> u64 {
        if self.all {
            return self.limit(u64::MAX);
        }
        let mut bits = self.base;
        let mut apply = |allow: u64, deny: u64| bits = bits & !deny | allow;
        if let Some(o) = channel.overwrite(server) {
            apply(o.allow, o.deny);
        }
        let (mut allow, mut deny) = (0, 0);
        for o in &channel.permission_overwrites {
            if o.kind == 0 && o.id != server && self.roles.contains(&o.id) {
                allow |= o.allow;
                deny |= o.deny;
            }
        }
        apply(allow, deny);
        if let Some(o) = channel.overwrite(self.id) {
            apply(o.allow, o.deny);
        }
        if bits & perm::VIEW_CHANNEL == 0 {
            return 0;
        }
        // Without Connect, a voice channel cannot be managed either.
        if channel.is_voice() && bits & perm::CONNECT == 0 {
            bits &= !(perm::MANAGE_CHANNELS
                | perm::MANAGE_ROLES
                | perm::MOVE_MEMBERS
                | perm::MUTE_MEMBERS
                | perm::DEAFEN_MEMBERS
                | perm::SPEAK);
        }
        self.limit(bits)
    }

    /// Whether this member outranks a role or another member.
    pub fn above(&self, rank: Rank) -> bool {
        self.owner || self.rank > rank
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn server() -> Server {
        serde_json::from_value(json!({
            "id": "1", "name": "s", "owner_id": "99", "verification_level": null,
            "roles": [
                { "id": "1", "name": "@everyone", "permissions": perm::VIEW_CHANNEL.to_string(), "position": 0 },
                { "id": "2", "name": "mod", "permissions": (perm::MANAGE_ROLES | perm::MANAGE_CHANNELS).to_string(), "position": 5 },
                { "id": "3", "name": "admin", "permissions": "8", "position": 9 },
                { "id": "4", "name": "same", "permissions": "0", "position": 5 },
            ],
            "channels": [
                { "id": "10", "type": 0, "name": "private", "permission_overwrites": [
                    { "id": "1", "type": 0, "allow": "0", "deny": perm::VIEW_CHANNEL.to_string() },
                    { "id": "2", "type": 0, "allow": perm::VIEW_CHANNEL.to_string(), "deny": "0" },
                    { "id": "50", "type": 1, "allow": "0", "deny": perm::MANAGE_CHANNELS.to_string() },
                ] },
                { "id": "11", "type": 2, "name": null, "permission_overwrites": [
                    { "id": "1", "type": 0, "allow": "0", "deny": perm::CONNECT.to_string() } ] },
            ],
        }))
        .unwrap()
    }

    fn actor(server: &Server, id: u64, roles: &[u64]) -> Actor {
        let member = Member {
            roles: roles.to_vec(),
            communication_disabled_until: None,
        };
        Actor::new(server, id, &member, 0)
    }

    #[test]
    fn overwrites_apply_in_discords_order() {
        let s = server();
        let private = s.channel(10).unwrap();
        assert_eq!(
            actor(&s, 40, &[]).within(1, private),
            0,
            "hidden from everyone"
        );
        let m = actor(&s, 41, &[2]).within(1, private);
        assert!(m & perm::VIEW_CHANNEL != 0 && m & perm::MANAGE_CHANNELS != 0);
        let denied = actor(&s, 50, &[2]).within(1, private);
        assert!(denied & perm::VIEW_CHANNEL != 0 && denied & perm::MANAGE_CHANNELS == 0);
        assert_eq!(actor(&s, 42, &[3]).within(1, private), u64::MAX);
        assert_eq!(actor(&s, 99, &[]).within(1, private), u64::MAX);
        let voice = s.channel(11).unwrap();
        assert_eq!(
            actor(&s, 41, &[2]).within(1, voice) & perm::MANAGE_CHANNELS,
            0
        );
    }

    #[test]
    fn hierarchy() {
        let s = server();
        let m = actor(&s, 41, &[2]);
        assert!(
            !m.above(s.role(2).unwrap().rank()),
            "not above the own role"
        );
        assert!(
            m.above(s.role(4).unwrap().rank()),
            "newer role at the same position is lower"
        );
        assert!(!m.above(s.role(3).unwrap().rank()));
        assert!(actor(&s, 99, &[]).above(s.role(3).unwrap().rank()));
    }

    #[test]
    fn timed_out_members_can_only_look() {
        let s = server();
        let member = Member {
            roles: vec![2],
            communication_disabled_until: Some("2026-01-01T00:00:00.000000+00:00".into()),
        };
        let until = crate::time::parse("2026-01-01T00:00:00Z").unwrap();
        assert!(!Actor::new(&s, 41, &member, until - 1).has(perm::MANAGE_ROLES));
        assert!(Actor::new(&s, 41, &member, until + 1).has(perm::MANAGE_ROLES));
    }

    #[test]
    fn permission_names_round_trip() {
        for (i, name) in perm::NAMES
            .iter()
            .enumerate()
            .filter(|(_, n)| !n.is_empty())
        {
            assert_eq!(perm::parse(name), Some(1 << i));
        }
        assert_eq!(perm::parse("manage server"), Some(perm::MANAGE_GUILD));
        assert_eq!(perm::parse(""), None);
        assert_eq!(perm::names(perm::PIN_MESSAGES), ["PIN_MESSAGES"]);
        assert_eq!(
            perm::names(perm::SET_VOICE_STATUS),
            ["SET_VOICE_CHANNEL_STATUS"]
        );
    }
}
