//! Our own OAuth server for MCP clients. Discord only tells us who the user is;
//! its token is thrown away and never doubles as an MCP token.

use crate::{
    config::{Config, is_loopback},
    db::{ACCESS_TTL, Client, LOGIN_TTL, Login, PANEL, SESSION_TTL, Session, Tokens, hash, secret},
    discord::{App, Need, SharedApp, log_text},
    pages,
};
use anyhow::{Context, Result, bail};
use axum::{
    Form, Json,
    extract::{Query, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{net::IpAddr, sync::Arc, time::Duration};
use url::Url;

const MAX_METADATA: usize = 64 * 1024;

// ---------- discovery ----------

pub async fn resource_metadata(State(app): State<SharedApp>) -> Json<Value> {
    Json(json!({
        "resource": app.config.mcp_url(),
        "authorization_servers": [app.config.public_url],
        "scopes_supported": app.config.scopes(),
        "bearer_methods_supported": ["header"],
        "resource_name": "Guildwright",
    }))
}

pub async fn server_metadata(State(app): State<SharedApp>) -> Json<Value> {
    let base = &app.config.public_url;
    Json(json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/oauth/authorize"),
        "token_endpoint": format!("{base}/oauth/token"),
        "registration_endpoint": format!("{base}/oauth/register"),
        "revocation_endpoint": format!("{base}/oauth/revoke"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "revocation_endpoint_auth_methods_supported": ["none"],
        "scopes_supported": app.config.scopes(),
        "client_id_metadata_document_supported": true,
        "authorization_response_iss_parameter_supported": true,
    }))
}

/// Protects /mcp: only our own unexpired tokens get through.
pub async fn require_token(
    State(app): State<SharedApp>,
    mut request: Request,
    next: Next,
) -> Response {
    let token = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, token)| token.trim().to_owned());
    let had_token = token.is_some();
    let caller = match token.map(|t| app.db.caller(&t)).transpose() {
        Ok(caller) => caller.flatten(),
        Err(error) => {
            tracing::error!(%error, "token lookup failed");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    if let Some(mut caller) = caller {
        // Older connections may hold a permission that this service no longer offers.
        let offered = app.config.scopes();
        let kept: Vec<_> = caller
            .scope
            .split(' ')
            .filter(|s| offered.contains(s))
            .collect();
        caller.scope = kept.join(" ");
        request.extensions_mut().insert(caller);
        return next.run(request).await;
    }
    let error = if had_token {
        "error=\"invalid_token\", "
    } else {
        ""
    };
    let challenge = format!(
        "Bearer {error}resource_metadata=\"{}/.well-known/oauth-protected-resource/mcp\", scope=\"{}\"",
        app.config.public_url,
        app.config.scopes().join(" ")
    );
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, challenge)],
    )
        .into_response()
}

// ---------- clients ----------

/// Codes may only be sent to HTTPS pages or to a program on the user's own computer.
fn redirect_is_allowed(uri: &str) -> bool {
    Url::parse(uri).is_ok_and(|u| {
        u.fragment().is_none()
            && u.username().is_empty()
            && u.password().is_none()
            && (u.scheme() == "https" || (u.scheme() == "http" && is_loopback(&u)))
    })
}

/// Exact match, except that local programs may use any port (RFC 8252).
fn redirect_matches(registered: &str, given: &str) -> bool {
    if registered == given {
        return true;
    }
    let (Ok(mut a), Ok(mut b)) = (Url::parse(registered), Url::parse(given)) else {
        return false;
    };
    if a.scheme() != "http" || !is_loopback(&a) || !is_loopback(&b) {
        return false;
    }
    a.set_port(None).is_ok() && b.set_port(None).is_ok() && a == b
}

fn clean_name(name: Option<&str>) -> String {
    let name: String = name
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .take(80)
        .collect();
    if name.trim().is_empty() {
        "Unnamed MCP client".into()
    } else {
        name.trim().to_owned()
    }
}

#[derive(Deserialize)]
pub struct Registration {
    client_name: Option<String>,
    redirect_uris: Vec<String>,
    token_endpoint_auth_method: Option<String>,
}

fn oauth_error(status: StatusCode, error: &str, description: &str) -> Response {
    let body = Json(json!({ "error": error, "error_description": description }));
    (status, [(header::CACHE_CONTROL, "no-store")], body).into_response()
}

pub async fn register(State(app): State<SharedApp>, Json(body): Json<Registration>) -> Response {
    if body.redirect_uris.is_empty()
        || body.redirect_uris.len() > 10
        || !body
            .redirect_uris
            .iter()
            .all(|u| u.len() <= 2000 && redirect_is_allowed(u))
    {
        return oauth_error(
            StatusCode::BAD_REQUEST,
            "invalid_redirect_uri",
            "Redirects must use https or localhost.",
        );
    }
    if body.token_endpoint_auth_method.is_some_and(|m| m != "none") {
        return oauth_error(
            StatusCode::BAD_REQUEST,
            "invalid_client_metadata",
            "Only public clients are supported.",
        );
    }
    let client = Client {
        id: secret(),
        name: clean_name(body.client_name.as_deref()),
        redirect_uris: body.redirect_uris,
    };
    match app.db.add_client(&client) {
        Ok(true) => (
            StatusCode::CREATED,
            Json(json!({
                "client_id": client.id,
                "client_name": client.name,
                "redirect_uris": client.redirect_uris,
                "token_endpoint_auth_method": "none",
                "grant_types": ["authorization_code", "refresh_token"],
                "response_types": ["code"],
            })),
        )
            .into_response(),
        Ok(false) => oauth_error(
            StatusCode::TOO_MANY_REQUESTS,
            "temporarily_unavailable",
            "Too many new clients.",
        ),
        Err(error) => {
            tracing::error!(%error, "client registration failed");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_multicast()
                || ip.is_documentation()
                || a == 0
                || a >= 240
                || (a == 100 && (64..128).contains(&b))
                || (a == 198 && (18..20).contains(&b))
                || (a == 192 && b == 0 && c == 0))
        }
        // Only ordinary global addresses, without the ranges that embed IPv4 addresses.
        IpAddr::V6(ip) => {
            let s = ip.segments();
            (s[0] & 0xe000) == 0x2000
                && s[0] != 0x2002
                && !(s[0] == 0x2001 && (s[1] == 0 || s[1] == 0xdb8))
        }
    }
}

struct PublicOnly;

impl reqwest::dns::Resolve for PublicOnly {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async move {
            let found: Vec<_> = tokio::net::lookup_host((name.as_str(), 0))
                .await?
                .filter(|a| is_public(a.ip()))
                .collect();
            if found.is_empty() {
                return Err("address is not public".into());
            }
            Ok(Box::new(found.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

pub fn untrusted_client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .dns_resolver(Arc::new(PublicOnly))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .https_only(true)
        .timeout(Duration::from_secs(5))
        .build()?)
}

/// A client ID that is a URL points to a document describing the client.
fn metadata_url(id: &str) -> Option<Url> {
    let url = Url::parse(id).ok()?;
    let ok = id.len() <= 500
        && url.scheme() == "https"
        && matches!(url.host(), Some(url::Host::Domain(_))) // an IP address would skip the resolver check
        && url.path() != "/"
        && url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none();
    ok.then_some(url)
}

async fn fetch_metadata(app: &App, url: Url) -> Result<Client> {
    #[derive(Deserialize)]
    struct Document {
        client_id: String,
        client_name: Option<String>,
        redirect_uris: Vec<String>,
    }
    let response = app.untrusted_web.get(url.clone()).send().await?;
    if response.status() != StatusCode::OK {
        bail!("status {}", response.status());
    }
    let mut body = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        body.extend_from_slice(&chunk?);
        if body.len() > MAX_METADATA {
            bail!("document is too large");
        }
    }
    let document: Document = serde_json::from_slice(&body)?;
    if document.client_id != url.as_str() {
        bail!("document describes a different client");
    }
    Ok(Client {
        id: document.client_id,
        name: clean_name(document.client_name.as_deref()),
        redirect_uris: document
            .redirect_uris
            .into_iter()
            .filter(|u| redirect_is_allowed(u))
            .collect(),
    })
}

// ---------- login ----------

/// Browsers only accept the __Host- prefix over HTTPS, and then keep other sites out of it.
fn cookie_name(config: &Config, name: &str) -> String {
    if config.is_https() {
        format!("__Host-{name}")
    } else {
        name.to_owned()
    }
}

/// Reads one of our random cookies: "login" ties a login to one browser, "session" is a
/// person signed in to approve changes.
pub fn cookie(config: &Config, headers: &HeaderMap, name: &str) -> Option<String> {
    let name = cookie_name(config, name);
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(k, v)| *k == name && v.len() == 43)
        .map(|(_, v)| v.to_owned())
}

pub fn set_cookie(config: &Config, response: &mut Response, name: &str, value: &str) {
    let secure = if config.is_https() { "; Secure" } else { "" };
    let age = if name == "session" {
        SESSION_TTL
    } else {
        LOGIN_TTL
    };
    let text = format!(
        "{}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={age}{secure}",
        cookie_name(config, name)
    );
    response.headers_mut().append(
        header::SET_COOKIE,
        HeaderValue::from_str(&text).expect("cookie is plain ASCII"),
    );
}

/// The person signed in on our own pages, or None when a login is needed.
pub fn session(app: &App, headers: &HeaderMap) -> Result<Option<Session>> {
    match cookie(&app.config, headers, "session") {
        Some(token) => app.db.session(&token),
        None => Ok(None),
    }
}

/// Starts a login for one of our own pages. It never gives an app access.
/// `kind` is empty for approvals, or PANEL.
pub fn sign_in(app: &App, headers: &HeaderMap, kind: &str, page: String) -> Result<Response> {
    let browser = cookie(&app.config, headers, "login").unwrap_or_else(secret);
    let id = secret();
    let login = Login {
        csrf: secret(),
        stage: 1,
        client_id: kind.into(),
        client_name: String::new(),
        redirect_uri: page,
        state: None,
        challenge: String::new(),
        scope: String::new(),
        user_id: None,
        guilds: Vec::new(),
    };
    if !app.db.start_login(&id, &browser, &login)? {
        return Ok(busy());
    }
    let url = discord_login(app, &id, "identify")?;
    let mut response = Redirect::to(url.as_str()).into_response();
    set_cookie(&app.config, &mut response, "login", &browser);
    Ok(response)
}

pub fn failed(error: anyhow::Error) -> Response {
    tracing::error!(error = log_text(&error), "login failed");
    pages::message(
        StatusCode::BAD_GATEWAY,
        "Something went wrong",
        "Please try again. If you came from your AI app, start again there.",
    )
}

fn busy() -> Response {
    pages::message(
        StatusCode::SERVICE_UNAVAILABLE,
        "Too many logins right now",
        "Please try again in a few minutes.",
    )
}

fn expired() -> Response {
    pages::message(
        StatusCode::BAD_REQUEST,
        "This login is no longer valid",
        "It expired, was already used, or was started in another browser. Please start again from your AI app.",
    )
}

/// The address of Discord's own sign-in page.
fn discord_login(app: &App, state: &str, scope: &str) -> Result<Url> {
    let base = app
        .config
        .test_discord
        .as_deref()
        .unwrap_or("https://discord.com");
    let mut url = Url::parse(&format!("{base}/oauth2/authorize"))?;
    url.query_pairs_mut()
        .append_pair("client_id", &app.config.client_id.to_string())
        .append_pair("response_type", "code")
        .append_pair("scope", scope)
        .append_pair("redirect_uri", &discord_redirect(&app.config))
        .append_pair("state", state);
    Ok(url)
}

#[derive(Deserialize)]
pub struct Authorize {
    response_type: Option<String>,
    client_id: String,
    redirect_uri: String,
    state: Option<String>,
    scope: Option<String>,
    code_challenge: Option<String>,
    code_challenge_method: Option<String>,
    resource: Option<String>,
}

/// Sends the browser back to the MCP client.
fn back_to_client(
    config: &Config,
    redirect_uri: &str,
    state: Option<&str>,
    result: (&str, &str),
) -> Result<Response> {
    let mut url = Url::parse(redirect_uri)?;
    {
        let mut query = url.query_pairs_mut();
        query.append_pair(result.0, result.1);
        if let Some(state) = state {
            query.append_pair("state", state);
        }
        query.append_pair("iss", &config.public_url);
    }
    Ok(Redirect::to(url.as_str()).into_response())
}

pub async fn authorize(
    State(app): State<SharedApp>,
    headers: HeaderMap,
    Query(query): Query<Authorize>,
) -> Response {
    let client = match metadata_url(&query.client_id) {
        Some(url) => match fetch_metadata(&app, url).await {
            Ok(client) => Some(client),
            Err(error) => {
                tracing::info!(%error, "client metadata rejected");
                None
            }
        },
        None => match app.db.client(&query.client_id) {
            Ok(client) => client,
            Err(error) => return failed(error),
        },
    };
    let Some(client) = client else {
        return pages::message(
            StatusCode::BAD_REQUEST,
            "Unknown app",
            "This AI app could not be identified. Remove the connector and add it again.",
        );
    };
    if !redirect_is_allowed(&query.redirect_uri)
        || !client
            .redirect_uris
            .iter()
            .any(|r| redirect_matches(r, &query.redirect_uri))
    {
        return pages::message(
            StatusCode::BAD_REQUEST,
            "Wrong return address",
            "The app asked to return to an address it did not register.",
        );
    }

    // From here on the return address is trusted, so errors go back to the client.
    let reject = |error: &str| {
        back_to_client(
            &app.config,
            &query.redirect_uri,
            query.state.as_deref(),
            ("error", error),
        )
        .unwrap_or_else(failed)
    };
    if query.response_type.as_deref() != Some("code") {
        return reject("unsupported_response_type");
    }
    let challenge = query.code_challenge.clone().unwrap_or_default();
    if query.code_challenge_method.as_deref() != Some("S256") || challenge.len() != 43 {
        return reject("invalid_request");
    }
    if query
        .resource
        .as_ref()
        .is_some_and(|r| *r != app.config.mcp_url())
    {
        return reject("invalid_target");
    }
    let requested = query.scope.clone().unwrap_or_default();
    let offered = app.config.scopes();
    let mut scopes: Vec<_> = offered
        .iter()
        .copied()
        .filter(|s| requested.split(' ').any(|r| r == *s))
        .collect();
    if scopes.is_empty() {
        if !requested.trim().is_empty() {
            return reject("invalid_scope");
        }
        scopes.clone_from(&offered);
    }
    // Nothing works without looking at the server first.
    let basic = Need::Read.scope();
    if !scopes.contains(&basic) {
        scopes.insert(0, basic);
    }

    let browser = cookie(&app.config, &headers, "login").unwrap_or_else(secret);
    let id = secret();
    let login = Login {
        csrf: secret(),
        stage: 0,
        client_id: client.id,
        client_name: client.name,
        redirect_uri: query.redirect_uri.clone(),
        state: query.state.clone(),
        challenge,
        scope: scopes.join(" "),
        user_id: None,
        guilds: Vec::new(),
    };
    match app.db.start_login(&id, &browser, &login) {
        Ok(true) => {}
        Ok(false) => return busy(),
        Err(error) => return failed(error),
    }
    let mut response = pages::consent(&id, &login);
    set_cookie(&app.config, &mut response, "login", &browser);
    response
}

/// Looks up a submitted form's login and checks that the form came from our own page.
fn submitted(
    app: &App,
    headers: &HeaderMap,
    id: &str,
    csrf: &str,
    stage: i64,
) -> Result<Option<(String, Login)>> {
    let Some(browser) = cookie(&app.config, headers, "login") else {
        return Ok(None);
    };
    let login = app.db.login(id, &browser)?;
    Ok(login
        .filter(|l| hash(&l.csrf) == hash(csrf) && l.stage == stage)
        .map(|l| (browser, l)))
}

#[derive(Deserialize)]
pub struct Consent {
    login: String,
    csrf: String,
    action: String,
}

pub async fn consent(
    State(app): State<SharedApp>,
    headers: HeaderMap,
    Form(form): Form<Consent>,
) -> Response {
    let run = || -> Result<Response> {
        let Some((browser, login)) = submitted(&app, &headers, &form.login, &form.csrf, 0)? else {
            return Ok(expired());
        };
        if app.db.advance_login(&form.login, &browser, 0)?.is_none() {
            return Ok(expired());
        }
        if form.action != "allow" {
            return back_to_client(
                &app.config,
                &login.redirect_uri,
                login.state.as_deref(),
                ("error", "access_denied"),
            );
        }
        let url = discord_login(&app, &form.login, "identify guilds")?;
        Ok(Redirect::to(url.as_str()).into_response())
    };
    run().unwrap_or_else(failed)
}

fn discord_redirect(config: &Config) -> String {
    format!("{}/oauth/discord/callback", config.public_url)
}

#[derive(Deserialize)]
pub struct Callback {
    state: String,
    code: Option<String>,
}

pub async fn discord_callback(
    State(app): State<SharedApp>,
    headers: HeaderMap,
    Query(query): Query<Callback>,
) -> Response {
    async {
        let Some(browser) = cookie(&app.config, &headers, "login") else {
            return Ok(expired());
        };
        let Some(login) = app.db.advance_login(&query.state, &browser, 1)? else {
            return Ok(expired());
        };
        let own_page = login.client_id.is_empty() || login.client_id == PANEL;
        let Some(code) = &query.code else {
            if own_page {
                return Ok(pages::message(
                    StatusCode::BAD_REQUEST,
                    "Not signed in",
                    "Nothing was changed. Open the page again to sign in with Discord.",
                ));
            }
            return back_to_client(
                &app.config,
                &login.redirect_uri,
                login.state.as_deref(),
                ("error", "access_denied"),
            );
        };
        let (user, name, owned, uses_2fa) = identify(&app, code, !own_page).await?;
        app.db.set_2fa(user, uses_2fa)?;
        if own_page {
            let token = app.db.start_session(user, &name)?;
            let mut response = Redirect::to(&login.redirect_uri).into_response();
            set_cookie(&app.config, &mut response, "session", &token);
            return Ok(response);
        }
        // The user's own list is only a hint. Ask Discord as the bot who owns each server now.
        let mut guilds = Vec::new();
        let known: Vec<_> = owned
            .into_iter()
            .filter(|id| app.bot_is_in(*id) != Some(false))
            .take(200)
            .collect();
        for id in known.into_iter().chain(app.db.granted_servers(user)?) {
            let new = !guilds.iter().any(|(g, _)| *g == id.to_string());
            if new && let Some(name) = app.may_use(user, id).await? {
                guilds.push((id.to_string(), name));
            }
        }
        app.db
            .identify_login(&query.state, &user.to_string(), &guilds)?;
        if guilds.is_empty() {
            return Ok(pages::no_servers(&app.config.install_url()));
        }
        Ok(pages::servers(&query.state, &login, &name, &guilds))
    }
    .await
    .unwrap_or_else(failed)
}

/// Returns the Discord user, the servers they own and whether they use 2FA, then revokes the Discord token.
async fn identify(app: &App, code: &str, servers: bool) -> Result<(u64, String, Vec<u64>, bool)> {
    #[derive(Deserialize)]
    struct Token {
        access_token: String,
    }
    #[derive(Deserialize)]
    struct User {
        id: String,
        username: String,
        #[serde(default)]
        mfa_enabled: bool,
    }
    #[derive(Deserialize)]
    struct Guild {
        id: String,
        #[serde(default)]
        owner: bool,
    }
    let api = format!(
        "{}/api/v10",
        app.config
            .test_discord
            .as_deref()
            .unwrap_or("https://discord.com")
    );
    let id = app.config.client_id.to_string();
    let token: Token = app
        .web
        .post(format!("{api}/oauth2/token"))
        .basic_auth(&id, Some(&app.config.client_secret))
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &discord_redirect(&app.config)),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
        .context("Discord token response")?;
    let get = |path: &str| {
        app.web
            .get(format!("{api}{path}"))
            .bearer_auth(&token.access_token)
            .send()
    };
    let result = async {
        let user: User = get("/users/@me").await?.error_for_status()?.json().await?;
        let guilds: Vec<Guild> = if servers {
            get("/users/@me/guilds")
                .await?
                .error_for_status()?
                .json()
                .await?
        } else {
            Vec::new()
        };
        let owned = guilds
            .iter()
            .filter(|g| g.owner)
            .filter_map(|g| g.id.parse().ok())
            .collect();
        anyhow::Ok((user.id.parse()?, user.username, owned, user.mfa_enabled))
    }
    .await;
    let revoked = app
        .web
        .post(format!("{api}/oauth2/token/revoke"))
        .basic_auth(&id, Some(&app.config.client_secret))
        .form(&[
            ("token", token.access_token.as_str()),
            ("token_type_hint", "access_token"),
        ])
        .send()
        .await
        .and_then(reqwest::Response::error_for_status);
    if let Err(error) = revoked {
        tracing::warn!(%error, "could not revoke the Discord token");
    }
    result
}

pub async fn choose_servers(
    State(app): State<SharedApp>,
    headers: HeaderMap,
    Form(form): Form<Vec<(String, String)>>,
) -> Response {
    let field = |name: &str| {
        form.iter()
            .find(|(k, _)| k == name)
            .map_or("", |(_, v)| v.as_str())
    };
    let run = || -> Result<Response> {
        let id = field("login");
        let Some((browser, login)) = submitted(&app, &headers, id, field("csrf"), 2)? else {
            return Ok(expired());
        };
        // Only servers we offered count, whatever the form says.
        let chosen: Vec<String> = login
            .guilds
            .iter()
            .filter(|(g, _)| form.iter().any(|(k, v)| k == "server" && v == g))
            .map(|(g, _)| g.clone())
            .collect();
        if chosen.is_empty() {
            return Ok(pages::message(
                StatusCode::BAD_REQUEST,
                "Choose at least one server",
                "Go back and tick the servers this AI app may manage.",
            ));
        }
        // The same goes for permissions: only what the app asked for and the user ticked.
        let basic = Need::Read.scope();
        let scope: Vec<_> = app
            .config
            .scopes()
            .into_iter()
            .filter(|s| login.scope.split(' ').any(|asked| asked == *s))
            .filter(|s| *s == basic || form.iter().any(|(k, v)| k == "scope" && v == s))
            .collect();
        if app.db.advance_login(id, &browser, 2)?.is_none() {
            return Ok(expired());
        }
        let user = login.user_id.as_deref().context("login has no user")?;
        let code = app.db.connect(&login, user, &chosen, &scope.join(" "))?;
        back_to_client(
            &app.config,
            &login.redirect_uri,
            login.state.as_deref(),
            ("code", &code),
        )
    };
    run().unwrap_or_else(failed)
}

// ---------- tokens ----------

#[derive(Deserialize)]
pub struct TokenRequest {
    grant_type: String,
    client_id: Option<String>,
    code: Option<String>,
    redirect_uri: Option<String>,
    code_verifier: Option<String>,
    refresh_token: Option<String>,
    resource: Option<String>,
}

pub async fn token(State(app): State<SharedApp>, Form(form): Form<TokenRequest>) -> Response {
    let bad = |error: &str, text: &str| oauth_error(StatusCode::BAD_REQUEST, error, text);
    if form
        .resource
        .as_ref()
        .is_some_and(|r| *r != app.config.mcp_url())
    {
        return bad("invalid_target", "Tokens are only issued for this service.");
    }
    let Some(client) = form.client_id.as_deref() else {
        return bad("invalid_request", "client_id is missing.");
    };
    let result = match form.grant_type.as_str() {
        "authorization_code" => match (&form.code, &form.redirect_uri, &form.code_verifier) {
            (Some(code), Some(redirect), Some(verifier)) => {
                app.db.redeem_code(code, client, redirect, verifier)
            }
            _ => {
                return bad(
                    "invalid_request",
                    "code, redirect_uri and code_verifier are required.",
                );
            }
        },
        "refresh_token" => match &form.refresh_token {
            Some(token) => app.db.refresh(token, client),
            None => return bad("invalid_request", "refresh_token is missing."),
        },
        _ => {
            return bad(
                "unsupported_grant_type",
                "Use authorization_code or refresh_token.",
            );
        }
    };
    match result {
        Ok(Some(Tokens {
            access,
            refresh,
            scope,
        })) => (
            [(header::CACHE_CONTROL, "no-store")],
            Json(json!({
                "access_token": access,
                "token_type": "Bearer",
                "expires_in": ACCESS_TTL,
                "refresh_token": refresh,
                "scope": scope,
            })),
        )
            .into_response(),
        Ok(None) => bad(
            "invalid_grant",
            "The code or token is invalid, expired or already used.",
        ),
        Err(error) => {
            tracing::error!(%error, "token request failed");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

#[derive(Deserialize)]
pub struct Revocation {
    token: String,
}

pub async fn revoke(State(app): State<SharedApp>, Form(form): Form<Revocation>) -> StatusCode {
    match app.db.revoke_token(&form.token) {
        Ok(()) => StatusCode::OK,
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirects() {
        assert!(redirect_is_allowed(
            "https://claude.ai/api/mcp/auth_callback"
        ));
        assert!(redirect_is_allowed("http://localhost:3118/callback"));
        for bad in [
            "http://example.com/cb",
            "javascript:alert(1)",
            "https://a.example/#x",
            "https://u:p@a.example/",
            "http://localhost.evil.example/",
        ] {
            assert!(!redirect_is_allowed(bad), "{bad}");
        }
        assert!(redirect_matches(
            "http://localhost/callback",
            "http://localhost:4000/callback"
        ));
        assert!(!redirect_matches(
            "http://localhost/callback",
            "http://localhost:4000/other"
        ));
        assert!(!redirect_matches(
            "http://localhost/callback",
            "http://127.0.0.1:4000/callback"
        ));
        assert!(!redirect_matches(
            "https://a.example/cb",
            "https://a.example:444/cb"
        ));
        assert!(!redirect_matches(
            "https://a.example/cb",
            "https://a.example/cb/../x"
        ));
    }

    #[test]
    fn private_addresses_are_refused() {
        for bad in [
            "127.0.0.1",
            "10.0.0.1",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "::ffff:127.0.0.1",
            "fe80::1",
            "fc00::1",
            "2002:7f00:1::",
            "64:ff9b::7f00:1",
        ] {
            assert!(!is_public(bad.parse().unwrap()), "{bad}");
        }
        for good in ["1.1.1.1", "160.79.104.10", "2606:4700::1111"] {
            assert!(is_public(good.parse().unwrap()), "{good}");
        }
        assert!(metadata_url("https://claude.ai/oauth/claude-code-client-metadata").is_some());
        for bad in [
            "http://a.example/x",
            "https://127.0.0.1/x",
            "https://[::1]/x",
            "https://a.example/",
            "plain-id",
        ] {
            assert!(metadata_url(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn pkce_matches_the_rfc_example() {
        assert_eq!(
            hash("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }
}
