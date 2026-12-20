//! `/api/v1/imports/macrofactor`: importing MacroFactor's `.xlsx` export or a workout CSV, and the last import
//! (`contracts/openapi.yaml`, `MacroFactorImport`).
//!
//! The file comes base64-encoded in a JSON body, with the time zone the user is in (an IANA name): it places each
//! workout's local noon and decides which days are after today. A file the import can't read answers
//! `422 import_rejected` with the reason's own code in `fields` and the message written for the user. Nothing of the
//! file is logged: only which source it was and how much it stored.

use axum::Json;
use axum::extract::{Extension, Request, State};
use axum::http::StatusCode;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

use super::{ImportRejected, LastImport, Zone};
use crate::app::AppState;
use crate::auth::AuthUser;
use crate::db;
use crate::error::{ApiError, FieldError};
use crate::instant;
use crate::request_id::RequestId;

/// The largest request body: the largest file in base64, and room for the rest.
pub const MAX_BODY_BYTES: usize = super::MAX_UPLOAD_BYTES / 3 * 4 + 64 * 1024;

#[derive(Debug, Deserialize)]
pub struct ImportRequest {
    pub time_zone: String,
    pub file_base64: String,
}

/// An import, as the API writes it.
#[derive(Debug, Serialize)]
pub struct ImportBody {
    pub source: String,
    pub imported_at: String,
    pub time_zone: String,
    pub first: String,
    pub last: String,
    pub workouts: i64,
    pub days: i64,
    pub skipped: i64,
    pub summary: String,
}

impl From<LastImport> for ImportBody {
    fn from(last: LastImport) -> Self {
        ImportBody {
            summary: last.summary(),
            source: last.source,
            imported_at: instant::rfc3339(last.imported_at),
            time_zone: last.time_zone,
            first: last.first_date,
            last: last.last_date,
            workouts: last.workouts,
            days: last.days,
            skipped: last.skipped,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct LastImportBody {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_import: Option<ImportBody>,
}

fn rejected(reason: ImportRejected, id: &RequestId) -> ApiError {
    let mut err = ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "import_rejected", reason.to_string(), id);
    err.body.fields = vec![FieldError::new("file_base64", reason.code())];
    err
}

/// `POST /api/v1/imports/macrofactor`: imports the file, replacing what earlier imports from the same source stored
/// for the days it covers.
pub async fn import(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    request: Request,
) -> Result<Json<ImportBody>, ApiError> {
    let body = axum::body::to_bytes(request.into_body(), MAX_BODY_BYTES).await.map_err(|_| {
        ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "file_too_large", "The file is larger than 50 MB.", &id)
    })?;
    let req: ImportRequest = serde_json::from_slice(&body).map_err(|_| {
        ApiError::new(StatusCode::BAD_REQUEST, "invalid_request", "The body isn't the JSON this request takes.", &id)
    })?;
    drop(body);
    let mut fields = Vec::new();
    let zone = Zone::get(&req.time_zone);
    if zone.is_none() {
        fields.push(FieldError::new("time_zone", "must be an IANA time zone, such as Europe/Paris"));
    }
    let file = STANDARD.decode(req.file_base64.as_bytes()).ok();
    if file.is_none() {
        fields.push(FieldError::new("file_base64", "must be standard base64"));
    }
    let (Some(zone), Some(file)) = (zone, file) else { return Err(ApiError::invalid_request(fields, &id)) };
    if file.len() > super::MAX_UPLOAD_BYTES {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "file_too_large",
            "The file is larger than 50 MB.",
            &id,
        ));
    }

    // Reading a workbook is CPU work: off the async threads.
    let export = tokio::task::spawn_blocking(move || super::read_file(&file))
        .await
        .map_err(|_| {
            tracing::error!("reading an import panicked");
            ApiError::internal(&id)
        })?
        .map_err(|reason| {
            tracing::info!(reason = reason.code(), "import rejected");
            rejected(reason, &id)
        })?;
    let now = db::now_ms();
    let today = zone.local(chrono::DateTime::from_timestamp_millis(now).unwrap_or_default()).date();
    let last = super::save(&state.db, &auth.scope, &export, &zone, now, Some(today)).await.map_err(|_| {
        tracing::error!("storing an import failed");
        ApiError::internal(&id)
    })?;
    tracing::info!(
        source = last.source.as_str(),
        workouts = last.workouts,
        days = last.days,
        skipped = last.skipped,
        "import stored"
    );
    // The workouts it brought may change the plan: the adaptation rules run next.
    if last.workouts > 0 {
        crate::plans::adapt::request(&state.db, &auth.scope, now).await;
    }
    Ok(Json(last.into()))
}

/// `GET /api/v1/imports/macrofactor`: the user's last import, absent before the first.
pub async fn last_import(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
) -> Result<Json<LastImportBody>, ApiError> {
    let last = super::last_import(&state.db, &auth.scope).await.map_err(|_| {
        tracing::error!("reading the last import failed");
        ApiError::internal(&id)
    })?;
    Ok(Json(LastImportBody { last_import: last.map(Into::into) }))
}
