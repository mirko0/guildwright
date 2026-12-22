//! Slash commands, delivered by Discord as signed HTTP requests.

use crate::{
    db::now,
    discord::{App, Denied, SharedApp, log_text},
    model::perm,
    rest::Call,
};
use axum::{
    Json,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use ring::signature::{ED25519, UnparsedPublicKey};
use serde_json::{Value, json};
use twilight_http::request::Method;

/// Rejects old requests, so a captured one cannot be sent again later.
const MAX_AGE: i64 = 300;
/// How changes made with /mcp appear in the history.
const COMMAND: &str = "/mcp";

pub fn signature_is_valid(public_key: &[u8], headers: &HeaderMap, body: &[u8], now: i64) -> bool {
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let (Some(signature), Some(timestamp)) = (
        header("x-signature-ed25519").and_then(crate::config::decode_hex),
        header("x-signature-timestamp"),
    ) else {
        return false;
    };
    let fresh = timestamp
        .parse::<i64>()
        .is_ok_and(|t| now.saturating_sub(t).saturating_abs() <= MAX_AGE);
    let message = [timestamp.as_bytes(), body].concat();
    fresh
        && UnparsedPublicKey::new(&ED25519, public_key)
            .verify(&message, &signature)
            .is_ok()
}

pub async fn handle(
    State(app): State<SharedApp>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, StatusCode> {
    if !signature_is_valid(&app.config.public_key, &headers, &body, now()) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let interaction: Value = serde_json::from_slice(&body).map_err(|_| StatusCode::BAD_REQUEST)?;
    match interaction["type"].as_u64() {
        Some(1) => Ok(Json(json!({ "type": 1 }))),
        // For everyone, also in a private chat with the bot.
        Some(2) if interaction["data"]["name"] == "invite" => Ok(link(
            "Add Guildwright to a server where you have the Manage Server permission. The server's owner can then connect an AI app to it.",
            "Add Guildwright",
            app.config.install_url(),
        )),
        Some(2) if interaction["data"]["name"] == "panel" => Ok(link(
            "Manage your AI connections, your servers and changes that wait for your approval. Sign in there with Discord.",
            "Open the panel",
            app.config.panel_url(),
        )),
        Some(2) => {
            let text = command(&app, &interaction).await.unwrap_or_else(|error| {
                tracing::error!(error = log_text(&error), "slash command failed");
                "Something went wrong. Please try again.".into()
            });
            // Flag 64: only the person who ran the command sees the reply.
            Ok(Json(json!({
                "type": 4,
                "data": { "content": text, "flags": 64, "allowed_mentions": { "parse": [] } }
            })))
        }
        // A button or menu in one of our own messages, or a pop-up that it opened.
        Some(3 | 5) => Ok(Json(crate::interfaces::click(&app, &interaction).await)),
        _ => Err(StatusCode::BAD_REQUEST),
    }
}

/// A reply with a button that opens a page. Only the person who ran the command sees it.
fn link(text: &str, label: &str, url: String) -> Json<Value> {
    let button = json!({ "type": 2, "style": 5, "label": label, "url": url });
    Json(json!({
        "type": 4,
        "data": { "content": text, "components": [{ "type": 1, "components": [button] }], "flags": 64 }
    }))
}

fn id(v: &Value) -> Option<u64> {
    v.as_str().and_then(|s| s.parse().ok())
}

/// User mentions, with role, everyone and formatting tricks removed from free text.
fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !"`*_~|<>@".contains(*c))
        .take(120)
        .collect()
}

async fn command(app: &App, interaction: &Value) -> anyhow::Result<String> {
    let (Some(guild), Some(user)) = (
        id(&interaction["guild_id"]),
        id(&interaction["member"]["user"]["id"]),
    ) else {
        return Ok("Use this command inside a server.".into());
    };
    let sub = &interaction["data"]["options"][0];
    let name = sub["name"].as_str().unwrap_or("");
    let option = |name: &str| {
        sub["options"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|o| o["name"] == name)
            .map_or(&Value::Null, |o| &o["value"])
    };
    // Anyone may end their own connections, whatever their role here.
    if name == "disconnect" {
        let count = app.db.disconnect_user(user)?;
        return Ok(format!(
            "Disconnected {count} AI app(s) from your account, in all servers."
        ));
    }
    let permissions = id(&interaction["member"]["permissions"]).unwrap_or(0);
    let Some((_, owner)) = app.live_owner(guild, false).await? else {
        return Ok("Invite Guildwright to this server first.".into());
    };
    let is_owner = owner == user;
    if !is_owner && permissions & perm::ADMINISTRATOR == 0 {
        return Ok("Only the server owner or an administrator can use this.".into());
    }
    let allow = option("allow").as_bool().unwrap_or(false);
    // An administrator may switch interfaces off in an emergency, like AI access.
    let owner_only = matches!(
        name,
        "resume" | "grant" | "revoke" | "confirm" | "messages" | "forget"
    ) || name == "interfaces" && allow;
    if owner_only && !is_owner {
        return Ok("Only the server owner can use this.".into());
    }
    let mut text: String = match name {
        "status" => {
            let state = if app.db.is_paused(guild)? {
                "**paused**"
            } else {
                "**active**"
            };
            let reading = if !app.config.message_reading {
                "AI apps cannot read messages."
            } else if app.db.message_reading(guild)? {
                "Reading messages is allowed."
            } else {
                "Reading messages is off."
            };
            let interfaces = match app.db.interfaces(guild)?.len() {
                0 => String::new(),
                n if app.db.interfaces_off(guild)? => format!(" {n} interface(s), switched off."),
                n => format!(" {n} interface(s) for members."),
            };
            format!(
                "AI access is {state}. {reading}{interfaces}\nThe owner, and members given access with `/mcp grant`, can connect an AI app using this address:\n`{}`\nManage access and connected apps here: <{}>",
                app.config.mcp_url(),
                app.config.panel_url()
            )
        }
        "pause" => {
            app.db.set_paused(guild, user, true)?;
            app.db.note(guild, user, COMMAND, "Paused AI access")?;
            "All AI access to this server is paused. The owner can undo this with `/mcp resume`. Buttons and menus for members keep working; `/mcp interfaces` turns those off."
                .into()
        }
        "resume" => {
            app.db.set_paused(guild, user, false)?;
            app.db.note(guild, user, COMMAND, "Resumed AI access")?;
            "AI access is active again.".into()
        }
        "grant" => {
            let (Some(member), Some(level)) = (id(option("user")), option("level").as_str()) else {
                return Ok("Choose a user and a level.".into());
            };
            if interaction["data"]["resolved"]["users"][member.to_string()]["bot"] == true {
                return Ok("Bots cannot be given access.".into());
            }
            let days = option("days").as_i64().map(|d| d.clamp(1, 365));
            let expires = days.map(|d| now() + d * 86400);
            let given = app
                .give_access(guild, owner, member, level, expires, COMMAND)
                .await;
            if let Err(error) = given {
                return match error.downcast::<Denied>() {
                    Ok(Denied(reason)) => Ok(reason),
                    Err(error) => Err(error),
                };
            }
            let until = days.map_or("until you revoke it".into(), |d| format!("for {d} days"));
            format!(
                "<@{member}> now has **{level}** access {until}. Through AI they can still only do what their own Discord roles allow.\nThey connect with this address: `{}`",
                app.config.mcp_url()
            )
        }
        "revoke" => match id(option("user")) {
            Some(member) if app.db.remove_grant(guild, member)? => {
                let what = format!("Removed the access of member {member}");
                app.db.note(guild, user, COMMAND, &what)?;
                format!("<@{member}> no longer has AI access to this server.")
            }
            _ => "That user had no access.".into(),
        },
        "confirm" => {
            let count = app.db.confirm_grants(guild, owner)?;
            let what = "Kept the access that the previous owner gave";
            app.db.note(guild, user, COMMAND, what)?;
            format!(
                "Confirmed {count} access entries made by the previous owner. See them with `/mcp access`."
            )
        }
        "messages" if app.config.message_reading => {
            app.db.set_message_reading(guild, user, allow)?;
            if allow {
                "AI apps may now read messages here, but only in channels that the connected person can read, and only if they allowed it when connecting. The messages are sent to that person's AI service. Please tell your members."
            } else {
                "AI apps can no longer read messages in this server."
            }
            .into()
        }
        "interfaces" => {
            app.db.set_interfaces_off(guild, user, !allow)?;
            let (what, text) = if allow {
                (
                    "Turned interfaces on",
                    "Members can use the buttons and menus made with Guildwright again.",
                )
            } else {
                (
                    "Turned interfaces off",
                    "The buttons and menus made with Guildwright no longer do anything. The owner can undo this with `/mcp interfaces`.",
                )
            };
            app.db.note(guild, user, COMMAND, what)?;
            text.into()
        }
        "access" => {
            let mut out = String::new();
            for g in app.db.grants(guild)? {
                let state = if g.granted_by != owner {
                    " (suspended: given by the previous owner, see `/mcp confirm`)".into()
                } else {
                    match g.expires {
                        Some(t) if t <= now() => " (expired)".into(),
                        Some(t) => format!(" until <t:{t}:d>"),
                        None => String::new(),
                    }
                };
                out.push_str(&format!("- <@{}>: {}{state}\n", g.user_id, g.level));
            }
            if out.is_empty() {
                out = "Nobody besides the owner.\n".into();
            }
            let apps: String = app
                .db
                .connected_apps(guild)?
                .iter()
                .map(|(user, name)| format!("- {} (<@{user}>)\n", plain(name)))
                .collect();
            let apps = if apps.is_empty() {
                "None.\n".into()
            } else {
                apps
            };
            format!("**Access**\n{out}**Connected AI apps** (names are not verified)\n{apps}")
        }
        "log" => {
            let lines: String = app
                .db
                .recent_actions(guild, 20)?
                .iter()
                .map(|a| {
                    let result = if a.outcome == "ok" { "done" } else { "failed" };
                    format!(
                        "- <t:{}:R> {} ({result}), for <@{}> with {}\n",
                        a.at,
                        plain(&a.detail),
                        a.user_id,
                        plain(&a.client_name)
                    )
                })
                .collect();
            if lines.is_empty() {
                "No changes yet.".into()
            } else {
                lines
            }
        }
        "forget" if option("confirm").as_bool() == Some(true) => {
            app.db.forget_server(guild)?;
            "Everything stored about this server is deleted: access, connections, history and saved states. Backups follow within 7 days. To stop using Guildwright, also remove it from the server."
                .into()
        }
        "forget" => "Nothing was deleted. Set confirm to True if you are sure.".into(),
        _ => "Unknown command.".into(),
    };
    // Discord's limit is 2000 characters.
    if text.chars().count() > 1900 {
        text = text.chars().take(1900).collect::<String>() + "\n...";
    }
    Ok(text)
}

pub async fn register(app: &App) -> anyhow::Result<()> {
    let sub = |name: &str, description: &str, options: Value| json!({ "type": 1, "name": name, "description": description, "options": options });
    let user = || json!({ "type": 6, "name": "user", "description": "Member of this server", "required": true });
    let yes = |name: &str, text: &str| json!([{ "type": 5, "name": name, "description": text, "required": true }]);
    let level = |name: &str, value: &str| json!({ "name": name, "value": value });
    let mut command = json!([{
        "type": 1,
        "name": "mcp",
        "description": "Control AI access to this server",
        "default_member_permissions": perm::ADMINISTRATOR.to_string(),
        "contexts": [0],
        "options": [
            sub("status", "Show whether AI access is active", json!([])),
            sub("pause", "Stop all AI access to this server now", json!([])),
            sub("resume", "Allow AI access again (owner only)", json!([])),
            sub("grant", "Let a member use AI on this server (owner only)", json!([
                user(),
                { "type": 3, "name": "level", "description": "What they may do", "required": true, "choices": [
                    level("viewer: only look", "viewer"),
                    level("builder: channels, roles, settings, messages", "builder"),
                    level("moderator: members and messages", "moderator"),
                    level("full: everything", "full"),
                ] },
                { "type": 4, "name": "days", "description": "Ends after this many days", "min_value": 1, "max_value": 365 },
            ])),
            sub("revoke", "Take a member's AI access away (owner only)", json!([user()])),
            sub("access", "Show who has access and which AI apps are connected", json!([])),
            sub("confirm", "Keep the access that the previous owner gave (owner only)", json!([])),
            sub("log", "Show the latest changes made by AI, and changes of access", json!([])),
            sub("messages", "Allow or stop reading messages (owner only)", yes("allow", "Whether AI apps may read messages here")),
            sub("interfaces", "Turn buttons and menus for members on (owner only) or off", yes("allow", "Whether members can use them")),
            sub("disconnect", "Disconnect all AI apps from your own account", json!([])),
            sub("forget", "Delete everything stored about this server (owner only)", yes("confirm", "This cannot be undone")),
        ]
    }, {
        "type": 1,
        "name": "invite",
        "description": "Get the link to add Guildwright to your own server",
        "contexts": [0, 1],
    }, {
        "type": 1,
        "name": "panel",
        "description": "Open the Guildwright website to manage your servers and AI apps",
        "contexts": [0, 1],
    }]);
    if !app.config.message_reading
        && let Some(options) = command[0]["options"].as_array_mut()
    {
        options.retain(|o| o["name"] != "messages");
    }
    app.rest
        .call(Call {
            server: 0,
            method: Method::Put,
            path: format!("applications/{}/commands", app.config.client_id),
            body: Some(&command),
            reason: None,
            upload: None,
            bot: true,
        })
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    #[test]
    fn checks_signature_and_age() {
        let key = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        let public = key.public_key().as_ref();
        let sign = |time: &str, body: &str| {
            let sig = key.sign(format!("{time}{body}").as_bytes());
            let hex: String = sig.as_ref().iter().map(|b| format!("{b:02x}")).collect();
            let mut headers = HeaderMap::new();
            headers.insert("x-signature-ed25519", hex.parse().unwrap());
            headers.insert("x-signature-timestamp", time.parse().unwrap());
            headers
        };
        let good = sign("1000", "{}");
        assert!(signature_is_valid(public, &good, b"{}", 1010));
        assert!(
            !signature_is_valid(public, &good, b"{ }", 1010),
            "changed body"
        );
        assert!(!signature_is_valid(public, &good, b"{}", 2000), "too old");
        assert!(
            !signature_is_valid(&[1; 32], &good, b"{}", 1010),
            "other key"
        );
        assert!(
            !signature_is_valid(public, &HeaderMap::new(), b"{}", 1010),
            "unsigned"
        );
    }
}
