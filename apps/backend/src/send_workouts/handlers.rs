//! `/api/v1/intervals` (`contracts/openapi.yaml`, tag `intervals`): sending planned workouts to the watch through
//! intervals.icu. The connection (the key's last 4 characters and the last daily send), saving or replacing the key,
//! disconnecting (which first removes the workouts sent for today on), and asking for a send now.
//!
//! The key is never returned or logged: only its last 4 characters are shown again ([`crate::user_secrets`]).

use std::time::Duration;

use axum::Json;
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};

use super::repo::{self, DbRows};
use super::{IntervalsIcu, Reqwest, Withdrawn};
use crate::app::AppState;
use crate::auth::AuthUser;
use crate::db;
use crate::error::{ApiError, FieldError};
use crate::instant::rfc3339;
use crate::jobs::repo as jobs;
use crate::json::ApiJson;
use crate::request_id::RequestId;
use crate::scope::UserScope;
use crate::secret_box::SecretKind;
use crate::user_secrets::{self, MAX_SECRET_CHARS, MIN_SECRET_CHARS, SecretError};

/// How long disconnecting waits for a run of the user's jobs (a send among them) to finish before removing what was
/// sent.
const WAIT_FOR_SEND: Duration = Duration::from_secs(60);
const WAIT_STEP: Duration = Duration::from_millis(500);

/// `IntervalsStatus`: the user's intervals.icu connection.
#[derive(Debug, Serialize)]
pub struct IntervalsStatus {
    pub connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<IntervalsKey>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_send: Option<LastSendJson>,
}

/// `IntervalsKey`: the saved key, as far as it is shown.
#[derive(Debug, Serialize)]
pub struct IntervalsKey {
    pub last4: String,
    pub saved_at: String,
}

/// `IntervalsLastSend`.
#[derive(Debug, Serialize)]
pub struct LastSendJson {
    pub at: String,
    pub workouts: i64,
    pub sent: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub first: String,
    pub last: String,
}

/// `IntervalsKeyRequest`.
#[derive(Debug, Deserialize)]
pub struct IntervalsKeyRequest {
    pub key: String,
}

/// `IntervalsDisconnected`: what disconnecting removed from intervals.icu.
#[derive(Debug, Serialize)]
pub struct IntervalsDisconnected {
    pub removed: i64,
    pub left: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

fn db_error(id: &RequestId) -> impl FnOnce(sqlx::Error) -> ApiError + '_ {
    move |_| {
        tracing::error!("an intervals.icu connection query failed");
        ApiError::internal(id)
    }
}

fn server_key_missing(id: &RequestId) -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "server_key_missing",
        "The server has no key to store secrets with. Ask the server's admin to set one up.",
        id,
    )
}

fn secret_error(id: &RequestId) -> impl FnOnce(SecretError) -> ApiError + '_ {
    move |err| match err {
        SecretError::NotConfigured => server_key_missing(id),
        SecretError::Invalid => {
            let message = format!(
                "An intervals.icu API key is {MIN_SECRET_CHARS} to {MAX_SECRET_CHARS} characters, with no spaces."
            );
            ApiError::invalid_request(vec![FieldError::new("key", &message)], id)
        }
        _ => {
            tracing::error!("an intervals.icu key could not be stored or read");
            ApiError::internal(id)
        }
    }
}

/// The user's connection as `GET /api/v1/intervals` shows it.
async fn status(state: &AppState, user: &UserScope, id: &RequestId) -> Result<IntervalsStatus, ApiError> {
    let saved = user_secrets::get(&state.db, user, SecretKind::IntervalsIcu).await.map_err(secret_error(id))?;
    let last = match &saved {
        Some(_) => repo::last_send(&state.db, user).await.map_err(db_error(id))?,
        None => None,
    };
    Ok(IntervalsStatus {
        connected: saved.is_some(),
        key: saved.map(|s| IntervalsKey { last4: s.last4, saved_at: rfc3339(s.updated_at) }),
        last_send: last.map(|l| LastSendJson {
            at: rfc3339(l.at.timestamp_millis()),
            workouts: l.workouts,
            sent: l.sent,
            error: l.error,
            first: l.first.format("%Y-%m-%d").to_string(),
            last: l.last.format("%Y-%m-%d").to_string(),
        }),
    })
}

/// `GET /api/v1/intervals`: the user's intervals.icu connection.
pub async fn get_intervals(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
) -> Result<Json<IntervalsStatus>, ApiError> {
    Ok(Json(status(&state, &auth.scope, &id).await?))
}

/// `PUT /api/v1/intervals/key`: saves the key (replacing any earlier one) and asks for a send now.
pub async fn put_intervals_key(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    ApiJson(request): ApiJson<IntervalsKeyRequest>,
) -> Result<Json<IntervalsStatus>, ApiError> {
    let user = &auth.scope;
    let key = user_secrets::validate(&request.key).map_err(secret_error(&id))?;
    let Some(server_key) = state.secret_key.as_ref() else { return Err(server_key_missing(&id)) };
    user_secrets::put(&state.db, Some(server_key), user, SecretKind::IntervalsIcu, key.expose())
        .await
        .map_err(secret_error(&id))?;
    jobs::request_run(&state.db, user, super::job::KIND, db::now_ms()).await.map_err(db_error(&id))?;
    tracing::info!("intervals.icu key saved");
    Ok(Json(status(&state, user, &id).await?))
}

/// `DELETE /api/v1/intervals/key`: disconnects intervals.icu. The workouts sent for today on are removed from its
/// calendar first (waiting for a send already running), since nothing would keep them up to date any more; then the
/// key and the last send are forgotten.
pub async fn delete_intervals_key(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
) -> Result<Json<IntervalsDisconnected>, ApiError> {
    let user = &auth.scope;
    let pool = &state.db;
    if user_secrets::get(pool, user, SecretKind::IntervalsIcu).await.map_err(secret_error(&id))?.is_none() {
        return Err(ApiError::not_found(&id));
    }

    // Hold the user's job lock, so a send doesn't add a workout while they are removed.
    let holder = uuid::Uuid::new_v4().to_string();
    let lease = i64::try_from(WAIT_FOR_SEND.as_millis()).unwrap_or(i64::MAX);
    let waited_from = std::time::Instant::now();
    let mut locked = false;
    while !locked {
        let now = db::now_ms();
        locked =
            jobs::try_lock(pool, user, &holder, super::job::KIND, now, now + lease).await.map_err(db_error(&id))?;
        if locked || waited_from.elapsed() >= WAIT_FOR_SEND {
            break;
        }
        tokio::time::sleep(WAIT_STEP).await;
    }

    let now = db::now_ms();
    let done = withdraw(&state, user, now).await;
    if locked && jobs::unlock(pool, user, &holder).await.is_err() {
        tracing::warn!("a user's job lock could not be released; it frees itself when its lease ends");
    }
    let done = done.map_err(|WithdrawFailed| {
        tracing::error!("an intervals.icu disconnect query failed");
        ApiError::internal(&id)
    })?;
    user_secrets::delete(pool, user, SecretKind::IntervalsIcu).await.map_err(secret_error(&id))?;
    repo::clear_last_send(pool, user).await.map_err(db_error(&id))?;
    tracing::info!(removed = done.removed, left = done.left, "intervals.icu key deleted");
    Ok(Json(IntervalsDisconnected { removed: done.removed, left: done.left, message: super::withdrawn_text(&done) }))
}

/// The database refused a query while removing what was sent.
struct WithdrawFailed;

impl From<sqlx::Error> for WithdrawFailed {
    fn from(_: sqlx::Error) -> Self {
        WithdrawFailed
    }
}

/// Removes the workouts sent for today on from the user's intervals.icu calendar ([`super::withdraw`]).
async fn withdraw(state: &AppState, user: &UserScope, now: i64) -> Result<Withdrawn, WithdrawFailed> {
    let pool = &state.db;
    let (_, today) = super::job::today(state, user, now).await.map_err(|_| WithdrawFailed)?;
    let before = repo::sent(pool, user).await?;
    let calendar = match user_secrets::reveal(pool, state.secret_key.as_ref(), user, SecretKind::IntervalsIcu).await {
        Ok(Some(key)) => {
            Ok(IntervalsIcu::new(&state.intervals_url, Reqwest::new(state.http.clone(), key.expose().to_owned())))
        }
        Ok(None) => Err("No intervals.icu key is saved.".to_owned()),
        Err(SecretError::NotConfigured) => {
            Err("The server has no key to read the saved intervals.icu key with.".to_owned())
        }
        Err(SecretError::Database(_)) => return Err(WithdrawFailed),
        Err(_) => Err("The saved intervals.icu key can't be read.".to_owned()),
    };
    let mut rows = DbRows { pool, user };
    super::withdraw(&mut rows, calendar, before, today).await.map_err(|_| WithdrawFailed)
}

/// `POST /api/v1/intervals/send`: asks for a send as soon as the scheduler has a free slot.
pub async fn request_intervals_send(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
) -> Result<StatusCode, ApiError> {
    let user = &auth.scope;
    if user_secrets::get(&state.db, user, SecretKind::IntervalsIcu).await.map_err(secret_error(&id))?.is_none() {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "intervals_not_connected",
            "Connect intervals.icu with its API key first.",
            &id,
        ));
    }
    jobs::request_run(&state.db, user, super::job::KIND, db::now_ms()).await.map_err(db_error(&id))?;
    Ok(StatusCode::ACCEPTED)
}
