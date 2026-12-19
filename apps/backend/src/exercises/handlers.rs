//! The exercise endpoints of `contracts/openapi.yaml`: the catalogue with the user's own exercises, mapping an
//! exercise the catalogue doesn't know (a custom exercise), and the routine exercises still unmapped. Messages name the
//! field, never its value.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};

use super::catalogue::{self, CatalogueExercise};
use super::{
    CustomExercise, ExerciseError, MAX_NAME_CHARS, Mapping, Modifier, Muscle, MuscleRole, NewCustomExercise,
    NewMapping, Resolver, Role, exercise_key,
};
use crate::app::AppState;
use crate::auth::AuthUser;
use crate::error::{ApiError, FieldError};
use crate::instant::rfc3339;
use crate::json::ApiJson;
use crate::request_id::RequestId;
use crate::routines;

/// One muscle an exercise trains, its role and its weight in the fatigue model.
#[derive(Debug, Serialize)]
pub struct MuscleView {
    pub muscle: Muscle,
    pub role: Role,
    pub weight: f64,
}

impl From<&MuscleRole> for MuscleView {
    fn from(m: &MuscleRole) -> Self {
        MuscleView { muscle: m.muscle, role: m.role, weight: m.role.weight() }
    }
}

pub fn muscle_views(mapping: &Mapping) -> Vec<MuscleView> {
    mapping.muscles.iter().map(MuscleView::from).collect()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExerciseSource {
    Catalogue,
    Custom,
}

#[derive(Debug, Serialize)]
pub struct ExerciseView {
    pub id: String,
    pub name: String,
    pub source: ExerciseSource,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub same_as: Option<String>,
    pub modifier: Modifier,
    pub muscles: Vec<MuscleView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

impl ExerciseView {
    fn catalogue(e: &CatalogueExercise) -> Self {
        let mapping = Mapping::of(e);
        ExerciseView {
            id: e.id.to_owned(),
            name: e.name.to_owned(),
            source: ExerciseSource::Catalogue,
            aliases: e.aliases.iter().map(|a| (*a).to_owned()).collect(),
            same_as: None,
            modifier: mapping.modifier,
            muscles: muscle_views(&mapping),
            created_at: None,
            updated_at: None,
        }
    }

    /// `None` for a custom exercise whose catalogue exercise no longer exists: it is left out until remapped.
    fn custom(e: &CustomExercise) -> Option<Self> {
        let mapping = e.mapping()?;
        Some(ExerciseView {
            id: e.id.clone(),
            name: e.name.clone(),
            source: ExerciseSource::Custom,
            aliases: Vec::new(),
            same_as: e.same_as.clone(),
            modifier: mapping.modifier,
            muscles: muscle_views(&mapping),
            created_at: Some(rfc3339(e.created_at)),
            updated_at: Some(rfc3339(e.updated_at)),
        })
    }
}

#[derive(Debug, Serialize)]
pub struct ExerciseList {
    pub exercises: Vec<ExerciseView>,
}

#[derive(Debug, Deserialize)]
pub struct ExerciseRequest {
    pub name: String,
    #[serde(default)]
    pub same_as: Option<String>,
    #[serde(default)]
    pub muscles: Option<Vec<MuscleRequest>>,
    #[serde(default)]
    pub modifier: Option<String>,
}

/// A muscle as the request writes it, read as text so a wrong name is refused with its field.
#[derive(Debug, Deserialize)]
pub struct MuscleRequest {
    pub muscle: String,
    pub role: String,
}

#[derive(Debug, Serialize)]
pub struct UnmappedExercise {
    pub name: String,
    pub routine_ids: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct UnmappedList {
    pub exercises: Vec<UnmappedExercise>,
}

fn internal(id: &RequestId) -> impl FnOnce(ExerciseError) -> ApiError + '_ {
    move |_| {
        tracing::error!("an exercise query failed");
        ApiError::internal(id)
    }
}

fn routine_internal(id: &RequestId) -> impl FnOnce(routines::RoutineError) -> ApiError + '_ {
    move |_| {
        tracing::error!("a routine query failed");
        ApiError::internal(id)
    }
}

fn name_taken(id: &RequestId) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "exercise_name_taken", "You already have an exercise of that name.", id)
}

/// Checks a custom exercise request: a name of 1 to [`MAX_NAME_CHARS`] characters, and either `same_as` (a catalogue
/// id, with no muscles or modifier) or `muscles` (each muscle once, at least one primary) with an optional modifier.
pub fn check_request(req: ExerciseRequest) -> Result<NewCustomExercise, Vec<FieldError>> {
    let mut errors = Vec::new();
    let name = req.name.trim().to_owned();
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS || exercise_key(&name).is_empty() {
        errors.push(FieldError::new("name", "Give the exercise a name of 1 to 100 characters."));
    }
    let mapping = match (req.same_as, req.muscles) {
        (Some(_), Some(_)) => {
            errors.push(FieldError::new("muscles", "Give either the exercise it is the same as, or its muscles."));
            None
        }
        (None, None) => {
            errors.push(FieldError::new("muscles", "Give either the exercise it is the same as, or its muscles."));
            None
        }
        (Some(same_as), None) => {
            if req.modifier.is_some() {
                errors.push(FieldError::new("modifier", "The exercise it is the same as sets the modifier."));
            }
            if catalogue::by_id(&same_as).is_none() {
                errors.push(FieldError::new("same_as", "Not an exercise of the catalogue."));
            }
            Some(NewMapping::SameAs(same_as))
        }
        (None, Some(raw)) => {
            let modifier = match req.modifier.as_deref() {
                None => Some(Modifier::Standard),
                Some(name) => Modifier::from_name(name).or_else(|| {
                    errors.push(FieldError::new("modifier", "Not a modifier: eccentric, standard or machine."));
                    None
                }),
            };
            let muscles = check_muscles(&raw, &mut errors);
            modifier.map(|modifier| NewMapping::Own(Mapping { muscles, modifier }))
        }
    };
    match mapping {
        Some(mapping) if errors.is_empty() => Ok(NewCustomExercise { name, mapping }),
        _ => Err(errors),
    }
}

fn check_muscles(raw: &[MuscleRequest], errors: &mut Vec<FieldError>) -> Vec<MuscleRole> {
    if raw.is_empty() || raw.len() > Muscle::ALL.len() {
        errors.push(FieldError::new("muscles", "Give 1 to 16 muscles."));
        return Vec::new();
    }
    let mut muscles: Vec<MuscleRole> = Vec::new();
    for (i, m) in raw.iter().enumerate() {
        let muscle = Muscle::from_name(&m.muscle);
        let role = Role::from_name(&m.role);
        if muscle.is_none() {
            errors.push(FieldError::new(&format!("muscles[{i}].muscle"), "Not a muscle of the model."));
        }
        if role.is_none() {
            errors
                .push(FieldError::new(&format!("muscles[{i}].role"), "Not a role: primary, secondary or stabiliser."));
        }
        if let (Some(muscle), Some(role)) = (muscle, role) {
            if muscles.iter().any(|seen| seen.muscle == muscle) {
                errors.push(FieldError::new(&format!("muscles[{i}].muscle"), "Each muscle once."));
            } else {
                muscles.push(MuscleRole { muscle, role });
            }
        }
    }
    if !muscles.is_empty() && !muscles.iter().any(|m| m.role == Role::Primary) {
        errors.push(FieldError::new("muscles", "Give at least one primary muscle."));
    }
    // Primary first, then secondary, then stabilisers, keeping the request's order within a role.
    muscles.sort_by_key(|m| m.role);
    muscles
}

/// `GET /api/v1/exercises`: the catalogue, then the user's own exercises.
pub async fn list_exercises(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
) -> Result<Json<ExerciseList>, ApiError> {
    let custom = super::list_custom(&state.db, &auth.scope).await.map_err(internal(&id))?;
    let exercises = catalogue::CATALOGUE
        .iter()
        .map(ExerciseView::catalogue)
        .chain(custom.iter().filter_map(ExerciseView::custom))
        .collect();
    Ok(Json(ExerciseList { exercises }))
}

/// `POST /api/v1/exercises`: maps an exercise the catalogue doesn't know, once.
pub async fn create_exercise(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    ApiJson(req): ApiJson<ExerciseRequest>,
) -> Result<(StatusCode, Json<ExerciseView>), ApiError> {
    let new = check_request(req).map_err(|fields| ApiError::invalid_request(fields, &id))?;
    match super::create_custom(&state.db, &auth.scope, &new).await {
        Ok(created) => {
            tracing::info!("custom exercise created");
            let view = ExerciseView::custom(&created).ok_or_else(|| ApiError::internal(&id))?;
            Ok((StatusCode::CREATED, Json(view)))
        }
        Err(ExerciseError::NameTaken) => Err(name_taken(&id)),
        Err(other) => Err(internal(&id)(other)),
    }
}

/// `PUT /api/v1/exercises/{id}`: changes one of the user's own exercises. Catalogue exercises can't be changed.
pub async fn update_exercise(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(exercise_id): Path<String>,
    ApiJson(req): ApiJson<ExerciseRequest>,
) -> Result<Json<ExerciseView>, ApiError> {
    let new = check_request(req).map_err(|fields| ApiError::invalid_request(fields, &id))?;
    match super::update_custom(&state.db, &auth.scope, &exercise_id, &new).await {
        Ok(Some(updated)) => {
            tracing::info!("custom exercise updated");
            Ok(Json(ExerciseView::custom(&updated).ok_or_else(|| ApiError::internal(&id))?))
        }
        Ok(None) => Err(ApiError::not_found(&id)),
        Err(ExerciseError::NameTaken) => Err(name_taken(&id)),
        Err(other) => Err(internal(&id)(other)),
    }
}

/// `DELETE /api/v1/exercises/{id}`: removes one of the user's own exercises.
pub async fn delete_exercise(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(exercise_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    if super::delete_custom(&state.db, &auth.scope, &exercise_id).await.map_err(internal(&id))? {
        tracing::info!("custom exercise deleted");
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found(&id))
    }
}

/// `GET /api/v1/exercises/unmapped`: the exercises of the user's routines that nothing matches yet, each once, with
/// the routines that use it.
pub async fn list_unmapped(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
) -> Result<Json<UnmappedList>, ApiError> {
    let resolver = Resolver::load(&state.db, &auth.scope).await.map_err(internal(&id))?;
    let all = routines::list(&state.db, &auth.scope).await.map_err(routine_internal(&id))?;
    let mut unmapped: BTreeMap<String, UnmappedExercise> = BTreeMap::new();
    for routine in &all {
        for e in &routine.exercises {
            if resolver.resolve(e.exercise_id.as_deref(), &e.name).is_some() {
                continue;
            }
            let entry = unmapped
                .entry(exercise_key(&e.name))
                .or_insert_with(|| UnmappedExercise { name: e.name.clone(), routine_ids: Vec::new() });
            if !entry.routine_ids.contains(&routine.id) {
                entry.routine_ids.push(routine.id.clone());
            }
        }
    }
    Ok(Json(UnmappedList { exercises: unmapped.into_values().collect() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(value: serde_json::Value) -> Result<NewCustomExercise, Vec<String>> {
        let req: ExerciseRequest = serde_json::from_value(value).unwrap();
        check_request(req).map_err(|errors| errors.into_iter().map(|e| e.field).collect())
    }

    #[test]
    fn a_custom_exercise_is_the_same_as_a_catalogue_one_or_has_its_own_muscles() {
        let same = request(serde_json::json!({ "name": " Smith Squat ", "same_as": "back_squat" })).unwrap();
        assert_eq!(
            same,
            NewCustomExercise { name: "Smith Squat".into(), mapping: NewMapping::SameAs("back_squat".into()) }
        );

        let own = request(serde_json::json!({
            "name": "Sled Push",
            "modifier": "machine",
            "muscles": [
                { "muscle": "calves", "role": "secondary" },
                { "muscle": "quads", "role": "primary" },
                { "muscle": "abs", "role": "stabiliser" },
                { "muscle": "glutes", "role": "primary" },
            ],
        }))
        .unwrap();
        let NewMapping::Own(mapping) = own.mapping else { panic!("{own:?}") };
        assert_eq!(mapping.modifier, Modifier::Machine);
        let order: Vec<_> = mapping.muscles.iter().map(|m| m.muscle).collect();
        assert_eq!(order, [Muscle::Quads, Muscle::Glutes, Muscle::Calves, Muscle::Abs]);

        let standard =
            request(serde_json::json!({ "name": "X", "muscles": [{ "muscle": "lats", "role": "primary" }] }));
        let NewMapping::Own(mapping) = standard.unwrap().mapping else { panic!() };
        assert_eq!(mapping.modifier, Modifier::Standard);
    }

    #[test]
    fn a_bad_custom_exercise_is_refused_by_field() {
        let cases = [
            (serde_json::json!({ "name": " ", "same_as": "back_squat" }), vec!["name"]),
            (serde_json::json!({ "name": "---", "same_as": "back_squat" }), vec!["name"]),
            (serde_json::json!({ "name": "x".repeat(101), "same_as": "back_squat" }), vec!["name"]),
            (serde_json::json!({ "name": "A" }), vec!["muscles"]),
            (
                serde_json::json!({ "name": "A", "same_as": "back_squat", "muscles": [{ "muscle": "abs", "role": "primary" }] }),
                vec!["muscles"],
            ),
            (serde_json::json!({ "name": "A", "same_as": "no_such_exercise" }), vec!["same_as"]),
            (serde_json::json!({ "name": "A", "same_as": "back_squat", "modifier": "machine" }), vec!["modifier"]),
            (serde_json::json!({ "name": "A", "muscles": [] }), vec!["muscles"]),
            (
                serde_json::json!({ "name": "A", "modifier": "heavy", "muscles": [{ "muscle": "abs", "role": "primary" }] }),
                vec!["modifier"],
            ),
            (
                serde_json::json!({ "name": "A", "muscles": [{ "muscle": "neck", "role": "primary" }, { "muscle": "abs", "role": "main" }] }),
                vec!["muscles[0].muscle", "muscles[1].role"],
            ),
            (
                serde_json::json!({ "name": "A", "muscles": [{ "muscle": "abs", "role": "primary" }, { "muscle": "abs", "role": "secondary" }] }),
                vec!["muscles[1].muscle"],
            ),
            (
                serde_json::json!({ "name": "A", "muscles": [{ "muscle": "abs", "role": "secondary" }] }),
                vec!["muscles"],
            ),
        ];
        for (body, fields) in cases {
            assert_eq!(request(body.clone()).unwrap_err(), fields, "{body}");
        }
    }
}
