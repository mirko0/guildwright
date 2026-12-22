//! The web pages. Every page is plain HTML with one shared style; only the home page has a script.

use crate::{
    config::Config,
    db::{Login, PlanRow},
    plan::{self, Step},
    web::VERSION,
};
use axum::{
    http::{StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use url::Url;

/// What an app can be allowed to do: scope, title, description, and whether it is ticked at first.
pub const PERMISSIONS: [(&str, &str, &str, bool); 4] = [
    (
        "config:write",
        "Change the server",
        "Channels, roles, settings and community features",
        true,
    ),
    (
        "moderation:write",
        "Moderate members",
        "Timeouts, kicks, bans and members' roles",
        true,
    ),
    (
        "messages:write",
        "Post messages",
        "Write, edit and delete messages and threads",
        true,
    ),
    (
        "messages:read",
        "Read messages",
        "This sends what your members write to the AI service. The server's owner also has to allow it with <code>/mcp messages</code>",
        false,
    ),
];

const TICK: &str = "<svg viewBox='0 0 20 20' fill=none stroke=currentColor stroke-width=2 stroke-linecap=round stroke-linejoin=round aria-hidden=true><path d='M4 10.5l4 4 8-9'/></svg>";
const HASH: &str = "<svg viewBox='0 0 16 16' fill=none stroke=currentColor stroke-width=1.6 stroke-linecap=round aria-hidden=true><path d='M6.5 2.5l-1.5 11M11 2.5l-1.5 11M2.8 5.8h11M2.2 10.2h11'/></svg>";
const VOICE: &str = "<svg viewBox='0 0 16 16' fill=none stroke=currentColor stroke-width=1.6 stroke-linecap=round stroke-linejoin=round aria-hidden=true><path d='M2 6v4h2.5L8 13V3L4.5 6zM10.8 5.8a3 3 0 010 4.4M12.8 3.8a6 6 0 010 8.4'/></svg>";
const LOCK: &str = "<svg viewBox='0 0 16 16' fill=none stroke=currentColor stroke-width=1.6 stroke-linecap=round stroke-linejoin=round aria-hidden=true><path d='M3.5 7h9v6.5h-9zM5.5 7V5a2.5 2.5 0 015 0v2'/></svg>";

pub fn escape(text: &str) -> String {
    // Invisible direction marks could make a change look like something else.
    text.replace(
        |c: char| matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}'),
        "",
    )
    .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// The first letter of a name in a square, for servers and apps.
pub fn tile(name: &str) -> String {
    let letter = name.chars().find(|c| c.is_alphanumeric()).unwrap_or('#');
    let letter: String = letter.to_uppercase().collect();
    format!(
        "<span class=tile aria-hidden=true>{}</span>",
        escape(&letter)
    )
}

/// A checkbox with a title and an optional line below it. `title` and `text` are HTML.
pub fn tick(name: &str, value: &str, on: bool, title: &str, text: &str) -> String {
    let checked = if on { " checked" } else { "" };
    let text = if text.is_empty() {
        String::new()
    } else {
        format!("<span class='muted small'>{text}</span>")
    };
    format!(
        "<label class=check><input type=checkbox name={name} value='{}'{checked}><span><b>{title}</b>{text}</span></label>",
        escape(value)
    )
}

/// The ticks for what an app may do.
pub fn permissions(offered: impl Fn(&str) -> bool, on: impl Fn(&str, bool) -> bool) -> String {
    PERMISSIONS
        .iter()
        .filter(|(scope, ..)| offered(scope))
        .map(|(scope, title, text, first)| tick("scope", scope, on(scope, *first), title, text))
        .collect()
}

/// What a page may load. Pages that ask for consent or approval never run a script.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Plain,
    Home,
    /// Shows pictures of servers and members, and may run our own scripts.
    Dashboard,
    /// The same without scripts.
    Review,
}

/// A whole page. `title`, `head` and `body` are HTML; `body` includes its own tag.
pub fn html(status: StatusCode, title: &str, head: &str, kind: Kind, body: &str) -> Response {
    let version = &*VERSION;
    let html = format!(
        "<!doctype html><html lang=en><head><meta charset=utf-8><meta name=viewport content='width=device-width,initial-scale=1'>\
<title>{title} · Guildwright</title><link rel=icon type=image/svg+xml href=/web/icon.svg>\
<meta name=theme-color media='(prefers-color-scheme:light)' content=#f4f6f5><meta name=theme-color media='(prefers-color-scheme:dark)' content=#0e1513>\
<link rel=preload as=font type=font/woff2 href=/web/instrument-sans.woff2 crossorigin>\
<link rel=stylesheet href='/web/style.css?v={version}'>{head}</head>{body}</html>"
    );
    let extra = match kind {
        Kind::Plain => "img-src 'self'",
        Kind::Home => "img-src 'self'; script-src 'self'",
        Kind::Dashboard => {
            "img-src 'self' https://cdn.discordapp.com; script-src 'self'; connect-src 'self'"
        }
        Kind::Review => "img-src 'self' https://cdn.discordapp.com",
    };
    let policy = format!(
        "default-src 'none'; style-src 'self'; font-src 'self'; {extra}; base-uri 'none'; frame-ancestors 'none'"
    );
    (
        status,
        [
            (header::CONTENT_SECURITY_POLICY, policy.as_str()),
            (header::X_FRAME_OPTIONS, "DENY"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        Html(html),
    )
        .into_response()
}

/// A page with a header and a footer. `side` is the right part of the header.
fn document(status: StatusCode, title: &str, head: &str, side: &str, main: &str) -> Response {
    let body = format!(
        "<body><header class=top><div class=wrap><a class=skip href=#main>Skip to content</a>\
<a class=logo href=/><img src=/web/icon.svg alt='' width=32 height=32>Guildwright</a>{side}</div></header>\
<main id=main>{main}</main>\
<footer class=foot><div class='wrap small muted'><span>Guildwright is not made or endorsed by Discord.</span>\
<nav aria-label=Footer><a href=/panel>Panel</a><a href=/privacy>Privacy</a></nav></div></footer></body>"
    );
    let kind = if head.contains("<script") {
        Kind::Home
    } else {
        Kind::Plain
    };
    html(status, title, head, kind, &body)
}

/// A picture from Discord in a square, or the first letter while there is none.
pub fn picture(folder: &str, id: u64, hash: Option<&str>, name: &str) -> String {
    match hash.filter(|h| h.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')) {
        Some(hash) => format!(
            "<span class=tile><img src='https://cdn.discordapp.com/{folder}/{id}/{hash}.webp?size=80' alt='' width=40 height=40 loading=lazy></span>"
        ),
        None => tile(name),
    }
}

/// A page with one task in a card. `title` and `body` are HTML, `above` goes over the card.
fn task(status: StatusCode, title: &str, above: &str, body: &str) -> Response {
    let main = format!("<div class=task>{above}<div class='card stack'>{body}</div></div>");
    document(status, title, "", "", &main)
}

/// `title` and `text` are plain text. `button` is an address and its label.
pub fn notice(
    status: StatusCode,
    title: &str,
    text: &str,
    button: Option<(&str, &str)>,
) -> Response {
    let title = escape(title);
    let button = button.map_or(String::new(), |(to, label)| {
        format!(
            "<div class=btns><a class='btn btn--primary' href='{}'>{}</a></div>",
            escape(to),
            escape(label)
        )
    });
    let body = format!("<h1>{title}</h1><p>{}</p>{button}", escape(text));
    task(status, &title, "", &body)
}

pub fn message(status: StatusCode, title: &str, text: &str) -> Response {
    notice(status, title, text, None)
}

/// Where somebody is while connecting an app.
fn steps(now: usize) -> String {
    let list: String = ["Check the app", "Sign in with Discord", "Choose servers"]
        .iter()
        .enumerate()
        .map(|(i, text)| {
            let state = match i.cmp(&now) {
                std::cmp::Ordering::Less => " class=done",
                std::cmp::Ordering::Equal => " aria-current=step",
                std::cmp::Ordering::Greater => "",
            };
            format!("<li{state}>{text}</li>")
        })
        .collect();
    format!("<ol class=steps>{list}</ol>")
}

fn pair(app: &str) -> String {
    format!(
        "<div class=pair aria-hidden=true>{}<i></i><span class=tile><img src=/web/icon.svg alt=''></span></div>",
        tile(app)
    )
}

pub fn consent(id: &str, login: &Login) -> Response {
    let destination = Url::parse(&login.redirect_uri)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_default();
    let title = format!("Connect {}?", escape(&login.client_name));
    let facts: String = [
        "You choose the servers and permissions after signing in".to_owned(),
        "Channel, role and member names from those servers are sent to this app and the AI service behind it".to_owned(),
        "Guildwright reads your Discord user ID and server list, and never sees your password".to_owned(),
        format!("Afterwards you return to <strong>{}</strong>", escape(&destination)),
    ]
    .iter()
    .map(|f| format!("<li>{TICK}<span>{f}</span></li>"))
    .collect();
    let body = format!(
        "{}<h1>{title}</h1><p>This app wants to manage Discord servers for you.</p><ul class=facts>{facts}</ul>\
<p class='note note--warn'>Only continue if you started this yourself. The app chose its own name, and nobody has checked it.</p>\
<form class='btns end' method=post action=/oauth/consent><input type=hidden name=login value='{}'><input type=hidden name=csrf value='{}'>\
<button class='btn btn--primary' name=action value=allow>Continue with Discord</button>\
<button class='btn btn--secondary' name=action value=deny>Cancel</button></form>",
        pair(&login.client_name),
        escape(id),
        escape(&login.csrf),
    );
    task(StatusCode::OK, &title, &steps(0), &body)
}

pub fn servers(id: &str, login: &Login, user: &str, guilds: &[(String, String)]) -> Response {
    // With a single server there is nothing to choose, but the choice stays visible.
    let only = guilds.len() == 1;
    let list: String = guilds
        .iter()
        .map(|(id, name)| tick("server", id, only, &escape(name), ""))
        .collect();
    let options = permissions(
        |scope| login.scope.split(' ').any(|s| s == scope),
        |_, first| first,
    );
    let body = format!(
        "<h1>Choose servers for {}</h1><p>Signed in as <strong>{}</strong>.</p>\
<form method=post action=/oauth/servers><input type=hidden name=login value='{}'><input type=hidden name=csrf value='{}'>\
<fieldset class=part><legend>Servers it may manage</legend>\
<p class='muted small'>Servers with the bot that you own, or whose owner gave you access.</p>{list}</fieldset>\
<fieldset class=part><legend>What it may do there</legend>\
<p class='muted small'>It can always look at settings, channels, roles and members. It can never do more than your own Discord roles allow, and risky changes wait for your approval.</p>{options}</fieldset>\
<div class='btns end'><button class='btn btn--primary'>Allow access</button></div></form>\
<p class='muted small'>You can change all of this later on the <a href=/panel>panel</a>, without reconnecting.</p>",
        escape(&login.client_name),
        escape(user),
        escape(id),
        escape(&login.csrf),
    );
    task(StatusCode::OK, "Choose servers", &steps(2), &body)
}

pub fn no_servers(install_url: &str) -> Response {
    let body = format!(
        "<h1>Add Guildwright to a server first</h1>\
<p>The bot is not in any server that you own or were given access to. Add it to one, then connect again from your AI app.</p>\
<div class=btns><a class='btn btn--primary' href='{}'>Add the bot to Discord</a></div>",
        escape(install_url)
    );
    task(StatusCode::OK, "Add Guildwright first", &steps(2), &body)
}

pub fn sign_in() -> Response {
    let main = "<div class=gate><div class=gate__brand><img src=/web/mark.svg alt='' width=112 height=112>\
<ul><li>Review risky changes before they happen</li><li>Choose what each connected AI app may do</li>\
<li>Give people access to your servers, or take it away</li><li>Pause all AI access</li></ul></div>\
<div class=gate__form><h1>Sign in to the Guildwright panel</h1>\
<p>Use the Discord account that you connected to your AI app.</p>\
<a class='btn btn--primary' href=/panel/login>Sign in with Discord</a>\
<p class='muted small'>Guildwright reads your user ID and username, and never sees your password. You are signed out after 30 minutes.</p></div></div>";
    document(StatusCode::OK, "Panel", "", "", main)
}

/// A plan waiting for approval, or what became of it: title and content. `app` is plain text.
pub fn plan(
    row: &PlanRow,
    steps: &[Step],
    app: &str,
    server: &str,
    csrf: &str,
) -> (&'static str, String) {
    let list = |risky: bool| -> String {
        steps
            .iter()
            .filter(|s| s.risk.is_some() == risky)
            .map(|s| {
                let risk = s.risk.as_ref().map_or(String::new(), |r| {
                    format!("<div>Why you are asked: {}</div>", escape(r))
                });
                let skip = s.skip.as_ref().map_or(String::new(), |why| {
                    format!("<div>This will be left out: {}</div>", escape(why))
                });
                let details: String = s
                    .details
                    .iter()
                    .map(|d| format!("<li>{}</li>", escape(d)))
                    .collect();
                let details = if details.is_empty() {
                    details
                } else {
                    format!("<ul>{details}</ul>")
                };
                format!(
                    "<li><b>{}</b>{risk}{skip}{details}</li>",
                    escape(&s.summary)
                )
            })
            .collect()
    };
    let intro = format!(
        "<p><strong>{}</strong> wants to change <strong>{}</strong>.</p>",
        escape(app),
        escape(server)
    );
    let (title, body) = match row.status.as_str() {
        "waiting" if plan::is_open(row) => {
            let (risky, other) = (list(true), list(false));
            let mut changes = String::new();
            if !risky.is_empty() {
                changes.push_str(&format!(
                    "<section class=part><h2>Please check</h2><ul class='changes changes--risky'>{risky}</ul></section>"
                ));
            }
            if !other.is_empty() {
                changes.push_str(&format!(
                    "<section class=part><h2>Other changes</h2><ul class=changes>{other}</ul></section>"
                ));
            }
            (
                "Approve these changes?",
                format!(
                    "{intro}<p>Only approve what you asked for. Names in quotation marks come from the server or the AI.</p>{changes}\
<form class='btns end' method=post action='/approve/{}'><input type=hidden name=csrf value='{}'>\
<button class='btn btn--primary' name=action value=approve>Approve and run</button>\
<button class='btn btn--secondary' name=action value=reject>Reject</button></form>",
                    escape(&row.id),
                    escape(csrf)
                ),
            )
        }
        "running" => (
            "The changes are being made",
            format!("{intro}<p>You can close this page.</p>"),
        ),
        "done" if !plan::left_out(row).is_empty() => {
            let left_out = plan::left_out(row);
            let list: String = left_out
                .iter()
                .map(|(change, why)| {
                    format!(
                        "<li><b>{}</b><div>{}</div></li>",
                        escape(change),
                        escape(why)
                    )
                })
                .collect();
            (
                "Some changes were left out",
                format!(
                    "{intro}<p>{} of {} changes were made. These were not:</p><ul class=changes>{list}</ul><p>You can close this page and return to your AI app.</p>",
                    steps.len() - left_out.len(),
                    steps.len()
                ),
            )
        }
        "done" => (
            "All changes were made",
            format!(
                "{intro}<p>All {} changes were made. You can close this page and return to your AI app.</p>",
                steps.len()
            ),
        ),
        "failed" => (
            "Stopped with a problem",
            format!(
                "{intro}<p class='note note--warn'>{}</p><p>Changes made before that stay in place. Your AI app can see which ones.</p>",
                escape(row.error.as_deref().unwrap_or("Unknown problem."))
            ),
        ),
        "rejected" => ("Changes rejected", "<p>Nothing was changed.</p>".into()),
        _ => (
            "This request is no longer open",
            "<p>It has expired or does not need approval. Nothing was changed here.</p>".into(),
        ),
    };
    let body = format!(
        "<div class=review><a class='crumb small' href=/panel/reviews>Back to reviews</a><div class='card stack'><h1>{title}</h1>{body}</div></div>"
    );
    (title, body)
}

pub fn home(config: &Config) -> Response {
    let address = escape(&config.mcp_url());
    let install = escape(&config.install_url());
    let head = format!(
        "<meta name=description content='A Discord bot and connector that lets Claude and other AI apps set up and manage your server, with your approval for risky changes.'>\
<meta property=og:title content='Guildwright: manage your Discord server with AI'><meta property=og:type content=website>\
<meta property=og:description content='Ask Claude for channels, roles or rules, and approve the risky changes yourself.'>\
<meta property=og:image content='{base}/web/banner.png'><script src='/web/copy.js?v={}' defer></script>",
        *VERSION,
        base = escape(&config.public_url),
    );
    let side =
        "<nav aria-label=Main><a class='btn btn--secondary' href=/panel>Open the panel</a></nav>";
    let room = |icon: &str, name: &str| format!("<li>{icon}{name}</li>");
    let rooms = [
        "<li class=cat>Welcome</li>".to_owned(),
        room(HASH, "rules"),
        room(HASH, "announcements"),
        "<li class=cat>Raids</li>".to_owned(),
        room(HASH, "sign-ups"),
        room(HASH, "loot-rules"),
        room(VOICE, "Raid 1"),
        room(VOICE, "Raid 2"),
        "<li class=cat>Staff</li>".to_owned(),
        room(LOCK, "officers"),
    ]
    .concat();
    let messages = if config.message_reading {
        "<div><h3>Messages stay closed at first</h3><p>An AI app can read messages only after the server's owner allows it with <code>/mcp messages</code> and you tick it for that app.</p></div>"
    } else {
        "<div><h3>Your members' messages stay private</h3><p>Guildwright can post for you, but AI apps never see what members write.</p></div>"
    };
    let main = format!(
        "<section class='wrap hero'><div class=stack><h1>Manage your Discord server by asking Claude</h1>\
<p class=lead>Guildwright is a Discord bot that connects to Claude and other AI apps. Ask for channels, roles, events or rules, and it makes the changes in your server.</p>\
<div class=btns><a class='btn btn--primary' href='{install}'>Add the bot to Discord</a><a class='btn btn--secondary' href=#connect>See how to connect</a></div></div>\
<div class=frame role=img aria-label='A request in an AI app, the planned changes, and the finished channel list in Discord'>\
<div aria-hidden=true><p class=said>Set up our raiding guild: rules, raid sign-ups, two voice rooms and a private channel for officers.</p>\
<div class=plan><strong>11 changes for Raiding guild</strong><ul><li>Create the role “Officer”</li><li>Create 3 categories and 7 channels</li><li>Show “officers” only to Officer</li></ul><span class=fake>Approve and run</span></div></div>\
<div class=rooms aria-hidden=true><strong>Raiding guild</strong><ul>{rooms}</ul></div></div></section>\
<section class=band id=connect><div class=wrap><h2>Connect your server in three steps</h2><ol class=how>\
<li><h3>1. Add the bot</h3><div><p>Add Guildwright to a server that you own. Discord shows the permissions it asks for.</p></div></li>\
<li><h3>2. Add the address to your AI app</h3><div><div class=address><code>{address}</code><button class='btn btn--secondary' type=button data-copy='{address}' hidden>Copy address</button></div><p id=copied class=small role=status></p>\
<dl class=apps><dt>Claude</dt><dd>Settings, then Connectors, then Add custom connector</dd>\
<dt>Claude Code</dt><dd><code>claude mcp add --transport http guildwright {address}</code></dd>\
<dt>Other apps</dt><dd>Any app that can connect to a remote MCP server with a sign-in</dd></dl></div></li>\
<li><h3>3. Sign in and choose</h3><div><p>Sign in with Discord, then tick the servers the app may manage and what it may do there. You can change both later on the panel.</p></div></li>\
</ol></div></section>\
<section class=band><div class=wrap><h2>You decide what the AI may do</h2><div class=keep>\
<div><h3>Risky changes wait for you</h3><p>Deleting, banning and giving out powerful permissions need your approval on a web page. The AI cannot approve them itself.</p></div>\
<div><h3>Owners control access</h3><p>Only a server's owner can let other people use AI there. Nobody can do more through AI than their own Discord roles allow.</p></div>\
{messages}\
<div><h3>One button stops everything</h3><p>Pause all AI access to a server on the panel, or with <code>/mcp pause</code> in Discord.</p></div>\
</div></div></section>"
    );
    document(
        StatusCode::OK,
        "Manage your Discord server with AI",
        &head,
        side,
        &main,
    )
}

pub fn privacy(config: &Config) -> Response {
    let contact = match &config.contact {
        Some(contact) => format!("Write to {}.", escape(contact)),
        None => "Contact the person who runs this service.".into(),
    };
    let reading = if config.message_reading {
        "It includes messages only if the server's owner switched that on and you allowed it when connecting."
    } else {
        "Messages that members write are never read or sent for this."
    };
    let body = format!(
        "<div class='wrap wrap--app app'><div class=prose><h1>Privacy</h1><p class=muted>Last changed on 22 December 2026.</p>\
<h2>What is stored</h2><ul>\
<li>Your Discord user ID, the AI apps you connected, the servers you chose and what you allowed</li>\
<li>Access that a server's owner gave to others, by user ID</li>\
<li>Changes made through AI and changes of access: who asked, with which app, what changed and the result. Deleted after 90 days</li>\
<li>Planned changes, including the text of messages to be posted, and saved copies of a server's settings, roles and channels. Deleted after 30 days</li>\
<li>Messages with buttons or menus made through AI: their text, what each button does, and who made them. Kept until they are deleted. Which members press them is not stored, except for the next point</li>\
<li>Tickets, and forms that staff decide about: who sent them, which button they used, which staff member claimed a ticket, how it ended and the reason that staff gave. Deleted 90 days after they end, or after a year. The answers themselves are only posted in the Discord server</li>\
<li>Transcripts are not stored here. If a server's staff turned them on, a ticket's messages are read once when it ends and posted as a file in a channel of that server. The ticket tells members so</li>\
<li>While you are signed in to the panel or an approval page, for up to 30 minutes: your username and a cookie. There are no tracking cookies</li>\
<li>Daily backups of the above, kept for 7 days</li></ul>\
<p>Your Discord password is never seen, and Discord's login token is thrown away at once. Messages and member lists are not stored: while a server's owner manages access, the list is kept in memory for up to two minutes. The panel loads pictures of servers and members from Discord.</p>\
<h2>Who receives data</h2>\
<p>When you use your AI app, the server data it asks for is sent to that app and the AI service behind it. This can include names of members. \
{reading} \
The app's own privacy terms apply to what it receives; please turn off training on your data there. Nothing is sold or used for advertising, and nothing is used to train AI models here.</p>\
<h2>Deleting data</h2><ul>\
<li>Disconnect an app on the <a href=/panel>panel</a>, or all of them with <code>/mcp disconnect</code>. They are deleted within 31 days</li>\
<li>A server's owner can delete everything stored about it on the panel, or with <code>/mcp forget</code></li></ul>\
<h2>Questions, problems and requests</h2><p>{contact}</p></div></div>"
    );
    document(StatusCode::OK, "Privacy", "", "", &body)
}
