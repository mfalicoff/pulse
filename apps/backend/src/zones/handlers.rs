//! `/api/v1/zones`, `/api/v1/zone-suggestions` and `/api/v1/zone-preferences` (`contracts/openapi.yaml`, `Zones`).
//!
//! `GET /api/v1/zones` gives every kind's zones in effect on a date (the latest without one), the pending threshold
//! suggestions and the preferences. `PUT /api/v1/zones/{kind}` saves a kind's set-up from a date, as a new version, so
//! the zones of earlier days stay as they were. A suggestion is accepted (a new version with its threshold) or
//! dismissed; nothing changes the zones without the user. Messages name the field, never its value, and nothing of
//! the zones is logged.

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Extension, Path, Query, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::estimates::{self, Estimates, EstimatesError};
use super::repo::{self, Suggestion, Version, ZonesError};
use super::{
    Derived, Method, Missing, NumberedZone, Setup, ThresholdName, ThresholdSource, Thresholds, Unit, ZoneKind,
};
use crate::app::AppState;
use crate::auth::AuthUser;
use crate::db;
use crate::error::{ApiError, FieldError};
use crate::instant;
use crate::json::ApiJson;
use crate::request_id::RequestId;

/// The largest UTC offset, in minutes (UTC+14): a date is refused only once it hasn't started anywhere.
const MAX_UTC_OFFSET_MIN: i64 = 14 * 60;

/// One kind's zones, as the API writes them.
#[derive(Debug, Serialize)]
pub struct KindZones {
    pub kind: ZoneKind,
    pub unit: Unit,
    pub method: Method,
    /// The date the version in effect starts on; absent when the user never set this kind up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effective_from: Option<String>,
    pub thresholds: Thresholds,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounds: Option<Vec<i64>>,
    /// The zones, easiest first; absent when something is missing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zones: Option<Vec<NumberedZone>>,
    /// What the set-up lacks to give zones: threshold names, or `bounds`.
    pub missing: Vec<&'static str>,
}

impl KindZones {
    fn new(kind: ZoneKind, version: Option<Version>) -> KindZones {
        let (effective_from, setup) = match version {
            Some(v) => (Some(v.effective_from), v.setup),
            None => (None, Setup::new(kind)),
        };
        let (zones, missing) = match super::compute(kind, &setup) {
            Ok(zones) => (Some(zones), Vec::new()),
            Err(missing) => (None, missing.into_iter().map(Missing::as_str).collect()),
        };
        KindZones {
            kind,
            unit: kind.unit(),
            method: setup.method,
            effective_from,
            thresholds: setup.thresholds,
            bounds: setup.bounds,
            zones,
            missing,
        }
    }
}

/// A pending suggestion, as the API writes it.
#[derive(Debug, Serialize)]
pub struct SuggestionBody {
    pub id: String,
    pub kind: ZoneKind,
    pub threshold: ThresholdName,
    pub value: i64,
    /// The kind's value now, when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<i64>,
    pub source: ThresholdSource,
    pub detected_on: String,
    pub basis: Value,
    /// How Pulse worked it out, for a max or resting HR from the user's own data.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub derived: Option<Derived>,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
pub struct ZonesBody {
    /// The date asked for; absent when the latest zones were asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    pub kinds: Vec<KindZones>,
    pub suggestions: Vec<SuggestionBody>,
    pub update_from_garmin: bool,
    /// The body weight, W/kg and critical speed on the date, or what they lack.
    pub estimates: Estimates,
}

#[derive(Debug, Deserialize)]
pub struct ZonesParams {
    #[serde(default)]
    pub date: Option<String>,
}

/// A kind's set-up, as the app sends it.
#[derive(Debug, Deserialize)]
pub struct SetupRequest {
    pub effective_from: String,
    pub method: String,
    #[serde(default)]
    pub thresholds: Thresholds,
    #[serde(default)]
    pub bounds: Option<Vec<i64>>,
}

#[derive(Debug, Deserialize)]
pub struct AcceptRequest {
    pub effective_from: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Preferences {
    pub update_from_garmin: bool,
}

/// `GET /api/v1/zones?date=`: every kind's zones in effect on `date` (the latest without it), the pending suggestions
/// and the preferences.
pub async fn get_zones(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    params: Result<Query<ZonesParams>, QueryRejection>,
) -> Result<Json<ZonesBody>, ApiError> {
    let date = match params {
        Ok(Query(ZonesParams { date })) if date.as_deref().is_none_or(super::is_date) => date,
        _ => {
            let field = FieldError::new("date", "Use a date from 2000-01-01, as YYYY-MM-DD.");
            return Err(ApiError::invalid_request(vec![field], &id));
        }
    };
    let failed = |e| failed(e, "reading zones failed", &id);
    let mut versions = repo::in_effect(&state.db, &auth.scope, date.as_deref()).await.map_err(failed)?;
    let latest = repo::in_effect(&state.db, &auth.scope, None).await.map_err(failed)?;
    let pending = repo::pending(&state.db, &auth.scope).await.map_err(failed)?;
    let update_from_garmin = repo::update_from_garmin(&state.db, &auth.scope).await.map_err(failed)?;
    // The latest zones read up to the latest date that has started anywhere.
    let on = date.clone().unwrap_or_else(|| instant::local_date(db::now_ms(), MAX_UTC_OFFSET_MIN));
    let on = chrono::NaiveDate::parse_from_str(&on, "%Y-%m-%d").map_err(|_| ApiError::internal(&id))?;
    let ftp_w = versions.get(&ZoneKind::Power).and_then(|v| v.setup.thresholds.ftp_w.as_ref()).map(|t| t.value);
    let estimates = estimates::load(&state.db, &auth.scope, on, ftp_w).await.map_err(|e| {
        let kind = match e {
            EstimatesError::Database(_) => "database",
            EstimatesError::Samples(_) => "samples",
            EstimatesError::Files(_) => "files",
        };
        tracing::error!(kind, "reading zone estimates failed");
        ApiError::internal(&id)
    })?;
    let kinds = ZoneKind::ALL.into_iter().map(|kind| KindZones::new(kind, versions.remove(&kind))).collect();
    let suggestions = pending.into_iter().map(|s| suggestion_body(s, &latest)).collect();
    Ok(Json(ZonesBody { date, kinds, suggestions, update_from_garmin, estimates }))
}

fn suggestion_body(s: Suggestion, latest: &std::collections::BTreeMap<ZoneKind, Version>) -> SuggestionBody {
    let current = latest.get(&s.kind).and_then(|v| v.setup.thresholds.get(s.threshold)).map(|t| t.value);
    SuggestionBody {
        basis: repo::basis_json(&s.basis),
        id: s.id,
        kind: s.kind,
        threshold: s.threshold,
        value: s.value,
        current,
        source: s.source,
        detected_on: s.detected_on,
        derived: s.derived,
        created_at: instant::rfc3339(s.created_at),
    }
}

/// `PUT /api/v1/zones/{kind}`: saves the kind's set-up from `effective_from`, replacing a version that starts that day.
pub async fn put_zones(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(kind): Path<String>,
    ApiJson(req): ApiJson<SetupRequest>,
) -> Result<Json<KindZones>, ApiError> {
    let now = db::now_ms();
    let mut fields = Vec::new();
    let kind = ZoneKind::parse(&kind);
    if kind.is_none() {
        fields.push(FieldError::new("kind", "Use one of the zone kinds."));
    }
    if let Err(message) = check_effective_from(&req.effective_from, now) {
        fields.push(FieldError::new("effective_from", message));
    }
    let method = Method::parse(&req.method);
    if method.is_none() {
        fields.push(FieldError::new("method", "Use one of the methods."));
    }
    let setup = method.map(|method| Setup { method, thresholds: req.thresholds, bounds: req.bounds });
    if let (Some(kind), Some(setup)) = (kind, &setup)
        && let Err(refused) = super::check(kind, setup)
    {
        fields.extend(refused.into_iter().map(|r| FieldError::new(&r.field, r.message)));
    }
    let (Some(kind), Some(setup)) = (kind, setup) else {
        return Err(ApiError::invalid_request(fields, &id));
    };
    if !fields.is_empty() {
        return Err(ApiError::invalid_request(fields, &id));
    }
    let version = repo::put(&state.db, &auth.scope, kind, &req.effective_from, &setup, now)
        .await
        .map_err(|e| failed(e, "saving zones failed", &id))?;
    // The planned workouts' targets come from the zones: the weeks ahead are solved again.
    crate::plans::job::request(&state.db, &auth.scope, now).await;
    tracing::info!(kind = kind.as_str(), "zones saved");
    Ok(Json(KindZones::new(kind, Some(version))))
}

/// `POST /api/v1/zone-suggestions/{id}/accept`: the suggested threshold, saved as the kind's version from
/// `effective_from`.
pub async fn accept_suggestion(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(suggestion): Path<String>,
    ApiJson(req): ApiJson<AcceptRequest>,
) -> Result<Json<KindZones>, ApiError> {
    let now = db::now_ms();
    check_effective_from(&req.effective_from, now)
        .map_err(|message| ApiError::invalid_request(vec![FieldError::new("effective_from", message)], &id))?;
    let version = repo::accept(&state.db, &auth.scope, &suggestion, &req.effective_from, now)
        .await
        .map_err(|e| failed(e, "accepting a zone suggestion failed", &id))?
        .ok_or_else(|| ApiError::not_found(&id))?;
    crate::plans::job::request(&state.db, &auth.scope, now).await;
    tracing::info!(kind = version.kind.as_str(), "zone suggestion accepted");
    let kind = version.kind;
    Ok(Json(KindZones::new(kind, Some(version))))
}

/// `POST /api/v1/zone-suggestions/{id}/dismiss`.
pub async fn dismiss_suggestion(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(suggestion): Path<String>,
) -> Result<StatusCode, ApiError> {
    let dismissed = repo::dismiss(&state.db, &auth.scope, &suggestion, db::now_ms())
        .await
        .map_err(|e| failed(e, "dismissing a zone suggestion failed", &id))?;
    if !dismissed {
        return Err(ApiError::not_found(&id));
    }
    tracing::info!("zone suggestion dismissed");
    Ok(StatusCode::NO_CONTENT)
}

/// `PUT /api/v1/zone-preferences`.
pub async fn put_preferences(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    ApiJson(req): ApiJson<Preferences>,
) -> Result<Json<Preferences>, ApiError> {
    repo::set_update_from_garmin(&state.db, &auth.scope, req.update_from_garmin, db::now_ms())
        .await
        .map_err(|e| failed(e, "saving zone preferences failed", &id))?;
    Ok(Json(req))
}

fn failed(e: ZonesError, what: &'static str, id: &RequestId) -> ApiError {
    let kind = match e {
        ZonesError::Database(_) => "database",
        ZonesError::Corrupt => "corrupt",
        ZonesError::WrongThreshold => "wrong_threshold",
    };
    tracing::error!(kind, "{what}");
    ApiError::internal(id)
}

/// A real date from 2000-01-01 that has started somewhere (at most the date at UTC+14) at `now`.
fn check_effective_from(date: &str, now: i64) -> Result<(), &'static str> {
    if !super::is_date(date) {
        return Err("Use a date from 2000-01-01, as YYYY-MM-DD.");
    }
    if date > instant::local_date(now, MAX_UTC_OFFSET_MIN).as_str() {
        return Err("Zones can't start on a day that hasn't started.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effective_dates_are_real_days_that_have_started() {
        // 2026-03-02T06:15:00Z.
        let now = 1_772_432_100_000;
        assert!(check_effective_from("2026-03-02", now).is_ok());
        assert!(check_effective_from("2026-03-03", now).is_err());
        for bad in ["1999-12-31", "2026-02-30", "2026-3-2", "", "today"] {
            assert!(check_effective_from(bad, now).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_kind_never_set_up_says_what_it_needs() {
        let body = serde_json::to_value(KindZones::new(ZoneKind::HeartRateCycling, None)).unwrap();
        assert_eq!(
            body,
            serde_json::json!({
                "kind": "heart_rate_cycling", "unit": "bpm", "method": "lthr", "thresholds": {},
                "missing": ["lthr_bpm"],
            })
        );
    }
}
