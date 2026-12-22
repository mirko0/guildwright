//! Forms, staff decisions and tickets: what happens after a member asks for something.
//!
//! Answers go to a channel or ticket in Discord and are never stored here. We only remember who
//! asked, who may decide, and how it ended.

use crate::{
    db::{NewRequest, RequestRow, now},
    discord::{App, SharedApp, log_text},
    interfaces::{PRIVATE, answer_later, change_roles, control_id, id, mentions, message, reply},
    model::{Actor, Member, Server, kind, perm},
    rest::{Call, status},
    tools::quoted,
    transcript,
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;
use twilight_http::request::Method;

/// Starts the ID of the buttons that decide about a request or close a ticket.
pub const PREFIX: &str = "gwr";
/// Discord shows at most 1024 characters of an answer below its question.
pub const MAX_LONG: usize = 1000;
const MAX_SHORT: usize = 200;
/// How much of a reason staff see. The member can read all of it.
const MAX_REASON: usize = 400;
// Discord refuses more than 6000 characters: five answers with questions, title, reason, the rest.
const _: () = assert!(5 * (MAX_LONG + 45) + 45 + MAX_REASON + 300 <= 6000);
/// What the bot needs in a channel to run tickets there.
pub const TICKET_RIGHTS: u64 =
    perm::CREATE_PRIVATE_THREADS | perm::SEND_IN_THREADS | perm::MANAGE_THREADS | perm::EMBED_LINKS;
/// What a member needs there to take part in one.
pub const TICKET_MEMBER: u64 = perm::VIEW_CHANNEL | perm::SEND_IN_THREADS;
const BLURPLE: u32 = 0x5865f2;
const GREEN: u32 = 0x57f287;
const RED: u32 = 0xed4245;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Question {
    pub label: String,
    pub help: Option<String>,
    pub placeholder: Option<String>,
    pub long: bool,
    pub optional: bool,
    /// Answers to choose from. Empty for a text.
    pub options: Vec<String>,
    pub several: bool,
}

/// All IDs are text, because a plan fills in those of new roles and channels only when it runs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Form {
    pub title: String,
    pub questions: Vec<Question>,
    /// Where the answers go. None for the form of a ticket.
    pub channel: Option<String>,
    pub notify: Vec<String>,
    /// Who may accept or decline. Empty when there is nothing to decide.
    pub staff: Vec<String>,
    /// What an accepted member gets.
    pub roles: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ticket {
    pub channel: String,
    pub staff: Vec<String>,
    pub text: Option<String>,
    /// Gets a copy of the conversation when the ticket ends.
    pub transcript: Option<String>,
}

/// What a button or menu option asks for or opens. At least one of the two.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ask {
    /// The label. Together with the interface and member, it tells requests apart.
    pub name: String,
    pub form: Option<Form>,
    pub ticket: Option<Ticket>,
}

impl Ask {
    /// Whether a member can have only one of these at a time.
    fn is_tracked(&self) -> bool {
        self.ticket.is_some() || self.form.as_ref().is_some_and(|f| !f.staff.is_empty())
    }

    /// Roles that can be given here, and by whom.
    pub fn gives(&self) -> Option<(&[String], &[String])> {
        let form = self.form.as_ref().filter(|f| !f.roles.is_empty())?;
        Some((&form.roles, &form.staff))
    }

    /// Where conversations are copied to, and from where.
    pub fn copies(&self) -> Option<(&str, &str)> {
        let ticket = self.ticket.as_ref()?;
        Some((ticket.transcript.as_deref()?, &ticket.channel))
    }
}

/// The member and the control they used, checked by interfaces.rs.
pub struct Asked<'a> {
    pub server: u64,
    pub interface: u64,
    pub key: &'a str,
    pub choice: usize,
    pub ask: &'a Ask,
    pub reply: Option<&'a str>,
    /// They have seen how their last request ended and want to send another.
    pub again: bool,
}

struct Person {
    id: u64,
    name: String,
    roles: Vec<u64>,
    token: String,
}

fn person(interaction: &Value) -> Result<Person> {
    let member = &interaction["member"];
    let roles = member["roles"].as_array().into_iter().flatten();
    Ok(Person {
        id: id(&member["user"]["id"]).context("click without a member")?,
        name: member["user"]["username"].as_str().unwrap_or("").to_owned(),
        roles: roles.filter_map(id).collect(),
        token: (interaction["token"].as_str())
            .context("click without a token")?
            .to_owned(),
    })
}

fn numbers(list: &[String]) -> Vec<u64> {
    list.iter().filter_map(|r| r.parse().ok()).collect()
}

/// Shortens a text the way Discord counts, in UTF-16 units.
fn cut(text: &str, most: usize) -> String {
    let mut left = most;
    text.chars()
        .take_while(|c| {
            let fits = c.len_utf16() <= left;
            left = left.saturating_sub(c.len_utf16());
            fits
        })
        .collect()
}

/// A member's text as staff see it. A link must show where it really leads.
fn safe(text: &str) -> String {
    let text = text.replace("](", "]\u{200b}(");
    cut(text.trim(), MAX_LONG)
}

// ---------- asking ----------

/// The pop-up with the questions.
fn modal(form: &Form, custom_id: &str) -> Value {
    let parts: Vec<Value> = (form.questions.iter().enumerate())
        .map(|(n, q)| {
            let field = format!("q{n}");
            let part = if q.options.is_empty() {
                json!({
                    "type": 4,
                    "custom_id": field,
                    "style": if q.long { 2 } else { 1 },
                    "max_length": if q.long { MAX_LONG } else { MAX_SHORT },
                    "required": !q.optional,
                    "placeholder": q.placeholder,
                })
            } else {
                let options: Vec<_> = (q.options.iter().enumerate())
                    .map(|(n, o)| json!({ "label": o, "value": n.to_string() }))
                    .collect();
                json!({
                    "type": 3,
                    "custom_id": field,
                    "min_values": if q.optional { 0 } else { 1 },
                    "max_values": if q.several { options.len() } else { 1 },
                    "required": !q.optional,
                    "placeholder": q.placeholder,
                    "options": options,
                })
            };
            let mut label =
                json!({ "type": 18, "label": q.label, "component": without_null(part) });
            if let Some(help) = &q.help {
                label["description"] = json!(help);
            }
            label
        })
        .collect();
    json!({ "type": 9, "data": { "custom_id": custom_id, "title": form.title, "components": parts } })
}

fn without_null(mut part: Value) -> Value {
    if let Some(map) = part.as_object_mut() {
        map.retain(|_, v| !v.is_null());
    }
    part
}

/// The answers as fields of an embed. Each stands under its own question, so that no answer can
/// pretend to be another one.
fn answers(form: &Form, data: &Value) -> Vec<Value> {
    let parts: Vec<&Value> = (data["components"].as_array().into_iter().flatten())
        .map(|p| &p["component"])
        .collect();
    (form.questions.iter().enumerate())
        .filter_map(|(n, q)| {
            let field = format!("q{n}");
            let part = parts.iter().find(|p| p["custom_id"] == field.as_str())?;
            let text = if q.options.is_empty() {
                safe(part["value"].as_str()?)
            } else {
                let picked = part["values"].as_array()?.iter();
                let picked: Vec<&str> = picked
                    .filter_map(|v| v.as_str()?.parse::<usize>().ok())
                    .filter_map(|n| q.options.get(n).map(String::as_str))
                    .collect();
                cut(&picked.join("\n"), MAX_LONG)
            };
            (!text.is_empty()).then(|| json!({ "name": q.label, "value": text }))
        })
        .collect()
}

/// A member used a button or option that asks for something.
pub async fn start(app: &SharedApp, asked: Asked<'_>, interaction: &Value) -> Result<Value> {
    let who = person(interaction)?;
    let submitted = interaction["type"] == 5;
    if asked.ask.is_tracked() {
        let ended =
            match app
                .db
                .last_request(asked.server, asked.interface, &asked.ask.name, who.id)?
            {
                Some(row) if row.state == "open" => {
                    if still_there(app, &row).await {
                        return Ok(reply(&waiting(&row)));
                    }
                    app.db.end_request(row.id, "open", "gone", None)?;
                    None
                }
                row => row.filter(|r| !r.ticket && matches!(&*r.state, "accepted" | "declined")),
            };
        if let Some(row) = ended.filter(|_| !asked.again && !submitted) {
            let mut out = reply(&outcome(&row));
            let button = json!({
                "type": 2, "style": 2, "label": "Send another",
                "custom_id": place(&asked),
            });
            out["data"]["components"] = json!([{ "type": 1, "components": [button] }]);
            return Ok(out);
        }
    }
    if let Some(form) = asked.ask.form.as_ref().filter(|_| !submitted) {
        return Ok(modal(form, &place(&asked)));
    }
    if !app.allow_request(who.id) {
        return Ok(reply(
            "You sent several of these just now. Please try again in a few minutes.",
        ));
    }
    let (staff, roles) = match (&asked.ask.ticket, &asked.ask.form) {
        (Some(ticket), _) => (numbers(&ticket.staff), vec![]),
        (_, Some(form)) => (numbers(&form.staff), numbers(&form.roles)),
        _ => return Ok(reply("This does not work here.")),
    };
    // Taking the place first keeps a double click from opening two tickets.
    let row = if asked.ask.is_tracked() {
        let new = NewRequest {
            interface: asked.interface,
            name: &asked.ask.name,
            user: who.id,
            ticket: asked.ask.ticket.is_some(),
            staff: &staff,
            roles: &roles,
            transcript: asked.ask.copies().and_then(|(to, _)| to.parse().ok()),
        };
        match app.db.add_request(asked.server, &new)? {
            Some(row) => Some(row),
            None => return Ok(reply("You already sent this. Please wait for an answer.")),
        }
    } else {
        None
    };
    let fields = match &asked.ask.form {
        Some(form) => answers(form, &interaction["data"]),
        None => vec![],
    };
    let sent = Sent {
        server: asked.server,
        ask: asked.ask.clone(),
        reply: asked.reply.map(str::to_owned),
        fields,
        row,
        who,
    };
    app.tasks.spawn(send(app.clone(), sent));
    Ok(json!({ "type": 5, "data": { "flags": PRIVATE } }))
}

/// The ID that leads back to this control from a pop-up or a private answer.
fn place(asked: &Asked) -> String {
    format!(
        "{}:{}:{}",
        control_id(asked.key),
        asked.interface,
        asked.choice
    )
}

fn waiting(row: &RequestRow) -> String {
    match (row.ticket, row.channel) {
        (true, Some(thread)) => format!("You already have an open ticket: <#{thread}>"),
        (true, None) => "Your ticket is being opened.".into(),
        _ => "The staff have not decided about your last request yet.".into(),
    }
}

fn outcome(row: &RequestRow) -> String {
    let mut text = match &*row.state {
        "accepted" => "✅ Your last request was accepted.".to_owned(),
        _ => "❌ Your last request was declined.".to_owned(),
    };
    if let Some(reason) = &row.reason {
        text += &format!("\n**Reason:** {reason}");
    }
    text
}

/// Staff can delete a ticket or a request by hand, and then nobody could decide about it.
async fn still_there(app: &App, row: &RequestRow) -> bool {
    let (Some(channel), Some(message)) = (row.channel, row.message) else {
        // Being sent right now, unless we were stopped in the middle of it.
        return row.created > now() - 300;
    };
    let path = if row.ticket {
        format!("channels/{channel}")
    } else {
        format!("channels/{channel}/messages/{message}")
    };
    // Discord waits only 3 seconds for our answer.
    let look = app.rest.get(row.server, path);
    match tokio::time::timeout(Duration::from_millis(1500), look).await {
        Ok(Ok(found)) => !(row.ticket && found["thread_metadata"]["locked"] == true),
        Ok(Err(error)) => status(&error) != Some(404),
        Err(_) => true,
    }
}

struct Sent {
    server: u64,
    ask: Ask,
    reply: Option<String>,
    fields: Vec<Value>,
    row: Option<i64>,
    who: Person,
}

async fn send(app: SharedApp, sent: Sent) {
    let result = match &sent.ask.ticket {
        Some(ticket) => open_ticket(&app, &sent, ticket).await,
        None => post_form(&app, &sent).await,
    };
    let text = result.unwrap_or_else(|error| {
        tracing::warn!(error = log_text(&error), "a request could not be sent");
        Err(
            "Discord did not accept that. Please try again later, or tell the server's staff."
                .into(),
        )
    });
    if text.is_err()
        && let Some(row) = sent.row
        && let Err(error) = app.db.end_request(row, "open", "gone", None)
    {
        tracing::error!(error = log_text(&error), "a request could not be undone");
    }
    let text = text.unwrap_or_else(|why| why);
    answer_later(&app, &sent.who.token, false, &message(&text)).await;
}

/// What the member reads, or why it did not work.
type Told = std::result::Result<String, String>;

fn call<'a>(server: u64, method: Method, path: String, body: Option<&'a Value>) -> Call<'a> {
    Call {
        server,
        method,
        path,
        body,
        reason: None,
        upload: None,
        bot: true,
    }
}

fn card(sent: &Sent, title: &str, from: &str) -> Value {
    json!({
        "title": title,
        "description": format!("{from} <@{}>", sent.who.id),
        "color": BLURPLE,
        "fields": sent.fields,
        // Stays readable when the member has left.
        "footer": { "text": format!("{} · {}", sent.who.name, sent.who.id) },
    })
}

async fn post_form(app: &App, sent: &Sent) -> Result<Told> {
    let form = sent.ask.form.as_ref().context("a request without a form")?;
    let channel: u64 = (form.channel.as_ref())
        .and_then(|c| c.parse().ok())
        .context("a form without a channel")?;
    let mut body = json!({
        "embeds": [card(sent, &form.title, "From")],
        "allowed_mentions": { "parse": [], "roles": form.notify },
    });
    if !form.notify.is_empty() {
        body["content"] = json!(mentions(&numbers(&form.notify)));
    }
    if let Some(row) = sent.row {
        let button = |style: u8, label: &str, action: &str| json!({ "type": 2, "style": style, "label": label, "custom_id": format!("{PREFIX}:{row}:{action}") });
        body["components"] = json!([{ "type": 1, "components": [
            button(3, "Accept", "accept"),
            button(4, "Decline", "decline"),
        ] }]);
    }
    let path = format!("channels/{channel}/messages");
    let posted = app
        .rest
        .call(call(sent.server, Method::Post, path, Some(&body)))
        .await?;
    if let Some(row) = sent.row {
        let message = id(&posted["id"]).context("Discord did not return the message")?;
        app.db.place_request(row, channel, message)?;
    }
    let text = sent.reply.clone().unwrap_or_else(|| {
        match sent.row {
            Some(_) => {
                "✅ Sent to the server's staff. Use the same button later to see their decision."
            }
            None => "✅ Sent. Thank you!",
        }
        .into()
    });
    Ok(Ok(text))
}

/// What a member with these roles may do in a channel.
pub fn rights(server: &Server, user: u64, roles: &[u64], channel: u64) -> Option<u64> {
    let member = Member {
        roles: roles.to_vec(),
        ..Default::default()
    };
    let channel = server.channel(channel)?;
    Some(Actor::new(server, user, &member, now()).within(server.id, channel))
}

async fn open_ticket(app: &App, sent: &Sent, ticket: &Ticket) -> Result<Told> {
    let (server, user) = (sent.server, sent.who.id);
    let row = sent.row.context("a ticket that is not tracked")?;
    let channel: u64 = ticket.channel.parse()?;
    let current = app.current_server(server).await?;
    let allowed = current.and_then(|s| rights(&s, user, &sent.who.roles, channel));
    match allowed {
        None => {
            return Ok(Err(
                "The channel for tickets no longer exists. Please tell the server's staff.".into(),
            ));
        }
        Some(bits) if bits & TICKET_MEMBER != TICKET_MEMBER => {
            return Ok(Err(format!(
                "You are not allowed to write in threads in <#{channel}>, so a ticket would not help you. Please tell the server's staff."
            )));
        }
        Some(_) => {}
    }
    let name = cut(&format!("{} · {}", sent.ask.name, sent.who.name), 100);
    let body = json!({ "name": name, "type": kind::PRIVATE_THREAD, "invitable": false, "auto_archive_duration": 10080 });
    let mut create = call(
        server,
        Method::Post,
        format!("channels/{channel}/threads"),
        Some(&body),
    );
    let reason = format!("Ticket opened by {}", sent.who.id);
    create.reason = Some(&reason);
    let thread = app.rest.call(create).await?;
    let thread = id(&thread["id"]).context("Discord did not return the thread")?;
    match fill_ticket(app, sent, ticket, row, thread).await {
        Ok(message) => app.db.place_request(row, thread, message)?,
        Err(error) => {
            // An empty thread that nobody was told about helps nobody.
            let undo = call(server, Method::Delete, format!("channels/{thread}"), None);
            if let Err(error) = app.rest.call(undo).await {
                tracing::warn!(error = log_text(&error), "an unfinished ticket stays");
            }
            return Err(error);
        }
    }
    let text = sent.reply.as_deref().unwrap_or("✅ Your ticket is open:");
    Ok(Ok(format!("{text} <#{thread}>")))
}

async fn fill_ticket(
    app: &App,
    sent: &Sent,
    ticket: &Ticket,
    row: i64,
    thread: u64,
) -> Result<u64> {
    let user = sent.who.id;
    let join = format!("channels/{thread}/thread-members/{user}");
    app.rest
        .call(call(sent.server, Method::Put, join, None))
        .await?;
    let text = ticket.text.as_deref().unwrap_or(if sent.fields.is_empty() {
        "Please describe what you need. The staff will answer here."
    } else {
        "The staff will answer here. Add anything else that helps."
    });
    let staff = mentions(&numbers(&ticket.staff));
    let notice = if ticket.transcript.is_some() {
        "\n-# When this ticket ends, a copy of the conversation is saved for the staff."
    } else {
        ""
    };
    // Mentioning a role in a private thread is how its members get in.
    let body = json!({
        "content": format!("<@{user}> {staff}\n{text}{notice}"),
        "embeds": [card(sent, &sent.ask.name, "Opened by")],
        "allowed_mentions": { "parse": [], "users": [user.to_string()], "roles": ticket.staff },
        "components": ticket_buttons(row, false),
    });
    let path = format!("channels/{thread}/messages");
    let posted = app
        .rest
        .call(call(sent.server, Method::Post, path, Some(&body)))
        .await?;
    id(&posted["id"]).context("Discord did not return the message")
}

fn ticket_buttons(row: i64, claimed: bool) -> Value {
    let button = |style: u8, label: &str, emoji: &str, action: &str| {
        json!({
            "type": 2, "style": style, "label": label, "emoji": { "id": null, "name": emoji },
            "custom_id": format!("{PREFIX}:{row}:{action}"),
        })
    };
    let claim = if claimed {
        button(2, "Release", "↩️", "release")
    } else {
        button(3, "Claim", "🙋", "claim")
    };
    json!([{ "type": 1, "components": [
        claim,
        button(2, "Close ticket", "🔒", "close"),
        button(4, "Delete", "🗑️", "delete"),
    ] }])
}

// ---------- deciding ----------

/// Someone used a button below a request, or in a ticket.
pub fn act(app: &SharedApp, interaction: &Value) -> Result<Value> {
    let gone = || Ok(reply("This is no longer active."));
    let data = &interaction["data"];
    let mut parts = data["custom_id"].as_str().unwrap_or("").split(':').skip(1);
    let number = parts.next().and_then(|n| n.parse().ok());
    let (Some(number), Some(action), Some(server)) =
        (number, parts.next(), id(&interaction["guild_id"]))
    else {
        return Ok(reply("This does not work here."));
    };
    let who = person(interaction)?;
    if !app.allow_click(who.id) {
        return Ok(reply("That was a bit fast. Try again in a few seconds."));
    }
    let Some(row) = app.db.request(server, number)? else {
        return gone();
    };
    // The button must be the one that we posted for this request. The one that confirms a deletion
    // stands in a private message, but in the same ticket.
    let ours = match action {
        "accept" | "decline" => !row.ticket && id(&interaction["message"]["id"]) == row.message,
        "claim" | "release" | "close" | "delete" => {
            row.ticket && id(&interaction["message"]["id"]) == row.message
        }
        "erase" => {
            row.ticket && row.message.is_some() && id(&interaction["channel_id"]) == row.channel
        }
        _ => false,
    };
    if !ours {
        return gone();
    }
    if app.db.interfaces_off(server)? {
        return Ok(reply("The server's staff switched this off for now."));
    }
    let permissions = id(&interaction["member"]["permissions"]).unwrap_or(0);
    let admin = permissions & perm::ADMINISTRATOR != 0;
    let staff = admin || who.roles.iter().any(|r| row.staff.contains(r));
    if row.ticket {
        return ticket_button(app, interaction, action, row, who, staff, admin);
    }
    if !staff {
        return Ok(reply(&format!(
            "Only {} can decide about this.",
            mentions(&row.staff)
        )));
    }
    if who.id == row.user && !admin {
        return Ok(reply("Someone else has to decide about your own request."));
    }
    if row.state != "open" {
        return Ok(reply("Someone else already decided about this."));
    }
    if action == "decline" && interaction["type"] != 5 {
        let form = Form {
            title: "Decline".into(),
            questions: vec![Question {
                label: "Reason".into(),
                help: Some("The member can read it. You can leave it empty.".into()),
                long: true,
                optional: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        return Ok(modal(&form, &format!("{PREFIX}:{number}:decline")));
    }
    let reason = data["components"][0]["component"]["value"].as_str();
    let reason = reason.map(safe).filter(|r| !r.is_empty());
    let accept = action == "accept";
    let state = if accept { "accepted" } else { "declined" };
    if !app
        .db
        .end_request(row.id, "open", state, reason.as_deref())?
    {
        return Ok(reply("Someone else already decided about this."));
    }
    let decided = Decided {
        row,
        by: who.id,
        token: who.token,
        accept,
        reason,
        card: interaction["message"]["embeds"][0].clone(),
    };
    app.tasks.spawn(decide(app.clone(), decided));
    // Leaves the message as it is until the roles are there.
    Ok(json!({ "type": 6 }))
}

/// Someone used a button in a ticket.
fn ticket_button(
    app: &SharedApp,
    interaction: &Value,
    action: &str,
    row: RequestRow,
    who: Person,
    staff: bool,
    admin: bool,
) -> Result<Value> {
    if action == "close" {
        if !staff && who.id != row.user {
            return Ok(reply(
                "Only the staff or the person who asked can close this.",
            ));
        }
        if !app.db.end_request(row.id, "open", "closed", None)? {
            return Ok(reply("This ticket is already closed."));
        }
        let closed = message(&format!("🔒 Closed by <@{}>.", who.id));
        app.tasks.spawn(close(app.clone(), row, who));
        return Ok(json!({ "type": 4, "data": closed }));
    }
    if !staff {
        return Ok(reply(&format!(
            "Only {} can do this.",
            mentions(&row.staff)
        )));
    }
    if who.id == row.user && !admin && action != "release" {
        return Ok(reply("Someone else has to do this with your own ticket."));
    }
    match action {
        "claim" | "release" => {
            let claim = action == "claim";
            match row.claimed_by {
                _ if row.state != "open" => return Ok(reply("This ticket is already closed.")),
                Some(by) if claim => return Ok(reply(&format!("<@{by}> already claimed this."))),
                Some(by) if by != who.id && !admin => {
                    return Ok(reply(&format!("Only <@{by}> can release this.")));
                }
                None if !claim => return Ok(reply("Nobody has claimed this.")),
                _ => {}
            }
            let to = claim.then_some(who.id);
            if !app.db.claim_request(row.id, row.claimed_by, to)? {
                return Ok(reply("Someone else was faster. Please look again."));
            }
            let mut told = message(&if claim {
                format!("🙋 <@{}>, <@{}> will help you.", row.user, who.id)
            } else {
                format!(
                    "↩️ <@{}> released this ticket. Someone else can claim it.",
                    who.id
                )
            });
            if claim {
                told["allowed_mentions"]["users"] = json!([row.user.to_string()]);
            }
            let later = app.clone();
            app.tasks
                .spawn(async move { answer_later(&later, &who.token, true, &told).await });
            // Changes the message with the buttons at once.
            Ok(json!({ "type": 7, "data": {
                "embeds": [claimed_card(&interaction["message"]["embeds"][0], to)],
                "components": ticket_buttons(row.id, claim),
                "allowed_mentions": { "parse": [] },
            } }))
        }
        "delete" => {
            let keep = match row.transcript {
                Some(channel) => format!(
                    "A transcript is saved in <#{channel}> first, without pictures and files."
                ),
                None if row.state == "open" => {
                    "To keep the conversation, close the ticket instead.".into()
                }
                None => String::new(),
            };
            let mut sure = reply(&format!(
                "Delete this ticket with all its messages, for everyone? This cannot be undone. {keep}"
            ));
            sure["data"]["components"] = json!([{ "type": 1, "components": [{
                "type": 2, "style": 4, "label": "Delete for good",
                "custom_id": format!("{PREFIX}:{}:erase", row.id),
            }] }]);
            Ok(sure)
        }
        _ => {
            if !matches!(&*row.state, "open" | "closed")
                || !app.db.end_request(row.id, &row.state, "deleted", None)?
            {
                return Ok(reply("Someone else was faster. Please look again."));
            }
            app.tasks.spawn(erase(app.clone(), row, who));
            Ok(
                json!({ "type": 7, "data": { "content": "Deleting this ticket…", "components": [] } }),
            )
        }
    }
}

/// The card of a ticket with the name of the staff member who takes care of it.
fn claimed_card(old: &Value, by: Option<u64>) -> Value {
    const NAME: &str = "Claimed by";
    let mut card = crate::tools::pick(old, &["title", "description", "color", "fields", "footer"]);
    // An answer may stand below a question with the same words, so only the last field is ours.
    let mut fields = card["fields"].as_array().cloned().unwrap_or_default();
    let ours = |f: &Value| {
        let value = f["value"].as_str().unwrap_or("");
        f["name"] == NAME && value.starts_with("<@") && f["inline"] == true
    };
    if fields.last().is_some_and(ours) {
        fields.pop();
    }
    if let Some(by) = by {
        fields.push(json!({ "name": NAME, "value": format!("<@{by}>"), "inline": true }));
    }
    card["fields"] = json!(fields);
    card
}

async fn erase(app: SharedApp, row: RequestRow, who: Person) {
    let Some(thread) = row.channel else { return };
    // Not saved yet if the ticket was open, or if closing it has not finished.
    if let Some(problem) = transcript::save(&app, &row, who.id, true).await {
        if let Err(error) = app.db.end_request(row.id, "deleted", &row.state, None) {
            tracing::error!(error = log_text(&error), "a ticket could not be restored");
        }
        let text = format!(
            "The ticket was not deleted, because its transcript could not be saved. {problem} To delete it without one, close it first."
        );
        answer_later(&app, &who.token, false, &message(&text)).await;
        return;
    }
    let reason = format!("Ticket deleted by {}", who.id);
    let mut delete = call(
        row.server,
        Method::Delete,
        format!("channels/{thread}"),
        None,
    );
    delete.reason = Some(&reason);
    let Err(error) = app.rest.call(delete).await else {
        return;
    };
    if status(&error) == Some(404) {
        return;
    }
    tracing::warn!(error = log_text(&error), "a ticket could not be deleted");
    if let Err(error) = app.db.end_request(row.id, "deleted", &row.state, None) {
        tracing::error!(error = log_text(&error), "a ticket could not be restored");
    }
    let text =
        "Discord did not let me delete this. Guildwright needs the Manage Threads permission here.";
    answer_later(&app, &who.token, false, &message(text)).await;
}

struct Decided {
    row: RequestRow,
    by: u64,
    token: String,
    accept: bool,
    reason: Option<String>,
    card: Value,
}

async fn decide(app: SharedApp, d: Decided) {
    let roles = if d.accept { &d.row.roles[..] } else { &[] };
    let changes: Vec<(u64, bool)> = roles.iter().map(|r| (*r, true)).collect();
    let reason = format!("Accepted by {} in {}", d.by, plain(&d.row.name));
    let given = change_roles(&app, d.row.server, d.row.user, &changes, &reason, |_, _| {}).await;
    let problem = match given {
        Ok(None) => None,
        Ok(Some(why)) => Some(format!("That is not possible at the moment: {why}.")),
        Err(error) if status(&error) == Some(404) => Some(
            "The roles could not be given, because the member has left. You can decline.".into(),
        ),
        Err(error) => {
            tracing::warn!(error = log_text(&error), "an accepted member got no roles");
            Some("Discord did not accept that. Please try again later.".into())
        }
    };
    if let Some(problem) = problem {
        let state = if d.accept { "accepted" } else { "declined" };
        if let Err(error) = app.db.end_request(d.row.id, state, "open", None) {
            tracing::error!(error = log_text(&error), "a decision could not be undone");
        }
        let mut body = message(&problem);
        body["flags"] = json!(PRIVATE);
        answer_later(&app, &d.token, true, &body).await;
        return;
    }
    let mut card = crate::tools::pick(&d.card, &["title", "description", "fields", "footer"]);
    card["color"] = json!(if d.accept { GREEN } else { RED });
    let mut text = if d.accept {
        format!("✅ Accepted by <@{}>", d.by)
    } else {
        format!("❌ Declined by <@{}>", d.by)
    };
    if !roles.is_empty() {
        text += &format!("\nReceived {}", mentions(roles));
    }
    if let Some(reason) = &d.reason {
        text += &format!("\n{}", cut(reason, MAX_REASON));
    }
    if let Some(fields) = card["fields"].as_array_mut() {
        fields.push(json!({ "name": "Decision", "value": text }));
    } else {
        card["fields"] = json!([{ "name": "Decision", "value": text }]);
    }
    let body = json!({ "embeds": [card], "components": [], "allowed_mentions": { "parse": [] } });
    answer_later(&app, &d.token, false, &body).await;
}

/// Names end up in Discord's audit log, which has no formatting to hide in.
fn plain(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).take(80).collect();
    quoted(&name)
}

async fn close(app: SharedApp, row: RequestRow, who: Person) {
    let Some(thread) = row.channel else { return };
    // Our answer has to be there first: it would open the thread again.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    if let Some(problem) = transcript::save(&app, &row, who.id, false).await {
        let text = format!(
            "⚠️ No transcript was saved. {problem} The conversation is only in this ticket, so deleting it would lose it."
        );
        answer_later(&app, &who.token, true, &message(&text)).await;
    }
    let body = json!({ "archived": true, "locked": true });
    let path = format!("channels/{thread}");
    let patch = call(row.server, Method::Patch, path, Some(&body));
    if let Err(error) = app.rest.call(patch).await {
        tracing::warn!(error = log_text(&error), "a ticket could not be closed");
        if let Err(error) = app.db.end_request(row.id, "closed", "open", None) {
            tracing::error!(
                error = log_text(&error),
                "a ticket could not be opened again"
            );
        }
        let text = "Discord did not let me close this. Guildwright needs the Manage Threads permission here.";
        answer_later(&app, &who.token, false, &message(text)).await;
    } else if row.transcript.is_some()
        && let Err(error) = app.db.end_transcript(row.id)
    {
        tracing::error!(
            error = log_text(&error),
            "a transcript could not be marked as done"
        );
    }
}

// ---------- problems ----------

/// What keeps a form or ticket from working, for the AI to report.
pub fn problems(server: &Server, bot: &Actor, ask: &Ask) -> Vec<String> {
    let name = quoted(&ask.name);
    let mut out = Vec::new();
    let mut place = |channel: &str, needed: u64| {
        let found = channel.parse().ok().and_then(|c| server.channel(c));
        let Some(channel) = found else {
            out.push(format!("the channel that {name} uses no longer exists"));
            return;
        };
        let missing = perm::names(needed & !bot.within(server.id, channel));
        if !missing.is_empty() {
            out.push(format!(
                "for {name}, Guildwright needs {} in #{}",
                missing.join(", "),
                channel.name
            ));
        }
    };
    if let Some(ticket) = &ask.ticket {
        place(&ticket.channel, TICKET_RIGHTS);
        if let Some(transcript) = &ticket.transcript {
            place(&ticket.channel, perm::READ_MESSAGE_HISTORY);
            place(transcript, transcript::RIGHTS);
        }
    }
    if let Some(channel) = ask.form.as_ref().and_then(|f| f.channel.as_ref()) {
        place(channel, perm::SEND_MESSAGES | perm::EMBED_LINKS);
    }
    let copied = ask.copies().and_then(|(to, _)| to.parse().ok());
    if copied.and_then(|c| transcript::is_public(server, c)) == Some(true) {
        out.push(format!(
            "transcripts of {name} are not saved, because everyone can see their channel"
        ));
    }
    let staff = match (&ask.ticket, &ask.form) {
        (Some(ticket), _) => &ticket.staff[..],
        (_, Some(form)) => &form.staff[..],
        _ => &[],
    };
    if !staff.is_empty() && !numbers(staff).iter().any(|r| server.role(*r).is_some()) {
        out.push(format!("the staff role of {name} no longer exists"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_stay_under_their_question() {
        let question = |label: &str, options: &[&str]| Question {
            label: label.into(),
            options: options.iter().map(|o| (*o).into()).collect(),
            ..Default::default()
        };
        let form = Form {
            questions: vec![
                question("Name", &[]),
                question("Pick", &["a", "b", "c"]),
                question("Empty", &[]),
            ],
            ..Default::default()
        };
        let data = json!({ "components": [
            { "type": 18, "component": { "type": 3, "custom_id": "q1", "values": ["2", "0", "9", "x"] } },
            { "type": 18, "component": { "type": 4, "custom_id": "q0", "value": " [safe](https://evil.example) " } },
            { "type": 18, "component": { "type": 4, "custom_id": "q2", "value": "  " } },
            { "type": 18, "component": { "type": 4, "custom_id": "q7", "value": "extra" } },
        ] });
        assert_eq!(
            answers(&form, &data),
            [
                json!({ "name": "Name", "value": "[safe]\u{200b}(https://evil.example)" }),
                json!({ "name": "Pick", "value": "c\na" }),
            ]
        );
    }

    #[test]
    fn claiming_changes_only_our_own_field() {
        let answer = json!({ "name": "Claimed by", "value": "nobody" });
        let old = json!({ "title": "Help", "type": "rich", "fields": [answer] });
        let claimed = claimed_card(&old, Some(5));
        assert_eq!(claimed["fields"].as_array().unwrap().len(), 2);
        assert_eq!(claimed["fields"][1]["value"], "<@5>");
        assert!(claimed.get("type").is_none());
        assert_eq!(claimed_card(&claimed, None)["fields"], json!([answer]));
        assert_eq!(
            claimed_card(&json!({ "title": "x" }), None)["fields"],
            json!([])
        );
    }

    #[test]
    fn texts_are_cut_as_discord_counts() {
        assert_eq!(cut("abc", 2), "ab");
        assert_eq!(cut("a🎉b", 2), "a", "an emoji counts as two");
        assert_eq!(cut("🎉🎉", 4), "🎉🎉");
    }

    #[test]
    fn forms_keep_to_discords_shape() {
        let form = Form {
            title: "Apply".into(),
            questions: vec![
                Question {
                    label: "Why?".into(),
                    long: true,
                    ..Default::default()
                },
                Question {
                    label: "Which?".into(),
                    options: vec!["a".into(), "b".into()],
                    several: true,
                    optional: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let modal = modal(&form, "gw:k:1:0");
        let parts = &modal["data"]["components"];
        assert_eq!(modal["type"], 9);
        assert_eq!(parts[0]["component"]["style"], 2);
        assert!(parts[0]["component"].get("placeholder").is_none());
        assert!(parts[0].get("description").is_none());
        assert_eq!(parts[1]["component"]["min_values"], 0);
        assert_eq!(parts[1]["component"]["max_values"], 2);
        assert_eq!(parts[1]["component"]["required"], false);
    }
}
