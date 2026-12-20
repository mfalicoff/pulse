//! `/api/v1/strength-sessions` (`contracts/openapi.yaml`, `StrengthSession`): the user's strength sessions with their
//! routine and sets, and the routine the user picks for one.
//!
//! `GET /api/v1/strength-sessions?from&to&time_zone` lists a range of local dates, each unlinked session with its
//! likeliest routines for the "which routine?" prompt. `PUT /api/v1/strength-sessions/{id}/routine` picks a routine for
//! a session and takes an `Idempotency-Key` ([`crate::idempotency`]), as the app queues and retries routine taps.
//! Messages name the field, never its value, and nothing of a session is logged.

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Extension, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use chrono::{NaiveDate, TimeDelta};
use serde::{Deserialize, Serialize};
use sqlx::AnyPool;

use super::{HISTORY_DAYS, LinkedBy, Picked, StrengthSession, Template, TemplateExercise};
use crate::activities::{self, ActivitiesError, Activity};
use crate::app::AppState;
use crate::auth::AuthUser;
use crate::db;
use crate::error::{ApiError, FieldError};
use crate::exercises::Resolver;
use crate::idempotency::IdempotencyKey;
use crate::instant::rfc3339;
use crate::json::ApiJson;
use crate::macrofactor::{self, Zone};
use crate::request_id::RequestId;
use crate::routines::{self, Routine};
use crate::scope::UserScope;

/// The earliest date a list can start on.
pub const FIRST_DATE: &str = "2000-01-01";
/// The most days one list request covers.
pub const MAX_LIST_DAYS: i64 = 92;

#[derive(Debug, Deserialize)]
pub struct ListParams {
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default)]
    pub time_zone: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PickRequest {
    pub routine_id: String,
    #[serde(default)]
    pub time_zone: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SessionList {
    pub sessions: Vec<SessionView>,
}

#[derive(Debug, Serialize)]
pub struct SessionView {
    pub id: String,
    pub local_date: String,
    pub start_at: String,
    pub duration_s: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_hr_bpm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub energy_kcal: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub sources: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub routine: Option<LinkedRoutineView>,
    pub suggestions: Vec<RoutineRef>,
    pub estimated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template: Option<TemplateView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logged: Option<LoggedView>,
}

#[derive(Debug, Serialize)]
pub struct LinkedRoutineView {
    pub id: String,
    pub name: String,
    pub linked_by: LinkedBy,
}

#[derive(Debug, Serialize)]
pub struct RoutineRef {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
pub struct TemplateView {
    pub scale: f64,
    pub scaled: bool,
    pub exercises: Vec<TemplateExerciseView>,
}

#[derive(Debug, Serialize)]
pub struct TemplateExerciseView {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exercise_id: Option<String>,
    pub template_sets: i64,
    pub sets: f64,
    pub reps_min: i64,
    pub reps_max: i64,
    pub rir: f64,
}

#[derive(Debug, Serialize)]
pub struct LoggedView {
    pub source: String,
    pub sets: Vec<LoggedSetView>,
}

#[derive(Debug, Serialize)]
pub struct LoggedSetView {
    pub exercise: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exercise_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set_type: Option<String>,
    pub warmup: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight_kg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reps: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rir: Option<f64>,
}

impl From<StrengthSession> for SessionView {
    fn from(s: StrengthSession) -> Self {
        let estimated = s.estimated();
        let a = s.activity;
        let mut sources: Vec<String> = Vec::new();
        for r in &a.recordings {
            if !sources.contains(&r.source) {
                sources.push(r.source.clone());
            }
        }
        SessionView {
            id: a.id,
            local_date: a.local_date.format("%Y-%m-%d").to_string(),
            start_at: rfc3339(a.start_at.value),
            duration_s: a.duration_s.value,
            avg_hr_bpm: a.avg_hr.map(|v| v.value),
            energy_kcal: a.calories.map(|v| v.value),
            name: a.name.map(|n| n.value),
            sources,
            routine: s.routine.map(|(r, linked_by)| LinkedRoutineView { id: r.id, name: r.name, linked_by }),
            suggestions: s.suggestions.into_iter().map(|r| RoutineRef { id: r.id, name: r.name }).collect(),
            estimated,
            template: s.template.map(TemplateView::from),
            logged: s.logged.map(|l| LoggedView {
                source: l.source,
                sets: l
                    .sets
                    .into_iter()
                    .map(|x| LoggedSetView {
                        exercise: x.exercise,
                        exercise_id: x.exercise_id,
                        set_type: x.set_type,
                        warmup: x.warmup,
                        weight_kg: x.weight_kg,
                        reps: x.reps,
                        rir: x.rir,
                    })
                    .collect(),
            }),
        }
    }
}

impl From<Template> for TemplateView {
    fn from(t: Template) -> Self {
        TemplateView {
            scale: t.scale,
            scaled: t.scaled,
            exercises: t
                .exercises
                .into_iter()
                .map(|e: TemplateExercise| TemplateExerciseView {
                    name: e.name,
                    exercise_id: e.exercise_id,
                    template_sets: e.template_sets,
                    sets: e.sets,
                    reps_min: e.reps_min,
                    reps_max: e.reps_max,
                    rir: e.rir,
                })
                .collect(),
        }
    }
}

/// Why reading or picking failed, for the log. No variant carries a value.
#[derive(Debug)]
enum Failure {
    Database,
    Corrupt,
}

impl From<sqlx::Error> for Failure {
    fn from(_: sqlx::Error) -> Self {
        Failure::Database
    }
}

impl From<ActivitiesError> for Failure {
    fn from(e: ActivitiesError) -> Self {
        match e {
            ActivitiesError::Database(_) => Failure::Database,
            ActivitiesError::Corrupt => Failure::Corrupt,
        }
    }
}

impl From<routines::RoutineError> for Failure {
    fn from(_: routines::RoutineError) -> Self {
        Failure::Database
    }
}

impl From<crate::exercises::ExerciseError> for Failure {
    fn from(_: crate::exercises::ExerciseError) -> Self {
        Failure::Database
    }
}

fn failed(e: Failure, what: &'static str, id: &RequestId) -> ApiError {
    let kind = match e {
        Failure::Database => "database",
        Failure::Corrupt => "corrupt",
    };
    tracing::error!(kind, "{what}");
    ApiError::internal(id)
}

/// The user's strength sessions on local dates `from` to `to`, read with everything they need.
async fn read(
    pool: &AnyPool,
    user: &UserScope,
    from: NaiveDate,
    to: NaiveDate,
    zone: &Zone,
) -> Result<Vec<StrengthSession>, Failure> {
    let earliest = from - TimeDelta::days(HISTORY_DAYS);
    let activities: Vec<Activity> = activities::between(pool, user, earliest, to, zone).await?;
    let links = super::links(pool, user).await?;
    let routines: Vec<Routine> = routines::list(pool, user).await?;
    let day = |d: NaiveDate| d.format("%Y-%m-%d").to_string();
    // A day either side, as the merge reads: an imported workout can join a session on a padded date.
    let sets = macrofactor::sets(pool, user, &day(from - TimeDelta::days(1)), &day(to + TimeDelta::days(1))).await?;
    let resolver = Resolver::load(pool, user).await?;
    Ok(super::sessions(&activities, from, to, &links, &routines, &sets, &resolver))
}

/// The time zone a request names, UTC when it names none, or the refused field.
pub fn zone_of(name: Option<&str>) -> Result<Zone, FieldError> {
    match name {
        None => Ok(Zone::utc()),
        Some(name) => Zone::get(name)
            .ok_or_else(|| FieldError::new("time_zone", "must be an IANA time zone, such as Europe/Paris")),
    }
}

/// `GET /api/v1/strength-sessions?from=&to=&time_zone=`: the user's strength sessions in a range of local dates,
/// oldest first.
pub async fn list_strength_sessions(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    params: Result<Query<ListParams>, QueryRejection>,
) -> Result<Json<SessionList>, ApiError> {
    let Ok(Query(params)) = params else {
        return Err(ApiError::invalid_request(vec![FieldError::new("from", "Use from and to, as YYYY-MM-DD.")], &id));
    };
    let mut fields = Vec::new();
    let range = check_range(params.from.as_deref(), params.to.as_deref()).map_err(|f| fields.extend(f)).ok();
    let zone = zone_of(params.time_zone.as_deref()).map_err(|f| fields.push(f)).ok();
    let (Some((from, to)), Some(zone)) = (range, zone) else {
        return Err(ApiError::invalid_request(fields, &id));
    };
    let sessions = read(&state.db, &auth.scope, from, to, &zone)
        .await
        .map_err(|e| failed(e, "listing strength sessions failed", &id))?;
    Ok(Json(SessionList { sessions: sessions.into_iter().map(SessionView::from).collect() }))
}

/// `PUT /api/v1/strength-sessions/{id}/routine`: the user picks the routine a strength session was. `{id}` is the
/// session's id or that of any of its recordings, `<source>:<source_id>`.
pub async fn pick_routine(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(session_id): Path<String>,
    headers: HeaderMap,
    ApiJson(req): ApiJson<PickRequest>,
) -> Result<Json<SessionView>, ApiError> {
    let mut fields = Vec::new();
    let key = IdempotencyKey::from_headers(&headers).map_err(|f| fields.push(f)).ok().flatten();
    let zone = zone_of(req.time_zone.as_deref()).map_err(|f| fields.push(f)).ok();
    if req.routine_id.trim().is_empty() {
        fields.push(FieldError::new("routine_id", "Required."));
    }
    let Some(zone) = zone.filter(|_| fields.is_empty()) else {
        return Err(ApiError::invalid_request(fields, &id));
    };
    let pool = &state.db;
    let user = &auth.scope;

    // Another user's session or routine is as unknown as one that doesn't exist.
    let Some((source, source_id)) = session_id.split_once(':') else {
        return Err(ApiError::not_found(&id));
    };
    let recording = activities::recording(pool, user, source, source_id)
        .await
        .map_err(|e| failed(e.into(), "reading a strength session failed", &id))?
        .filter(|r| r.sport == macrofactor::SPORT)
        .ok_or_else(|| ApiError::not_found(&id))?;
    let routine_found = routines::get(pool, user, &req.routine_id)
        .await
        .map_err(|e| failed(e.into(), "reading a routine failed", &id))?
        .is_some();
    if !routine_found {
        return Err(ApiError::invalid_request(vec![FieldError::new("routine_id", "Pick one of your routines.")], &id));
    }

    let request = format!("PUT /api/v1/strength-sessions/{session_id}/routine");
    let picked = super::pick(
        pool,
        user,
        source,
        source_id,
        &req.routine_id,
        key.as_ref().map(|k| (k, request.as_str())),
        db::now_ms(),
    )
    .await
    .map_err(|e| failed(e.into(), "picking a routine failed", &id))?;
    if picked == Picked::KeyReused {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "idempotency_key_reused",
            "This Idempotency-Key was already used for another request.",
            &id,
        ));
    }
    tracing::info!(repeat = picked == Picked::Repeat, "strength session routine picked");

    let date = recording.local_date(&zone);
    let session = read(pool, user, date, date, &zone)
        .await
        .map_err(|e| failed(e, "reading a strength session failed", &id))?
        .into_iter()
        .find(|s| s.activity.recordings.iter().any(|r| r.source == source && r.source_id == source_id))
        .ok_or_else(|| ApiError::not_found(&id))?;
    Ok(Json(session.into()))
}

/// A real date written `YYYY-MM-DD`, from [`FIRST_DATE`].
fn check_date_format(date: &str) -> Result<NaiveDate, &'static str> {
    let parsed = (date.len() == 10).then(|| NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()).flatten();
    match parsed {
        Some(d) if date >= FIRST_DATE => Ok(d),
        _ => Err("Use a date from 2000-01-01, as YYYY-MM-DD."),
    }
}

/// The list's range, or every refused parameter.
pub fn check_range(from: Option<&str>, to: Option<&str>) -> Result<(NaiveDate, NaiveDate), Vec<FieldError>> {
    let mut fields = Vec::new();
    let mut day = |name: &str, value: Option<&str>| match value.map(check_date_format) {
        Some(Ok(d)) => Some(d),
        Some(Err(message)) => {
            fields.push(FieldError::new(name, message));
            None
        }
        None => {
            fields.push(FieldError::new(name, "Required, as YYYY-MM-DD."));
            None
        }
    };
    let (from, to) = (day("from", from), day("to", to));
    if let (Some(first), Some(last)) = (from, to) {
        let days = (last - first).num_days() + 1;
        if days < 1 {
            fields.push(FieldError::new("to", "Must not be before from."));
        } else if days > MAX_LIST_DAYS {
            fields.push(FieldError::new("to", "Use a range of at most 92 days."));
        }
    }
    match (from, to) {
        (Some(from), Some(to)) if fields.is_empty() => Ok((from, to)),
        _ => Err(fields),
    }
}
