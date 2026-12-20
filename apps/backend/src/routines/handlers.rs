//! The routine endpoints of `contracts/openapi.yaml`: list, create, read, replace and delete the user's routines. Each
//! exercise is answered with the exercise it resolved to and the muscles it trains, or as unmapped. Each routine says
//! its place in the program's rotation; the list also says when each was last done and which is next. Messages name
//! the field, never its value.

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Extension, Path, Query, State};
use axum::http::StatusCode;
use chrono::{NaiveDate, TimeDelta};
use serde::{Deserialize, Serialize};

use super::{NewRoutine, Routine, RoutineError, RoutineExercise};
use crate::activities::{self, ActivitiesError};
use crate::app::AppState;
use crate::auth::AuthUser;
use crate::error::{ApiError, FieldError};
use crate::exercises::handlers::{MuscleView, muscle_views};
use crate::exercises::{self, ExerciseError, MAX_NAME_CHARS, Resolver, exercise_key};
use crate::instant::rfc3339;
use crate::json::ApiJson;
use crate::request_id::RequestId;
use crate::strength::{self, handlers::zone_of};

/// The longest routine name accepted, in characters.
pub const MAX_ROUTINE_NAME_CHARS: usize = 100;
/// The most exercises one routine takes.
pub const MAX_EXERCISES: usize = 50;
/// The most template sets of one exercise.
pub const MAX_SETS: i64 = 20;
/// The most template reps of one set.
pub const MAX_REPS: i64 = 100;
/// The most reps in reserve a routine exercise's sets can be set to end with.
pub const MAX_RIR: i64 = 10;
/// The longest usual length of a routine, in minutes.
pub const MAX_USUAL_MINUTES: i64 = 600;
/// How far back the list looks for when each routine was last done.
pub const LAST_DONE_DAYS: i64 = 365;

#[derive(Debug, Deserialize)]
pub struct ListParams {
    #[serde(default)]
    pub time_zone: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RoutineRequest {
    pub name: String,
    #[serde(default)]
    pub usual_minutes: Option<i64>,
    #[serde(default)]
    pub in_rotation: Option<bool>,
    pub exercises: Vec<RoutineExerciseRequest>,
}

#[derive(Debug, Deserialize)]
pub struct RoutineExerciseRequest {
    pub name: String,
    #[serde(default)]
    pub exercise_id: Option<String>,
    pub sets: i64,
    pub reps_min: i64,
    #[serde(default)]
    pub reps_max: Option<i64>,
    #[serde(default)]
    pub rir: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct RoutineView {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usual_minutes: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation_position: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_done_on: Option<String>,
    pub exercises: Vec<RoutineExerciseView>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct RoutineExerciseView {
    pub name: String,
    pub mapped: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exercise_id: Option<String>,
    pub sets: i64,
    pub reps_min: i64,
    pub reps_max: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rir: Option<i64>,
    pub muscles: Vec<MuscleView>,
}

#[derive(Debug, Serialize)]
pub struct RoutineList {
    pub routines: Vec<RoutineView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_routine_id: Option<String>,
}

fn view(routine: Routine, resolver: &Resolver) -> RoutineView {
    let exercises = routine
        .exercises
        .into_iter()
        .map(|e| {
            let resolved = resolver.resolve(e.exercise_id.as_deref(), &e.name);
            RoutineExerciseView {
                mapped: resolved.is_some(),
                exercise_id: resolved.as_ref().map(|r| r.exercise_id.clone()),
                muscles: resolved.as_ref().map(|r| muscle_views(&r.mapping)).unwrap_or_default(),
                name: e.name,
                sets: e.sets,
                reps_min: e.reps_min,
                reps_max: e.reps_max,
                rir: e.rir,
            }
        })
        .collect();
    RoutineView {
        id: routine.id,
        name: routine.name,
        usual_minutes: routine.usual_minutes,
        rotation_position: routine.rotation_position,
        last_done_on: None,
        exercises,
        created_at: rfc3339(routine.created_at),
        updated_at: rfc3339(routine.updated_at),
    }
}

fn internal(id: &RequestId) -> impl FnOnce(RoutineError) -> ApiError + '_ {
    move |_| {
        tracing::error!("a routine query failed");
        ApiError::internal(id)
    }
}

fn exercise_internal(id: &RequestId) -> impl FnOnce(ExerciseError) -> ApiError + '_ {
    move |_| {
        tracing::error!("an exercise query failed");
        ApiError::internal(id)
    }
}

fn name_taken(id: &RequestId) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "routine_name_taken", "You already have a routine of that name.", id)
}

/// Checks a routine request against the limits above. An `exercise_id` must name a catalogue exercise or one of the
/// user's own (`resolver`); another user's exercise is unknown here.
pub fn check_request(req: RoutineRequest, resolver: &Resolver) -> Result<NewRoutine, Vec<FieldError>> {
    let mut errors = Vec::new();
    let name = req.name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() || name.chars().count() > MAX_ROUTINE_NAME_CHARS {
        errors.push(FieldError::new("name", "Give the routine a name of 1 to 100 characters."));
    }
    if req.usual_minutes.is_some_and(|m| !(1..=MAX_USUAL_MINUTES).contains(&m)) {
        errors.push(FieldError::new("usual_minutes", "Give 1 to 600 minutes, or leave it out."));
    }
    if req.exercises.is_empty() || req.exercises.len() > MAX_EXERCISES {
        errors.push(FieldError::new("exercises", "Give 1 to 50 exercises."));
    }
    let mut exercises = Vec::with_capacity(req.exercises.len());
    for (i, e) in req.exercises.into_iter().enumerate() {
        let field = |name: &str| format!("exercises[{i}].{name}");
        let exercise_name = e.name.trim().to_owned();
        if exercise_name.is_empty()
            || exercise_name.chars().count() > MAX_NAME_CHARS
            || exercise_key(&exercise_name).is_empty()
        {
            errors.push(FieldError::new(&field("name"), "Give the exercise a name of 1 to 100 characters."));
        }
        if let Some(id) = &e.exercise_id
            && !resolver.knows_id(id)
        {
            errors.push(FieldError::new(&field("exercise_id"), "Not an exercise you can pick."));
        }
        if !(1..=MAX_SETS).contains(&e.sets) {
            errors.push(FieldError::new(&field("sets"), "Give 1 to 20 sets."));
        }
        if !(1..=MAX_REPS).contains(&e.reps_min) {
            errors.push(FieldError::new(&field("reps_min"), "Give 1 to 100 reps."));
        }
        let reps_max = e.reps_max.unwrap_or(e.reps_min);
        if e.reps_max.is_some() && !(e.reps_min.max(1)..=MAX_REPS).contains(&reps_max) {
            errors.push(FieldError::new(&field("reps_max"), "Give reps_min to 100 reps, or leave it out."));
        }
        if e.rir.is_some_and(|rir| !(0..=MAX_RIR).contains(&rir)) {
            errors.push(FieldError::new(&field("rir"), "Give 0 to 10 reps in reserve, or leave it out."));
        }
        exercises.push(RoutineExercise {
            name: exercise_name,
            exercise_id: e.exercise_id,
            sets: e.sets,
            reps_min: e.reps_min,
            reps_max,
            rir: e.rir,
        });
    }
    if errors.is_empty() {
        Ok(NewRoutine { name, usual_minutes: req.usual_minutes, in_rotation: req.in_rotation, exercises })
    } else {
        Err(errors)
    }
}

/// When each routine was last done (by routine id) and the one likeliest next, on `today`.
#[derive(Debug, Default, PartialEq)]
pub struct Done {
    pub last_done: std::collections::HashMap<String, NaiveDate>,
    pub next: Option<String>,
}

/// When each of `routines` was last done in the [`LAST_DONE_DAYS`] up to `today`, from the linked sessions among
/// `activities` (in start order, up to `today`), and the routine likeliest next
/// ([`strength::next_routine`], from the linked sessions of the last [`strength::HISTORY_DAYS`], as Train ranks it).
pub fn done(
    activities: &[activities::Activity],
    links: &[strength::Link],
    routines: &[Routine],
    today: NaiveDate,
) -> Done {
    let history = strength::linked(activities, links, routines);
    let last_done = strength::last_done(&history).into_iter().map(|(id, d)| (id.to_owned(), d)).collect();
    let earliest = today - TimeDelta::days(strength::HISTORY_DAYS);
    let recent: Vec<(NaiveDate, &str)> = history.into_iter().filter(|(d, _)| *d >= earliest && *d <= today).collect();
    let next = strength::next_routine(&recent, routines, today).map(|r| r.id.clone());
    Done { last_done, next }
}

#[derive(Debug)]
enum DoneFailure {
    Database,
    Corrupt,
}

impl From<ActivitiesError> for DoneFailure {
    fn from(e: ActivitiesError) -> Self {
        match e {
            ActivitiesError::Database(_) => DoneFailure::Database,
            ActivitiesError::Corrupt => DoneFailure::Corrupt,
        }
    }
}

impl From<sqlx::Error> for DoneFailure {
    fn from(_: sqlx::Error) -> Self {
        DoneFailure::Database
    }
}

/// `GET /api/v1/routines?time_zone=`: the user's routines, by name, each with when it was last done, and the one
/// likeliest next. Dates are local to `time_zone` (UTC without one).
pub async fn list_routines(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    params: Result<Query<ListParams>, QueryRejection>,
) -> Result<Json<RoutineList>, ApiError> {
    let Ok(Query(params)) = params else {
        return Err(ApiError::invalid_request(vec![FieldError::new("time_zone", "Give one time zone.")], &id));
    };
    let zone = zone_of(params.time_zone.as_deref()).map_err(|f| ApiError::invalid_request(vec![f], &id))?;
    let pool = &state.db;
    let user = &auth.scope;
    let resolver = Resolver::load(pool, user).await.map_err(exercise_internal(&id))?;
    let routines = super::list(pool, user).await.map_err(internal(&id))?;
    let today = crate::days::local_date(&zone, crate::db::now_ms());
    let read = async {
        let activities = activities::between(pool, user, today - TimeDelta::days(LAST_DONE_DAYS), today, &zone).await?;
        let links = strength::links(pool, user).await?;
        Ok::<_, DoneFailure>(done(&activities, &links, &routines, today))
    };
    let done = read.await.map_err(|e| {
        let kind = match e {
            DoneFailure::Database => "database",
            DoneFailure::Corrupt => "corrupt",
        };
        tracing::error!(kind, "reading when routines were last done failed");
        ApiError::internal(&id)
    })?;
    let views = routines
        .into_iter()
        .map(|r| {
            let last = done.last_done.get(&r.id).map(|d| d.format("%Y-%m-%d").to_string());
            RoutineView { last_done_on: last, ..view(r, &resolver) }
        })
        .collect();
    Ok(Json(RoutineList { routines: views, next_routine_id: done.next }))
}

/// `POST /api/v1/routines`: adds a routine.
pub async fn create_routine(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    ApiJson(req): ApiJson<RoutineRequest>,
) -> Result<(StatusCode, Json<RoutineView>), ApiError> {
    let resolver = Resolver::load(&state.db, &auth.scope).await.map_err(exercise_internal(&id))?;
    let new = check_request(req, &resolver).map_err(|fields| ApiError::invalid_request(fields, &id))?;
    match super::create(&state.db, &auth.scope, &new).await {
        Ok(routine) => {
            tracing::info!(exercises = new.exercises.len(), "routine created");
            Ok((StatusCode::CREATED, Json(view(routine, &resolver))))
        }
        Err(RoutineError::NameTaken) => Err(name_taken(&id)),
        Err(other) => Err(internal(&id)(other)),
    }
}

/// `GET /api/v1/routines/{id}`: one of the user's routines.
pub async fn get_routine(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(routine_id): Path<String>,
) -> Result<Json<RoutineView>, ApiError> {
    let routine = super::get(&state.db, &auth.scope, &routine_id).await.map_err(internal(&id))?;
    let routine = routine.ok_or_else(|| ApiError::not_found(&id))?;
    let resolver = Resolver::load(&state.db, &auth.scope).await.map_err(exercise_internal(&id))?;
    Ok(Json(view(routine, &resolver)))
}

/// `PUT /api/v1/routines/{id}`: replaces one of the user's routines, its exercises included.
pub async fn replace_routine(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(routine_id): Path<String>,
    ApiJson(req): ApiJson<RoutineRequest>,
) -> Result<Json<RoutineView>, ApiError> {
    let resolver = Resolver::load(&state.db, &auth.scope).await.map_err(exercise_internal(&id))?;
    let new = check_request(req, &resolver).map_err(|fields| ApiError::invalid_request(fields, &id))?;
    match super::replace(&state.db, &auth.scope, &routine_id, &new).await {
        Ok(Some(routine)) => {
            tracing::info!(exercises = new.exercises.len(), "routine replaced");
            Ok(Json(view(routine, &resolver)))
        }
        Ok(None) => Err(ApiError::not_found(&id)),
        Err(RoutineError::NameTaken) => Err(name_taken(&id)),
        Err(other) => Err(internal(&id)(other)),
    }
}

/// `DELETE /api/v1/routines/{id}`: removes one of the user's routines.
pub async fn delete_routine(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(routine_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    if super::delete(&state.db, &auth.scope, &routine_id).await.map_err(internal(&id))? {
        tracing::info!("routine deleted");
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found(&id))
    }
}

// Keeps the exercises module's repository reachable from here for the docs above.
#[allow(unused_imports)]
use exercises as _;

#[cfg(test)]
mod tests {
    use super::*;

    fn check(value: serde_json::Value) -> Result<NewRoutine, Vec<String>> {
        let req: RoutineRequest = serde_json::from_value(value).unwrap();
        check_request(req, &Resolver::new(Vec::new())).map_err(|errors| errors.into_iter().map(|e| e.field).collect())
    }

    #[test]
    fn a_routine_is_checked_and_trimmed() {
        let routine = check(serde_json::json!({
            "name": "  Upper   A ",
            "usual_minutes": 60,
            "exercises": [
                { "name": " Bench Press ", "sets": 3, "reps_min": 6, "reps_max": 8, "rir": 1 },
                { "name": "Pull-Up", "exercise_id": "pull_up", "sets": 3, "reps_min": 8 },
            ],
        }))
        .unwrap();
        assert_eq!(routine.name, "Upper A");
        assert_eq!(routine.exercises[0].name, "Bench Press");
        assert_eq!((routine.exercises[0].reps_min, routine.exercises[0].reps_max), (6, 8));
        assert_eq!((routine.exercises[1].reps_min, routine.exercises[1].reps_max), (8, 8));
        assert_eq!((routine.exercises[0].rir, routine.exercises[1].rir), (Some(1), None));
    }

    #[test]
    fn a_bad_routine_is_refused_by_field() {
        let one = |e: serde_json::Value| serde_json::json!({ "name": "A", "exercises": [e] });
        let cases = [
            (
                serde_json::json!({ "name": "  ", "exercises": [{ "name": "Dip", "sets": 1, "reps_min": 1 }] }),
                vec!["name"],
            ),
            (
                serde_json::json!({ "name": "A", "usual_minutes": 0, "exercises": [{ "name": "Dip", "sets": 1, "reps_min": 1 }] }),
                vec!["usual_minutes"],
            ),
            (serde_json::json!({ "name": "A", "exercises": [] }), vec!["exercises"]),
            (one(serde_json::json!({ "name": "", "sets": 1, "reps_min": 1 })), vec!["exercises[0].name"]),
            (
                one(serde_json::json!({ "name": "Dip", "exercise_id": "not-mine", "sets": 1, "reps_min": 1 })),
                vec!["exercises[0].exercise_id"],
            ),
            (one(serde_json::json!({ "name": "Dip", "sets": 0, "reps_min": 1 })), vec!["exercises[0].sets"]),
            (one(serde_json::json!({ "name": "Dip", "sets": 21, "reps_min": 1 })), vec!["exercises[0].sets"]),
            (one(serde_json::json!({ "name": "Dip", "sets": 1, "reps_min": 0 })), vec!["exercises[0].reps_min"]),
            (
                one(serde_json::json!({ "name": "Dip", "sets": 1, "reps_min": 8, "reps_max": 6 })),
                vec!["exercises[0].reps_max"],
            ),
            (
                one(serde_json::json!({ "name": "Dip", "sets": 1, "reps_min": 8, "reps_max": 101 })),
                vec!["exercises[0].reps_max"],
            ),
            (one(serde_json::json!({ "name": "Dip", "sets": 1, "reps_min": 8, "rir": -1 })), vec!["exercises[0].rir"]),
            (one(serde_json::json!({ "name": "Dip", "sets": 1, "reps_min": 8, "rir": 11 })), vec!["exercises[0].rir"]),
        ];
        for (body, fields) in cases {
            assert_eq!(check(body.clone()).unwrap_err(), fields, "{body}");
        }
        let many: Vec<_> = (0..51).map(|_| serde_json::json!({ "name": "Dip", "sets": 1, "reps_min": 1 })).collect();
        assert_eq!(check(serde_json::json!({ "name": "A", "exercises": many })).unwrap_err(), ["exercises"]);
    }
}
