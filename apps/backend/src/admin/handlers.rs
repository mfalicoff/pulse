//! The admin endpoints of `contracts/openapi.yaml` beyond creating invites and the job health: the users list, the
//! invites list and revoking one, and the planner's status. Emails, dates, job times, statuses and error codes only,
//! never anyone's health data.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use serde::Serialize;

use crate::accounts::{self, InviteRecord, Member, Revoked};
use crate::app::AppState;
use crate::auth::AdminUser;
use crate::db;
use crate::error::ApiError;
use crate::instant::rfc3339;
use crate::jobs::handlers::JobStatus;
use crate::jobs::repo;
use crate::request_id::RequestId;

#[derive(Debug, Serialize)]
pub struct ListedUser {
    pub id: String,
    pub email: String,
    pub is_admin: bool,
    pub created_at: String,
    pub jobs: Vec<JobStatus>,
}

#[derive(Debug, Serialize)]
pub struct AdminUserList {
    pub users: Vec<ListedUser>,
}

#[derive(Debug, Serialize)]
pub struct AdminInviteAccount {
    pub id: String,
    pub email: String,
}

#[derive(Debug, Serialize)]
pub struct AdminInvite {
    pub id: String,
    pub created_at: String,
    pub expires_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used_by: Option<AdminInviteAccount>,
}

impl From<InviteRecord> for AdminInvite {
    fn from(i: InviteRecord) -> Self {
        let used_by = match (i.used_by, i.used_by_email) {
            (Some(id), Some(email)) => Some(AdminInviteAccount { id, email }),
            _ => None,
        };
        AdminInvite {
            id: i.id,
            created_at: rfc3339(i.created_at),
            expires_at: rfc3339(i.expires_at),
            used_at: i.used_at.map(rfc3339),
            used_by,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct AdminInviteList {
    pub invites: Vec<AdminInvite>,
}

#[derive(Debug, Serialize)]
pub struct PlannerStatus {
    pub reachable: bool,
    pub checked_at: String,
}

fn db_error(id: &RequestId) -> impl FnOnce(sqlx::Error) -> ApiError + '_ {
    move |_| {
        tracing::error!("an admin query failed");
        ApiError::internal(id)
    }
}

/// `GET /api/v1/admin/users`: every account, oldest first, with its jobs (admin only).
pub async fn list_users(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    AdminUser(admin): AdminUser,
) -> Result<Json<AdminUserList>, ApiError> {
    let members = accounts::members(&state.db, &admin.scope).await.map_err(db_error(&id))?;
    let mut jobs: BTreeMap<String, Vec<JobStatus>> = BTreeMap::new();
    for s in repo::all_states(&state.db, db::now_ms()).await.map_err(db_error(&id))? {
        jobs.entry(s.user_id.clone()).or_default().push(s.into());
    }
    let users = members
        .into_iter()
        .map(|m: Member| ListedUser {
            jobs: jobs.remove(&m.id).unwrap_or_default(),
            is_admin: m.is_admin != 0,
            created_at: rfc3339(m.created_at),
            id: m.id,
            email: m.email,
        })
        .collect();
    Ok(Json(AdminUserList { users }))
}

/// `GET /api/v1/admin/invites`: the admin's invites, newest first, without their codes (admin only).
pub async fn list_invites(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    AdminUser(admin): AdminUser,
) -> Result<Json<AdminInviteList>, ApiError> {
    let invites = accounts::invites(&state.db, &admin.scope).await.map_err(db_error(&id))?;
    Ok(Json(AdminInviteList { invites: invites.into_iter().map(AdminInvite::from).collect() }))
}

/// `DELETE /api/v1/admin/invites/{id}`: revokes an invite that hasn't created an account (admin only).
pub async fn revoke_invite(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    AdminUser(admin): AdminUser,
    Path(invite_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    match accounts::revoke_invite(&state.db, &admin.scope, &invite_id).await.map_err(db_error(&id))? {
        Revoked::Revoked => {
            tracing::info!("invite revoked");
            Ok(StatusCode::NO_CONTENT)
        }
        Revoked::Used => Err(ApiError::new(
            StatusCode::CONFLICT,
            "invite_used",
            "This invite already created an account, so it can't be revoked.",
            &id,
        )),
        Revoked::NotFound => Err(ApiError::not_found(&id)),
    }
}

/// `GET /api/v1/admin/planner`: whether `pulse-planner` answers its `/healthz`, within `/readyz`'s timeout (admin
/// only). A failure is logged by kind only, as `/readyz` does.
pub async fn planner_status(State(state): State<AppState>, AdminUser(_admin): AdminUser) -> Json<PlannerStatus> {
    let timeout = state.ready_timeout;
    let reachable = tokio::time::timeout(timeout, state.planner.healthz(timeout)).await.unwrap_or(false);
    if !reachable {
        tracing::warn!("the planner didn't answer");
    }
    Json(PlannerStatus { reachable, checked_at: rfc3339(db::now_ms()) })
}
