//! A copy of a ticket's conversation, posted as one file in a channel that the staff chose.
//!
//! The messages are read once, when the ticket ends, and only pass through memory. Neither they nor
//! the file are stored here or sent to an AI app.

use crate::{
    db::RequestRow,
    discord::{App, log_text},
    interfaces::id,
    model::{Server, perm},
    pages::escape,
    requests::rights,
    rest::{COMMANDS, Call, Upload, status},
    time,
};
use anyhow::Result;
use serde_json::{Value, json};
use std::{collections::HashMap, fmt::Write};
use twilight_http::request::Method;

/// What the bot needs in the channel with the transcripts.
pub const RIGHTS: u64 =
    perm::VIEW_CHANNEL | perm::SEND_MESSAGES | perm::EMBED_LINKS | perm::ATTACH_FILES;
/// Discord accepts files of up to 10 MiB from bots.
const MAX_BYTES: usize = 8_000_000;
const MAX_MESSAGES: usize = 5000;
const PAGE: usize = 100;
/// Application flags for the Message Content intent, in large and in small bots.
const MESSAGE_CONTENT: u64 = 1 << 18 | 1 << 19;

/// Without the Message Content intent, Discord leaves out what members wrote.
pub async fn can_read(app: &App) -> Result<bool> {
    let own = app.rest.get(COMMANDS, "applications/@me").await?;
    Ok(own["flags"].as_u64().unwrap_or(0) & MESSAGE_CONTENT != 0)
}

/// Whether everyone in the server can see a channel. None if it does not exist.
pub fn is_public(server: &Server, channel: u64) -> Option<bool> {
    Some(rights(server, 0, &[], channel)? & perm::VIEW_CHANNEL != 0)
}

/// Posts the transcript. Returns why that was not possible, for the staff.
pub async fn save(app: &App, row: &RequestRow, by: u64, deleting: bool) -> Option<String> {
    let (Some(thread), Some(channel)) = (row.channel, row.transcript) else {
        return None;
    };
    match copy(app, row, thread, channel, by, deleting).await {
        Ok(problem) => problem,
        Err(error) => {
            tracing::warn!(error = log_text(&error), "a transcript could not be saved");
            Some(format!(
                "Discord did not accept it. Guildwright needs Read Message History here, and View Channel, Send Messages, Embed Links and Attach Files in <#{channel}>."
            ))
        }
    }
}

async fn copy(
    app: &App,
    row: &RequestRow,
    thread: u64,
    channel: u64,
    by: u64,
    deleting: bool,
) -> Result<Option<String>> {
    if !can_read(app).await? {
        return Ok(Some(
            "Guildwright may no longer read messages. The person who runs it can turn on the Message Content intent.".into(),
        ));
    }
    let Some(server) = app.current_server(row.server).await? else {
        return Ok(Some("The server cannot be reached at the moment.".into()));
    };
    match is_public(&server, channel) {
        None => {
            return Ok(Some(
                "The channel for transcripts no longer exists.".to_owned(),
            ));
        }
        Some(true) => {
            return Ok(Some(format!(
                "Everyone can see <#{channel}>, and tickets are private."
            )));
        }
        Some(false) => {}
    }
    let title = match app.rest.get(row.server, format!("channels/{thread}")).await {
        Ok(found) => found["name"].as_str().unwrap_or(&row.name).to_owned(),
        // Somebody deleted it by hand, so there is nothing left to copy.
        Err(error) if status(&error) == Some(404) => return Ok(None),
        Err(error) => return Err(error),
    };
    // A long conversation takes some memory, so only a few are copied at once.
    let _place = app.files.acquire().await?;
    let link = (!deleting).then(|| format!("https://discord.com/channels/{}/{thread}", row.server));
    let mut page = Page::new(&server, &title, link);
    let mut after = 0;
    loop {
        let path = format!("channels/{thread}/messages?limit={PAGE}&after={after}");
        let mut found = match app.rest.get(row.server, path).await? {
            Value::Array(list) => list,
            _ => vec![],
        };
        found.sort_by_key(|m| id(&m["id"]));
        let more = found.len() == PAGE;
        after = found.last().and_then(|m| id(&m["id"])).unwrap_or(after);
        if !found.iter().all(|m| page.add(m)) || !more {
            break;
        }
    }
    let ended = if deleting { "Deleted" } else { "Closed" };
    let mut text = format!("Opened by <@{}>\n{ended} by <@{by}>", row.user);
    if let Some(staff) = row.claimed_by {
        text += &format!("\nClaimed by <@{staff}>");
    }
    if !deleting {
        text += &format!("\nTicket: <#{thread}>");
    }
    text += &format!("\nMessages: {}", page.count);
    if page.full {
        text += "\n⚠️ The ticket is too long. Only its first messages are in the file.";
    }
    if page.files > 0 {
        text += "\nPictures and files are only listed by name.";
    }
    let body = json!({
        "embeds": [{ "title": format!("Transcript: {}", row.name), "description": text, "color": 0x5865f2 }],
        "allowed_mentions": { "parse": [] },
    });
    let form = json!({ "payload_json": body.to_string() });
    let upload = Upload {
        field: "files[0]",
        file_name: format!("{}.html", file_name(&title)),
        bytes: page.finish().into_bytes(),
    };
    app.rest
        .call(Call {
            server: row.server,
            method: Method::Post,
            path: format!("channels/{channel}/messages"),
            body: Some(&form),
            reason: None,
            upload: Some(&upload),
            bot: true,
        })
        .await?;
    Ok(None)
}

/// Only letters and digits, because the name stands in a header.
fn file_name(title: &str) -> String {
    let mut out = String::from("ticket");
    for word in title.split(|c: char| !c.is_ascii_alphanumeric()) {
        if !word.is_empty() && out.len() + word.len() < 80 {
            out.push('-');
            out.push_str(word);
        }
    }
    out
}

const HEAD: &str = "<!doctype html><html lang=en><meta charset=utf-8>\
<meta http-equiv=Content-Security-Policy content=\"default-src 'none'; style-src 'unsafe-inline'\">\
<meta name=viewport content='width=device-width,initial-scale=1'><meta name=referrer content=no-referrer>\
<style>:root{color-scheme:light dark}body{max-width:50rem;margin:2rem auto;padding:0 1rem;font:16px/1.5 system-ui,sans-serif}\
h1{font-size:1.4rem;margin:0}.m{margin:1.1rem 0;overflow-wrap:anywhere}.m p{margin:.1rem 0;white-space:pre-wrap}\
small,small a{color:light-dark(#5c5f66,#a5a8b0)}blockquote{margin:.3rem 0;padding:.1rem .8rem;border-left:4px solid light-dark(#c4c9ce,#4e5058)}\
.b{font-size:.7rem;padding:.1rem .3rem;border-radius:.2rem;background:#5865f2;color:#fff}</style>";

struct Page {
    html: String,
    /// What mentions of members, roles and channels stand for.
    names: HashMap<String, String>,
    link: Option<String>,
    count: usize,
    files: usize,
    full: bool,
}

impl Page {
    fn new(server: &Server, title: &str, link: Option<String>) -> Self {
        let roles = (server.roles.iter()).map(|r| (format!("@&{}", r.id), format!("@{}", r.name)));
        let channels =
            (server.channels.iter()).map(|c| (format!("#{}", c.id), format!("#{}", c.name)));
        let title = escape(title);
        Self {
            html: format!(
                "{HEAD}<title>{title}</title><h1>{title}</h1><small>{} · times in UTC</small>",
                escape(&server.name)
            ),
            names: roles.chain(channels).collect(),
            link,
            count: 0,
            files: 0,
            full: false,
        }
    }

    /// Adds a message. False when there is no room left.
    fn add(&mut self, m: &Value) -> bool {
        // Messages, replies and commands. The rest are Discord's own lines, such as who joined.
        if !matches!(m["type"].as_u64().unwrap_or(0), 0 | 19 | 20 | 23) {
            return true;
        }
        if self.count >= MAX_MESSAGES {
            self.full = true;
            return false;
        }
        for user in m["mentions"].as_array().into_iter().flatten() {
            if let Some(id) = user["id"].as_str() {
                let name = format!("@{}", name(user));
                self.names.insert(format!("@{id}"), name.clone());
                self.names.insert(format!("@!{id}"), name);
            }
        }
        let html = self.message(m);
        if self.html.len() + html.len() > MAX_BYTES {
            self.full = true;
            return false;
        }
        self.html += &html;
        self.count += 1;
        self.files += m["attachments"].as_array().map_or(0, Vec::len);
        true
    }

    fn message(&self, m: &Value) -> String {
        let author = &m["author"];
        let sent = m["timestamp"].as_str().and_then(time::parse);
        let mut when = sent.map(moment).unwrap_or_default();
        if let (Some(link), Some(id)) = (&self.link, id(&m["id"])) {
            when = format!("<a href='{link}/{id}'>{when}</a>");
        }
        let bot = if author["bot"] == true {
            " <span class=b>BOT</span>"
        } else {
            ""
        };
        let edited = if m["edited_timestamp"].is_string() {
            " · edited"
        } else {
            ""
        };
        let mut out = String::from("<div class=m>");
        let answered = &m["referenced_message"];
        if answered.is_object() {
            let text = self.readable(answered["content"].as_str().unwrap_or(""));
            let start: String = text.chars().take(80).collect();
            let dots = if start.len() < text.len() { "…" } else { "" };
            let _ = write!(
                out,
                "<small>↩ {}: {}{dots}</small><br>",
                escape(&name(&answered["author"])),
                escape(&start)
            );
        }
        let _ = write!(
            out,
            "<b>{}</b>{bot} <small>@{} · {} · {when}{edited}</small>",
            escape(&name(author)),
            escape(author["username"].as_str().unwrap_or("")),
            escape(author["id"].as_str().unwrap_or("")),
        );
        self.paragraph(&mut out, &m["content"]);
        for forwarded in m["message_snapshots"].as_array().into_iter().flatten() {
            out += "<blockquote><small>Forwarded</small>";
            self.paragraph(&mut out, &forwarded["message"]["content"]);
            out += "</blockquote>";
        }
        for embed in m["embeds"].as_array().into_iter().flatten() {
            out += "<blockquote>";
            self.paragraph(&mut out, &embed["author"]["name"]);
            self.heading(&mut out, &embed["title"]);
            self.paragraph(&mut out, &embed["description"]);
            for field in embed["fields"].as_array().into_iter().flatten() {
                self.heading(&mut out, &field["name"]);
                self.paragraph(&mut out, &field["value"]);
            }
            self.paragraph(&mut out, &embed["footer"]["text"]);
            out += "</blockquote>";
        }
        self.texts(&mut out, &m["components"], 0);
        self.heading(&mut out, &m["poll"]["question"]["text"]);
        for sticker in m["sticker_items"].as_array().into_iter().flatten() {
            let name = sticker["name"].as_str().unwrap_or("");
            let _ = write!(out, "<p>Sticker: {}</p>", escape(name));
        }
        for file in m["attachments"].as_array().into_iter().flatten() {
            let kilobytes = file["size"].as_u64().unwrap_or(0).div_ceil(1024);
            let name = file["filename"].as_str().unwrap_or("");
            let _ = write!(out, "<p>📎 {} ({kilobytes} KB)</p>", escape(name));
        }
        out + "</div>"
    }

    fn paragraph(&self, out: &mut String, text: &Value) {
        if let Some(text) = text.as_str().filter(|t| !t.is_empty()) {
            let _ = write!(out, "<p>{}</p>", escape(&self.readable(text)));
        }
    }

    fn heading(&self, out: &mut String, text: &Value) {
        if let Some(text) = text.as_str().filter(|t| !t.is_empty()) {
            let _ = write!(out, "<p><b>{}</b></p>", escape(&self.readable(text)));
        }
    }

    /// The texts of a message that is built from components, such as an interface.
    fn texts(&self, out: &mut String, parts: &Value, depth: u8) {
        for part in parts.as_array().into_iter().flatten() {
            if part["type"] == 10 {
                self.paragraph(out, &part["content"]);
            }
            if depth < 4 {
                self.texts(out, &part["components"], depth + 1);
            }
        }
    }

    /// Replaces what Discord writes as numbers, such as <@123>, with names. Not escaped yet.
    fn readable(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(start) = rest.find('<') {
            out += &rest[..start];
            rest = &rest[start..];
            let found =
                (rest.find('>')).and_then(|end| Some((self.stands_for(&rest[1..end])?, end)));
            if let Some((name, end)) = found {
                out += &name;
                rest = &rest[end + 1..];
            } else {
                out.push('<');
                rest = &rest[1..];
            }
        }
        out + rest
    }

    fn stands_for(&self, inner: &str) -> Option<String> {
        if let Some(name) = self.names.get(inner) {
            return Some(name.clone());
        }
        let mut parts = inner.split(':');
        match (parts.next()?, parts.next()?, parts.next()) {
            ("" | "a", emoji, Some(_)) if !emoji.is_empty() => Some(format!(":{emoji}:")),
            ("t", seconds, _) => {
                let seconds: i64 = seconds.parse().ok()?;
                // Discord itself shows nothing beyond this.
                (seconds.abs() < 8_640_000_000_000).then(|| moment(seconds))
            }
            _ => None,
        }
    }

    fn finish(self) -> String {
        self.html
    }
}

fn name(user: &Value) -> String {
    let shown = user["global_name"].as_str().or(user["username"].as_str());
    shown.unwrap_or("Unknown").to_owned()
}

/// Such as 2026-01-31 18:30.
fn moment(seconds: i64) -> String {
    let text = time::format(seconds);
    text.rsplit_once(':')
        .map_or(text.as_str(), |(minutes, _)| minutes)
        .replace('T', " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> Page {
        let server = serde_json::from_value(json!({
            "id": "1", "name": "My <b>server</b>", "owner_id": "2",
            "roles": [{ "id": "5", "name": "Staff", "permissions": "0" }],
        }))
        .unwrap();
        Page::new(
            &server,
            "Help · <i>x",
            Some("https://discord.com/channels/1/9".into()),
        )
    }

    fn written(content: &str) -> Value {
        json!({ "id": "7", "type": 0, "timestamp": "2026-01-31T18:30:05.120000+00:00", "content": content,
            "author": { "id": "3", "username": "sam", "global_name": "Sam <script>" },
            "mentions": [{ "id": "4", "username": "kim" }] })
    }

    #[test]
    fn nothing_that_members_write_becomes_html() {
        let mut page = page();
        let mut message = written("<img src=x onerror=alert(1)> '\"&");
        message["embeds"] =
            json!([{ "title": "<u>", "fields": [{ "name": "<s>", "value": "<q>" }] }]);
        message["attachments"] = json!([{ "filename": "<a>.png", "size": 1025 }]);
        message["sticker_items"] = json!([{ "name": "<h2>" }]);
        message["referenced_message"] =
            json!({ "content": "<h3>", "author": { "username": "<h4>" } });
        assert!(page.add(&message));
        assert_eq!(page.files, 1);
        let html = page.finish();
        for bad in [
            "<img", "<script", "<u>", "<s>", "<q>", "<a>", "<h2>", "<h3>", "<h4>", "<i>", "My <b>",
        ] {
            assert!(!html.contains(bad), "{bad} in {html}");
        }
        assert!(html.contains("&lt;img src=x onerror=alert(1)&gt; &#39;&quot;&amp;"));
        assert!(html.contains("2 KB") && html.contains(">2026-01-31 18:30</a>"));
    }

    #[test]
    fn mentions_are_names() {
        let mut page = page();
        page.add(&written("<@4> <@&5> <a:wave:8> <t:0:R> <@99> a < b <"));
        let html = page.finish();
        let text = "@kim @Staff :wave: 1970-01-01 00:00 &lt;@99&gt; a &lt; b &lt;";
        assert!(html.contains(text), "{html}");
        assert!(html.contains("href='https://discord.com/channels/1/9/7'"));
    }

    #[test]
    fn long_tickets_are_cut_and_discords_own_lines_left_out() {
        let mut page = page();
        assert!(page.add(&json!({ "type": 1, "content": "joined" })));
        assert_eq!(page.count, 0);
        let long = written(&"&".repeat(4000));
        while page.add(&long) {}
        assert!(page.full && page.html.len() <= MAX_BYTES);
        assert_eq!(
            file_name("Get help · ümit\"\r\n.x"),
            "ticket-Get-help-mit-x"
        );
    }
}
