//! The week solve (`week_solve`), a per-user job (`docs/pulse/plans.md`, "When the weeks are solved"): builds the
//! weeks of the user's active plans that the planner builds and has not built yet (or must build again after a change
//! of planning settings), then solves this week, the next one and any later week already solved, with the active
//! plans' weeks. Past weeks keep what was planned.
//!
//! It runs once a day for each user, staggered like every job, so each day's solve carries what was done and the
//! day's readiness into the week; and at once after a change that moves the weeks ahead: a plan added, merged, paused,
//! resumed or ended, a priority, the planning settings ([`super::handlers`]); and after the adaptation rules changed a
//! week's edits ([`super::adapt`]).
//!
//! Each week is solved once over every active plan that has a week then (`contracts/planner.yaml`,
//! `SolveWeekRequest.plans`; plans.md, "Several plans at once"): the primary's first, then by whose goal comes first.
//! A week with no plan's week is solved with none when it was solved before (so a plan paused or ended leaves it), and
//! not at all otherwise.

use std::time::Duration;

use chrono::{DateTime, NaiveDate, TimeDelta};
use serde_json::{Map, Value};

use super::{Plan, Priority, Status};
use crate::app::AppState;
use crate::jobs::{Job, JobError, JobFuture, Outcome};
use crate::macrofactor::Zone;
use crate::planner::solve::{self, SolveError, WeekInput};
use crate::planner::{BuildPlanRequest, BuildPlanResponse, PlannerError};
use crate::scope::UserScope;
use crate::solved_weeks;
use crate::zones::repo::{self as zones_repo, ZonesError};

/// The job's kind, on the status endpoints.
pub const KIND: &str = "week_solve";
/// How often it runs for each user when nothing asks for it sooner.
pub const EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// The week solve.
pub struct WeekSolve;

impl Job for WeekSolve {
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

/// Asks for the week solve for `user` now, after a change that rewrites the workouts' targets (the units, the zones).
/// A request that can't be stored is logged, not returned: the daily run still comes, and what asked for it has done
/// its own work.
pub async fn request(pool: &sqlx::AnyPool, user: &UserScope, now: i64) {
    if crate::jobs::repo::request_run(pool, user, KIND, now).await.is_err() {
        tracing::warn!(job = KIND, "the week solve could not be requested");
    }
}

/// What one run did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub outcome: Outcome,
    /// The plans whose weeks were built.
    pub built: Vec<String>,
    /// The weeks solved (their Mondays), oldest first.
    pub solved: Vec<NaiveDate>,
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

/// The weeks a plan's built weeks keep when they are built again from `monday` on: the ones before it, as the planner
/// takes them (`finished_weeks`).
fn finished_weeks(plan: &Plan, monday: NaiveDate) -> Option<Vec<Value>> {
    let monday = ymd(monday);
    let weeks = plan.weeks.as_ref()?;
    let finished: Vec<Value> = weeks
        .iter()
        .filter(|w| w.get("start").and_then(Value::as_str).is_some_and(|s| s < monday.as_str()))
        .map(|w| {
            let mut kept = serde_json::Map::new();
            for field in ["start", "phase", "hours", "recovery", "days"] {
                if let Some(v) = w.get(field) {
                    kept.insert(field.into(), v.clone());
                }
            }
            Value::Object(kept)
        })
        .collect();
    (!finished.is_empty()).then_some(finished)
}

/// Asks the planner for `plan`'s weeks on `today` (`/build-plan`), with the planning settings and the time zone, units
/// and thresholds in force written over them as in a solve (`solve::planner_settings`), so the goal check reads the
/// user's thresholds. `None` for a plan the planner doesn't build. Stores nothing.
pub async fn build(
    state: &AppState,
    user: &UserScope,
    plan: &Plan,
    planning: &Map<String, Value>,
    zone: &Zone,
    today: NaiveDate,
    finished_weeks: Option<Vec<Value>>,
) -> Result<Option<BuildPlanResponse>, SolveError> {
    let Some(goal) = plan.planner_goal() else { return Ok(None) };
    let zones = zones_repo::list(&state.db, user).await.map_err(|e| match e {
        ZonesError::Corrupt => SolveError::Corrupt,
        _ => SolveError::Database,
    })?;
    let settings = solve::planner_settings(&state.db, user, planning, zone, &zones, today).await?;
    let request = BuildPlanRequest { today: ymd(today), settings, goal, finished_weeks, starting_volume: None };
    Ok(Some(state.planner.build_plan(&request).await?))
}

/// The order plans' weeks are sent in: the primary first, then by whose goal comes first.
pub fn pick_order(p: &Plan) -> (bool, bool, Option<NaiveDate>, i64) {
    (p.priority != Priority::Primary, p.end_date.is_none(), p.end_date, p.created_at)
}

/// Runs the week solve for `user` at `now` (Unix milliseconds).
pub async fn run_at(state: &AppState, user: &UserScope, now: i64) -> Result<Report, JobError> {
    let pool = &state.db;
    let mut plans: Vec<Plan> =
        super::list(pool, user).await.map_err(plan_error)?.into_iter().filter(|p| p.status == Status::Active).collect();
    let planning = super::planning_settings(pool, user).await.map_err(plan_error)?;
    let zone = planning.time_zone.as_deref().and_then(Zone::get).unwrap_or_else(Zone::utc);
    let today = zone.local(DateTime::from_timestamp_millis(now).unwrap_or_default()).date();
    let monday = super::monday_of(today);
    let solved_ahead = solved_weeks::list(pool, user, &ymd(monday), "9999-12-31").await.map_err(|e| match e {
        solved_weeks::SolvedWeekError::Corrupt => JobError::new("corrupt"),
        solved_weeks::SolvedWeekError::Database(_) => JobError::DATABASE,
    })?;
    if plans.is_empty() && solved_ahead.is_empty() {
        return Ok(Report { outcome: Outcome::NothingToDo, built: Vec::new(), solved: Vec::new() });
    }

    // Build the weeks the planner builds and hasn't, or must build again. A goal the planner can't plan doesn't stop
    // the other plans; the run reports it at the end.
    let mut failure: Option<JobError> = None;
    let mut built = Vec::new();
    for plan in plans.iter_mut().filter(|p| p.buildable() && (p.weeks.is_none() || p.weeks_stale)) {
        let finished = if plan.weeks_stale { finished_weeks(plan, monday) } else { None };
        match build(state, user, plan, &planning.settings, &zone, today, finished).await {
            Ok(None) => {}
            Ok(Some(answer)) => {
                super::set_weeks(pool, user, &plan.id, &answer.weeks, answer.goal_check.as_ref())
                    .await
                    .map_err(plan_error)?;
                plan.weeks = Some(answer.weeks);
                plan.weeks_stale = false;
                plan.goal_check = answer.goal_check;
                built.push(plan.id.clone());
            }
            Err(SolveError::Planner(PlannerError::InvalidGoal)) => {
                tracing::warn!(code = PlannerError::InvalidGoal.code(), "a plan's weeks could not be built");
                failure.get_or_insert(JobError::new(PlannerError::InvalidGoal.code()));
            }
            Err(e) => {
                tracing::warn!(code = e.code(), "a plan's weeks could not be built");
                return Err(JobError::new(e.code()));
            }
        }
    }

    plans.sort_by_key(pick_order);
    let mut weeks = vec![monday, monday + TimeDelta::days(7)];
    for w in &solved_ahead {
        if let Ok(d) = NaiveDate::parse_from_str(&w.week_start, "%Y-%m-%d")
            && !weeks.contains(&d)
        {
            weeks.push(d);
        }
    }
    weeks.sort();

    let mut solved = Vec::new();
    for week_start in weeks {
        let stored = solved_ahead.iter().find(|w| w.week_start == ymd(week_start));
        let plan_week: Vec<Value> = plans.iter().filter_map(|p| p.week_plan(week_start)).collect();
        if plan_week.is_empty() && stored.is_none() {
            continue;
        }
        let input = WeekInput {
            week_start,
            zone: zone.clone(),
            now_ms: now,
            planning: planning.settings.clone(),
            plans: plan_week,
            // The week's edits and pins stay as the week was last solved with them, until the week view changes them.
            edits: stored.and_then(|w| w.edits.clone()),
            pins: stored.map(|w| w.pins.clone()).unwrap_or_default(),
            forecast: Vec::new(),
        };
        match solve::solve(pool, &state.planner, user, &input).await {
            Ok(_) => solved.push(week_start),
            Err(e) => {
                tracing::warn!(code = e.code(), "a week could not be solved");
                return Err(JobError::new(e.code()));
            }
        }
    }
    tracing::info!(built = built.len(), solved = solved.len(), "weeks solved");
    // The watch follows the solved weeks: the send runs next (it has nothing to do without intervals.icu).
    if !solved.is_empty() {
        crate::jobs::repo::request_run(pool, user, crate::send_workouts::job::KIND, now)
            .await
            .map_err(|_| JobError::DATABASE)?;
    }
    match failure {
        Some(e) => Err(e),
        None => Ok(Report { outcome: Outcome::Done, built, solved }),
    }
}
