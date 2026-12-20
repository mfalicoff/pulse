//! Each user's Garmin data: activities (`garmin_activities`, once per Garmin id), daily metrics (`garmin_days`, by
//! Garmin's calendar date) and the sync's progress and key expiry (`garmin_sync`). The FIT files are in
//! [`crate::activity_files`].
//!
//! Every public function takes the [`UserScope`] the data belongs to, and every query is scoped to it.

use sqlx::AnyPool;

use super::DailyMetrics;
use super::parse::SleepSpan;
use crate::scope::UserScope;

/// What became of an activity's FIT file, as stored in `garmin_activities.fit_file`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FitFile {
    /// Downloaded, parsed and stored in `activity_fit_files`.
    Stored,
    /// Garmin has no file for it (an activity entered by hand).
    None,
    /// Garmin sent a file that didn't parse.
    Unreadable,
}

impl FitFile {
    pub const fn as_str(self) -> &'static str {
        match self {
            FitFile::Stored => "stored",
            FitFile::None => "none",
            FitFile::Unreadable => "unreadable",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [FitFile::Stored, FitFile::None, FitFile::Unreadable].into_iter().find(|f| f.as_str() == name)
    }
}

/// One stored Garmin activity.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct GarminActivity {
    pub garmin_id: i64,
    pub type_key: String,
    pub sport: String,
    pub name: Option<String>,
    /// Unix milliseconds, UTC.
    pub start_at: i64,
    pub utc_offset_min: Option<i64>,
    /// `YYYY-MM-DD`: the local date at `utc_offset_min`, or the UTC date without one.
    pub local_date: String,
    pub duration_s: f64,
    pub distance_m: Option<f64>,
    pub avg_hr: Option<f64>,
    pub max_hr: Option<f64>,
    pub avg_power: Option<f64>,
    pub max_power: Option<f64>,
    pub calories: Option<f64>,
    /// [`FitFile`]'s name.
    pub fit_file: String,
}

impl GarminActivity {
    /// What became of its FIT file. A name this version doesn't know counts as settled, so the file isn't downloaded
    /// again and again.
    pub fn fit(&self) -> FitFile {
        FitFile::from_name(&self.fit_file).unwrap_or(FitFile::Unreadable)
    }
}

/// One stored day of Garmin's daily metrics.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct GarminDay {
    pub local_date: String,
    pub hrv_ms: Option<f64>,
    pub sleep_seconds: Option<i64>,
    pub sleep_score: Option<i64>,
    pub sleep_deep_seconds: Option<i64>,
    pub sleep_light_seconds: Option<i64>,
    pub sleep_rem_seconds: Option<i64>,
    pub sleep_awake_seconds: Option<i64>,
    /// The sleep window, Unix milliseconds (UTC), and the watch's offset that night in minutes.
    pub sleep_start_at: Option<i64>,
    pub sleep_end_at: Option<i64>,
    pub sleep_utc_offset_min: Option<i64>,
    pub nap_seconds: Option<i64>,
    /// The night's stage timeline as stored: JSON, a list of [`SleepSpan`]. Read it with [`GarminDay::sleep_spans`].
    pub sleep_stages: Option<String>,
    /// The lowest heart rate during sleep and when (Unix milliseconds, UTC).
    pub sleep_lowest_hr: Option<i64>,
    pub sleep_lowest_hr_at: Option<i64>,
    /// The night's average breathing rate, breaths a minute.
    pub sleep_respiration_avg: Option<f64>,
    pub sleep_awake_count: Option<i64>,
    pub resting_hr: Option<i64>,
    pub body_battery_high: Option<i64>,
    pub body_battery_low: Option<i64>,
    pub stress_avg: Option<i64>,
    pub steps: Option<i64>,
    pub spo2_avg: Option<f64>,
    pub vo2max_run: Option<f64>,
    pub vo2max_bike: Option<f64>,
}

impl GarminDay {
    /// The night's stage timeline, oldest first; `None` when Garmin sent none (or it can't be read).
    pub fn sleep_spans(&self) -> Option<Vec<SleepSpan>> {
        serde_json::from_str(self.sleep_stages.as_deref()?).ok()
    }
}

/// The user's sync progress and their key's expiry.
#[derive(Debug, Clone, Default, PartialEq, Eq, sqlx::FromRow)]
pub struct SyncState {
    /// The first date a sync asked Garmin for (`YYYY-MM-DD`).
    pub history_from: Option<String>,
    /// The last date the latest finished sync reached (`YYYY-MM-DD`).
    pub synced_through: Option<String>,
    /// When the latest sync finished, Unix milliseconds.
    pub last_synced_at: Option<i64>,
    /// When the saved key expires, Unix milliseconds, when the key says.
    pub key_expires_at: Option<i64>,
}

/// The stored activity with this Garmin id, if any.
pub async fn activity(pool: &AnyPool, user: &UserScope, garmin_id: i64) -> Result<Option<GarminActivity>, sqlx::Error> {
    crate::query_as!(
        GarminActivity,
        "SELECT garmin_id, type_key, sport, name, start_at, utc_offset_min, local_date, duration_s, distance_m, avg_hr,
                max_hr, avg_power, max_power, calories, fit_file
         FROM garmin_activities WHERE user_id = $1 AND garmin_id = $2",
        user.user_id(),
        garmin_id
    )
    .fetch_optional(pool)
    .await
}

/// Stores the activity, replacing what an earlier sync stored for its Garmin id.
pub async fn save_activity(
    pool: &AnyPool,
    user: &UserScope,
    activity: &GarminActivity,
    at: i64,
) -> Result<(), sqlx::Error> {
    let a = activity;
    crate::query!(
        "INSERT INTO garmin_activities
            (user_id, garmin_id, type_key, sport, name, start_at, utc_offset_min, local_date, duration_s, distance_m,
             avg_hr, max_hr, avg_power, max_power, calories, fit_file, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18)
         ON CONFLICT (user_id, garmin_id) DO UPDATE SET
            type_key = excluded.type_key, sport = excluded.sport, name = excluded.name, start_at = excluded.start_at,
            utc_offset_min = excluded.utc_offset_min, local_date = excluded.local_date,
            duration_s = excluded.duration_s, distance_m = excluded.distance_m, avg_hr = excluded.avg_hr,
            max_hr = excluded.max_hr, avg_power = excluded.avg_power, max_power = excluded.max_power,
            calories = excluded.calories, fit_file = excluded.fit_file, updated_at = excluded.updated_at",
        user.user_id(),
        a.garmin_id,
        &a.type_key,
        &a.sport,
        &a.name,
        a.start_at,
        a.utc_offset_min,
        &a.local_date,
        a.duration_s,
        a.distance_m,
        a.avg_hr,
        a.max_hr,
        a.avg_power,
        a.max_power,
        a.calories,
        &a.fit_file,
        at,
        at
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// The user's activities that started on local dates `from` to `to` (inclusive, `YYYY-MM-DD`), oldest first.
pub async fn activities(
    pool: &AnyPool,
    user: &UserScope,
    from: &str,
    to: &str,
) -> Result<Vec<GarminActivity>, sqlx::Error> {
    crate::query_as!(
        GarminActivity,
        "SELECT garmin_id, type_key, sport, name, start_at, utc_offset_min, local_date, duration_s, distance_m, avg_hr,
                max_hr, avg_power, max_power, calories, fit_file
         FROM garmin_activities
         WHERE user_id = $1 AND local_date >= $2 AND local_date <= $3
         ORDER BY start_at, garmin_id",
        user.user_id(),
        from,
        to
    )
    .fetch_all(pool)
    .await
}

/// Stores a day of metrics: each metric `day` has fills or replaces the stored one, and one it lacks keeps the stored
/// value. A day with no metric at all isn't stored.
pub async fn save_day(pool: &AnyPool, user: &UserScope, day: &DailyMetrics, at: i64) -> Result<(), sqlx::Error> {
    let d = day;
    if *d == DailyMetrics::empty(d.date) {
        return Ok(());
    }
    let local_date = d.date.format("%Y-%m-%d").to_string();
    let stages = d.sleep_stages.as_ref().map(|s| serde_json::to_string(s).unwrap_or_else(|_| "[]".to_owned()));
    crate::query!(
        "INSERT INTO garmin_days
            (user_id, local_date, hrv_ms, sleep_seconds, sleep_score, sleep_deep_seconds, sleep_light_seconds,
             sleep_rem_seconds, sleep_awake_seconds, sleep_start_at, sleep_end_at, sleep_utc_offset_min, nap_seconds,
             sleep_stages, sleep_lowest_hr, sleep_lowest_hr_at, sleep_respiration_avg, sleep_awake_count,
             resting_hr, body_battery_high, body_battery_low, stress_avg, steps, spo2_avg, vo2max_run, vo2max_bike,
             created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19, $20, $21, $22,
                 $23, $24, $25, $26, $27, $28)
         ON CONFLICT (user_id, local_date) DO UPDATE SET
            hrv_ms = COALESCE(excluded.hrv_ms, garmin_days.hrv_ms),
            sleep_seconds = COALESCE(excluded.sleep_seconds, garmin_days.sleep_seconds),
            sleep_score = COALESCE(excluded.sleep_score, garmin_days.sleep_score),
            sleep_deep_seconds = COALESCE(excluded.sleep_deep_seconds, garmin_days.sleep_deep_seconds),
            sleep_light_seconds = COALESCE(excluded.sleep_light_seconds, garmin_days.sleep_light_seconds),
            sleep_rem_seconds = COALESCE(excluded.sleep_rem_seconds, garmin_days.sleep_rem_seconds),
            sleep_awake_seconds = COALESCE(excluded.sleep_awake_seconds, garmin_days.sleep_awake_seconds),
            sleep_start_at = COALESCE(excluded.sleep_start_at, garmin_days.sleep_start_at),
            sleep_end_at = COALESCE(excluded.sleep_end_at, garmin_days.sleep_end_at),
            sleep_utc_offset_min = COALESCE(excluded.sleep_utc_offset_min, garmin_days.sleep_utc_offset_min),
            nap_seconds = COALESCE(excluded.nap_seconds, garmin_days.nap_seconds),
            sleep_stages = COALESCE(excluded.sleep_stages, garmin_days.sleep_stages),
            sleep_lowest_hr_at = CASE WHEN excluded.sleep_lowest_hr IS NULL THEN garmin_days.sleep_lowest_hr_at
                                      ELSE excluded.sleep_lowest_hr_at END,
            sleep_lowest_hr = COALESCE(excluded.sleep_lowest_hr, garmin_days.sleep_lowest_hr),
            sleep_respiration_avg = COALESCE(excluded.sleep_respiration_avg, garmin_days.sleep_respiration_avg),
            sleep_awake_count = COALESCE(excluded.sleep_awake_count, garmin_days.sleep_awake_count),
            resting_hr = COALESCE(excluded.resting_hr, garmin_days.resting_hr),
            body_battery_high = COALESCE(excluded.body_battery_high, garmin_days.body_battery_high),
            body_battery_low = COALESCE(excluded.body_battery_low, garmin_days.body_battery_low),
            stress_avg = COALESCE(excluded.stress_avg, garmin_days.stress_avg),
            steps = COALESCE(excluded.steps, garmin_days.steps),
            spo2_avg = COALESCE(excluded.spo2_avg, garmin_days.spo2_avg),
            vo2max_run = COALESCE(excluded.vo2max_run, garmin_days.vo2max_run),
            vo2max_bike = COALESCE(excluded.vo2max_bike, garmin_days.vo2max_bike),
            updated_at = excluded.updated_at",
        user.user_id(),
        local_date,
        d.hrv_ms,
        d.sleep_seconds,
        d.sleep_score,
        d.sleep_deep_seconds,
        d.sleep_light_seconds,
        d.sleep_rem_seconds,
        d.sleep_awake_seconds,
        d.sleep_start_at,
        d.sleep_end_at,
        d.sleep_utc_offset_min,
        d.nap_seconds,
        stages,
        d.sleep_lowest_hr,
        d.sleep_lowest_hr_at,
        d.sleep_respiration_avg,
        d.sleep_awake_count,
        d.resting_hr,
        d.body_battery_high,
        d.body_battery_low,
        d.stress_avg,
        d.steps,
        d.spo2_avg,
        d.vo2max_run,
        d.vo2max_bike,
        at,
        at
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// The user's stored days from `from` to `to` (inclusive, `YYYY-MM-DD`), oldest first.
pub async fn days(pool: &AnyPool, user: &UserScope, from: &str, to: &str) -> Result<Vec<GarminDay>, sqlx::Error> {
    crate::query_as!(
        GarminDay,
        "SELECT local_date, hrv_ms, sleep_seconds, sleep_score, sleep_deep_seconds, sleep_light_seconds,
                sleep_rem_seconds, sleep_awake_seconds, sleep_start_at, sleep_end_at, sleep_utc_offset_min, nap_seconds,
                sleep_stages, sleep_lowest_hr, sleep_lowest_hr_at, sleep_respiration_avg, sleep_awake_count,
                resting_hr, body_battery_high, body_battery_low, stress_avg, steps, spo2_avg, vo2max_run, vo2max_bike
         FROM garmin_days
         WHERE user_id = $1 AND local_date >= $2 AND local_date <= $3
         ORDER BY local_date",
        user.user_id(),
        from,
        to
    )
    .fetch_all(pool)
    .await
}

/// The user's sync progress and key expiry; the default (nothing known) before the first sync or key.
pub async fn state(pool: &AnyPool, user: &UserScope) -> Result<SyncState, sqlx::Error> {
    let found = crate::query_as!(
        SyncState,
        "SELECT history_from, synced_through, last_synced_at, key_expires_at FROM garmin_sync WHERE user_id = $1",
        user.user_id()
    )
    .fetch_optional(pool)
    .await?;
    Ok(found.unwrap_or_default())
}

/// Records when the user's saved key expires (`None`: it doesn't say, or no key is saved).
pub async fn set_key_expiry(
    pool: &AnyPool,
    user: &UserScope,
    key_expires_at: Option<i64>,
    at: i64,
) -> Result<(), sqlx::Error> {
    crate::query!(
        "INSERT INTO garmin_sync (user_id, key_expires_at, updated_at) VALUES ($1, $2, $3)
         ON CONFLICT (user_id) DO UPDATE SET key_expires_at = excluded.key_expires_at, updated_at = excluded.updated_at",
        user.user_id(),
        key_expires_at,
        at
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Records a finished sync that asked Garmin for `from` to `through` (`YYYY-MM-DD`), at `at`. The history starts at the
/// earliest `from` of any sync.
pub async fn finish_sync(
    pool: &AnyPool,
    user: &UserScope,
    from: &str,
    through: &str,
    at: i64,
) -> Result<(), sqlx::Error> {
    crate::query!(
        "INSERT INTO garmin_sync (user_id, history_from, synced_through, last_synced_at, updated_at)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (user_id) DO UPDATE SET
            history_from = CASE
                WHEN garmin_sync.history_from IS NULL OR excluded.history_from < garmin_sync.history_from
                THEN excluded.history_from ELSE garmin_sync.history_from END,
            synced_through = excluded.synced_through,
            last_synced_at = excluded.last_synced_at,
            updated_at = excluded.updated_at",
        user.user_id(),
        from,
        through,
        at,
        at
    )
    .execute(pool)
    .await?;
    Ok(())
}
