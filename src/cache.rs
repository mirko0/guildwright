//! Servers, channels and roles as reported by the Gateway. Nothing about members or messages.

use crate::model::{Channel, Role, Server};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::{
    collections::HashMap,
    sync::{
        Arc, RwLock,
        atomic::{AtomicU64, Ordering},
    },
};

#[derive(Default)]
pub struct Cache {
    servers: RwLock<HashMap<u64, Arc<Server>>>,
    /// Counts changes, so that a slow REST answer never replaces something newer.
    changes: AtomicU64,
}

#[derive(Deserialize)]
struct Id(#[serde(deserialize_with = "crate::model::id")] u64);

#[derive(Deserialize)]
struct Removed {
    id: Id,
    #[serde(default)]
    unavailable: bool,
}

#[derive(Deserialize)]
struct RoleEvent {
    guild_id: Id,
    role: Option<Role>,
    role_id: Option<Id>,
}

#[derive(Deserialize)]
struct ChannelEvent {
    guild_id: Option<Id>,
    #[serde(flatten)]
    channel: Channel,
}

impl Cache {
    pub fn get(&self, id: u64) -> Option<Arc<Server>> {
        self.servers
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&id)
            .cloned()
    }

    /// Every server that this user owns.
    pub fn owned_by(&self, user: u64) -> Vec<Arc<Server>> {
        self.servers
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .filter(|s| s.owner_id == user)
            .cloned()
            .collect()
    }

    pub fn len(&self) -> usize {
        self.servers.read().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn version(&self) -> u64 {
        self.changes.load(Ordering::Acquire)
    }

    /// Stores a server read over REST, unless anything changed since `version`.
    pub fn fill(&self, server: &Server, version: u64) {
        let mut servers = self.servers.write().unwrap_or_else(|e| e.into_inner());
        if self.version() == version {
            servers.insert(server.id, Arc::new(server.clone()));
        }
    }

    /// Forgets a shard's servers. A fresh session sends them all again.
    pub fn clear_shard(&self, shard: u64, total: u64) {
        self.changes.fetch_add(1, Ordering::Release);
        self.servers
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|id, _| (id >> 22) % total != shard);
    }

    fn change(&self, id: u64, f: impl FnOnce(&mut Server)) {
        let mut servers = self.servers.write().unwrap_or_else(|e| e.into_inner());
        if let Some(server) = servers.get_mut(&id) {
            f(Arc::make_mut(server));
        }
    }

    /// Applies one Gateway event. Returns the server's ID when the bot was removed from it.
    pub fn apply(&self, event: &str, data: &RawValue) -> serde_json::Result<Option<u64>> {
        let json = data.get();
        self.changes.fetch_add(1, Ordering::Release);
        match event {
            "GUILD_CREATE" => {
                let removed: Removed = serde_json::from_str(json)?;
                if removed.unavailable {
                    return Ok(None);
                }
                let mut server: Server = serde_json::from_str(json)?;
                server.channels.shrink_to_fit();
                server.roles.shrink_to_fit();
                let mut servers = self.servers.write().unwrap_or_else(|e| e.into_inner());
                servers.insert(server.id, Arc::new(server));
            }
            "GUILD_UPDATE" => {
                let new: Server = serde_json::from_str(json)?;
                self.change(new.id, |s| {
                    let channels = std::mem::take(&mut s.channels);
                    *s = Server { channels, ..new };
                });
            }
            "GUILD_DELETE" => {
                let gone: Removed = serde_json::from_str(json)?;
                let mut servers = self.servers.write().unwrap_or_else(|e| e.into_inner());
                servers.remove(&gone.id.0);
                // "Unavailable" is an outage at Discord, not a removal.
                return Ok((!gone.unavailable).then_some(gone.id.0));
            }
            "CHANNEL_CREATE" | "CHANNEL_UPDATE" | "CHANNEL_DELETE" => {
                let e: ChannelEvent = serde_json::from_str(json)?;
                let Some(guild) = e.guild_id else {
                    return Ok(None);
                };
                self.change(guild.0, |s| {
                    s.channels.retain(|c| c.id != e.channel.id);
                    if event != "CHANNEL_DELETE" {
                        s.channels.push(e.channel);
                    }
                });
            }
            "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" | "GUILD_ROLE_DELETE" => {
                let e: RoleEvent = serde_json::from_str(json)?;
                self.change(e.guild_id.0, |s| {
                    let id = e.role.as_ref().map(|r| r.id).or(e.role_id.map(|r| r.0));
                    s.roles.retain(|r| Some(r.id) != id);
                    s.roles.extend(e.role);
                });
            }
            _ => {}
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(cache: &Cache, event: &str, json: &str) -> Option<u64> {
        cache
            .apply(event, &RawValue::from_string(json.into()).unwrap())
            .unwrap()
    }

    #[test]
    fn follows_events() {
        let cache = Cache::default();
        apply(
            &cache,
            "GUILD_CREATE",
            r#"{"id":"5","name":"a","owner_id":"1","roles":[{"id":"5","name":"@everyone","permissions":"0"}],"channels":[{"id":"7","type":0,"name":"x"}]}"#,
        );
        apply(
            &cache,
            "CHANNEL_UPDATE",
            r#"{"id":"7","type":0,"name":"y","guild_id":"5"}"#,
        );
        apply(
            &cache,
            "CHANNEL_CREATE",
            r#"{"id":"8","type":2,"name":"z","guild_id":"5"}"#,
        );
        apply(
            &cache,
            "GUILD_ROLE_CREATE",
            r#"{"guild_id":"5","role":{"id":"9","name":"r","permissions":"8"}}"#,
        );
        apply(
            &cache,
            "GUILD_UPDATE",
            r#"{"id":"5","name":"b","owner_id":"2","roles":[{"id":"5","name":"@everyone","permissions":"0"},{"id":"9","name":"r","permissions":"8"}]}"#,
        );
        let s = cache.get(5).unwrap();
        assert_eq!(
            (&*s.name, s.owner_id, s.channels.len(), s.roles.len()),
            ("b", 2, 2, 2)
        );
        assert_eq!(&*s.channel(7).unwrap().name, "y");
        apply(
            &cache,
            "GUILD_ROLE_DELETE",
            r#"{"guild_id":"5","role_id":"9"}"#,
        );
        apply(
            &cache,
            "CHANNEL_DELETE",
            r#"{"id":"7","type":0,"guild_id":"5"}"#,
        );
        let s = cache.get(5).unwrap();
        assert_eq!((s.channels.len(), s.roles.len()), (1, 1));
        // A REST answer that started before the last event must not win.
        let old = cache.version() - 1;
        cache.fill(
            &Server {
                name: "old".into(),
                ..(*s).clone()
            },
            old,
        );
        assert_eq!(&*cache.get(5).unwrap().name, "b");
        assert_eq!(
            apply(&cache, "GUILD_DELETE", r#"{"id":"5","unavailable":true}"#),
            None
        );
        assert_eq!(apply(&cache, "GUILD_DELETE", r#"{"id":"5"}"#), Some(5));
        assert_eq!(cache.len(), 0);
    }
}
