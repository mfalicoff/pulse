//! The job status endpoints of `contracts/openapi.yaml`: each user's own jobs, and the admin's job health across
//! users. Job times, statuses and error codes only, never anyone's health data.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Extension, State};
use serde::Serialize;

use super::repo::{self, JobState};
use crate::app::AppState;
use crate::auth::{AdminUser, AuthUser};
use crate::db;
use crate::error::ApiError;
use crate::instant::rfc3339;
use crate::request_id::RequestId;

#[derive(Debug, Serialize)]
pub struct JobStatus {
    pub kind: String,
    pub next_run_at: String,
    pub running: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_started_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_finished_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_success_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failing_since: Option<String>,
}

impl From<JobState> for JobStatus {
    fn from(s: JobState) -> Self {
        JobStatus {
            kind: s.kind,
            next_run_at: rfc3339(s.next_run_at),
            running: s.running_until.is_some(),
            last_started_at: s.last_started_at.map(rfc3339),
            last_finished_at: s.last_finished_at.map(rfc3339),
            last_status: s.last_status,
            last_error: s.last_error,
            last_success_at: s.last_success_at.map(rfc3339),
            failing_since: s.failing_since.map(rfc3339),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct JobList {
    pub jobs: Vec<JobStatus>,
}

/// One job across every user it is scheduled for.
#[derive(Debug, Serialize, Default)]
pub struct JobHealth {
    pub kind: String,
    pub users: u64,
    pub failing: u64,
    pub running: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_finished_at: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct UserJobs {
    pub user_id: String,
    pub jobs: Vec<JobStatus>,
}

#[derive(Debug, Serialize)]
pub struct AdminJobs {
    pub kinds: Vec<JobHealth>,
    pub users: Vec<UserJobs>,
}

fn db_error(id: &RequestId) -> impl FnOnce(sqlx::Error) -> ApiError + '_ {
    move |_| {
        tracing::error!("a job status query failed");
        ApiError::internal(id)
    }
}

/// `GET /api/v1/jobs`: the signed-in user's jobs, when each runs next and how its last run went.
pub async fn list_jobs(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
) -> Result<Json<JobList>, ApiError> {
    let states = repo::states(&state.db, &auth.scope, db::now_ms()).await.map_err(db_error(&id))?;
    Ok(Json(JobList { jobs: states.into_iter().map(JobStatus::from).collect() }))
}

/// `GET /api/v1/admin/jobs`: every job's health across users, and each user's jobs (admin only).
pub async fn admin_jobs(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    AdminUser(_admin): AdminUser,
) -> Result<Json<AdminJobs>, ApiError> {
    let states = repo::all_states(&state.db, db::now_ms()).await.map_err(db_error(&id))?;

    let mut kinds: BTreeMap<String, (JobHealth, Option<i64>)> = BTreeMap::new();
    let mut users: Vec<UserJobs> = Vec::new();
    for s in states {
        let (health, last) = kinds.entry(s.kind.clone()).or_default();
        health.users += 1;
        health.failing += u64::from(s.last_status.as_deref() == Some("failed"));
        health.running += u64::from(s.running_until.is_some());
        *last = (*last).max(s.last_finished_at);

        // The rows come ordered by user, so each user's jobs are together.
        match users.last_mut() {
            Some(u) if u.user_id == s.user_id => u.jobs.push(s.into()),
            _ => users.push(UserJobs { user_id: s.user_id.clone(), jobs: vec![s.into()] }),
        }
    }
    let kinds = kinds
        .into_iter()
        .map(|(kind, (health, last))| JobHealth { kind, last_finished_at: last.map(rfc3339), ..health })
        .collect();
    Ok(Json(AdminJobs { kinds, users }))
}
