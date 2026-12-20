//! The adaptation rules (`plan_adapt`), a per-user job (`docs/pulse/plans.md`, "When the weeks are solved"): asks the
//! planner's `/adapt` what the rules change in this week and the next, adds each change to its week's edits, and asks
//! for the week solve ([`super::job`]) when anything changed, so the weeks ahead are solved again with them.
//!
//! It runs at once after what brings new training or readiness: each Garmin sync, a phone upload with a workout, a
//! MacroFactor import with workouts; and once a day for each user, staggered like every job, so a red morning eases the
//! day's hard sessions even without a sync. A user with no active plan, or whose current week hasn't been solved with
//! one, has nothing to do.
//!
//! The rules read the weeks as last solved (their plan's week, edits, placements and dropped sessions) and the
//! signals as of the morning of today, on the user's clock:
//!
//! - **readiness**: each day's verdict over the 7 days to today ([`crate::days::Model::recovery`]);
//! - **form** at the end of yesterday and the **ramp** (fitness's rise over the 7 days to yesterday), from the training
//!   load ([`crate::load`]); none until [`load::FITNESS_DAYS`] days after the first day with training, as tri-planner
//!   reads them (`adaptation.signals`);
//! - **fuelling**: none yet. The under-fuelling rule's reading of intake (`nutrition.under_fuelled`) isn't ported.
//!
//! What happened to each placed session (`results`) isn't sent yet either: Pulse doesn't match activities to planned
//! sessions, so the missed-session rule doesn't act. Each rule acts at most once per week and session, as the rules
//! read the week's edits, so running the job again changes nothing more. Only the next week solved with the same plan
//! as this one is sent, since the hours rules compare the two.
//!
//! Nothing of the user's data is logged: the run logs how many changes there were, never their reasons.

use std::collections::BTreeMap;
use std::time::Duration;

use chrono::{DateTime, NaiveDate, TimeDelta};
use serde_json::{Map, Value, json};
use sqlx::AnyPool;

use super::{Plan, Status};
use crate::app::AppState;
use crate::days::{self, DaysError, Model};
use crate::jobs::{Job, JobError, JobFuture, Outcome};
use crate::load::{self, LoadDay};
use crate::macrofactor::Zone;
use crate::planner::AdaptRequest;
use crate::planner::solve::{self, SolveError};
use crate::scope::UserScope;
use crate::solved_weeks::{self, SolvedWeek, SolvedWeekError};

/// The job's kind, on the status endpoints.
pub const KIND: &str = "plan_adapt";
/// How often it runs for each user when nothing asks for it sooner.
pub const EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// The days of readiness sent, through today: as many as the rules' longest run of yellow days can read.
pub const READINESS_DAYS: i64 = 7;

/// The adaptation rules.
pub struct PlanAdapt;

impl Job for PlanAdapt {
    fn kind(&self) -> &'static str {
        KIND
    }

    fn every(&self) -> Duration {
        EVERY
    }

    fn run<'a>(&'a self, state: &'a AppState, user: &'a UserScope) -> JobFuture<'a> {
        Box::pin(async move { run_at(state, user, crate::db::now_ms()).await.map(|r| r.outcome) })
    }
}

/// Asks for the rules to run for `user` now, after something that brings new training or readiness. A request that
/// can't be stored is logged, not returned: the daily run still comes, and what asked for it has done its own work.
pub async fn request(pool: &AnyPool, user: &UserScope, now: i64) {
    if crate::jobs::repo::request_run(pool, user, KIND, now).await.is_err() {
        tracing::warn!(job = KIND, "the adaptation rules could not be requested");
    }
}

/// What one run did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub outcome: Outcome,
    /// How many changes the rules made.
    pub changes: usize,
    /// The weeks whose edits changed (their Mondays), oldest first.
    pub weeks: Vec<NaiveDate>,
}

fn ymd(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

fn plan_error(e: super::PlanError) -> JobError {
    match e {
        super::PlanError::Corrupt => JobError::new("corrupt"),
        _ => JobError::DATABASE,
    }
}

fn week_error(e: SolvedWeekError) -> JobError {
    match e {
        SolvedWeekError::Corrupt => JobError::new("corrupt"),
        SolvedWeekError::Database(_) => JobError::DATABASE,
    }
}

fn days_error(e: DaysError) -> JobError {
    match e {
        DaysError::Corrupt => JobError::new("corrupt"),
        DaysError::Database => JobError::DATABASE,
    }
}

fn solve_error(e: SolveError) -> JobError {
    JobError::new(e.code())
}

fn nothing() -> Report {
    Report { outcome: Outcome::NothingToDo, changes: 0, weeks: Vec::new() }
}

/// The plan a solved week was solved with, when it is one of `active`.
fn plan_id<'w>(week: &'w SolvedWeek, active: &[Plan]) -> Option<&'w str> {
    let id = week.plans.first()?.get("plan_id")?.as_str()?;
    active.iter().any(|p| p.id == id).then_some(id)
}

/// A solved week as `/adapt` reads it (`AdaptWeek`): its plan's week, edits, placements and dropped sessions.
fn adapt_week(week: &SolvedWeek) -> Value {
    let dropped: Vec<&Value> = week.solution.dropped.iter().map(|d| &d.session).collect();
    json!({
        "plan": week.plans.first(),
        "edits": week.edits,
        "placements": week.solution.placements,
        "dropped": dropped,
        "results": [],
    })
}

/// Form at the end of `series` and its weekly ramp, as the rules read them: none until the series has
/// [`load::FITNESS_DAYS`] days from its first day with training (before that they mean little).
pub fn form_and_ramp(series: &[LoadDay]) -> (Option<f64>, Option<f64>) {
    let Some(first) = series.iter().position(|d| d.tss > 0.0) else { return (None, None) };
    let trained = &series[first..];
    if (trained.len() as f64) < load::FITNESS_DAYS {
        return (None, None);
    }
    (trained.last().map(LoadDay::form), load::ramp(trained))
}

/// `edits` with `changes` added to its `changes` (`WeekEdits`), created when there were no edits.
pub fn with_changes(edits: Option<&Value>, changes: &[Value]) -> Value {
    let mut edits = edits.and_then(Value::as_object).cloned().unwrap_or_else(Map::new);
    let list = edits.entry("changes").or_insert_with(|| json!([]));
    if !list.is_array() {
        *list = json!([]);
    }
    if let Some(list) = list.as_array_mut() {
        list.extend(changes.iter().cloned());
    }
    Value::Object(edits)
}

/// Runs the rules for `user` at `now` (Unix milliseconds).
pub async fn run_at(state: &AppState, user: &UserScope, now: i64) -> Result<Report, JobError> {
    let pool = &state.db;
    let active: Vec<Plan> =
        super::list(pool, user).await.map_err(plan_error)?.into_iter().filter(|p| p.status == Status::Active).collect();
    if active.is_empty() {
        return Ok(nothing());
    }
    let planning = super::planning_settings(pool, user).await.map_err(plan_error)?;
    let zone = planning.time_zone.as_deref().and_then(Zone::get).unwrap_or_else(Zone::utc);
    let today = zone.local(DateTime::from_timestamp_millis(now).unwrap_or_default()).date();
    let monday = super::monday_of(today);

    // The rules act on the weeks as last solved: none yet, or solved with no active plan, leaves nothing to change.
    let Some(this) = solved_weeks::get(pool, user, &ymd(monday)).await.map_err(week_error)? else {
        return Ok(nothing());
    };
    let Some(plan) = plan_id(&this, &active) else { return Ok(nothing()) };
    let next = solved_weeks::get(pool, user, &ymd(monday + TimeDelta::days(7)))
        .await
        .map_err(week_error)?
        .filter(|w| plan_id(w, &active) == Some(plan));

    let inputs = days::load_span(pool, user, today, zone.clone(), now, READINESS_DAYS).await.map_err(days_error)?;
    let model = Model::new(&inputs);
    let mut readiness = Vec::new();
    for back in (0..READINESS_DAYS).rev() {
        let d = today - TimeDelta::days(back);
        if let Some(level) = model.recovery(d).readiness.level {
            readiness.push(json!({ "date": ymd(d), "level": solve::level_name(level) }));
        }
    }
    let yesterday = today - TimeDelta::days(1);
    let series: Vec<LoadDay> = model.load_series().into_iter().filter(|d| d.day <= yesterday).collect();
    let (form, ramp) = form_and_ramp(&series);

    let settings = solve::planner_settings(pool, user, &planning.settings, &zone, &inputs.zones, today)
        .await
        .map_err(solve_error)?;
    let mut weeks = vec![adapt_week(&this)];
    if let Some(next) = &next {
        weeks.push(adapt_week(next));
    }
    let request = AdaptRequest {
        today: ymd(today),
        settings,
        signals: json!({ "readiness": readiness, "form": form, "ramp": ramp, "fuelling": null }),
        weeks,
    };
    let answer = state.planner.adapt(&request).await.map_err(|e| {
        tracing::warn!(job = KIND, code = e.code(), "the adaptation rules could not be run");
        JobError::new(e.code())
    })?;

    // Each change goes into its week's edits; a change for a week that wasn't sent can't be stored, and is left out.
    let mut by_week: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for change in answer.changes {
        let (Some(week_start), Some(body)) =
            (change.get("week_start").and_then(Value::as_str).map(str::to_owned), change.get("change"))
        else {
            tracing::warn!(job = KIND, "the planner sent a change without its week or body");
            continue;
        };
        by_week.entry(week_start).or_default().push(body.clone());
    }
    let mut report = Report { outcome: Outcome::Done, changes: 0, weeks: Vec::new() };
    for (week_start, changes) in by_week {
        let Some(week) = [Some(&this), next.as_ref()].into_iter().flatten().find(|w| w.week_start == week_start) else {
            tracing::warn!(job = KIND, "the planner changed a week it wasn't sent");
            continue;
        };
        let edits = with_changes(week.edits.as_ref(), &changes);
        solved_weeks::set_edits(pool, user, &week_start, Some(&edits)).await.map_err(week_error)?;
        report.changes += changes.len();
        if let Ok(d) = NaiveDate::parse_from_str(&week_start, "%Y-%m-%d") {
            report.weeks.push(d);
        }
    }
    if report.changes > 0 {
        // The changes reach the placements at the next solve, asked for now.
        crate::jobs::repo::request_run(pool, user, super::job::KIND, now).await.map_err(|_| JobError::DATABASE)?;
    }
    tracing::info!(job = KIND, changes = report.changes, weeks = report.weeks.len(), "adaptation rules run");
    Ok(report)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn day(s: &str) -> NaiveDate {
        s.parse().expect("a date")
    }

    #[test]
    fn form_and_ramp_wait_for_six_weeks_of_training() {
        let start = day("2027-01-01");
        let end = start + TimeDelta::days(100);
        // Nothing trained: no form, no ramp.
        let series = load::load_series(&BTreeMap::new(), start, end, end, 0.0);
        assert_eq!(form_and_ramp(&series), (None, None));
        // Training from 41 days before the end: not yet.
        let first = end - TimeDelta::days(40);
        let daily: BTreeMap<_, _> = (0..41).map(|i| (first + TimeDelta::days(i), 60.0)).collect();
        let series = load::load_series(&daily, start, end, end, 0.0);
        assert_eq!(form_and_ramp(&series), (None, None));
        // One more day: both, from the series' last day.
        let first = end - TimeDelta::days(41);
        let daily: BTreeMap<_, _> = (0..42).map(|i| (first + TimeDelta::days(i), 60.0)).collect();
        let series = load::load_series(&daily, start, end, end, 0.0);
        let last = series.last().expect("days");
        assert_eq!(form_and_ramp(&series), (Some(last.form()), load::ramp(&series)));
    }

    #[test]
    fn changes_are_added_to_the_weeks_edits() {
        let change = json!({ "rule": "readiness", "kind": "easier", "session": "bike-1" });
        assert_eq!(with_changes(None, std::slice::from_ref(&change)), json!({ "changes": [change] }));
        let kept = json!({ "rule": "ramp", "kind": "hours", "undone": true });
        let edits = json!({ "variants": { "run-1": 2 }, "changes": [kept] });
        assert_eq!(
            with_changes(Some(&edits), std::slice::from_ref(&change)),
            json!({ "variants": { "run-1": 2 }, "changes": [kept, change] })
        );
        assert_eq!(with_changes(Some(&Value::Null), &[]), json!({ "changes": [] }));
    }
}
