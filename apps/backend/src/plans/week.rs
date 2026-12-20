//! `GET /api/v1/plan-weeks/{week_start}` (`contracts/openapi.yaml`, `PlanWeekView`): a solved week as the screens
//! read it (plans.md, "The week as the app reads it"). The week's sessions on one calendar, each tagged with its
//! plan, the sessions dropped and the plan that gave each up, the trade-offs, and each plan's share of the planned
//! load.
//!
//! It reads the week's last solve ([`crate::solved_weeks`]), stored as the planner answered it, and turns the planner's
//! JSON (`contracts/planner.yaml`, `SolveWeekResponse`) into the API's shape, so the app never depends on the internal
//! contract. The workout targets are the planner's: written at the solve in the user's units and the zones in force,
//! and written again at the next solve, which a change of units or zones asks for.
//!
//! A session's load is its projected TSS from its minutes and intensity ([`load::placement_tss`]), rounded as the
//! screens show it; a plan's and the week's load are the sums of their sessions'. The week's load budget is the
//! planner's (`multi_plan.budget`), rounded, and the week is within it when its planned load is at most the rounded
//! budget. Nothing of a week is logged.

use axum::Json;
use axum::extract::{Extension, Path, State};
use chrono::{Datelike, NaiveDate, TimeDelta, Weekday};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Plan, PlanSport, Priority};
use crate::app::AppState;
use crate::auth::AuthUser;
use crate::error::{ApiError, FieldError};
use crate::instant::rfc3339;
use crate::load::{self, Intensity};
use crate::request_id::RequestId;
use crate::send_workouts::session::{SessionWatch, watch_of};
use crate::solved_weeks::{self, SolvedWeek, SolvedWeekError};

/// A solved week, as the screens read it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlanWeekView {
    pub week_start: NaiveDate,
    pub solved_at: String,
    /// The week's planned load, TSS: the sum of its sessions'.
    pub tss: i64,
    /// The week's load budget; `None` when the load before it set none, or the solve didn't report it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget: Option<WeekBudgetView>,
    pub plans: Vec<WeekPlanView>,
    /// By day, then start.
    pub sessions: Vec<PlannedSessionView>,
    pub dropped: Vec<DroppedSessionView>,
    pub trade_offs: Vec<String>,
    pub not_kept: Vec<NotKeptView>,
}

/// The week's load budget (`PlanWeekBudget`), as the screens show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct WeekBudgetView {
    /// TSS, rounded.
    pub tss: i64,
    /// Fitness going into the week, rounded.
    pub fitness: i64,
    /// Whether the week's planned load is at most the budget.
    pub within: bool,
}

/// One plan the week was solved with.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WeekPlanView {
    pub plan_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub priority: Priority,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sport: Option<PlanSport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    /// The week's number in the plan, from 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub week: Option<u32>,
    /// How many weeks the plan has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weeks: Option<u32>,
    pub recovery: bool,
    pub race_week: bool,
    /// The plan's planned load this week, TSS.
    pub tss: i64,
}

/// A placed session.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlannedSessionView {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_id: Option<String>,
    pub name: String,
    pub sport: String,
    pub intensity: Intensity,
    pub date: NaiveDate,
    pub weekday: u32,
    pub start: String,
    pub window: String,
    /// The session's minutes, its commute legs included.
    pub minutes: u32,
    pub tss: i64,
    pub key: bool,
    pub long: bool,
    pub test: bool,
    pub indoor: bool,
    pub commute: bool,
    pub away: bool,
    pub shortened: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark_from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weather_change: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trade_off: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swapped_from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workout: Option<Workout>,
    /// What intervals.icu holds of it; `None` when nothing of it was sent or tried.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub watch: Option<SessionWatch>,
}

/// A session no day could hold.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DroppedSessionView {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_id: Option<String>,
    pub name: String,
    pub sport: String,
    pub intensity: Intensity,
    pub minutes: u32,
    pub tss: i64,
    pub key: bool,
    pub long: bool,
    pub reason: String,
}

/// A pin the solve couldn't keep.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NotKeptView {
    pub session_id: String,
    pub reason: String,
}

/// A placed session's workout, as the planner described it (`Workout` in `contracts/planner.yaml`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Workout {
    pub summary: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub basis: String,
    pub minutes: u32,
    pub steps: Vec<WorkoutStep>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkoutStep {
    pub part: String,
    pub sport: String,
    pub what: String,
    pub target: String,
    pub zone: String,
    pub main: bool,
}

// The planner's JSON, as much of it as the view reads.

#[derive(Deserialize)]
struct RawSession {
    id: String,
    sport: String,
    name: String,
    minutes: u32,
    #[serde(default = "easy")]
    intensity: Intensity,
    #[serde(default)]
    key: bool,
    #[serde(default)]
    long: bool,
    #[serde(default)]
    test: bool,
    #[serde(default)]
    trade_off: String,
    #[serde(default)]
    swapped_from: String,
}

/// tri-planner's `plan.Session` is easy unless it says otherwise.
fn easy() -> Intensity {
    Intensity::Easy
}

#[derive(Deserialize)]
struct RawLeg {
    minutes: u32,
}

#[derive(Deserialize)]
struct RawPlacement {
    session: RawSession,
    day: u32,
    window: String,
    start: String,
    minutes: u32,
    indoor: bool,
    shortened: bool,
    #[serde(default)]
    legs: Vec<RawLeg>,
    #[serde(default)]
    plan_id: Option<String>,
    #[serde(default)]
    away: bool,
    #[serde(default)]
    place: Option<String>,
    #[serde(default)]
    mark: Option<String>,
    #[serde(default)]
    mark_from: Option<String>,
    #[serde(default)]
    weather_change: Option<String>,
    #[serde(default)]
    workout: Option<Workout>,
}

#[derive(Deserialize)]
struct RawWeekPlan {
    plan_id: String,
    #[serde(default)]
    priority: Option<Priority>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    week: Option<RawPlanWeek>,
}

#[derive(Deserialize)]
struct RawPlanWeek {
    #[serde(default)]
    index: Option<u32>,
    #[serde(default)]
    phase: Option<String>,
    #[serde(default)]
    recovery: bool,
    #[serde(default)]
    race_week: bool,
}

/// The stored week couldn't be read as the planner's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Corrupt;

fn parse<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T, Corrupt> {
    T::deserialize(value).map_err(|_| Corrupt)
}

fn tss(minutes: u32, intensity: Intensity) -> i64 {
    load::placement_tss(f64::from(minutes), intensity).round() as i64
}

fn non_empty(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

/// The view of `week`, with the user's `plans` (any status) naming the plans it was solved with.
pub fn view(week: &SolvedWeek, plans: &[Plan]) -> Result<PlanWeekView, Corrupt> {
    let monday = NaiveDate::parse_from_str(&week.week_start, "%Y-%m-%d").map_err(|_| Corrupt)?;
    let mut sessions = Vec::with_capacity(week.solution.placements.len());
    for value in &week.solution.placements {
        let p: RawPlacement = parse(value)?;
        if p.day > 6 {
            return Err(Corrupt);
        }
        let minutes = p.minutes + p.legs.iter().map(|l| l.minutes).sum::<u32>();
        let s = p.session;
        sessions.push(PlannedSessionView {
            tss: tss(minutes, s.intensity),
            id: s.id,
            plan_id: p.plan_id,
            name: s.name,
            sport: s.sport,
            intensity: s.intensity,
            date: monday + TimeDelta::days(i64::from(p.day)),
            weekday: p.day,
            start: p.start,
            window: p.window,
            minutes,
            key: s.key,
            long: s.long,
            test: s.test,
            indoor: p.indoor,
            commute: !p.legs.is_empty(),
            away: p.away,
            shortened: p.shortened,
            place: p.place,
            mark: p.mark,
            mark_from: p.mark_from,
            weather_change: p.weather_change,
            trade_off: non_empty(s.trade_off),
            swapped_from: non_empty(s.swapped_from),
            workout: p.workout,
            watch: None,
        });
    }
    sessions.sort_by(|a, b| (a.weekday, &a.start).cmp(&(b.weekday, &b.start)));

    let mut dropped = Vec::with_capacity(week.solution.dropped.len());
    for d in &week.solution.dropped {
        let s: RawSession = parse(&d.session)?;
        dropped.push(DroppedSessionView {
            tss: tss(s.minutes, s.intensity),
            id: s.id,
            plan_id: d.plan_id.clone(),
            name: s.name,
            sport: s.sport,
            intensity: s.intensity,
            minutes: s.minutes,
            key: s.key,
            long: s.long,
            reason: d.reason.clone(),
        });
    }

    let mut week_plans = Vec::with_capacity(week.plans.len());
    for (i, value) in week.plans.iter().enumerate() {
        let raw: RawWeekPlan = parse(value)?;
        let stored = plans.iter().find(|p| p.id == raw.plan_id);
        let plan_week = raw.week.unwrap_or(RawPlanWeek { index: None, phase: None, recovery: false, race_week: false });
        // The planner's rule: with no plan marked primary, the first sent is.
        let first_is_primary = !week.plans.iter().any(|p| p.get("priority") == Some(&Value::from("primary")));
        let priority =
            raw.priority.unwrap_or(if i == 0 && first_is_primary { Priority::Primary } else { Priority::Secondary });
        let plan_tss = sessions.iter().filter(|s| s.plan_id.as_deref() == Some(&raw.plan_id)).map(|s| s.tss).sum();
        week_plans.push(WeekPlanView {
            name: stored.map(|p| p.name.clone()).or(raw.name),
            sport: stored.map(|p| p.sport),
            weeks: stored.and_then(|p| p.weeks.as_ref()).map(|w| w.len() as u32),
            plan_id: raw.plan_id,
            priority,
            phase: plan_week.phase,
            week: plan_week.index.map(|i| i + 1),
            recovery: plan_week.recovery,
            race_week: plan_week.race_week,
            tss: plan_tss,
        });
    }

    let week_tss = sessions.iter().map(|s| s.tss).sum();
    let budget = week.solution.budget.map(|b| {
        let budget_tss = b.tss.max(0.0).round() as i64;
        WeekBudgetView { tss: budget_tss, fitness: b.fitness.max(0.0).round() as i64, within: week_tss <= budget_tss }
    });

    Ok(PlanWeekView {
        week_start: monday,
        solved_at: rfc3339(week.solved_at),
        tss: week_tss,
        budget,
        plans: week_plans,
        sessions,
        dropped,
        trade_offs: week.solution.trade_offs.clone(),
        not_kept: week
            .solution
            .not_kept
            .iter()
            .map(|(id, reason)| NotKeptView { session_id: id.clone(), reason: reason.clone() })
            .collect(),
    })
}

/// `GET /api/v1/plan-weeks/{week_start}`: the user's solved week starting that Monday; `404` when it wasn't solved.
pub async fn get_plan_week(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(week_start): Path<String>,
) -> Result<Json<PlanWeekView>, ApiError> {
    let monday =
        NaiveDate::parse_from_str(&week_start, "%Y-%m-%d").ok().filter(|d| d.weekday() == Weekday::Mon).ok_or_else(
            || ApiError::invalid_request(vec![FieldError::new("week_start", "Give a Monday as YYYY-MM-DD.")], &id),
        )?;
    let week =
        solved_weeks::get(&state.db, &auth.scope, &monday.format("%Y-%m-%d").to_string()).await.map_err(|e| {
            let kind = match e {
                SolvedWeekError::Database(_) => "database",
                SolvedWeekError::Corrupt => "corrupt",
            };
            tracing::error!(kind, "a solved week could not be read");
            ApiError::internal(&id)
        })?;
    let Some(week) = week else { return Err(ApiError::not_found(&id)) };
    let plans = super::list(&state.db, &auth.scope).await.map_err(|_| {
        tracing::error!(kind = "plans", "the plans of a solved week could not be read");
        ApiError::internal(&id)
    })?;
    let mut view = view(&week, &plans).map_err(|Corrupt| {
        tracing::error!(kind = "corrupt", "a solved week could not be read");
        ApiError::internal(&id)
    })?;
    let sent = crate::send_workouts::repo::sent(&state.db, &auth.scope).await.map_err(|_| {
        tracing::error!(kind = "sent", "the workouts sent of a solved week could not be read");
        ApiError::internal(&id)
    })?;
    for s in &mut view.sessions {
        s.watch = watch_of(&sent, monday, &s.id);
    }
    Ok(Json(view))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::planner::{LoadBudget, SolveWeekResponse};

    fn two_plans() -> SolvedWeek {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../contracts/fixtures/planner/solve-week/two_plans.json");
        let case: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        SolvedWeek {
            week_start: case["input"]["week_start"].as_str().unwrap().to_owned(),
            plans: case["input"]["plans"].as_array().unwrap().clone(),
            edits: None,
            pins: vec![],
            solution: serde_json::from_value(case["output"].clone()).unwrap(),
            solved_today: "2031-03-03".into(),
            solved_now: "06:00".into(),
            solved_at: 1_000,
        }
    }

    #[test]
    fn every_plans_sessions_go_on_one_calendar_with_their_plan_and_load() {
        let week = two_plans();
        let view = view(&week, &[]).unwrap();
        assert_eq!(view.week_start.to_string(), week.week_start);
        assert_eq!(view.solved_at, "1970-01-01T00:00:01Z");
        assert_eq!(view.sessions.len(), week.solution.placements.len());
        // By day, then start; each on its date.
        for pair in view.sessions.windows(2) {
            assert!((pair[0].weekday, &pair[0].start) <= (pair[1].weekday, &pair[1].start));
        }
        for s in &view.sessions {
            assert_eq!(s.date, view.week_start + TimeDelta::days(i64::from(s.weekday)));
            assert_eq!(s.tss, tss(s.minutes, s.intensity));
            assert!(s.plan_id.is_some(), "{}", s.id);
        }
        assert!(view.sessions.iter().all(|s| s.workout.as_ref().is_some_and(|w| !w.steps.is_empty())));

        // The plans: the primary first, unnamed without a stored plan, the secondary named by the solve.
        let names: Vec<_> = view.plans.iter().map(|p| (p.plan_id.as_str(), p.name.as_deref(), p.priority)).collect();
        assert_eq!(
            names,
            [("plan-1", None, Priority::Primary), ("plan-2", Some("Harbour Sprint"), Priority::Secondary)]
        );
        assert_eq!(view.plans[0].phase.as_deref(), Some("Base"));
        assert_eq!(view.plans[0].week, Some(3));
        assert_eq!(view.plans[0].weeks, None);
        // Each plan's share adds up to the week.
        assert!(view.plans.iter().all(|p| p.tss > 0));
        assert_eq!(view.plans.iter().map(|p| p.tss).sum::<i64>(), view.tss);

        // The secondary plan gave up its sessions, and says so.
        assert!(!view.dropped.is_empty());
        for d in &view.dropped {
            assert_eq!(d.plan_id.as_deref(), Some("plan-2"));
            assert_eq!(d.tss, tss(d.minutes, d.intensity));
        }
        assert!(view.dropped[0].reason.starts_with("Harbour Sprint gave this up."));
        assert_eq!(view.trade_offs, week.solution.trade_offs);

        // The load budget the planner set from the weeks before, rounded, with the week's load against it.
        let budget = view.budget.unwrap();
        assert_eq!((budget.tss, budget.fitness), (410, 45));
        assert_eq!(budget.within, view.tss <= 410);
    }

    #[test]
    fn the_load_budget_is_rounded_and_says_whether_the_week_is_within_it() {
        let mut week = two_plans();
        let planned = view(&week, &[]).unwrap().tss;
        week.solution.budget = Some(LoadBudget { fitness: 38.4, tss: planned as f64 - 0.6 });
        let budget = view(&week, &[]).unwrap().budget.unwrap();
        assert_eq!((budget.tss, budget.fitness, budget.within), (planned - 1, 38, false));
        week.solution.budget = Some(LoadBudget { fitness: 38.6, tss: planned as f64 - 0.4 });
        let budget = view(&week, &[]).unwrap().budget.unwrap();
        assert_eq!((budget.tss, budget.fitness, budget.within), (planned, 39, true));
        // A week solved before the planner reported a budget, or with too little load before it: none, and absent.
        week.solution.budget = None;
        let view = view(&week, &[]).unwrap();
        assert_eq!(view.budget, None);
        assert!(serde_json::to_value(&view).unwrap().get("budget").is_none());
    }

    #[test]
    fn commute_legs_count_in_the_minutes_and_empty_texts_are_left_out() {
        let mut week = two_plans();
        week.plans = vec![];
        week.solution = serde_json::from_value::<SolveWeekResponse>(json!({
            "week_start": week.week_start, "fixed": [], "decisions": [], "cost": 0, "optimal": true,
            "trade_offs": [], "not_kept": { "run-9": "Invented reason." },
            "dropped": [],
            "placements": [{
                "session": { "id": "run-9", "sport": "run", "name": "Invented commute run", "minutes": 40,
                             "trade_off": "", "swapped_from": "" },
                "day": 6, "window": "Commute", "start": "07:30", "minutes": 0, "indoor": false, "shortened": false,
                "legs": [{ "direction": "to_work", "start": "07:30", "minutes": 25 },
                         { "direction": "home", "start": "17:30", "minutes": 20 }],
                "plan_id": null, "mark": "Moved", "mark_from": "Tue",
            }],
        }))
        .unwrap();
        let view = view(&week, &[]).unwrap();
        let s = &view.sessions[0];
        assert_eq!((s.minutes, s.commute, s.intensity, s.weekday), (45, true, Intensity::Easy, 6));
        assert_eq!(s.date.to_string(), "2027-02-21");
        assert_eq!(s.tss, 32, "45 easy minutes: 0.75 h × 0.65² × 100");
        assert_eq!((s.mark.as_deref(), s.mark_from.as_deref()), (Some("Moved"), Some("Tue")));
        let json = serde_json::to_value(s).unwrap();
        for absent in ["plan_id", "trade_off", "swapped_from", "workout", "place"] {
            assert!(json.get(absent).is_none(), "{absent}: {json}");
        }
        assert_eq!(view.tss, 32);
        assert_eq!(view.not_kept, [NotKeptView { session_id: "run-9".into(), reason: "Invented reason.".into() }]);
    }

    #[test]
    fn a_placement_the_view_cant_read_is_corrupt() {
        let mut week = two_plans();
        week.solution.placements[0]["day"] = json!(9);
        assert_eq!(view(&week, &[]), Err(Corrupt));
        let mut week = two_plans();
        week.solution.placements[0]["session"] = json!("invented");
        assert_eq!(view(&week, &[]), Err(Corrupt));
    }
}
