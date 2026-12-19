//! `/api/v1/garmin` (`contracts/openapi.yaml`, tag `garmin`): the user's Garmin connection, as the Garmin key sheet
//! shows it (the key's last 4 characters, its expiry and the warning before it, the last sync and how far back the
//! history goes), saving or replacing the key, disconnecting, and asking for a sync now.
//!
//! The key is checked with Garmin before it is saved, and is never returned or logged: only its last 4 characters are
//! shown again ([`crate::user_secrets`]).

use axum::Json;
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};

use super::store;
use super::sync::{self, KeyExpiry};
use super::{GarminError, key_expires_at};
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

/// `GarminStatus`: the user's Garmin connection.
#[derive(Debug, Serialize)]
pub struct GarminStatus {
    pub connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<GarminKey>,
    /// When the latest sync finished.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_synced_at: Option<String>,
    /// The first date synced: how far back the history goes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history_from: Option<String>,
    /// The last date the latest sync reached.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub synced_through: Option<String>,
}

/// `GarminKey`: the saved key, as far as it is shown.
#[derive(Debug, Serialize)]
pub struct GarminKey {
    pub last4: String,
    pub saved_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub days_left: Option<i64>,
    pub expiry: &'static str,
}

/// `GarminKeyRequest`.
#[derive(Debug, Deserialize)]
pub struct GarminKeyRequest {
    pub key: String,
}

fn db_error(id: &RequestId) -> impl FnOnce(sqlx::Error) -> ApiError + '_ {
    move |_| {
        tracing::error!("a Garmin connection query failed");
        ApiError::internal(id)
    }
}

fn secret_error(id: &RequestId) -> impl FnOnce(SecretError) -> ApiError + '_ {
    move |err| match err {
        SecretError::NotConfigured => server_key_missing(id),
        SecretError::Invalid => invalid_key(id),
        _ => {
            tracing::error!("a Garmin key could not be stored or read");
            ApiError::internal(id)
        }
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

fn invalid_key(id: &RequestId) -> ApiError {
    let message = format!("A Personal API key is {MIN_SECRET_CHARS} to {MAX_SECRET_CHARS} characters, with no spaces.");
    ApiError::invalid_request(vec![FieldError::new("key", &message)], id)
}

/// The user's connection as `GET /api/v1/garmin` shows it, at `now`.
async fn status(state: &AppState, user: &UserScope, now: i64, id: &RequestId) -> Result<GarminStatus, ApiError> {
    let saved = user_secrets::get(&state.db, user, SecretKind::Garmin).await.map_err(secret_error(id))?;
    let progress = store::state(&state.db, user).await.map_err(db_error(id))?;
    let key = saved.map(|saved| {
        let expires_at = progress.key_expires_at;
        GarminKey {
            last4: saved.last4,
            saved_at: rfc3339(saved.updated_at),
            expires_at: expires_at.map(rfc3339),
            days_left: expires_at.map(|at| sync::days_left(at, now)),
            expiry: KeyExpiry::at(expires_at, now).as_str(),
        }
    });
    Ok(GarminStatus {
        connected: key.is_some(),
        key,
        last_synced_at: progress.last_synced_at.map(rfc3339),
        history_from: progress.history_from,
        synced_through: progress.synced_through,
    })
}

/// `GET /api/v1/garmin`: the user's Garmin connection.
pub async fn get_garmin(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
) -> Result<Json<GarminStatus>, ApiError> {
    Ok(Json(status(&state, &auth.scope, db::now_ms(), &id).await?))
}

/// `PUT /api/v1/garmin/key`: checks the key with Garmin, then saves it (replacing any earlier one) and asks for a sync
/// now.
pub async fn put_garmin_key(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    ApiJson(request): ApiJson<GarminKeyRequest>,
) -> Result<Json<GarminStatus>, ApiError> {
    let user = &auth.scope;
    let key = user_secrets::validate(&request.key).map_err(secret_error(&id))?;
    let Some(server_key) = state.secret_key.as_ref() else { return Err(server_key_missing(&id)) };
    let now = db::now_ms();
    let expires_at = key_expires_at(&key);
    if KeyExpiry::at(expires_at, now) == KeyExpiry::Expired {
        return Err(garmin_refused(GarminError::KeyExpired, &id));
    }
    state.garmin.connect(&key).await.map_err(|err| garmin_refused(err, &id))?;

    // The replaced key's bearer token is forgotten; an unreadable old key has no token worth forgetting.
    if let Ok(Some(old)) = user_secrets::reveal(&state.db, Some(server_key), user, SecretKind::Garmin).await
        && old != key
    {
        state.garmin.forget(&old);
    }
    user_secrets::put(&state.db, Some(server_key), user, SecretKind::Garmin, key.expose())
        .await
        .map_err(secret_error(&id))?;
    store::set_key_expiry(&state.db, user, expires_at, now).await.map_err(db_error(&id))?;
    jobs::request_run(&state.db, user, sync::KIND, now).await.map_err(db_error(&id))?;
    tracing::info!("Garmin key saved");
    Ok(Json(status(&state, user, now, &id).await?))
}

/// What Garmin's answer to a key check means for the app.
fn garmin_refused(err: GarminError, id: &RequestId) -> ApiError {
    match err {
        GarminError::KeyExpired => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "garmin_key_expired",
            "This key has expired. Make a new one in Garmin's developer portal.",
            id,
        ),
        GarminError::KeyRejected { .. } => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "garmin_key_rejected",
            "Garmin didn't accept this key. Check it was copied whole, then try again.",
            id,
        ),
        GarminError::RateLimited
        | GarminError::Unavailable { .. }
        | GarminError::Refused { .. }
        | GarminError::Unreachable
        | GarminError::Unexpected => ApiError::new(
            StatusCode::BAD_GATEWAY,
            "garmin_unavailable",
            "Garmin couldn't check the key right now. Try again in a few minutes.",
            id,
        ),
    }
}

/// `DELETE /api/v1/garmin/key`: disconnects Garmin. The key is deleted; the activities and days already synced stay.
pub async fn delete_garmin_key(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
) -> Result<StatusCode, ApiError> {
    let user = &auth.scope;
    if let Ok(Some(old)) = user_secrets::reveal(&state.db, state.secret_key.as_ref(), user, SecretKind::Garmin).await {
        state.garmin.forget(&old);
    }
    let deleted = user_secrets::delete(&state.db, user, SecretKind::Garmin).await.map_err(secret_error(&id))?;
    if !deleted {
        return Err(ApiError::not_found(&id));
    }
    store::set_key_expiry(&state.db, user, None, db::now_ms()).await.map_err(db_error(&id))?;
    tracing::info!("Garmin key deleted");
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/v1/garmin/sync`: asks for a sync as soon as the scheduler has a free slot (the app calls it when opened).
pub async fn request_garmin_sync(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
) -> Result<StatusCode, ApiError> {
    let user = &auth.scope;
    if user_secrets::get(&state.db, user, SecretKind::Garmin).await.map_err(secret_error(&id))?.is_none() {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "garmin_not_connected",
            "Connect Garmin with a Personal API key first.",
            &id,
        ));
    }
    jobs::request_run(&state.db, user, sync::KIND, db::now_ms()).await.map_err(db_error(&id))?;
    Ok(StatusCode::ACCEPTED)
}
