//! Community features and integrations: onboarding, AutoMod, expressions, events, invites,
//! webhooks and other access points.

use super::{core::short, *};
use crate::{
    model::kind,
    plan::{Step, differences, id},
    rest::{encode, found},
};

pub fn specs() -> Vec<Spec> {
    vec![
        spec!(
            Read,
            false,
            Read,
            "get_community_settings",
            "Get community settings",
            get_community,
            Nothing,
            "Get onboarding, welcome screen, widget, vanity invite and server templates."
        ),
        spec!(
            Write,
            true,
            Config,
            "update_community_settings",
            "Update community settings",
            update_community,
            Community,
            "Edit onboarding, the welcome screen and the widget. The server's Community setting itself can only be turned on by a person in Discord."
        ),
        spec!(
            Write,
            false,
            Config,
            "save_server_template",
            "Save server template",
            save_template,
            Template,
            "Create a template of this server, rename one, or update it to the server's current state."
        ),
        spec!(
            Write,
            true,
            Config,
            "delete_server_template",
            "Delete server template",
            delete_template,
            Code,
            "Delete a server template. Needs the user's approval."
        ),
        spec!(
            Read,
            false,
            Read,
            "list_automod_rules",
            "List AutoMod rules",
            list_automod,
            Nothing,
            "List AutoMod rules with their settings."
        ),
        spec!(
            Write,
            true,
            Config,
            "save_automod_rule",
            "Save AutoMod rule",
            save_automod,
            Automod,
            "Create an AutoMod rule, or edit the one given by rule_id. Fields you leave out stay as they are."
        ),
        spec!(
            Write,
            true,
            Config,
            "delete_automod_rule",
            "Delete AutoMod rule",
            delete_automod,
            RuleId,
            "Delete an AutoMod rule. Needs the user's approval."
        ),
        spec!(
            Read,
            false,
            Read,
            "list_expressions",
            "List expressions",
            list_expressions,
            Nothing,
            "List the server's emoji, stickers and soundboard sounds."
        ),
        spec!(
            Write,
            true,
            Config,
            "save_expression",
            "Save expression",
            save_expression,
            Expression,
            "Add an emoji, sticker or soundboard sound, or edit the one given by expression_id."
        ),
        spec!(
            Write,
            true,
            Config,
            "delete_expression",
            "Delete expression",
            delete_expression,
            ExpressionId,
            "Delete an emoji, sticker or sound. Needs the user's approval."
        ),
        spec!(
            Read,
            false,
            Read,
            "list_events",
            "List events",
            list_events,
            EventQuery,
            "List scheduled events, or the people interested in one event."
        ),
        spec!(
            Write,
            true,
            Config,
            "save_event",
            "Save event",
            save_event,
            Event,
            "Create a scheduled event, or edit, start, end or cancel the one given by event_id."
        ),
        spec!(
            Write,
            true,
            Config,
            "delete_event",
            "Delete event",
            delete_event,
            EventId,
            "Delete a scheduled event. Needs the user's approval."
        ),
        spec!(
            Write,
            true,
            Config,
            "set_stage",
            "Set stage",
            set_stage,
            Stage,
            "Start a live stage in a stage channel, change its topic, or end it."
        ),
        spec!(
            Read,
            false,
            Read,
            "list_access_points",
            "List access points",
            access_points,
            AccessPoints,
            "List invites, webhooks, integrations and bots, or who may use Guildwright's own commands. Webhook secrets are never shown."
        ),
        spec!(
            Write,
            false,
            Config,
            "save_invite",
            "Create invite",
            save_invite,
            Invite,
            "Create an invite link to a channel."
        ),
        spec!(
            Write,
            true,
            Config,
            "revoke_invite",
            "Revoke invite",
            revoke_invite,
            Code,
            "Make an invite link stop working."
        ),
        spec!(
            Write,
            true,
            Config,
            "save_webhook",
            "Save webhook",
            save_webhook,
            Webhook,
            "Create a webhook, edit the one given by webhook_id, or let a channel follow an announcement channel of this server."
        ),
        spec!(
            Write,
            true,
            Config,
            "delete_webhook",
            "Delete webhook",
            delete_webhook,
            WebhookId,
            "Delete a webhook. Whatever posts through it stops working. Needs the user's approval."
        ),
        spec!(
            Write,
            true,
            Config,
            "set_command_permissions",
            "Set command permissions",
            command_permissions,
            CommandPermissions,
            "Choose which roles, members and channels may use Guildwright's own slash command. Replaces the current list. Needs the user's approval."
        ),
        spec!(
            Write,
            true,
            Config,
            "remove_integration",
            "Remove integration",
            remove_integration,
            IntegrationId,
            "Remove an integration, including another bot. Needs the user's approval."
        ),
    ]
}

/// None where Discord says the feature is not set up.
async fn optional(app: &App, server: u64, path: &str) -> Result<Value> {
    Ok(found(
        app.rest
            .get(server, format!("guilds/{server}/{path}"))
            .await,
    )?
    .unwrap_or(Value::Null))
}

// ---------- onboarding, welcome screen, widget ----------

async fn get_community(app: &App, access: &Access, _: Nothing) -> Result<Value> {
    access.require(perm::MANAGE_GUILD, None)?;
    let s = access.server.id;
    let (onboarding, welcome, widget, vanity, templates) = tokio::try_join!(
        optional(app, s, "onboarding"),
        optional(app, s, "welcome-screen"),
        optional(app, s, "widget"),
        optional(app, s, "vanity-url"),
        optional(app, s, "templates"),
    )?;
    Ok(json!({
        "community_enabled": access.server.settings.features.iter().any(|f| &**f == "COMMUNITY"),
        "onboarding": pick(&onboarding, &["enabled", "mode", "default_channel_ids", "prompts"]),
        "welcome_screen": pick(&welcome, &["description", "welcome_channels"]),
        "widget": widget,
        "vanity_invite": pick(&vanity, &["code", "uses"]),
        "templates": pick_all(&templates, &["code", "name", "description", "usage_count", "updated_at", "is_dirty"]),
    }))
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Community {
    onboarding: Option<Onboarding>,
    welcome_screen: Option<Welcome>,
    widget: Option<Widget>,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Onboarding {
    enabled: Option<bool>,
    /// Channels everyone sees at first. Discord needs at least 7, of which 5 allow writing.
    default_channel_ids: Option<Vec<String>>,
    /// Questions for new members. Replaces the whole list; keep the id of existing ones.
    prompts: Option<Vec<Prompt>>,
    /// Count channels unlocked by answers towards Discord's minimum.
    count_answers_towards_minimum: Option<bool>,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Prompt {
    id: Option<String>,
    title: String,
    options: Vec<PromptOption>,
    single_choice: bool,
    required: bool,
    /// Ask while joining. Otherwise it only appears in Channels & Roles. Normally true.
    ask_when_joining: Option<bool>,
    dropdown: bool,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct PromptOption {
    id: Option<String>,
    title: String,
    description: Option<String>,
    emoji: Option<String>,
    channel_ids: Vec<String>,
    role_ids: Vec<String>,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Welcome {
    enabled: Option<bool>,
    description: Option<String>,
    /// Up to 5 channels to point out.
    channels: Option<Vec<WelcomeChannel>>,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct WelcomeChannel {
    channel_id: String,
    description: String,
    emoji: Option<String>,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Widget {
    enabled: Option<bool>,
    /// Channel its invite leads to, or "none".
    channel_id: Option<String>,
}

async fn channel_ids(d: &Draft<'_>, list: &[String]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for text in list {
        out.push(id(d.channel(text).await?.id));
    }
    Ok(out)
}

async fn update_community(d: &mut Draft<'_>, a: Community) -> Result<()> {
    d.access.require(perm::MANAGE_GUILD, None)?;
    let server = d.server_id();
    if let Some(o) = a.onboarding {
        d.access.require(perm::MANAGE_ROLES, None)?;
        let mut step = Step::new(
            "PUT",
            format!("guilds/{server}/onboarding"),
            "Update onboarding",
        );
        let mut body = Map::new();
        if let Some(on) = o.enabled {
            body.insert("enabled".into(), json!(on));
            step = step.detail(format!("enabled: {on}"));
        }
        if let Some(on) = o.count_answers_towards_minimum {
            body.insert("mode".into(), json!(u8::from(on)));
        }
        if let Some(list) = &o.default_channel_ids {
            body.insert(
                "default_channel_ids".into(),
                json!(channel_ids(d, list).await?),
            );
            step = step.detail(format!("{} default channels", list.len()));
        }
        if let Some(prompts) = &o.prompts {
            let mut out = Vec::new();
            for (n, p) in prompts.iter().enumerate() {
                step = step.detail(format!("question: {}", p.title));
                let mut options = Vec::new();
                for option in &p.options {
                    let mut roles = Vec::new();
                    let mut gives = Vec::new();
                    for role in &option.role_ids {
                        // Anyone who joins can pick this, so the same rules apply as for giving it.
                        let role = d.role(role)?;
                        if let Some(risk) = d.check_give(&role)? {
                            step = step.risk(format!("anyone who joins could take a role: {risk}"));
                        }
                        gives.push(format!("the role {}", quoted(&role.name)));
                        roles.push(id(role.id));
                    }
                    let mut opens = Vec::new();
                    for text in &option.channel_ids {
                        let channel = d.channel(text).await?;
                        gives.push(format!("#{}", channel.name));
                        opens.push(id(channel.id));
                    }
                    if gives.is_empty() {
                        gives.push("nothing".into());
                    }
                    step = step.detail(format!(
                        "answer: {}, gives {}",
                        option.title,
                        gives.join(", ")
                    ));
                    let (emoji_id, emoji_name) = emoji_fields(option.emoji.as_ref());
                    let mut value = json!({ "title": option.title, "description": option.description,
                        "emoji_id": emoji_id, "emoji_name": emoji_name, "role_ids": roles,
                        "channel_ids": opens });
                    if let Some(id) = &option.id {
                        value["id"] = json!(parse_id(id, "option id")?.to_string());
                    }
                    options.push(value);
                }
                // Discord wants an ID for new questions too, but replaces it.
                let id = match &p.id {
                    Some(id) => parse_id(id, "prompt id")?,
                    None => server + 1 + n as u64,
                };
                out.push(json!({ "id": id.to_string(), "title": p.title, "options": options,
                    "single_select": p.single_choice, "required": p.required,
                    "in_onboarding": p.ask_when_joining.unwrap_or(true), "type": u8::from(p.dropdown) }));
            }
            body.insert("prompts".into(), json!(out));
        }
        if !body.is_empty() {
            d.push(step.body(body.into()));
        }
    }
    if let Some(w) = a.welcome_screen {
        let mut step = Step::new(
            "PATCH",
            format!("guilds/{server}/welcome-screen"),
            "Update the welcome screen",
        );
        let mut body = Map::new();
        if let Some(on) = w.enabled {
            body.insert("enabled".into(), json!(on));
            step = step.detail(format!("enabled: {on}"));
        }
        if let Some(text) = &w.description {
            body.insert("description".into(), json!(text));
            step = step.detail(format!("description: {text}"));
        }
        if let Some(channels) = &w.channels {
            let mut out = Vec::new();
            for c in channels {
                let channel = d.channel(&c.channel_id).await?;
                let (emoji_id, emoji_name) = emoji_fields(c.emoji.as_ref());
                step = step.detail(format!("#{}: {}", channel.name, c.description));
                out.push(
                    json!({ "channel_id": id(channel.id), "description": c.description,
                    "emoji_id": emoji_id, "emoji_name": emoji_name }),
                );
            }
            body.insert("welcome_channels".into(), json!(out));
        }
        if !body.is_empty() {
            d.push(step.body(body.into()));
        }
    }
    if let Some(w) = a.widget {
        let mut body = Map::new();
        if let Some(on) = w.enabled {
            body.insert("enabled".into(), json!(on));
        }
        match w.channel_id.as_deref() {
            Some("none") => {
                body.insert("channel_id".into(), Value::Null);
            }
            Some(text) => {
                body.insert("channel_id".into(), json!(id(d.channel(text).await?.id)));
            }
            None => {}
        }
        if !body.is_empty() {
            let mut step = Step::new(
                "PATCH",
                format!("guilds/{server}/widget"),
                "Update the public widget",
            );
            step.details = differences(&Value::Null, &Value::Object(body.clone()));
            d.push(step.body(body.into()));
        }
    }
    Ok(())
}

// ---------- templates ----------

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Template {
    /// Existing template to change. Leave out to create one; a server can have only one.
    code: Option<String>,
    name: Option<String>,
    description: Option<String>,
    /// Update the template to the server's current state.
    sync: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Code {
    code: String,
}

fn code(text: &str) -> Result<String> {
    // Accept a whole link too.
    let code = text
        .trim()
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("");
    if code.is_empty() || code.len() > 100 {
        return deny("That is not a valid code.");
    }
    Ok(encode(code))
}

async fn save_template(d: &mut Draft<'_>, a: Template) -> Result<()> {
    d.access.require(perm::MANAGE_GUILD, None)?;
    let path = format!("guilds/{}/templates", d.server_id());
    let mut body = Map::new();
    if let Some(name) = &a.name {
        body.insert("name".into(), json!(name));
    }
    if let Some(text) = &a.description {
        body.insert("description".into(), json!(text));
    }
    let Some(existing) = &a.code else {
        if a.name.is_none() {
            return deny("A new template needs a name.");
        }
        let step = Step::new("POST", path, "Create a server template")
            .detail("anyone with its link can see the names of roles and channels, including private ones")
            .risk("the template makes this server's structure visible to anyone with the link");
        d.push(step.body(body.into()));
        return Ok(());
    };
    let path = format!("{path}/{}", code(existing)?);
    if a.sync {
        d.push(
            Step::new(
                "PUT",
                &path,
                "Update the server template to the current state",
            )
            .risk("the template makes this server's structure visible to anyone with the link"),
        );
    }
    if !body.is_empty() {
        let mut step = Step::new("PATCH", &path, "Edit the server template");
        step.details = differences(&Value::Null, &Value::Object(body.clone()));
        d.push(step.body(body.into()));
    }
    Ok(())
}

async fn delete_template(d: &mut Draft<'_>, a: Code) -> Result<()> {
    d.access.require(perm::MANAGE_GUILD, None)?;
    let path = format!("guilds/{}/templates/{}", d.server_id(), code(&a.code)?);
    d.push(
        Step::new(
            "DELETE",
            path,
            format!("Delete the server template {}", quoted(&a.code)),
        )
        .risk("its link stops working for good"),
    );
    Ok(())
}

// ---------- AutoMod ----------

async fn list_automod(app: &App, access: &Access, _: Nothing) -> Result<Value> {
    access.require(perm::MANAGE_GUILD, None)?;
    let s = access.server.id;
    let list = app
        .rest
        .get(s, format!("guilds/{s}/auto-moderation/rules"))
        .await?;
    Ok(json!({
        "trigger_types": { "1": "keyword", "3": "spam", "4": "keyword_preset", "5": "mention_spam", "6": "member_profile" },
        "action_types": { "1": "block_message", "2": "send_alert", "3": "timeout", "4": "block_member_interaction" },
        "rules": pick_all(&list, &["id", "name", "enabled", "trigger_type", "trigger_metadata", "actions", "exempt_roles", "exempt_channels"]),
    }))
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Trigger {
    Keyword = 1,
    Spam = 3,
    KeywordPreset = 4,
    MentionSpam = 5,
    /// Checks names and profiles of members.
    MemberProfile = 6,
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Preset {
    Profanity = 1,
    SexualContent = 2,
    Slurs = 3,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Automod {
    rule_id: Option<String>,
    name: Option<String>,
    enabled: Option<bool>,
    /// Needed for a new rule; cannot change later.
    trigger: Option<Trigger>,
    /// Words to match; * at either end matches parts of words. For keyword and member_profile.
    keywords: Option<Vec<String>>,
    /// Up to 10 Rust-style regular expressions. For keyword and member_profile.
    regex: Option<Vec<String>>,
    /// Words that are always allowed.
    allowed_words: Option<Vec<String>>,
    /// For keyword_preset.
    presets: Option<Vec<Preset>>,
    /// For mention_spam: most different mentions per message, up to 50.
    mention_limit: Option<u32>,
    /// For mention_spam.
    detect_mention_raids: Option<bool>,
    /// What happens on a match. Replaces the current actions. Not needed when editing.
    actions: Option<AutomodActions>,
    exempt_role_ids: Option<Vec<String>>,
    exempt_channel_ids: Option<Vec<String>>,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct AutomodActions {
    /// Block the message. For all triggers except member_profile.
    block_message: bool,
    /// Explanation for the blocked member.
    custom_message: Option<String>,
    /// Channel for alerts to moderators.
    alert_channel_id: Option<String>,
    /// Time out the member, up to 2419200 seconds. For keyword and mention_spam.
    timeout_seconds: Option<u32>,
    /// Only for member_profile: block the member from talking until they change their profile.
    block_member: bool,
}

async fn save_automod(d: &mut Draft<'_>, a: Automod) -> Result<()> {
    d.access.require(perm::MANAGE_GUILD, None)?;
    let path = format!("guilds/{}/auto-moderation/rules", d.server_id());
    let old = match &a.rule_id {
        Some(rule) => {
            let path = format!("{path}/{}", parse_id(rule, "rule_id")?);
            match found(d.app.rest.get(d.server_id(), path).await)? {
                Some(rule) => rule,
                None => return deny("There is no such AutoMod rule."),
            }
        }
        None => Value::Null,
    };
    let trigger = match (old["trigger_type"].as_u64(), a.trigger) {
        (Some(old), _) => old,
        (None, Some(new)) => new as u64,
        (None, None) => return deny("A new rule needs a trigger."),
    };
    let mut body = Map::new();
    if let Some(name) = &a.name {
        body.insert("name".into(), json!(name));
    } else if old.is_null() {
        return deny("A new rule needs a name.");
    }
    if let Some(on) = a.enabled.or(old.is_null().then_some(true)) {
        body.insert("enabled".into(), json!(on));
    }
    let mut metadata = old["trigger_metadata"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    let known = metadata.clone();
    let mut set = |key: &str, value: Option<Value>, triggers: &[u64]| -> Result<()> {
        if let Some(value) = value {
            if !triggers.contains(&trigger) {
                return deny(format!("{key} does not fit this kind of trigger."));
            }
            metadata.insert(key.into(), value);
        }
        Ok(())
    };
    set("keyword_filter", a.keywords.map(|v| json!(v)), &[1, 6])?;
    set("regex_patterns", a.regex.map(|v| json!(v)), &[1, 6])?;
    set("allow_list", a.allowed_words.map(|v| json!(v)), &[1, 4, 6])?;
    set(
        "presets",
        a.presets.map(|v| v.iter().map(|p| *p as u8).collect()),
        &[4],
    )?;
    set(
        "mention_total_limit",
        a.mention_limit.map(|v| json!(v)),
        &[5],
    )?;
    set(
        "mention_raid_protection_enabled",
        a.detect_mention_raids.map(|v| json!(v)),
        &[5],
    )?;
    if metadata != known {
        body.insert("trigger_metadata".into(), metadata.into());
    }
    if let Some(actions) = &a.actions {
        let mut out = Vec::new();
        if actions.block_message {
            out.push(
                json!({ "type": 1, "metadata": { "custom_message": actions.custom_message } }),
            );
        }
        if let Some(channel) = &actions.alert_channel_id {
            out.push(json!({ "type": 2, "metadata": { "channel_id": id(d.channel(channel).await?.id) } }));
        }
        if let Some(seconds) = actions.timeout_seconds {
            d.access.require(perm::MODERATE_MEMBERS, None)?;
            out.push(json!({ "type": 3, "metadata": { "duration_seconds": seconds } }));
        }
        if actions.block_member {
            d.access.require(perm::MODERATE_MEMBERS, None)?;
            out.push(json!({ "type": 4, "metadata": {} }));
        }
        body.insert("actions".into(), json!(out));
    }
    if body
        .get("actions")
        .map_or(old.is_null(), |a| a == &json!([]))
    {
        return deny("A rule needs at least one action.");
    }
    if let Some(roles) = &a.exempt_role_ids {
        let roles = roles
            .iter()
            .map(|r| Ok(id(d.role(r)?.id)))
            .collect::<Result<Vec<_>>>()?;
        body.insert("exempt_roles".into(), json!(roles));
    }
    if let Some(channels) = &a.exempt_channel_ids {
        body.insert(
            "exempt_channels".into(),
            json!(channel_ids(d, channels).await?),
        );
    }
    body.retain(|k, v| old.get(k) != Some(v));
    if body.is_empty() {
        return Ok(());
    }
    let details = differences(&old, &Value::Object(body.clone()));
    let mut step = if old.is_null() {
        body.insert("trigger_type".into(), json!(trigger));
        body.insert("event_type".into(), json!(if trigger == 6 { 2 } else { 1 }));
        Step::new(
            "POST",
            path,
            format!(
                "Create the AutoMod rule {}",
                quoted(a.name.as_deref().unwrap_or(""))
            ),
        )
        .audit(140)
    } else {
        Step::new(
            "PATCH",
            format!("{path}/{}", old["id"].as_str().unwrap_or("")),
            format!(
                "Update the AutoMod rule {}",
                quoted(old["name"].as_str().unwrap_or(""))
            ),
        )
        .risk_if(weakens(&old, &body), "it weakens or turns off protection")
    };
    step.details = details;
    d.push(step.body(body.into()));
    Ok(())
}

/// Whether a change to an AutoMod rule lets more through than before.
fn weakens(old: &Value, new: &Map<String, Value>) -> bool {
    /// Entries of `a` that are missing in `b`.
    fn lost(a: &Value, b: &Value) -> bool {
        let empty = Vec::new();
        let b = b.as_array().unwrap_or(&empty);
        a.as_array()
            .is_some_and(|a| a.iter().any(|x| !b.contains(x)))
    }
    if new.get("enabled") == Some(&json!(false)) {
        return true;
    }
    if ["exempt_roles", "exempt_channels"]
        .iter()
        .any(|k| new.get(*k).is_some_and(|v| lost(v, &old[*k])))
    {
        return true;
    }
    if let Some(actions) = new.get("actions") {
        let kinds = |v: &Value| -> Value {
            let list = v.as_array().into_iter().flatten();
            list.map(|a| a["type"].clone()).collect()
        };
        if lost(&kinds(&old["actions"]), &kinds(actions)) {
            return true;
        }
    }
    new.get("trigger_metadata").is_some_and(|new| {
        let old = &old["trigger_metadata"];
        let limit = |v: &Value| v["mention_total_limit"].as_u64().unwrap_or(0);
        let raids = |v: &Value| v["mention_raid_protection_enabled"] == true;
        ["keyword_filter", "regex_patterns", "presets"]
            .iter()
            .any(|k| lost(&old[*k], &new[*k]))
            || lost(&new["allow_list"], &old["allow_list"])
            || limit(new) > limit(old)
            || (raids(old) && !raids(new))
    })
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RuleId {
    rule_id: String,
}

async fn delete_automod(d: &mut Draft<'_>, a: RuleId) -> Result<()> {
    d.access.require(perm::MANAGE_GUILD, None)?;
    let path = format!(
        "guilds/{}/auto-moderation/rules/{}",
        d.server_id(),
        parse_id(&a.rule_id, "rule_id")?
    );
    let Some(rule) = found(d.app.rest.get(d.server_id(), &path).await)? else {
        return deny("There is no such AutoMod rule.");
    };
    d.push(
        Step::new(
            "DELETE",
            path,
            format!(
                "Delete the AutoMod rule {}",
                quoted(rule["name"].as_str().unwrap_or(""))
            ),
        )
        .risk("it removes protection from the server"),
    );
    Ok(())
}

// ---------- emoji, stickers, sounds ----------

async fn list_expressions(app: &App, access: &Access, _: Nothing) -> Result<Value> {
    let s = access.server.id;
    let (emoji, stickers, sounds) = tokio::try_join!(
        optional(app, s, "emojis"),
        optional(app, s, "stickers"),
        optional(app, s, "soundboard-sounds"),
    )?;
    Ok(json!({
        "emoji": pick_all(&emoji, &["id", "name", "animated", "roles", "available"]),
        "stickers": pick_all(&stickers, &["id", "name", "description", "tags", "available"]),
        "sounds": pick_all(&sounds["items"], &["sound_id", "name", "volume", "emoji_id", "emoji_name", "available"]),
    }))
}

#[derive(Clone, Copy, PartialEq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ExpressionKind {
    Emoji,
    Sticker,
    Sound,
}

impl ExpressionKind {
    fn parts(self) -> (&'static str, &'static str) {
        match self {
            ExpressionKind::Emoji => ("emojis", "emoji"),
            ExpressionKind::Sticker => ("stickers", "sticker"),
            ExpressionKind::Sound => ("soundboard-sounds", "sound"),
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Expression {
    kind: ExpressionKind,
    /// Existing one to edit. Leave out to add a new one.
    expression_id: Option<String>,
    name: Option<String>,
    /// For a new one: https address or data URI. Emoji up to 256 KB, stickers (320x320 PNG, APNG, GIF) and sounds (MP3 or OGG, 5.2 seconds) up to 512 KB.
    file: Option<String>,
    /// Emoji: only these roles may use it.
    role_ids: Option<Vec<String>>,
    /// Sticker: up to 100 characters.
    description: Option<String>,
    /// Sticker: name of a related standard emoji, such as "wave". Sound: an emoji to show.
    emoji: Option<String>,
    /// Sound: 0 to 1.
    volume: Option<f64>,
}

async fn save_expression(d: &mut Draft<'_>, a: Expression) -> Result<()> {
    d.access.require(perm::MANAGE_EXPRESSIONS, None)?;
    let (folder, word) = a.kind.parts();
    let path = format!("guilds/{}/{folder}", d.server_id());
    let mut body = Map::new();
    if let Some(name) = &a.name {
        body.insert("name".into(), json!(name));
    }
    match a.kind {
        ExpressionKind::Emoji => {
            if let Some(roles) = &a.role_ids {
                let roles = roles
                    .iter()
                    .map(|r| Ok(id(d.role(r)?.id)))
                    .collect::<Result<Vec<_>>>()?;
                body.insert("roles".into(), json!(roles));
            }
        }
        ExpressionKind::Sticker => {
            if let Some(text) = &a.description {
                body.insert("description".into(), json!(text));
            }
            if let Some(tags) = &a.emoji {
                body.insert("tags".into(), json!(tags));
            }
        }
        ExpressionKind::Sound => {
            if let Some(volume) = a.volume {
                body.insert("volume".into(), json!(volume));
            }
            if a.emoji.is_some() {
                let (emoji_id, emoji_name) = emoji_fields(a.emoji.as_ref());
                body.insert("emoji_id".into(), emoji_id);
                body.insert("emoji_name".into(), emoji_name);
            }
        }
    }
    let details = differences(&Value::Null, &Value::Object(body.clone()));
    let mut step = if let Some(existing) = &a.expression_id {
        if a.file.is_some() {
            return deny("The file of an existing one cannot change. Add a new one instead.");
        }
        if body.is_empty() {
            return Ok(());
        }
        let existing = parse_id(existing, "expression_id")?;
        Step::new(
            "PATCH",
            format!("{path}/{existing}"),
            format!("Update the {word} {existing}"),
        )
    } else {
        let (Some(name), Some(file)) = (&a.name, &a.file) else {
            return deny("A new one needs a name and a file.");
        };
        crate::files::check(file)?;
        let (field, audit) = match a.kind {
            ExpressionKind::Emoji => ("image", 60),
            ExpressionKind::Sound => ("sound", 130),
            ExpressionKind::Sticker => {
                body.entry("tags").or_insert_with(|| json!("smile"));
                body.entry("description").or_insert_with(|| json!(""));
                ("file", 90)
            }
        };
        Step::new("POST", path, format!("Add the {word} {}", quoted(name)))
            .audit(audit)
            .file(field, Some(file))
    };
    step.details = details;
    if let Some(file) = &a.file {
        step = step.detail(short(file));
    }
    d.push(step.body(body.into()));
    Ok(())
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ExpressionId {
    kind: ExpressionKind,
    expression_id: String,
}

async fn delete_expression(d: &mut Draft<'_>, a: ExpressionId) -> Result<()> {
    d.access.require(perm::MANAGE_EXPRESSIONS, None)?;
    let (folder, word) = a.kind.parts();
    let id = parse_id(&a.expression_id, "expression_id")?;
    let path = format!("guilds/{}/{folder}/{id}", d.server_id());
    let Some(item) = found(d.app.rest.get(d.server_id(), &path).await)? else {
        return deny(format!("There is no such {word} in this server."));
    };
    d.push(
        Step::new(
            "DELETE",
            path,
            format!(
                "Delete the {word} {}",
                quoted(item["name"].as_str().unwrap_or(""))
            ),
        )
        .risk("it cannot be undone"),
    );
    Ok(())
}

// ---------- events and stages ----------

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct EventQuery {
    /// Show who is interested in this event instead.
    interested_in_event_id: Option<String>,
}

async fn list_events(app: &App, access: &Access, a: EventQuery) -> Result<Value> {
    let s = access.server.id;
    let list = app
        .rest
        .get(
            s,
            format!("guilds/{s}/scheduled-events?with_user_count=true"),
        )
        .await?;
    let visible: Vec<_> = list
        .as_array()
        .into_iter()
        .flatten()
        .filter(
            |e| match e["channel_id"].as_str().and_then(|c| c.parse().ok()) {
                Some(channel) => access
                    .server
                    .channel(channel)
                    .is_some_and(|c| access.can_see(c)),
                None => true,
            },
        )
        .collect();
    if let Some(event) = &a.interested_in_event_id {
        let event = parse_id(event, "event ID")?.to_string();
        if !visible.iter().any(|e| e["id"] == event.as_str()) {
            return deny("There is no such event.");
        }
        let users = app
            .rest
            .get(
                s,
                format!("guilds/{s}/scheduled-events/{event}/users?limit=100"),
            )
            .await?;
        let users: Vec<_> = users
            .as_array()
            .into_iter()
            .flatten()
            .map(|u| user(&u["user"]))
            .collect();
        return Ok(json!({ "interested": users }));
    }
    let events: Vec<_> = visible
        .into_iter()
        .map(|e| {
            pick(
                e,
                &[
                    "id",
                    "name",
                    "description",
                    "scheduled_start_time",
                    "scheduled_end_time",
                    "status",
                    "channel_id",
                    "entity_metadata",
                    "recurrence_rule",
                    "user_count",
                    "creator_id",
                ],
            )
        })
        .collect();
    Ok(
        json!({ "status_values": { "1": "scheduled", "2": "active", "3": "completed", "4": "canceled" }, "events": events }),
    )
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Status {
    Active = 2,
    Completed = 3,
    Canceled = 4,
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Repeat {
    Daily,
    Weekdays,
    Weekly,
    EveryTwoWeeks,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Event {
    event_id: Option<String>,
    name: Option<String>,
    description: Option<String>,
    /// Such as 2026-01-31T18:30:00+01:00.
    start_time: Option<String>,
    /// Needed when the event is at a location.
    end_time: Option<String>,
    /// Voice or stage channel where it happens.
    channel_id: Option<String>,
    /// Or a place outside Discord, such as an address or link.
    location: Option<String>,
    /// Cover picture as an https address or data URI.
    image: Option<String>,
    repeat: Option<Repeat>,
    /// Start, end or cancel an existing event.
    status: Option<Status>,
}

async fn save_event(d: &mut Draft<'_>, a: Event) -> Result<()> {
    let mut body = Map::new();
    if let Some(name) = &a.name {
        body.insert("name".into(), json!(name));
    }
    if let Some(text) = &a.description {
        body.insert("description".into(), json!(text));
    }
    if let Some(time) = &a.start_time {
        body.insert(
            "scheduled_start_time".into(),
            json!(iso_time(time, "start_time")?),
        );
    }
    if let Some(time) = &a.end_time {
        body.insert(
            "scheduled_end_time".into(),
            json!(iso_time(time, "end_time")?),
        );
    }
    if let Some(status) = a.status {
        body.insert("status".into(), json!(status as u8));
    }
    let mut place = None;
    match (&a.channel_id, &a.location) {
        (Some(_), Some(_)) => return deny("Give either channel_id or location, not both."),
        (Some(channel), None) => {
            let channel = d.channel(channel).await?;
            if !channel.is_voice() {
                return deny("Events can only be in voice or stage channels.");
            }
            body.insert("channel_id".into(), json!(id(channel.id)));
            body.insert(
                "entity_type".into(),
                json!(if channel.kind == kind::STAGE { 1 } else { 2 }),
            );
            place = Some(channel);
        }
        (None, Some(location)) => {
            body.insert("entity_metadata".into(), json!({ "location": location }));
            body.insert("entity_type".into(), json!(3));
            body.insert("channel_id".into(), Value::Null);
        }
        (None, None) => {}
    }
    d.access
        .require(perm::MANAGE_EVENTS, place.as_ref().and_then(existing))?;
    if let Some(repeat) = a.repeat {
        let Some(start) = a.start_time.as_deref().and_then(crate::time::parse) else {
            return deny("repeat also needs start_time.");
        };
        // 1 January 1970 was a Thursday, and Discord counts from Monday.
        let weekday = (start.div_euclid(86400) + 3).rem_euclid(7);
        let (frequency, interval, days) = match repeat {
            Repeat::Daily => (3, 1, None),
            Repeat::Weekdays => (3, 1, Some(vec![0, 1, 2, 3, 4])),
            Repeat::Weekly => (2, 1, Some(vec![weekday])),
            Repeat::EveryTwoWeeks => (2, 2, Some(vec![weekday])),
        };
        let mut rule = json!({ "start": crate::time::format(start), "frequency": frequency, "interval": interval });
        if let Some(days) = days {
            rule["by_weekday"] = json!(days);
        }
        body.insert("recurrence_rule".into(), rule);
    }
    if let Some(image) = &a.image {
        crate::files::check(image)?;
    }
    if body.is_empty() && a.image.is_none() {
        return Ok(());
    }
    let details = differences(&Value::Null, &Value::Object(body.clone()));
    let path = format!("guilds/{}/scheduled-events", d.server_id());
    let mut step = if let Some(event) = &a.event_id {
        let event = parse_id(event, "event_id")?;
        let path = format!("{path}/{event}");
        let old = existing_event(d, &path).await?;
        let ends = matches!(a.status, Some(Status::Completed | Status::Canceled));
        Step::new(
            "PATCH",
            path,
            format!(
                "Update the event {}",
                quoted(old["name"].as_str().unwrap_or(""))
            ),
        )
        .risk_if(ends, "ending or cancelling an event cannot be undone")
    } else {
        if a.name.is_none()
            || a.start_time.is_none()
            || (a.channel_id.is_none() && a.location.is_none())
        {
            return deny("A new event needs a name, a start_time, and a channel_id or location.");
        }
        if a.location.is_some() && a.end_time.is_none() {
            return deny("An event at a location also needs an end_time.");
        }
        if a.location.is_none() {
            body.remove("entity_metadata");
        } else {
            body.remove("channel_id");
        }
        body.remove("status");
        body.insert("privacy_level".into(), json!(2));
        Step::new(
            "POST",
            path,
            format!(
                "Create the event {}",
                quoted(a.name.as_deref().unwrap_or(""))
            ),
        )
        .audit(100)
    };
    step.details = details;
    if let Some(image) = &a.image {
        step = step
            .detail(format!("image: {}", short(image)))
            .file("image", Some(image));
    }
    d.push(step.body(body.into()));
    Ok(())
}

/// Finds an event and checks that the user may manage it where it takes place now.
async fn existing_event(d: &Draft<'_>, path: &str) -> Result<Value> {
    let missing = "There is no such event, or you cannot see its channel.";
    let Some(event) = found(d.app.rest.get(d.server_id(), path).await)? else {
        return deny(missing);
    };
    let place = match event["channel_id"].as_str() {
        Some(channel) => match d.channel(channel).await {
            Ok(channel) => Some(channel),
            Err(_) => return deny(missing),
        },
        None => None,
    };
    d.access.require(perm::MANAGE_EVENTS, place.as_ref())?;
    Ok(event)
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EventId {
    event_id: String,
}

async fn delete_event(d: &mut Draft<'_>, a: EventId) -> Result<()> {
    let path = format!(
        "guilds/{}/scheduled-events/{}",
        d.server_id(),
        parse_id(&a.event_id, "event_id")?
    );
    let event = existing_event(d, &path).await?;
    d.push(
        Step::new(
            "DELETE",
            path,
            format!(
                "Delete the event {}",
                quoted(event["name"].as_str().unwrap_or(""))
            ),
        )
        .risk("the event and its list of interested people are lost"),
    );
    Ok(())
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Stage {
    channel_id: String,
    /// Starts the stage, or changes the topic of a running one.
    topic: Option<String>,
    /// Notify everyone when it starts. Needs the user's approval.
    notify_everyone: bool,
    /// End the running stage.
    end: bool,
}

async fn set_stage(d: &mut Draft<'_>, a: Stage) -> Result<()> {
    let channel = d.channel(&a.channel_id).await?;
    if channel.kind != kind::STAGE {
        return deny("That is not a stage channel.");
    }
    d.access.require(
        perm::MANAGE_CHANNELS | perm::MUTE_MEMBERS | perm::MOVE_MEMBERS,
        existing(&channel),
    )?;
    let path = format!("stage-instances/{}", id(channel.id));
    let live = match existing(&channel) {
        Some(_) => found(d.app.rest.get(d.server_id(), &path).await)?.is_some(),
        None => false,
    };
    let name = quoted(&channel.name);
    if a.end {
        if live {
            d.push(Step::new(
                "DELETE",
                path,
                format!("End the stage in {name}"),
            ));
        }
        return Ok(());
    }
    let Some(topic) = &a.topic else {
        return deny("Give a topic, or set end.");
    };
    if live {
        d.push(
            Step::new("PATCH", path, format!("Change the stage topic in {name}"))
                .detail(format!("topic: {topic}"))
                .body(json!({ "topic": topic })),
        );
        return Ok(());
    }
    if a.notify_everyone {
        d.access
            .require(perm::MENTION_EVERYONE, existing(&channel))?;
    }
    d.push(
        Step::new(
            "POST",
            "stage-instances",
            format!("Start a stage in {name}"),
        )
        .detail(format!("topic: {topic}"))
        .risk_if(a.notify_everyone, "it notifies everyone")
        .audit(83)
        .body(
            json!({ "channel_id": id(channel.id), "topic": topic, "privacy_level": 2,
            "send_start_notification": a.notify_everyone }),
        ),
    );
    Ok(())
}

// ---------- invites, webhooks, integrations ----------

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum AccessKind {
    Invites,
    Webhooks,
    Integrations,
    CommandPermissions,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AccessPoints {
    kind: AccessKind,
}

async fn access_points(app: &App, access: &Access, a: AccessPoints) -> Result<Value> {
    let s = access.server.id;
    let sees = |id: &Value| {
        let channel = id
            .as_str()
            .and_then(|c| c.parse().ok())
            .and_then(|c| access.server.channel(c));
        channel.is_some_and(|c| access.can_see(c))
    };
    match a.kind {
        AccessKind::Invites => {
            access.require(perm::MANAGE_GUILD, None)?;
            let list = app.rest.get(s, format!("guilds/{s}/invites")).await?;
            let list: Vec<_> = list
                .as_array()
                .into_iter()
                .flatten()
                .filter(|i| sees(&i["channel"]["id"]))
                .map(|i| {
                    let mut out = pick(
                        i,
                        &[
                            "code",
                            "uses",
                            "max_uses",
                            "max_age",
                            "temporary",
                            "created_at",
                            "expires_at",
                        ],
                    );
                    out["channel_id"] = i["channel"]["id"].clone();
                    out["inviter"] = user(&i["inviter"]);
                    out
                })
                .collect();
            Ok(json!({ "invites": list }))
        }
        AccessKind::Webhooks => {
            access.require(perm::MANAGE_WEBHOOKS, None)?;
            let list = app.rest.get(s, format!("guilds/{s}/webhooks")).await?;
            let list: Vec<_> = list
                .as_array()
                .into_iter()
                .flatten()
                .filter(|w| sees(&w["channel_id"]))
                .map(|w| {
                    let mut out = pick(w, &["id", "name", "channel_id", "application_id", "type"]);
                    out["created_by"] = user(&w["user"]);
                    // Discord only reveals the secret of webhooks that the bot itself made.
                    out["usable_by_guildwright"] = json!(w["token"].is_string());
                    out
                })
                .collect();
            Ok(json!({ "webhooks": list }))
        }
        AccessKind::Integrations => {
            access.require(perm::MANAGE_GUILD, None)?;
            let list = app.rest.get(s, format!("guilds/{s}/integrations")).await?;
            let list: Vec<_> = list
                .as_array()
                .into_iter()
                .flatten()
                .map(|i| {
                    let mut out = pick(i, &["id", "name", "type", "enabled", "scopes"]);
                    out["application_id"] = i["application"]["id"].clone();
                    out
                })
                .collect();
            Ok(json!({ "integrations": list }))
        }
        AccessKind::CommandPermissions => {
            access.require(perm::MANAGE_GUILD, None)?;
            let app_id = app.config.client_id;
            let list = app
                .rest
                .get(
                    s,
                    format!("applications/{app_id}/guilds/{s}/commands/permissions"),
                )
                .await?;
            Ok(
                json!({ "types": { "1": "role", "2": "member", "3": "channel" },
                "command_permissions": pick_all(&list, &["id", "permissions"]) }),
            )
        }
    }
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Invite {
    channel_id: String,
    /// Up to 60 days, 0 for never. Normally 1.
    expires_after_days: Option<u32>,
    /// Up to 100, 0 for no limit.
    max_uses: u32,
    /// Remove people again when they go offline, unless they get a role.
    temporary_membership: bool,
    /// Roles that everyone who uses this invite receives.
    role_ids: Vec<String>,
}

async fn save_invite(d: &mut Draft<'_>, a: Invite) -> Result<()> {
    let channel = d.channel(&a.channel_id).await?;
    d.access.require(perm::CREATE_INVITE, existing(&channel))?;
    let days = a.expires_after_days.unwrap_or(1);
    if days > 60 {
        return deny("Invites last at most 60 days, or 0 for no limit.");
    }
    let mut step = Step::new(
        "POST",
        format!("channels/{}/invites", id(channel.id)),
        format!("Create an invite to {}", quoted(&channel.name)),
    )
    .detail(if days == 0 {
        "never expires".into()
    } else {
        format!("expires after {days} days")
    })
    .detail(if a.max_uses == 0 {
        "no limit on uses".into()
    } else {
        format!("up to {} uses", a.max_uses)
    });
    let mut body = json!({ "max_age": days * 86400, "max_uses": a.max_uses, "temporary": a.temporary_membership, "unique": true });
    if !a.role_ids.is_empty() {
        d.access.require(perm::MANAGE_ROLES, None)?;
        let mut roles = Vec::new();
        for role in &a.role_ids {
            let role = d.role(role)?;
            step = step.detail(format!("gives the role {}", quoted(&role.name)));
            if let Some(risk) = d.check_give(&role)? {
                step = step.risk(format!("anyone with the link gets a role: {risk}"));
            }
            roles.push(id(role.id));
        }
        body["role_ids"] = json!(roles);
    }
    d.push(step.body(body));
    Ok(())
}

async fn revoke_invite(d: &mut Draft<'_>, a: Code) -> Result<()> {
    d.access.require(perm::MANAGE_GUILD, None)?;
    let path = format!("invites/{}", code(&a.code)?);
    // Invite codes are global, so make sure this one belongs here.
    let invite = found(d.app.rest.get(d.server_id(), &path).await)?;
    if invite.is_none_or(|i| i["guild"]["id"].as_str() != Some(&d.server_id().to_string())) {
        return deny("That invite does not belong to this server.");
    }
    d.push(Step::new(
        "DELETE",
        path,
        format!("Revoke the invite {}", quoted(&a.code)),
    ));
    Ok(())
}

/// Webhook IDs are global too. Returns the webhook only if it is in a channel the user sees.
pub async fn webhook(d: &Draft<'_>, text: &str) -> Result<(Value, Channel)> {
    let id = parse_id(text, "webhook_id")?;
    let missing = "There is no such webhook in this server.";
    let Some(hook) = found(
        d.app
            .rest
            .get(d.server_id(), format!("webhooks/{id}"))
            .await,
    )?
    else {
        return deny(missing);
    };
    if hook["guild_id"].as_str() != Some(&d.server_id().to_string()) {
        return deny(missing);
    }
    let channel = d.channel(hook["channel_id"].as_str().unwrap_or("")).await?;
    d.access
        .require(perm::MANAGE_WEBHOOKS, existing(&channel))?;
    Ok((hook, channel))
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Webhook {
    webhook_id: Option<String>,
    /// Channel it posts to. Needed for a new webhook.
    channel_id: Option<String>,
    name: Option<String>,
    /// Picture as an https address or data URI.
    avatar: Option<String>,
    /// Instead of a normal webhook: repost messages from this announcement channel into channel_id.
    follow_channel_id: Option<String>,
}

async fn save_webhook(d: &mut Draft<'_>, a: Webhook) -> Result<()> {
    let target = match &a.channel_id {
        Some(channel) => {
            let channel = d.channel(channel).await?;
            d.access
                .require(perm::MANAGE_WEBHOOKS, existing(&channel))?;
            Some(channel)
        }
        None => None,
    };
    if let Some(from) = &a.follow_channel_id {
        // Only channels of this server: the bot can see other customers' servers, this user cannot.
        let from = d.channel(from).await?;
        let Some(to) = target.filter(|_| from.kind == kind::ANNOUNCEMENT) else {
            return deny(
                "Following needs an announcement channel in follow_channel_id and a target in channel_id.",
            );
        };
        d.push(
            Step::new(
                "POST",
                format!("channels/{}/followers", id(from.id)),
                format!(
                    "Repost announcements from {} in {}",
                    quoted(&from.name),
                    quoted(&to.name)
                ),
            )
            .body(json!({ "webhook_channel_id": id(to.id) })),
        );
        return Ok(());
    }
    if let Some(avatar) = &a.avatar {
        crate::files::check(avatar)?;
    }
    let mut body = Map::new();
    if let Some(name) = &a.name {
        body.insert("name".into(), json!(name));
    }
    let step = if let Some(existing) = &a.webhook_id {
        let (hook, _) = webhook(d, existing).await?;
        if let Some(channel) = &target {
            body.insert("channel_id".into(), json!(id(channel.id)));
        }
        if body.is_empty() && a.avatar.is_none() {
            return Ok(());
        }
        let mut step = Step::new(
            "PATCH",
            format!("webhooks/{}", hook["id"].as_str().unwrap_or("")),
            format!(
                "Update the webhook {}",
                quoted(hook["name"].as_str().unwrap_or(""))
            ),
        );
        step.details = differences(&hook, &Value::Object(body.clone()));
        step
    } else {
        let (Some(channel), Some(name)) = (&target, &a.name) else {
            return deny("A new webhook needs a channel_id and a name.");
        };
        Step::new(
            "POST",
            format!("channels/{}/webhooks", id(channel.id)),
            format!(
                "Create the webhook {} in {}",
                quoted(name),
                quoted(&channel.name)
            ),
        )
        .audit(50)
    };
    d.push(step.body(body.into()).file("avatar", a.avatar.as_ref()));
    Ok(())
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WebhookId {
    webhook_id: String,
}

async fn delete_webhook(d: &mut Draft<'_>, a: WebhookId) -> Result<()> {
    let (hook, channel) = webhook(d, &a.webhook_id).await?;
    d.push(
        Step::new(
            "DELETE",
            format!("webhooks/{}", hook["id"].as_str().unwrap_or("")),
            format!(
                "Delete the webhook {} in {}",
                quoted(hook["name"].as_str().unwrap_or("")),
                quoted(&channel.name)
            ),
        )
        .risk("whatever posts through it stops working"),
    );
    Ok(())
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct CommandRule {
    role_id: Option<String>,
    member_id: Option<String>,
    channel_id: Option<String>,
    allowed: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CommandPermissions {
    /// Who and where. An empty list removes all special rules.
    rules: Vec<CommandRule>,
}

async fn command_permissions(d: &mut Draft<'_>, a: CommandPermissions) -> Result<()> {
    d.access
        .require(perm::MANAGE_GUILD | perm::MANAGE_ROLES, None)?;
    let app_id = d.app.config.client_id;
    let commands = d
        .app
        .rest
        .get(d.server_id(), format!("applications/{app_id}/commands"))
        .await?;
    let Some(command) = commands
        .as_array()
        .into_iter()
        .flatten()
        .find(|c| c["name"] == "mcp")
    else {
        return deny("The /mcp command was not found.");
    };
    let mut step = Step::new("PUT",
        format!("applications/{app_id}/guilds/{}/commands/{}/permissions", d.server_id(), command["id"].as_str().unwrap_or("")),
        "Change who may use the /mcp command")
        .risk("it decides who can control AI access. The command itself still only obeys the owner and administrators");
    let mut list = Vec::new();
    for rule in &a.rules {
        let (target, kind, who) = match (&rule.role_id, &rule.member_id, &rule.channel_id) {
            (Some(role), None, None) => {
                let role = d.role(role)?;
                (role.id, 1, format!("role {}", quoted(&role.name)))
            }
            (None, Some(member), None) => {
                let member = parse_id(member, "member_id")?;
                (member, 2, format!("member {member}"))
            }
            (None, None, Some(channel)) => {
                let channel = d.channel(channel).await?;
                (channel.id, 3, format!("channel {}", quoted(&channel.name)))
            }
            _ => return deny("Each rule needs exactly one of role_id, member_id or channel_id."),
        };
        step = step.detail(format!(
            "{who}: {}",
            if rule.allowed {
                "allowed"
            } else {
                "not allowed"
            }
        ));
        list.push(json!({ "id": id(target), "type": kind, "permission": rule.allowed }));
    }
    d.push(step.body(json!({ "permissions": list })));
    Ok(())
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct IntegrationId {
    /// ID from list_access_points with kind integrations.
    integration_id: String,
}

async fn remove_integration(d: &mut Draft<'_>, a: IntegrationId) -> Result<()> {
    d.access.require(perm::MANAGE_GUILD, None)?;
    let wanted = parse_id(&a.integration_id, "integration_id")?.to_string();
    let list = d
        .app
        .rest
        .get(
            d.server_id(),
            format!("guilds/{}/integrations", d.server_id()),
        )
        .await?;
    let Some(item) = list
        .as_array()
        .into_iter()
        .flatten()
        .find(|i| i["id"] == wanted.as_str())
    else {
        return deny("There is no such integration.");
    };
    if item["application"]["id"].as_str() == Some(&d.app.config.client_id.to_string()) {
        return deny("Guildwright does not remove itself. The owner can kick it in Discord.");
    }
    if let Some(bot) = item["application"]["bot"]["id"].as_str() {
        d.check_member(parse_id(bot, "bot ID")?, true).await?;
    }
    d.push(
        Step::new(
            "DELETE",
            format!("guilds/{}/integrations/{wanted}", d.server_id()),
            format!(
                "Remove the integration {}",
                quoted(item["name"].as_str().unwrap_or(""))
            ),
        )
        .risk("the bot or service behind it leaves the server, and its webhooks are deleted"),
    );
    Ok(())
}
