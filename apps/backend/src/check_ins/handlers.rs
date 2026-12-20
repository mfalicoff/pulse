//! `/api/v1/check-ins`: the morning check-in (`contracts/openapi.yaml`, `CheckIn`).
//!
//! `PUT /api/v1/check-ins/{date}` saves the day's check-in, replacing it, and takes an `Idempotency-Key`
//! ([`crate::idempotency`]) so the app's write queue can retry it safely. `GET /api/v1/check-ins/{date}` reads one day,
//! and `GET /api/v1/check-ins` a range of days. Messages name the field, never its value, and nothing of a check-in is
//! logged.

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Extension, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use super::{CheckIn, CheckInError, Cycle, Saved, Soreness, StoredCheckIn};
use crate::app::AppState;
use crate::auth::AuthUser;
use crate::db;
use crate::error::{ApiError, FieldError};
use crate::idempotency::IdempotencyKey;
use crate::instant;
use crate::json::ApiJson;
use crate::request_id::RequestId;

/// The earliest date a check-in can be for.
pub const FIRST_DATE: &str = "2000-01-01";
/// The most days one list request covers.
pub const MAX_LIST_DAYS: i64 = 366;
/// The most drinks a check-in takes.
pub const MAX_DRINKS: i64 = 50;
/// The largest UTC offset, in minutes either way (UTC+14 and UTC-12 are the extremes in use).
pub const MAX_UTC_OFFSET_MIN: i64 = 14 * 60;

/// A check-in as the app sends it. Answers left out weren't given.
#[derive(Debug, Deserialize)]
pub struct CheckInRequest {
    pub utc_offset_min: i64,
    #[serde(default)]
    pub soreness: Soreness,
    #[serde(default)]
    pub energy: Option<i64>,
    #[serde(default)]
    pub alcohol_drinks: Option<i64>,
    #[serde(default)]
    pub ill: bool,
    #[serde(default)]
    pub cycle: Option<Cycle>,
}

/// A stored check-in, as the API writes it.
#[derive(Debug, Serialize)]
pub struct CheckInBody {
    pub date: String,
    pub utc_offset_min: i64,
    pub soreness: Soreness,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub energy: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alcohol_drinks: Option<i64>,
    pub ill: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cycle: Option<Cycle>,
    pub created_at: String,
    pub updated_at: String,
}

impl From<StoredCheckIn> for CheckInBody {
    fn from(stored: StoredCheckIn) -> Self {
        let c = stored.check_in;
        CheckInBody {
            date: stored.local_date,
            utc_offset_min: c.utc_offset_min,
            soreness: c.soreness,
            energy: c.energy,
            alcohol_drinks: c.alcohol_drinks,
            ill: c.ill,
            cycle: c.cycle,
            created_at: instant::rfc3339(stored.created_at),
            updated_at: instant::rfc3339(stored.updated_at),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct CheckInList {
    pub check_ins: Vec<CheckInBody>,
}

#[derive(Debug, Deserialize)]
pub struct ListParams {
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
}

/// `PUT /api/v1/check-ins/{date}`: saves the user's check-in for `date`, replacing the day's.
pub async fn put_check_in(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(date): Path<String>,
    headers: HeaderMap,
    ApiJson(req): ApiJson<CheckInRequest>,
) -> Result<Json<CheckInBody>, ApiError> {
    let now = db::now_ms();
    let mut fields = Vec::new();
    if let Err(message) = check_date(&date, now) {
        fields.push(FieldError::new("date", message));
    }
    let key = match IdempotencyKey::from_headers(&headers) {
        Ok(key) => key,
        Err(field) => {
            fields.push(field);
            None
        }
    };
    let check_in = match check(req) {
        Ok(check_in) => Some(check_in),
        Err(refused) => {
            fields.extend(refused);
            None
        }
    };
    let Some(check_in) = check_in.filter(|_| fields.is_empty()) else {
        return Err(ApiError::invalid_request(fields, &id));
    };

    let request = format!("PUT /api/v1/check-ins/{date}");
    let saved = super::put(&state.db, &auth.scope, &date, &check_in, key.as_ref().map(|k| (k, request.as_str())), now)
        .await
        .map_err(|e| failed(e, "saving a check-in failed", &id))?;
    match saved {
        Saved::Stored(stored) => {
            tracing::info!(repeat = false, "check-in saved");
            // Soreness may teach the muscle model this user's half-lives: calibrate soon rather than at the daily run.
            if crate::muscle_calibration::reports_soreness(&stored.check_in.soreness)
                && crate::jobs::repo::request_run(&state.db, &auth.scope, crate::muscle_calibration::KIND, now)
                    .await
                    .is_err()
            {
                tracing::warn!(job = crate::muscle_calibration::KIND, "the muscle calibration could not be requested");
            }
            Ok(Json(stored.into()))
        }
        Saved::Repeat(stored) => {
            tracing::info!(repeat = true, "check-in saved");
            Ok(Json(stored.into()))
        }
        Saved::KeyReused => Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "idempotency_key_reused",
            "This Idempotency-Key was already used for another request.",
            &id,
        )),
    }
}

/// `GET /api/v1/check-ins/{date}`: the user's check-in for `date`.
pub async fn get_check_in(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(date): Path<String>,
) -> Result<Json<CheckInBody>, ApiError> {
    check_date_format(&date)
        .map_err(|message| ApiError::invalid_request(vec![FieldError::new("date", message)], &id))?;
    let stored = super::get(&state.db, &auth.scope, &date)
        .await
        .map_err(|e| failed(e, "reading a check-in failed", &id))?
        .ok_or_else(|| ApiError::not_found(&id))?;
    Ok(Json(stored.into()))
}

/// `GET /api/v1/check-ins?from=&to=`: the user's check-ins in a range of days, oldest first.
pub async fn list_check_ins(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    params: Result<Query<ListParams>, QueryRejection>,
) -> Result<Json<CheckInList>, ApiError> {
    let Ok(Query(params)) = params else {
        return Err(ApiError::invalid_request(vec![FieldError::new("from", "Use from and to, as YYYY-MM-DD.")], &id));
    };
    let (from, to) = check_range(params.from.as_deref(), params.to.as_deref())
        .map_err(|fields| ApiError::invalid_request(fields, &id))?;
    let stored =
        super::list(&state.db, &auth.scope, from, to).await.map_err(|e| failed(e, "listing check-ins failed", &id))?;
    Ok(Json(CheckInList { check_ins: stored.into_iter().map(CheckInBody::from).collect() }))
}

fn failed(e: CheckInError, what: &'static str, id: &RequestId) -> ApiError {
    let kind = match e {
        CheckInError::Database(_) => "database",
        CheckInError::Corrupt => "corrupt",
    };
    tracing::error!(kind, "{what}");
    ApiError::internal(id)
}

/// The answers, checked, or every refused field.
fn check(req: CheckInRequest) -> Result<CheckIn, Vec<FieldError>> {
    let mut fields = Vec::new();
    if req.utc_offset_min.abs() > MAX_UTC_OFFSET_MIN {
        fields.push(FieldError::new("utc_offset_min", "Use -840 to 840 minutes."));
    }
    if req.energy.is_some_and(|e| !(1..=5).contains(&e)) {
        fields.push(FieldError::new("energy", "Use 1 to 5."));
    }
    if req.alcohol_drinks.is_some_and(|d| !(0..=MAX_DRINKS).contains(&d)) {
        fields.push(FieldError::new("alcohol_drinks", "Use 0 to 50 drinks."));
    }
    if let Some(cycle) = &req.cycle {
        for (i, symptom) in cycle.symptoms.iter().enumerate() {
            if cycle.symptoms[..i].contains(symptom) {
                fields.push(FieldError::new(&format!("cycle.symptoms[{i}]"), "Give each symptom once."));
            }
        }
    }
    if !fields.is_empty() {
        return Err(fields);
    }
    Ok(CheckIn {
        utc_offset_min: req.utc_offset_min,
        soreness: req.soreness,
        energy: req.energy,
        alcohol_drinks: req.alcohol_drinks,
        ill: req.ill,
        cycle: req.cycle,
    })
}

/// A real date written `YYYY-MM-DD`, from [`FIRST_DATE`].
fn check_date_format(date: &str) -> Result<NaiveDate, &'static str> {
    let parsed = (date.len() == 10).then(|| NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()).flatten();
    match parsed {
        Some(d) if date >= FIRST_DATE => Ok(d),
        _ => Err("Use a date from 2000-01-01, as YYYY-MM-DD."),
    }
}

/// [`check_date_format`], and not after today anywhere on Earth (UTC+14) at `now`.
fn check_date(date: &str, now: i64) -> Result<(), &'static str> {
    check_date_format(date)?;
    if date > instant::local_date(now, MAX_UTC_OFFSET_MIN).as_str() {
        return Err("A check-in can't be for a day that hasn't started.");
    }
    Ok(())
}

/// The list's range, or every refused parameter.
fn check_range<'a>(from: Option<&'a str>, to: Option<&'a str>) -> Result<(&'a str, &'a str), Vec<FieldError>> {
    let mut fields = Vec::new();
    let mut day = |name: &str, value: Option<&'a str>| match value.map(|v| (v, check_date_format(v))) {
        Some((v, Ok(d))) => Some((v, d)),
        Some((_, Err(message))) => {
            fields.push(FieldError::new(name, message));
            None
        }
        None => {
            fields.push(FieldError::new(name, "Required, as YYYY-MM-DD."));
            None
        }
    };
    let (from, to) = (day("from", from), day("to", to));
    if let (Some((from, first)), Some((to, last))) = (from, to) {
        let days = (last - first).num_days() + 1;
        if days < 1 {
            fields.push(FieldError::new("to", "Use a date on or after from."));
        } else if days > MAX_LIST_DAYS {
            fields.push(FieldError::new("to", "Ask for at most 366 days."));
        } else {
            return Ok((from, to));
        }
    }
    Err(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(json: serde_json::Value) -> CheckInRequest {
        serde_json::from_value(json).unwrap()
    }

    fn refused_fields(json: serde_json::Value) -> Vec<String> {
        check(request(json)).unwrap_err().into_iter().map(|f| f.field).collect()
    }

    #[test]
    fn only_the_offset_is_required() {
        let c = check(request(serde_json::json!({ "utc_offset_min": -300 }))).unwrap();
        assert_eq!(
            c,
            CheckIn {
                utc_offset_min: -300,
                soreness: Soreness::default(),
                energy: None,
                alcohol_drinks: None,
                ill: false,
                cycle: None,
            }
        );
    }

    #[test]
    fn out_of_range_answers_are_refused_by_field() {
        let json = serde_json::json!({
            "utc_offset_min": 900, "energy": 6, "alcohol_drinks": -1,
            "cycle": { "symptoms": ["cramps", "tired", "cramps"] },
        });
        assert_eq!(refused_fields(json), ["utc_offset_min", "energy", "alcohol_drinks", "cycle.symptoms[2]"]);
        assert_eq!(refused_fields(serde_json::json!({ "utc_offset_min": 0, "energy": 0 })), ["energy"]);
        assert!(
            check(request(serde_json::json!({ "utc_offset_min": 840, "energy": 5, "alcohol_drinks": 50 }))).is_ok()
        );
    }

    #[test]
    fn dates_are_real_days_that_have_started() {
        // 2026-03-02T06:15:00Z: already 2026-03-02 everywhere east of UTC-6:15, and 2026-03-02 at UTC+14.
        let now = 1_772_432_100_000;
        assert!(check_date("2026-03-02", now).is_ok());
        assert!(check_date("2000-01-01", now).is_ok());
        assert!(check_date("2026-03-03", now).is_err());
        for bad in ["1999-12-31", "2026-02-30", "2026-3-2", "02-03-2026", "", "today", "2026-03-02T00:00"] {
            assert!(check_date(bad, now).is_err(), "{bad:?}");
        }
        // Late in the UTC day, UTC+14 is already on the next day.
        assert!(check_date("2026-03-03", now + 12 * 3_600_000).is_ok());
    }

    #[test]
    fn ranges_are_ordered_and_at_most_a_year() {
        assert_eq!(check_range(Some("2026-01-01"), Some("2026-01-01")).unwrap(), ("2026-01-01", "2026-01-01"));
        assert!(check_range(Some("2024-01-01"), Some("2024-12-31")).is_ok());
        let fields =
            |from, to| -> Vec<String> { check_range(from, to).unwrap_err().into_iter().map(|f| f.field).collect() };
        assert_eq!(fields(Some("2024-01-01"), Some("2025-01-01")), ["to"]);
        assert_eq!(fields(Some("2026-01-02"), Some("2026-01-01")), ["to"]);
        assert_eq!(fields(None, Some("x")), ["from", "to"]);
    }
}
