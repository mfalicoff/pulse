//! Everything a user owns, as a whole: the account export and the account delete (`docs/pulse/architecture.md`,
//! "Multi-user": "Deleting an account deletes every row and file of that user, and the export (JSON + FIT files) is
//! available before").
//!
//! [`USER_TABLES`] lists every table that holds a user's rows, and whether the export carries it. A new table with a
//! `user_id` column joins it, the delete in [`delete_account`] and, unless it says why not, the export;
//! `tests/account_data.rs` fails until it does. Files live under the user's own folder (`<files>/<user_id>`), which the
//! delete removes whole.
//!
//! Every function takes the [`UserScope`] whose data it reads or deletes, and every query is scoped to it.

pub mod export;
pub mod handlers;

use std::io::ErrorKind;
use std::path::Path;

use sqlx::AnyPool;

use crate::accounts::{ADMIN_SETTING, Device, User};
use crate::activity_files;
use crate::garmin::store::{GarminActivity, GarminDay};
use crate::scope::UserScope;

/// Whether the export carries a table's rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exported {
    /// Under this key of `pulse-export.json`.
    As(&'static str),
    /// Left out, for this reason.
    No(&'static str),
}

/// Every table with a `user_id` column, and what the export does with it. The delete removes the user's rows from
/// each one.
pub const USER_TABLES: &[(&str, Exported)] = &[
    ("devices", Exported::As("devices")),
    ("refresh_tokens", Exported::No("sign-in tokens: secrets that would sign the device in")),
    ("access_tokens", Exported::No("sign-in tokens: secrets that would sign the device in")),
    ("activity_fit_files", Exported::As("activity_files")),
    ("health_samples", Exported::As("health_samples")),
    ("user_secrets", Exported::No("the Garmin and intervals.icu keys are never returned, even to their owner")),
    ("user_jobs", Exported::No("the server's schedule for the user's jobs, not the user's data")),
    ("user_job_locks", Exported::No("the scheduler's lock, not the user's data")),
    ("custom_exercises", Exported::As("custom_exercises")),
    ("routines", Exported::As("routines")),
    ("routine_exercises", Exported::As("routines")),
    ("check_ins", Exported::As("check_ins")),
    ("garmin_activities", Exported::As("garmin_activities")),
    ("garmin_days", Exported::As("garmin_days")),
    ("garmin_sync", Exported::No("where the next Garmin sync starts and when the key expires, not the user's data")),
    ("imported_nutrition_days", Exported::As("macrofactor_imports")),
    ("imported_workouts", Exported::As("macrofactor_imports")),
    ("imported_strength_sets", Exported::As("macrofactor_imports")),
    ("imported_leg_days", Exported::As("macrofactor_imports")),
    ("import_summaries", Exported::As("macrofactor_imports")),
    (
        "idempotency_keys",
        Exported::No("the keys of the app's retried writes: they name requests already applied, not the user's data"),
    ),
    ("zone_versions", Exported::As("zone_versions")),
    ("zone_suggestions", Exported::As("zone_suggestions")),
    ("zone_preferences", Exported::As("zone_preferences")),
    ("strength_links", Exported::As("strength_links")),
    (
        "notifications",
        Exported::No("the text the server raised from data the export already carries, kept 90 days for the inbox"),
    ),
    ("notification_deliveries", Exported::No("which of the user's devices showed which notification")),
    ("notification_settings", Exported::As("notification_settings")),
    ("user_settings", Exported::As("unit_settings")),
    ("solved_weeks", Exported::As("solved_weeks")),
    ("plans", Exported::As("plans")),
    ("planning_settings", Exported::As("planning_settings")),
    ("muscle_half_lives", Exported::As("muscle_half_lives")),
    (
        "watch_workouts",
        Exported::No("the intervals.icu event ids of the planned workouts sent; the plan itself is in solved_weeks"),
    ),
    ("watch_sends", Exported::No("when the last send to intervals.icu ran and how it went, not the user's data")),
];

/// An invite the user created (only the admin creates invites). Its code is stored as a hash only, so it isn't in it.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct CreatedInvite {
    pub id: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub used_at: Option<i64>,
}

/// A stored FIT file's row, without its parsed data (the export carries the raw file instead).
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct FitFileRow {
    pub activity_id: String,
    /// Relative to the files folder: `<user_id>/fit/<name>.fit`.
    pub file_path: String,
    pub file_size: i64,
    pub parser_version: i64,
    pub start_at: i64,
    pub utc_offset_s: Option<i64>,
    pub local_date: Option<String>,
    pub sport: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A health sample's row as stored, its values as the JSON text in `data`.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct SampleRow {
    pub source: String,
    pub record_id: String,
    pub kind: String,
    pub start_at: i64,
    pub end_at: Option<i64>,
    pub utc_offset_min: i64,
    pub local_date: String,
    pub origin: Option<String>,
    pub data: String,
    pub time_unknown: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

/// One of the user's own exercises as stored, its muscles as the JSON text in `muscles`.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct CustomExerciseRow {
    pub id: String,
    pub name: String,
    pub same_as: Option<String>,
    pub modifier: String,
    pub muscles: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A routine as stored, without its exercises.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct RoutineRow {
    pub id: String,
    pub name: String,
    pub usual_minutes: Option<i64>,
    pub rotation_position: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// One exercise of a routine as stored.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct RoutineExerciseRow {
    pub routine_id: String,
    pub position: i64,
    pub name: String,
    pub exercise_id: Option<String>,
    pub sets: i64,
    pub reps_min: i64,
    pub reps_max: i64,
    pub rir: Option<i64>,
}

/// A check-in as stored, its soreness and cycle answers as JSON text.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct CheckInRow {
    pub local_date: String,
    pub utc_offset_min: i64,
    pub soreness: String,
    pub energy: Option<i64>,
    pub alcohol_drinks: Option<i64>,
    pub ill: i64,
    pub cycle: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A version of one kind's zones as stored, its thresholds and bounds as JSON text.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ZoneVersionRow {
    pub kind: String,
    pub effective_from: String,
    pub method: String,
    pub thresholds: String,
    pub bounds: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A threshold suggestion as stored, whatever its status, its basis as JSON text.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ZoneSuggestionRow {
    pub id: String,
    pub kind: String,
    pub threshold: String,
    pub value: i64,
    pub source: String,
    pub detected_on: String,
    pub basis: String,
    pub derived: Option<String>,
    pub status: String,
    pub created_at: i64,
    pub decided_at: Option<i64>,
}

/// The zone preferences as stored.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ZonePreferencesRow {
    pub update_from_garmin: i64,
    pub updated_at: i64,
}

/// The notification settings as stored.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct NotificationSettingsRow {
    pub which_routine: i64,
    pub morning_recovery: i64,
    pub check_in_reminder: i64,
    pub check_in_time: String,
    pub garmin: i64,
    pub quiet_hours: i64,
    pub quiet_from: String,
    pub quiet_to: String,
    pub updated_at: i64,
}

/// The settings as stored (`user_settings`): the units and the sex for calculations.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct UnitSettingsRow {
    pub distance_unit: String,
    pub weight_unit: String,
    pub temperature_unit: String,
    pub pool_unit: String,
    pub week_start: String,
    pub clock: String,
    pub sex_for_calculations: Option<String>,
    pub updated_at: i64,
}

/// A solved week as stored (`solved_weeks`), its JSON columns as text.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct SolvedWeekRow {
    pub week_start: String,
    pub plans: String,
    pub edits: Option<String>,
    pub pins: String,
    pub solution: String,
    pub solved_today: String,
    pub solved_now: String,
    pub solved_at: i64,
}

/// A plan as stored (`plans`), its JSON columns as text.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct PlanRow {
    pub id: String,
    pub name: String,
    pub sport: String,
    pub goal_type: String,
    pub goal: String,
    pub targets: String,
    pub start_date: String,
    pub end_date: Option<String>,
    pub priority: String,
    pub status: String,
    pub ended_on: Option<String>,
    pub merged_into: Option<String>,
    pub weeks: Option<String>,
    pub goal_check: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// The planning settings as stored (`planning_settings`).
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct PlanningSettingsRow {
    pub settings: String,
    pub time_zone: Option<String>,
    pub updated_at: i64,
}

/// A muscle's learned half-life as stored (`muscle_half_lives`).
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct MuscleHalfLifeRow {
    pub muscle: String,
    pub factor: f64,
    pub raised_on: String,
    pub updated_at: i64,
}

/// Every row of the user's that the export carries.
#[derive(Debug, Clone, PartialEq)]
pub struct UserData {
    pub user: User,
    pub devices: Vec<Device>,
    pub invites: Vec<CreatedInvite>,
    pub fit_files: Vec<FitFileRow>,
    pub samples: Vec<SampleRow>,
    pub custom_exercises: Vec<CustomExerciseRow>,
    pub routines: Vec<RoutineRow>,
    pub routine_exercises: Vec<RoutineExerciseRow>,
    pub check_ins: Vec<CheckInRow>,
    pub garmin_activities: Vec<GarminActivity>,
    pub garmin_days: Vec<GarminDay>,
    /// What the user's MacroFactor and workout CSV imports stored.
    pub imports: crate::macrofactor::Stored,
    pub zone_versions: Vec<ZoneVersionRow>,
    pub zone_suggestions: Vec<ZoneSuggestionRow>,
    pub zone_preferences: Option<ZonePreferencesRow>,
    /// The routines the user picked for strength sessions.
    pub strength_links: Vec<crate::strength::Link>,
    pub notification_settings: Option<NotificationSettingsRow>,
    pub unit_settings: Option<UnitSettingsRow>,
    /// The planner's answers for the user's weeks.
    pub solved_weeks: Vec<SolvedWeekRow>,
    /// The user's training plans, ended ones included.
    pub plans: Vec<PlanRow>,
    pub planning_settings: Option<PlanningSettingsRow>,
    /// The half-lives the muscle model learned from the user's soreness check-ins.
    pub muscle_half_lives: Vec<MuscleHalfLifeRow>,
}

/// Why the export or the delete failed. No variant carries a value, a path or an id, so each can be logged as it is.
#[derive(Debug, thiserror::Error)]
pub enum AccountDataError {
    #[error("the account doesn't exist")]
    NotFound,
    #[error("the admin can't delete their account while other accounts exist")]
    AdminHasMembers,
    #[error("the files folder could not be read or written")]
    Io,
    #[error("the export archive could not be written")]
    Archive,
    #[error("the database refused the query or could not be reached")]
    Database(#[from] sqlx::Error),
}

/// Reads every row of the user's that the export carries ([`USER_TABLES`]), in one transaction so they agree.
pub async fn read(pool: &AnyPool, user: &UserScope) -> Result<UserData, AccountDataError> {
    let user_id = user.user_id();
    let mut tx = pool.begin().await?;
    let account = crate::query_as!(
        User,
        "SELECT id, email, name, password_hash, is_admin, created_at, password_changed_at FROM users WHERE id = $1",
        user_id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(AccountDataError::NotFound)?;
    let devices = crate::query_as!(
        Device,
        "SELECT id, name, created_at, last_used_at FROM devices WHERE user_id = $1 ORDER BY created_at, id",
        user_id
    )
    .fetch_all(&mut *tx)
    .await?;
    let invites = crate::query_as!(
        CreatedInvite,
        "SELECT id, created_at, expires_at, used_at FROM invites WHERE created_by = $1 ORDER BY created_at, id",
        user_id
    )
    .fetch_all(&mut *tx)
    .await?;
    let fit_files = crate::query_as!(
        FitFileRow,
        "SELECT activity_id, file_path, file_size, parser_version, start_at, utc_offset_s, local_date, sport,
                created_at, updated_at
         FROM activity_fit_files WHERE user_id = $1 ORDER BY start_at, activity_id",
        user_id
    )
    .fetch_all(&mut *tx)
    .await?;
    let samples = crate::query_as!(
        SampleRow,
        "SELECT source, record_id, kind, start_at, end_at, utc_offset_min, local_date, origin, data, time_unknown,
                created_at, updated_at
         FROM health_samples WHERE user_id = $1 ORDER BY start_at, source, record_id",
        user_id
    )
    .fetch_all(&mut *tx)
    .await?;
    let custom_exercises = crate::query_as!(
        CustomExerciseRow,
        "SELECT id, name, same_as, modifier, muscles, created_at, updated_at
         FROM custom_exercises WHERE user_id = $1 ORDER BY created_at, id",
        user_id
    )
    .fetch_all(&mut *tx)
    .await?;
    let routines = crate::query_as!(
        RoutineRow,
        "SELECT id, name, usual_minutes, rotation_position, created_at, updated_at FROM routines
         WHERE user_id = $1 ORDER BY created_at, id",
        user_id
    )
    .fetch_all(&mut *tx)
    .await?;
    let routine_exercises = crate::query_as!(
        RoutineExerciseRow,
        "SELECT routine_id, position, name, exercise_id, sets, reps_min, reps_max, rir
         FROM routine_exercises WHERE user_id = $1 ORDER BY routine_id, position",
        user_id
    )
    .fetch_all(&mut *tx)
    .await?;
    let check_ins = crate::query_as!(
        CheckInRow,
        "SELECT local_date, utc_offset_min, soreness, energy, alcohol_drinks, ill, cycle, created_at, updated_at
         FROM check_ins WHERE user_id = $1 ORDER BY local_date",
        user_id
    )
    .fetch_all(&mut *tx)
    .await?;
    let garmin_activities = crate::query_as!(
        GarminActivity,
        "SELECT garmin_id, type_key, sport, name, start_at, utc_offset_min, local_date, duration_s, distance_m, avg_hr,
                max_hr, avg_power, max_power, calories, fit_file
         FROM garmin_activities WHERE user_id = $1 ORDER BY start_at, garmin_id",
        user_id
    )
    .fetch_all(&mut *tx)
    .await?;
    let garmin_days = crate::query_as!(
        GarminDay,
        "SELECT local_date, hrv_ms, sleep_seconds, sleep_score, sleep_deep_seconds, sleep_light_seconds,
                sleep_rem_seconds, sleep_awake_seconds, sleep_start_at, sleep_end_at, sleep_utc_offset_min, nap_seconds,
                sleep_stages, sleep_lowest_hr, sleep_lowest_hr_at, sleep_respiration_avg, sleep_awake_count,
                resting_hr, body_battery_high, body_battery_low, stress_avg, steps, spo2_avg, vo2max_run, vo2max_bike
         FROM garmin_days WHERE user_id = $1 ORDER BY local_date",
        user_id
    )
    .fetch_all(&mut *tx)
    .await?;
    let imports = crate::macrofactor::stored(&mut tx, user).await?;
    let zone_versions = crate::query_as!(
        ZoneVersionRow,
        "SELECT kind, effective_from, method, thresholds, bounds, created_at, updated_at
         FROM zone_versions WHERE user_id = $1 ORDER BY kind, effective_from",
        user_id
    )
    .fetch_all(&mut *tx)
    .await?;
    let zone_suggestions = crate::query_as!(
        ZoneSuggestionRow,
        "SELECT id, kind, threshold, value, source, detected_on, basis, derived, status, created_at, decided_at
         FROM zone_suggestions WHERE user_id = $1 ORDER BY created_at, id",
        user_id
    )
    .fetch_all(&mut *tx)
    .await?;
    let zone_preferences = crate::query_as!(
        ZonePreferencesRow,
        "SELECT update_from_garmin, updated_at FROM zone_preferences WHERE user_id = $1",
        user_id
    )
    .fetch_optional(&mut *tx)
    .await?;
    let strength_links = crate::query_as!(
        crate::strength::Link,
        "SELECT source, source_id, routine_id, linked_at FROM strength_links
         WHERE user_id = $1 ORDER BY linked_at, source, source_id",
        user_id
    )
    .fetch_all(&mut *tx)
    .await?;
    let notification_settings = crate::query_as!(
        NotificationSettingsRow,
        "SELECT which_routine, morning_recovery, check_in_reminder, check_in_time, garmin, quiet_hours, quiet_from,
                quiet_to, updated_at
         FROM notification_settings WHERE user_id = $1",
        user_id
    )
    .fetch_optional(&mut *tx)
    .await?;
    let unit_settings = crate::query_as!(
        UnitSettingsRow,
        "SELECT distance_unit, weight_unit, temperature_unit, pool_unit, week_start, clock, sex_for_calculations,
                updated_at
         FROM user_settings WHERE user_id = $1",
        user_id
    )
    .fetch_optional(&mut *tx)
    .await?;
    let solved_weeks = crate::query_as!(
        SolvedWeekRow,
        "SELECT week_start, plans, edits, pins, solution, solved_today, solved_now, solved_at
         FROM solved_weeks WHERE user_id = $1 ORDER BY week_start",
        user_id
    )
    .fetch_all(&mut *tx)
    .await?;
    let plans = crate::query_as!(
        PlanRow,
        "SELECT id, name, sport, goal_type, goal, targets, start_date, end_date, priority, status, ended_on,
                merged_into, weeks, goal_check, created_at, updated_at
         FROM plans WHERE user_id = $1 ORDER BY created_at, id",
        user_id
    )
    .fetch_all(&mut *tx)
    .await?;
    let muscle_half_lives = crate::query_as!(
        MuscleHalfLifeRow,
        "SELECT muscle, factor, raised_on, updated_at FROM muscle_half_lives WHERE user_id = $1 ORDER BY muscle",
        user_id
    )
    .fetch_all(&mut *tx)
    .await?;
    let planning_settings = crate::query_as!(
        PlanningSettingsRow,
        "SELECT settings, time_zone, updated_at FROM planning_settings WHERE user_id = $1",
        user_id
    )
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(UserData {
        user: account,
        devices,
        invites,
        fit_files,
        samples,
        custom_exercises,
        routines,
        routine_exercises,
        check_ins,
        garmin_activities,
        garmin_days,
        imports,
        zone_versions,
        zone_suggestions,
        zone_preferences,
        strength_links,
        notification_settings,
        unit_settings,
        solved_weeks,
        plans,
        planning_settings,
        muscle_half_lives,
    })
}

/// Deletes the user's account: every row of theirs in [`USER_TABLES`], the invites they created, the account itself,
/// and their files folder (`<files>/<user_id>`).
///
/// The admin can leave only as the server's last account ([`AccountDataError::AdminHasMembers`] otherwise); the
/// server then waits for a new first account, which becomes the admin.
///
/// The rows go in one transaction, and the files are removed before it commits: if the files can't be removed nothing
/// is deleted, and if the commit fails the rows stay and the delete can be tried again.
pub async fn delete_account(pool: &AnyPool, files_dir: &Path, user: &UserScope) -> Result<(), AccountDataError> {
    let user_id = user.user_id();
    let folder = activity_files::user_dir(files_dir, user).map_err(|_| AccountDataError::Io)?;
    let mut tx = pool.begin().await?;

    let is_admin = crate::query_scalar!(i64, "SELECT is_admin FROM users WHERE id = $1", user_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(AccountDataError::NotFound)?;
    if is_admin != 0 {
        // isolation: unscoped, counts the accounts: the admin may leave only as the last one
        let accounts =
            crate::query_scalar!(i64, r#"SELECT count(*) AS "count!" FROM users"#).fetch_one(&mut *tx).await?;
        if accounts > 1 {
            return Err(AccountDataError::AdminHasMembers);
        }
    }

    // Every table of USER_TABLES, children before their parents.
    crate::query!("DELETE FROM notification_deliveries WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM notifications WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM notification_settings WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM user_settings WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM solved_weeks WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM plans WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM planning_settings WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM muscle_half_lives WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM watch_workouts WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM watch_sends WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM access_tokens WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM refresh_tokens WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM devices WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM activity_fit_files WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM health_samples WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM user_secrets WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM user_jobs WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM user_job_locks WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM strength_links WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM routine_exercises WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM routines WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM custom_exercises WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM check_ins WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM idempotency_keys WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM garmin_activities WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM garmin_days WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM garmin_sync WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::macrofactor::delete_all(&mut tx, user).await?;
    crate::query!("DELETE FROM zone_versions WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM zone_suggestions WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM zone_preferences WHERE user_id = $1", user_id).execute(&mut *tx).await?;

    // The invites the user created, and the mark of the one they signed up with.
    crate::query!("DELETE FROM invites WHERE created_by = $1", user_id).execute(&mut *tx).await?;
    crate::query!("UPDATE invites SET used_by = NULL WHERE used_by = $1", user_id).execute(&mut *tx).await?;
    if is_admin != 0 {
        crate::query!("DELETE FROM server_settings WHERE key = $1 AND value = $2", ADMIN_SETTING, user_id)
            .execute(&mut *tx)
            .await?;
    }
    crate::query!("DELETE FROM users WHERE id = $1", user_id).execute(&mut *tx).await?;

    remove_dir(&folder).await?;
    tx.commit().await?;
    // A job that wrote a file between the removal and the commit left it behind; its row was refused (the foreign key
    // to `users`), so the file is an orphan. Remove the folder once more.
    if remove_dir(&folder).await.is_err() {
        tracing::warn!("a deleted account's files folder could not be removed again");
    }
    Ok(())
}

async fn remove_dir(folder: &Path) -> Result<(), AccountDataError> {
    match tokio::fs::remove_dir_all(folder).await {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(_) => Err(AccountDataError::Io),
    }
}
