//! The web panel: a dashboard with changes to review, connections and servers.
//!
//! Lists come from memory, but every change first asks Discord who owns the server. Only a
//! browser signed in with Discord gets in; tokens of AI apps mean nothing here.

use crate::{
    db::{Grant, OwnConnection, PANEL, Session, hash, now},
    discord::{App, Denied, Level, Need, Person, SharedApp, UsableServer, deny, explain, parse_id},
    model::Server,
    oauth::{self, failed, session},
    pages::{self, Kind, PERMISSIONS, escape, html, notice, permissions, picture, tick, tile},
    plan, time,
    web::VERSION,
};
use anyhow::Result;
use axum::{
    Form,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
};
use serde::Deserialize;
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

/// How changes made here appear in the history.
const VIA: &str = "the web panel";

/// Most people shown at once. Filters find the others.
const ROWS: usize = 100;

const REVIEWS: &str = "<svg viewBox='0 0 20 20' fill=none stroke=currentColor stroke-width=1.7 stroke-linecap=round stroke-linejoin=round aria-hidden=true><path d='M7.5 3.5h-2a2 2 0 00-2 2v9a2 2 0 002 2h9a2 2 0 002-2v-3M7.5 9.5l3 3 6.5-8'/></svg>";
const PLUG: &str = "<svg viewBox='0 0 20 20' fill=none stroke=currentColor stroke-width=1.7 stroke-linecap=round stroke-linejoin=round aria-hidden=true><path d='M7 3v4M13 3v4M5 7h10v3a5 5 0 01-10 0zM10 15v3'/></svg>";
const STACK: &str = "<svg viewBox='0 0 20 20' fill=none stroke=currentColor stroke-width=1.7 stroke-linecap=round stroke-linejoin=round aria-hidden=true><path d='M3.5 4h13v5h-13zM3.5 11.5h13v5h-13zM6.5 6.5h.01M6.5 14h.01'/></svg>";

type Fields = Vec<(String, String)>;

fn field<'a>(form: &'a Fields, name: &str) -> &'a str {
    form.iter()
        .find(|(k, _)| k == name)
        .map_or("", |(_, v)| v.as_str())
}

fn day(at: i64) -> String {
    time::format(at)[..10].to_owned()
}

fn minute(at: i64) -> String {
    time::format(at)[..16].replace('T', " ")
}

/// A page of the dashboard. `tab` is the one it belongs to; `title` and `body` are HTML.
fn shell(
    app: &App,
    me: &Session,
    status: StatusCode,
    tab: &str,
    title: &str,
    kind: Kind,
    body: &str,
) -> Response {
    let waiting = app.db.waiting_plans(me.user).map_or(0, |p| p.len());
    let tabs: String = [
        ("reviews", REVIEWS, "Reviews"),
        ("connections", PLUG, "Connections"),
        ("servers", STACK, "Servers"),
    ]
    .iter()
    .map(|(id, icon, name)| {
        let here = if *id == tab { " aria-current=page" } else { "" };
        let count = if *id == "reviews" && waiting > 0 {
            format!("<span class=count>{waiting}<span class=hide> waiting</span></span>")
        } else {
            String::new()
        };
        format!("<a href='/panel/{id}'{here}>{icon}<span>{name}</span>{count}</a>")
    })
    .collect();
    let body = format!(
        "<body class=dash><aside class=side><a class=skip href=#main>Skip to content</a>\
<a class=logo href=/panel><img src=/web/icon.svg alt='' width=32 height=32>Guildwright</a>\
<nav class=tabs aria-label=Dashboard>{tabs}</nav>\
<form class=me method=post action=/panel>{}<span class=who>{}</span><button class='btn btn--side'>Sign out</button></form></aside>\
<main id=main class=app>{body}\
<p class='muted small legal'>Guildwright is not made or endorsed by Discord. <a href=/privacy>Privacy</a></p></main></body>",
        token(me),
        escape(&me.name)
    );
    let scripts = if kind == Kind::Dashboard {
        let v = &*VERSION;
        format!(
            "<script src='/web/dash.js?v={v}' defer></script><script src='/web/copy.js?v={v}' defer></script>"
        )
    } else {
        String::new()
    };
    html(status, title, &scripts, kind, &body)
}

fn page(app: &App, me: &Session, tab: &str, title: &str, body: &str) -> Response {
    shell(app, me, StatusCode::OK, tab, title, Kind::Dashboard, body)
}

/// The page of one plan, which never runs a script.
pub fn review_page(app: &App, me: &Session, title: &str, body: &str) -> Response {
    shell(
        app,
        me,
        StatusCode::OK,
        "reviews",
        title,
        Kind::Review,
        body,
    )
}

fn token(me: &Session) -> String {
    format!("<input type=hidden name=csrf value='{}'>", escape(&me.csrf))
}

fn refused(app: &App, me: &Session, status: StatusCode, text: &str, back: &str) -> Response {
    let title = "Nothing was changed";
    let body = format!(
        "<div class='card stack review'><h1>{title}</h1><p>{}</p>\
<div class=btns><a class='btn btn--primary' href='{}'>Go back</a></div></div>",
        escape(text),
        escape(back)
    );
    shell(app, me, status, "", title, Kind::Review, &body)
}

/// Shows a refusal to the user. Anything else is our problem and goes to the log.
fn problem(app: &App, me: &Session, error: anyhow::Error, back: &str) -> Response {
    let status = if error.is::<Denied>() {
        StatusCode::FORBIDDEN
    } else {
        tracing::warn!(error = crate::discord::log_text(&error), "panel");
        StatusCode::BAD_GATEWAY
    };
    refused(app, me, status, &explain(&error), back)
}

/// Only fixed texts, so that a link cannot make the page say something else.
fn done(code: Option<&str>) -> String {
    let text = match code {
        Some("saved") => "Saved. Changes apply right away, without reconnecting.",
        Some("disconnected") => "The connection is removed.",
        Some("paused") => "All AI access to this server is paused.",
        Some("resumed") => "AI access is active again.",
        Some("given") => "Access saved.",
        Some("removed") => "Access removed. It ended at once.",
        Some("forgotten") => {
            "Everything stored about that server is deleted. Backups follow within 7 days. To stop using Guildwright, also remove the bot from the server."
        }
        _ => return String::new(),
    };
    format!("<p class=note role=status>{text}</p>")
}

fn go(to: &str) -> Response {
    Redirect::to(to).into_response()
}

// ---------- signing in ----------

pub async fn login(State(app): State<SharedApp>, headers: HeaderMap) -> Response {
    let run = || match session(&app, &headers)? {
        Some(_) => Ok(go("/panel")),
        None => oauth::sign_in(&app, &headers, PANEL, "/panel".into()),
    };
    run().unwrap_or_else(failed)
}

/// The signed-in user, if the form came from our own page.
fn submitted(app: &App, headers: &HeaderMap, form: &Fields) -> Result<Option<Session>> {
    Ok(session(app, headers)?.filter(|me| hash(&me.csrf) == hash(field(form, "csrf"))))
}

fn sign_in_again() -> Response {
    notice(
        StatusCode::FORBIDDEN,
        "Please sign in again",
        "Your sign-in has expired. Nothing was changed.",
        Some(("/panel", "Open the panel")),
    )
}

/// The signed-in user, or the page to show instead.
fn signed_in(app: &App, headers: &HeaderMap) -> Result<Session, Box<Response>> {
    match session(app, headers) {
        Ok(Some(me)) => Ok(me),
        Ok(None) => Err(Box::new(pages::sign_in())),
        Err(error) => Err(Box::new(failed(error))),
    }
}

#[derive(Deserialize)]
pub struct Shown {
    done: Option<String>,
    find: Option<String>,
    role: Option<String>,
    access: Option<String>,
}

/// Opens the tab that matters most now.
pub async fn show(State(app): State<SharedApp>, headers: HeaderMap) -> Response {
    let me = match signed_in(&app, &headers) {
        Ok(me) => me,
        Err(page) => return *page,
    };
    let run = || -> Result<Response> {
        Ok(go(if !app.db.waiting_plans(me.user)?.is_empty() {
            "/panel/reviews"
        } else if app.db.user_connections(me.user)?.is_empty() {
            "/panel/connections"
        } else {
            "/panel/servers"
        }))
    };
    run().unwrap_or_else(failed)
}

pub async fn sign_out(
    State(app): State<SharedApp>,
    headers: HeaderMap,
    Form(form): Form<Fields>,
) -> Response {
    let run = || -> Result<Response> {
        if submitted(&app, &headers, &form)?.is_none() {
            return Ok(sign_in_again());
        }
        if let Some(token) = oauth::cookie(&app.config, &headers, "session") {
            app.db.end_session(&token)?;
        }
        Ok(go("/panel"))
    };
    run().unwrap_or_else(failed)
}

/// "1 server", "2 servers"
fn count(number: usize, thing: &str) -> String {
    let s = if number == 1 { "" } else { "s" };
    format!("{number} {thing}{s}")
}

/// Shown while some servers can be missing from the lists.
fn starting(app: &App) -> &'static str {
    let (online, shards) = app.shards_online();
    if online < shards || shards == 0 {
        "<p class='note note--warn'>Guildwright is still connecting to Discord, so some servers may be missing. Reload this page in a minute.</p>"
    } else {
        ""
    }
}

fn server_picture(id: u64, icon: Option<&str>, name: &str) -> String {
    picture("icons", id, icon, name)
}

// ---------- reviews ----------

pub async fn reviews(State(app): State<SharedApp>, headers: HeaderMap) -> Response {
    let me = match signed_in(&app, &headers) {
        Ok(me) => me,
        Err(page) => return *page,
    };
    let run = || -> Result<Response> {
        let servers = app.usable_servers(me.user)?;
        let apps = app.db.user_connections(me.user)?;
        let server = |id: u64| {
            let known = servers.iter().find(|s| s.id == id);
            let name = known.map_or("a server", |s| s.name.as_str());
            let icon = known.and_then(|s| s.icon.as_deref());
            (server_picture(id, icon, name), escape(name))
        };
        let asked_by = |connection: i64, app: &str| {
            let own = apps.iter().find(|a| a.caller.connection == connection);
            escape(own.map_or(app, |a| a.name()))
        };
        let mut waiting = String::new();
        for p in app.db.waiting_plans(me.user)? {
            let steps = plan::steps(&p);
            let mut first: Vec<_> = steps.iter().collect();
            first.sort_by_key(|s| s.risk.is_none());
            let mut list: String = first
                .iter()
                .take(3)
                .map(|s| {
                    let risky = if s.risk.is_some() { " class=risky" } else { "" };
                    format!("<li{risky}>{}</li>", escape(&s.summary))
                })
                .collect();
            if steps.len() > 3 {
                list.push_str(&format!("<li>and {} more</li>", steps.len() - 3));
            }
            let (icon, name) = server(p.guild);
            waiting.push_str(&format!(
                "<article class='card request'><div class=id>{icon}<div><h2>{} in {name}</h2><p class='muted small'>Asked by {}, open until {} UTC</p></div></div>\
<ul class=brief>{list}</ul><a class='btn btn--primary' href='/approve/{}'>Review changes</a></article>",
                count(steps.len(), "change"),
                asked_by(p.connection, &p.client_name),
                &minute(p.expires)[11..],
                escape(&p.id)
            ));
        }
        if waiting.is_empty() {
            waiting = "<div class='card empty'><h2>Nothing is waiting for you</h2><p class=muted>When an app wants to delete something, ban someone or give out powerful permissions, the request appears here.</p></div>".into();
        }
        let recent: String = app
            .db
            .decided_plans(me.user)?
            .iter()
            .map(|(p, at)| {
                let state = match p.status.as_str() {
                    "done" => "<span class=tag>done</span>",
                    "failed" => "<span class='tag tag--warn'>stopped</span>",
                    "rejected" => "<span class=tag>rejected</span>",
                    _ => "<span class=tag>running</span>",
                };
                let (icon, name) = server(p.guild);
                format!(
                    "<li class=row><div class=id>{icon}<div><h3><a href='/approve/{}'>{} in {name}</a></h3><p class='muted small'>{}, {} UTC</p></div></div>{state}</li>",
                    escape(&p.id),
                    count(plan::steps(p).len(), "change"),
                    asked_by(p.connection, &p.client_name),
                    minute(*at),
                )
            })
            .collect();
        let recent = if recent.is_empty() {
            recent
        } else {
            format!(
                "<section><h2>Your decisions</h2><p class=muted>From the last 30 days, at most 20.</p><ul class=list>{recent}</ul></section>"
            )
        };
        let body = format!(
            "<header class=head><div><h1>Reviews</h1><p class=muted>Risky changes that need your approval. Nothing happens until you approve.</p></div></header>\
<div id=reviews><div class=requests>{waiting}</div>{recent}</div>"
        );
        Ok(page(&app, &me, "reviews", "Reviews", &body))
    };
    run().unwrap_or_else(failed)
}

// ---------- connections ----------

pub async fn connections(
    State(app): State<SharedApp>,
    headers: HeaderMap,
    Query(query): Query<Shown>,
) -> Response {
    let me = match signed_in(&app, &headers) {
        Ok(me) => me,
        Err(page) => return *page,
    };
    let run = || -> Result<Response> {
        let apps = app.db.user_connections(me.user)?;
        let list: String = apps
            .iter()
            .map(|own| {
                let caller = &own.caller;
                let kind = if own.label.is_empty() {
                    String::new()
                } else {
                    format!("{}, ", escape(&caller.client_name))
                };
                let state = if caller.guilds.is_empty() {
                    "<span class='tag tag--warn'>no servers chosen</span>".into()
                } else {
                    format!("<span class=tag>{}</span>", count(caller.guilds.len(), "server"))
                };
                format!(
                    "<li class=row><div class=id>{}<div><h2>{}</h2><p class='muted small'>{kind}last used on {}</p></div></div>\
<div class=btns>{state}<a class='btn btn--secondary' href='/panel/connections/{}'>Manage</a></div></li>",
                    tile(own.name()),
                    escape(own.name()),
                    day(own.active),
                    caller.connection,
                )
            })
            .collect();
        let list = if list.is_empty() {
            "<div class='card empty'><h2>No app is connected yet</h2><p class=muted>Connect Claude or another AI app with the address below.</p></div>".into()
        } else {
            format!("<ul class=list>{list}</ul>")
        };
        let address = escape(&app.config.mcp_url());
        let body = format!(
            "<header class=head><div><h1>Connections</h1><p class=muted>AI apps that you connected. Each has its own servers and permissions.</p></div></header>{}{list}\
<section><h2>Connect another app</h2><p class=muted>In Claude, open Settings, then Connectors, then Add custom connector, and enter this address. Then sign in with Discord.</p>\
<div class=address><code>{address}</code><button class='btn btn--secondary' type=button data-copy='{address}' hidden>Copy address</button></div><p id=copied class=small role=status></p></section>",
            done(query.done.as_deref()),
        );
        Ok(page(&app, &me, "connections", "Connections", &body))
    };
    run().unwrap_or_else(failed)
}

/// One of the user's own connections. Others are never looked at.
fn own_connection(app: &App, me: &Session, id: i64) -> Result<OwnConnection> {
    let own = app.db.user_connections(me.user)?;
    match own.into_iter().find(|o| o.caller.connection == id) {
        Some(own) => Ok(own),
        None => deny("That app is no longer connected."),
    }
}

pub async fn connection(
    State(app): State<SharedApp>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Query(query): Query<Shown>,
) -> Response {
    let me = match signed_in(&app, &headers) {
        Ok(me) => me,
        Err(page) => return *page,
    };
    let run = || -> Result<Response> {
        let own = own_connection(&app, &me, id)?;
        let servers = app.usable_servers(me.user)?;
        let body = connection_body(&app, &me, &own, &servers, query.done.as_deref());
        Ok(page(&app, &me, "connections", &escape(own.name()), &body))
    };
    run().unwrap_or_else(|error| problem(&app, &me, error, "/panel/connections"))
}

fn connection_body(
    app: &App,
    me: &Session,
    own: &OwnConnection,
    servers: &[UsableServer],
    code: Option<&str>,
) -> String {
    let caller = &own.caller;
    let mut list: String = servers
        .iter()
        .map(|s| {
            let on = caller.guilds.contains(&s.id);
            tick("server", &s.id.to_string(), on, &escape(&s.name), "")
        })
        .collect();
    // For example while Discord has an outage. Saving must not drop these silently.
    for id in &caller.guilds {
        if !servers.iter().any(|s| s.id == *id) {
            let title = format!("Server {id}");
            let text = "Not available to you now";
            list.push_str(&tick("server", &id.to_string(), true, &title, text));
        }
    }
    if list.is_empty() {
        list = "<p class=muted>None yet. <a href=/panel/servers>Add the bot to a server</a> first.</p>".into();
    }
    let offered = app.config.scopes();
    let allowed = permissions(
        |scope| offered.contains(&scope),
        |scope, _| caller.scope.split(' ').any(|s| s == scope),
    );
    let (id, token, client) = (caller.connection, token(me), escape(&caller.client_name));
    format!(
        "<a class='crumb small' href=/panel/connections>Back to connections</a>\
<header class=head><div class=id>{}<div><h1>{}</h1><p class=muted>{client}, connected on {}, last used on {}</p></div></div></header>{}{}\
<form class=stack method=post action='/panel/connections/{id}'>{token}<input type=hidden name=connection value={id}>\
<div class=card><label class=field>Name<input type=text name=label maxlength=60 value='{}' placeholder='{client}' autocomplete=off></label><p class='muted small'>Only you see this name. Leave it empty to use the app's own name.</p></div>\
<div class='card cols'><fieldset><legend>Servers it may manage</legend>{list}</fieldset>\
<fieldset><legend>What it may do there</legend>{allowed}<p class='muted small'>It can always look at settings, channels, roles and members. Risky changes wait for your review.</p></fieldset></div>\
<div class=btns><button class='btn btn--primary' name=action value=save>Save changes</button></div></form>\
<section class='card row'><div><h2>Disconnect</h2><p class=muted>The app loses access at once. To use it again, you have to connect it again.</p></div>\
<form method=post action='/panel/connections/{id}'>{token}<button class='btn btn--danger' name=action value=disconnect>Disconnect</button></form></section>",
        tile(own.name()),
        escape(own.name()),
        day(own.connected),
        day(own.active),
        done(code),
        starting(app),
        escape(&own.label),
    )
}

pub async fn change_connection(
    State(app): State<SharedApp>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Form(form): Form<Fields>,
) -> Response {
    let me = match submitted(&app, &headers, &form) {
        Ok(Some(me)) => me,
        Ok(None) => return sign_in_again(),
        Err(error) => return failed(error),
    };
    let result = async {
        let own = own_connection(&app, &me, id)?;
        match field(&form, "action") {
            "save" => {
                save(&app, &me, &own, &form).await?;
                Ok(go(&format!("/panel/connections/{id}?done=saved")))
            }
            "disconnect" => {
                app.db.disconnect(id, me.user)?;
                Ok(go("/panel/connections?done=disconnected"))
            }
            _ => deny("Unknown action."),
        }
    }
    .await;
    result.unwrap_or_else(|error| problem(&app, &me, error, "/panel/connections"))
}

async fn save(app: &App, me: &Session, own: &OwnConnection, form: &Fields) -> Result<()> {
    let caller = &own.caller;
    let mut chosen: Vec<u64> = Vec::new();
    for (_, value) in form.iter().filter(|(k, _)| k == "server").take(200) {
        let id = parse_id(value, "server")?;
        if chosen.contains(&id) {
            continue;
        }
        // Whatever the form says, a new server counts only if Discord confirms it now.
        if !caller.guilds.contains(&id) && app.may_use(me.user, id).await?.is_none() {
            return deny(
                "You can only choose servers that you own, or whose owner gave you access, and that have the bot. Reload the page and try again.",
            );
        }
        chosen.push(id);
    }
    let basic = Need::Read.scope();
    let scope: Vec<_> = app
        .config
        .scopes()
        .into_iter()
        .filter(|s| *s == basic || form.iter().any(|(k, v)| k == "scope" && v == s))
        .collect();
    let scope = scope.join(" ");
    if !app
        .db
        .update_connection(caller.connection, me.user, &chosen, &scope)?
    {
        return deny("That app is no longer connected.");
    }
    if let Some((_, label)) = form.iter().find(|(k, _)| k == "label") {
        let label: String = label.chars().filter(|c| !c.is_control()).take(60).collect();
        app.db
            .rename_connection(caller.connection, me.user, label.trim())?;
    }
    let name = &caller.client_name;
    let usable = app.usable_servers(me.user)?;
    for id in &chosen {
        if !caller.guilds.contains(id) {
            let what = format!("Let the app {name} manage this server");
            app.db.note(*id, me.user, VIA, &what)?;
        } else if caller.scope != scope && usable.iter().any(|s| s.id == *id) {
            let what = format!("Changed what the app {name} may do");
            app.db.note(*id, me.user, VIA, &what)?;
        }
    }
    for id in caller.guilds.iter().filter(|g| !chosen.contains(g)) {
        let what = format!("Stopped the app {name} from managing this server");
        app.db.note(*id, me.user, VIA, &what)?;
    }
    Ok(())
}

// ---------- servers ----------

/// The server's name, but only for its owner.
async fn own_server(app: &App, me: &Session, id: u64, live: bool) -> Result<String> {
    let known = app.usable_servers(me.user)?;
    if let Some(server) = known.into_iter().find(|s| s.id == id && s.owner && !live) {
        return Ok(server.name);
    }
    if app.bot_is_in(id) != Some(false)
        && let Some((name, owner)) = app.live_owner(id, true).await?
        && owner == me.user
    {
        return Ok(name);
    }
    // The same answer for every other server, so that nobody learns where the bot is.
    deny("Only the owner of a server that has Guildwright can open this page.")
}

pub async fn servers(
    State(app): State<SharedApp>,
    headers: HeaderMap,
    Query(query): Query<Shown>,
) -> Response {
    let me = match signed_in(&app, &headers) {
        Ok(me) => me,
        Err(page) => return *page,
    };
    let run = || -> Result<Response> {
        let servers = app.usable_servers(me.user)?;
        let own = app.db.user_connections(me.user)?;
        let mut list = String::new();
        for s in &servers {
            let used = own.iter().any(|a| a.caller.guilds.contains(&s.id));
            let mut state = String::new();
            if app.db.is_paused(s.id)? {
                state.push_str("<span class='tag tag--warn'>paused</span>");
            }
            if !used && !own.is_empty() {
                let to = match own.as_slice() {
                    [one] => format!("/panel/connections/{}", one.caller.connection),
                    _ => "/panel/connections".into(),
                };
                state.push_str(&format!(
                    "<a class='tag tag--warn' href='{to}'>not used by a connection yet</a>"
                ));
            }
            let (about, link) = if s.owner {
                let people = app.db.grants(s.id)?;
                let people = people.iter().filter(|g| g.counts(me.user)).count();
                let about = match people {
                    0 => "Only you have access".into(),
                    1 => "You and 1 other person have access".into(),
                    n => format!("You and {n} other people have access"),
                };
                let link = format!(
                    "<a class='btn btn--secondary' href='/panel/servers/{}'>Manage access</a>",
                    s.id
                );
                (about, link)
            } else {
                let grant = app.db.grant(s.id, me.user)?;
                let level = grant
                    .and_then(|g| Level::parse(&g.level))
                    .unwrap_or_default();
                (
                    format!("access given by its owner: {}", may(level).to_lowercase()),
                    String::new(),
                )
            };
            list.push_str(&format!(
                "<li class=row><div class=id>{}<div><h2>{}</h2><p class='muted small'>{about}</p></div></div><div class=btns>{state}{link}</div></li>",
                server_picture(s.id, s.icon.as_deref(), &s.name),
                escape(&s.name)
            ));
        }
        let list = if list.is_empty() {
            "<div class='card empty'><h2>No servers yet</h2><p class=muted>Add the bot to a server that you own, then reload this page.</p></div>".into()
        } else {
            format!("<ul class=list>{list}</ul>")
        };
        let body = format!(
            "<header class=head><div><h1>Servers</h1><p class=muted>Servers with the bot that you own, or whose owner gave you access. Being an administrator is not enough.</p></div>\
<a class='btn btn--primary' href='{}'>Add the bot to a server</a></header>{}{}{list}",
            escape(&app.config.install_url()),
            done(query.done.as_deref()),
            starting(&app),
        );
        Ok(page(&app, &me, "servers", "Servers", &body))
    };
    run().unwrap_or_else(failed)
}

/// The parts of a server's page: address, name.
const PARTS: [(&str, &str); 4] = [
    ("", "Access"),
    ("apps", "Connected apps"),
    ("history", "History"),
    ("settings", "Settings"),
];

pub async fn server_access(
    state: State<SharedApp>,
    headers: HeaderMap,
    Path(id): Path<u64>,
    query: Query<Shown>,
) -> Response {
    server_part(state, headers, Path((id, String::new())), query).await
}

pub async fn server_part(
    State(app): State<SharedApp>,
    headers: HeaderMap,
    Path((id, part)): Path<(u64, String)>,
    Query(query): Query<Shown>,
) -> Response {
    let me = match signed_in(&app, &headers) {
        Ok(me) => me,
        Err(page) => return *page,
    };
    let result = async {
        let name = own_server(&app, &me, id, false).await?;
        let Some((_, title)) = PARTS.iter().find(|(p, _)| *p == part) else {
            return deny("This page does not exist.");
        };
        let content = match part.as_str() {
            "apps" => connected(&app, &me, id).await?,
            "history" => history(&app, &me, id).await?,
            "settings" => settings(&app, &me, id)?,
            _ => access(&app, &me, id, &query).await?,
        };
        let tabs: String = PARTS
            .iter()
            .map(|(p, text)| {
                let here = if *p == part { " aria-current=page" } else { "" };
                let to = if p.is_empty() {
                    String::new()
                } else {
                    format!("/{p}")
                };
                format!("<a href='/panel/servers/{id}{to}'{here}>{text}</a>")
            })
            .collect();
        let known = app.cache.get(id);
        let icon = known.as_ref().and_then(|s| s.icon.as_deref());
        let paused = if app.db.is_paused(id)? && part != "settings" {
            format!(
                "<p class='note note--warn'>AI access to this server is paused. <a href='/panel/servers/{id}/settings'>Open the settings</a> to resume it.</p>"
            )
        } else {
            String::new()
        };
        let shown = escape(&name);
        let body = format!(
            "<a class='crumb small' href=/panel/servers>Back to servers</a><header class=head><div class=id>{}<h1>{shown}</h1></div></header>\
<nav class=parts aria-label='Pages of this server'>{tabs}</nav>{}{paused}{content}",
            server_picture(id, icon, &name),
            done(query.done.as_deref()),
        );
        let title = format!("{title}, {shown}");
        Ok(page(&app, &me, "servers", &title, &body))
    };
    result
        .await
        .unwrap_or_else(|error| problem(&app, &me, error, "/panel/servers"))
}

/// Puts names in place of IDs, as far as they are known.
fn person(names: &HashMap<u64, String>, id: u64) -> String {
    names.get(&id).map_or(format!("member {id}"), |n| escape(n))
}

/// The same inside a sentence of the history.
fn with_names(text: &str, names: &HashMap<u64, String>) -> String {
    let mut out = escape(text);
    for (id, name) in names {
        out = out.replace(&format!("member {id}"), &escape(name));
    }
    out
}

/// What somebody may do, in a few words.
fn may(level: Level) -> String {
    if level == Level::FULL {
        return "Everything".into();
    }
    let parts: Vec<_> = level
        .parts()
        .into_iter()
        .map(|p| match p {
            "config" => "change",
            "moderation" => "moderate",
            _ => "post",
        })
        .collect();
    if parts.is_empty() {
        return "Only look".into();
    }
    let text = parts.join(", ");
    format!("{}{}", text[..1].to_uppercase(), &text[1..])
}

/// A role with its colour. Colours are attributes, because our pages forbid styles in HTML.
fn role(server: &Server, id: u64) -> Option<String> {
    let role = server.role(id)?;
    let dot = if role.color == 0 {
        "<circle cx=5 cy=5 r=4 fill=none stroke=currentColor />".to_owned()
    } else {
        format!("<circle cx=5 cy=5 r=5 fill='#{:06x}' />", role.color)
    };
    Some(format!(
        "<span class=role><svg viewBox='0 0 10 10' aria-hidden=true>{dot}</svg>{}</span>",
        escape(&role.name)
    ))
}

/// One line of the list, with a checkbox that belongs to the form beside it.
fn row(me: &Session, server: Option<&Server>, p: &Person, grant: Option<&Grant>) -> String {
    let mut roles: Vec<_> = server
        .map(|s| p.roles.iter().filter_map(|r| s.role(*r)).collect())
        .unwrap_or_default();
    roles.sort_by_key(|r| Reverse(r.rank()));
    let more = roles.len().saturating_sub(3);
    let mut shown_roles: String = roles
        .iter()
        .take(3)
        .filter_map(|r| role(server?, r.id))
        .collect();
    if more > 0 {
        shown_roles.push_str(&format!("<span class=role>+{more}</span>"));
    }
    let (mut state, mut data) = (String::new(), " data-may=''".to_owned());
    if let Some(grant) = grant {
        let level = Level::parse(&grant.level).unwrap_or_default();
        let until = grant.expires.filter(|t| *t > now());
        state = if grant.granted_by != me.user {
            "<span class='tag tag--warn'>suspended: given by the previous owner</span>".into()
        } else if !grant.counts(me.user) {
            "<span class='tag tag--warn'>expired</span>".into()
        } else {
            let until = until.map_or(String::new(), |t| format!(" until {}", day(t)));
            format!("<span class='tag tag--on'>{}{until}</span>", may(level))
        };
        data = format!(
            " data-has=1 data-may='{}'{}",
            level.parts().join(" "),
            if until.is_some() { " data-until=1" } else { "" }
        );
    }
    let name = escape(&p.name);
    let (title, below) = match &p.shown {
        Some(shown) if *shown != p.name => (escape(shown), name.clone()),
        _ => (name.clone(), p.id.to_string()),
    };
    format!(
        "<li><label class=pick><input type=checkbox form=access name=member value='{}' data-name='{name}'{data}>{}\
<span class=pick__who><b>{title}</b><span class='muted small'>{below}</span></span><span class=roles>{shown_roles}</span>{state}</label></li>",
        p.id,
        picture("avatars", p.id, p.avatar.as_deref(), &p.name),
    )
}

/// The first page of a server: filters, the people, and the form that sets their access.
async fn access(app: &App, me: &Session, id: u64, query: &Shown) -> Result<String> {
    let text: String = query
        .find
        .as_deref()
        .unwrap_or("")
        .trim()
        .chars()
        .take(100)
        .collect();
    let needle = text.trim_start_matches('@').to_lowercase();
    let only = query.access.as_deref() == Some("yes");
    let wanted = query.role.as_deref().and_then(|r| r.parse::<u64>().ok());

    let grants = app.db.grants(id)?;
    let everyone = app.people(id).await?;
    let matches = |p: &Person| {
        needle.is_empty()
            || p.name.to_lowercase().contains(&needle)
            || p.shown
                .as_ref()
                .is_some_and(|n| n.to_lowercase().contains(&needle))
            || p.id.to_string() == needle
    };
    let has_role = |p: &Person| wanted.is_none_or(|r| p.roles.contains(&r));
    let mut people: Vec<Person> = Vec::new();
    if let Some(all) = &everyone {
        people.extend(
            all.list
                .iter()
                .filter(|p| matches(p) && has_role(p))
                .cloned(),
        );
    }
    // Without the whole list, Discord can still search by the start of a name.
    if !needle.is_empty() && everyone.as_ref().is_none_or(|all| !all.complete) {
        for p in app.search_people(id, &needle).await? {
            if has_role(&p) && !people.iter().any(|known| known.id == p.id) {
                people.push(p);
            }
        }
    }
    // People with access always appear, also after they left the server.
    let missing: HashSet<u64> = grants
        .iter()
        .map(|g| g.user_id)
        .filter(|user| {
            !people.iter().any(|p| p.id == *user)
                && everyone
                    .as_ref()
                    .is_none_or(|all| !all.list.iter().any(|p| p.id == *user))
        })
        .collect();
    if wanted.is_none() {
        let names = app.names(id, &missing).await;
        let left = missing.iter().map(|user| Person {
            id: *user,
            name: names
                .get(user)
                .cloned()
                .unwrap_or_else(|| format!("member {user}")),
            shown: None,
            avatar: None,
            roles: Vec::new(),
        });
        people.extend(left.filter(|p| matches(p)));
    }
    let grant = |user: u64| grants.iter().find(|g| g.user_id == user);
    people.retain(|p| p.id != me.user && (!only || grant(p.id).is_some()));
    people.sort_by_cached_key(|p| (grant(p.id).is_none(), p.name.to_lowercase()));
    for p in people.iter().take(ROWS) {
        app.remember_name(p.id, &p.name);
    }

    let server = app.cache.get(id);
    let server = server.as_deref();
    let rows: String = people
        .iter()
        .take(ROWS)
        .map(|p| row(me, server, p, grant(p.id)))
        .collect();
    let filtered = !needle.is_empty() || wanted.is_some() || only;
    let mut list = if !rows.is_empty() {
        format!("<ul class='list picks'>{rows}</ul>")
    } else if filtered {
        "<div class='card empty'><h2>Nobody found</h2><p class=muted>Try the start of a name, or another role.</p></div>".into()
    } else {
        "<div class='card empty'><h2>Nobody besides you</h2><p class=muted>Search for a member by name to give them access.</p></div>".into()
    };
    let total = people.len();
    let summary = if total > ROWS {
        format!("{ROWS} of {total} people shown. Search or choose a role to see others.")
    } else {
        let people = if total == 1 { "person" } else { "people" };
        format!("{total} {people} shown. Bots are left out.")
    };
    list = format!("<p class='muted small' role=status>{summary}</p>{list}");

    let roles = match (&everyone, server) {
        (Some(all), Some(server)) => {
            let mut counts: HashMap<u64, usize> = HashMap::new();
            for r in all.list.iter().flat_map(|p| &p.roles) {
                *counts.entry(*r).or_default() += 1;
            }
            let mut roles: Vec<_> = server
                .roles
                .iter()
                .filter(|r| counts.contains_key(&r.id))
                .collect();
            roles.sort_by_key(|r| Reverse(r.rank()));
            let options: String = roles
                .iter()
                .map(|r| {
                    let on = if wanted == Some(r.id) {
                        " selected"
                    } else {
                        ""
                    };
                    let name = escape(&r.name);
                    format!(
                        "<option value='{}'{on}>{name} ({})</option>",
                        r.id, counts[&r.id]
                    )
                })
                .collect();
            format!(
                "<label class=field>Role<select name=role><option value=''>All roles</option>{options}</select></label>"
            )
        }
        _ => String::new(),
    };
    let limited = match &everyone {
        None => {
            "<p class='note'>Search for people by name or user ID. The full member list and the role filter are not available for this server yet.</p>"
        }
        Some(all) if !all.complete => {
            "<p class='note'>This server is very large, so the role filter covers its first 10,000 members. Searching by name covers everyone.</p>"
        }
        Some(_) => "",
    };
    let choice = |value: &str, text: &str| {
        let on = if (value == "yes") == only {
            " selected"
        } else {
            ""
        };
        format!("<option value='{value}'{on}>{text}</option>")
    };
    let ticks: String = PERMISSIONS
        .iter()
        .filter_map(|(scope, title, text, _)| {
            Some(tick(
                "may",
                scope.strip_suffix(":write")?,
                false,
                title,
                text,
            ))
        })
        .collect();
    let ends: String = [
        ("", "Until I remove it"),
        ("keep", "Keep the current end date"),
        ("1", "For 1 day"),
        ("7", "For 7 days"),
        ("30", "For 30 days"),
        ("90", "For 90 days"),
        ("365", "For 1 year"),
    ]
    .iter()
    .map(|(value, text)| format!("<option value='{value}'>{text}</option>"))
    .collect();
    Ok(format!(
        "<div class=split><div class=stack><form id=filter class=filter action='/panel/servers/{id}'>\
<label class=field>Find people<input type=search name=find maxlength=100 value='{}' placeholder='Name or user ID' autocomplete=off></label>{roles}\
<label class=field>Show<select name=access>{}{}</select></label><button class='btn btn--secondary'>Filter</button></form>{limited}\
<div id=people>{list}</div></div>\
<form id=access class='card access' method=post action='/panel/servers/{id}'>{}<h2>Set access</h2><div id=chosen class=muted>Choose one or more people from the list.</div>\
<fieldset><legend>What they may do with AI here</legend>{ticks}</fieldset>\
<p class='muted small'>They can always look at settings, channels, roles and members. Their own Discord roles still limit what they can do.</p>\
<label class=field>Access ends<select name=ends>{ends}</select></label>\
<div class=btns><button class='btn btn--primary' name=action value=give>Save access</button><button class='btn btn--danger' name=action value=remove>Remove access</button></div></form></div>\
<a id=jump class='btn btn--primary jump' href=#access hidden></a>",
        escape(&text),
        choice("", "Everyone"),
        choice("yes", "People with access"),
        token(me),
    ))
}

async fn connected(app: &App, me: &Session, id: u64) -> Result<String> {
    let apps = app.db.connected_apps(id)?;
    if apps.is_empty() {
        return Ok("<div class='card empty'><h2>No connected apps</h2><p class=muted>Apps appear here when you, or people with access, choose this server for a connection.</p></div>".into());
    }
    let users: HashSet<u64> = apps
        .iter()
        .map(|(user, _)| *user)
        .filter(|u| *u != me.user)
        .collect();
    let mut names = app.names(id, &users).await;
    names.insert(me.user, me.name.clone());
    let list: String = apps
        .iter()
        .map(|(user, name)| {
            format!(
                "<li class=id>{}<div><h2>{}</h2><p class='muted small'>connected by {}</p></div></li>",
                tile(name),
                escape(name),
                person(&names, *user)
            )
        })
        .collect();
    Ok(format!(
        "<p class=muted>AI apps that may manage this server. The apps choose these names, and nobody has checked them. To stop someone's app, remove their access.</p><ul class=list>{list}</ul>"
    ))
}

async fn history(app: &App, me: &Session, id: u64) -> Result<String> {
    let history = app.db.recent_actions(id, 50)?;
    if history.is_empty() {
        return Ok("<div class='card empty'><h2>No changes yet</h2><p class=muted>Changes made through AI, and changes of access, appear here.</p></div>".into());
    }
    // Also the people that the entries are about, such as somebody whose access was removed.
    let users: HashSet<u64> = history
        .iter()
        .flat_map(|a| {
            let about = a.detail.split("member ").skip(1).filter_map(|t| {
                let digits: String = t.chars().take_while(char::is_ascii_digit).collect();
                digits.parse().ok()
            });
            about.chain([a.user_id])
        })
        .filter(|u| *u != me.user)
        .collect();
    let mut names = app.names(id, &users).await;
    names.insert(me.user, me.name.clone());
    let rows: String = history
        .iter()
        .map(|a| {
            let failed = if a.outcome == "ok" {
                ""
            } else {
                " <span class='tag tag--warn'>failed</span>"
            };
            format!(
                "<li><span class='muted small'>{}</span><span>{}{failed}</span><span class='muted small'>{}, with {}</span></li>",
                minute(a.at),
                with_names(&a.detail, &names),
                person(&names, a.user_id),
                escape(&a.client_name)
            )
        })
        .collect();
    Ok(format!(
        "<p class=muted>The latest 50 changes. They are kept for 90 days, and times are in UTC.</p><ol class='list log'>{rows}</ol>"
    ))
}

fn settings(app: &App, me: &Session, id: u64) -> Result<String> {
    let form = format!(
        "<form method=post action='/panel/servers/{id}'>{}",
        token(me)
    );
    let (state, button) = if app.db.is_paused(id)? {
        (
            "<h2>AI access is paused</h2><p class=muted>No AI app can do anything in this server.</p>",
            "<button class='btn btn--primary' name=action value=resume>Resume AI access</button>",
        )
    } else {
        (
            "<h2>AI access is active</h2><p class=muted>Pausing stops every AI app in this server at once, also yours. You can resume at any time.</p>",
            "<button class='btn btn--danger' name=action value=pause>Pause AI access</button>",
        )
    };
    Ok(format!(
        "<div class='card row'><div>{state}</div>{form}{button}</form></div>\
<div class='card stack'><h2>Delete stored data</h2><p class=muted>Deletes the access, history and saved states of this server, and takes it out of every connection. This cannot be undone. The server itself does not change.</p>\
{form}{}<div class='btns end'><button class='btn btn--danger' name=action value=forget>Delete stored data</button></div></form></div>",
        tick(
            "confirm",
            "yes",
            false,
            "Yes, delete everything stored about this server",
            ""
        )
    ))
}

pub async fn change_server(
    State(app): State<SharedApp>,
    headers: HeaderMap,
    Path(id): Path<u64>,
    Form(form): Form<Fields>,
) -> Response {
    let me = match submitted(&app, &headers, &form) {
        Ok(Some(me)) => me,
        Ok(None) => return sign_in_again(),
        Err(error) => return failed(error),
    };
    let here = format!("/panel/servers/{id}");
    match change_access(&app, &me, id, &form).await {
        Ok("forgotten") => go("/panel/servers?done=forgotten"),
        Ok(code @ ("paused" | "resumed")) => go(&format!("{here}/settings?done={code}")),
        Ok(code) => go(&format!("{here}?done={code}")),
        Err(error) => problem(&app, &me, error, &here),
    }
}

async fn change_access(app: &App, me: &Session, id: u64, form: &Fields) -> Result<&'static str> {
    own_server(app, me, id, true).await?;
    let members = || -> Result<Vec<u64>> {
        let chosen = form.iter().filter(|(k, _)| k == "member");
        let chosen: Result<Vec<_>> = chosen.map(|(_, v)| parse_id(v, "member")).collect();
        match chosen? {
            list if list.is_empty() => deny("Choose at least one person."),
            list if list.len() > 25 => deny("Choose at most 25 people at a time."),
            list => Ok(list),
        }
    };
    Ok(match field(form, "action") {
        "pause" => {
            app.db.set_paused(id, me.user, true)?;
            app.db.note(id, me.user, VIA, "Paused AI access")?;
            "paused"
        }
        "resume" => {
            app.db.set_paused(id, me.user, false)?;
            app.db.note(id, me.user, VIA, "Resumed AI access")?;
            "resumed"
        }
        "give" => {
            let members = members()?;
            let parts: Vec<_> = form
                .iter()
                .filter(|(k, _)| k == "may")
                .map(|(_, v)| v.as_str())
                .collect();
            let level = if parts.is_empty() {
                "viewer".into()
            } else {
                parts.join("+")
            };
            let ends = field(form, "ends");
            let days = match ends.parse::<i64>() {
                Ok(days @ 1..=365) => Some(days),
                _ if ends.is_empty() || ends == "keep" => None,
                _ => return deny("Choose when the access ends."),
            };
            for (saved, member) in members.into_iter().enumerate() {
                let expires = match days {
                    Some(days) => Some(now() + days * 86400),
                    None if ends == "keep" => app.db.grant(id, member)?.and_then(|g| g.expires),
                    None => None,
                };
                let given = app
                    .give_access(id, me.user, member, &level, expires, VIA)
                    .await;
                match given {
                    Err(error) if saved > 0 && error.is::<Denied>() => {
                        return deny(format!(
                            "Access is saved for the first {saved} of the chosen people, then it stopped at member {member}: {}",
                            explain(&error)
                        ));
                    }
                    other => other?,
                }
            }
            "given"
        }
        "remove" => {
            for member in members()? {
                if app.db.remove_grant(id, member)? {
                    let what = format!("Removed the access of member {member}");
                    app.db.note(id, me.user, VIA, &what)?;
                }
            }
            "removed"
        }
        "forget" if field(form, "confirm") == "yes" => {
            app.db.forget_server(id)?;
            "forgotten"
        }
        _ => return deny("Unknown action."),
    })
}
