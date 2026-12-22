//! The page where a person confirms risky changes, signed in with their own Discord account.

use crate::{
    db::{PlanRow, hash},
    discord::{App, Need, SharedApp, explain},
    oauth::{failed, session, sign_in},
    pages, panel, plan,
};
use anyhow::Result;
use axum::{
    Form,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
};
use serde::Deserialize;

/// Finds a plan, but only for the person it belongs to.
fn own_plan(app: &App, id: &str, user: u64) -> Result<Option<PlanRow>> {
    Ok(app.db.plan(id)?.filter(|p| p.user == user))
}

fn missing() -> Response {
    pages::message(
        StatusCode::NOT_FOUND,
        "No such request",
        "This request does not exist, or it belongs to another Discord account. Sign in to Discord with the account that you connected to your AI app, then open the link again.",
    )
}

pub async fn show(
    State(app): State<SharedApp>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    async {
        let Some(me) = session(&app, &headers)? else {
            // Only for real plans, so that strangers cannot fill the database with logins.
            return match app.db.plan(&id)? {
                Some(_) => sign_in(&app, &headers, "", format!("/approve/{id}")),
                None => Ok(missing()),
            };
        };
        let Some(row) = own_plan(&app, &id, me.user)? else {
            return Ok(missing());
        };
        let name = match app.db.caller_by_connection(row.connection)? {
            Some(caller) => match app.authorize(&caller, row.guild, Need::Read).await {
                Ok(access) => access.server.name.to_string(),
                Err(error) => {
                    return Ok(pages::message(
                        StatusCode::FORBIDDEN,
                        "Not available",
                        &explain(&error),
                    ));
                }
            },
            None => {
                return Ok(pages::message(
                    StatusCode::FORBIDDEN,
                    "Not available",
                    "The AI app that asked for this is no longer connected.",
                ));
            }
        };
        // Both names, because the app chose one and the user the other.
        let own = app.db.user_connections(me.user)?;
        let own = own.iter().find(|o| o.caller.connection == row.connection);
        let asked_by = match own.filter(|o| !o.label.is_empty()) {
            Some(own) => format!("{} ({})", own.label, row.client_name),
            None => row.client_name.clone(),
        };
        let (title, body) = pages::plan(&row, &plan::steps(&row), &asked_by, &name, &me.csrf);
        Ok(panel::review_page(&app, &me, title, &body))
    }
    .await
    .unwrap_or_else(failed)
}

#[derive(Deserialize)]
pub struct Decision {
    csrf: String,
    action: String,
}

pub async fn decide(
    State(app): State<SharedApp>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(form): Form<Decision>,
) -> Response {
    async {
        let user = session(&app, &headers)?
            .filter(|me| hash(&me.csrf) == hash(&form.csrf))
            .map(|me| me.user);
        let Some(user) = user else {
            return Ok(pages::message(
                StatusCode::FORBIDDEN,
                "Please open the link again",
                "Your sign-in has expired. Nothing was changed.",
            ));
        };
        let Some(row) = own_plan(&app, &id, user)? else {
            return Ok(missing());
        };
        if form.action == "approve" {
            if let Err(error) = plan::approve(&app, &row).await {
                return Ok(pages::message(
                    StatusCode::CONFLICT,
                    "Nothing was changed",
                    &explain(&error),
                ));
            }
        } else {
            app.db.claim_plan(&row.id, "waiting", "rejected")?;
        }
        Ok(Redirect::to(&format!("/approve/{id}")).into_response())
    }
    .await
    .unwrap_or_else(failed)
}
