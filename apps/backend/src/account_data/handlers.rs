//! `GET /api/v1/me/export` and `POST /api/v1/me/delete`: the signed-in user takes their data, and leaves.

use axum::body::Body;
use axum::extract::{Extension, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use super::{AccountDataError, export};
use crate::accounts;
use crate::app::AppState;
use crate::auth::handlers::MAX_PASSWORD_CHARS;
use crate::auth::{AuthUser, password};
use crate::db;
use crate::error::{ApiError, FieldError};
use crate::json::ApiJson;
use crate::request_id::RequestId;

#[derive(Debug, Deserialize)]
pub struct DeleteAccountRequest {
    pub password: String,
}

/// `GET /api/v1/me/export`: a zip of everything the account owns, `pulse-export.json` and the raw files.
pub async fn export(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
) -> Result<Response, ApiError> {
    let data = super::read(&state.db, &auth.scope).await.map_err(|err| failed(err, &id))?;
    let now = db::now_ms();
    let files_dir = state.files_dir.clone();
    let written =
        tokio::task::spawn_blocking(move || export::write_archive(&data, &files_dir, now)).await.map_err(|_| {
            tracing::error!("the export task stopped");
            ApiError::internal(&id)
        })?;
    let (file, size) = written.map_err(|err| failed(err, &id))?;
    tracing::info!("account exported");

    let stream = tokio_util::io::ReaderStream::new(tokio::fs::File::from_std(file));
    let disposition = format!("attachment; filename=\"{}\"", export::file_name(now));
    let mut response = Body::from_stream(stream).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/zip"));
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(size));
    if let Ok(value) = HeaderValue::from_str(&disposition) {
        headers.insert(header::CONTENT_DISPOSITION, value);
    }
    Ok(response)
}

/// `POST /api/v1/me/delete`: deletes the signed-in account, every row and file of it, once its password is confirmed.
pub async fn delete(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    ApiJson(req): ApiJson<DeleteAccountRequest>,
) -> Result<StatusCode, ApiError> {
    if req.password.is_empty() {
        return Err(ApiError::invalid_request(vec![FieldError::new("password", "Enter your password.")], &id));
    }
    if req.password.chars().count() > MAX_PASSWORD_CHARS {
        return Err(ApiError::invalid_request(vec![FieldError::new("password", "Use at most 256 characters.")], &id));
    }
    let user = accounts::user(&state.db, &auth.scope).await.map_err(|_| {
        tracing::error!("a database query failed");
        ApiError::internal(&id)
    })?;
    let user = user.ok_or_else(|| ApiError::unauthorized(&id))?;
    if !password::verify(req.password, Some(user.password_hash)).await {
        tracing::info!("account delete refused: wrong password");
        // Not 401: the session is fine, and the app must not take this for a signed-out device.
        return Err(ApiError::new(StatusCode::FORBIDDEN, "invalid_credentials", "The password is wrong.", &id));
    }

    super::delete_account(&state.db, &state.files_dir, &auth.scope).await.map_err(|err| failed(err, &id))?;
    tracing::info!(admin = auth.is_admin, "account deleted");
    Ok(StatusCode::NO_CONTENT)
}

fn failed(err: AccountDataError, id: &RequestId) -> ApiError {
    match err {
        AccountDataError::NotFound => ApiError::unauthorized(id),
        AccountDataError::AdminHasMembers => ApiError::new(
            StatusCode::CONFLICT,
            "admin_has_members",
            "The admin can't delete their account while other accounts are on this server.",
            id,
        ),
        other => {
            tracing::error!(error = %other, "an account export or delete failed");
            ApiError::internal(id)
        }
    }
}
