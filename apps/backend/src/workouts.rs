//! The workouts the detail screens open (`/api/v1/workouts`): the user's merged activities ([`crate::activities`]),
//! and for one of them its workout metrics ([`crate::workout_metrics`]), the usual recovery heart-rate drop for its
//! sport and the values the watch recorded that Pulse passes on as they are (training effect, running dynamics,
//! energy, ascent and cadence).
//!
//! Nothing is stored here: every read goes through the sources' repositories, the FIT files' and the zones'.

use chrono::{NaiveDate, TimeDelta};
use sqlx::AnyPool;

use crate::activities::{self, ActivitiesError, Activity};
use crate::activity_files::{self, StoreError};
use crate::fit::{ParsedFit, RunningDynamics, Session};
use crate::macrofactor::Zone;
use crate::scope::UserScope;
use crate::workout_metrics::{self, WorkoutMetrics};
use crate::workout_streams::{self, WorkoutStreams};
use crate::zones::DistanceUnit;
use crate::zones::repo::ZonesError;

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

impl From<StoreError> for WorkoutsError {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::Database(_) => WorkoutsError::Database,
            StoreError::Io => WorkoutsError::Io,
            StoreError::Fit(_) | StoreError::InvalidId | StoreError::Corrupt => WorkoutsError::Corrupt,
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
/// values, when a recording of it has streams.
pub async fn detail(
    pool: &AnyPool,
    user: &UserScope,
    activity: Activity,
    unit: DistanceUnit,
    zone: &Zone,
) -> Result<Detail, WorkoutsError> {
    let stored = match file_id(&activity) {
        Some(id) => activity_files::get(pool, user, &id).await?,
        None => None,
    };
    let Some(stored) = stored else {
        return Ok(Detail { activity, metrics: None, usual_recovery: None, recorded: None });
    };
    let metrics = workout_metrics::for_fit(pool, user, &stored.parsed, unit).await?;
    let usual_recovery = match metrics.recovery_hr {
        Some(_) => Some(usual_recovery(pool, user, &activity, metrics.sport, zone).await?),
        None => None,
    };
    let recorded = Recorded::of(&stored.parsed);
    Ok(Detail { activity, metrics: Some(metrics), usual_recovery, recorded: Some(recorded) })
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
