//! The routine endpoints of `contracts/openapi.yaml`: list, create, read, replace and delete the user's routines. Each
//! exercise is answered with the exercise it resolved to and the muscles it trains, or as unmapped. Messages name the
//! field, never its value.

use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};

use super::{NewRoutine, Routine, RoutineError, RoutineExercise};
use crate::app::AppState;
use crate::auth::AuthUser;
use crate::error::{ApiError, FieldError};
use crate::exercises::handlers::{MuscleView, muscle_views};
use crate::exercises::{self, ExerciseError, MAX_NAME_CHARS, Resolver, exercise_key};
use crate::instant::rfc3339;
use crate::json::ApiJson;
use crate::request_id::RequestId;

/// The longest routine name accepted, in characters.
pub const MAX_ROUTINE_NAME_CHARS: usize = 100;
/// The most exercises one routine takes.
pub const MAX_EXERCISES: usize = 50;
/// The most template sets of one exercise.
pub const MAX_SETS: i64 = 20;
/// The most template reps of one set.
pub const MAX_REPS: i64 = 100;
/// The longest usual length of a routine, in minutes.
pub const MAX_USUAL_MINUTES: i64 = 600;

#[derive(Debug, Deserialize)]
pub struct RoutineRequest {
    pub name: String,
    #[serde(default)]
    pub usual_minutes: Option<i64>,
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
}

#[derive(Debug, Serialize)]
pub struct RoutineView {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usual_minutes: Option<i64>,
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
    pub muscles: Vec<MuscleView>,
}

#[derive(Debug, Serialize)]
pub struct RoutineList {
    pub routines: Vec<RoutineView>,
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
            }
        })
        .collect();
    RoutineView {
        id: routine.id,
        name: routine.name,
        usual_minutes: routine.usual_minutes,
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
        exercises.push(RoutineExercise {
            name: exercise_name,
            exercise_id: e.exercise_id,
            sets: e.sets,
            reps_min: e.reps_min,
            reps_max,
        });
    }
    if errors.is_empty() { Ok(NewRoutine { name, usual_minutes: req.usual_minutes, exercises }) } else { Err(errors) }
}

/// `GET /api/v1/routines`: the user's routines, by name.
pub async fn list_routines(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
) -> Result<Json<RoutineList>, ApiError> {
    let resolver = Resolver::load(&state.db, &auth.scope).await.map_err(exercise_internal(&id))?;
    let routines = super::list(&state.db, &auth.scope).await.map_err(internal(&id))?;
    Ok(Json(RoutineList { routines: routines.into_iter().map(|r| view(r, &resolver)).collect() }))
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
                { "name": " Bench Press ", "sets": 3, "reps_min": 6, "reps_max": 8 },
                { "name": "Pull-Up", "exercise_id": "pull_up", "sets": 3, "reps_min": 8 },
            ],
        }))
        .unwrap();
        assert_eq!(routine.name, "Upper A");
        assert_eq!(routine.exercises[0].name, "Bench Press");
        assert_eq!((routine.exercises[0].reps_min, routine.exercises[0].reps_max), (6, 8));
        assert_eq!((routine.exercises[1].reps_min, routine.exercises[1].reps_max), (8, 8));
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
        ];
        for (body, fields) in cases {
            assert_eq!(check(body.clone()).unwrap_err(), fields, "{body}");
        }
        let many: Vec<_> = (0..51).map(|_| serde_json::json!({ "name": "Dip", "sets": 1, "reps_min": 1 })).collect();
        assert_eq!(check(serde_json::json!({ "name": "A", "exercises": many })).unwrap_err(), ["exercises"]);
    }
}
