//! Tools for messages with buttons and menus that members can use.

use super::{
    community::webhook,
    messages::{message_link, web_address, writable},
    requests::{Form, Ticket, ask},
    *,
};
use crate::{
    db::{InterfaceRow, hash},
    interfaces::{Choice, Control, Controls, Mode, RoleMenu, control_id, gained, problems},
    plan::{Step, id},
    rest::{found, status},
};
use serde::Serialize;

/// Discord's limits for messages made of components.
const MAX_PARTS: usize = 40;
const MAX_TEXT: usize = 4000;
/// A click on one of these would mean two things.
const NOT_BOTH: &str = "A form or ticket does not go together with role_ids. To give roles after a decision, use the form's accept_role_ids.";
/// Leaves room for the line about removed roles.
const MAX_REPLY: usize = 1800;
const MAX_INTERFACES: usize = 100;
/// Marks a message that is made of components only.
const COMPONENTS: u64 = 1 << 15;

pub fn specs() -> Vec<Spec> {
    vec![
        spec!(
            Read,
            false,
            Read,
            "list_interfaces",
            "List interfaces",
            list,
            List,
            "List this server's interactive messages and any problems with them, or show one completely so that you can edit it."
        ),
        spec!(
            Write,
            true,
            Config,
            "save_interface",
            "Save interface",
            save,
            Save,
            "Post a designed message with buttons and menus that members use: pick roles, get private answers, fill in forms, open tickets, open links. With interface_id, replace an existing one; read it with list_interfaces first. Needs the user's approval when it can change members' roles. The result's id is the interface_id."
        ),
        spec!(
            Write,
            true,
            Config,
            "delete_interface",
            "Delete interface",
            delete,
            Delete,
            "Delete an interactive message. Members keep the roles they chose."
        ),
    ]
}

#[derive(Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Color {
    Blue,
    #[default]
    Gray,
    Green,
    Red,
}

#[derive(Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Button {
    /// Up to 80 characters.
    label: String,
    emoji: Option<String>,
    /// Normally gray.
    color: Option<Color>,
    /// Shown to the left of the button, such as "**News**\nHear about new versions". Buttons without it stand side by side.
    text: Option<String>,
    /// Only open this web address.
    url: Option<String>,
    /// Roles that members get or lose with it.
    role_ids: Vec<String>,
    /// Normally toggle: get the roles, or lose them if the member has them all.
    mode: Option<Mode>,
    /// Private answer. With roles, a form or a ticket, it replaces the normal confirmation.
    reply: Option<String>,
    /// Ask questions in a pop-up, such as an application or a bug report. Staff can accept or decline.
    form: Option<Form>,
    /// Open a private thread for the member and staff. With a form, ask its questions first.
    ticket: Option<Ticket>,
    /// Only members with this role may use it.
    needs_role_id: Option<String>,
}

#[derive(Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct MenuOption {
    /// Up to 100 characters.
    label: String,
    /// Up to 100 characters.
    description: Option<String>,
    emoji: Option<String>,
    role_ids: Vec<String>,
    /// Private answer. With roles, a form or a ticket, it replaces the normal confirmation.
    reply: Option<String>,
    /// As for buttons.
    form: Option<Form>,
    /// As for buttons.
    ticket: Option<Ticket>,
}

#[derive(Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Menu {
    /// Such as "Choose your roles". Up to 80 characters.
    label: String,
    /// Up to 25. Either all of them have roles, or none.
    options: Vec<MenuOption>,
    /// Let members have several of the roles. Otherwise choosing one takes the others away.
    several: bool,
    /// Only members with this role may use it.
    needs_role_id: Option<String>,
}

/// Exactly one of these.
#[derive(Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Block {
    /// Discord formatting works, also ### headings, <#channel> and <@&role>.
    text: Option<String>,
    /// https address of a large picture.
    image_url: Option<String>,
    /// A thin line.
    divider: bool,
    buttons: Vec<Button>,
    menu: Option<Menu>,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Save {
    /// Replace this one instead of posting a new one.
    interface_id: Option<String>,
    /// Where to post a new one.
    channel_id: Option<String>,
    /// Post a new one under the name and picture of this webhook, created with save_webhook, instead of as Guildwright. Then leave out channel_id.
    webhook_id: Option<String>,
    title: String,
    /// Colour of the edge, such as #3498db.
    color: Option<String>,
    /// The content, from top to bottom.
    blocks: Vec<Block>,
}

/// The message and what its controls do.
#[derive(Default)]
pub(super) struct Built {
    /// The channel it is posted in.
    pub home: String,
    parts: Vec<Value>,
    controls: Controls,
    pub details: Vec<String>,
    /// Why the roles need approval.
    risks: Vec<String>,
    pub roles: Vec<String>,
    /// Who can give which roles by accepting a form, and where tickets are copied to.
    pub given: Vec<String>,
    text: usize,
}

impl Built {
    fn text(&mut self, text: &str) -> Value {
        self.text += text.chars().count();
        json!({ "type": 10, "content": text })
    }

    /// Adds a control. Its place and content decide the key, so any change makes a new one.
    fn control(&mut self, control: Control) -> Result<String> {
        let content = serde_json::to_string(&control)?;
        let key = hash(&format!("{} {content}", self.controls.len()))[..16].to_owned();
        self.controls.insert(key.clone(), control);
        Ok(control_id(&key))
    }
}

pub(super) fn short_text(text: &str, most: usize, what: &str) -> Result<()> {
    if text.trim().is_empty() || text.chars().count() > most {
        return deny(format!("{what} must have 1 to {most} characters."));
    }
    Ok(())
}

fn add_emoji(part: &mut Value, text: Option<&String>) {
    if let Some(text) = text {
        let (id, name) = emoji(text);
        part["emoji"] = json!({ "id": id, "name": name });
    }
}

/// Checks a role that members get or lose by themselves, and makes its reference final.
pub(super) fn own_role(
    d: &Draft,
    out: &mut Built,
    text: &mut String,
    mode: Mode,
) -> Result<String> {
    d.access.require(perm::MANAGE_ROLES, None)?;
    let role = d.role(text)?;
    let name = quoted(&role.name);
    if mode == Mode::Take {
        if role.managed || role.id == d.server_id() {
            return deny(format!("The role {name} cannot be taken from members."));
        }
        d.check_rank(&role)?;
    } else {
        let powers = gained(&d.access.server, &role);
        if powers != 0 {
            return deny(format!(
                "An interface never gives {name}, because it has powerful permissions: {}. Remove those from the role, or use another role.",
                list_names(powers)
            ));
        }
        out.risks.extend(d.check_give(&role)?);
    }
    *text = id(role.id);
    out.roles.push(name.clone());
    Ok(name)
}

fn needed(d: &Draft, text: &mut Option<String>) -> Result<String> {
    let Some(text) = text else {
        return Ok(String::new());
    };
    let role = d.role(text)?;
    if role.id == d.server_id() {
        return deny("Everyone has @everyone, so needs_role_id would do nothing.");
    }
    *text = id(role.id);
    Ok(format!(" (only for members with {})", quoted(&role.name)))
}

fn checked_reply(d: &Draft, reply: &mut Option<String>) -> Result<String> {
    let Some(text) = reply else {
        return Ok(String::new());
    };
    *text = d.link(text);
    short_text(text, MAX_REPLY, "A reply")?;
    Ok(format!(", answers privately: {text}"))
}

async fn button(d: &Draft<'_>, out: &mut Built, b: &mut Button) -> Result<Value> {
    short_text(&b.label, 80, "A button's label")?;
    let mut part = json!({ "type": 2, "label": b.label });
    add_emoji(&mut part, b.emoji.as_ref());
    if let Some(url) = &b.url {
        if !b.role_ids.is_empty()
            || b.reply.is_some()
            || b.needs_role_id.is_some()
            || b.form.is_some()
            || b.ticket.is_some()
        {
            return deny("A button with a url only opens it. Use another button for the rest.");
        }
        web_address(url)?;
        out.details
            .push(format!("button {}: opens {url}", quoted(&b.label)));
        part["style"] = json!(5);
        part["url"] = json!(url);
        return Ok(part);
    }
    let asks = b.form.is_some() || b.ticket.is_some();
    if b.role_ids.is_empty() && b.reply.is_none() && !asks {
        return deny(format!(
            "The button {} does nothing. Give it role_ids, a reply, a form, a ticket or a url.",
            quoted(&b.label)
        ));
    }
    if asks && !b.role_ids.is_empty() {
        return deny(NOT_BOTH);
    }
    let mode = b.mode.unwrap_or_default();
    let names = (b.role_ids.iter_mut())
        .map(|r| own_role(d, out, r, mode))
        .collect::<Result<Vec<_>>>()?;
    let does = match (names.is_empty(), mode) {
        (true, _) if asks => "asks the member".to_owned(),
        (true, _) => "no roles".to_owned(),
        (_, Mode::Toggle) => format!("gives or takes {}", names.join(", ")),
        (_, Mode::Give) => format!("gives {}", names.join(", ")),
        (_, Mode::Take) => format!("takes {}", names.join(", ")),
    };
    let only = needed(d, &mut b.needs_role_id)?;
    let says = checked_reply(d, &mut b.reply)?;
    out.details
        .push(format!("button {}{only}: {does}{says}", quoted(&b.label)));
    let ask = ask(d, out, &b.label, &mut b.form, &mut b.ticket).await?;
    part["style"] = json!(match b.color.unwrap_or_default() {
        Color::Blue => 1,
        Color::Gray => 2,
        Color::Green => 3,
        Color::Red => 4,
    });
    part["custom_id"] = json!(out.control(Control {
        needs: b.needs_role_id.clone(),
        menu: None,
        choices: vec![Choice {
            roles: b.role_ids.clone(),
            mode,
            reply: b.reply.clone(),
            option: None,
            ask,
        }],
    })?);
    Ok(part)
}

async fn menu(d: &Draft<'_>, out: &mut Built, m: &mut Menu) -> Result<Value> {
    short_text(&m.label, 80, "A menu's label")?;
    if m.options.is_empty() || m.options.len() > 25 {
        return deny("A menu needs 1 to 25 options.");
    }
    let with_roles = m.options.iter().filter(|o| !o.role_ids.is_empty()).count();
    if with_roles != 0 && with_roles != m.options.len() {
        return deny("Either all options of a menu have role_ids, or none. Use two menus.");
    }
    let only = needed(d, &mut m.needs_role_id)?;
    let how = match (with_roles > 0, m.several) {
        (false, _) => "",
        (_, true) => ", several roles possible",
        (_, false) => ", one role at a time",
    };
    out.details
        .push(format!("menu {}{only}{how}", quoted(&m.label)));
    let mut choices = Vec::new();
    for (n, o) in m.options.iter_mut().enumerate() {
        short_text(&o.label, 100, "An option's label")?;
        let asks = o.form.is_some() || o.ticket.is_some();
        if o.role_ids.is_empty() && o.reply.is_none() && !asks {
            return deny(format!(
                "The option {} does nothing. Give it role_ids, a reply, a form or a ticket.",
                quoted(&o.label)
            ));
        }
        if asks && !o.role_ids.is_empty() {
            return deny(NOT_BOTH);
        }
        let names = (o.role_ids.iter_mut())
            .map(|r| own_role(d, out, r, Mode::Toggle))
            .collect::<Result<Vec<_>>>()?;
        let says = checked_reply(d, &mut o.reply)?;
        let does = if asks {
            "asks the member".into()
        } else if names.is_empty() {
            "no roles".into()
        } else {
            names.join(", ")
        };
        out.details
            .push(format!("option {}: {does}{says}", quoted(&o.label)));
        let ask = ask(d, out, &o.label, &mut o.form, &mut o.ticket).await?;
        let mut option = json!({ "label": o.label, "value": n.to_string() });
        if let Some(text) = &o.description {
            short_text(text, 100, "An option's description")?;
            option["description"] = json!(text);
        }
        add_emoji(&mut option, o.emoji.as_ref());
        choices.push(Choice {
            roles: o.role_ids.clone(),
            mode: Mode::Toggle,
            reply: o.reply.clone(),
            option: Some(option),
            ask,
        });
    }
    let options: Vec<_> = choices.iter().map(|c| c.option.clone()).collect();
    let opens = (with_roles > 0).then(|| RoleMenu {
        label: m.label.clone(),
        several: m.several,
    });
    let private = opens.is_some();
    let key = out.control(Control {
        needs: m.needs_role_id.clone(),
        menu: opens,
        choices,
    })?;
    let part = if private {
        json!({ "type": 2, "style": 1, "label": m.label, "custom_id": key })
    } else {
        json!({ "type": 3, "custom_id": key, "placeholder": m.label, "options": options })
    };
    Ok(json!({ "type": 1, "components": [part] }))
}

/// Turns blocks into Discord's components. Also makes all role references in them final.
async fn build(d: &Draft<'_>, title: &str, blocks: &mut [Block], home: String) -> Result<Built> {
    let mut out = Built {
        home,
        ..Default::default()
    };
    short_text(title, 200, "The title")?;
    let heading = out.text(&format!("## {title}"));
    out.parts.push(heading);
    for block in blocks {
        let kinds = [
            block.text.is_some(),
            block.image_url.is_some(),
            block.divider,
            !block.buttons.is_empty(),
            block.menu.is_some(),
        ];
        if kinds.iter().filter(|k| **k).count() != 1 {
            return deny(
                "Each block has exactly one of text, image_url, divider, buttons or menu. Use several blocks.",
            );
        }
        if let Some(text) = &mut block.text {
            *text = d.link(text);
            short_text(text, MAX_TEXT, "A text")?;
            out.details.push(format!("text: {text}"));
            let part = out.text(text);
            out.parts.push(part);
        }
        if let Some(url) = &block.image_url {
            web_address(url)?;
            out.details.push(format!("picture: {url}"));
            out.parts
                .push(json!({ "type": 12, "items": [{ "media": { "url": url } }] }));
        }
        if block.divider {
            out.parts.push(json!({ "type": 14, "divider": true }));
        }
        let mut row: Vec<Value> = Vec::new();
        for b in &mut block.buttons {
            let part = button(d, &mut out, b).await?;
            if let Some(text) = &mut b.text {
                *text = d.link(text);
                short_text(text, MAX_TEXT, "A button's text")?;
                out.details.push(format!("text beside it: {text}"));
                end_row(&mut out.parts, &mut row);
                let text = out.text(text);
                out.parts
                    .push(json!({ "type": 9, "components": [text], "accessory": part }));
            } else {
                row.push(part);
                if row.len() == 5 {
                    end_row(&mut out.parts, &mut row);
                }
            }
        }
        end_row(&mut out.parts, &mut row);
        if let Some(m) = &mut block.menu {
            let part = menu(d, &mut out, m).await?;
            out.parts.push(part);
        }
    }
    if out.controls.is_empty() {
        return deny(
            "This has nothing to use. Add a button or menu with roles, a reply, a form or a ticket, or use send_message.",
        );
    }
    if out.text > MAX_TEXT {
        return deny(format!(
            "All texts together can have at most {MAX_TEXT} characters; these have {}.",
            out.text
        ));
    }
    // The coloured box around everything counts too.
    let parts = 1 + count(&out.parts);
    if parts > MAX_PARTS {
        return deny(format!(
            "Discord allows {MAX_PARTS} parts in a message and this has {parts}. A button with text beside it counts as 3. Use a menu, or fewer blocks."
        ));
    }
    Ok(out)
}

fn end_row(parts: &mut Vec<Value>, row: &mut Vec<Value>) {
    if !row.is_empty() {
        parts.push(json!({ "type": 1, "components": std::mem::take(row) }));
    }
}

fn count(parts: &[Value]) -> usize {
    parts
        .iter()
        .map(|p| {
            1 + p["components"].as_array().map_or(0, |c| count(c))
                + usize::from(p["accessory"].is_object())
        })
        .sum()
}

/// Leaves out what was not set, so that the AI reads only what matters.
fn compact(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.values_mut().for_each(compact);
            map.retain(|_, v| {
                !(v.is_null() || *v == json!(false) || v.as_array().is_some_and(Vec::is_empty))
            });
        }
        Value::Array(list) => list.iter_mut().for_each(compact),
        _ => {}
    }
}

fn saved(d: &Draft, text: &str) -> Result<InterfaceRow> {
    let missing = "There is no such interface. Find them with list_interfaces.";
    match d
        .app
        .db
        .interface(d.server_id(), parse_id(text, "interface_id")?)?
    {
        Some(row) => Ok(row),
        None => deny(missing),
    }
}

/// The bot posts for many people. Someone else's interface needs Manage Messages.
fn may_change(d: &Draft, row: &InterfaceRow, channel: &Channel) -> Result<()> {
    if row.user != d.access.user.id {
        d.access.require(perm::MANAGE_MESSAGES, existing(channel))?;
    }
    Ok(())
}

async fn save(d: &mut Draft<'_>, mut a: Save) -> Result<()> {
    d.access.allows(Need::Messages)?;
    let server = d.server_id();
    if d.app.db.interfaces_off(server)? {
        return deny(
            "Interfaces are switched off in this server. The owner can turn them on with /mcp interfaces.",
        );
    }
    let old = a.interface_id.as_ref().map(|i| saved(d, i)).transpose()?;
    let home = match (&old, &a.channel_id, &a.webhook_id) {
        (Some(row), ..) => row.channel.to_string(),
        (_, Some(channel), _) => channel.clone(),
        (.., Some(hook)) => id(own_webhook(d, hook).await?.0.1.id),
        _ => return deny("Give either channel_id or webhook_id."),
    };
    let mut built = build(d, &a.title, &mut a.blocks, home).await?;
    let mut body = json!({
        "flags": COMPONENTS,
        "allowed_mentions": { "parse": [] },
        "components": [{ "type": 17, "components": built.parts }],
    });
    if let Some(color) = &a.color {
        body["components"][0]["accent_color"] = json!(super::core::color(color)?);
    }
    let title = quoted(&a.title);
    let (channel, mut step) = match &old {
        Some(row) => {
            if a.channel_id.is_some() || a.webhook_id.is_some() {
                return deny(
                    "An interface stays where it is. Leave out channel_id and webhook_id, or post a new one.",
                );
            }
            let channel = d.channel(&row.channel.to_string()).await?;
            may_change(d, row, &channel)?;
            let path = format!("channels/{}/messages/{}", channel.id, row.message);
            let Some(message) = found(d.app.rest.get(server, path.as_str()).await)? else {
                return deny(
                    "Its message was deleted in Discord. Use delete_interface, then post a new one.",
                );
            };
            let summary = format!("Change the interface {title} in {}", quoted(&channel.name));
            let mut step = match message["webhook_id"].as_str() {
                Some(hook) => {
                    let (_, hook) = own_webhook(d, hook).await?;
                    let mut step = Step::new(
                        "PATCH",
                        format!(
                            "webhooks/{hook}/{{token}}/messages/{}?with_components=true",
                            row.message
                        ),
                        summary,
                    );
                    step.webhook = Some(hook);
                    step.risk("the message does not show that Guildwright wrote it")
                }
                None => Step::new("PATCH", path, summary),
            };
            step = step.detail(message_link(d, &channel, row.message));
            (channel, step)
        }
        None => {
            if d.app.db.interfaces(server)?.len() >= MAX_INTERFACES {
                return deny(format!(
                    "A server can have at most {MAX_INTERFACES} interfaces. Delete one first."
                ));
            }
            match (&a.channel_id, &a.webhook_id) {
                (Some(channel), None) => {
                    let channel = writable(d, channel).await?;
                    // With a nonce, Discord ignores a repetition after a restart.
                    body["enforce_nonce"] = json!(true);
                    let step = Step::new(
                        "POST",
                        format!("channels/{}/messages", id(channel.id)),
                        format!("Post the interface {title} in {}", quoted(&channel.name)),
                    );
                    (channel, step)
                }
                (None, Some(hook)) => {
                    let ((hook, channel), hook_id) = own_webhook(d, hook).await?;
                    let mut step = Step::new(
                        "POST",
                        format!("webhooks/{hook_id}/{{token}}?wait=true&with_components=true"),
                        format!("Post the interface {title} in {}", quoted(&channel.name)),
                    )
                    .detail(format!("shown as: {}", hook["name"].as_str().unwrap_or("")))
                    .risk("the message does not show that Guildwright wrote it");
                    step.webhook = Some(hook_id);
                    (channel, step)
                }
                _ => return deny("Give either channel_id or webhook_id."),
            }
        }
    };
    step.details.extend(built.details);
    let any = !built.roles.is_empty() || !built.given.is_empty();
    if any && !same_roles(old.as_ref(), &built.controls)? {
        built.roles.sort_unstable();
        built.roles.dedup();
        if !built.roles.is_empty() {
            step = step.risk(format!(
                "members can change these roles by themselves: {}",
                built.roles.join(", ")
            ));
        }
        step = built.given.into_iter().fold(step, Step::risk);
        step = built.risks.into_iter().fold(step, Step::risk);
    }
    let mut design = json!({ "title": a.title, "color": a.color, "blocks": a.blocks });
    compact(&mut design);
    step.interface = Some(json!({
        "message_id": old.as_ref().map(|o| o.message.to_string()),
        "channel_id": id(channel.id),
        "title": a.title,
        "design": design,
        "controls": built.controls,
    }));
    d.push(step.body(body));
    Ok(())
}

/// Discord accepts working buttons only from webhooks that belong to the bot.
async fn own_webhook(d: &Draft<'_>, text: &str) -> Result<((Value, Channel), u64)> {
    let (hook, channel) = webhook(d, text).await?;
    let ours = hook["application_id"].as_str() == Some(&d.app.config.client_id.to_string());
    if !ours || !hook["token"].is_string() {
        return deny("Buttons only work through a webhook created with save_webhook.");
    }
    Ok(((hook, channel), parse_id(text, "webhook_id")?))
}

/// Whether everything that needs approval was possible, and approved, before.
fn same_roles(old: Option<&InterfaceRow>, new: &Controls) -> Result<bool> {
    let Some(old) = old else { return Ok(false) };
    let old: Controls = serde_json::from_str(&old.controls)?;
    let old: Vec<Value> = old.values().filter_map(Control::effect).collect();
    Ok(new
        .values()
        .filter_map(Control::effect)
        .all(|effect| old.contains(&effect)))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Delete {
    interface_id: String,
}

/// Whether an interface went away together with its channel. Only for people who may know.
async fn channel_gone(app: &App, access: &Access, row: &InterfaceRow) -> bool {
    let own = access.user.owner || access.user.id == row.user;
    if !own || access.server.channel(row.channel).is_some() {
        return false;
    }
    let answer = (app.rest)
        .get(access.server.id, format!("channels/{}", row.channel))
        .await;
    answer.is_err_and(|e| status(&e) == Some(404))
}

async fn delete(d: &mut Draft<'_>, a: Delete) -> Result<()> {
    d.access.allows(Need::Messages)?;
    let row = saved(d, &a.interface_id)?;
    let path = format!("channels/{}/messages/{}", row.channel, row.message);
    let what = format!("Delete the interface {}", quoted(&row.title));
    let mut step = if channel_gone(d.app, &d.access, &row).await {
        Step::new("DELETE", path, format!("{what}, whose channel is gone"))
    } else {
        let channel = d.channel(&row.channel.to_string()).await?;
        may_change(d, &row, &channel)?;
        let message = found(d.app.rest.get(d.server_id(), path.as_str()).await)?;
        // To Discord, a webhook's message is not the bot's own.
        if message.is_some_and(|m| m["webhook_id"].is_string()) {
            d.access
                .require(perm::MANAGE_MESSAGES, existing(&channel))?;
        }
        Step::new(
            "DELETE",
            path,
            format!("{what} in {}", quoted(&channel.name)),
        )
        .detail(message_link(d, &channel, row.message))
    };
    step.interface = Some(json!({ "delete": row.message.to_string() }));
    d.push(step);
    Ok(())
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct List {
    /// Show only this one, with its complete design.
    interface_id: Option<String>,
}

async fn list(app: &App, access: &Access, a: List) -> Result<Value> {
    let server = access.server.id;
    let wanted = (a.interface_id.as_ref())
        .map(|i| parse_id(i, "interface_id"))
        .transpose()?;
    let mut out = Vec::new();
    for row in app.db.interfaces(server)? {
        if wanted.is_some_and(|w| w != row.message) {
            continue;
        }
        // The same rule as for every other channel: what the user cannot see is not listed.
        let Ok(channel) = app.channel(access, row.channel).await else {
            if channel_gone(app, access, &row).await {
                out.push(json!({
                    "interface_id": row.message.to_string(),
                    "title": row.title,
                    "problems": ["its channel was deleted; remove it with delete_interface"],
                }));
            }
            continue;
        };
        let controls: Controls = serde_json::from_str(&row.controls)?;
        let mut shown = json!({
            "interface_id": row.message.to_string(),
            "title": row.title,
            "channel": { "id": channel.id.to_string(), "name": channel.name },
            "link": format!("https://discord.com/channels/{server}/{}/{}", channel.id, row.message),
            "made_by": row.user.to_string(),
        });
        let mut problems = problems(&access.server, &access.bot, &controls);
        if wanted.is_some() {
            let path = format!("channels/{}/messages/{}", channel.id, row.message);
            if found(app.rest.get(server, path).await)?.is_none() {
                problems.push("its message was deleted; remove it with delete_interface".into());
            }
        }
        if !problems.is_empty() {
            shown["problems"] = json!(problems);
        }
        if wanted.is_some() {
            // Private answers can be meant for some members only.
            if row.user != access.user.id && access.user_in(&channel) & perm::MANAGE_MESSAGES == 0 {
                return deny(
                    "Someone else made that interface. To read or change it, you need MANAGE_MESSAGES in its channel.",
                );
            }
            shown["design"] = serde_json::from_str(&row.design)?;
        }
        out.push(shown);
    }
    if wanted.is_some() && out.is_empty() {
        return deny("There is no such interface in the channels you can see.");
    }
    let mut out = json!({ "interfaces": out });
    if app.db.interfaces_off(server)? {
        out["switched_off"] =
            json!("Members cannot use them now. The owner can turn them on with /mcp interfaces.");
    }
    Ok(out)
}
