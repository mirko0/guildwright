//! Buttons and menus for members: what they may do, and what happens on a click. Forms and
//! tickets continue in requests.rs.
//!
//! An interface is a message of ours together with a stored list of what its controls do. A click
//! only tells us which control was used; what it does is read from the database, and whether that
//! is still harmless is checked again every time.

use crate::{
    db::InterfaceRow,
    discord::{App, SharedApp, log_text},
    model::{Actor, Role, Server, perm},
    requests::{self, Ask, Asked},
    rest::{COMMANDS, Call, encode, status},
};
use anyhow::{Context, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};
use twilight_http::request::Method;

/// Starts the ID of every control of ours.
const PREFIX: &str = "gw";
/// Only the person who clicked sees the answer.
pub const PRIVATE: u64 = 64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Toggle,
    Give,
    Take,
}

/// A button, or one option of a menu.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    /// IDs as text, because a plan fills in those of new roles only when it runs.
    pub roles: Vec<String>,
    pub mode: Mode,
    pub reply: Option<String>,
    /// How Discord shows this option, in a menu that opens privately.
    pub option: Option<Value>,
    /// A form or ticket. Left out when unused, so that older controls keep their key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask: Option<Ask>,
}

impl Choice {
    fn role_ids(&self) -> Vec<u64> {
        self.roles.iter().filter_map(|r| r.parse().ok()).collect()
    }
}

/// A menu of roles. It opens privately, so that it can show what the member already has.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RoleMenu {
    pub label: String,
    pub several: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Control {
    /// Role that a member needs to use this.
    pub needs: Option<String>,
    pub menu: Option<RoleMenu>,
    pub choices: Vec<Choice>,
}

impl Control {
    /// What it does that needs approval, without texts: roles that change, and copies of tickets.
    pub fn effect(&self) -> Option<Value> {
        let roles: Vec<_> = (self.choices.iter())
            .map(|c| (&c.roles, c.mode, c.ask.as_ref().and_then(Ask::gives)))
            .collect();
        let copies: Vec<_> = (self.choices.iter())
            .map(|c| c.ask.as_ref().and_then(Ask::copies))
            .collect();
        let any = (roles.iter()).any(|(r, _, by_staff)| !r.is_empty() || by_staff.is_some())
            || copies.iter().any(Option::is_some);
        any.then(|| {
            json!([
                self.needs,
                self.menu.as_ref().map(|m| m.several),
                roles,
                copies
            ])
        })
    }
}

/// By key. A control that changes gets a new key, so an outdated button never does something else.
pub type Controls = BTreeMap<String, Control>;

pub fn control_id(key: &str) -> String {
    format!("{PREFIX}:{key}")
}

/// What a click changes for one member.
#[derive(Debug, Default, PartialEq)]
struct Changes {
    give: Vec<u64>,
    take: Vec<u64>,
    replies: Vec<String>,
}

fn press(choice: &Choice, held: &[u64]) -> Changes {
    let roles = choice.role_ids();
    let (have, lack): (Vec<u64>, Vec<u64>) = roles.iter().partition(|r| held.contains(r));
    let (give, take) = match choice.mode {
        Mode::Give => (lack, vec![]),
        Mode::Take => (vec![], have),
        Mode::Toggle if lack.is_empty() => (vec![], have),
        Mode::Toggle => (lack, vec![]),
    };
    // A welcome text would be wrong when a toggle just took the role away.
    let away = choice.mode == Mode::Toggle && !take.is_empty();
    Changes {
        give,
        take,
        replies: choice.reply.iter().filter(|_| !away).cloned().collect(),
    }
}

fn has_all(choice: &Choice, held: &[u64]) -> bool {
    choice.role_ids().iter().all(|r| held.contains(r))
}

/// The member ends up with exactly the chosen options of the menu.
fn choose(control: &Control, picked: &[usize], held: &[u64]) -> Changes {
    let mut out = Changes::default();
    let chosen = |n: &usize| picked.contains(n);
    let wanted: Vec<u64> = (control.choices.iter().enumerate())
        .filter(|(n, _)| chosen(n))
        .flat_map(|(_, c)| c.role_ids())
        .collect();
    for (n, choice) in control.choices.iter().enumerate() {
        if chosen(&n) && !has_all(choice, held) {
            out.replies.extend(choice.reply.clone());
        }
        // An option that was not shown as chosen was not given up either.
        if !chosen(&n) && has_all(choice, held) {
            out.take.extend(choice.role_ids());
        }
    }
    out.give = wanted
        .iter()
        .filter(|r| !held.contains(r))
        .copied()
        .collect();
    out.take.retain(|r| !wanted.contains(r));
    for list in [&mut out.give, &mut out.take] {
        list.sort_unstable();
        list.dedup();
    }
    out
}

/// Why members cannot get or drop this role by themselves right now, if so.
pub fn problem(server: &Server, bot: &Actor, role: u64, give: bool) -> Option<String> {
    let Some(role) = server.role(role) else {
        return Some("one of its roles no longer exists".into());
    };
    let name = crate::tools::quoted(&role.name);
    if role.managed || role.id == server.id {
        return Some(format!("{name} cannot be given to members"));
    }
    if !bot.has(perm::MANAGE_ROLES) {
        return Some("Guildwright needs the Manage Roles permission".into());
    }
    if !bot.above(role.rank()) {
        return Some(format!(
            "the Guildwright role is not above {name}; drag it higher in Server Settings > Roles"
        ));
    }
    let powers = if give { gained(server, role) } else { 0 };
    (powers != 0).then(|| {
        format!(
            "{name} has powerful permissions, which an interface never gives: {}",
            perm::names(powers).join(", ")
        )
    })
}

/// Powerful permissions that a role adds to what everyone has, anywhere in the server.
pub fn gained(server: &Server, role: &Role) -> u64 {
    let everyone = server.role(server.id).map_or(0, |r| r.permissions);
    let own = role.permissions & perm::POWERFUL & !everyone;
    let powers = server.powers(role);
    powers
        .channels
        .iter()
        .fold(own, |all, (_, bits)| all | bits)
}

/// Problems of all controls of an interface, for the AI to report.
pub fn problems(server: &Server, bot: &Actor, controls: &Controls) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for control in controls.values() {
        for choice in &control.choices {
            let give = choice.mode != Mode::Take;
            let roles = choice.role_ids();
            out.extend(roles.iter().filter_map(|r| problem(server, bot, *r, give)));
            if let Some(ask) = &choice.ask {
                let given = ask.gives().map_or(&[][..], |(roles, _)| roles);
                let given = given.iter().filter_map(|r| r.parse().ok());
                out.extend(given.filter_map(|r| problem(server, bot, r, true)));
                out.extend(requests::problems(server, bot, ask));
            }
        }
        let needed = control.needs.as_ref().and_then(|n| n.parse().ok());
        if needed.is_some_and(|n| server.role(n).is_none()) {
            out.push("the role that members need for a control no longer exists".into());
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Remembers or forgets an interface after its message was posted, edited or deleted.
pub fn store(app: &App, server: u64, user: u64, change: &Value, answer: &Value) -> Result<()> {
    if let Some(gone) = id(&change["delete"]) {
        return app.db.delete_interface(server, gone);
    }
    let message = id(&change["message_id"]).or_else(|| id(&answer["id"]));
    app.db.save_interface(
        server,
        &InterfaceRow {
            message: message.context("Discord did not return the message")?,
            channel: id(&change["channel_id"]).context("interface without a channel")?,
            user,
            title: change["title"].as_str().unwrap_or("").to_owned(),
            design: change["design"].to_string(),
            controls: change["controls"].to_string(),
        },
    )
}

pub fn id(v: &Value) -> Option<u64> {
    v.as_str().and_then(|s| s.parse().ok())
}

// ---------- clicks ----------

/// Mentions show a role in its colour. They notify only where a message allows it.
pub fn mentions(roles: &[u64]) -> String {
    let list: Vec<_> = roles.iter().map(|r| format!("<@&{r}>")).collect();
    list.join(", ")
}

fn describe(changes: &Changes) -> String {
    let mut lines = changes.replies.clone();
    if !changes.give.is_empty() && lines.is_empty() {
        lines.push(format!("✅ You now have {}.", mentions(&changes.give)));
    }
    if !changes.take.is_empty() {
        lines.push(format!("Removed: {}.", mentions(&changes.take)));
    }
    if lines.is_empty() {
        lines.push("Nothing changed: your roles are already like that.".into());
    }
    // Discord's limit is 2000 characters.
    lines.join("\n").chars().take(2000).collect()
}

pub fn message(text: &str) -> Value {
    json!({ "content": text, "allowed_mentions": { "parse": [] } })
}

pub fn reply(text: &str) -> Value {
    let mut data = message(text);
    data["flags"] = json!(PRIVATE);
    json!({ "type": 4, "data": data })
}

/// A menu of roles as one member sees it: what they have is already chosen.
fn own_menu(control: &Control, key: &str, interface: u64, held: &[u64]) -> Value {
    let several = control.menu.as_ref().is_some_and(|m| m.several);
    let mut left = if several { usize::MAX } else { 1 };
    let options: Vec<Value> = (control.choices.iter())
        .map(|choice| {
            let mut option = choice.option.clone().unwrap_or_default();
            let chosen = left > 0 && has_all(choice, held);
            left -= usize::from(chosen);
            option["default"] = json!(chosen);
            option
        })
        .collect();
    let most = if several { options.len() } else { 1 };
    json!([{ "type": 1, "components": [{
        "type": 3,
        "custom_id": format!("{}:{interface}", control_id(key)),
        "placeholder": control.menu.as_ref().map(|m| &m.label),
        "min_values": 0,
        "max_values": most,
        "options": options,
    }] }])
}

/// The first answer to a click. Changing roles can take longer than the 3 seconds that Discord
/// waits, so it goes on in the background.
pub async fn click(app: &SharedApp, interaction: &Value) -> Value {
    let used = interaction["data"]["custom_id"].as_str().unwrap_or("");
    let answer = if used.split(':').next() == Some(requests::PREFIX) {
        requests::act(app, interaction)
    } else {
        answer(app, interaction).await
    };
    match answer {
        Ok(answer) => answer,
        Err(error) => {
            tracing::error!(error = log_text(&error), "a click failed");
            reply("Something went wrong. Please try again.")
        }
    }
}

async fn answer(app: &SharedApp, interaction: &Value) -> Result<Value> {
    let data = &interaction["data"];
    let member = &interaction["member"];
    let mut parts = data["custom_id"].as_str().unwrap_or("").split(':');
    let (prefix, key, other) = (parts.next(), parts.next(), parts.next());
    // Only in a pop-up, and in the button that sends a form again.
    let named_choice: Option<usize> = parts.next().and_then(|n| n.parse().ok());
    // A private menu names the interface it belongs to, because it is a message of its own.
    let interface = other
        .and_then(|o| o.parse().ok())
        .or_else(|| id(&interaction["message"]["id"]));
    let (Some(PREFIX), Some(key), Some(interface), Some(server), Some(user)) = (
        prefix,
        key,
        interface,
        id(&interaction["guild_id"]),
        id(&member["user"]["id"]),
    ) else {
        return Ok(reply("This does not work here."));
    };
    if !app.allow_click(user) {
        return Ok(reply("That was a bit fast. Try again in a few seconds."));
    }
    let Some(row) = app.db.interface(server, interface)? else {
        return Ok(reply("This is no longer active."));
    };
    if app.db.interfaces_off(server)? {
        return Ok(reply("The server's staff switched this off for now."));
    }
    let controls: Controls = serde_json::from_str(&row.controls)?;
    let Some(control) = controls.get(key) else {
        return Ok(reply(
            "This was just changed. Please use the updated message.",
        ));
    };
    let held: Vec<u64> = member["roles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(id)
        .collect();
    if let Some(needed) = &control.needs
        && !needed.parse().is_ok_and(|n| held.contains(&n))
    {
        return Ok(reply(&format!("You need the role <@&{needed}> for this.")));
    }
    let picked: Vec<usize> = (data["values"].as_array().into_iter().flatten())
        .filter_map(|v| v.as_str()?.parse().ok())
        .collect();
    let number = named_choice.or(picked.first().copied()).unwrap_or(0);
    if let Some(choice) = control.choices.get(number)
        && let Some(ask) = &choice.ask
    {
        let asked = Asked {
            server,
            interface,
            key,
            choice: number,
            ask,
            reply: choice.reply.as_deref(),
            again: named_choice.is_some(),
        };
        return requests::start(app, asked, interaction).await;
    }
    if interaction["type"] == 5 {
        return Ok(reply(
            "This was just changed. Please use the updated message.",
        ));
    }
    let from_menu = data["component_type"] == 3;
    if control.menu.is_some() && !from_menu {
        let mut out = reply("Choose what you want. Remove a choice to drop that role.");
        out["data"]["components"] = own_menu(control, key, interface, &held);
        return Ok(out);
    }
    let changes = if control.menu.is_some() {
        choose(control, &picked, &held)
    } else {
        let choice = control.choices.get(number);
        press(choice.context("a choice that does not exist")?, &held)
    };
    if changes.give.is_empty() && changes.take.is_empty() && control.menu.is_none() {
        return Ok(reply(&describe(&changes)));
    }
    let token = interaction["token"]
        .as_str()
        .context("click without a token")?;
    let click = Click {
        server,
        user,
        title: row.title,
        token: token.to_owned(),
        menu: control
            .menu
            .is_some()
            .then(|| (control.clone(), key.to_owned(), interface)),
        held,
        changes,
    };
    // 6 keeps the private menu as it is until the result is there; 5 shows "thinking".
    let first = if click.menu.is_some() {
        json!({ "type": 6 })
    } else {
        json!({ "type": 5, "data": { "flags": PRIVATE } })
    };
    app.tasks.spawn(finish(app.clone(), click));
    Ok(first)
}

struct Click {
    server: u64,
    user: u64,
    title: String,
    /// Lets us answer this one click for 15 minutes. Never logged or stored.
    token: String,
    menu: Option<(Control, String, u64)>,
    held: Vec<u64>,
    changes: Changes,
}

async fn finish(app: SharedApp, mut click: Click) {
    let title: String = (click.title.chars())
        .filter(|c| !c.is_control())
        .take(80)
        .collect();
    let reason = format!("Chosen by the member in \"{title}\"");
    let all: Vec<_> = (click.changes.give.iter().map(|r| (*r, true)))
        .chain(click.changes.take.iter().map(|r| (*r, false)))
        .collect();
    let held = &mut click.held;
    let keep = |role: u64, given: bool| {
        held.retain(|r| *r != role);
        if given {
            held.push(role);
        }
    };
    let changed = change_roles(&app, click.server, click.user, &all, &reason, keep).await;
    let text = match changed {
        Ok(None) => describe(&click.changes),
        Ok(Some(why)) => {
            tracing::info!(server = click.server, "a click was refused");
            format!("That is not possible at the moment. Please tell the server's staff: {why}.")
        }
        Err(error) => {
            tracing::warn!(error = log_text(&error), "a click could not change roles");
            "Discord did not accept that. Please try again later, or tell the server's staff."
                .into()
        }
    };
    let mut body = message(&text);
    if let Some((control, key, interface)) = &click.menu {
        body["components"] = own_menu(control, key, *interface, &click.held);
    }
    answer_later(&app, &click.token, false, &body).await;
}

/// Changes our first answer to a click, or adds another message after it.
pub async fn answer_later(app: &App, token: &str, another: bool, body: &Value) {
    let path = format!("webhooks/{}/{}", app.config.client_id, encode(token));
    let (method, path) = if another {
        (Method::Post, path)
    } else {
        (Method::Patch, format!("{path}/messages/@original"))
    };
    // Discord knows the answer only after it has received our first one, which may still be on
    // its way when there was nothing to change.
    for wait in [250, 1000, 3000] {
        tokio::time::sleep(Duration::from_millis(wait)).await;
        let answered = app
            .rest
            .call(Call {
                server: COMMANDS,
                method,
                path: path.clone(),
                body: Some(body),
                reason: None,
                upload: None,
                bot: false,
            })
            .await;
        match answered {
            Err(error) if status(&error) == Some(404) => {}
            Err(error) => {
                tracing::warn!(error = log_text(&error), "a click could not be answered");
                return;
            }
            Ok(_) => return,
        }
    }
    tracing::warn!("a click could not be answered in time");
}

/// Changes a member's roles for the controls of an interface. Returns the reason if this may not
/// be done now. `done` hears about every change that worked.
pub async fn change_roles(
    app: &App,
    server: u64,
    user: u64,
    all: &[(u64, bool)],
    reason: &str,
    mut done: impl FnMut(u64, bool),
) -> Result<Option<String>> {
    if all.is_empty() {
        return Ok(None);
    }
    let bot_id = app.config.client_id;
    let (current, bot) = tokio::try_join!(
        app.current_server(server),
        app.member(server, bot_id, false)
    )?;
    let (Some(current), Some(bot)) = (current, bot) else {
        return Ok(Some("Guildwright is not in this server".into()));
    };
    let bot = Actor::new(&current, bot_id, &bot, crate::db::now());
    // Checked before the first request, so that nothing is done by halves.
    if let Some(why) = all
        .iter()
        .find_map(|(r, give)| problem(&current, &bot, *r, *give))
    {
        return Ok(Some(why));
    }
    for (role, give) in all {
        app.rest
            .call(Call {
                server,
                method: if *give { Method::Put } else { Method::Delete },
                path: format!("guilds/{server}/members/{user}/roles/{role}"),
                body: None,
                reason: Some(reason),
                upload: None,
                bot: true,
            })
            .await?;
        done(*role, *give);
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(roles: &[u64], mode: Mode) -> Choice {
        Choice {
            roles: roles.iter().map(u64::to_string).collect(),
            mode,
            reply: Some(format!("about {roles:?}")),
            ..Default::default()
        }
    }

    #[test]
    fn buttons_give_and_take() {
        let done = |c: &Choice, held: &[u64]| {
            let c = press(c, held);
            (c.give, c.take, c.replies.len())
        };
        let toggle = choice(&[1, 2], Mode::Toggle);
        assert_eq!(done(&toggle, &[]), (vec![1, 2], vec![], 1));
        assert_eq!(done(&toggle, &[1]), (vec![2], vec![], 1), "completes a set");
        assert_eq!(done(&toggle, &[1, 2, 9]), (vec![], vec![1, 2], 0));
        assert_eq!(done(&choice(&[1], Mode::Give), &[1]), (vec![], vec![], 1));
        assert_eq!(done(&choice(&[1], Mode::Take), &[1]), (vec![], vec![1], 1));
        assert_eq!(done(&choice(&[1], Mode::Take), &[]), (vec![], vec![], 1));
    }

    #[test]
    fn menus_leave_exactly_what_was_chosen() {
        let control = Control {
            choices: vec![
                choice(&[1], Mode::Toggle),
                choice(&[2, 3], Mode::Toggle),
                choice(&[3], Mode::Toggle),
            ],
            ..Default::default()
        };
        let done = |picked: &[usize], held: &[u64]| {
            let c = choose(&control, picked, held);
            (c.give, c.take)
        };
        assert_eq!(done(&[0], &[]), (vec![1], vec![]));
        assert_eq!(done(&[2], &[1]), (vec![3], vec![1]));
        assert_eq!(done(&[], &[1, 9]), (vec![], vec![1]), "other roles stay");
        assert_eq!(done(&[], &[2]), (vec![], vec![]), "half an option stays");
        assert_eq!(done(&[2], &[2, 3]), (vec![], vec![2]), "shared roles stay");
        assert_eq!(done(&[0, 1, 2], &[1]), (vec![2, 3], vec![]));
    }

    #[test]
    fn powerful_roles_cannot_be_taken_by_oneself() {
        let server = |everyone: u64, role: u64, channel: u64| -> Server {
            serde_json::from_value(json!({
                "id": "1", "name": "s", "owner_id": "99",
                "roles": [
                    { "id": "1", "name": "@everyone", "permissions": everyone.to_string(), "position": 0 },
                    { "id": "2", "name": "r", "permissions": role.to_string(), "position": 1 },
                    { "id": "3", "name": "bot", "permissions": perm::MANAGE_ROLES.to_string(), "position": 2 },
                ],
                "channels": [{ "id": "10", "type": 0, "name": "c", "permission_overwrites": [
                    { "id": "2", "type": 0, "allow": channel.to_string(), "deny": "0" }] }],
            }))
            .unwrap()
        };
        let check = |s: &Server, give: bool| {
            let bot = serde_json::from_value(json!({ "roles": ["3"] })).unwrap();
            problem(s, &Actor::new(s, 50, &bot, 0), 2, give)
        };
        assert_eq!(check(&server(0, perm::SEND_MESSAGES, 0), true), None);
        let ban = server(0, perm::BAN_MEMBERS, 0);
        assert!(check(&ban, true).unwrap().contains("BAN_MEMBERS"));
        assert_eq!(check(&ban, false), None, "dropping it is harmless");
        let hidden = server(0, 0, perm::MANAGE_MESSAGES);
        assert!(check(&hidden, true).unwrap().contains("MANAGE_MESSAGES"));
        let normal = server(perm::MENTION_EVERYONE, perm::MENTION_EVERYONE, 0);
        assert_eq!(check(&normal, true), None, "everyone has it anyway");
    }

    #[test]
    fn a_private_menu_shows_what_a_member_has() {
        let mut control = Control {
            menu: Some(RoleMenu::default()),
            choices: vec![choice(&[1], Mode::Toggle), choice(&[2], Mode::Toggle)],
            ..Default::default()
        };
        let chosen = |control: &Control| {
            let menu = own_menu(control, "k", 77, &[1, 2]);
            let menu = &menu[0]["components"][0];
            assert_eq!(menu["custom_id"], "gw:k:77");
            let options = menu["options"].as_array().unwrap().iter();
            (
                menu["max_values"].clone(),
                options.filter(|o| o["default"] == true).count(),
            )
        };
        assert_eq!(chosen(&control), (json!(1), 1), "never more than allowed");
        control.menu.as_mut().unwrap().several = true;
        assert_eq!(chosen(&control), (json!(2), 2));
    }
}
