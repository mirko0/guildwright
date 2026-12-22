//! Every change goes through here: check, preview, approve if risky, run, log.
//!
//! A tool turns its arguments into steps, each one a Discord request. The same code checks a
//! single change and a whole server layout. Before a stored plan runs, it is built again from
//! Discord's current state; if the result differs from what was shown, it is refused.

use crate::{
    db::{Caller, PLAN_TTL, PlanRow, now, secret},
    discord::{Access, App, Need, SharedApp, deny, explain, log_text, parse_id},
    model::{Channel, Role},
    rest::{Call, Upload, encode, method, status},
    tools,
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

const MAX_STEPS: usize = 250;
const MAX_ENTRIES: usize = 500;
const MAX_SIZE: usize = 1_000_000;
/// While a plan runs, the user's access is checked against Discord again this often.
const RECHECK: Duration = Duration::from_secs(20);
/// More changes than this always need approval.
const LARGE: usize = 30;
/// How long a tool call waits before it returns a job to check later.
const WAIT: Duration = Duration::from_secs(25);
/// Placeholders for things that do not exist yet. Real Discord IDs are far larger.
const NEW_IDS: u64 = 1 << 20;

/// One entry of a plan: a write tool and its arguments.
#[derive(Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Item {
    /// Name of a tool that changes something, such as create_channels.
    pub tool: String,
    /// That tool's arguments, without server_id.
    pub arguments: Map<String, Value>,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    /// What happens, in words written by us, never by the AI.
    pub summary: String,
    pub details: Vec<String>,
    pub tool: String,
    pub method: String,
    pub path: String,
    pub body: Option<Value>,
    /// Why a human has to approve this, if so.
    pub risk: Option<String>,
    /// Placeholder that later steps use for the thing this step creates.
    pub creates: Option<u64>,
    /// Discord's audit log type for this creation, used to recover after a crash.
    pub audit: Option<u16>,
    /// Body field and the address of the picture or sound to put in it.
    pub file: Option<(String, String)>,
    /// The address needs this webhook's secret, which is fetched at the last moment.
    pub webhook: Option<u64>,
    /// The user's own reason, shown in Discord's audit log.
    pub note: Option<String>,
    /// Voice channel the bot has to be in for this step.
    pub voice: Option<u64>,
    /// What to remember about a message with buttons or menus once the step is done.
    pub interface: Option<Value>,
    /// Why this cannot be done. It is shown and reported, but nothing is sent to Discord.
    pub skip: Option<String>,
    /// Nothing else depends on this step, so the plan goes on if Discord refuses it.
    pub optional: bool,
}

impl Step {
    pub fn new(method: &str, path: impl Into<String>, summary: impl Into<String>) -> Self {
        Self {
            method: method.into(),
            path: path.into(),
            summary: summary.into(),
            ..Default::default()
        }
    }
    /// Something that was asked for but is not possible.
    pub fn skipped(summary: impl Into<String>, why: impl Into<String>) -> Self {
        Self {
            summary: summary.into(),
            skip: Some(why.into()),
            ..Default::default()
        }
    }
    pub fn optional(mut self) -> Self {
        self.optional = true;
        self
    }
    pub fn body(mut self, body: Value) -> Self {
        self.body = Some(body);
        self
    }
    pub fn risk(mut self, why: impl Into<String>) -> Self {
        let why = why.into();
        match &mut self.risk {
            // Whoever approves has to see every reason, not only the first.
            Some(old) if !old.contains(&why) => *old = format!("{old}; {why}"),
            Some(_) => {}
            None => self.risk = Some(why),
        }
        self
    }
    pub fn risk_if(self, condition: bool, why: impl Into<String>) -> Self {
        if condition { self.risk(why) } else { self }
    }
    pub fn note(mut self, note: Option<&String>) -> Self {
        self.note = note.map(|n| n.chars().filter(|c| !c.is_control()).take(300).collect());
        self
    }
    pub fn detail(mut self, line: impl Into<String>) -> Self {
        self.details.push(line.into());
        self
    }
    pub fn creates(mut self, id: u64, audit: u16) -> Self {
        self.creates = Some(id);
        self.audit = Some(audit);
        self
    }
    /// For creations that nothing later in a plan refers to.
    pub fn audit(mut self, kind: u16) -> Self {
        self.audit = Some(kind);
        self
    }
    pub fn file(mut self, field: &str, address: Option<&String>) -> Self {
        self.file = address.map(|a| (field.into(), a.clone()));
        self
    }
}

/// An ID for use in a path or body. Placeholders are replaced when the plan runs.
pub fn id(id: u64) -> String {
    if id < NEW_IDS {
        format!("\u{1}{id}\u{1}")
    } else {
        id.to_string()
    }
}

/// A moment relative to when the step runs.
pub fn from_now(seconds: i64) -> String {
    format!("\u{1}now+{seconds}\u{1}")
}

/// A plan being put together. Its server copy already includes the earlier changes.
pub struct Draft<'a> {
    pub app: &'a App,
    pub access: Access,
    pub steps: Vec<Step>,
    /// The server as it was before any of these changes.
    before: crate::model::Server,
    names: HashMap<String, u64>,
    labels: HashMap<u64, String>,
    next: u64,
    tool: String,
}

impl Draft<'_> {
    pub fn server_id(&self) -> u64 {
        self.access.server.id
    }

    /// Reserves a placeholder for something this plan will create.
    pub fn new_id(&mut self, name: Option<&String>, label: &str) -> Result<u64> {
        self.next += 1;
        if let Some(name) = name {
            let key = name.trim_start_matches('$').to_owned();
            let ok = !key.is_empty()
                && key.len() <= 40
                && key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
            if !ok {
                return deny("ref may only contain letters, digits, - and _.");
            }
            if self.names.insert(key, self.next).is_some() {
                return deny(format!("The ref \"{name}\" is used twice in this plan."));
            }
        }
        self.labels.insert(self.next, label.to_owned());
        Ok(self.next)
    }

    /// Accepts a Discord ID, or $name for something created earlier in the plan.
    pub fn resolve(&self, text: &str, what: &str) -> Result<u64> {
        if let Some(name) = text.trim().strip_prefix('$') {
            return match self.names.get(name) {
                Some(id) => Ok(*id),
                None => deny(format!(
                    "{what}: nothing earlier in this plan has the ref \"{name}\"."
                )),
            };
        }
        parse_id(text, what)
    }

    pub async fn channel(&self, text: &str) -> Result<Channel> {
        let id = self.resolve(text, "channel ID")?;
        if id < NEW_IDS {
            return match self.access.server.channel(id) {
                Some(channel) => Ok(channel.clone()),
                None => deny(format!("\"{text}\" is not a channel.")),
            };
        }
        self.app.channel(&self.access, id).await
    }

    pub fn role(&self, text: &str) -> Result<Role> {
        let id = self.resolve(text, "role ID")?;
        match self.access.server.role(id) {
            Some(role) => Ok(role.clone()),
            None => deny(format!("There is no role {text} in this server.")),
        }
    }

    /// Replaces <#$name> and <@&$name> in text with links to things this plan creates.
    pub fn link(&self, text: &str) -> String {
        let mut out = text.to_owned();
        for (name, new) in &self.names {
            out = out
                .replace(&format!("<#${name}>"), &format!("<#{}>", id(*new)))
                .replace(&format!("<@&${name}>"), &format!("<@&{}>", id(*new)));
        }
        out
    }

    pub fn is_new(id: u64) -> bool {
        id < NEW_IDS
    }

    pub fn push(&mut self, mut step: Step) {
        step.tool.clone_from(&self.tool);
        for text in step.details.iter_mut().chain([&mut step.summary]) {
            for (new, label) in &self.labels {
                let new = id(*new);
                // Links in text and quoted values show just the name.
                for shown in [
                    format!("<#{new}>"),
                    format!("<@&{new}>"),
                    serde_json::Value::from(new.as_str()).to_string(),
                    new,
                ] {
                    *text = text.replace(&shown, label);
                }
            }
            *text = text.chars().filter(|c| *c != '\u{1}').take(4500).collect();
        }
        self.steps.push(step);
    }
}

/// Turns changes into steps, checking each against Discord's current state.
async fn build<'a>(
    app: &'a App,
    caller: &Caller,
    server: u64,
    items: &[Item],
) -> Result<Draft<'a>> {
    let mut specs = Vec::new();
    for item in items {
        match tools::find(&item.tool) {
            Some(spec) if spec.need.is_write() => specs.push(spec),
            _ => {
                return deny(format!(
                    "\"{}\" is not a tool that changes something.",
                    item.tool
                ));
            }
        }
    }
    let Some(first) = specs.first() else {
        return deny("The plan is empty.");
    };
    let access = app.authorize(caller, server, first.need).await?;
    let mut draft = Draft {
        app,
        before: access.server.clone(),
        access,
        steps: Vec::new(),
        names: HashMap::new(),
        labels: HashMap::new(),
        next: 0,
        tool: String::new(),
    };
    for (n, (item, spec)) in items.iter().zip(specs).enumerate() {
        let result = async {
            draft.access.allows(spec.need)?;
            draft.tool.clone_from(&item.tool);
            let tools::Run::Write(compile) = spec.run else {
                return deny("This tool cannot be part of a plan.");
            };
            compile(&mut draft, Value::Object(item.arguments.clone())).await
        }
        .await;
        if let Err(error) = result {
            if items.len() > 1 {
                return deny(format!(
                    "Change {} ({}): {}",
                    n + 1,
                    item.tool,
                    explain(&error)
                ));
            }
            return Err(error);
        }
        if draft.steps.len() > MAX_STEPS {
            return deny(format!(
                "That is more than {MAX_STEPS} changes. Split it into several plans."
            ));
        }
    }
    // Deleting several messages one by one is the same as deleting them together.
    let deletes = |s: &Step| {
        s.tool == "delete_messages" && s.method == "DELETE" && !s.path.contains("/reactions")
    };
    if draft.steps.iter().filter(|s| deletes(s)).count() > 1 {
        for step in draft.steps.iter_mut().filter(|s| deletes(s)) {
            *step = std::mem::take(step).risk(tools::SEVERAL_LOST);
        }
    }
    if draft.steps.is_empty() {
        return deny("Nothing to change: everything is already as asked.");
    }
    // With nothing left to do, there is no plan to go on with.
    let skipped: Option<Vec<_>> = draft
        .steps
        .iter()
        .map(|s| Some(format!("{}: {}", s.summary, s.skip.as_ref()?)))
        .collect();
    if let Some(skipped) = skipped {
        return deny(format!("Nothing was changed. {}", skipped.join(" ")));
    }
    Ok(draft)
}

fn approval_url(app: &App, id: &str) -> String {
    format!("{}/approve/{id}", app.config.public_url)
}

/// Checks changes and stores them. With `run`, harmless ones start at once.
pub async fn submit(
    app: &SharedApp,
    caller: &Caller,
    server: u64,
    items: Vec<Item>,
    run: bool,
) -> Result<Value> {
    // Each entry can cost a request to Discord, even if it turns out to change nothing.
    let entries: usize = items
        .iter()
        .flat_map(|i| i.arguments.values())
        .filter_map(|v| v.as_array().map(Vec::len))
        .sum();
    if entries > MAX_ENTRIES {
        return deny(format!(
            "That is more than {MAX_ENTRIES} entries. Split it into several plans."
        ));
    }
    let stored = serde_json::to_string(&items)?;
    if stored.len() > MAX_SIZE {
        return deny("That is too large. Give pictures and sounds as https addresses instead.");
    }
    let draft = build(app, caller, server, &items).await?;
    let risky = draft.steps.len() > LARGE || draft.steps.iter().any(|s| s.risk.is_some());
    let row = PlanRow {
        id: secret(),
        connection: caller.connection,
        guild: server,
        user: caller.user_id,
        client_name: caller.client_name.clone(),
        status: if risky { "waiting" } else { "preview" }.into(),
        risky,
        items: stored,
        steps: serde_json::to_string(&draft.steps)?,
        results: "[]".into(),
        current: -1,
        step_at: 0,
        error: None,
        roles: "[]".into(),
        expires: now() + PLAN_TTL,
    };
    if !app.db.add_plan(&row)? {
        return deny("Too many plans. Apply the unfinished ones, or try again later.");
    }
    if run && !risky && app.db.claim_plan(&row.id, "preview", "running")? {
        return start(app, &row.id, Start::Checked(Box::new(draft.into()))).await;
    }
    let mut out = view(app, &row)?;
    if !run {
        out["changes"] = preview(&draft.steps);
    }
    Ok(out)
}

fn preview(steps: &[Step]) -> Value {
    steps
        .iter()
        .map(|s| {
            let mut out = json!({ "change": s.summary });
            if !s.details.is_empty() {
                out["details"] = json!(s.details);
            }
            if let Some(risk) = &s.risk {
                out["needs_approval_because"] = json!(risk);
            }
            if let Some(why) = &s.skip {
                out["will_be_skipped_because"] = json!(why);
            }
            out
        })
        .collect()
}

pub fn steps(row: &PlanRow) -> Vec<Step> {
    serde_json::from_str(&row.steps).unwrap_or_default()
}

pub fn is_open(row: &PlanRow) -> bool {
    matches!(row.status.as_str(), "preview" | "waiting") && row.expires > now()
}

fn not_done(step: &Step, why: &str) -> Value {
    json!({ "change": step.summary, "not_done": why })
}

/// The changes a plan went on without, and why.
pub fn left_out(row: &PlanRow) -> Vec<(String, String)> {
    let results: Vec<Value> = serde_json::from_str(&row.results).unwrap_or_default();
    results
        .iter()
        .filter_map(|r| Some((r["change"].as_str()?.into(), r["not_done"].as_str()?.into())))
        .collect()
}

/// What the AI gets to see about a plan.
fn view(app: &App, row: &PlanRow) -> Result<Value> {
    let results: Vec<Value> = serde_json::from_str(&row.results)?;
    let total = steps(row).len();
    let status = if matches!(row.status.as_str(), "preview" | "waiting") && !is_open(row) {
        "expired"
    } else {
        &row.status
    };
    let mut out = json!({ "plan_id": row.id, "status": status });
    match status {
        "preview" => out["next"] = json!("Call apply_changes with this plan_id to run it."),
        "waiting" => {
            out["status"] = json!("needs_approval");
            out["approval_url"] = json!(approval_url(app, &row.id));
            out["next"] = json!(
                "Give the user this link. They have to approve on that page with their own Discord account; it then runs by itself. Check it with get_job. You cannot approve it for them."
            );
        }
        "running" | "failed" | "done" => {
            let left_out = left_out(row).len();
            out["done"] = json!(format!("{} of {total}", results.len() - left_out));
            out["results"] = json!(results);
            if status == "running" {
                out["next"] = json!("Still running. Check it with get_job.");
            } else if left_out > 0 {
                out["next"] = json!(
                    "Some changes were left out. Tell the user which ones and why: see not_done in the results."
                );
            }
        }
        "expired" => out["next"] = json!("Preview the changes again."),
        _ => {}
    }
    if let Some(error) = &row.error {
        out["error"] = json!(error);
        out["next"] = json!(
            "The completed changes above stay in place. Read the server again before trying the rest."
        );
    }
    Ok(out)
}

fn own_plan(app: &App, caller: &Caller, id: &str) -> Result<PlanRow> {
    match app.db.plan(id.trim())? {
        Some(row) if row.user == caller.user_id && caller.guilds.contains(&row.guild) => Ok(row),
        _ => deny("There is no such plan."),
    }
}

pub fn job(app: &App, caller: &Caller, id: &str) -> Result<Value> {
    view(app, &own_plan(app, caller, id)?)
}

/// Runs a previewed plan, unless it still has to be approved.
pub async fn apply(app: &SharedApp, caller: &Caller, id: &str) -> Result<Value> {
    let row = own_plan(app, caller, id)?;
    if row.status != "preview" || !is_open(&row) {
        return view(app, &row);
    }
    launch(app, &row, "preview").await
}

/// Called from the approval page, after it has checked who is asking.
pub async fn approve(app: &SharedApp, row: &PlanRow) -> Result<Value> {
    launch(app, row, "waiting").await
}

async fn launch(app: &SharedApp, row: &PlanRow, from: &str) -> Result<Value> {
    if !app.db.claim_plan(&row.id, from, "running")? {
        return deny("This plan was already used or has expired.");
    }
    start(app, &row.id, Start::Stored).await
}

/// What the checks of a plan found, for use while it runs.
struct Checked {
    access: Access,
    before: crate::model::Server,
}

impl From<Draft<'_>> for Checked {
    fn from(draft: Draft<'_>) -> Self {
        Self {
            access: draft.access,
            before: draft.before,
        }
    }
}

enum Start {
    /// Built a moment ago, so there is no need to do it again.
    Checked(Box<Checked>),
    /// Previewed earlier.
    Stored,
    /// Interrupted by a restart.
    Resumed,
}

/// Runs in the background, so that a lost connection does not stop it half way.
async fn start(app: &SharedApp, id: &str, start: Start) -> Result<Value> {
    let task = app.tasks.spawn(run(app.clone(), id.to_owned(), start));
    let _ = tokio::time::timeout(WAIT, task).await;
    view(app, &app.db.plan(id)?.context("plan disappeared")?)
}

/// Continues plans that were interrupted by a restart.
pub fn resume_all(app: &SharedApp) -> Result<()> {
    for id in app.db.running_plans()? {
        tracing::info!("continuing an interrupted plan");
        app.tasks.spawn(run(app.clone(), id, Start::Resumed));
    }
    Ok(())
}

async fn run(app: SharedApp, id: String, start: Start) {
    let outcome = run_steps(&app, &id, start).await;
    let saved = match &outcome {
        Ok(true) => finish(&app, &id, "done", None),
        // Stopping for a restart: the plan stays "running" and continues afterwards.
        Ok(false) => Ok(()),
        Err(error) => {
            if error.downcast_ref::<crate::discord::Denied>().is_none() {
                tracing::warn!(error = log_text(error), "plan failed");
            }
            finish(&app, &id, "failed", Some(&explain(error)))
        }
    };
    if let Err(error) = saved {
        tracing::error!(%error, "could not save a plan");
    }
}

/// Keeps what happened, and drops the contents, which can be large.
fn finish(app: &App, id: &str, status: &str, error: Option<&str>) -> Result<()> {
    let row = app.db.plan(id)?.context("plan disappeared")?;
    let mut steps = steps(&row);
    for step in &mut steps {
        (step.body, step.file, step.interface) = (None, None, None);
        step.details.clear();
    }
    app.db
        .finish_plan(id, status, error, &serde_json::to_string(&steps)?)
}

/// Builds a stored plan again. It may only run if the result is what the user was shown.
async fn check_again(app: &App, row: &PlanRow) -> Result<Checked> {
    let Some(caller) = app.db.caller_by_connection(row.connection)? else {
        return deny("The AI app that made this plan is no longer connected.");
    };
    let items: Vec<Item> = serde_json::from_str(&row.items)?;
    let draft = build(app, &caller, row.guild, &items).await?;
    if draft.steps != steps(row) {
        return deny("The server changed since this plan was previewed. Preview it again.");
    }
    Ok(draft.into())
}

/// Asks Discord whether the user still has the access they had when the plan started.
async fn still_allowed(app: &App, row: &PlanRow, step: &Step) -> Result<Access> {
    let Some(caller) = app.db.caller_by_connection(row.connection)? else {
        return deny("The AI app was disconnected before the plan finished.");
    };
    let access = app.authorize(&caller, row.guild, need(step)).await?;
    let had: Vec<u64> = serde_json::from_str(&row.roles)?;
    if !access.user.owner
        && (access.user.muted || !had.iter().all(|r| access.user.roles.contains(r)))
    {
        return deny("Your roles changed before the plan finished, so it was stopped.");
    }
    Ok(access)
}

fn reason(row: &PlanRow, step: usize, note: Option<&str>) -> String {
    let client: String = row
        .client_name
        .chars()
        .filter(|c| !c.is_control())
        .take(60)
        .collect();
    let note = note.map(|n| format!("{n} | ")).unwrap_or_default();
    // The last part identifies the step, so that a restart can tell whether it happened.
    format!(
        "{note}AI change via {client} for user {} [{}-{step}]",
        row.user,
        &row.id[..12]
    )
}

/// True when all steps are done, false when interrupted by a shutdown.
async fn run_steps(app: &App, id: &str, start: Start) -> Result<bool> {
    let mut row = app.db.plan(id)?.context("plan disappeared")?;
    let lock = {
        let mut locks = app.plan_locks.lock().unwrap_or_else(|e| e.into_inner());
        locks.retain(|_, l| std::sync::Arc::strong_count(l) > 1);
        locks.entry(row.guild).or_default().clone()
    };
    // After waiting for another plan, the server may no longer be what was checked.
    let (_turn, waited) = match lock.clone().try_lock_owned() {
        Ok(turn) => (turn, false),
        Err(_) => (lock.lock_owned().await, true),
    };
    if app.stop.is_cancelled() {
        return Ok(false);
    }
    let steps = steps(&row);
    let mut results: Vec<Value> = serde_json::from_str(&row.results)?;
    let interrupted = (matches!(start, Start::Resumed) && row.current == results.len() as i64)
        .then_some(results.len());
    let mut created: HashMap<u64, u64> = results
        .iter()
        .filter_map(|r| Some((r["new"].as_u64()?, r["id"].as_str()?.parse().ok()?)))
        .collect();
    let mut access = if row.current < 0 {
        let small = matches!(start, Start::Checked(_));
        let checked = match start {
            Start::Checked(checked) if !waited => *checked,
            _ => check_again(app, &row).await?,
        };
        // One saved state per burst of small changes is enough, and keeps older ones longer.
        let recent = app
            .db
            .snapshots(row.guild)?
            .first()
            .is_some_and(|(_, at)| now() - at < 300);
        if !(small && recent) {
            let state = serde_json::to_string(&checked.before)?;
            app.db.add_snapshot(row.guild, id, &state)?;
        }
        row.roles = serde_json::to_string(&checked.access.user.roles)?;
        app.db.save_plan_roles(id, &row.roles)?;
        checked.access
    } else {
        match steps.get(results.len()) {
            Some(next) => still_allowed(app, &row, next).await?,
            None => return Ok(true),
        }
    };
    let mut checked_at = Instant::now();
    for (n, step) in steps.iter().enumerate().skip(results.len()) {
        if app.stop.is_cancelled() {
            return Ok(false);
        }
        if let Some(why) = &step.skip {
            results.push(not_done(step, why));
            app.db.save_results(id, &serde_json::to_string(&results)?)?;
            continue;
        }
        if checked_at.elapsed() > RECHECK {
            access = still_allowed(app, &row, step).await?;
            checked_at = Instant::now();
        }
        // Pausing, revoking and disconnecting take effect between two steps.
        app.recheck(&mut access, need(step))?;
        let caller = &access.caller;
        let reason = reason(&row, n, step.note.as_deref());
        let before = if interrupted == Some(n) {
            recover(app, &row, step, &reason).await?
        } else {
            None
        };
        let answer = match before {
            Some(answer) => Ok(answer),
            None => {
                app.db.start_step(id, n)?;
                execute(app, row.guild, step, &created, &reason).await
            }
        };
        let outcome = match &answer {
            Ok(_) => "ok".to_owned(),
            Err(error) => format!("failed: {}", explain(error)),
        };
        app.db
            .record(caller, row.guild, &step.tool, &step.summary, &outcome)?;
        let answer = match answer {
            Ok(answer) => answer,
            // Deleting something that is already gone is what we wanted.
            Err(error) if step.method == "DELETE" && status(&error) == Some(404) => Value::Null,
            Err(error) if step.optional && matches!(status(&error), Some(400 | 403 | 404)) => {
                results.push(not_done(step, &explain(&error)));
                app.db.save_results(id, &serde_json::to_string(&results)?)?;
                continue;
            }
            Err(error) => {
                return deny(format!(
                    "\"{}\" did not work: {}",
                    step.summary,
                    explain(&error)
                ));
            }
        };
        if let Some(change) = &step.interface {
            let mut change = change.clone();
            fill(&mut change, &created)?;
            crate::interfaces::store(app, row.guild, row.user, &change, &answer)?;
        }
        let mut result = json!({ "change": step.summary });
        for key in ["id", "code", "name", "failed_users"] {
            if let Some(value) = answer.get(key).filter(|v| v.is_string() || v.is_array()) {
                result[key] = value.clone();
            }
        }
        if let (Some(new), Some(real)) = (step.creates, answer["id"].as_str()) {
            created.insert(new, real.parse()?);
            result["new"] = json!(new);
        }
        results.push(result);
        app.db.save_results(id, &serde_json::to_string(&results)?)?;
    }
    Ok(true)
}

fn need(step: &Step) -> Need {
    tools::find(&step.tool).map_or(Need::Config, |s| s.need)
}

/// Finds out whether a step that was under way during a restart happened.
/// Returns its result if so, or None if it is safe to run it now.
async fn recover(app: &App, row: &PlanRow, step: &Step, reason: &str) -> Result<Option<Value>> {
    // Setting or deleting something twice has the same effect as once.
    if step.method != "POST" {
        return Ok(None);
    }
    // Discord recognises a repeated message by its nonce, but only for a few minutes.
    let nonce = step
        .body
        .as_ref()
        .is_some_and(|b| b["enforce_nonce"] == true);
    if nonce && now() - row.step_at < 120 {
        return Ok(None);
    }
    if let Some(kind) = step.audit {
        let path = format!(
            "guilds/{}/audit-logs?user_id={}&action_type={kind}&limit=50",
            row.guild, app.config.client_id
        );
        if let Ok(log) = app.rest.get(row.guild, path).await {
            let entry = log["audit_log_entries"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|e| e["reason"].as_str() == Some(reason));
            return Ok(entry.map(|e| json!({ "id": e["target_id"] })));
        }
    }
    deny(format!(
        "The service restarted during \"{}\", and it is unclear whether that happened. Check the server first.",
        step.summary
    ))
}

/// Fills in the IDs of things created earlier in the plan.
fn substitute(text: &str, created: &HashMap<u64, u64>) -> Result<String> {
    if !text.contains('\u{1}') {
        return Ok(text.to_owned());
    }
    let mut out = String::new();
    for (n, part) in text.split('\u{1}').enumerate() {
        if n % 2 == 0 {
            out.push_str(part);
        } else if let Some(seconds) = part.strip_prefix("now+") {
            out.push_str(&crate::time::format(now() + seconds.parse::<i64>()?));
        } else {
            let real = created.get(&part.parse()?).context("unknown placeholder")?;
            out.push_str(&real.to_string());
        }
    }
    Ok(out)
}

fn fill(value: &mut Value, created: &HashMap<u64, u64>) -> Result<()> {
    match value {
        Value::String(text) => *text = substitute(text, created)?,
        Value::Array(list) => list.iter_mut().try_for_each(|v| fill(v, created))?,
        Value::Object(map) => map.values_mut().try_for_each(|v| fill(v, created))?,
        _ => {}
    }
    Ok(())
}

async fn execute(
    app: &App,
    server: u64,
    step: &Step,
    created: &HashMap<u64, u64>,
    reason: &str,
) -> Result<Value> {
    let mut path = substitute(&step.path, created)?;
    let mut body = step.body.clone();
    if let Some(body) = &mut body {
        fill(body, created)?;
    }
    if let Some(body) = &mut body
        && body["enforce_nonce"] == true
    {
        // The end of the audit reason is unique for this step and the same after a restart.
        let unique = reason
            .rsplit('[')
            .next()
            .unwrap_or("")
            .trim_end_matches(']');
        body["nonce"] = json!(unique);
    }
    let mut upload = None;
    // Files are held in memory several times over, so only a few steps may do that at once.
    let _place = match &step.file {
        Some(_) => Some(app.files.acquire().await?),
        None => None,
    };
    if let Some((field, address)) = &step.file {
        let file = crate::files::load(app, address).await?;
        if field == "file" {
            upload = Some(Upload {
                field: "file",
                file_name: format!("file.{}", file.extension),
                bytes: file.bytes,
            });
        } else if let Some(Value::Object(body)) = &mut body {
            body.insert(field.clone(), json!(file.data_uri()));
        }
    }
    if let Some(webhook) = step.webhook {
        // The secret is used here and nowhere else: not stored, logged or returned.
        let hook = app.rest.get(server, format!("webhooks/{webhook}")).await?;
        let Some(token) = hook["token"].as_str() else {
            return deny("The bot can only post through webhooks that it created itself.");
        };
        path = path.replace("{token}", &encode(token));
    }
    let call = Call {
        server,
        method: method(&step.method),
        path,
        body: body.as_ref(),
        reason: Some(reason),
        upload: upload.as_ref(),
        bot: step.webhook.is_none(),
    };
    match step.voice {
        Some(channel) => {
            let channel = created.get(&channel).copied().unwrap_or(channel);
            crate::gateway::in_voice(app, server, channel, app.rest.call(call)).await
        }
        None => app.rest.call(call).await,
    }
}

/// "name: old -> new" lines for previews.
pub fn differences(before: &Value, after: &Value) -> Vec<String> {
    let show = |v: &Value| {
        let text = match v {
            Value::Null => "(none)".to_owned(),
            other => other.to_string(),
        };
        if text.chars().count() > 300 {
            format!("{}...", text.chars().take(300).collect::<String>())
        } else {
            text
        }
    };
    after
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, v)| before.get(k.as_str()) != Some(v))
        .map(|(k, v)| match before.get(k.as_str()) {
            Some(old) => format!("{k}: {} -> {}", show(old), show(v)),
            None => format!("{k}: {}", show(v)),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_are_filled_everywhere() {
        let created = HashMap::from([(1, 700_000_000_000)]);
        let mut body = json!({ "parent_id": id(1), "list": [format!("see <#{}>", id(1))], "n": 5 });
        fill(&mut body, &created).unwrap();
        assert_eq!(
            body,
            json!({ "parent_id": "700000000000", "list": ["see <#700000000000>"], "n": 5 })
        );
        assert!(substitute(&id(2), &created).is_err(), "unknown placeholder");
        assert!(substitute(&from_now(60), &created).unwrap().ends_with('Z'));
        assert_eq!(id(700_000_000_000), "700000000000");
    }
}
