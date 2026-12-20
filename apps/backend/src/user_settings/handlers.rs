//! `/api/v1/settings` (`contracts/openapi.yaml`, `UserSettings`): `GET` every section of the user's settings, and
//! `PUT /api/v1/settings/units` to save the units. Nothing of a setting's value is logged.

use axum::Json;
use axum::extract::{Extension, State};

use super::{Settings, SettingsError, Units};
use crate::app::AppState;
use crate::auth::AuthUser;
use crate::db;
use crate::error::ApiError;
use crate::json::ApiJson;
use crate::request_id::RequestId;

/// `GET /api/v1/settings`: every section, the defaults for what the user never saved.
pub async fn get_settings(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
) -> Result<Json<Settings>, ApiError> {
    let settings =
        super::settings(&state.db, &auth.scope).await.map_err(|e| failed(e, "reading settings failed", &id))?;
    Ok(Json(settings))
}

/// `PUT /api/v1/settings/units`: replaces the units, and only them, and asks for the week solve.
pub async fn put_units(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    ApiJson(units): ApiJson<Units>,
) -> Result<Json<Units>, ApiError> {
    let now = db::now_ms();
    super::set_units(&state.db, &auth.scope, &units, now)
        .await
        .map_err(|e| failed(e, "saving unit settings failed", &id))?;
    // The planned workouts' targets are written in the units: the weeks ahead are solved again.
    crate::plans::job::request(&state.db, &auth.scope, now).await;
    tracing::info!("unit settings saved");
    Ok(Json(units))
}

fn failed(e: SettingsError, what: &'static str, id: &RequestId) -> ApiError {
    let kind = match e {
        SettingsError::Database(_) => "database",
        SettingsError::Corrupt => "corrupt",
    };
    tracing::error!(kind, "{what}");
    ApiError::internal(id)
}
