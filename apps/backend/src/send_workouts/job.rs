//! The send (`workout_send`), a per-user job: brings the user's intervals.icu calendar in line with their solved weeks
//! ([`super::send`]). It runs once a day for each user, staggered like every job, and at once after a week solve
//! ([`crate::plans::job`]) and after the intervals.icu key is saved ([`super::handlers`]). Without a key it has nothing
//! to do.
//!
//! What it sends: every placed swim, bike, run and brick of the solved weeks from today on, as the planner placed it,
//! with the thresholds in force today, the user's distance unit, the race effort the planner gave each placement, and
//! the fuelling sentence of long sessions at today's body weight. The forecast doesn't reach the solves yet, so no
//! session counts as hot.

use std::time::Duration;

use chrono::{DateTime, NaiveDate, TimeDelta};
use serde_json::{Map, Value};

use super::repo::{self, DbRows};
use super::{IntervalsIcu, Placement, Planned, Reqwest};
use crate::app::AppState;
use crate::days::{self, Model};
use crate::jobs::{Job, JobError, JobFuture, Outcome};
use crate::macrofactor::Zone;
use crate::planner::solve::planner_settings;
use crate::scope::UserScope;
use crate::secret_box::SecretKind;
use crate::solved_weeks;
use crate::user_secrets::{self, SecretError};
use crate::watch_workouts::{self, Settings};

/// The job's kind, on the status endpoints.
pub const KIND: &str = "workout_send";
/// How often it runs for each user when nothing asks for it sooner.
pub const EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// The send.
pub struct WorkoutSend;

impl Job for WorkoutSend {
    fn kind(&self) -> &'static str {
        KIND
    }

    fn every(&self) -> Duration {
        EVERY
    }

    fn run<'a>(&'a self, state: &'a AppState, user: &'a UserScope) -> JobFuture<'a> {
        Box::pin(async move { run_at(state, user, crate::db::now_ms()).await })
    }
}

fn ymd(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

pub(super) fn secret_code(e: &SecretError) -> &'static str {
    match e {
        SecretError::NotConfigured => "server_key_missing",
        SecretError::Database(_) => "database",
        _ => "key_unreadable",
    }
}

/// The user's time zone and today in it, at `now` (Unix milliseconds).
pub(super) async fn today(state: &AppState, user: &UserScope, now: i64) -> Result<(Zone, NaiveDate), JobError> {
    let planning = crate::plans::planning_settings(&state.db, user).await.map_err(|_| JobError::DATABASE)?;
    let zone = planning.time_zone.as_deref().and_then(Zone::get).unwrap_or_else(Zone::utc);
    let today = days::local_date(&zone, now);
    Ok((zone, today))
}

/// Every watch workout of `user`'s solved weeks from `today` on, as the send reads them.
pub async fn plan(state: &AppState, user: &UserScope, now: i64) -> Result<(NaiveDate, Vec<Planned>), JobError> {
    let pool = &state.db;
    let planning = crate::plans::planning_settings(pool, user).await.map_err(|_| JobError::DATABASE)?;
    let zone = planning.time_zone.as_deref().and_then(Zone::get).unwrap_or_else(Zone::utc);
    let today = days::local_date(&zone, now);
    let inputs = days::load(pool, user, today, zone.clone(), now).await.map_err(|e| match e {
        days::DaysError::Database => JobError::DATABASE,
        days::DaysError::Corrupt => JobError::new("corrupt"),
    })?;
    let model = Model::new(&inputs);
    let weight = model.weight(today);
    let fuel_settings = model.nutrition_settings.clone();
    let settings: Map<String, Value> = planner_settings(pool, user, &planning.settings, &zone, &inputs.zones, today)
        .await
        .map_err(|e| JobError::new(e.code()))?;
    let settings: Settings = serde_json::from_value(Value::Object(settings)).unwrap_or_default();

    let monday = crate::plans::monday_of(today);
    let weeks = solved_weeks::list(pool, user, &ymd(monday), "9999-12-31").await.map_err(|e| match e {
        solved_weeks::SolvedWeekError::Corrupt => JobError::new("corrupt"),
        solved_weeks::SolvedWeekError::Database(_) => JobError::DATABASE,
    })?;
    let mut all = Vec::new();
    for week in weeks {
        let Ok(week_start) = NaiveDate::parse_from_str(&week.week_start, "%Y-%m-%d") else { continue };
        for value in week.solution.placements {
            // A placement the send can't read (strength, a sport it doesn't send) has nothing for the watch.
            let Ok(p) = serde_json::from_value::<Placement>(value) else { continue };
            let day = week_start + TimeDelta::days(p.day);
            if day < today || !watch_workouts::is_sent(p.session.sport) {
                continue;
            }
            all.extend(super::planned(&settings, Some(&fuel_settings), week_start, &p, weight, false));
        }
    }
    Ok((today, all))
}

/// Runs the send for `user` at `now` (Unix milliseconds).
pub async fn run_at(state: &AppState, user: &UserScope, now: i64) -> Result<Outcome, JobError> {
    let pool = &state.db;
    let key = match user_secrets::reveal(pool, state.secret_key.as_ref(), user, SecretKind::IntervalsIcu).await {
        Ok(Some(key)) => key,
        Ok(None) => return Ok(Outcome::NothingToDo),
        // Without the server key there is no way to tell whether a key is saved: look without decrypting.
        Err(SecretError::NotConfigured) => {
            let saved = user_secrets::get(pool, user, SecretKind::IntervalsIcu)
                .await
                .map_err(|e| JobError::new(secret_code(&e)))?;
            return if saved.is_some() { Err(JobError::new("server_key_missing")) } else { Ok(Outcome::NothingToDo) };
        }
        Err(e) => return Err(JobError::new(secret_code(&e))),
    };
    let (today, all) = plan(state, user, now).await?;
    let before = repo::sent(pool, user).await?;
    let mut calendar =
        IntervalsIcu::new(&state.intervals_url, Reqwest::new(state.http.clone(), key.expose().to_owned()));
    let mut rows = DbRows { pool, user };
    let at = DateTime::from_timestamp_millis(now).unwrap_or_default();
    let report =
        super::send(&mut rows, &mut calendar, before, &all, today, at, None).await.map_err(|_| JobError::DATABASE)?;
    if let Some(last) = &report.last_send {
        repo::set_last_send(pool, user, last).await?;
    }
    let c = report.counts;
    tracing::info!(
        created = c.created,
        updated = c.updated,
        removed = c.removed,
        unchanged = c.unchanged,
        "workouts sent"
    );
    match report.failure {
        Some(e) => Err(JobError::new(e.code)),
        None => Ok(Outcome::Done),
    }
}
