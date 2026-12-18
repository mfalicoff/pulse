//! `/healthz` (the process is up) and `/readyz` (the database answers and `pulse-planner` is reachable). Neither needs
//! authentication, and neither says more than which dependency failed.

use std::time::Duration;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use serde::Serialize;

use crate::app::AppState;

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Health {
    pub status: &'static str,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Ok,
    Failing,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Checks {
    pub database: CheckStatus,
    pub planner: CheckStatus,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Readiness {
    pub status: &'static str,
    pub checks: Checks,
}

pub async fn healthz() -> Json<Health> {
    Json(Health { status: "ok" })
}

pub async fn readyz(State(state): State<AppState>) -> (StatusCode, Json<Readiness>) {
    let timeout = state.ready_timeout;
    let (database, planner) = tokio::join!(
        check("database", timeout, database_answers(&state)),
        check("planner", timeout, planner_answers(&state)),
    );
    let ready = database == CheckStatus::Ok && planner == CheckStatus::Ok;
    let status = if ready { StatusCode::OK } else { StatusCode::SERVICE_UNAVAILABLE };
    let body = Readiness { status: if ready { "ready" } else { "not_ready" }, checks: Checks { database, planner } };
    (status, Json(body))
}

/// Runs one check within `timeout`. A failure is logged by name and kind only: an error's text can carry a
/// connection string.
async fn check(name: &'static str, timeout: Duration, fut: impl Future<Output = bool>) -> CheckStatus {
    match tokio::time::timeout(timeout, fut).await {
        Ok(true) => CheckStatus::Ok,
        Ok(false) => {
            tracing::warn!(check = name, reason = "error", "readiness check failed");
            CheckStatus::Failing
        }
        Err(_) => {
            tracing::warn!(check = name, reason = "timeout", "readiness check failed");
            CheckStatus::Failing
        }
    }
}

async fn database_answers(state: &AppState) -> bool {
    sqlx::query("SELECT 1").execute(&state.db).await.is_ok()
}

async fn planner_answers(state: &AppState) -> bool {
    let url = format!("{}/healthz", state.planner_url);
    match state.http.get(url).send().await {
        Ok(res) => res.status().is_success(),
        Err(_) => false,
    }
}
