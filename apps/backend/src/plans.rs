//! Each user's training plans (`docs/pulse/plans.md`, "Concepts" and "Several plans at once"), in `plans`, and their
//! planning settings, in `planning_settings`.
//!
//! - **A plan** has a goal type ([`GoalType`]: an event, a performance or a habit), a sport ([`PlanSport`]: running,
//!   cycling or a triathlon, which covers all three), a start date, an end date (the event's date, the date a
//!   performance is aimed for, or none) and a [`Priority`].
//! - **Several at once.** While any plan is active, exactly one active plan is primary ([`normalize`]): making one
//!   primary makes the other secondary; pausing or ending the primary makes the active plan whose goal comes first the
//!   primary. A paused or ended plan is secondary.
//! - **One plan per sport.** A new plan whose sport overlaps a plan that is active or paused is refused
//!   ([`RuleError::SameSport`]) unless the request asks to merge it ([`add`]): two plans of one sport become one, with
//!   the earlier goal as the plan's and the other as a secondary target; a running or cycling plan alongside a
//!   triathlon becomes a secondary target inside it; a triathlon plan takes in the running and cycling plans already
//!   there, which end.
//! - **Weeks.** A triathlon plan's weeks, and a running plan's with a template ([`RunTemplate`]), are built by
//!   `pulse-planner` (`/build-plan`) and stored with it; cycling plans have none until their catalogue comes. Every
//!   change that moves the weeks ahead (a plan added, merged, paused, resumed or ended, a priority, the planning
//!   settings) asks for the week solve ([`job`]); past weeks keep what was planned.
//!
//! The rules ([`add`], [`change`], [`normalize`]) are pure functions over the user's plans; the repository functions
//! read the plans, apply them and write what changed in one transaction. Every public function that reaches the
//! database takes the [`UserScope`] whose plans it reads or writes, and every query is scoped to it.

pub mod adapt;
pub mod handlers;
pub mod job;
pub mod moves;
pub mod preview;
pub mod progress;
pub mod week;

use chrono::{Datelike, NaiveDate, TimeDelta};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::AnyPool;

use crate::db;
pub use crate::planner::GoalCheck;
use crate::scope::UserScope;

/// A plan's sport. A triathlon plan covers swimming, cycling and running; swimming plans on their own are out of scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanSport {
    Run,
    Bike,
    Triathlon,
}

impl PlanSport {
    /// The sports its sessions are in, as the planner names them.
    pub fn sports(self) -> &'static [&'static str] {
        match self {
            PlanSport::Run => &["run"],
            PlanSport::Bike => &["bike"],
            PlanSport::Triathlon => &["swim", "bike", "run"],
        }
    }

    /// Whether a plan of this sport and one of `other` would train the same sport.
    pub fn overlaps(self, other: PlanSport) -> bool {
        self.sports().iter().any(|s| other.sports().contains(s))
    }
}

/// What a plan aims for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalType {
    /// A race on a date, optionally with a target time. Phases are counted back from it.
    Event,
    /// A number to reach, by a date or as soon as possible.
    Performance,
    /// A routine to keep or build: runs a week, distance or hours a week.
    Habit,
}

/// Which plan's key sessions go first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    Primary,
    Secondary,
}

/// Whether a plan is running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Active,
    Paused,
    /// Ended by the user, or merged into another plan. Final.
    Ended,
}

/// A triathlon's distance, as tri-planner names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RaceType {
    #[serde(rename = "sprint")]
    Sprint,
    #[serde(rename = "olympic")]
    Olympic,
    #[serde(rename = "70.3")]
    Half,
    #[serde(rename = "ironman")]
    Ironman,
    /// Its legs in `custom_legs_km`.
    #[serde(rename = "custom")]
    Custom,
}

/// What a performance plan measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    /// A time over a distance (`distance_km`, `target_seconds`): a 5K time.
    RaceTime,
    /// Functional threshold power (`target_watts`). Cycling.
    Ftp,
    /// Threshold pace (`target_pace_s_per_km`). Running.
    ThresholdPace,
}

/// A custom triathlon's legs, in kilometres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Legs {
    pub swim: f64,
    pub bike: f64,
    pub run: f64,
}

/// A running plan's template from the planner's catalogue (`RunGoal.template` in `contracts/planner.yaml`; plans.md,
/// "Running plans (catalogue)").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunTemplate {
    #[serde(rename = "start-running")]
    StartRunning,
    /// A first 5 km or 10 km.
    #[serde(rename = "5k-10k")]
    FirstRace,
    /// A 5 km or 10 km personal best.
    #[serde(rename = "personal-best")]
    PersonalBest,
    #[serde(rename = "half-marathon")]
    HalfMarathon,
    #[serde(rename = "marathon")]
    Marathon,
    #[serde(rename = "base-building")]
    BaseBuilding,
    #[serde(rename = "return-to-running")]
    ReturnToRunning,
}

impl RunTemplate {
    /// The goal types it takes (tri-planner's `running.Template.goals`).
    pub fn goal_types(self) -> &'static [GoalType] {
        match self {
            RunTemplate::StartRunning | RunTemplate::BaseBuilding | RunTemplate::ReturnToRunning => &[GoalType::Habit],
            RunTemplate::FirstRace => &[GoalType::Event, GoalType::Habit],
            RunTemplate::PersonalBest => &[GoalType::Performance, GoalType::Event],
            RunTemplate::HalfMarathon | RunTemplate::Marathon => &[GoalType::Event],
        }
    }

    /// Its fewest and most weeks with an end date, the last week included (`running.Template.weeks`).
    pub const fn weeks(self) -> (i64, i64) {
        match self {
            RunTemplate::StartRunning => (8, 10),
            RunTemplate::FirstRace => (6, 10),
            RunTemplate::PersonalBest => (8, 12),
            RunTemplate::HalfMarathon => (10, 16),
            RunTemplate::Marathon => (14, 20),
            RunTemplate::BaseBuilding => (4, 52),
            RunTemplate::ReturnToRunning => (4, 8),
        }
    }

    /// The goal fields it reads besides the runs a week, the long-run day and a recent race, which every template reads
    /// (the template table in `RunGoal`'s description). An event's name comes with an event goal.
    pub fn reads(self) -> &'static [&'static str] {
        match self {
            RunTemplate::StartRunning => &["run_minutes"],
            RunTemplate::FirstRace => &["distance_km", "target_seconds"],
            RunTemplate::PersonalBest => &["distance_km", "target_seconds"],
            RunTemplate::HalfMarathon => &["target_seconds"],
            RunTemplate::Marathon => &["target_seconds", "weekly_distance_km"],
            RunTemplate::BaseBuilding => &["weekly_distance_km"],
            RunTemplate::ReturnToRunning => &["weeks_off"],
        }
    }
}

/// A recent race or time trial a running plan reads its paces from while there is no threshold pace.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecentRace {
    pub distance_km: f64,
    pub seconds: i64,
}

/// A plan's goal: the fields its goal type uses (or, for a running plan with a template, the template's), every other
/// one absent. Stored as JSON (`PlanGoal`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Goal {
    /// A running plan's template: the planner builds its weeks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<RunTemplate>,
    /// An event's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_name: Option<String>,
    /// A triathlon's distance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub race_type: Option<RaceType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_legs_km: Option<Legs>,
    /// A running or cycling event's distance, or a race time's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance_km: Option<f64>,
    /// The finish time aimed for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_seconds: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metric: Option<Metric>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_watts: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_pace_s_per_km: Option<i64>,
    /// A habit's sessions a week; a running template's runs a week.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sessions_per_week: Option<i64>,
    /// A habit's weekly distance; the marathon's peak or the distance base building builds to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weekly_distance_km: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weekly_hours: Option<f64>,
    /// A running template's long-run day, 0 for Monday to 6 for Sunday.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub long_run_day: Option<i64>,
    /// Start running's minutes the runner can run without stopping now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_minutes: Option<i64>,
    /// Return to running's weeks without running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weeks_off: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recent_race: Option<RecentRace>,
}

/// The goal of a plan merged into another one: a secondary target of that plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub name: String,
    pub sport: PlanSport,
    pub goal_type: GoalType,
    pub goal: Goal,
    pub start_date: NaiveDate,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_date: Option<NaiveDate>,
}

/// One plan.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub id: String,
    pub name: String,
    pub sport: PlanSport,
    pub goal_type: GoalType,
    pub goal: Goal,
    /// The goals merged into it, its secondary targets.
    pub targets: Vec<Target>,
    pub start_date: NaiveDate,
    /// The event's date, the date a performance is aimed for; none for an open-ended plan.
    pub end_date: Option<NaiveDate>,
    pub priority: Priority,
    pub status: Status,
    pub ended_on: Option<NaiveDate>,
    /// The plan it was merged into, when that is how it ended.
    pub merged_into: Option<String>,
    /// Its weeks as `/build-plan` answered them (`PlanWeek`s), when built.
    pub weeks: Option<Vec<Value>>,
    /// The planning settings changed since the weeks were built: the weeks from this one on are built again.
    pub weeks_stale: bool,
    /// The goal time's realism check `/build-plan` answered with the weeks, as of when they were built.
    pub goal_check: Option<GoalCheck>,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Plan {
    /// Its goal as a secondary target of another plan.
    fn as_target(&self) -> Target {
        Target {
            name: self.name.clone(),
            sport: self.sport,
            goal_type: self.goal_type,
            goal: self.goal.clone(),
            start_date: self.start_date,
            end_date: self.end_date,
        }
    }

    /// Whether the planner can build its weeks: a triathlon race, or a running plan with a template (cycling plans
    /// until their catalogue comes have none).
    pub fn buildable(&self) -> bool {
        match self.sport {
            PlanSport::Triathlon => self.goal_type == GoalType::Event,
            PlanSport::Run => self.goal.template.is_some(),
            PlanSport::Bike => false,
        }
    }

    /// Its goal as the planner contract's `Goal`, for a plan the planner builds: a triathlon's `race`, a running
    /// plan's `run`.
    pub fn planner_goal(&self) -> Option<Value> {
        if !self.buildable() {
            return None;
        }
        if self.sport == PlanSport::Run {
            return self.run_goal();
        }
        let race_type = serde_json::to_value(self.goal.race_type?).ok()?;
        let mut goal = Map::new();
        goal.insert("kind".into(), json!("race"));
        goal.insert("race_type".into(), race_type);
        goal.insert("race_date".into(), json!(ymd(self.end_date?)));
        goal.insert("plan_start".into(), json!(ymd(self.start_date)));
        goal.insert("goal_seconds".into(), json!(self.goal.target_seconds));
        if let Some(name) = &self.goal.event_name {
            goal.insert("race_name".into(), json!(name));
        }
        if let Some(legs) = self.goal.custom_legs_km {
            goal.insert("custom_legs_km".into(), json!({ "swim": legs.swim, "bike": legs.bike, "run": legs.run }));
        }
        Some(Value::Object(goal))
    }

    /// A running plan's `RunGoal`: its template and inputs, an event's date as the race's, any other end date as the
    /// plan's last day.
    fn run_goal(&self) -> Option<Value> {
        let g = &self.goal;
        let mut goal = Map::new();
        goal.insert("kind".into(), json!("run"));
        goal.insert("template".into(), serde_json::to_value(g.template?).ok()?);
        goal.insert("plan_start".into(), json!(ymd(self.start_date)));
        if let Some(end) = self.end_date {
            let field = if self.goal_type == GoalType::Event { "race_date" } else { "end_date" };
            goal.insert(field.into(), json!(ymd(end)));
        }
        let mut put = |field: &str, value: Option<Value>| {
            if let Some(v) = value {
                goal.insert(field.into(), v);
            }
        };
        put("race_name", g.event_name.as_ref().filter(|_| self.goal_type == GoalType::Event).map(|n| json!(n)));
        put("goal_seconds", g.target_seconds.map(|v| json!(v)));
        put("distance_km", g.distance_km.map(|v| json!(v)));
        put("days_per_week", g.sessions_per_week.map(|v| json!(v)));
        put("long_run_day", g.long_run_day.map(|v| json!(v)));
        put("weekly_km", g.weekly_distance_km.map(|v| json!(v)));
        put("run_minutes", g.run_minutes.map(|v| json!(v)));
        put("weeks_off", g.weeks_off.map(|v| json!(v)));
        put("recent_race", g.recent_race.map(|r| json!({ "distance_km": r.distance_km, "seconds": r.seconds })));
        Some(Value::Object(goal))
    }

    /// Its week starting `monday`, as `/solve-week` takes it (`WeekPlan`): without the sessions and the `past` flag
    /// that only `/build-plan` answers with.
    pub fn week_plan(&self, monday: NaiveDate) -> Option<Value> {
        let start = ymd(monday);
        let week = self.weeks.as_ref()?.iter().find(|w| w.get("start").and_then(Value::as_str) == Some(&start))?;
        let mut week = week.as_object()?.clone();
        week.remove("sessions");
        week.remove("past");
        Some(json!({
            "plan_id": self.id,
            "priority": self.priority,
            "name": self.name,
            "goal": self.planner_goal(),
            "week": week,
        }))
    }
}

/// A plan as the user asks for it.
#[derive(Debug, Clone, PartialEq)]
pub struct NewPlan {
    pub name: String,
    pub sport: PlanSport,
    pub goal_type: GoalType,
    pub goal: Goal,
    pub start_date: NaiveDate,
    pub end_date: Option<NaiveDate>,
    /// None: primary when no other plan is active, secondary otherwise.
    pub priority: Option<Priority>,
}

/// A change to a plan. Each field left out stays as it is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Change {
    pub name: Option<String>,
    pub priority: Option<Priority>,
    pub status: Option<Status>,
}

/// Why a rule refused a change. Each answers `409` with its code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RuleError {
    /// Another plan that is active or paused trains the same sport; it can be merged.
    #[error("another plan trains the same sport")]
    SameSport { plan_ids: Vec<String> },
    /// The plan has ended: only its name can change.
    #[error("the plan has ended")]
    Ended,
    /// A priority was asked of a plan that isn't active.
    #[error("only an active plan has a priority")]
    NotActive,
    /// The only active plan can't be secondary.
    #[error("one active plan is primary")]
    PrimaryRequired,
}

impl RuleError {
    /// The stable snake_case code the endpoints answer with.
    pub const fn code(&self) -> &'static str {
        match self {
            RuleError::SameSport { .. } => "same_sport_plan",
            RuleError::Ended => "plan_ended",
            RuleError::NotActive => "plan_not_active",
            RuleError::PrimaryRequired => "primary_required",
        }
    }
}

/// What [`add`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Added {
    /// The new plan is in the list, at this index.
    Created(usize),
    /// The new plan's goal went into the plan at this index.
    Merged(usize),
}

fn ymd(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// The Monday of `d`'s week.
pub fn monday_of(d: NaiveDate) -> NaiveDate {
    d - TimeDelta::days(i64::from(d.weekday().num_days_from_monday()))
}

/// The order plans' goals come in: the earliest end date first, open-ended last, then the oldest plan.
fn goal_order(p: &Plan) -> (bool, Option<NaiveDate>, i64) {
    (p.end_date.is_none(), p.end_date, p.created_at)
}

/// Keeps exactly one active plan primary while any is active: `prefer` when it is active, else the primary already
/// there (the oldest, if somehow several), else the active plan whose goal comes first. A plan that isn't active is
/// secondary.
pub fn normalize(plans: &mut [Plan], prefer: Option<&str>) {
    for p in plans.iter_mut().filter(|p| p.status != Status::Active) {
        p.priority = Priority::Secondary;
    }
    let active = |p: &&Plan| p.status == Status::Active;
    let primary = prefer
        .and_then(|id| plans.iter().filter(active).find(|p| p.id == id))
        .or_else(|| {
            plans.iter().filter(active).filter(|p| p.priority == Priority::Primary).min_by_key(|p| p.created_at)
        })
        .or_else(|| plans.iter().filter(active).min_by_key(|p| goal_order(p)))
        .map(|p| p.id.clone());
    for p in plans.iter_mut().filter(|p| p.status == Status::Active) {
        p.priority = if Some(&p.id) == primary.as_ref() { Priority::Primary } else { Priority::Secondary };
    }
}

/// Adds `new` (with its id) to `plans` on `today`, or merges it into the plan of its sport when `merge` is set.
pub fn add(
    plans: &mut Vec<Plan>,
    id: String,
    new: NewPlan,
    merge: bool,
    today: NaiveDate,
    now: i64,
) -> Result<Added, RuleError> {
    let conflicts: Vec<usize> = plans
        .iter()
        .enumerate()
        .filter(|(_, p)| p.status != Status::Ended && p.sport.overlaps(new.sport))
        .map(|(i, _)| i)
        .collect();
    if !conflicts.is_empty() && !merge {
        return Err(RuleError::SameSport { plan_ids: conflicts.iter().map(|&i| plans[i].id.clone()).collect() });
    }
    let wants_primary = new.priority == Some(Priority::Primary);
    let plan = Plan {
        id,
        name: new.name,
        sport: new.sport,
        goal_type: new.goal_type,
        goal: new.goal,
        targets: Vec::new(),
        start_date: new.start_date,
        end_date: new.end_date,
        priority: new.priority.unwrap_or(Priority::Secondary),
        status: Status::Active,
        ended_on: None,
        merged_into: None,
        weeks: None,
        weeks_stale: false,
        goal_check: None,
        created_at: now,
        updated_at: now,
    };

    if conflicts.is_empty() {
        let none_active = !plans.iter().any(|p| p.status == Status::Active);
        let prefer = (wants_primary || none_active).then(|| plan.id.clone());
        plans.push(plan);
        normalize(plans, prefer.as_deref());
        return Ok(Added::Created(plans.len() - 1));
    }

    // A triathlon plan takes in the running and cycling plans already there, which end.
    if plan.sport == PlanSport::Triathlon && conflicts.iter().all(|&i| plans[i].sport != PlanSport::Triathlon) {
        let mut plan = plan;
        let mut was_primary = false;
        for &i in &conflicts {
            let old = &mut plans[i];
            was_primary |= old.status == Status::Active && old.priority == Priority::Primary;
            plan.targets.push(old.as_target());
            plan.targets.append(&mut old.targets);
            old.status = Status::Ended;
            old.ended_on = Some(today);
            old.merged_into = Some(plan.id.clone());
            old.updated_at = now;
        }
        let none_active = !plans.iter().any(|p| p.status == Status::Active);
        let prefer = (wants_primary || was_primary || none_active).then(|| plan.id.clone());
        plans.push(plan);
        normalize(plans, prefer.as_deref());
        return Ok(Added::Created(plans.len() - 1));
    }

    // Otherwise there is one plan to merge into: the triathlon the new plan's sport is part of, or the plan of the same
    // sport, which keeps the earlier goal as its own.
    let into = conflicts.iter().copied().find(|&i| plans[i].sport == PlanSport::Triathlon).unwrap_or(conflicts[0]);
    let target = &mut plans[into];
    if target.sport == plan.sport && goal_order(&plan) < goal_order(target) {
        let earlier = plan.as_target();
        target.targets.push(target.as_target());
        target.name = earlier.name;
        target.goal_type = earlier.goal_type;
        target.goal = earlier.goal;
        target.end_date = earlier.end_date;
        target.start_date = target.start_date.min(earlier.start_date);
        // Its goal changed: the weeks are built again.
        target.weeks = None;
        target.weeks_stale = false;
        target.goal_check = None;
    } else {
        target.targets.push(plan.as_target());
    }
    target.updated_at = now;
    let prefer = wants_primary.then(|| target.id.clone());
    normalize(plans, prefer.as_deref());
    Ok(Added::Merged(into))
}

/// Applies `change` to the plan at `index` on `today`.
pub fn change(plans: &mut [Plan], index: usize, change: &Change, today: NaiveDate, now: i64) -> Result<(), RuleError> {
    let plan = &plans[index];
    let moves = change.priority.is_some_and(|p| p != plan.priority) || change.status.is_some_and(|s| s != plan.status);
    if plan.status == Status::Ended && moves {
        return Err(RuleError::Ended);
    }
    let status = change.status.unwrap_or(plan.status);
    if change.priority.is_some() && status != Status::Active {
        return Err(RuleError::NotActive);
    }
    let others_active = plans.iter().enumerate().any(|(i, p)| i != index && p.status == Status::Active);
    if change.priority == Some(Priority::Secondary) && !others_active {
        return Err(RuleError::PrimaryRequired);
    }

    let plan = &mut plans[index];
    let was = (plan.priority, plan.status);
    if let Some(name) = &change.name {
        plan.name = name.clone();
    }
    plan.status = status;
    if status == Status::Ended && plan.ended_on.is_none() {
        plan.ended_on = Some(today);
    }
    plan.updated_at = now;
    let id = plan.id.clone();

    match change.priority {
        Some(Priority::Primary) => normalize(plans, Some(&id)),
        Some(Priority::Secondary) if was.0 == Priority::Primary => {
            // Another active plan becomes the primary: the one whose goal comes first.
            let other = plans
                .iter()
                .enumerate()
                .filter(|(i, p)| *i != index && p.status == Status::Active)
                .min_by_key(|(_, p)| goal_order(p))
                .map(|(_, p)| p.id.clone());
            plans[index].priority = Priority::Secondary;
            normalize(plans, other.as_deref());
        }
        _ => {
            // A plan resumed while no other is active is the primary.
            let prefer = (was.1 != Status::Active && status == Status::Active && !others_active).then_some(id);
            normalize(plans, prefer.as_deref());
        }
    }
    Ok(())
}

// --- The repository ------------------------------------------------------------------------------------------------

/// Why reading or writing plans failed. No variant carries a value, so each can be logged as it is.
#[derive(Debug, thiserror::Error)]
pub enum PlanError {
    #[error("the database refused the query or could not be reached")]
    Database(#[from] sqlx::Error),
    #[error("a stored plan could not be read")]
    Corrupt,
    #[error("no such plan")]
    NotFound,
    #[error(transparent)]
    Rule(#[from] RuleError),
}

#[derive(sqlx::FromRow)]
struct Row {
    id: String,
    name: String,
    sport: String,
    goal_type: String,
    goal: String,
    targets: String,
    start_date: String,
    end_date: Option<String>,
    priority: String,
    status: String,
    ended_on: Option<String>,
    merged_into: Option<String>,
    weeks: Option<String>,
    weeks_stale: i64,
    goal_check: Option<String>,
    created_at: i64,
    updated_at: i64,
}

fn parse_json<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, PlanError> {
    serde_json::from_str(text).map_err(|_| PlanError::Corrupt)
}

/// A value stored as its name on the wire.
fn parse_name<T: serde::de::DeserializeOwned>(name: &str) -> Result<T, PlanError> {
    serde_json::from_value(Value::String(name.to_owned())).map_err(|_| PlanError::Corrupt)
}

fn name_of<T: Serialize>(value: T) -> String {
    match serde_json::to_value(value) {
        Ok(Value::String(s)) => s,
        _ => unreachable!("every plan field stored by name is a string on the wire"),
    }
}

fn parse_date(text: &str) -> Result<NaiveDate, PlanError> {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").map_err(|_| PlanError::Corrupt)
}

/// JSON values always serialize.
fn to_json<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".to_owned())
}

impl Row {
    fn into_plan(self) -> Result<Plan, PlanError> {
        Ok(Plan {
            id: self.id,
            name: self.name,
            sport: parse_name(&self.sport)?,
            goal_type: parse_name(&self.goal_type)?,
            goal: parse_json(&self.goal)?,
            targets: parse_json(&self.targets)?,
            start_date: parse_date(&self.start_date)?,
            end_date: self.end_date.as_deref().map(parse_date).transpose()?,
            priority: parse_name(&self.priority)?,
            status: parse_name(&self.status)?,
            ended_on: self.ended_on.as_deref().map(parse_date).transpose()?,
            merged_into: self.merged_into,
            weeks: self.weeks.as_deref().map(parse_json).transpose()?,
            weeks_stale: self.weeks_stale != 0,
            goal_check: self.goal_check.as_deref().map(parse_json).transpose()?,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

/// Every plan of `user`, the oldest first.
pub async fn list(pool: &AnyPool, user: &UserScope) -> Result<Vec<Plan>, PlanError> {
    let rows = crate::query_as!(
        Row,
        "SELECT id, name, sport, goal_type, goal, targets, start_date, end_date, priority, status, ended_on,
                merged_into, weeks, weeks_stale, goal_check, created_at, updated_at
         FROM plans WHERE user_id = $1 ORDER BY created_at, id",
        user.user_id()
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(Row::into_plan).collect()
}

/// `user`'s plan `id`.
pub async fn get(pool: &AnyPool, user: &UserScope, id: &str) -> Result<Option<Plan>, PlanError> {
    let row = crate::query_as!(
        Row,
        "SELECT id, name, sport, goal_type, goal, targets, start_date, end_date, priority, status, ended_on,
                merged_into, weeks, weeks_stale, goal_check, created_at, updated_at
         FROM plans WHERE user_id = $1 AND id = $2",
        user.user_id(),
        id
    )
    .fetch_optional(pool)
    .await?;
    row.map(Row::into_plan).transpose()
}

/// Writes each plan of `plans` that differs from `before` (by id; a plan not in `before` is new).
async fn save_changed(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    user: &UserScope,
    before: &[Plan],
    plans: &[Plan],
) -> Result<(), sqlx::Error> {
    for plan in plans {
        if before.iter().any(|b| b == plan) {
            continue;
        }
        crate::query!(
            "INSERT INTO plans
                (id, user_id, name, sport, goal_type, goal, targets, start_date, end_date, priority, status, ended_on,
                 merged_into, weeks, weeks_stale, goal_check, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18)
             ON CONFLICT (id) DO UPDATE SET
                name = excluded.name, sport = excluded.sport, goal_type = excluded.goal_type, goal = excluded.goal,
                targets = excluded.targets, start_date = excluded.start_date, end_date = excluded.end_date,
                priority = excluded.priority, status = excluded.status, ended_on = excluded.ended_on,
                merged_into = excluded.merged_into, weeks = excluded.weeks, weeks_stale = excluded.weeks_stale,
                goal_check = excluded.goal_check, updated_at = excluded.updated_at
             WHERE plans.user_id = excluded.user_id",
            &plan.id,
            user.user_id(),
            &plan.name,
            name_of(plan.sport),
            name_of(plan.goal_type),
            to_json(&plan.goal),
            to_json(&plan.targets),
            ymd(plan.start_date),
            plan.end_date.map(ymd),
            name_of(plan.priority),
            name_of(plan.status),
            plan.ended_on.map(ymd),
            plan.merged_into.as_deref(),
            plan.weeks.as_ref().map(to_json),
            i64::from(plan.weeks_stale),
            plan.goal_check.as_ref().map(to_json),
            plan.created_at,
            plan.updated_at
        )
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

async fn list_in(tx: &mut sqlx::Transaction<'_, sqlx::Any>, user: &UserScope) -> Result<Vec<Plan>, PlanError> {
    let rows = crate::query_as!(
        Row,
        "SELECT id, name, sport, goal_type, goal, targets, start_date, end_date, priority, status, ended_on,
                merged_into, weeks, weeks_stale, goal_check, created_at, updated_at
         FROM plans WHERE user_id = $1 ORDER BY created_at, id",
        user.user_id()
    )
    .fetch_all(&mut **tx)
    .await?;
    rows.into_iter().map(Row::into_plan).collect()
}

/// Adds `new` to `user`'s plans ([`add`]): the plan created, or the plan it was merged into, with whether it was
/// created.
pub async fn create(
    pool: &AnyPool,
    user: &UserScope,
    new: NewPlan,
    merge: bool,
    today: NaiveDate,
) -> Result<(Plan, bool), PlanError> {
    let now = db::now_ms();
    let mut tx = pool.begin().await?;
    let before = list_in(&mut tx, user).await?;
    let mut plans = before.clone();
    let added = add(&mut plans, uuid::Uuid::new_v4().to_string(), new, merge, today, now)?;
    save_changed(&mut tx, user, &before, &plans).await?;
    tx.commit().await?;
    Ok(match added {
        Added::Created(i) => (plans.swap_remove(i), true),
        Added::Merged(i) => (plans.swap_remove(i), false),
    })
}

/// Changes `user`'s plan `id` ([`change`]), and the other plans the rules move.
pub async fn update(
    pool: &AnyPool,
    user: &UserScope,
    id: &str,
    what: &Change,
    today: NaiveDate,
) -> Result<Plan, PlanError> {
    let mut tx = pool.begin().await?;
    let before = list_in(&mut tx, user).await?;
    let mut plans = before.clone();
    let index = plans.iter().position(|p| p.id == id).ok_or(PlanError::NotFound)?;
    change(&mut plans, index, what, today, db::now_ms())?;
    save_changed(&mut tx, user, &before, &plans).await?;
    tx.commit().await?;
    Ok(plans.swap_remove(index))
}

/// Stores the weeks `/build-plan` answered for `user`'s plan `id`, fresh again, with its goal check.
pub async fn set_weeks(
    pool: &AnyPool,
    user: &UserScope,
    id: &str,
    weeks: &[Value],
    goal_check: Option<&GoalCheck>,
) -> Result<(), PlanError> {
    crate::query!(
        "UPDATE plans SET weeks = $1, weeks_stale = 0, goal_check = $2 WHERE user_id = $3 AND id = $4",
        to_json(&weeks),
        goal_check.map(to_json),
        user.user_id(),
        id
    )
    .execute(pool)
    .await?;
    Ok(())
}

// --- Planning settings ---------------------------------------------------------------------------------------------

/// The fields of tri-planner's `Settings` that Pulse holds itself and writes over the planning settings in every
/// solve: the time zone, the units, the thresholds and the race or running plan (a plan's goal). Refused in the
/// planning settings.
pub const OWNED_FIELDS: &[&str] = &[
    "timezone",
    "distance_unit",
    "temperature_unit",
    "week_start",
    "ftp_w",
    "threshold_hr",
    "run_threshold_s_per_km",
    "swim_css_s_per_100m",
    "race_type",
    "race_name",
    "race_date",
    "plan_start",
    "goal_seconds",
    "custom_legs_km",
    "run_plan",
];

/// The largest planning settings accepted, as JSON, in bytes. A user's windows, facilities and activities are a few
/// kilobytes.
pub const MAX_SETTINGS_BYTES: usize = 64 * 1024;

/// A user's planning settings.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlanningSettings {
    /// tri-planner's `Settings` fields, less [`OWNED_FIELDS`]. Empty: the planner's defaults.
    pub settings: Map<String, Value>,
    /// The IANA time zone the app last sent with a plan request; the week solves run on its clock.
    pub time_zone: Option<String>,
    pub updated_at: Option<i64>,
}

#[derive(sqlx::FromRow)]
struct SettingsRow {
    settings: String,
    time_zone: Option<String>,
    updated_at: i64,
}

/// `user`'s planning settings, empty until saved.
pub async fn planning_settings(pool: &AnyPool, user: &UserScope) -> Result<PlanningSettings, PlanError> {
    let row = crate::query_as!(
        SettingsRow,
        "SELECT settings, time_zone, updated_at FROM planning_settings WHERE user_id = $1",
        user.user_id()
    )
    .fetch_optional(pool)
    .await?;
    let Some(row) = row else { return Ok(PlanningSettings::default()) };
    Ok(PlanningSettings {
        settings: parse_json(&row.settings)?,
        time_zone: row.time_zone,
        updated_at: Some(row.updated_at),
    })
}

/// Replaces `user`'s planning settings, keeping their time zone, and marks the weeks of their plans that aren't over to
/// be built again.
pub async fn set_planning_settings(
    pool: &AnyPool,
    user: &UserScope,
    settings: &Map<String, Value>,
    at: i64,
) -> Result<(), PlanError> {
    let mut tx = pool.begin().await?;
    crate::query!(
        "INSERT INTO planning_settings (user_id, settings, time_zone, updated_at) VALUES ($1, $2, NULL, $3)
         ON CONFLICT (user_id) DO UPDATE SET settings = excluded.settings, updated_at = excluded.updated_at",
        user.user_id(),
        to_json(settings),
        at
    )
    .execute(&mut *tx)
    .await?;
    crate::query!(
        "UPDATE plans SET weeks_stale = 1 WHERE user_id = $1 AND status <> 'ended' AND weeks IS NOT NULL",
        user.user_id()
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Records the time zone the app sent with a plan request, when it changed.
pub async fn set_time_zone(pool: &AnyPool, user: &UserScope, time_zone: &str, at: i64) -> Result<(), PlanError> {
    crate::query!(
        "INSERT INTO planning_settings (user_id, settings, time_zone, updated_at) VALUES ($1, '{}', $2, $3)
         ON CONFLICT (user_id) DO UPDATE SET time_zone = excluded.time_zone
         WHERE planning_settings.time_zone IS NULL OR planning_settings.time_zone <> excluded.time_zone",
        user.user_id(),
        time_zone,
        at
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// The weeks a triathlon plan's goal leaves, race week included: from 6 to 52 (tri-planner's `plan.check_length`).
pub fn race_weeks(start: NaiveDate, race: NaiveDate) -> i64 {
    (monday_of(race) - monday_of(start)).num_days() / 7 + 1
}

/// The fewest and most weeks a triathlon plan runs.
pub const RACE_WEEKS: (i64, i64) = (6, 52);

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn new(name: &str, sport: PlanSport, goal_type: GoalType, end: Option<&str>) -> NewPlan {
        NewPlan {
            name: name.into(),
            sport,
            goal_type,
            goal: Goal::default(),
            start_date: d("2027-01-04"),
            end_date: end.map(d),
            priority: None,
        }
    }

    fn added(plans: &mut Vec<Plan>, id: &str, plan: NewPlan, merge: bool) -> Result<Added, RuleError> {
        let now = plans.len() as i64 + 1;
        add(plans, id.into(), plan, merge, d("2027-01-04"), now)
    }

    fn priorities(plans: &[Plan]) -> Vec<(&str, Priority, Status)> {
        plans.iter().map(|p| (p.id.as_str(), p.priority, p.status)).collect()
    }

    #[test]
    fn the_first_plan_is_primary_and_the_next_secondary() {
        let mut plans = Vec::new();
        added(&mut plans, "a", new("10K", PlanSport::Run, GoalType::Event, Some("2027-04-04")), false).unwrap();
        added(&mut plans, "b", new("FTP", PlanSport::Bike, GoalType::Performance, None), false).unwrap();
        assert_eq!(
            priorities(&plans),
            [("a", Priority::Primary, Status::Active), ("b", Priority::Secondary, Status::Active)]
        );
        let mut primary = new("Base", PlanSport::Bike, GoalType::Habit, None);
        primary.priority = Some(Priority::Primary);
        // A second bike plan is refused, naming the plan in the way.
        assert_eq!(added(&mut plans, "c", primary, false), Err(RuleError::SameSport { plan_ids: vec!["b".into()] }));
    }

    #[test]
    fn asking_for_primary_makes_the_other_secondary() {
        let mut plans = Vec::new();
        added(&mut plans, "a", new("10K", PlanSport::Run, GoalType::Event, Some("2027-04-04")), false).unwrap();
        let mut ftp = new("FTP", PlanSport::Bike, GoalType::Performance, None);
        ftp.priority = Some(Priority::Primary);
        added(&mut plans, "b", ftp, false).unwrap();
        assert_eq!(
            priorities(&plans),
            [("a", Priority::Secondary, Status::Active), ("b", Priority::Primary, Status::Active)]
        );
    }

    #[test]
    fn two_running_plans_merge_with_the_earlier_goal_as_the_plans() {
        let mut plans = Vec::new();
        added(&mut plans, "a", new("Marathon", PlanSport::Run, GoalType::Event, Some("2027-10-10")), false).unwrap();
        plans[0].weeks = Some(vec![json!({"start": "2027-01-04"})]);
        let merged =
            added(&mut plans, "b", new("10K", PlanSport::Run, GoalType::Event, Some("2027-04-04")), true).unwrap();
        assert_eq!(merged, Added::Merged(0));
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].name, "10K");
        assert_eq!(plans[0].end_date, Some(d("2027-04-04")));
        assert_eq!(plans[0].targets.len(), 1);
        assert_eq!(plans[0].targets[0].name, "Marathon");
        assert_eq!(plans[0].weeks, None, "its goal changed, so its weeks are built again");

        // A later or open-ended goal is the secondary target.
        added(&mut plans, "c", new("Base", PlanSport::Run, GoalType::Habit, None), true).unwrap();
        assert_eq!(plans[0].name, "10K");
        assert_eq!(plans[0].targets.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Marathon", "Base"]);
    }

    #[test]
    fn a_running_plan_beside_a_triathlon_is_a_target_inside_it() {
        let mut plans = Vec::new();
        added(&mut plans, "t", new("70.3", PlanSport::Triathlon, GoalType::Event, Some("2027-06-06")), false).unwrap();
        assert!(matches!(
            added(&mut plans, "r", new("5K", PlanSport::Run, GoalType::Performance, None), false),
            Err(RuleError::SameSport { .. })
        ));
        let merged = added(&mut plans, "r", new("5K", PlanSport::Run, GoalType::Performance, None), true).unwrap();
        assert_eq!(merged, Added::Merged(0));
        assert_eq!(plans[0].name, "70.3");
        assert_eq!(plans[0].targets[0].sport, PlanSport::Run);
    }

    #[test]
    fn a_triathlon_takes_in_the_running_and_cycling_plans() {
        let mut plans = Vec::new();
        added(&mut plans, "r", new("10K", PlanSport::Run, GoalType::Event, Some("2027-04-04")), false).unwrap();
        added(&mut plans, "b", new("FTP", PlanSport::Bike, GoalType::Performance, None), false).unwrap();
        let tri = new("Olympic", PlanSport::Triathlon, GoalType::Event, Some("2027-07-04"));
        assert_eq!(
            added(&mut plans, "t", tri.clone(), false),
            Err(RuleError::SameSport { plan_ids: vec!["r".into(), "b".into()] })
        );
        assert_eq!(added(&mut plans, "t", tri, true).unwrap(), Added::Created(2));
        assert_eq!(
            priorities(&plans),
            [
                ("r", Priority::Secondary, Status::Ended),
                ("b", Priority::Secondary, Status::Ended),
                ("t", Priority::Primary, Status::Active)
            ]
        );
        assert_eq!(plans[0].merged_into.as_deref(), Some("t"));
        assert_eq!(plans[0].ended_on, Some(d("2027-01-04")));
        assert_eq!(plans[2].targets.len(), 2);
        // An ended plan no longer counts: a new running plan merges into the triathlon only.
        assert!(matches!(
            added(&mut plans, "x", new("5K", PlanSport::Run, GoalType::Habit, None), false),
            Err(RuleError::SameSport { plan_ids }) if plan_ids == ["t"]
        ));
    }

    #[test]
    fn pausing_or_ending_the_primary_promotes_the_earliest_goal() {
        let mut plans = Vec::new();
        added(&mut plans, "a", new("Fondo", PlanSport::Bike, GoalType::Event, Some("2027-09-01")), false).unwrap();
        added(&mut plans, "b", new("Base", PlanSport::Run, GoalType::Habit, None), false).unwrap();
        let today = d("2027-02-01");
        change(&mut plans, 0, &Change { status: Some(Status::Paused), ..Change::default() }, today, 10).unwrap();
        assert_eq!(
            priorities(&plans),
            [("a", Priority::Secondary, Status::Paused), ("b", Priority::Primary, Status::Active)]
        );
        // Resumed while another plan is active: secondary, unless asked otherwise.
        change(&mut plans, 0, &Change { status: Some(Status::Active), ..Change::default() }, today, 11).unwrap();
        assert_eq!(plans[0].priority, Priority::Secondary);
        let both = Change { status: Some(Status::Active), priority: Some(Priority::Primary), name: None };
        change(&mut plans, 0, &both, today, 12).unwrap();
        assert_eq!(
            priorities(&plans),
            [("a", Priority::Primary, Status::Active), ("b", Priority::Secondary, Status::Active)]
        );
        // Ending it promotes the other; an ended plan changes no more, but can be renamed.
        change(&mut plans, 0, &Change { status: Some(Status::Ended), ..Change::default() }, today, 13).unwrap();
        assert_eq!(plans[0].ended_on, Some(today));
        assert_eq!(plans[1].priority, Priority::Primary);
        let resume = Change { status: Some(Status::Active), ..Change::default() };
        assert_eq!(change(&mut plans, 0, &resume, today, 14), Err(RuleError::Ended));
        let rename = Change { name: Some("Fondo 2027".into()), ..Change::default() };
        change(&mut plans, 0, &rename, today, 15).unwrap();
        assert_eq!(plans[0].name, "Fondo 2027");
    }

    #[test]
    fn priorities_need_an_active_plan_and_one_stays_primary() {
        let mut plans = Vec::new();
        added(&mut plans, "a", new("10K", PlanSport::Run, GoalType::Event, Some("2027-04-04")), false).unwrap();
        let today = d("2027-02-01");
        let secondary = Change { priority: Some(Priority::Secondary), ..Change::default() };
        assert_eq!(change(&mut plans, 0, &secondary, today, 5), Err(RuleError::PrimaryRequired));
        added(&mut plans, "b", new("FTP", PlanSport::Bike, GoalType::Performance, Some("2027-03-01")), false).unwrap();
        // Demoting the primary promotes the other active plan.
        change(&mut plans, 0, &secondary, today, 6).unwrap();
        assert_eq!(
            priorities(&plans),
            [("a", Priority::Secondary, Status::Active), ("b", Priority::Primary, Status::Active)]
        );
        let pause = Change { status: Some(Status::Paused), priority: Some(Priority::Primary), name: None };
        assert_eq!(change(&mut plans, 0, &pause, today, 7), Err(RuleError::NotActive));
    }

    #[test]
    fn a_week_plan_is_the_built_week_without_its_sessions() {
        let mut plans = Vec::new();
        let mut tri = new("Sprint", PlanSport::Triathlon, GoalType::Event, Some("2027-03-28"));
        tri.goal.race_type = Some(RaceType::Sprint);
        tri.goal.target_seconds = Some(5400);
        added(&mut plans, "t", tri, false).unwrap();
        assert!(plans[0].week_plan(d("2027-01-04")).is_none(), "not built yet");
        plans[0].weeks = Some(vec![json!({"index": 0, "start": "2027-01-04", "sessions": [], "past": false})]);
        let week = plans[0].week_plan(d("2027-01-04")).unwrap();
        assert_eq!(week["plan_id"], "t");
        assert_eq!(week["priority"], "primary");
        assert_eq!(week["week"], json!({"index": 0, "start": "2027-01-04"}));
        assert_eq!(
            week["goal"],
            json!({
                "kind": "race", "race_type": "sprint", "race_date": "2027-03-28", "plan_start": "2027-01-04",
                "goal_seconds": 5400
            })
        );
        assert!(plans[0].week_plan(d("2027-01-11")).is_none());
        assert_eq!(race_weeks(d("2027-01-06"), d("2027-03-28")), 12);
    }
}
