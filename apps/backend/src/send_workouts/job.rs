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
use crate::nutrition;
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

/// What the send builds a user's watch workouts with, at one moment: today in their time zone, the thresholds and
/// distance unit in force, the fuelling settings and today's body weight.
pub struct Context {
    pub today: NaiveDate,
    pub settings: Settings,
    pub fuel_settings: nutrition::Settings,
    pub weight: Option<f64>,
}

impl Context {
    /// A placement's watch workouts, as the send builds them. The forecast doesn't reach the solves yet, so nothing is
    /// hot.
    pub fn workouts(&self, p: &Placement) -> Vec<watch_workouts::WatchWorkout> {
        let effort = p.race_effort.unwrap_or_default();
        super::workouts_for(&self.settings, Some(&self.fuel_settings), p, &effort, self.weight, false)
    }

    /// A placement's watch workouts in the week of `week_start`, each with its key and event.
    pub fn planned(&self, week_start: NaiveDate, p: &Placement) -> Vec<Planned> {
        super::planned(&self.settings, Some(&self.fuel_settings), week_start, p, self.weight, false)
    }
}

/// The user's [`Context`] at `now` (Unix milliseconds).
pub async fn context(state: &AppState, user: &UserScope, now: i64) -> Result<Context, JobError> {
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
    Ok(Context { today, settings, fuel_settings, weight })
}

/// A solved week's placements the send reads, each with its day: a placement it can't read (strength, a sport it
/// doesn't send) has nothing for the watch, and is left out.
pub fn placements(week: &solved_weeks::SolvedWeek) -> Vec<(NaiveDate, Placement)> {
    let Ok(week_start) = NaiveDate::parse_from_str(&week.week_start, "%Y-%m-%d") else { return Vec::new() };
    week.solution
        .placements
        .iter()
        .filter_map(|value| serde_json::from_value::<Placement>(value.clone()).ok())
        .filter(|p| watch_workouts::is_sent(p.session.sport))
        .map(|p| (week_start + TimeDelta::days(p.day), p))
        .collect()
}

/// Every watch workout of `user`'s solved weeks from `today` on, as the send reads them.
pub async fn plan(state: &AppState, user: &UserScope, now: i64) -> Result<(NaiveDate, Vec<Planned>), JobError> {
    let ctx = context(state, user, now).await?;
    let today = ctx.today;
    let monday = crate::plans::monday_of(today);
    let weeks = solved_weeks::list(&state.db, user, &ymd(monday), "9999-12-31").await.map_err(|e| match e {
        solved_weeks::SolvedWeekError::Corrupt => JobError::new("corrupt"),
        solved_weeks::SolvedWeekError::Database(_) => JobError::DATABASE,
    })?;
    let mut all = Vec::new();
    for week in weeks {
        let Ok(week_start) = NaiveDate::parse_from_str(&week.week_start, "%Y-%m-%d") else { continue };
        for (day, p) in placements(&week) {
            if day >= today {
                all.extend(ctx.planned(week_start, &p));
            }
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
