//! The plan endpoints of `contracts/openapi.yaml`: list, create (or merge), read and change the user's training plans,
//! and read and save their planning settings. A change that moves the weeks ahead asks for the week solve
//! ([`super::job`]). Messages name the field, never its value; nothing of a plan's goal is logged.

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Extension, Path, Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::preview::{FirstWeek, PreviewError};
use super::progress::{self, PhaseSpan, Progress, WeekTarget};
use super::{
    Change, Goal, GoalCheck, GoalType, Metric, NewPlan, OWNED_FIELDS, Plan, PlanError, PlanSport, PlanningSettings,
    Priority, RACE_WEEKS, RaceType, RuleError, RunTemplate, Status, Target,
};
use crate::app::AppState;
use crate::auth::AuthUser;
use crate::db;
use crate::error::{ApiError, FieldError};
use crate::instant::rfc3339;
use crate::jobs;
use crate::json::ApiJson;
use crate::macrofactor::Zone;
use crate::planner::PlannerError;
use crate::planner::solve::SolveError;
use crate::request_id::RequestId;
use crate::scope::UserScope;
use crate::strength::handlers::zone_of;

/// The longest plan or event name accepted, in characters.
pub const MAX_NAME_CHARS: usize = 100;

#[derive(Debug, Deserialize)]
pub struct ZoneParams {
    #[serde(default)]
    pub time_zone: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PlanRequest {
    pub name: String,
    pub sport: PlanSport,
    pub goal_type: GoalType,
    #[serde(default)]
    pub goal: Goal,
    pub start_date: String,
    #[serde(default)]
    pub end_date: Option<String>,
    #[serde(default)]
    pub priority: Option<Priority>,
    #[serde(default)]
    pub merge: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeRequest {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub priority: Option<Priority>,
    #[serde(default)]
    pub status: Option<Status>,
}

#[derive(Debug, Deserialize)]
pub struct PlanningSettingsRequest {
    pub settings: Map<String, Value>,
}

#[derive(Debug, Serialize)]
pub struct PlanView {
    pub id: String,
    pub name: String,
    pub sport: PlanSport,
    pub sports: Vec<&'static str>,
    pub goal_type: GoalType,
    pub goal: Goal,
    pub targets: Vec<Target>,
    pub start_date: NaiveDate,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_date: Option<NaiveDate>,
    pub priority: Priority,
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_on: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merged_into: Option<String>,
    pub weeks_built: bool,
    /// How far the plan has come on the user's date, once its weeks are built.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<Progress>,
    /// Its phases in order, once its weeks are built.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phases: Option<Vec<PhaseSpan>>,
    /// Each week's targets, past, this week and ahead, once its weeks are built.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weeks: Option<Vec<WeekTarget>>,
    /// The goal time's realism check as of when the weeks were built.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal_check: Option<GoalCheck>,
    pub created_at: String,
    pub updated_at: String,
}

/// `POST /api/v1/plans/preview`'s answer (`PlanPreview`).
#[derive(Debug, Serialize)]
pub struct PreviewView {
    /// Whether Pulse builds this plan's weeks (a triathlon, or a running plan with a template).
    pub buildable: bool,
    /// The plan it would be merged into.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merged_into: Option<String>,
    /// Its priority as it would start (or stay, merged).
    pub priority: Priority,
    pub phases: Vec<PhaseSpan>,
    pub weeks: Vec<WeekTarget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal_check: Option<GoalCheck>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_week: Option<FirstWeek>,
}

#[derive(Debug, Serialize)]
pub struct PlanList {
    pub plans: Vec<PlanView>,
}

#[derive(Debug, Serialize)]
pub struct PlanningSettingsView {
    pub settings: Map<String, Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

/// `plan` as the API shows it on the user's date `today`.
pub fn view(plan: Plan, today: NaiveDate) -> PlanView {
    let overview = plan.weeks.as_deref().and_then(|w| progress::overview(w, today));
    let (progress, phases, weeks) = match overview {
        Some(o) => (Some(o.progress), Some(o.phases), Some(o.weeks)),
        None => (None, None, None),
    };
    PlanView {
        progress,
        phases,
        weeks,
        goal_check: plan.goal_check,
        sports: plan.sport.sports().to_vec(),
        weeks_built: plan.weeks.is_some(),
        id: plan.id,
        name: plan.name,
        sport: plan.sport,
        goal_type: plan.goal_type,
        goal: plan.goal,
        targets: plan.targets,
        start_date: plan.start_date,
        end_date: plan.end_date,
        priority: plan.priority,
        status: plan.status,
        ended_on: plan.ended_on,
        merged_into: plan.merged_into,
        created_at: rfc3339(plan.created_at),
        updated_at: rfc3339(plan.updated_at),
    }
}

fn settings_view(s: PlanningSettings) -> PlanningSettingsView {
    PlanningSettingsView { settings: s.settings, updated_at: s.updated_at.map(rfc3339) }
}

fn failed(id: &RequestId) -> impl FnOnce(PlanError) -> ApiError + '_ {
    move |e| match e {
        PlanError::NotFound => ApiError::not_found(id),
        PlanError::Rule(rule) => refused(&rule, id),
        PlanError::Database(_) => {
            tracing::error!(kind = "database", "a plan query failed");
            ApiError::internal(id)
        }
        PlanError::Corrupt => {
            tracing::error!(kind = "corrupt", "a stored plan could not be read");
            ApiError::internal(id)
        }
    }
}

fn refused(rule: &RuleError, id: &RequestId) -> ApiError {
    let message = match rule {
        RuleError::SameSport { .. } => {
            "Another plan trains this sport: merge this one into it, or end that plan first."
        }
        RuleError::Ended => "This plan has ended: only its name can change.",
        RuleError::NotActive => "Only an active plan has a priority.",
        RuleError::PrimaryRequired => "One active plan is primary: make another plan primary instead.",
    };
    ApiError::new(StatusCode::CONFLICT, rule.code(), message, id)
}

/// The request's time zone (UTC when it names none), recorded for the week solves, and the user's date in it now.
async fn today_in(
    state: &AppState,
    user: &UserScope,
    params: &ZoneParams,
    id: &RequestId,
) -> Result<NaiveDate, ApiError> {
    let zone: Zone = zone_of(params.time_zone.as_deref()).map_err(|f| ApiError::invalid_request(vec![f], id))?;
    let now = db::now_ms();
    if params.time_zone.is_some() {
        super::set_time_zone(&state.db, user, zone.name(), now).await.map_err(failed(id))?;
    }
    Ok(zone.local(DateTime::from_timestamp_millis(now).unwrap_or_default()).date())
}

/// The user's date now for a read: in the request's time zone, else the one the week solves run on, else UTC. Nothing
/// is recorded.
async fn today_for_read(
    state: &AppState,
    user: &UserScope,
    params: Result<Query<ZoneParams>, QueryRejection>,
    id: &RequestId,
) -> Result<NaiveDate, ApiError> {
    let zone = match params {
        Ok(Query(ZoneParams { time_zone: Some(name) })) => {
            zone_of(Some(&name)).map_err(|f| ApiError::invalid_request(vec![f], id))?
        }
        Ok(_) => {
            let planning = super::planning_settings(&state.db, user).await.map_err(failed(id))?;
            planning.time_zone.as_deref().and_then(Zone::get).unwrap_or_else(Zone::utc)
        }
        Err(_) => {
            return Err(ApiError::invalid_request(vec![FieldError::new("time_zone", "Give an IANA time zone.")], id));
        }
    };
    Ok(zone.local(DateTime::from_timestamp_millis(db::now_ms()).unwrap_or_default()).date())
}

/// Asks for the week solve now: the weeks ahead are solved again with the plans as they are.
async fn resolve_weeks(state: &AppState, user: &UserScope, id: &RequestId) -> Result<(), ApiError> {
    jobs::repo::request_run(&state.db, user, super::job::KIND, db::now_ms()).await.map_err(|_| {
        tracing::error!(kind = "database", "the week solve could not be requested");
        ApiError::internal(id)
    })
}

fn date(field: &str, text: &str) -> Result<NaiveDate, FieldError> {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").map_err(|_| FieldError::new(field, "Give a date as YYYY-MM-DD."))
}

fn clean_name(name: &str) -> Option<String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    (!name.is_empty() && name.chars().count() <= MAX_NAME_CHARS).then_some(name)
}

/// Checks a plan request: its name, its dates against `today`, and that its goal has the fields its goal type and
/// sport need and no others.
pub fn check_request(req: PlanRequest, today: NaiveDate) -> Result<(NewPlan, bool), Vec<FieldError>> {
    let mut errors = Vec::new();
    let mut refuse = |field: &str, message: &str| errors.push(FieldError::new(field, message));
    let name = clean_name(&req.name);
    if name.is_none() {
        refuse("name", "Give the plan a name of 1 to 100 characters.");
    }
    let start = date("start_date", &req.start_date).map_err(|e| refuse(&e.field, &e.message)).ok();
    let end = match req.end_date.as_deref() {
        None => None,
        Some(text) => date("end_date", text).map_err(|e| refuse(&e.field, &e.message)).ok(),
    };
    if let (Some(start), Some(end)) = (start, end)
        && end < start
    {
        refuse("end_date", "End the plan on or after its start.");
    }
    if end.is_some_and(|end| end < today) {
        refuse("end_date", "End the plan today or later.");
    }

    let g = &req.goal;
    let mut goal = g.clone();
    if let Some(event_name) = &g.event_name {
        match clean_name(event_name) {
            Some(n) => goal.event_name = Some(n),
            None => refuse("goal.event_name", "Give the event a name of 1 to 100 characters, or leave it out."),
        }
    }
    let mut more = Vec::new();
    if let Some(template) = g.template {
        check_template(&req, template, start, end, &mut more);
    } else {
        check_goal_type(&req, start, end, &mut more);
    }
    // Ranges.
    let out = |v: Option<f64>, low: f64, high: f64| v.is_some_and(|v| !(v > low && v <= high));
    let out_int = |v: Option<i64>, low: i64, high: i64| v.is_some_and(|v| !(low..=high).contains(&v));
    if out(g.distance_km, 0.0, 1000.0) {
        more.push(FieldError::new("goal.distance_km", "Give more than 0 and at most 1000 km."));
    }
    if out_int(g.target_seconds, 60, 7 * 86_400) {
        more.push(FieldError::new("goal.target_seconds", "Give 60 seconds to 7 days."));
    }
    if out_int(g.target_watts, 50, 700) {
        more.push(FieldError::new("goal.target_watts", "Give 50 to 700 W."));
    }
    if out_int(g.target_pace_s_per_km, 120, 720) {
        more.push(FieldError::new("goal.target_pace_s_per_km", "Give 2:00 to 12:00 a kilometre, in seconds."));
    }
    if out_int(g.sessions_per_week, 1, 14) {
        more.push(FieldError::new("goal.sessions_per_week", "Give 1 to 14 sessions a week."));
    }
    if out(g.weekly_distance_km, 0.0, 2000.0) {
        more.push(FieldError::new("goal.weekly_distance_km", "Give more than 0 and at most 2000 km a week."));
    }
    if out(g.weekly_hours, 0.0, 40.0) {
        more.push(FieldError::new("goal.weekly_hours", "Give more than 0 and at most 40 hours a week."));
    }
    if g.template.is_some() {
        // A running template's own ranges (the planner's `RunGoal`), on fields the ranges above let through.
        let mut narrower = |bad: bool, field: &str, message: &str| {
            if bad && !more.iter().any(|e| e.field == field) {
                more.push(FieldError::new(field, message));
            }
        };
        narrower(out(g.distance_km, 0.0, 100.0), "goal.distance_km", "Give more than 0 and at most 100 km.");
        narrower(out_int(g.target_seconds, 60, 86_400), "goal.target_seconds", "Give 60 seconds to 24 hours.");
        narrower(out_int(g.sessions_per_week, 2, 7), "goal.sessions_per_week", "Give 2 to 7 runs a week.");
        narrower(
            out(g.weekly_distance_km, 0.0, 250.0),
            "goal.weekly_distance_km",
            "Give more than 0 and at most 250 km a week.",
        );
        narrower(out_int(g.long_run_day, 0, 6), "goal.long_run_day", "Give a day from 0 (Monday) to 6 (Sunday).");
        narrower(out_int(g.run_minutes, 0, 60), "goal.run_minutes", "Give 0 to 60 minutes.");
        narrower(out_int(g.weeks_off, 0, 104), "goal.weeks_off", "Give 0 to 104 weeks.");
        if let Some(race) = g.recent_race
            && (out(Some(race.distance_km), 0.0, 100.0) || out_int(Some(race.seconds), 60, 86_400))
        {
            narrower(
                true,
                "goal.recent_race",
                "Give a race of more than 0 and at most 100 km, in 60 seconds to 24 hours.",
            );
        }
    }
    errors.extend(more);

    match (name, start, errors.is_empty()) {
        (Some(name), Some(start_date), true) => Ok((
            NewPlan {
                name,
                sport: req.sport,
                goal_type: req.goal_type,
                goal,
                start_date,
                end_date: end,
                priority: req.priority,
            },
            req.merge,
        )),
        _ => Err(errors),
    }
}

fn unused(present: bool, field: &str, errors: &mut Vec<FieldError>) {
    if present {
        errors.push(FieldError::new(field, "This goal type and sport don't use it: leave it out."));
    }
}

/// A running plan with a template: the template takes the goal type, the length with an end date, and the goal fields
/// its table names (`RunGoal` in `contracts/planner.yaml`); every other goal field is refused.
fn check_template(
    req: &PlanRequest,
    template: RunTemplate,
    start: Option<NaiveDate>,
    end: Option<NaiveDate>,
    more: &mut Vec<FieldError>,
) {
    let g = &req.goal;
    if req.sport != PlanSport::Run {
        more.push(FieldError::new("goal.template", "Only a running plan has a template."));
    }
    if !template.goal_types().contains(&req.goal_type) {
        more.push(FieldError::new("goal_type", "This running plan doesn't take this goal type."));
    }
    if req.goal_type == GoalType::Event && req.end_date.is_none() {
        more.push(FieldError::new("end_date", "An event plan ends on the event's date: give it."));
    }
    let (fewest, most) = template.weeks();
    if let (Some(start), Some(end)) = (start, end)
        && !(fewest..=most).contains(&super::race_weeks(start, end))
    {
        more.push(FieldError::new(
            "end_date",
            &format!("This running plan runs {fewest} to {most} weeks, its last included."),
        ));
    }
    let reads = template.reads();
    for (present, field) in [
        (g.event_name.is_some() && req.goal_type != GoalType::Event, "event_name"),
        (g.race_type.is_some(), "race_type"),
        (g.custom_legs_km.is_some(), "custom_legs_km"),
        (g.metric.is_some(), "metric"),
        (g.target_watts.is_some(), "target_watts"),
        (g.target_pace_s_per_km.is_some(), "target_pace_s_per_km"),
        (g.weekly_hours.is_some(), "weekly_hours"),
        (g.distance_km.is_some() && !reads.contains(&"distance_km"), "distance_km"),
        (g.target_seconds.is_some() && !reads.contains(&"target_seconds"), "target_seconds"),
        (g.weekly_distance_km.is_some() && !reads.contains(&"weekly_distance_km"), "weekly_distance_km"),
        (g.run_minutes.is_some() && !reads.contains(&"run_minutes"), "run_minutes"),
        (g.weeks_off.is_some() && !reads.contains(&"weeks_off"), "weeks_off"),
    ] {
        if present {
            more.push(FieldError::new(&format!("goal.{field}"), "This running plan doesn't use it: leave it out."));
        }
    }
}

/// A plan without a template: its goal type and sport take the goal's fields.
fn check_goal_type(req: &PlanRequest, start: Option<NaiveDate>, end: Option<NaiveDate>, more: &mut Vec<FieldError>) {
    let g = &req.goal;
    for (present, field) in [
        (g.long_run_day.is_some(), "goal.long_run_day"),
        (g.run_minutes.is_some(), "goal.run_minutes"),
        (g.weeks_off.is_some(), "goal.weeks_off"),
        (g.recent_race.is_some(), "goal.recent_race"),
    ] {
        unused(present, field, more);
    }
    match req.goal_type {
        GoalType::Event => {
            if req.end_date.is_none() {
                more.push(FieldError::new("end_date", "An event plan ends on the event's date: give it."));
            }
            let triathlon = req.sport == PlanSport::Triathlon;
            match (triathlon, g.race_type) {
                (true, None) => more.push(FieldError::new("goal.race_type", "Give the triathlon's distance.")),
                (false, Some(_)) => unused(true, "goal.race_type", more),
                _ => {}
            }
            let custom = g.race_type == Some(RaceType::Custom);
            if custom && g.custom_legs_km.is_none() {
                more.push(FieldError::new("goal.custom_legs_km", "Give a custom race's swim, bike and run distances."));
            }
            unused(!custom && g.custom_legs_km.is_some(), "goal.custom_legs_km", more);
            if let Some(legs) = g.custom_legs_km
                && [legs.swim, legs.bike, legs.run].iter().any(|km| !(*km > 0.0 && *km <= 1000.0))
            {
                more.push(FieldError::new("goal.custom_legs_km", "Give each leg more than 0 and at most 1000 km."));
            }
            unused(triathlon && g.distance_km.is_some(), "goal.distance_km", more);
            if triathlon
                && let (Some(start), Some(end)) = (start, end)
                && !(RACE_WEEKS.0..=RACE_WEEKS.1).contains(&super::race_weeks(start, end))
            {
                more.push(FieldError::new("start_date", "Start a triathlon plan 6 to 52 weeks before the race."));
            }
            unused(g.metric.is_some(), "goal.metric", more);
            unused(g.target_watts.is_some(), "goal.target_watts", more);
            unused(g.target_pace_s_per_km.is_some(), "goal.target_pace_s_per_km", more);
        }
        GoalType::Performance => {
            match (g.metric, req.sport) {
                (None, _) => more.push(FieldError::new("goal.metric", "Give what the plan measures.")),
                (Some(Metric::RaceTime), PlanSport::Run | PlanSport::Bike) => {
                    if g.distance_km.is_none() {
                        more.push(FieldError::new("goal.distance_km", "Give the distance the time is over."));
                    }
                    if g.target_seconds.is_none() {
                        more.push(FieldError::new("goal.target_seconds", "Give the time aimed for."));
                    }
                }
                (Some(Metric::Ftp), PlanSport::Bike) if g.target_watts.is_none() => {
                    more.push(FieldError::new("goal.target_watts", "Give the FTP aimed for."));
                }
                (Some(Metric::ThresholdPace), PlanSport::Run) if g.target_pace_s_per_km.is_none() => {
                    more.push(FieldError::new("goal.target_pace_s_per_km", "Give the threshold pace aimed for."));
                }
                (Some(Metric::Ftp), PlanSport::Bike) | (Some(Metric::ThresholdPace), PlanSport::Run) => {}
                (Some(_), _) => more.push(FieldError::new("goal.metric", "This sport doesn't measure that.")),
            }
            if req.sport == PlanSport::Triathlon {
                more.push(FieldError::new("goal_type", "A triathlon plan is an event plan."));
            }
            let metric = g.metric;
            unused(metric != Some(Metric::Ftp) && g.target_watts.is_some(), "goal.target_watts", more);
            unused(
                metric != Some(Metric::ThresholdPace) && g.target_pace_s_per_km.is_some(),
                "goal.target_pace_s_per_km",
                more,
            );
            unused(metric != Some(Metric::RaceTime) && g.distance_km.is_some(), "goal.distance_km", more);
            unused(metric != Some(Metric::RaceTime) && g.target_seconds.is_some(), "goal.target_seconds", more);
            unused(g.event_name.is_some(), "goal.event_name", more);
            unused(g.race_type.is_some(), "goal.race_type", more);
            unused(g.custom_legs_km.is_some(), "goal.custom_legs_km", more);
        }
        GoalType::Habit => {
            if req.sport == PlanSport::Triathlon {
                more.push(FieldError::new("goal_type", "A triathlon plan is an event plan."));
            }
            for (present, field) in [
                (g.event_name.is_some(), "goal.event_name"),
                (g.race_type.is_some(), "goal.race_type"),
                (g.custom_legs_km.is_some(), "goal.custom_legs_km"),
                (g.distance_km.is_some(), "goal.distance_km"),
                (g.target_seconds.is_some(), "goal.target_seconds"),
                (g.metric.is_some(), "goal.metric"),
                (g.target_watts.is_some(), "goal.target_watts"),
                (g.target_pace_s_per_km.is_some(), "goal.target_pace_s_per_km"),
            ] {
                unused(present, field, more);
            }
        }
    }
    if req.goal_type != GoalType::Habit {
        for (present, field) in [
            (g.sessions_per_week.is_some(), "goal.sessions_per_week"),
            (g.weekly_distance_km.is_some(), "goal.weekly_distance_km"),
            (g.weekly_hours.is_some(), "goal.weekly_hours"),
        ] {
            unused(present, field, more);
        }
    }
}

/// `GET /api/v1/plans?time_zone=`: every plan of the user, the oldest first, ended ones included, with their progress
/// on the user's date.
pub async fn list_plans(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    params: Result<Query<ZoneParams>, QueryRejection>,
) -> Result<Json<PlanList>, ApiError> {
    let today = today_for_read(&state, &auth.scope, params, &id).await?;
    let plans = super::list(&state.db, &auth.scope).await.map_err(failed(&id))?;
    Ok(Json(PlanList { plans: plans.into_iter().map(|p| view(p, today)).collect() }))
}

/// `POST /api/v1/plans?time_zone=`: a new plan (`201`), or, with `merge`, the plan of its sport it was merged into
/// (`200`). The weeks ahead are solved again.
pub async fn create_plan(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    params: Result<Query<ZoneParams>, QueryRejection>,
    ApiJson(req): ApiJson<PlanRequest>,
) -> Result<(StatusCode, Json<PlanView>), ApiError> {
    let Ok(Query(params)) = params else {
        return Err(ApiError::invalid_request(vec![FieldError::new("time_zone", "Give an IANA time zone.")], &id));
    };
    let today = today_in(&state, &auth.scope, &params, &id).await?;
    let (new, merge) = check_request(req, today).map_err(|f| ApiError::invalid_request(f, &id))?;
    let (plan, created) = super::create(&state.db, &auth.scope, new, merge, today).await.map_err(failed(&id))?;
    resolve_weeks(&state, &auth.scope, &id).await?;
    tracing::info!(created, "plan saved");
    let status = if created { StatusCode::CREATED } else { StatusCode::OK };
    Ok((status, Json(view(plan, today))))
}

/// `POST /api/v1/plans/preview?time_zone=`: the plan the request would start (or the plan it would be merged into),
/// with its phases, weekly targets, goal check and first week, without storing anything.
pub async fn preview_plan(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    params: Result<Query<ZoneParams>, QueryRejection>,
    ApiJson(req): ApiJson<PlanRequest>,
) -> Result<Json<PreviewView>, ApiError> {
    let Ok(Query(params)) = params else {
        return Err(ApiError::invalid_request(vec![FieldError::new("time_zone", "Give an IANA time zone.")], &id));
    };
    let zone: Zone = zone_of(params.time_zone.as_deref()).map_err(|f| ApiError::invalid_request(vec![f], &id))?;
    let now = db::now_ms();
    let today = zone.local(DateTime::from_timestamp_millis(now).unwrap_or_default()).date();
    let (new, merge) = check_request(req, today).map_err(|f| ApiError::invalid_request(f, &id))?;
    let preview = super::preview::preview(&state, &auth.scope, new, merge, &zone, now).await.map_err(|e| match e {
        PreviewError::Plan(e) => failed(&id)(e),
        PreviewError::Solve(e) => preview_failed(e, &id),
    })?;
    let (phases, weeks) = preview.overview.map(|o| (o.phases, o.weeks)).unwrap_or_default();
    Ok(Json(PreviewView {
        buildable: preview.plan.buildable(),
        merged_into: preview.merged.then(|| preview.plan.id.clone()),
        priority: preview.plan.priority,
        phases,
        weeks,
        goal_check: preview.goal_check,
        first_week: preview.first_week,
    }))
}

fn preview_failed(e: SolveError, id: &RequestId) -> ApiError {
    match e {
        SolveError::Planner(PlannerError::InvalidGoal) => ApiError::invalid_request(
            vec![FieldError::new("end_date", "This race date leaves no plan from the start date.")],
            id,
        ),
        SolveError::Planner(p) => {
            tracing::warn!(code = p.code(), "a plan could not be previewed");
            ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "planner_unavailable",
                "The planner can't preview plans right now: try again soon.",
                id,
            )
        }
        SolveError::NotMonday | SolveError::Database | SolveError::Corrupt => {
            tracing::error!(code = e.code(), "a plan could not be previewed");
            ApiError::internal(id)
        }
    }
}

/// `GET /api/v1/plans/{id}?time_zone=`.
pub async fn get_plan(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(plan_id): Path<String>,
    params: Result<Query<ZoneParams>, QueryRejection>,
) -> Result<Json<PlanView>, ApiError> {
    let plan = super::get(&state.db, &auth.scope, &plan_id).await.map_err(failed(&id))?;
    let Some(plan) = plan else { return Err(ApiError::not_found(&id)) };
    let today = today_for_read(&state, &auth.scope, params, &id).await?;
    Ok(Json(view(plan, today)))
}

/// `PATCH /api/v1/plans/{id}?time_zone=`: renames a plan, changes its priority, pauses, resumes or ends it. A change
/// of priority or status solves the weeks ahead again.
pub async fn change_plan(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(plan_id): Path<String>,
    params: Result<Query<ZoneParams>, QueryRejection>,
    ApiJson(req): ApiJson<ChangeRequest>,
) -> Result<Json<PlanView>, ApiError> {
    let Ok(Query(params)) = params else {
        return Err(ApiError::invalid_request(vec![FieldError::new("time_zone", "Give an IANA time zone.")], &id));
    };
    let name = match req.name.as_deref() {
        None => None,
        Some(name) => Some(clean_name(name).ok_or_else(|| {
            ApiError::invalid_request(
                vec![FieldError::new("name", "Give the plan a name of 1 to 100 characters.")],
                &id,
            )
        })?),
    };
    // A plan of another user is not found, before anything is recorded.
    let before = super::get(&state.db, &auth.scope, &plan_id).await.map_err(failed(&id))?;
    let Some(before) = before else { return Err(ApiError::not_found(&id)) };
    let today = today_in(&state, &auth.scope, &params, &id).await?;
    let change = Change { name, priority: req.priority, status: req.status };
    let plan = super::update(&state.db, &auth.scope, &plan_id, &change, today).await.map_err(failed(&id))?;
    if plan.priority != before.priority || plan.status != before.status {
        resolve_weeks(&state, &auth.scope, &id).await?;
    }
    tracing::info!("plan changed");
    Ok(Json(view(plan, today)))
}

/// `GET /api/v1/planning-settings`.
pub async fn get_planning_settings(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
) -> Result<Json<PlanningSettingsView>, ApiError> {
    let settings = super::planning_settings(&state.db, &auth.scope).await.map_err(failed(&id))?;
    Ok(Json(settings_view(settings)))
}

/// `PUT /api/v1/planning-settings`: replaces the planning settings. The fields Pulse holds itself are refused; the
/// planner checks the rest when it next builds or solves. The plans' weeks are built again from this week on and the
/// weeks ahead solved again.
pub async fn put_planning_settings(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    ApiJson(req): ApiJson<PlanningSettingsRequest>,
) -> Result<Json<PlanningSettingsView>, ApiError> {
    let mut fields: Vec<FieldError> = OWNED_FIELDS
        .iter()
        .filter(|f| req.settings.contains_key(**f))
        .map(|f| FieldError::new(&format!("settings.{f}"), "Pulse sets this itself: leave it out."))
        .collect();
    if serde_json::to_vec(&req.settings).map_or(usize::MAX, |b| b.len()) > super::MAX_SETTINGS_BYTES {
        fields.push(FieldError::new("settings", "Keep the planning settings under 64 KB."));
    }
    if !fields.is_empty() {
        return Err(ApiError::invalid_request(fields, &id));
    }
    super::set_planning_settings(&state.db, &auth.scope, &req.settings, db::now_ms()).await.map_err(failed(&id))?;
    resolve_weeks(&state, &auth.scope, &id).await?;
    tracing::info!("planning settings saved");
    let settings = super::planning_settings(&state.db, &auth.scope).await.map_err(failed(&id))?;
    Ok(Json(settings_view(settings)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn req(body: Value) -> PlanRequest {
        serde_json::from_value(body).unwrap()
    }

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2027, 1, 4).unwrap()
    }

    fn fields(body: Value) -> Vec<String> {
        check_request(req(body), today()).err().unwrap_or_default().into_iter().map(|f| f.field).collect()
    }

    #[test]
    fn a_triathlon_is_an_event_with_its_distance_and_length() {
        let ok = json!({
            "name": "Lake sprint", "sport": "triathlon", "goal_type": "event", "start_date": "2027-01-04",
            "end_date": "2027-05-02", "goal": {"race_type": "sprint", "target_seconds": 5400}
        });
        let (plan, merge) = check_request(req(ok.clone()), today()).unwrap();
        assert_eq!(plan.goal.race_type, Some(RaceType::Sprint));
        assert!(!merge);
        let mut short = ok.clone();
        short["end_date"] = json!("2027-01-31");
        assert_eq!(fields(short), ["start_date"]);
        let mut no_distance = ok.clone();
        no_distance["goal"] = json!({});
        assert_eq!(fields(no_distance), ["goal.race_type"]);
        let mut habit = ok;
        habit["goal_type"] = json!("habit");
        habit["goal"] = json!({});
        assert_eq!(fields(habit), ["goal_type"]);
    }

    #[test]
    fn a_goal_has_only_its_goal_types_fields() {
        let ftp = json!({
            "name": "FTP", "sport": "bike", "goal_type": "performance", "start_date": "2027-01-04",
            "goal": {"metric": "ftp", "target_watts": 280}
        });
        assert!(check_request(req(ftp.clone()), today()).is_ok());
        let mut extra = ftp.clone();
        extra["goal"]["weekly_hours"] = json!(6);
        extra["goal"]["target_seconds"] = json!(1200);
        assert_eq!(fields(extra), ["goal.target_seconds", "goal.weekly_hours"]);
        let mut wrong_sport = ftp.clone();
        wrong_sport["sport"] = json!("run");
        assert_eq!(fields(wrong_sport), ["goal.metric"]);
        let mut low = ftp;
        low["goal"]["target_watts"] = json!(20);
        assert_eq!(fields(low), ["goal.target_watts"]);
    }

    #[test]
    fn dates_and_names_are_checked() {
        let habit = json!({
            "name": "  Run   three times ", "sport": "run", "goal_type": "habit", "start_date": "2027-01-04",
            "goal": {"sessions_per_week": 3}
        });
        assert_eq!(check_request(req(habit.clone()), today()).unwrap().0.name, "Run three times");
        let mut past = habit.clone();
        past["start_date"] = json!("2026-12-01");
        past["end_date"] = json!("2026-12-20");
        assert_eq!(fields(past), ["end_date"]);
        let mut bad = habit.clone();
        bad["start_date"] = json!("Jan 4");
        bad["name"] = json!(" ");
        assert_eq!(fields(bad), ["name", "start_date"]);
        let mut event = habit;
        event["goal_type"] = json!("event");
        event["goal"] = json!({"distance_km": 10});
        assert_eq!(fields(event), ["end_date"]);
    }

    #[test]
    fn a_running_template_takes_its_goal_types_length_and_inputs() {
        let half = json!({
            "name": "Half", "sport": "run", "goal_type": "event", "start_date": "2027-01-04", "end_date": "2027-04-04",
            "goal": {
                "template": "half-marathon", "event_name": "Riverside", "target_seconds": 6300, "sessions_per_week": 4,
                "long_run_day": 5, "recent_race": {"distance_km": 10, "seconds": 2880}
            }
        });
        let (plan, _) = check_request(req(half.clone()), today()).unwrap();
        assert_eq!(plan.goal.template, Some(RunTemplate::HalfMarathon));
        assert_eq!(plan.goal.long_run_day, Some(5));
        // 13 weeks: a half marathon runs 10 to 16.
        let mut short = half.clone();
        short["end_date"] = json!("2027-02-14");
        assert_eq!(fields(short), ["end_date"]);
        let mut no_race = half.clone();
        no_race.as_object_mut().unwrap().remove("end_date");
        assert_eq!(fields(no_race), ["end_date"]);
        let mut habit = half.clone();
        habit["goal_type"] = json!("habit");
        assert_eq!(fields(habit), ["goal_type", "goal.event_name"]);
        let mut extra = half.clone();
        extra["goal"]["weeks_off"] = json!(3);
        extra["goal"]["weekly_distance_km"] = json!(40);
        assert_eq!(fields(extra), ["goal.weekly_distance_km", "goal.weeks_off"]);
        let mut ranges = half.clone();
        ranges["goal"]["sessions_per_week"] = json!(1);
        ranges["goal"]["long_run_day"] = json!(7);
        ranges["goal"]["target_seconds"] = json!(90_000);
        ranges["goal"]["recent_race"]["seconds"] = json!(30);
        assert_eq!(
            fields(ranges),
            ["goal.target_seconds", "goal.sessions_per_week", "goal.long_run_day", "goal.recent_race"]
        );
        let mut bike = half;
        bike["sport"] = json!("bike");
        assert_eq!(fields(bike), ["goal.template"]);

        // Habits without a date: start running reads the minutes run now, return to running the weeks off.
        let start = json!({
            "name": "Start", "sport": "run", "goal_type": "habit", "start_date": "2027-01-04",
            "goal": {"template": "start-running", "run_minutes": 1}
        });
        assert!(check_request(req(start.clone()), today()).is_ok());
        let mut wrong = start;
        wrong["goal"]["template"] = json!("return-to-running");
        assert_eq!(fields(wrong.clone()), ["goal.run_minutes"]);
        wrong["goal"] = json!({"template": "return-to-running", "weeks_off": 6});
        assert!(check_request(req(wrong), today()).is_ok());
        // A personal best is a performance or an event, without a metric.
        let best = json!({
            "name": "PB", "sport": "run", "goal_type": "performance", "start_date": "2027-01-04", "end_date": "2027-03-14",
            "goal": {"template": "personal-best", "distance_km": 5, "target_seconds": 1260}
        });
        assert!(check_request(req(best.clone()), today()).is_ok());
        let mut metric = best;
        metric["goal"]["metric"] = json!("race_time");
        assert_eq!(fields(metric), ["goal.metric"]);
    }

    #[test]
    fn a_plan_without_a_template_refuses_the_template_inputs() {
        let habit = json!({
            "name": "Runs", "sport": "run", "goal_type": "habit", "start_date": "2027-01-04",
            "goal": {"sessions_per_week": 3, "long_run_day": 6, "weeks_off": 2}
        });
        assert_eq!(fields(habit), ["goal.long_run_day", "goal.weeks_off"]);
    }
}
