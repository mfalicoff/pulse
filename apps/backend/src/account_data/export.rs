//! The account export archive: a zip with `pulse-export.json` (every row of the user's that the export carries, see
//! [`super::USER_TABLES`]) and their raw files under `fit/`. The layout is documented in `contracts/openapi.yaml`
//! (`GET /api/v1/me/export`), and `pulse-export.json` is its `AccountExport` schema.
//!
//! The archive is written to an unnamed temporary file in the files folder, read from the database and the disk, so a
//! large export never sits in memory; the file disappears when the response is sent or dropped.

use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;
use zip::CompressionMethod;
use zip::write::{SimpleFileOptions, ZipWriter};

use super::{AccountDataError, UserData};
use crate::instant::rfc3339;

/// The name of the JSON file inside the archive.
pub const JSON_NAME: &str = "pulse-export.json";
/// `format` of `pulse-export.json`.
pub const FORMAT: &str = "pulse-export";
/// `version` of `pulse-export.json`. Goes up when a field changes meaning or goes away; new fields don't change it.
pub const VERSION: i64 = 1;

/// `pulse-export.json`.
#[derive(Debug, Serialize)]
pub struct ExportJson {
    pub format: &'static str,
    pub version: i64,
    pub exported_at: String,
    pub account: Account,
    pub devices: Vec<Device>,
    pub invites: Vec<Invite>,
    pub activity_files: Vec<ActivityFile>,
    pub health_samples: Vec<HealthSample>,
    pub custom_exercises: Vec<CustomExercise>,
    pub routines: Vec<Routine>,
    pub check_ins: Vec<CheckIn>,
    pub garmin_activities: Vec<GarminActivity>,
    pub garmin_days: Vec<GarminDay>,
    pub macrofactor_imports: MacroFactorImports,
    pub zone_versions: Vec<ZoneVersion>,
    pub zone_suggestions: Vec<ZoneSuggestion>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zone_preferences: Option<ZonePreferences>,
    pub strength_links: Vec<StrengthLink>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notification_settings: Option<NotificationSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit_settings: Option<UnitSettings>,
    pub solved_weeks: Vec<SolvedWeek>,
    pub plans: Vec<ExportedPlan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub planning_settings: Option<ExportedPlanningSettings>,
    pub muscle_half_lives: Vec<MuscleHalfLife>,
}

#[derive(Debug, Serialize)]
pub struct Account {
    pub id: String,
    pub email: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub is_admin: bool,
    pub created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password_changed_at: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub last_used_at: String,
}

#[derive(Debug, Serialize)]
pub struct Invite {
    pub id: String,
    pub created_at: String,
    pub expires_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used_at: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ActivityFile {
    pub activity_id: String,
    /// The raw FIT file's path inside the archive (`fit/<name>.fit`); absent when it was missing from the disk.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    pub file_size: i64,
    pub parser_version: i64,
    pub start: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub utc_offset_s: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sport: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct HealthSample {
    pub source: String,
    pub record_id: String,
    pub kind: String,
    pub start: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<String>,
    pub utc_offset_min: i64,
    pub local_date: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// The kind's values, as stored.
    pub data: Value,
    pub time_unknown: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct CustomExercise {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub same_as: Option<String>,
    pub modifier: String,
    /// Its own muscles as stored (`[{"muscle", "role"}]`); empty when it is the same as a catalogue exercise.
    pub muscles: Value,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct Routine {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usual_minutes: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation_position: Option<i64>,
    pub exercises: Vec<RoutineExercise>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct RoutineExercise {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exercise_id: Option<String>,
    pub sets: i64,
    pub reps_min: i64,
    pub reps_max: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rir: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct CheckIn {
    pub local_date: String,
    pub utc_offset_min: i64,
    /// A level per body region answered, as stored.
    pub soreness: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub energy: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alcohol_drinks: Option<i64>,
    pub ill: bool,
    /// The period flow and cycle symptoms, as stored; absent when the user doesn't track their cycle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cycle: Option<Value>,
    pub created_at: String,
    pub updated_at: String,
}

/// An activity from Garmin's activity list. Its FIT file, when it has one, is in `activity_files` as
/// `garmin:<garmin_id>`.
#[derive(Debug, Serialize)]
pub struct GarminActivity {
    pub garmin_id: i64,
    pub type_key: String,
    pub sport: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub start: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub utc_offset_min: Option<i64>,
    pub local_date: String,
    pub duration_s: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_hr: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_hr: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_power: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_power: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calories: Option<f64>,
    /// `stored`, `none` or `unreadable`.
    pub fit_file: String,
}

/// A day of Garmin's daily metrics. A metric the watch didn't record is absent.
#[derive(Debug, Serialize)]
pub struct GarminDay {
    pub local_date: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hrv_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep_seconds: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep_score: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep_deep_seconds: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep_light_seconds: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep_rem_seconds: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep_awake_seconds: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep_start: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep_end: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep_utc_offset_min: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nap_seconds: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep_stages: Option<Vec<crate::sleep::SpanView>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep_lowest_hr: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep_lowest_hr_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep_respiration_avg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep_awake_count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resting_hr: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_battery_high: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_battery_low: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stress_avg: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steps: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spo2_avg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vo2max_run: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vo2max_bike: Option<f64>,
}

/// What the user's MacroFactor and workout CSV imports stored.
#[derive(Debug, Serialize)]
pub struct MacroFactorImports {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_import: Option<LastImport>,
    pub nutrition_days: Vec<NutritionDay>,
    pub workouts: Vec<ImportedWorkout>,
    pub leg_days: Vec<LegDay>,
}

#[derive(Debug, Serialize)]
pub struct LastImport {
    pub source: String,
    pub imported_at: String,
    pub time_zone: String,
    pub first: String,
    pub last: String,
    pub workouts: i64,
    pub days: i64,
    pub skipped: i64,
}

#[derive(Debug, Serialize)]
pub struct NutritionDay {
    pub source: String,
    pub local_date: String,
    /// The fields the import stored, by name; a field it didn't is absent.
    pub values: serde_json::Map<String, Value>,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct ImportedWorkout {
    pub source: String,
    pub workout_id: String,
    pub local_date: String,
    pub name: String,
    pub start: String,
    pub utc_offset_min: i64,
    pub duration_s: f64,
    pub sets: Vec<ImportedSet>,
    pub imported_at: String,
}

#[derive(Debug, Serialize)]
pub struct ImportedSet {
    pub exercise: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set_type: Option<String>,
    pub warmup: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight_kg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reps: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rir: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct LegDay {
    pub source: String,
    pub local_date: String,
    pub leg_sets: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leg_volume_kg: Option<f64>,
}

fn macrofactor_imports(stored: &crate::macrofactor::Stored) -> MacroFactorImports {
    MacroFactorImports {
        last_import: stored.last_import.as_ref().map(|l| LastImport {
            source: l.source.clone(),
            imported_at: rfc3339(l.imported_at),
            time_zone: l.time_zone.clone(),
            first: l.first_date.clone(),
            last: l.last_date.clone(),
            workouts: l.workouts,
            days: l.days,
            skipped: l.skipped,
        }),
        nutrition_days: stored
            .nutrition_days
            .iter()
            .map(|d| {
                let fields = [
                    d.calories_kcal,
                    d.carbohydrate_g,
                    d.protein_g,
                    d.fat_g,
                    d.weight_kg,
                    d.expenditure_kcal,
                    d.trend_weight_kg,
                    d.steps,
                ];
                let values = crate::macrofactor::NUTRITION_FIELDS
                    .iter()
                    .zip(fields)
                    .filter_map(|(name, v)| v.map(|v| ((*name).to_owned(), serde_json::json!(v))))
                    .collect();
                NutritionDay {
                    source: d.source.clone(),
                    local_date: d.local_date.clone(),
                    values,
                    updated_at: rfc3339(d.updated_at),
                }
            })
            .collect(),
        workouts: stored
            .workouts
            .iter()
            .map(|w| ImportedWorkout {
                source: w.source.clone(),
                workout_id: w.workout_id.clone(),
                local_date: w.local_date.clone(),
                name: w.name.clone(),
                start: rfc3339(w.start_at),
                utc_offset_min: w.utc_offset_min,
                duration_s: w.duration_s,
                // In order: the rows are sorted by source, workout and position.
                sets: stored
                    .sets
                    .iter()
                    .filter(|s| s.source == w.source && s.workout_id == w.workout_id)
                    .map(|s| ImportedSet {
                        exercise: s.exercise.clone(),
                        set_type: s.set_type.clone(),
                        warmup: s.warmup != 0,
                        weight_kg: s.weight_kg,
                        reps: s.reps,
                        rir: s.rir,
                    })
                    .collect(),
                imported_at: rfc3339(w.imported_at),
            })
            .collect(),
        leg_days: stored
            .leg_days
            .iter()
            .map(|l| LegDay {
                source: l.source.clone(),
                local_date: l.local_date.clone(),
                leg_sets: l.leg_sets,
                leg_volume_kg: l.leg_volume_kg,
            })
            .collect(),
    }
}

#[derive(Debug, Serialize)]
pub struct ZoneVersion {
    pub kind: String,
    pub effective_from: String,
    pub method: String,
    /// Each threshold with its value, source and date, as stored.
    pub thresholds: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounds: Option<Value>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct ZoneSuggestion {
    pub id: String,
    pub kind: String,
    pub threshold: String,
    pub value: i64,
    pub source: String,
    pub detected_on: String,
    pub basis: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub derived: Option<String>,
    pub status: String,
    pub created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decided_at: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct StrengthLink {
    pub source: String,
    pub source_id: String,
    pub routine_id: String,
    pub linked_at: String,
}

#[derive(Debug, Serialize)]
pub struct ZonePreferences {
    pub update_from_garmin: bool,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct NotificationSettings {
    pub which_routine: bool,
    pub morning_recovery: bool,
    pub check_in_reminder: bool,
    pub check_in_time: String,
    pub garmin: bool,
    pub quiet_hours: bool,
    pub quiet_from: String,
    pub quiet_to: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct UnitSettings {
    pub distance: String,
    pub weight: String,
    pub temperature: String,
    pub pool: String,
    pub week_start: String,
    pub clock: String,
    /// `male` or `female`; absent when not set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sex_for_calculations: Option<String>,
    pub updated_at: String,
}

/// A solved week: the planner's answer and what it was solved with, as the planner contract's JSON.
#[derive(Debug, Serialize)]
pub struct SolvedWeek {
    pub week_start: String,
    pub plans: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edits: Option<Value>,
    pub pins: Value,
    pub solution: Value,
    pub solved_today: String,
    pub solved_now: String,
    pub solved_at: String,
}

/// A training plan as stored, its goal, targets and built weeks as JSON.
#[derive(Debug, Serialize)]
pub struct ExportedPlan {
    pub id: String,
    pub name: String,
    pub sport: String,
    pub goal_type: String,
    pub goal: Value,
    pub targets: Value,
    pub start_date: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_date: Option<String>,
    pub priority: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_on: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merged_into: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weeks: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal_check: Option<Value>,
    pub created_at: String,
    pub updated_at: String,
}

/// The planning settings as stored.
#[derive(Debug, Serialize)]
pub struct ExportedPlanningSettings {
    pub settings: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct MuscleHalfLife {
    pub muscle: String,
    pub factor: f64,
    pub raised_on: String,
    pub updated_at: String,
}

/// The archive's file name for an export made at `now`: `pulse-export-YYYY-MM-DD.zip` (the UTC date).
pub fn file_name(now: i64) -> String {
    format!("pulse-export-{}.zip", &rfc3339(now)[..10])
}

/// Writes the archive of `data`, with the raw files read from `files_dir`, to an unnamed temporary file in `files_dir`,
/// and returns it rewound, with its size. Blocking: run it on the blocking pool.
pub fn write_archive(data: &UserData, files_dir: &Path, now: i64) -> Result<(File, u64), AccountDataError> {
    std::fs::create_dir_all(files_dir).map_err(|_| AccountDataError::Io)?;
    let file = tempfile::tempfile_in(files_dir).map_err(|_| AccountDataError::Io)?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).large_file(true);

    let mut activity_files = Vec::with_capacity(data.fit_files.len());
    for row in &data.fit_files {
        let file = match raw_file(files_dir, &row.file_path) {
            Some((source, name)) => {
                let inside = format!("fit/{name}");
                zip.start_file(inside.as_str(), options).map_err(|_| AccountDataError::Archive)?;
                let mut source = source;
                std::io::copy(&mut source, &mut zip).map_err(|_| AccountDataError::Io)?;
                Some(inside)
            }
            None => {
                tracing::warn!("a stored FIT file is missing from the files folder; the export lists it without it");
                None
            }
        };
        activity_files.push(ActivityFile {
            activity_id: row.activity_id.clone(),
            file,
            file_size: row.file_size,
            parser_version: row.parser_version,
            start: rfc3339(row.start_at),
            utc_offset_s: row.utc_offset_s,
            local_date: row.local_date.clone(),
            sport: row.sport.clone(),
            created_at: rfc3339(row.created_at),
            updated_at: rfc3339(row.updated_at),
        });
    }

    let json = export_json(data, activity_files, now);
    zip.start_file(JSON_NAME, options).map_err(|_| AccountDataError::Archive)?;
    serde_json::to_writer_pretty(&mut zip, &json).map_err(|_| AccountDataError::Archive)?;
    zip.flush().map_err(|_| AccountDataError::Io)?;

    let mut file = zip.finish().map_err(|_| AccountDataError::Archive)?;
    let size = file.seek(SeekFrom::End(0)).map_err(|_| AccountDataError::Io)?;
    file.seek(SeekFrom::Start(0)).map_err(|_| AccountDataError::Io)?;
    Ok((file, size))
}

/// The stored raw file at `relative` (to the files folder), opened, and its file name. `None` when it is missing, or
/// when the stored path isn't a plain `<user_id>/fit/<name>` one.
fn raw_file(files_dir: &Path, relative: &str) -> Option<(File, String)> {
    let path = PathBuf::from(relative);
    let plain = path.components().all(|c| matches!(c, std::path::Component::Normal(_)));
    if !plain {
        return None;
    }
    let name = path.file_name()?.to_str()?.to_owned();
    let file = File::open(files_dir.join(&path)).ok()?;
    Some((file, name))
}

fn export_json(data: &UserData, activity_files: Vec<ActivityFile>, now: i64) -> ExportJson {
    let user = &data.user;
    ExportJson {
        format: FORMAT,
        version: VERSION,
        exported_at: rfc3339(now),
        account: Account {
            id: user.id.clone(),
            email: user.email.clone(),
            name: user.name.clone(),
            is_admin: user.admin(),
            created_at: rfc3339(user.created_at),
            password_changed_at: user.password_changed_at.map(rfc3339),
        },
        devices: data
            .devices
            .iter()
            .map(|d| Device {
                id: d.id.clone(),
                name: d.name.clone(),
                created_at: rfc3339(d.created_at),
                last_used_at: rfc3339(d.last_used_at),
            })
            .collect(),
        invites: data
            .invites
            .iter()
            .map(|i| Invite {
                id: i.id.clone(),
                created_at: rfc3339(i.created_at),
                expires_at: rfc3339(i.expires_at),
                used_at: i.used_at.map(rfc3339),
            })
            .collect(),
        activity_files,
        health_samples: data
            .samples
            .iter()
            .map(|s| HealthSample {
                source: s.source.clone(),
                record_id: s.record_id.clone(),
                kind: s.kind.clone(),
                start: rfc3339(s.start_at),
                end: s.end_at.map(rfc3339),
                utc_offset_min: s.utc_offset_min,
                local_date: s.local_date.clone(),
                origin: s.origin.clone(),
                // Stored as a JSON object by `health_samples`.
                data: stored_json(&s.data, Value::is_object),
                time_unknown: s.time_unknown != 0,
                created_at: rfc3339(s.created_at),
                updated_at: rfc3339(s.updated_at),
            })
            .collect(),
        custom_exercises: data
            .custom_exercises
            .iter()
            .map(|e| CustomExercise {
                id: e.id.clone(),
                name: e.name.clone(),
                same_as: e.same_as.clone(),
                modifier: e.modifier.clone(),
                muscles: serde_json::from_str::<Value>(&e.muscles)
                    .ok()
                    .filter(Value::is_array)
                    .unwrap_or_else(|| serde_json::json!([{ "raw": e.muscles }])),
                created_at: rfc3339(e.created_at),
                updated_at: rfc3339(e.updated_at),
            })
            .collect(),
        routines: data
            .routines
            .iter()
            .map(|r| Routine {
                id: r.id.clone(),
                name: r.name.clone(),
                usual_minutes: r.usual_minutes,
                rotation_position: r.rotation_position,
                // In order: the rows are sorted by routine and position.
                exercises: data
                    .routine_exercises
                    .iter()
                    .filter(|e| e.routine_id == r.id)
                    .map(|e| RoutineExercise {
                        name: e.name.clone(),
                        exercise_id: e.exercise_id.clone(),
                        sets: e.sets,
                        reps_min: e.reps_min,
                        reps_max: e.reps_max,
                        rir: e.rir,
                    })
                    .collect(),
                created_at: rfc3339(r.created_at),
                updated_at: rfc3339(r.updated_at),
            })
            .collect(),
        check_ins: data
            .check_ins
            .iter()
            .map(|c| CheckIn {
                local_date: c.local_date.clone(),
                utc_offset_min: c.utc_offset_min,
                soreness: stored_json(&c.soreness, Value::is_object),
                energy: c.energy,
                alcohol_drinks: c.alcohol_drinks,
                ill: c.ill != 0,
                cycle: c.cycle.as_deref().map(|cycle| stored_json(cycle, Value::is_object)),
                created_at: rfc3339(c.created_at),
                updated_at: rfc3339(c.updated_at),
            })
            .collect(),
        garmin_activities: data
            .garmin_activities
            .iter()
            .map(|a| GarminActivity {
                garmin_id: a.garmin_id,
                type_key: a.type_key.clone(),
                sport: a.sport.clone(),
                name: a.name.clone(),
                start: rfc3339(a.start_at),
                utc_offset_min: a.utc_offset_min,
                local_date: a.local_date.clone(),
                duration_s: a.duration_s,
                distance_m: a.distance_m,
                avg_hr: a.avg_hr,
                max_hr: a.max_hr,
                avg_power: a.avg_power,
                max_power: a.max_power,
                calories: a.calories,
                fit_file: a.fit_file.clone(),
            })
            .collect(),
        garmin_days: data
            .garmin_days
            .iter()
            .map(|d| GarminDay {
                local_date: d.local_date.clone(),
                hrv_ms: d.hrv_ms,
                sleep_seconds: d.sleep_seconds,
                sleep_score: d.sleep_score,
                sleep_deep_seconds: d.sleep_deep_seconds,
                sleep_light_seconds: d.sleep_light_seconds,
                sleep_rem_seconds: d.sleep_rem_seconds,
                sleep_awake_seconds: d.sleep_awake_seconds,
                sleep_start: d.sleep_start_at.map(rfc3339),
                sleep_end: d.sleep_end_at.map(rfc3339),
                sleep_utc_offset_min: d.sleep_utc_offset_min,
                nap_seconds: d.nap_seconds,
                sleep_stages: d
                    .sleep_spans()
                    .map(|spans| spans.iter().map(|s| crate::sleep::SpanView::of(&(*s).into())).collect()),
                sleep_lowest_hr: d.sleep_lowest_hr,
                sleep_lowest_hr_at: d.sleep_lowest_hr_at.map(rfc3339),
                sleep_respiration_avg: d.sleep_respiration_avg,
                sleep_awake_count: d.sleep_awake_count,
                resting_hr: d.resting_hr,
                body_battery_high: d.body_battery_high,
                body_battery_low: d.body_battery_low,
                stress_avg: d.stress_avg,
                steps: d.steps,
                spo2_avg: d.spo2_avg,
                vo2max_run: d.vo2max_run,
                vo2max_bike: d.vo2max_bike,
            })
            .collect(),
        macrofactor_imports: macrofactor_imports(&data.imports),
        zone_versions: data
            .zone_versions
            .iter()
            .map(|v| ZoneVersion {
                kind: v.kind.clone(),
                effective_from: v.effective_from.clone(),
                method: v.method.clone(),
                thresholds: stored_json(&v.thresholds, Value::is_object),
                bounds: v.bounds.as_deref().map(|b| stored_json(b, Value::is_array)),
                created_at: rfc3339(v.created_at),
                updated_at: rfc3339(v.updated_at),
            })
            .collect(),
        zone_suggestions: data
            .zone_suggestions
            .iter()
            .map(|s| ZoneSuggestion {
                id: s.id.clone(),
                kind: s.kind.clone(),
                threshold: s.threshold.clone(),
                value: s.value,
                source: s.source.clone(),
                detected_on: s.detected_on.clone(),
                basis: stored_json(&s.basis, Value::is_object),
                derived: s.derived.clone(),
                status: s.status.clone(),
                created_at: rfc3339(s.created_at),
                decided_at: s.decided_at.map(rfc3339),
            })
            .collect(),
        zone_preferences: data.zone_preferences.as_ref().map(|p| ZonePreferences {
            update_from_garmin: p.update_from_garmin != 0,
            updated_at: rfc3339(p.updated_at),
        }),
        strength_links: data
            .strength_links
            .iter()
            .map(|l| StrengthLink {
                source: l.source.clone(),
                source_id: l.source_id.clone(),
                routine_id: l.routine_id.clone(),
                linked_at: rfc3339(l.linked_at),
            })
            .collect(),
        notification_settings: data.notification_settings.as_ref().map(|n| NotificationSettings {
            which_routine: n.which_routine != 0,
            morning_recovery: n.morning_recovery != 0,
            check_in_reminder: n.check_in_reminder != 0,
            check_in_time: n.check_in_time.clone(),
            garmin: n.garmin != 0,
            quiet_hours: n.quiet_hours != 0,
            quiet_from: n.quiet_from.clone(),
            quiet_to: n.quiet_to.clone(),
            updated_at: rfc3339(n.updated_at),
        }),
        unit_settings: data.unit_settings.as_ref().map(|u| UnitSettings {
            distance: u.distance_unit.clone(),
            weight: u.weight_unit.clone(),
            temperature: u.temperature_unit.clone(),
            pool: u.pool_unit.clone(),
            week_start: u.week_start.clone(),
            clock: u.clock.clone(),
            sex_for_calculations: u.sex_for_calculations.clone(),
            updated_at: rfc3339(u.updated_at),
        }),
        solved_weeks: data
            .solved_weeks
            .iter()
            .map(|w| SolvedWeek {
                week_start: w.week_start.clone(),
                plans: stored_json(&w.plans, Value::is_array),
                edits: w.edits.as_deref().map(|e| stored_json(e, Value::is_object)),
                pins: stored_json(&w.pins, Value::is_array),
                solution: stored_json(&w.solution, Value::is_object),
                solved_today: w.solved_today.clone(),
                solved_now: w.solved_now.clone(),
                solved_at: rfc3339(w.solved_at),
            })
            .collect(),
        plans: data
            .plans
            .iter()
            .map(|p| ExportedPlan {
                id: p.id.clone(),
                name: p.name.clone(),
                sport: p.sport.clone(),
                goal_type: p.goal_type.clone(),
                goal: stored_json(&p.goal, Value::is_object),
                targets: stored_json(&p.targets, Value::is_array),
                start_date: p.start_date.clone(),
                end_date: p.end_date.clone(),
                priority: p.priority.clone(),
                status: p.status.clone(),
                ended_on: p.ended_on.clone(),
                merged_into: p.merged_into.clone(),
                weeks: p.weeks.as_deref().map(|w| stored_json(w, Value::is_array)),
                goal_check: p.goal_check.as_deref().map(|c| stored_json(c, Value::is_object)),
                created_at: rfc3339(p.created_at),
                updated_at: rfc3339(p.updated_at),
            })
            .collect(),
        planning_settings: data.planning_settings.as_ref().map(|s| ExportedPlanningSettings {
            settings: stored_json(&s.settings, Value::is_object),
            time_zone: s.time_zone.clone(),
            updated_at: rfc3339(s.updated_at),
        }),
        muscle_half_lives: data
            .muscle_half_lives
            .iter()
            .map(|h| MuscleHalfLife {
                muscle: h.muscle.clone(),
                factor: h.factor,
                raised_on: h.raised_on.clone(),
                updated_at: rfc3339(h.updated_at),
            })
            .collect(),
    }
}

/// A JSON column as stored, when it is the shape it should be (`expected`); kept as text if it somehow isn't, rather
/// than dropped.
fn stored_json(text: &str, expected: fn(&Value) -> bool) -> Value {
    serde_json::from_str::<Value>(text).ok().filter(expected).unwrap_or_else(|| serde_json::json!({ "raw": text }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_name_carries_the_utc_date() {
        assert_eq!(file_name(1_772_432_100_000), "pulse-export-2026-03-02.zip");
    }

    #[test]
    fn only_plain_stored_paths_are_read() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("u1/fit")).unwrap();
        std::fs::write(dir.path().join("u1/fit/a.fit"), b"x").unwrap();
        assert_eq!(raw_file(dir.path(), "u1/fit/a.fit").map(|(_, n)| n).as_deref(), Some("a.fit"));
        assert!(raw_file(dir.path(), "u1/fit/missing.fit").is_none());
        assert!(raw_file(dir.path(), "../u1/fit/a.fit").is_none());
        assert!(raw_file(dir.path(), "/etc/passwd").is_none());
    }
}
