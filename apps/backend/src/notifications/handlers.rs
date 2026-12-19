//! `/api/v1/notifications` and `/api/v1/notification-settings` (`contracts/openapi.yaml`, `Notification`).
//!
//! - `GET /api/v1/notifications/pending?utc_offset_min=` is what the phone's background task asks after each upload:
//!   what this device hasn't shown, or nothing with `quiet_until` during the quiet hours.
//! - `POST /api/v1/notifications/delivered` records what the device showed; `POST /api/v1/notifications/{id}/opened`
//!   that the user opened one.
//! - `GET /api/v1/notifications` is the inbox, newest first.
//! - `GET` and `PUT /api/v1/notification-settings`: each type on or off, the check-in reminder's time, quiet hours.
//!
//! Nothing of a notification's text is logged.

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Extension, Path, Query, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};

use super::{Kind, Notification, NotificationError, Settings, TimeOfDay};
use crate::app::AppState;
use crate::auth::AuthUser;
use crate::check_ins::handlers::MAX_UTC_OFFSET_MIN;
use crate::db;
use crate::error::{ApiError, FieldError};
use crate::instant;
use crate::json::ApiJson;
use crate::request_id::RequestId;

/// The inbox's page size unless the request asks for another.
pub const DEFAULT_PAGE: i64 = 50;

/// A notification, as the API writes it.
#[derive(Debug, Serialize)]
pub struct NotificationBody {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opened_at: Option<String>,
}

impl From<Notification> for NotificationBody {
    fn from(n: Notification) -> Self {
        NotificationBody {
            id: n.id,
            kind: n.kind,
            title: n.title,
            body: n.body,
            target: n.target,
            created_at: instant::rfc3339(n.created_at),
            opened_at: n.opened_at.map(instant::rfc3339),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct PendingBody {
    pub notifications: Vec<NotificationBody>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quiet_until: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct InboxBody {
    pub notifications: Vec<NotificationBody>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_before: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PendingParams {
    #[serde(default)]
    pub utc_offset_min: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct InboxParams {
    #[serde(default)]
    pub before: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct DeliveredRequest {
    pub ids: Vec<String>,
}

/// The settings as the API reads and writes them.
#[derive(Debug, Serialize, Deserialize)]
pub struct SettingsBody {
    pub which_routine: bool,
    pub morning_recovery: bool,
    pub check_in_reminder: bool,
    pub check_in_time: String,
    pub garmin: bool,
    pub quiet_hours: bool,
    pub quiet_from: String,
    pub quiet_to: String,
}

impl From<Settings> for SettingsBody {
    fn from(s: Settings) -> Self {
        SettingsBody {
            which_routine: s.which_routine,
            morning_recovery: s.morning_recovery,
            check_in_reminder: s.check_in_reminder,
            check_in_time: s.check_in_time.to_string(),
            garmin: s.garmin,
            quiet_hours: s.quiet_hours,
            quiet_from: s.quiet_from.to_string(),
            quiet_to: s.quiet_to.to_string(),
        }
    }
}

/// The most ids one delivered request takes.
const MAX_DELIVERED: usize = 100;

/// `GET /api/v1/notifications/pending`: what this device hasn't shown yet, oldest first.
pub async fn pending(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    params: Result<Query<PendingParams>, QueryRejection>,
) -> Result<Json<PendingBody>, ApiError> {
    let offset_field = || FieldError::new("utc_offset_min", "Use -840 to 840 minutes.");
    let Ok(Query(params)) = params else {
        return Err(ApiError::invalid_request(vec![offset_field()], &id));
    };
    let offset = params.utc_offset_min.unwrap_or(0);
    if offset.abs() > MAX_UTC_OFFSET_MIN {
        return Err(ApiError::invalid_request(vec![offset_field()], &id));
    }
    let now = db::now_ms();
    let settings = super::settings(&state.db, &auth.scope)
        .await
        .map_err(|e| failed(e, "reading notification settings failed", &id))?;
    if let Some(until) = super::quiet_until(&settings, now, offset) {
        return Ok(Json(PendingBody { notifications: Vec::new(), quiet_until: Some(instant::rfc3339(until)) }));
    }
    let pending = super::pending(&state.db, &auth.scope, &auth.device_id, now)
        .await
        .map_err(|e| failed(e, "listing pending notifications failed", &id))?;
    Ok(Json(PendingBody {
        notifications: pending.into_iter().map(NotificationBody::from).collect(),
        quiet_until: None,
    }))
}

/// `POST /api/v1/notifications/delivered`: this device showed these notifications.
pub async fn delivered(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    ApiJson(req): ApiJson<DeliveredRequest>,
) -> Result<StatusCode, ApiError> {
    if req.ids.len() > MAX_DELIVERED {
        return Err(ApiError::invalid_request(vec![FieldError::new("ids", "Send at most 100 ids at a time.")], &id));
    }
    super::delivered(&state.db, &auth.scope, &auth.device_id, &req.ids, db::now_ms())
        .await
        .map_err(|e| failed(e, "recording delivered notifications failed", &id))?;
    tracing::info!(count = req.ids.len(), "notifications delivered");
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/v1/notifications/{id}/opened`: the user opened the notification.
pub async fn opened(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(notification): Path<String>,
) -> Result<Json<NotificationBody>, ApiError> {
    let opened = super::opened(&state.db, &auth.scope, &notification, db::now_ms())
        .await
        .map_err(|e| failed(e, "marking a notification opened failed", &id))?
        .ok_or_else(|| ApiError::not_found(&id))?;
    Ok(Json(opened.into()))
}

/// `GET /api/v1/notifications`: the inbox, newest first.
pub async fn inbox(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    params: Result<Query<InboxParams>, QueryRejection>,
) -> Result<Json<InboxBody>, ApiError> {
    let limit_field = || FieldError::new("limit", "Use 1 to 100.");
    let Ok(Query(params)) = params else {
        return Err(ApiError::invalid_request(vec![limit_field()], &id));
    };
    let limit = params.limit.unwrap_or(DEFAULT_PAGE);
    if !(1..=super::MAX_PAGE).contains(&limit) {
        return Err(ApiError::invalid_request(vec![limit_field()], &id));
    }
    // One more than the page, to know whether another page follows.
    let page = super::inbox(&state.db, &auth.scope, params.before.as_deref(), limit + 1)
        .await
        .map_err(|e| failed(e, "listing notifications failed", &id))?
        .ok_or_else(|| {
            ApiError::invalid_request(vec![FieldError::new("before", "Use the id of one of your notifications.")], &id)
        })?;
    let mut notifications: Vec<NotificationBody> = page.into_iter().map(NotificationBody::from).collect();
    let next_before = if notifications.len() as i64 > limit {
        notifications.truncate(limit as usize);
        notifications.last().map(|n| n.id.clone())
    } else {
        None
    };
    Ok(Json(InboxBody { notifications, next_before }))
}

/// `GET /api/v1/notification-settings`.
pub async fn get_settings(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
) -> Result<Json<SettingsBody>, ApiError> {
    let settings = super::settings(&state.db, &auth.scope)
        .await
        .map_err(|e| failed(e, "reading notification settings failed", &id))?;
    Ok(Json(settings.into()))
}

/// `PUT /api/v1/notification-settings`: replaces the settings.
pub async fn put_settings(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    ApiJson(req): ApiJson<SettingsBody>,
) -> Result<Json<SettingsBody>, ApiError> {
    let settings = check(&req).map_err(|fields| ApiError::invalid_request(fields, &id))?;
    super::set_settings(&state.db, &auth.scope, &settings, db::now_ms())
        .await
        .map_err(|e| failed(e, "saving notification settings failed", &id))?;
    tracing::info!("notification settings saved");
    Ok(Json(settings.into()))
}

/// The settings, checked, or every refused field.
fn check(req: &SettingsBody) -> Result<Settings, Vec<FieldError>> {
    let mut fields = Vec::new();
    let mut time = |name: &str, value: &str| {
        TimeOfDay::parse(value).or_else(|| {
            fields.push(FieldError::new(name, "Use a time of day as HH:MM, 00:00 to 23:59."));
            None
        })
    };
    let (check_in_time, quiet_from, quiet_to) = (
        time("check_in_time", &req.check_in_time),
        time("quiet_from", &req.quiet_from),
        time("quiet_to", &req.quiet_to),
    );
    match (check_in_time, quiet_from, quiet_to) {
        (Some(check_in_time), Some(quiet_from), Some(quiet_to)) => Ok(Settings {
            which_routine: req.which_routine,
            morning_recovery: req.morning_recovery,
            check_in_reminder: req.check_in_reminder,
            check_in_time,
            garmin: req.garmin,
            quiet_hours: req.quiet_hours,
            quiet_from,
            quiet_to,
        }),
        _ => Err(fields),
    }
}

fn failed(e: NotificationError, what: &'static str, id: &RequestId) -> ApiError {
    let kind = match e {
        NotificationError::Database(_) => "database",
        NotificationError::Corrupt => "corrupt",
    };
    tracing::error!(kind, "{what}");
    ApiError::internal(id)
}
