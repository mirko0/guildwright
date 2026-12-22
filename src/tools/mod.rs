//! The list of tools and what they share. Reads answer directly; writes become plan steps.

mod community;
mod core;
mod interfaces;
mod messages;
mod moderation;
mod requests;
#[cfg(test)]
mod tests;

use crate::{
    db::Caller,
    discord::{Access, App, Need, SharedApp, deny, explain, parse_id},
    model::{Channel, Overwrite, perm},
    plan::{self, Draft, Item},
};
use anyhow::Result;
use futures_util::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

pub type Read = for<'a> fn(&'a App, &'a Access, Value) -> BoxFuture<'a, Result<Value>>;
pub type Write = for<'a, 'b> fn(&'a mut Draft<'b>, Value) -> BoxFuture<'a, Result<()>>;
pub type Service = for<'a> fn(&'a SharedApp, &'a Caller, Value) -> BoxFuture<'a, Result<Value>>;

#[derive(Clone, Copy)]
pub enum Run {
    Read(Read),
    Write(Write),
    Service(Service),
}

pub struct Spec {
    pub name: &'static str,
    pub title: &'static str,
    pub about: &'static str,
    pub need: Need,
    pub destructive: bool,
    pub schema: fn() -> Value,
    pub run: Run,
}

/// `read!`, `write!` and `delete!` connect a name to a function and its argument type.
macro_rules! spec {
    ($kind:ident, $destructive:expr, $need:ident, $name:literal, $title:literal, $f:path, $args:ty, $about:literal) => {
        $crate::tools::Spec {
            name: $name,
            title: $title,
            about: $about,
            need: $crate::discord::Need::$need,
            destructive: $destructive,
            schema: $crate::tools::schema::<$args>,
            run: $crate::tools::spec!(@$kind $f, $args),
        }
    };
    (@Read $f:path, $args:ty) => {
        $crate::tools::Run::Read(|app, access, v| {
            Box::pin(async move { $f(app, access, $crate::tools::args::<$args>(v)?).await })
        })
    };
    (@Write $f:path, $args:ty) => {
        $crate::tools::Run::Write(|draft, v| {
            Box::pin(async move { $f(draft, $crate::tools::args::<$args>(v)?).await })
        })
    };
    (@Service $f:path, $args:ty) => {
        $crate::tools::Run::Service(|app, caller, v| {
            Box::pin(async move { $f(app, caller, $crate::tools::args::<$args>(v)?).await })
        })
    };
}
pub(crate) use spec;

pub fn args<T: DeserializeOwned + JsonSchema>(value: Value) -> Result<T> {
    // The placeholder character is ours alone.
    if value.to_string().contains("\\u0001") {
        return deny("Control characters are not allowed.");
    }
    // A misspelled field must not be dropped silently.
    if let Some(field) = unknown_field(&value, &schema::<T>()) {
        return deny(format!("Wrong arguments: there is no field \"{field}\"."));
    }
    serde_json::from_value(value).or_else(|e| deny(format!("Wrong arguments: {e}")))
}

fn unknown_field(value: &Value, schema: &Value) -> Option<String> {
    match value {
        Value::Object(map) => {
            let known = schema.get("properties")?.as_object()?;
            map.iter().find_map(|(key, value)| match known.get(key) {
                Some(schema) => unknown_field(value, schema),
                None => Some(key.clone()),
            })
        }
        Value::Array(list) => {
            let items = schema.get("items")?;
            list.iter().find_map(|v| unknown_field(v, items))
        }
        _ => None,
    }
}

pub fn schema<T: JsonSchema>() -> Value {
    let settings = schemars::generate::SchemaSettings::draft2020_12().with(|s| {
        s.meta_schema = None;
        s.inline_subschemas = true;
    });
    let mut value = settings
        .into_generator()
        .into_root_schema_for::<T>()
        .to_value();
    tidy(&mut value);
    value
}

/// Shortens schemas without changing what they accept: every tool costs the AI context.
fn tidy(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for key in ["title", "format", "default"] {
                if map.get(key).is_some_and(|v| !v.is_object())
                    || key == "default" && !map.contains_key("properties")
                {
                    map.remove(key);
                }
            }
            // An optional field may simply be left out, so "or null" says nothing new.
            if let Some(Value::Array(types)) = map.get_mut("type") {
                types.retain(|t| t != "null");
                if types.len() == 1 {
                    let only = types.remove(0);
                    map.insert("type".into(), only);
                }
            }
            if let Some(Value::Array(options)) = map.get_mut("anyOf") {
                options.retain(|o| o["type"] != "null");
                if options.len() == 1
                    && let Value::Object(only) = options.remove(0)
                {
                    map.remove("anyOf");
                    for (k, v) in only {
                        map.entry(k).or_insert(v);
                    }
                }
            }
            if let Some(Value::Array(options)) = map.get_mut("enum") {
                options.retain(|o| !o.is_null());
            }
            map.values_mut().for_each(tidy);
        }
        Value::Array(list) => list.iter_mut().for_each(tidy),
        _ => {}
    }
}

static ALL: LazyLock<Vec<Spec>> = LazyLock::new(|| {
    let mut all = service();
    all.extend(core::specs());
    all.extend(community::specs());
    all.extend(moderation::specs());
    all.extend(messages::specs());
    all.extend(interfaces::specs());
    all
});

pub fn all() -> &'static [Spec] {
    &ALL
}

pub fn find(name: &str) -> Option<&'static Spec> {
    ALL.iter().find(|s| s.name == name)
}

impl Spec {
    /// The input schema, including server_id where the tool works on one server.
    pub fn input(&self) -> Map<String, Value> {
        let Value::Object(mut schema) = (self.schema)() else {
            return Map::new();
        };
        if !matches!(self.run, Run::Service(_)) {
            let mut properties = Map::from_iter([(
                "server_id".to_owned(),
                json!({ "type": "string", "description": "Server ID from list_servers." }),
            )]);
            if let Some(Value::Object(own)) = schema.remove("properties") {
                properties.extend(own);
            }
            schema.insert("properties".into(), properties.into());
            let required = schema.entry("required").or_insert_with(|| json!([]));
            if let Value::Array(required) = required {
                required.insert(0, json!("server_id"));
            }
        }
        schema.insert("type".into(), json!("object"));
        schema
    }
}

/// Runs one tool call.
pub async fn call(
    app: &SharedApp,
    caller: &Caller,
    name: &str,
    mut arguments: Map<String, Value>,
) -> Result<Value> {
    let Some(spec) = find(name) else {
        return deny("There is no such tool.");
    };
    if !app.allow_call(caller.user_id) {
        return deny(
            "Too many calls in a short time. Wait a minute, then continue. Several changes fit in one call of preview_changes.",
        );
    }
    if let Run::Service(run) = spec.run {
        return run(app, caller, arguments.into()).await;
    }
    let server = match arguments.remove("server_id") {
        Some(Value::String(id)) => parse_id(&id, "server_id")?,
        _ => return deny("server_id is missing. Get it from list_servers."),
    };
    if let Run::Read(run) = spec.run {
        let access = app.authorize(caller, server, spec.need).await?;
        let mut out = run(app, &access, arguments.into()).await?;
        remove_secrets(&mut out);
        return Ok(out);
    }
    let item = Item {
        tool: name.to_owned(),
        arguments,
    };
    plan::submit(app, caller, server, vec![item], true).await
}

/// Last line of defence: webhook secrets never reach the AI, whatever Discord returns.
pub fn remove_secrets(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.remove("token");
            map.values_mut().for_each(remove_secrets);
        }
        Value::Array(list) => list.iter_mut().for_each(remove_secrets),
        Value::String(text) if text.contains("/webhooks/") => {
            *text = "(webhook address removed)".into();
        }
        _ => {}
    }
}

// ---------- service tools ----------

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Nothing {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Preview {
    /// Server ID from list_servers.
    server_id: String,
    /// Changes in the order they should happen, at most 100.
    changes: Vec<Item>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PlanId {
    /// The plan_id from an earlier answer.
    plan_id: String,
}

fn service() -> Vec<Spec> {
    vec![
        spec!(
            Service,
            false,
            Read,
            "list_servers",
            "List servers",
            list_servers,
            Nothing,
            "List the Discord servers this connection may manage, and whether each is available."
        ),
        spec!(
            Service,
            false,
            Config,
            "preview_changes",
            "Preview changes",
            preview_changes,
            Preview,
            "Check a set of changes and show exactly what would happen, without doing it. Use this to build a whole layout at once. Each change is the name of a write tool and its arguments without server_id. Give new channels and roles a ref, then use \"$ref\" as their ID in later changes, and <#$ref> or <@&$ref> in text."
        ),
        spec!(
            Service,
            true,
            Config,
            "apply_changes",
            "Apply changes",
            apply_changes,
            PlanId,
            "Run a plan from preview_changes. Plans with risky changes need the user's approval on a web page first."
        ),
        spec!(
            Service,
            false,
            Config,
            "get_job",
            "Check a plan",
            get_job,
            PlanId,
            "Show whether a plan is waiting for approval, running, finished or failed, and what it did."
        ),
    ]
}

async fn list_servers(app: &SharedApp, caller: &Caller, _: Nothing) -> Result<Value> {
    let mut servers = Vec::new();
    for &id in &caller.guilds {
        servers.push(match app.authorize(caller, id, Need::Read).await {
            Ok(a) => json!({ "id": id.to_string(), "name": a.server.name, "available": true,
                "your_access": if a.user.owner { "owner".into() } else { a.level.name() } }),
            Err(error) => {
                json!({ "id": id.to_string(), "available": false, "reason": explain(&error) })
            }
        });
    }
    Ok(json!({ "servers": servers }))
}

async fn preview_changes(app: &SharedApp, caller: &Caller, a: Preview) -> Result<Value> {
    if a.changes.len() > 100 {
        return deny("At most 100 changes per plan. Several channels or roles fit in one change.");
    }
    let server = parse_id(&a.server_id, "server_id")?;
    plan::submit(app, caller, server, a.changes, false).await
}

async fn apply_changes(app: &SharedApp, caller: &Caller, a: PlanId) -> Result<Value> {
    plan::apply(app, caller, &a.plan_id).await
}

async fn get_job(app: &SharedApp, caller: &Caller, a: PlanId) -> Result<Value> {
    plan::job(app, caller, &a.plan_id)
}

// ---------- shared by several groups ----------

pub fn limit(value: Option<u32>, default: u32, max: u32) -> u32 {
    value.unwrap_or(default).clamp(1, max)
}

pub fn quoted(text: &str) -> String {
    format!("\"{}\"", text.chars().take(100).collect::<String>())
}

pub fn permission_bits(names: &[String]) -> Result<u64> {
    let mut bits = 0;
    for name in names {
        match perm::parse(name) {
            Some(bit) => bits |= bit,
            None => {
                return deny(format!(
                    "\"{name}\" is not a permission. Use names such as VIEW_CHANNEL or MANAGE_MESSAGES."
                ));
            }
        }
    }
    if bits & perm::ADMINISTRATOR != 0 {
        return deny(
            "Administrator can only be given by a person in Discord, never through this service.",
        );
    }
    Ok(bits)
}

pub fn list_names(bits: u64) -> String {
    perm::names(bits).join(", ")
}

/// An emoji as "🎉", "name:123" or "<:name:123>". Returns its ID, if it is a custom one, and name.
pub fn emoji(text: &str) -> (Option<String>, String) {
    let inner = text.trim().trim_start_matches('<').trim_end_matches('>');
    let inner = inner
        .strip_prefix("a:")
        .unwrap_or(inner)
        .trim_start_matches(':');
    match inner.split_once(':') {
        Some((name, id)) if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) => {
            (Some(id.to_owned()), name.to_owned())
        }
        _ => (None, text.trim().to_owned()),
    }
}

pub fn emoji_fields(text: Option<&String>) -> (Value, Value) {
    match text.map(|t| emoji(t)) {
        Some((Some(id), _)) => (json!(id), Value::Null),
        Some((None, name)) => (Value::Null, json!(name)),
        None => (Value::Null, Value::Null),
    }
}

pub fn iso_time(text: &str, what: &str) -> Result<String> {
    match crate::time::parse(text) {
        Some(t) => Ok(crate::time::format(t)),
        None => deny(format!(
            "{what} must be a time with a zone, such as 2026-01-31T18:30:00Z."
        )),
    }
}

/// Only the listed fields, and only those with a value.
pub fn pick(value: &Value, fields: &[&str]) -> Value {
    Value::Object(
        fields
            .iter()
            .filter_map(|f| {
                let v = value.get(f)?;
                let empty = v.is_null()
                    || v.as_array().is_some_and(Vec::is_empty)
                    || v.as_str().is_some_and(str::is_empty);
                (!empty).then(|| ((*f).to_owned(), v.clone()))
            })
            .collect(),
    )
}

pub fn pick_all(list: &Value, fields: &[&str]) -> Vec<Value> {
    list.as_array()
        .into_iter()
        .flatten()
        .map(|v| pick(v, fields))
        .collect()
}

pub fn user(value: &Value) -> Value {
    pick(value, &["id", "username", "global_name", "bot"])
}

pub const SEVERAL_LOST: &str = "several messages are lost for good";

impl Draft<'_> {
    /// The user must outrank a role, and so must the bot.
    pub fn check_rank(&self, role: &crate::model::Role) -> Result<()> {
        self.check_user_rank(role)?;
        if !self.bot_outranks(role) {
            return deny(format!(
                "The bot's role is not above {}. Drag the Guildwright role higher in Server Settings > Roles.",
                quoted(&role.name)
            ));
        }
        Ok(())
    }

    /// Roles this plan creates start at the bottom, so the bot is always above them.
    pub fn bot_outranks(&self, role: &crate::model::Role) -> bool {
        Draft::is_new(role.id) || self.access.bot.above(role.rank())
    }

    pub fn check_user_rank(&self, role: &crate::model::Role) -> Result<()> {
        if !self.access.user.above(role.rank()) {
            return deny(format!(
                "The role {} is not below your own highest role, so you cannot change or give it.",
                quoted(&role.name)
            ));
        }
        Ok(())
    }

    /// A role that members will receive. Says why that needs approval, if it does.
    pub fn check_give(&self, role: &crate::model::Role) -> Result<Option<String>> {
        if role.id == self.server_id() || role.managed {
            return deny(format!(
                "The role {} cannot be given to members.",
                quoted(&role.name)
            ));
        }
        self.check_rank(role)?;
        let missing = role.permissions & !self.access.user.base;
        if missing != 0 {
            return deny(format!(
                "The role {} has permissions you do not have yourself: {}.",
                quoted(&role.name),
                list_names(missing)
            ));
        }
        let powerful = role.permissions & perm::POWERFUL;
        let mut reasons = Vec::new();
        if powerful != 0 {
            reasons.push(format!("powerful permissions: {}", list_names(powerful)));
        }
        let powers = self.access.server.powers(role);
        for (channel, powerful) in powers.channels {
            if reasons.len() >= 10 {
                break;
            }
            let name = if self.access.can_see(channel) {
                quoted(&channel.name)
            } else {
                "a channel you cannot see".into()
            };
            reasons.push(format!("{} in {name}", list_names(powerful)));
        }
        if powers.opened > 0 {
            reasons.push(format!("access to {} private channel(s)", powers.opened));
        }
        Ok((!reasons.is_empty())
            .then(|| format!("{} gives {}", quoted(&role.name), reasons.join(", "))))
    }

    /// A member the user may act on: not the owner, and below both the user and the bot.
    pub async fn check_member(
        &self,
        id: u64,
        bot_too: bool,
    ) -> Result<Option<crate::model::Actor>> {
        let server = &self.access.server;
        if id == self.access.bot.id {
            return deny("Guildwright does not act on itself.");
        }
        let Some(member) = self.app.member(server.id, id, true).await? else {
            return Ok(None);
        };
        let target = crate::model::Actor::new(server, id, &member, crate::db::now());
        if target.owner && !self.access.user.owner {
            return deny("The server owner cannot be managed.");
        }
        if id != self.access.user.id && !self.access.user.above(target.rank) {
            return deny("That member is not below you in the role order.");
        }
        if bot_too && (target.owner || !self.access.bot.above(target.rank)) {
            return deny(
                "The bot's role is not above that member's highest role, so Discord will refuse this.",
            );
        }
        Ok(Some(target))
    }
}

#[derive(Clone, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Override {
    /// Role this applies to. Use the server ID for @everyone.
    role_id: Option<String>,
    /// Or the member this applies to.
    member_id: Option<String>,
    /// Permission names to allow, such as VIEW_CHANNEL.
    allow: Vec<String>,
    /// Permission names to deny.
    deny: Vec<String>,
    /// Permission names to reset, so that the role's normal permissions count again.
    inherit: Vec<String>,
}

pub struct Changed {
    pub old: Option<Overwrite>,
    pub new: Overwrite,
    pub who: String,
    pub risk: Option<String>,
}

impl Changed {
    pub fn describe(&self) -> String {
        let old = self.old.unwrap_or(Overwrite {
            allow: 0,
            deny: 0,
            ..self.new
        });
        let mut parts = Vec::new();
        for (word, bits) in [
            ("allow", self.new.allow & !old.allow),
            ("deny", self.new.deny & !old.deny),
            (
                "reset",
                (old.allow | old.deny) & !(self.new.allow | self.new.deny),
            ),
        ] {
            if bits != 0 {
                parts.push(format!("{word} {}", list_names(bits)));
            }
        }
        format!("{}: {}", self.who, parts.join("; "))
    }
}

impl Draft<'_> {
    /// Works out one channel override and checks that the user could make it themselves.
    pub async fn check_override(
        &self,
        channel: &Channel,
        o: &Override,
        may: u64,
    ) -> Result<Changed> {
        let (id, kind, who) = match (&o.role_id, &o.member_id) {
            (Some(role), None) => {
                let role = self.role(role)?;
                if role.id != self.server_id() && !self.access.user.above(role.rank()) {
                    return deny(format!(
                        "The role {} is not below your own highest role.",
                        quoted(&role.name)
                    ));
                }
                (role.id, 0, role.name.to_string())
            }
            (None, Some(member)) => {
                let id = parse_id(member, "member_id")?;
                if id != self.access.bot.id && self.check_member(id, false).await?.is_none() {
                    return deny("That user is not a member of this server.");
                }
                (id, 1, format!("member {id}"))
            }
            _ => return deny("Give either role_id or member_id for each permission entry."),
        };
        let (allow, deny_bits, inherit) = (
            permission_bits(&o.allow)?,
            permission_bits(&o.deny)?,
            permission_bits(&o.inherit)?,
        );
        if allow & deny_bits != 0 {
            return deny(format!(
                "{} cannot be both allowed and denied.",
                list_names(allow & deny_bits)
            ));
        }
        let old = channel.overwrite(id).copied();
        let (a, d) = old.map_or((0, 0), |o| (o.allow, o.deny));
        let keep = !(allow | deny_bits | inherit);
        let new = Overwrite {
            id,
            kind,
            allow: a & keep | allow,
            deny: d & keep | deny_bits,
        };
        let touched = (new.allow ^ a) | (new.deny ^ d);
        let missing = touched & !may;
        if missing != 0 {
            return deny(format!(
                "You can only change permissions you have yourself. Missing: {}.",
                list_names(missing)
            ));
        }
        let missing = touched & !self.access.bot.base;
        if missing != 0 {
            return deny(format!(
                "The bot can only change permissions it has itself. Missing: {}.",
                list_names(missing)
            ));
        }
        // Discord reserves this one, so say so before it fails half way through a plan.
        if touched & perm::MANAGE_ROLES != 0 && !self.access.bot.has(perm::ADMINISTRATOR) {
            return deny(
                "Discord lets only administrators change MANAGE_ROLES for a single channel. Do it in Discord, or use a role's server-wide permissions.",
            );
        }
        let powerful = new.allow & !a & perm::POWERFUL;
        let risk = if powerful != 0 {
            Some(format!(
                "{who} gets powerful permissions: {}",
                list_names(powerful)
            ))
        } else if id == self.server_id() && !Draft::is_new(channel.id) && touched != 0 {
            Some("it changes what everyone may do in an existing channel".into())
        } else {
            None
        };
        Ok(Changed {
            old,
            new,
            who,
            risk,
        })
    }

    /// An override that lets the bot keep what it could do, when a change for everyone would
    /// lock it out as well. For a new channel, `had` is what the bot may do in the server.
    pub fn keep_bot(&self, had: u64, after: &Channel) -> Option<Overwrite> {
        let bot = &self.access.bot;
        let old = after.overwrite(bot.id).copied();
        let mut own = old.unwrap_or(Overwrite {
            id: bot.id,
            kind: 1,
            allow: 0,
            deny: 0,
        });
        let mut channel = after.clone();
        for right in [
            perm::VIEW_CHANNEL,
            perm::CONNECT,
            perm::READ_MESSAGE_HISTORY,
            perm::SEND_MESSAGES,
            perm::SEND_IN_THREADS,
            perm::EMBED_LINKS,
        ] {
            let matters = right != perm::CONNECT || channel.is_voice();
            if matters && had & right != 0 && bot.within(self.server_id(), &channel) & right == 0 {
                own.allow |= right;
                own.deny &= !right;
                replace(&mut channel, own);
            }
        }
        (old != Some(own) && own.allow != 0).then_some(own)
    }
}

pub fn replace(channel: &mut Channel, new: Overwrite) {
    let mut list = channel.permission_overwrites.to_vec();
    list.retain(|o| o.id != new.id);
    if new.allow | new.deny != 0 {
        list.push(new);
    }
    channel.permission_overwrites = list.into();
}

/// The channel, unless this plan creates it: then nothing in it can be checked yet.
pub fn existing(channel: &Channel) -> Option<&Channel> {
    Some(channel).filter(|c| !Draft::is_new(c.id))
}

pub fn overwrite_json(o: &Overwrite) -> Value {
    json!({ "id": plan::id(o.id), "type": o.kind, "allow": o.allow.to_string(), "deny": o.deny.to_string() })
}
