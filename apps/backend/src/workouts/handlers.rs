//! `/api/v1/workouts` (`contracts/openapi.yaml`, `Workout` and `WorkoutDetail`): the user's workouts, merged from every
//! source, and one workout with its metrics for the detail screens.
//!
//! `GET /api/v1/workouts?from&to&time_zone` lists a range of local dates. `GET /api/v1/workouts/{id}?time_zone&
//! distance_unit` gives one workout, found by its id or any of its recordings'. `GET /api/v1/workouts/{id}/streams?
//! time_zone` gives its streams and route for the charts and the map. Messages name the field, never its
//! value, and nothing of a workout is logged.

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Extension, Path, Query, State};
use serde::{Deserialize, Serialize};

use super::{Detail, Effect, MuscleLoad, Recorded, StrainPart, UsualRecovery, WorkoutsError};
use crate::activities::Activity;
use crate::app::AppState;
use crate::auth::AuthUser;
use crate::db;
use crate::error::{ApiError, FieldError};
use crate::exercises::Muscle;
use crate::fit::RunningDynamics;
use crate::instant::rfc3339;
use crate::load::Method;
use crate::muscle_readiness::{self as mr, Band};
use crate::request_id::RequestId;
use crate::strength::handlers::{check_range, zone_of};
use crate::workout_effect::{Fuel, FuelMissing, PerformanceCondition, Trimp, TrimpMissing};
use crate::workout_metrics::WorkoutMetrics;
use crate::workout_streams::{Route, Streams};
use crate::zones::DistanceUnit;

#[derive(Debug, Deserialize)]
pub struct ListParams {
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default)]
    pub time_zone: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct DetailParams {
    #[serde(default)]
    pub time_zone: Option<String>,
    #[serde(default)]
    pub distance_unit: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct WorkoutList {
    pub workouts: Vec<WorkoutView>,
}

#[derive(Debug, Serialize)]
pub struct WorkoutView {
    pub id: String,
    pub sport: String,
    pub type_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub local_date: String,
    pub start_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub utc_offset_min: Option<i64>,
    pub duration_s: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_hr_bpm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_hr_bpm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_power_w: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_power_w: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub energy_kcal: Option<f64>,
    pub sources: Vec<String>,
    pub has_streams: bool,
}

impl From<&Activity> for WorkoutView {
    fn from(a: &Activity) -> Self {
        let mut sources: Vec<String> = Vec::new();
        for r in &a.recordings {
            if !sources.contains(&r.source) {
                sources.push(r.source.clone());
            }
        }
        WorkoutView {
            id: a.id.clone(),
            sport: a.sport.clone(),
            type_key: a.type_key.value.clone(),
            name: a.name.as_ref().map(|n| n.value.clone()),
            local_date: a.local_date.format("%Y-%m-%d").to_string(),
            start_at: rfc3339(a.start_at.value),
            utc_offset_min: a.utc_offset_min.as_ref().map(|o| o.value),
            duration_s: a.duration_s.value,
            distance_m: a.distance_m.as_ref().map(|v| v.value),
            avg_hr_bpm: a.avg_hr.as_ref().map(|v| v.value),
            max_hr_bpm: a.max_hr.as_ref().map(|v| v.value),
            avg_power_w: a.avg_power.as_ref().map(|v| v.value),
            max_power_w: a.max_power.as_ref().map(|v| v.value),
            energy_kcal: a.calories.as_ref().map(|v| v.value),
            sources,
            has_streams: a.streams.is_some(),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct StreamsParams {
    #[serde(default)]
    pub time_zone: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct WorkoutStreamsView {
    pub workout_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub streams: Option<Streams>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route: Option<Route>,
}

#[derive(Debug, Serialize)]
pub struct WorkoutDetailView {
    pub workout: WorkoutView,
    pub distance_unit: DistanceUnit,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metrics: Option<WorkoutMetrics>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usual_recovery: Option<UsualRecoveryView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recorded: Option<RecordedView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strain: Option<WorkoutStrainView>,
    pub trimp: TrimpView,
    pub muscle_load: MuscleLoadView,
    pub fuel: WorkoutFuelView,
}

#[derive(Debug, Serialize)]
pub struct WorkoutStrainView {
    pub local_date: String,
    pub strain: f64,
    pub tss: f64,
    pub tss_method: &'static str,
    pub day_strain: f64,
    pub added: f64,
}

fn method_name(m: Method) -> &'static str {
    match m {
        Method::Power => "power",
        Method::Pace => "pace",
        Method::HeartRate => "heart_rate",
        Method::Effort => "effort",
    }
}

impl From<StrainPart> for WorkoutStrainView {
    fn from(p: StrainPart) -> Self {
        WorkoutStrainView {
            local_date: p.date.format("%Y-%m-%d").to_string(),
            strain: p.strain,
            tss: p.tss,
            tss_method: method_name(p.method),
            day_strain: p.day_strain,
            added: p.added,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct TrimpView {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    pub missing: Vec<TrimpMissing>,
}

impl From<Trimp> for TrimpView {
    fn from(t: Trimp) -> Self {
        TrimpView { value: t.value, missing: t.missing }
    }
}

#[derive(Debug, Serialize)]
pub struct MuscleHitView {
    pub muscle: Muscle,
    pub before: f64,
    pub after: f64,
    pub drop: f64,
    pub band: Band,
}

#[derive(Debug, Serialize)]
pub struct MuscleLoadView {
    pub muscles: Vec<MuscleHitView>,
    pub missing: Vec<mr::Missing>,
}

impl From<MuscleLoad> for MuscleLoadView {
    fn from(l: MuscleLoad) -> Self {
        MuscleLoadView {
            muscles: l
                .hits
                .iter()
                .map(|h| MuscleHitView {
                    muscle: h.muscle,
                    before: h.before,
                    after: h.after,
                    drop: h.drop(),
                    band: h.band_after,
                })
                .collect(),
            missing: l.missing,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct WorkoutFuelView {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intensity_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub carbohydrate_g: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fat_g: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glycogen_after_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fluid_l: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature_c: Option<f64>,
    pub missing: Vec<FuelMissing>,
}

impl From<Fuel> for WorkoutFuelView {
    fn from(f: Fuel) -> Self {
        WorkoutFuelView {
            intensity_pct: f.intensity.map(|i| i * 100.0),
            carbohydrate_g: f.carbohydrate_g,
            fat_g: f.fat_g,
            glycogen_after_pct: f.glycogen_after_pct,
            fluid_l: f.fluid_l,
            temperature_c: f.temperature_c,
            missing: f.missing,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct PerformanceConditionView {
    pub first: f64,
    pub first_at_s: i64,
    pub last: f64,
    pub last_at_s: i64,
}

impl From<PerformanceCondition> for PerformanceConditionView {
    fn from(p: PerformanceCondition) -> Self {
        PerformanceConditionView {
            first: p.first.value,
            first_at_s: p.first.at_s,
            last: p.last.value,
            last_at_s: p.last.at_s,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct UsualRecoveryView {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drop_60_bpm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drop_120_bpm: Option<f64>,
    pub workouts: usize,
}

impl From<UsualRecovery> for UsualRecoveryView {
    fn from(u: UsualRecovery) -> Self {
        UsualRecoveryView { drop_60_bpm: u.drop_60_bpm, drop_120_bpm: u.drop_120_bpm, workouts: u.workouts }
    }
}

#[derive(Debug, Serialize)]
pub struct RecordedView {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub training_effect_aerobic: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub training_effect_anaerobic: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub training_load_peak: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub running_dynamics: Option<RunningDynamicsView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ascent_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub descent_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_cadence: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_cadence: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub performance_condition: Option<PerformanceConditionView>,
}

#[derive(Debug, Serialize)]
pub struct RunningDynamicsView {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vertical_oscillation_mm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stance_time_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stance_time_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stance_time_balance_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step_length_mm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vertical_ratio_pct: Option<f64>,
}

impl RunningDynamicsView {
    /// `None` when the watch measured none of them.
    fn of(d: RunningDynamics) -> Option<Self> {
        (d != RunningDynamics::default()).then_some(RunningDynamicsView {
            vertical_oscillation_mm: d.vertical_oscillation_mm,
            stance_time_ms: d.stance_time_ms,
            stance_time_pct: d.stance_time_pct,
            stance_time_balance_pct: d.stance_time_balance_pct,
            step_length_mm: d.step_length_mm,
            vertical_ratio_pct: d.vertical_ratio_pct,
        })
    }
}

impl From<Recorded> for RecordedView {
    fn from(r: Recorded) -> Self {
        RecordedView {
            training_effect_aerobic: r.training_effect_aerobic,
            training_effect_anaerobic: r.training_effect_anaerobic,
            training_load_peak: r.training_load_peak,
            running_dynamics: RunningDynamicsView::of(r.running_dynamics),
            ascent_m: r.ascent_m,
            descent_m: r.descent_m,
            avg_cadence: r.avg_cadence,
            max_cadence: r.max_cadence,
            performance_condition: r.performance_condition.map(PerformanceConditionView::from),
        }
    }
}

impl WorkoutDetailView {
    fn new(d: Detail, unit: DistanceUnit) -> Self {
        let mut workout = WorkoutView::from(&d.activity);
        // Energy from the richest recording that has it, else the FIT file's main session.
        if workout.energy_kcal.is_none() {
            workout.energy_kcal = d.recorded.as_ref().and_then(|r| r.calories_kcal);
        }
        let Effect { strain, trimp, muscle_load, fuel } = d.effect;
        WorkoutDetailView {
            workout,
            distance_unit: unit,
            metrics: d.metrics,
            usual_recovery: d.usual_recovery.map(UsualRecoveryView::from),
            recorded: d.recorded.map(RecordedView::from),
            strain: strain.map(WorkoutStrainView::from),
            trimp: trimp.into(),
            muscle_load: muscle_load.into(),
            fuel: fuel.into(),
        }
    }
}

fn failed(e: WorkoutsError, what: &'static str, id: &RequestId) -> ApiError {
    let kind = match e {
        WorkoutsError::Database => "database",
        WorkoutsError::Corrupt => "corrupt",
        WorkoutsError::Io => "io",
    };
    tracing::error!(kind, "{what}");
    ApiError::internal(id)
}

/// The unit a request names, or `None` when it names none.
fn unit_of(name: Option<&str>) -> Result<Option<DistanceUnit>, FieldError> {
    match name {
        None => Ok(None),
        Some("km") => Ok(Some(DistanceUnit::Km)),
        Some("mi") => Ok(Some(DistanceUnit::Miles)),
        Some(_) => Err(FieldError::new("distance_unit", "Use km or mi.")),
    }
}

/// `GET /api/v1/workouts?from=&to=&time_zone=`: the user's workouts in a range of local dates, oldest first.
pub async fn list_workouts(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    params: Result<Query<ListParams>, QueryRejection>,
) -> Result<Json<WorkoutList>, ApiError> {
    let Ok(Query(params)) = params else {
        return Err(ApiError::invalid_request(vec![FieldError::new("from", "Use from and to, as YYYY-MM-DD.")], &id));
    };
    let mut fields = Vec::new();
    let range = check_range(params.from.as_deref(), params.to.as_deref()).map_err(|f| fields.extend(f)).ok();
    let zone = zone_of(params.time_zone.as_deref()).map_err(|f| fields.push(f)).ok();
    let (Some((from, to)), Some(zone)) = (range, zone) else {
        return Err(ApiError::invalid_request(fields, &id));
    };
    let activities = super::list(&state.db, &auth.scope, from, to, &zone)
        .await
        .map_err(|e| failed(e, "listing workouts failed", &id))?;
    Ok(Json(WorkoutList { workouts: activities.iter().map(WorkoutView::from).collect() }))
}

/// `GET /api/v1/workouts/{id}?time_zone=&distance_unit=`: one of the user's workouts, by its id or any of its
/// recordings', with its metrics.
pub async fn get_workout(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(workout_id): Path<String>,
    params: Result<Query<DetailParams>, QueryRejection>,
) -> Result<Json<WorkoutDetailView>, ApiError> {
    let Ok(Query(params)) = params else {
        return Err(ApiError::invalid_request(
            vec![FieldError::new("time_zone", "Use time_zone and distance_unit.")],
            &id,
        ));
    };
    let mut fields = Vec::new();
    let zone = zone_of(params.time_zone.as_deref()).map_err(|f| fields.push(f)).ok();
    let unit = unit_of(params.distance_unit.as_deref()).map_err(|f| fields.push(f)).ok();
    let (Some(zone), Some(unit)) = (zone, unit) else {
        return Err(ApiError::invalid_request(fields, &id));
    };
    let (pool, user) = (&state.db, &auth.scope);
    // Without one in the request, the user's own unit.
    let unit = match unit {
        Some(unit) => unit,
        None => match crate::user_settings::settings(pool, user).await {
            Ok(settings) => settings.units.distance,
            Err(_) => {
                tracing::error!("reading unit settings failed");
                return Err(ApiError::internal(&id));
            }
        },
    };
    // Another user's workout is as unknown as one that doesn't exist.
    let activity = super::find(pool, user, &workout_id, &zone)
        .await
        .map_err(|e| failed(e, "reading a workout failed", &id))?
        .ok_or_else(|| ApiError::not_found(&id))?;
    let detail = super::detail(pool, user, activity, unit, &zone, db::now_ms())
        .await
        .map_err(|e| failed(e, "reading a workout's metrics failed", &id))?;
    Ok(Json(WorkoutDetailView::new(detail, unit)))
}

/// `GET /api/v1/workouts/{id}/streams?time_zone=`: one of the user's workouts' streams, downsampled for the detail
/// charts, and its route, simplified for the map. The route is location data: nothing of it is logged.
pub async fn get_workout_streams(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(workout_id): Path<String>,
    params: Result<Query<StreamsParams>, QueryRejection>,
) -> Result<Json<WorkoutStreamsView>, ApiError> {
    let Ok(Query(params)) = params else {
        return Err(ApiError::invalid_request(vec![FieldError::new("time_zone", "Use time_zone.")], &id));
    };
    let zone = zone_of(params.time_zone.as_deref()).map_err(|f| ApiError::invalid_request(vec![f], &id))?;
    let (pool, user) = (&state.db, &auth.scope);
    // Another user's workout is as unknown as one that doesn't exist.
    let activity = super::find(pool, user, &workout_id, &zone)
        .await
        .map_err(|e| failed(e, "reading a workout failed", &id))?
        .ok_or_else(|| ApiError::not_found(&id))?;
    let streams = super::streams(pool, user, &activity)
        .await
        .map_err(|e| failed(e, "reading a workout's streams failed", &id))?;
    Ok(Json(WorkoutStreamsView { workout_id: activity.id, streams: streams.streams, route: streams.route }))
}
