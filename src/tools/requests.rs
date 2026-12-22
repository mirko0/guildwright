//! Forms and tickets as the AI describes them for an interface.

use super::{
    interfaces::{Built, own_role, short_text},
    messages::writable,
    *,
};
use crate::{
    interfaces::Mode,
    model::kind,
    plan::id,
    requests::{self, Ask, TICKET_MEMBER, TICKET_RIGHTS, rights},
    transcript,
};
use serde::Serialize;

#[derive(Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Question {
    /// Up to 45 characters.
    label: String,
    /// Small text that explains it. Up to 100 characters.
    help: Option<String>,
    /// Grey example inside the empty field. Up to 100 characters.
    placeholder: Option<String>,
    /// Room for up to 1000 characters instead of 200.
    long: bool,
    /// Can be left empty.
    optional: bool,
    /// Up to 25 answers to choose from, instead of writing.
    options: Vec<String>,
    /// With options: allow choosing more than one. Then up to 10 options.
    several: bool,
}

#[derive(Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Form {
    /// Heading of the pop-up, up to 45 characters. Normally the button's label.
    title: Option<String>,
    /// 1 to 5. Never ask for passwords or payment details.
    questions: Vec<Question>,
    /// Where the answers are posted, normally a channel only staff can see. Leave out together with a ticket.
    channel_id: Option<String>,
    /// Roles to notify about new answers.
    notify_role_ids: Vec<String>,
    /// Roles that accept or decline with buttons below the answers. Leave out when there is nothing to decide.
    staff_role_ids: Vec<String>,
    /// Roles that a member gets when staff accept.
    accept_role_ids: Vec<String>,
}

#[derive(Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Ticket {
    /// Text channel for the private threads. Normally the interface's own channel.
    channel_id: Option<String>,
    /// Roles whose members are notified and added, and who can claim, close and delete the ticket. Each needs fewer than 100 members and must see the channel.
    staff_role_ids: Vec<String>,
    /// First message in the ticket, up to 1500 characters.
    text: Option<String>,
    /// Only if the user wants transcripts: a channel only staff can see. When a ticket is closed or deleted, a copy of the conversation is posted there as a file. Members are told.
    transcript_channel_id: Option<String>,
}

/// Checks a form, a ticket or both, and makes their references final.
pub async fn ask(
    d: &Draft<'_>,
    out: &mut Built,
    label: &str,
    form: &mut Option<Form>,
    ticket: &mut Option<Ticket>,
) -> Result<Option<Ask>> {
    let mut done = Ask {
        name: label.to_owned(),
        ..Default::default()
    };
    if let Some(form) = form {
        done.form = Some(check_form(d, out, label, form, ticket.is_some()).await?);
    }
    if let Some(ticket) = ticket {
        done.ticket = Some(check_ticket(d, out, ticket).await?);
    }
    Ok((done.form.is_some() || done.ticket.is_some()).then_some(done))
}

async fn check_form(
    d: &Draft<'_>,
    out: &mut Built,
    label: &str,
    form: &mut Form,
    with_ticket: bool,
) -> Result<requests::Form> {
    let title = form.title.clone();
    let title = title.unwrap_or_else(|| label.chars().take(45).collect());
    short_text(&title, 45, "A form's title")?;
    if form.questions.is_empty() || form.questions.len() > 5 {
        return deny("A form needs 1 to 5 questions.");
    }
    out.details
        .push(format!("opens the form {}", quoted(&title)));
    let questions = (form.questions.iter())
        .map(|q| question(out, q))
        .collect::<Result<Vec<_>>>()?;
    let mut done = requests::Form {
        title,
        questions,
        ..Default::default()
    };
    if with_ticket {
        let extra = form.channel_id.is_some()
            || !form.notify_role_ids.is_empty()
            || !form.staff_role_ids.is_empty()
            || !form.accept_role_ids.is_empty();
        if extra {
            return deny(
                "With a ticket, a form has only a title and questions: the answers go into the ticket, where the staff see them.",
            );
        }
        return Ok(done);
    }
    let Some(channel) = &mut form.channel_id else {
        return deny(
            "Say where the answers go with the form's channel_id, normally a channel only staff can see.",
        );
    };
    let found = writable(d, channel).await?;
    if found.is_thread() {
        return deny("The answers of a form cannot go to a thread. Use a channel.");
    }
    d.access.require(perm::EMBED_LINKS, existing(&found))?;
    *channel = id(found.id);
    done.channel = Some(channel.clone());
    let public = rights(&d.access.server, 0, &[], found.id);
    let readers = if public.is_some_and(|p| p & perm::VIEW_CHANNEL != 0) {
        ", where everyone can read them"
    } else {
        ""
    };
    out.details
        .push(format!("answers go to {}{readers}", quoted(&found.name)));
    let notified = staff(d, &mut form.notify_role_ids, &found, true)?;
    if !notified.is_empty() {
        out.details
            .push(format!("notifies {}", notified.join(", ")));
    }
    done.notify = form.notify_role_ids.clone();
    let deciders = staff(d, &mut form.staff_role_ids, &found, false)?;
    done.staff = form.staff_role_ids.clone();
    if deciders.is_empty() {
        if !form.accept_role_ids.is_empty() {
            return deny("Say who may accept with staff_role_ids.");
        }
        return Ok(done);
    }
    if form.accept_role_ids.len() > 10 {
        return deny("Accepting can give at most 10 roles.");
    }
    let names = (form.accept_role_ids.iter_mut())
        .map(|r| {
            let name = own_role(d, out, r, Mode::Give)?;
            // Members do not get this one by themselves.
            out.roles.pop();
            Ok(name)
        })
        .collect::<Result<Vec<_>>>()?;
    let deciders = deciders.join(", ");
    out.details
        .push(format!("{deciders} can accept or decline"));
    if !names.is_empty() {
        let names = names.join(", ");
        out.details.push(format!("accepted members get {names}"));
        out.given
            .push(format!("{deciders} can give members {names} by accepting"));
    }
    done.roles = form.accept_role_ids.clone();
    Ok(done)
}

fn question(out: &mut Built, q: &Question) -> Result<requests::Question> {
    short_text(&q.label, 45, "A question")?;
    for (text, what) in [(&q.help, "A help text"), (&q.placeholder, "A placeholder")] {
        if let Some(text) = text {
            short_text(text, 100, what)?;
        }
    }
    // All chosen answers have to fit below the question.
    let (count, length) = if q.several { (10, 90) } else { (25, 100) };
    if q.options.len() > count {
        return deny(format!("This question can have at most {count} options."));
    }
    for option in &q.options {
        short_text(option, length, "An option")?;
    }
    if q.options.is_empty() && q.several {
        return deny("A question with several needs options.");
    }
    if !q.options.is_empty() && q.long {
        return deny("A question has either options or a long text, not both.");
    }
    let choices = if q.options.is_empty() {
        String::new()
    } else {
        format!(": {}", q.options.join(" / "))
    };
    out.details
        .push(format!("question {}{choices}", quoted(&q.label)));
    Ok(requests::Question {
        label: q.label.clone(),
        help: q.help.clone(),
        placeholder: q.placeholder.clone(),
        long: q.long,
        optional: q.optional,
        options: q.options.clone(),
        several: q.several,
    })
}

async fn check_ticket(
    d: &Draft<'_>,
    out: &mut Built,
    ticket: &mut Ticket,
) -> Result<requests::Ticket> {
    let place = ticket.channel_id.get_or_insert_with(|| out.home.clone());
    let channel = d.channel(place).await?;
    if channel.kind != kind::TEXT {
        return deny("Tickets are private threads, which Discord only allows in text channels.");
    }
    d.access.require(TICKET_RIGHTS, existing(&channel))?;
    *place = id(channel.id);
    let place = place.clone();
    let names = staff(d, &mut ticket.staff_role_ids, &channel, true)?;
    if names.is_empty() {
        return deny("Say who answers tickets with staff_role_ids.");
    }
    if let Some(text) = &mut ticket.text {
        *text = d.link(text);
        short_text(text, 1500, "A ticket's text")?;
    }
    let where_ = quoted(&channel.name);
    out.details.push(format!(
        "opens a private ticket in {where_} for the member and {}",
        names.join(", ")
    ));
    out.details.push(format!(
        "{} can claim, close and permanently delete these tickets",
        names.join(", ")
    ));
    if let Some(text) = &ticket.text {
        out.details.push(format!("text in the ticket: {text}"));
    }
    let transcript = match &mut ticket.transcript_channel_id {
        Some(text) => {
            check_transcript(d, out, text, &channel).await?;
            Some(text.clone())
        }
        None => None,
    };
    if rights(&d.access.server, 0, &[], channel.id)
        .is_some_and(|p| p & TICKET_MEMBER != TICKET_MEMBER)
    {
        out.details.push(format!(
            "only works for members who can see {where_} and write in threads there, which is not everyone"
        ));
    }
    Ok(requests::Ticket {
        channel: place,
        staff: ticket.staff_role_ids.clone(),
        text: ticket.text.clone(),
        transcript,
    })
}

async fn check_transcript(
    d: &Draft<'_>,
    out: &mut Built,
    text: &mut String,
    tickets: &Channel,
) -> Result<()> {
    if !transcript::can_read(d.app).await? {
        return deny(
            "Transcripts need the Message Content intent, which is off for this bot. The person who runs Guildwright can turn it on in Discord's Developer Portal, on the Bot page.",
        );
    }
    d.access
        .require(perm::READ_MESSAGE_HISTORY, existing(tickets))?;
    let found = writable(d, text).await?;
    let name = quoted(&found.name);
    if found.is_thread() {
        return deny("Transcripts cannot go to a thread. Use a channel.");
    }
    d.access.require(transcript::RIGHTS, existing(&found))?;
    let server = &d.access.server;
    if transcript::is_public(server, found.id) == Some(true) {
        return deny(format!(
            "Everyone can see {name}, and tickets are private. Use a channel only staff can see for transcripts."
        ));
    }
    *text = id(found.id);
    out.details.push(format!(
        "saves the conversation as a file in {name} when a ticket ends, and tells members so"
    ));
    // Nobody can read these yet if this plan creates the channel.
    let readers: Vec<_> = (server.roles.iter())
        .filter(|r| !r.managed && r.id != server.id)
        .filter(|r| {
            rights(server, 0, &[r.id], found.id).is_some_and(|p| p & perm::VIEW_CHANNEL != 0)
        })
        .map(|r| quoted(&r.name))
        .collect();
    if !readers.is_empty() {
        out.details
            .push(format!("{name} can be read by {}", readers.join(", ")));
    }
    out.given
        .push(format!("private tickets are copied to {name}"));
    Ok(())
}

/// Checks roles that have to see a channel, and that are notified there if `notify`.
fn staff(d: &Draft, list: &mut [String], channel: &Channel, notify: bool) -> Result<Vec<String>> {
    if list.len() > 10 {
        return deny("Use at most 10 roles.");
    }
    list.iter_mut()
        .map(|text| {
            let role = d.role(text)?;
            let name = quoted(&role.name);
            if role.id == d.server_id() {
                return deny("@everyone cannot be staff or be notified. Choose a role.");
            }
            if notify && !role.mentionable {
                d.access
                    .require(perm::MENTION_EVERYONE, existing(channel))?;
            }
            // Unknown for roles and channels that this plan creates.
            let known = d.access.server.role(role.id).is_some();
            let bits = rights(&d.access.server, 0, &[role.id], channel.id);
            if known && bits.is_some_and(|b| b & perm::VIEW_CHANNEL == 0) {
                return deny(format!(
                    "Members with {name} cannot see {}. Allow it with set_channel_permissions, or choose another channel.",
                    quoted(&channel.name)
                ));
            }
            *text = id(role.id);
            Ok(name)
        })
        .collect()
}
