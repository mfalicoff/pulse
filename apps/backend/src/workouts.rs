//! The workouts the detail screens open (`/api/v1/workouts`): the user's merged activities ([`crate::activities`]),
//! and for one of them its workout metrics ([`crate::workout_metrics`]), the usual recovery heart-rate drop for its
//! sport and the values the watch recorded that Pulse passes on as they are (training effect, running dynamics,
//! energy, ascent and cadence).
//!
//! It also gives what the workout did ([`crate::workout_effect`]): the strain it added to its day, its TRIMP, the
//! readiness each muscle lost and the fuel estimates, from the day's scores ([`crate::days`]).
//!
//! Nothing is stored here: every read goes through the sources' repositories, the FIT files' and the zones'.

use chrono::{NaiveDate, TimeDelta};
use sqlx::AnyPool;

use crate::activities::{self, ActivitiesError, Activity};
use crate::activity_files::{self, StoreError};
use crate::days::{self, DaysError, Model};
use crate::fit::{ParsedFit, RunningDynamics, Session};
use crate::load;
use crate::macrofactor::Zone;
use crate::muscle_readiness as mr;
use crate::scope::UserScope;
use crate::strain;
use crate::user_settings::{self, SettingsError, SexForCalculations};
use crate::workout_effect::{self, Fuel, FuelInputs, MuscleHit, PerformanceCondition, Trimp};
use crate::workout_metrics::{self, WorkoutMetrics};
use crate::workout_streams::{self, WorkoutStreams};
use crate::zones::DistanceUnit;
use crate::zones::repo::ZonesError;
use crate::zones::{ThresholdName, ZoneKind};

pub mod handlers;

/// The usual recovery drop looks back this many days before the workout.
pub const USUAL_RECOVERY_DAYS: i64 = 90;
/// The usual recovery drop is the median of at most this many earlier workouts of the sport, the latest first.
pub const USUAL_RECOVERY_MAX: usize = 10;

/// Why reading a workout failed. No variant carries a value, so each can be logged as it is.
#[derive(Debug, thiserror::Error)]
pub enum WorkoutsError {
    #[error("the database refused the query or could not be reached")]
    Database,
    #[error("stored data could not be read")]
    Corrupt,
    #[error("the files folder could not be read")]
    Io,
}

impl From<ActivitiesError> for WorkoutsError {
    fn from(e: ActivitiesError) -> Self {
        match e {
            ActivitiesError::Database(_) => WorkoutsError::Database,
            ActivitiesError::Corrupt => WorkoutsError::Corrupt,
        }
    }
}

impl From<SettingsError> for WorkoutsError {
    fn from(e: SettingsError) -> Self {
        match e {
            SettingsError::Database(_) => WorkoutsError::Database,
            SettingsError::Corrupt => WorkoutsError::Corrupt,
        }
    }
}

impl From<StoreError> for WorkoutsError {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::Database(_) => WorkoutsError::Database,
            StoreError::Io => WorkoutsError::Io,
            StoreError::Fit(_) | StoreError::InvalidId | StoreError::Corrupt => WorkoutsError::Corrupt,
        }
    }
}

impl From<DaysError> for WorkoutsError {
    fn from(e: DaysError) -> Self {
        match e {
            DaysError::Database => WorkoutsError::Database,
            DaysError::Corrupt => WorkoutsError::Corrupt,
        }
    }
}

impl From<ZonesError> for WorkoutsError {
    fn from(_: ZonesError) -> Self {
        WorkoutsError::Database
    }
}

/// The usual drop of heart rate after a workout of the sport, from the earlier workouts that recorded one.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct UsualRecovery {
    pub drop_60_bpm: Option<f64>,
    pub drop_120_bpm: Option<f64>,
    /// The earlier workouts read.
    pub workouts: usize,
}

/// What the watch recorded about the workout that Pulse doesn't compute: its main session's values.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Recorded {
    pub training_effect_aerobic: Option<f64>,
    pub training_effect_anaerobic: Option<f64>,
    pub training_load_peak: Option<f64>,
    pub running_dynamics: RunningDynamics,
    pub ascent_m: Option<f64>,
    pub descent_m: Option<f64>,
    pub avg_cadence: Option<f64>,
    pub max_cadence: Option<f64>,
    pub calories_kcal: Option<f64>,
    /// Garmin's performance condition, first and last reading.
    pub performance_condition: Option<PerformanceCondition>,
}

impl Recorded {
    /// The main session's values: the session with the longest timer time, as the metrics' sport is taken.
    pub fn of(fit: &ParsedFit) -> Recorded {
        let Some(s) = main_session(fit) else { return Recorded::default() };
        Recorded {
            training_effect_aerobic: s.training_effect_aerobic,
            training_effect_anaerobic: s.training_effect_anaerobic,
            training_load_peak: s.training_load_peak,
            running_dynamics: s.running_dynamics.clone(),
            ascent_m: s.ascent_m,
            descent_m: s.descent_m,
            avg_cadence: s.avg_cadence,
            max_cadence: s.max_cadence,
            calories_kcal: s.calories_kcal,
            performance_condition: workout_effect::performance_condition(fit),
        }
    }
}

fn main_session(fit: &ParsedFit) -> Option<&Session> {
    fit.sessions.iter().max_by(|a, b| a.timer_s.unwrap_or(0.0).total_cmp(&b.timer_s.unwrap_or(0.0)))
}

/// One workout with everything its detail screen reads.
#[derive(Debug, Clone, PartialEq)]
pub struct Detail {
    pub activity: Activity,
    /// `None` when no recording of it has a FIT file with its streams.
    pub metrics: Option<WorkoutMetrics>,
    /// Read only when the workout has a recovery heart rate to compare.
    pub usual_recovery: Option<UsualRecovery>,
    pub recorded: Option<Recorded>,
    pub effect: Effect,
}

/// The workout's part in its day's strain.
#[derive(Debug, Clone, PartialEq)]
pub struct StrainPart {
    /// The local date it counts on.
    pub date: NaiveDate,
    /// Its own strain: its TSS alone on the strain scale, as the day screens show each activity.
    pub strain: f64,
    pub tss: f64,
    pub method: load::Method,
    /// The day's strain so far, with it.
    pub day_strain: f64,
    /// What it added: the day's strain less the day's strain without its TSS.
    pub added: f64,
}

/// The readiness the workout took from each muscle, and why it may have taken none.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MuscleLoad {
    pub hits: Vec<MuscleHit>,
    /// Only what concerns this workout: a run without distance, a ride without time in zone, an unmapped exercise.
    pub missing: Vec<mr::Missing>,
}

/// What the workout did to the user.
#[derive(Debug, Clone, PartialEq)]
pub struct Effect {
    /// `None` only when the day's scores don't hold the workout.
    pub strain: Option<StrainPart>,
    pub trimp: Trimp,
    pub muscle_load: MuscleLoad,
    pub fuel: Fuel,
}

/// The user's workouts that started on local dates `from` to `to` (inclusive), in start order.
pub async fn list(
    pool: &AnyPool,
    user: &UserScope,
    from: NaiveDate,
    to: NaiveDate,
    zone: &Zone,
) -> Result<Vec<Activity>, WorkoutsError> {
    Ok(activities::between(pool, user, from, to, zone).await?)
}

/// The user's workout `id`: its own id or the id of any recording of it, `<source>:<source_id>`. `None` when the user
/// has no such recording.
pub async fn find(pool: &AnyPool, user: &UserScope, id: &str, zone: &Zone) -> Result<Option<Activity>, WorkoutsError> {
    let Some((source, source_id)) = id.split_once(':') else { return Ok(None) };
    let Some(recording) = activities::recording(pool, user, source, source_id).await? else { return Ok(None) };
    // The merged workout can sit on the day before or after its recording's, when another source's recording leads.
    let date = recording.local_date(zone);
    let around = activities::between(pool, user, date - TimeDelta::days(1), date + TimeDelta::days(1), zone).await?;
    Ok(around.into_iter().find(|a| a.recordings.iter().any(|r| r.source == source && r.source_id == source_id)))
}

/// The FIT file key of the activity's recording with streams, as [`activity_files`] stores it.
fn file_id(activity: &Activity) -> Option<String> {
    activity.streams.as_ref().map(|(source, source_id)| format!("{source}:{source_id}"))
}

/// `activity`'s detail: its metrics with splits in `unit`, the usual recovery drop for its sport and the watch's
/// values, when a recording of it has streams, and what it did ([`Effect`]), scored as its day is at `now_ms`.
pub async fn detail(
    pool: &AnyPool,
    user: &UserScope,
    activity: Activity,
    unit: DistanceUnit,
    zone: &Zone,
    now_ms: i64,
) -> Result<Detail, WorkoutsError> {
    let stored = match file_id(&activity) {
        Some(id) => activity_files::get(pool, user, &id).await?,
        None => None,
    };
    let inputs = days::load(pool, user, activity.local_date, zone.clone(), now_ms).await?;
    let model = Model::new(&inputs);
    let sex = user_settings::settings(pool, user).await?.calculations.sex;
    let Some(stored) = stored else {
        let effect = effect(&model, &activity, None, None, None, sex);
        return Ok(Detail { activity, metrics: None, usual_recovery: None, recorded: None, effect });
    };
    let metrics = workout_metrics::for_fit(pool, user, &stored.parsed, unit).await?;
    let usual_recovery = match metrics.recovery_hr {
        Some(_) => Some(usual_recovery(pool, user, &activity, metrics.sport, zone).await?),
        None => None,
    };
    let recorded = Recorded::of(&stored.parsed);
    let effect = effect(&model, &activity, Some(&stored.parsed), Some(&metrics), Some(&recorded), sex);
    Ok(Detail { activity, metrics: Some(metrics), usual_recovery, recorded: Some(recorded), effect })
}

/// The heart rate zones an activity's sport counts in: the recording's sport, else the merged activity's.
fn heart_rate_kind(activity: &Activity, metrics: Option<&WorkoutMetrics>) -> ZoneKind {
    match metrics {
        Some(m) => m.sport.heart_rate_kind(),
        None => match activity.sport.as_str() {
            "run" => ZoneKind::HeartRateRunning,
            "bike" => ZoneKind::HeartRateCycling,
            _ => ZoneKind::HeartRateOther,
        },
    }
}

/// What `activity` did, from its day's scores and, when it has one, its recording; its TRIMP weighted for `sex`.
fn effect(
    model: &Model,
    activity: &Activity,
    fit: Option<&ParsedFit>,
    metrics: Option<&WorkoutMetrics>,
    recorded: Option<&Recorded>,
    sex: SexForCalculations,
) -> Effect {
    let settings = workout_effect::Settings::default();
    let inputs = model.inputs;
    let date = activity.local_date;

    // Strain: its own, and what it added to the day so far.
    let scored = model.scored.iter().find(|s| s.activity.id == activity.id);
    let strain = scored.map(|s| {
        let day = model.strain(date);
        let tss = s.stress.tss.max(0.0);
        let without = strain::from_tss(day.tss - tss, &model.strain_settings);
        StrainPart {
            date,
            strain: s.strain(&model.strain_settings),
            tss,
            method: s.stress.method,
            day_strain: day.strain,
            added: (day.strain - without).max(0.0),
        }
    });

    // TRIMP and the heart rate reserve, against the sport's heart rate zones on its date.
    let setups = days::setups_on(&inputs.zones, &date.format("%Y-%m-%d").to_string());
    let hr_setup = setups.get(&heart_rate_kind(activity, metrics));
    let hr_threshold =
        |name| hr_setup.and_then(|s| s.thresholds.get(name)).map(|t| t.value as f64).filter(|v| *v > 0.0);
    let (resting, max) = (hr_threshold(ThresholdName::RestingHrBpm), hr_threshold(ThresholdName::MaxHrBpm));
    let trimp = workout_effect::trimp(fit, resting, max, sex, &settings);

    // Muscle readiness just before it started and at its end.
    let start = activity.start_at.value;
    let end = start + (activity.duration_s.value.max(0.0) * 1000.0) as i64;
    let sets = mr::work_sets(&model.strength_sessions(), &inputs.resolver);
    let cardio = model.cardio();
    let before = model.muscles_at(start - 1, &sets, &cardio);
    let after = model.muscles_at(end, &sets, &cardio);
    let mut missing = Vec::new();
    if let Some(c) = cardio.iter().find(|c| c.id == activity.id)
        && c.sets(&model.muscle_settings).is_none()
    {
        missing.push(match c.kind {
            mr::CardioKind::Run => mr::Missing::RunDistance,
            mr::CardioKind::Ride => mr::Missing::RideIntensity,
        });
    }
    if after.unmapped.iter().any(|e| !before.unmapped.contains(e)) {
        missing.push(mr::Missing::ExerciseMapping);
    }
    let muscle_load = MuscleLoad { hits: workout_effect::muscle_hits(&before, &after, &settings), missing };

    // Fuel: the energy from the richest recording that has it, else the FIT file's main session.
    let avg_hr = metrics.and_then(|m| m.avg_hr_bpm).or_else(|| activity.avg_hr.as_ref().map(|v| v.value));
    let heart_rate_reserve = match (avg_hr, resting, max) {
        (Some(hr), Some(rest), Some(max)) if max > rest => Some((hr - rest) / (max - rest)),
        _ => None,
    };
    let fuel = workout_effect::fuel(
        &FuelInputs {
            energy_kcal: activity.calories.as_ref().map(|c| c.value).or(recorded.and_then(|r| r.calories_kcal)),
            heart_rate_reserve,
            intensity_factor: metrics.and_then(|m| m.intensity_factor),
            weight_kg: model.weight(date),
            temperature_c: fit.and_then(workout_effect::mean_temperature),
        },
        &settings,
    );

    Effect { strain, trimp, muscle_load, fuel }
}

/// `activity`'s streams, downsampled, and its route, simplified ([`workout_streams`]), from the recording with streams
/// and the zones in force on its date. Neither when no recording of it has a FIT file.
pub async fn streams(pool: &AnyPool, user: &UserScope, activity: &Activity) -> Result<WorkoutStreams, WorkoutsError> {
    let stored = match file_id(activity) {
        Some(id) => activity_files::get(pool, user, &id).await?,
        None => None,
    };
    let Some(stored) = stored else {
        return Ok(WorkoutStreams { streams: None, route: None });
    };
    let setups = workout_metrics::setups_for(pool, user, &stored.parsed).await?;
    Ok(workout_streams::compute(&stored.parsed, &setups))
}

/// The usual recovery drop after `activity`'s sport: the median ([`workout_metrics::usual_recovery`]) of the drops of
/// the latest [`USUAL_RECOVERY_MAX`] earlier workouts of the same sport that recorded one, within
/// [`USUAL_RECOVERY_DAYS`] days before it.
async fn usual_recovery(
    pool: &AnyPool,
    user: &UserScope,
    activity: &Activity,
    sport: workout_metrics::Sport,
    zone: &Zone,
) -> Result<UsualRecovery, WorkoutsError> {
    let from = activity.local_date - TimeDelta::days(USUAL_RECOVERY_DAYS);
    let mut earlier: Vec<Activity> = activities::between(pool, user, from, activity.local_date, zone)
        .await?
        .into_iter()
        .filter(|a| a.sport == activity.sport && a.start_at.value < activity.start_at.value && a.id != activity.id)
        .collect();
    earlier.sort_by_key(|a| std::cmp::Reverse(a.start_at.value));

    let (mut drops_60, mut drops_120, mut workouts) = (Vec::new(), Vec::new(), 0);
    for a in &earlier {
        if workouts == USUAL_RECOVERY_MAX {
            break;
        }
        let Some(id) = file_id(a) else { continue };
        let Some(stored) = activity_files::get(pool, user, &id).await? else { continue };
        if workout_metrics::sport_of(&stored.parsed) != sport {
            continue;
        }
        let Some(r) = workout_metrics::recovery_of(&stored.parsed) else { continue };
        workouts += 1;
        drops_60.extend(r.drop_60_bpm);
        drops_120.extend(r.drop_120_bpm);
    }
    Ok(UsualRecovery {
        drop_60_bpm: workout_metrics::usual_recovery(&drops_60),
        drop_120_bpm: workout_metrics::usual_recovery(&drops_120),
        workouts,
    })
}
