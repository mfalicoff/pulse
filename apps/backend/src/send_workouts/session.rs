//! One planned session's workouts for the watch (`contracts/openapi.yaml`, tag `intervals`): "Send now", which sends
//! just that session to intervals.icu whatever its day ahead (tri-planner's per-session send, [`super::send`] with
//! `only`), and its workouts as FIT files to copy to a watch over USB ([`crate::fit_workout`]), for users without
//! intervals.icu. The planned session also shows what was sent of it ([`watch_of`]).
//!
//! The workouts are built as the daily send builds them ([`super::job::Context`]): the thresholds, unit and body weight
//! of today, the race effort the planner gave the placement.

use std::collections::BTreeSet;
use std::io::{Cursor, Write};
use std::time::Duration;

use axum::extract::{Extension, Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, body::Body};
use chrono::{DateTime, Datelike, NaiveDate, Utc, Weekday};
use serde::Serialize;

use super::job::{self, Context};
use super::repo::{self, DbRows};
use super::{IntervalsIcu, Placement, Reqwest, Sent, StoreFailed, key_of};
use crate::app::AppState;
use crate::auth::AuthUser;
use crate::db;
use crate::error::{ApiError, FieldError};
use crate::fit_workout;
use crate::instant::rfc3339;
use crate::jobs::repo as jobs;
use crate::request_id::RequestId;
use crate::scope::UserScope;
use crate::secret_box::SecretKind;
use crate::solved_weeks::{self, SolvedWeekError};
use crate::user_secrets::{self, SecretError};

/// How long a send now waits for a run of the user's jobs (the daily send among them) to finish.
const WAIT_FOR_JOBS: Duration = Duration::from_secs(30);

/// `PlannedSessionWatch`: what intervals.icu holds of one planned session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionWatch {
    /// The session's watch workouts (a brick has two).
    pub workouts: i64,
    /// How many of them are on the intervals.icu calendar as planned.
    pub sent: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sent_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn summary<'a>(workouts: i64, rows: impl Iterator<Item = &'a Sent>) -> SessionWatch {
    let rows: Vec<&Sent> = rows.collect();
    let on: Vec<&&Sent> = rows.iter().filter(|r| r.on_calendar()).collect();
    let sent_at = on.iter().filter_map(|r| r.updated_at.max(r.sent_at)).max();
    SessionWatch {
        workouts,
        sent: on.len() as i64,
        sent_at: sent_at.map(|t| rfc3339(t.timestamp_millis())),
        error: rows.iter().find_map(|r| r.error.clone()),
    }
}

/// What was sent of the session `session_id` of the week of `monday`, from the rows the send keeps; `None` when nothing
/// of it was sent or tried.
pub fn watch_of(rows: &[Sent], monday: NaiveDate, session_id: &str) -> Option<SessionWatch> {
    let mine: Vec<&Sent> = rows.iter().filter(|r| r.week_start == monday && r.session_id == session_id).collect();
    if mine.is_empty() {
        return None;
    }
    Some(summary(mine.len() as i64, mine.into_iter()))
}

fn db_error(id: &RequestId) -> impl FnOnce(sqlx::Error) -> ApiError + '_ {
    move |_| {
        tracing::error!("a planned session's send query failed");
        ApiError::internal(id)
    }
}

fn job_error(id: &RequestId) -> impl FnOnce(crate::jobs::JobError) -> ApiError + '_ {
    move |e| {
        tracing::error!(code = e.code, "a planned session's workouts could not be built");
        ApiError::internal(id)
    }
}

fn not_connected(id: &RequestId) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "intervals_not_connected", "Connect intervals.icu with its API key first.", id)
}

fn not_sendable(id: &RequestId) -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "session_not_sendable",
        "Only swims, rides, runs and bricks go to the watch.",
        id,
    )
}

/// The week's Monday from the path, or `400`.
fn monday(week_start: &str, id: &RequestId) -> Result<NaiveDate, ApiError> {
    NaiveDate::parse_from_str(week_start, "%Y-%m-%d").ok().filter(|d| d.weekday() == Weekday::Mon).ok_or_else(|| {
        ApiError::invalid_request(vec![FieldError::new("week_start", "Give a Monday as YYYY-MM-DD.")], id)
    })
}

/// The placed session `session_id` of the user's solved week of `monday`, and its day: `404` when the week wasn't
/// solved or doesn't place it, `409 session_not_sendable` when it has nothing for the watch (strength).
async fn placement(
    state: &AppState,
    user: &UserScope,
    monday: NaiveDate,
    session_id: &str,
    id: &RequestId,
) -> Result<(NaiveDate, Placement), ApiError> {
    let week = solved_weeks::get(&state.db, user, &monday.format("%Y-%m-%d").to_string()).await.map_err(|e| {
        let kind = match e {
            SolvedWeekError::Database(_) => "database",
            SolvedWeekError::Corrupt => "corrupt",
        };
        tracing::error!(kind, "a solved week could not be read");
        ApiError::internal(id)
    })?;
    let Some(week) = week else { return Err(ApiError::not_found(id)) };
    let placed = week.solution.placements.iter().any(|p| p["session"]["id"].as_str() == Some(session_id));
    if !placed {
        return Err(ApiError::not_found(id));
    }
    job::placements(&week).into_iter().find(|(_, p)| p.session.id == session_id).ok_or_else(|| not_sendable(id))
}

/// Takes the user's job lock for a send, waiting up to `wait` for a run that holds it. Returns the holder to unlock
/// with, or `None` when a run still held it.
pub(super) async fn lock_for_send(
    state: &AppState,
    user: &UserScope,
    wait: Duration,
) -> Result<Option<String>, sqlx::Error> {
    let pool = &state.db;
    let holder = uuid::Uuid::new_v4().to_string();
    let lease = i64::try_from(super::handlers::WAIT_FOR_SEND.as_millis()).unwrap_or(i64::MAX);
    let waited_from = std::time::Instant::now();
    loop {
        let now = db::now_ms();
        if jobs::try_lock(pool, user, &holder, job::KIND, now, now + lease).await? {
            return Ok(Some(holder));
        }
        if waited_from.elapsed() >= wait {
            return Ok(None);
        }
        tokio::time::sleep(super::handlers::WAIT_STEP).await;
    }
}

/// `POST /api/v1/plan-weeks/{week_start}/sessions/{session_id}/send`: sends that one session's workouts to intervals.icu now,
/// whatever its day ahead, and answers what intervals.icu holds of it afterwards.
pub async fn send_planned_session(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path((week_start, session_id)): Path<(String, String)>,
) -> Result<Json<SessionWatch>, ApiError> {
    let user = &auth.scope;
    let pool = &state.db;
    let monday = monday(&week_start, &id)?;
    let (day, _) = placement(&state, user, monday, &session_id, &id).await?;
    let key = match user_secrets::reveal(pool, state.secret_key.as_ref(), user, SecretKind::IntervalsIcu).await {
        Ok(Some(key)) => key,
        Ok(None) => return Err(not_connected(&id)),
        // Without the server key there is no way to tell whether a key is saved: look without decrypting.
        Err(SecretError::NotConfigured) => {
            if user_secrets::get(pool, user, SecretKind::IntervalsIcu).await.ok().flatten().is_none() {
                return Err(not_connected(&id));
            }
            return Err(ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "server_key_missing",
                "The server has no key to read secrets with. Ask the server's admin to set one up.",
                &id,
            ));
        }
        Err(_) => {
            tracing::error!("an intervals.icu key could not be read");
            return Err(ApiError::internal(&id));
        }
    };

    let now = db::now_ms();
    let (today, all) = job::plan(&state, user, now).await.map_err(job_error(&id))?;
    if day < today {
        return Err(ApiError::new(StatusCode::CONFLICT, "session_past", "This session's day has passed.", &id));
    }
    let Some(holder) = lock_for_send(&state, user, WAIT_FOR_JOBS).await.map_err(db_error(&id))? else {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "send_running",
            "A sync or send is running. Try again in a minute.",
            &id,
        ));
    };
    let result: Result<_, StoreFailed> = async {
        let before = repo::sent(pool, user).await.map_err(|_| StoreFailed)?;
        let mut calendar =
            IntervalsIcu::new(&state.intervals_url, Reqwest::new(state.http.clone(), key.expose().to_owned()));
        let mut rows = DbRows { pool, user };
        let at = DateTime::<Utc>::from_timestamp_millis(now).unwrap_or_default();
        let only = BTreeSet::from([key_of(monday, &session_id, "")]);
        super::send(&mut rows, &mut calendar, before, &all, today, at, Some(&only)).await
    }
    .await;
    if jobs::unlock(pool, user, &holder).await.is_err() {
        tracing::warn!("a user's job lock could not be released; it frees itself when its lease ends");
    }
    let report = result.map_err(|StoreFailed| {
        tracing::error!("a planned session's send query failed");
        ApiError::internal(&id)
    })?;
    let keys: Vec<&String> =
        all.iter().filter(|p| p.week_start == monday && p.session_id == session_id).map(|p| &p.key).collect();
    let watch = summary(keys.len() as i64, keys.iter().filter_map(|k| report.rows.get(*k)));
    let c = report.counts;
    tracing::info!(created = c.created, updated = c.updated, failed = report.failure.is_some(), "planned session sent");
    Ok(Json(watch))
}

/// The session's workouts as one FIT file, or a zip of one file per workout (a brick's ride and run), and its name.
fn download(ctx: &Context, day: NaiveDate, p: &Placement, now: i64) -> Option<(Vec<u8>, String)> {
    let workouts = ctx.workouts(p);
    let created = DateTime::<Utc>::from_timestamp_millis(now).unwrap_or_default();
    match workouts.as_slice() {
        [] => None,
        [w] => Some((fit_workout::fit_file(w, &ctx.settings, created), fit_workout::file_name(w, day))),
        many => {
            let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
            let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            let mut names = BTreeSet::new();
            for (i, w) in many.iter().enumerate() {
                let mut name = fit_workout::file_name(w, day);
                if !names.insert(name.clone()) {
                    name = format!("{}-{}.fit", name.trim_end_matches(".fit"), i + 1);
                    names.insert(name.clone());
                }
                zip.start_file(name, options).ok()?;
                zip.write_all(&fit_workout::fit_file(w, &ctx.settings, created)).ok()?;
            }
            let bytes = zip.finish().ok()?.into_inner();
            Some((bytes, fit_workout::archive_name(&p.session.name, day)))
        }
    }
}

/// `GET /api/v1/plan-weeks/{week_start}/sessions/{session_id}/fit`: the session's workouts as a FIT workout file to copy to a
/// watch, or a zip of one per workout when it has several.
pub async fn get_planned_session_fit(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path((week_start, session_id)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let user = &auth.scope;
    let monday = monday(&week_start, &id)?;
    let (day, p) = placement(&state, user, monday, &session_id, &id).await?;
    let now = db::now_ms();
    let ctx = job::context(&state, user, now).await.map_err(job_error(&id))?;
    let Some((bytes, name)) = download(&ctx, day, &p, now) else { return Err(not_sendable(&id)) };
    tracing::info!("planned session downloaded as FIT");
    let size = bytes.len();
    let mut response = Body::from(bytes).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(size));
    if let Ok(value) = HeaderValue::from_str(&fit_workout::content_disposition(&name)) {
        headers.insert(header::CONTENT_DISPOSITION, value);
    }
    Ok(response)
}
