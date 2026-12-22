//! The single way out to Discord: one place for fairness, error handling and back-off.

use crate::discord::deny;
use anyhow::{Context, Result};
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;
use twilight_http::{
    Client,
    error::ErrorType,
    request::{Form, Method, Request},
};

/// Discord blocks an address after 10,000 invalid requests in 10 minutes. Stop far earlier.
const WINDOW: Duration = Duration::from_secs(600);
const MAX_INVALID_TOTAL: u32 = 3000;
const MAX_INVALID_PER_SERVER: u32 = 60;
/// Requests one server may have in flight, so that a busy one cannot starve the others.
const PER_SERVER: usize = 4;
/// Requests that do not count for a server, instead of its ID.
pub const COMMANDS: u64 = 0;
pub const LOGINS: u64 = 1;

/// Discord's refusal, reduced to what is safe to show.
#[derive(Debug)]
pub struct ApiError {
    pub status: u16,
    pub code: u64,
    pub message: String,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Discord answered {} (code {})", self.status, self.code)
    }
}
impl std::error::Error for ApiError {}

pub fn status(error: &anyhow::Error) -> Option<u16> {
    error.downcast_ref::<ApiError>().map(|e| e.status)
}

/// None instead of an error when Discord says the thing does not exist or is out of reach.
pub fn found<T>(result: Result<T>) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if matches!(status(&error), Some(403 | 404)) => Ok(None),
        Err(error) => Err(error),
    }
}

#[derive(Default)]
struct Breaker {
    since: Option<Instant>,
    total: u32,
    servers: HashMap<u64, u32>,
}

pub struct Upload {
    /// What Discord calls the file in this request.
    pub field: &'static str,
    pub file_name: String,
    pub bytes: Vec<u8>,
}

pub struct Rest {
    client: Client,
    lanes: Mutex<HashMap<u64, Arc<Semaphore>>>,
    breaker: Mutex<Breaker>,
    pub requests: std::sync::atomic::AtomicU64,
}

pub struct Call<'a> {
    pub server: u64,
    pub method: Method,
    pub path: String,
    pub body: Option<&'a Value>,
    pub reason: Option<&'a str>,
    pub upload: Option<&'a Upload>,
    /// False for webhook addresses, which carry their own secret.
    pub bot: bool,
}

pub fn method(name: &str) -> Method {
    match name {
        "POST" => Method::Post,
        "PUT" => Method::Put,
        "PATCH" => Method::Patch,
        "DELETE" => Method::Delete,
        _ => Method::Get,
    }
}

/// Percent-encodes everything that could change the meaning of a path or query.
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

impl Rest {
    pub fn new(client: Client) -> Self {
        Self {
            client,
            lanes: Mutex::default(),
            breaker: Mutex::default(),
            requests: Default::default(),
        }
    }

    pub fn client(&self) -> &Client {
        &self.client
    }

    fn check_breaker(&self, server: u64) -> Result<()> {
        let mut b = self.breaker.lock().unwrap_or_else(|e| e.into_inner());
        if b.since.is_none_or(|s| s.elapsed() > WINDOW) {
            *b = Breaker {
                since: Some(Instant::now()),
                ..Default::default()
            };
        }
        if b.total >= MAX_INVALID_TOTAL
            || (server != COMMANDS
                && b.servers.get(&server).copied().unwrap_or(0) >= MAX_INVALID_PER_SERVER)
        {
            return deny(
                "Discord refused too many requests recently, so this is paused for up to 10 minutes. Check the bot's permissions and role position.",
            );
        }
        Ok(())
    }

    fn count_invalid(&self, server: u64) {
        let mut b = self.breaker.lock().unwrap_or_else(|e| e.into_inner());
        b.total += 1;
        *b.servers.entry(server).or_default() += 1;
    }

    pub fn invalid_requests(&self) -> u32 {
        self.breaker.lock().unwrap_or_else(|e| e.into_inner()).total
    }

    fn lane(&self, server: u64) -> Arc<Semaphore> {
        let mut lanes = self.lanes.lock().unwrap_or_else(|e| e.into_inner());
        if lanes.len() > 1000 {
            lanes.retain(|_, l| Arc::strong_count(l) > 1);
        }
        lanes
            .entry(server)
            .or_insert_with(|| Arc::new(Semaphore::new(PER_SERVER)))
            .clone()
    }

    pub async fn get(&self, server: u64, path: impl Into<String>) -> Result<Value> {
        self.call(Call {
            server,
            method: Method::Get,
            path: path.into(),
            body: None,
            reason: None,
            upload: None,
            bot: true,
        })
        .await
    }

    pub async fn call(&self, call: Call<'_>) -> Result<Value> {
        self.check_breaker(call.server)?;
        let lane = self.lane(call.server);
        let _place = lane.acquire().await?;
        let mut tries = 0;
        loop {
            self.requests
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let result = self.client.request::<()>(build(&call)?).await;
            let error = match result {
                Ok(response) => {
                    let bytes = response.bytes().await.context("reading Discord's answer")?;
                    if bytes.is_empty() {
                        return Ok(Value::Null);
                    }
                    return serde_json::from_slice(&bytes).context("Discord's answer is not JSON");
                }
                Err(error) => error,
            };
            let ErrorType::Response { status, body, .. } = error.kind() else {
                return Err(error.into());
            };
            let status = status.get();
            let body: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
            if matches!(status, 401 | 403 | 429) {
                self.count_invalid(call.server);
            }
            tries += 1;
            // Safe to repeat: Discord did not carry out a request it answered with 429.
            if status == 429 && tries < 4 {
                let wait = body["retry_after"]
                    .as_f64()
                    .unwrap_or(1.0)
                    .clamp(0.05, 60.0);
                tokio::time::sleep(Duration::from_secs_f64(wait)).await;
                continue;
            }
            return Err(ApiError {
                status,
                code: body["code"].as_u64().unwrap_or(0),
                message: describe(&body),
            }
            .into());
        }
    }
}

fn build(call: &Call) -> Result<Request> {
    let mut request = twilight_http::request::RequestBuilder::raw(call.method, call.path.clone())
        .use_authorization_token(call.bot);
    if let Some(reason) = call.reason {
        // Discord allows 512 characters after encoding is undone; ours are far shorter.
        request = request.headers(std::iter::once((
            http::HeaderName::from_static("x-audit-log-reason"),
            http::HeaderValue::from_str(&encode(reason))?,
        )));
    }
    if let Some(file) = call.upload {
        let mut form = Form::new();
        if let Some(Value::Object(fields)) = call.body {
            for (name, value) in fields {
                form = form.part(
                    name.as_bytes(),
                    value.as_str().unwrap_or_default().as_bytes(),
                );
            }
        }
        request = request.form(form.file_part(
            file.field.as_bytes(),
            file.file_name.as_bytes(),
            &file.bytes,
        ));
    } else if let Some(body) = call.body {
        request = request.json(body);
    }
    Ok(request.build()?)
}

/// Discord nests the useful part of a validation error several levels deep.
fn describe(body: &Value) -> String {
    fn walk(value: &Value, path: &str, out: &mut Vec<String>) {
        let Value::Object(map) = value else { return };
        for (key, inner) in map {
            if key == "_errors" {
                for e in inner.as_array().into_iter().flatten() {
                    if let Some(message) = e["message"].as_str() {
                        out.push(format!("{path}: {message}"));
                    }
                }
            } else {
                let path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                walk(inner, &path, out);
            }
        }
    }
    let mut details = Vec::new();
    walk(&body["errors"], "", &mut details);
    let mut text = body["message"]
        .as_str()
        .unwrap_or("no reason given")
        .to_owned();
    if !details.is_empty() {
        text = format!("{text} ({})", details.join("; "));
    }
    text.chars().take(600).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validation_errors_are_readable() {
        let body = json!({ "code": 50035, "message": "Invalid Form Body",
            "errors": { "name": { "_errors": [{ "code": "X", "message": "Too long." }] } } });
        assert_eq!(describe(&body), "Invalid Form Body (name: Too long.)");
    }

    #[test]
    fn paths_cannot_be_escaped() {
        assert_eq!(
            encode("../a?b=1&c#d/🎉"),
            "..%2Fa%3Fb%3D1%26c%23d%2F%F0%9F%8E%89"
        );
    }
}
