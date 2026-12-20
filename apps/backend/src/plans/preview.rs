//! A plan before it is started (`POST /api/v1/plans/preview`, the setup flow's goal and review steps): the rules
//! applied to a copy of the user's plans ([`super::add`]), the weeks the planner would build for it (`/build-plan`, with
//! the goal time's realism check), and its first week solved with the user's other active plans (`/solve-week`), as
//! the week solve would. A dry run: nothing is stored, no job is asked for, and the time zone isn't recorded.

use chrono::{DateTime, NaiveDate, TimeDelta};
use serde::Serialize;
use serde_json::Value;

use super::progress::{self, Overview};
use super::{Added, NewPlan, Plan, PlanError, Status, job};
use crate::app::AppState;
use crate::load::{Intensity, placement_tss};
use crate::macrofactor::Zone;
use crate::planner::GoalCheck;
use crate::planner::solve::{self, SolveError, WeekInput};
use crate::scope::UserScope;
use crate::solved_weeks;

/// The id the previewed plan goes by in the dry run.
pub const PREVIEW_ID: &str = "preview";

/// Why a preview failed.
#[derive(Debug, thiserror::Error)]
pub enum PreviewError {
    #[error(transparent)]
    Plan(#[from] PlanError),
    #[error(transparent)]
    Solve(#[from] SolveError),
}

/// One session of the first week (`PlanPreviewSession`): placed on a day and time, or dropped by the solve.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Session {
    pub sport: String,
    pub name: String,
    pub minutes: u32,
    pub intensity: Intensity,
    pub key: bool,
    pub long: bool,
    /// The day, 0 (Monday) to 6 (Sunday); absent for a dropped session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub day: Option<u8>,
    /// The local start, `HH:MM`; absent for a dropped session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    /// Its projected training stress, rounded (`load::placement_tss`).
    pub tss: u32,
    /// Why the solve dropped it, in plain words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dropped: Option<String>,
}

/// The plan's first week that isn't over, solved with the other active plans (`PlanPreviewWeek`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FirstWeek {
    pub start_date: NaiveDate,
    /// The plan's sessions, the placed ones by day and time, then the dropped ones.
    pub sessions: Vec<Session>,
    /// The placed sessions' minutes and training stress.
    pub minutes: u32,
    pub tss: u32,
}

/// What the preview found.
#[derive(Debug, Clone, PartialEq)]
pub struct Preview {
    /// The plan as it would be: the new one, or the plan of its sport it would be merged into.
    pub plan: Plan,
    /// It would be merged into `plan` rather than created.
    pub merged: bool,
    pub overview: Option<Overview>,
    pub goal_check: Option<GoalCheck>,
    pub first_week: Option<FirstWeek>,
}

fn session(value: &Value) -> Option<(String, String, u32, Intensity, bool, bool)> {
    let intensity = serde_json::from_value(value.get("intensity")?.clone()).unwrap_or_default();
    Some((
        value.get("sport")?.as_str()?.to_owned(),
        value.get("name")?.as_str()?.to_owned(),
        u32::try_from(value.get("minutes")?.as_u64()?).ok()?,
        intensity,
        value.get("key").and_then(Value::as_bool).unwrap_or(false),
        value.get("long").and_then(Value::as_bool).unwrap_or(false),
    ))
}

/// A placement's session, day, time and minutes (the window's and its commute legs').
fn placed(p: &Value) -> Option<Session> {
    let (sport, name, _, intensity, key, long) = session(p.get("session")?)?;
    let legs: u64 = p
        .get("legs")
        .and_then(Value::as_array)
        .map(|legs| legs.iter().filter_map(|l| l.get("minutes").and_then(Value::as_u64)).sum())
        .unwrap_or(0);
    let minutes = u32::try_from(p.get("minutes")?.as_u64()? + legs).ok()?;
    Some(Session {
        sport,
        name,
        minutes,
        intensity,
        key,
        long,
        day: u8::try_from(p.get("day")?.as_u64()?).ok(),
        start: p.get("start").and_then(Value::as_str).map(str::to_owned),
        tss: placement_tss(f64::from(minutes), intensity).round() as u32,
        dropped: None,
    })
}

/// Previews `new` for `user` at `now_ms` on the clock of `zone`: the rules (a plan of the same sport refuses it unless
/// `merge`), its weeks and goal check, and its first week solved. A plan the planner doesn't build has no weeks.
pub async fn preview(
    state: &AppState,
    user: &UserScope,
    new: NewPlan,
    merge: bool,
    zone: &Zone,
    now_ms: i64,
) -> Result<Preview, PreviewError> {
    let pool = &state.db;
    let today = zone.local(DateTime::from_timestamp_millis(now_ms).unwrap_or_default()).date();
    let mut plans = super::list(pool, user).await?;
    let added = super::add(&mut plans, PREVIEW_ID.to_owned(), new, merge, today, now_ms).map_err(PlanError::Rule)?;
    let (index, merged) = match added {
        Added::Created(i) => (i, false),
        Added::Merged(i) => (i, true),
    };
    let planning = super::planning_settings(pool, user).await?;

    // The weeks: built for the new plan, or again for a plan whose goal the merge changed; a plan already built keeps
    // its own.
    if plans[index].weeks.is_none()
        && let Some(answer) = job::build(state, user, &plans[index], &planning.settings, zone, today, None).await?
    {
        plans[index].weeks = Some(answer.weeks);
        plans[index].goal_check = answer.goal_check;
    }
    let plan = &plans[index];
    let overview = plan.weeks.as_deref().and_then(|w| progress::overview(w, today));

    // The first week that isn't over, solved with every active plan's week then, as the week solve would.
    let first = overview
        .as_ref()
        .and_then(|o| o.weeks.iter().find(|w| w.start_date + TimeDelta::days(6) >= today))
        .map(|w| w.start_date);
    let mut first_week = None;
    if let Some(monday) = first
        && plan.status == Status::Active
    {
        let mut active: Vec<&Plan> = plans.iter().filter(|p| p.status == Status::Active).collect();
        active.sort_by_key(|p| job::pick_order(p));
        let stored =
            solved_weeks::get(pool, user, &monday.format("%Y-%m-%d").to_string()).await.map_err(SolveError::from)?;
        let input = WeekInput {
            week_start: monday,
            zone: zone.clone(),
            now_ms,
            planning: planning.settings.clone(),
            plans: active.iter().filter_map(|p| p.week_plan(monday)).collect(),
            edits: stored.as_ref().and_then(|w| w.edits.clone()),
            pins: stored.map(|w| w.pins).unwrap_or_default(),
            forecast: Vec::new(),
        };
        let request = solve::request(pool, user, &input).await?;
        let solution = state.planner.solve_week(&request).await.map_err(SolveError::from)?;
        let mine = |id: Option<&str>| id == Some(plan.id.as_str());
        let mut sessions: Vec<Session> = solution
            .placements
            .iter()
            .filter(|p| mine(p.get("plan_id").and_then(Value::as_str)))
            .filter_map(placed)
            .collect();
        sessions.sort_by(|a, b| (a.day, &a.start).cmp(&(b.day, &b.start)));
        let minutes = sessions.iter().map(|s| s.minutes).sum();
        let tss = sessions.iter().map(|s| s.tss).sum();
        for d in solution.dropped.iter().filter(|d| mine(d.plan_id.as_deref())) {
            if let Some((sport, name, minutes, intensity, key, long)) = session(&d.session) {
                sessions.push(Session {
                    sport,
                    name,
                    minutes,
                    intensity,
                    key,
                    long,
                    day: None,
                    start: None,
                    tss: placement_tss(f64::from(minutes), intensity).round() as u32,
                    dropped: Some(d.reason.clone()),
                });
            }
        }
        first_week = Some(FirstWeek { start_date: monday, sessions, minutes, tss });
    }
    tracing::info!(merged, built = overview.is_some(), solved = first_week.is_some(), "plan previewed");
    Ok(Preview { goal_check: plan.goal_check.clone(), plan: plan.clone(), merged, overview, first_week })
}
