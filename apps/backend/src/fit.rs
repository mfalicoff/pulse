//! FIT parsing: an activity's FIT file, decoded with `fitparser`, turned into what the scores and the workout views
//! read: the sessions (one per sport in a multisport file), the laps, the per-second streams (heart rate, power, speed
//! and pace, GPS, cadence, altitude, temperature, running dynamics, Garmin's performance condition) and the timer
//! pauses.
//!
//! The result is plain data with SI-style units named in each field ([`ParsedFit`]), serialized as JSON for storage
//! (`crate::activity_files`). Bump [`PARSER_VERSION`] whenever the output changes, so stored activities can be parsed
//! again from their raw file.
//!
//! Errors never carry a value from the file: [`FitError`] names what was wrong, nothing more.

use std::collections::HashSet;

use chrono::{DateTime, Local, NaiveDate, TimeZone};
use fitparser::de::{DecodeOption, from_bytes_with_options};
use fitparser::profile::MesgNum;
use fitparser::{FitDataRecord, Value};
use serde::{Deserialize, Serialize};

/// The version of [`ParsedFit`]'s shape and rules. Stored with each parsed file; a change to the output bumps it.
pub const PARSER_VERSION: i64 = 2;

/// Seconds between the Unix epoch and the FIT epoch (1989-12-31T00:00:00Z).
const FIT_EPOCH_S: i64 = 631_065_600;
/// The largest UTC offset a place has, in seconds (UTC+14).
const MAX_UTC_OFFSET_S: i64 = 14 * 3600;
/// The record message's field that holds Garmin's performance condition: undocumented in the FIT profile, so
/// `fitparser` names it by its number.
const PERFORMANCE_CONDITION_FIELD: &str = "unknown_field_90";
/// The largest performance condition Garmin gives either way; anything beyond (127, the invalid signed byte) is no
/// reading.
const PERFORMANCE_CONDITION_MAX: f64 = 20.0;
/// Degrees per FIT semicircle.
const DEGREES_PER_SEMICIRCLE: f64 = 180.0 / 2_147_483_648.0;

/// Why a file couldn't be parsed. No variant carries a value read from the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FitError {
    #[error("the file is not a valid FIT file")]
    Invalid,
    #[error("the FIT file is not an activity")]
    NotActivity,
    #[error("the FIT file has no sessions and no records")]
    Empty,
}

/// One activity's FIT file, parsed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParsedFit {
    /// When the activity started: the first session's start, or the first record's time. Unix milliseconds, UTC.
    pub start_at: i64,
    /// The watch's UTC offset when the activity ended, in seconds, rounded to 15 minutes. `None` when the file doesn't
    /// say (no `activity` message with a local time).
    pub utc_offset_s: Option<i64>,
    /// The local date the activity started on (`YYYY-MM-DD`), when the UTC offset is known.
    pub local_date: Option<String>,
    /// The device's manufacturer as the FIT profile names it (`garmin`), when given.
    pub manufacturer: Option<String>,
    pub sessions: Vec<Session>,
    pub laps: Vec<Lap>,
    pub streams: Streams,
    /// The timer pauses, in seconds from `start_at`. A pause still open at the end of the file has no `end_s`.
    pub pauses: Vec<Pause>,
}

/// One session: the whole activity, or one sport of a multisport activity.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    /// The sport as the FIT profile names it (`running`, `cycling`, `swimming`, …), or its number when the profile
    /// has no name for it.
    pub sport: String,
    pub sub_sport: Option<String>,
    /// Unix milliseconds, UTC.
    pub start_at: i64,
    pub elapsed_s: Option<f64>,
    pub timer_s: Option<f64>,
    pub moving_s: Option<f64>,
    pub distance_m: Option<f64>,
    pub calories_kcal: Option<f64>,
    pub avg_hr_bpm: Option<f64>,
    pub max_hr_bpm: Option<f64>,
    pub min_hr_bpm: Option<f64>,
    pub avg_power_w: Option<f64>,
    pub max_power_w: Option<f64>,
    /// The device's own values, kept for comparison: Pulse computes NP, IF and TSS itself from the streams.
    pub device_normalized_power_w: Option<f64>,
    pub device_intensity_factor: Option<f64>,
    pub device_tss: Option<f64>,
    pub device_threshold_power_w: Option<f64>,
    pub avg_speed_mps: Option<f64>,
    pub max_speed_mps: Option<f64>,
    /// Revolutions per minute on a bike, steps per minute on foot (both legs), strokes per minute in the water.
    pub avg_cadence: Option<f64>,
    pub max_cadence: Option<f64>,
    pub ascent_m: Option<f64>,
    pub descent_m: Option<f64>,
    pub training_effect_aerobic: Option<f64>,
    pub training_effect_anaerobic: Option<f64>,
    pub training_load_peak: Option<f64>,
    pub running_dynamics: RunningDynamics,
    pub pool_length_m: Option<f64>,
    pub first_lap_index: Option<i64>,
    pub num_laps: Option<i64>,
}

/// One lap.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Lap {
    pub sport: Option<String>,
    /// Unix milliseconds, UTC.
    pub start_at: i64,
    pub elapsed_s: Option<f64>,
    pub timer_s: Option<f64>,
    pub distance_m: Option<f64>,
    pub calories_kcal: Option<f64>,
    pub avg_hr_bpm: Option<f64>,
    pub max_hr_bpm: Option<f64>,
    pub avg_power_w: Option<f64>,
    pub max_power_w: Option<f64>,
    pub device_normalized_power_w: Option<f64>,
    pub avg_speed_mps: Option<f64>,
    pub max_speed_mps: Option<f64>,
    /// Same units as [`Session::avg_cadence`].
    pub avg_cadence: Option<f64>,
    pub max_cadence: Option<f64>,
    pub ascent_m: Option<f64>,
    pub descent_m: Option<f64>,
    /// What ended the lap (`manual`, `distance`, `session_end`, …).
    pub trigger: Option<String>,
    /// `active`, `rest`, `warmup`, `cooldown`, … when the watch ran a structured workout.
    pub intensity: Option<String>,
    pub running_dynamics: RunningDynamics,
}

/// The averages of the running dynamics, for a session or a lap. All `None` without a running dynamics sensor or a
/// watch that measures them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RunningDynamics {
    pub vertical_oscillation_mm: Option<f64>,
    pub stance_time_ms: Option<f64>,
    pub stance_time_pct: Option<f64>,
    /// The left foot's share of the ground contact time, in percent.
    pub stance_time_balance_pct: Option<f64>,
    pub step_length_mm: Option<f64>,
    pub vertical_ratio_pct: Option<f64>,
}

/// A timer pause, in seconds from [`ParsedFit::start_at`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pause {
    pub start_s: i64,
    pub end_s: Option<i64>,
}

/// The per-record streams, as columns of the same length as `time_s`. A channel the file never recorded is `None`
/// (left out of the JSON); within a channel, a sample the record didn't carry is `null`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Streams {
    /// Each record's time in seconds from [`ParsedFit::start_at`].
    pub time_s: Vec<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heart_rate_bpm: Option<Vec<Option<f64>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_w: Option<Vec<Option<f64>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_mps: Option<Vec<Option<f64>>>,
    /// Seconds per kilometre, from the speed; `null` when stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pace_s_per_km: Option<Vec<Option<f64>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance_m: Option<Vec<Option<f64>>>,
    /// Same units as [`Session::avg_cadence`], following the sport of the session the record falls in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cadence: Option<Vec<Option<f64>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub altitude_m: Option<Vec<Option<f64>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latitude_deg: Option<Vec<Option<f64>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub longitude_deg: Option<Vec<Option<f64>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature_c: Option<Vec<Option<f64>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertical_oscillation_mm: Option<Vec<Option<f64>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stance_time_ms: Option<Vec<Option<f64>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stance_time_balance_pct: Option<Vec<Option<f64>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_length_mm: Option<Vec<Option<f64>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertical_ratio_pct: Option<Vec<Option<f64>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub respiration_rate_brpm: Option<Vec<Option<f64>>>,
    /// Garmin's performance condition, −20 to +20: how today's effort compares with the watch's estimate of the
    /// user's fitness, recorded from a few minutes in. Garmin writes it as the record message's undocumented field
    /// 90, a signed byte.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub performance_condition: Option<Vec<Option<f64>>>,
}

/// Parses an activity's FIT file.
pub fn parse(bytes: &[u8]) -> Result<ParsedFit, FitError> {
    let options: HashSet<DecodeOption> = [DecodeOption::UseGenericSubFieldName].into_iter().collect();
    let records = from_bytes_with_options(bytes, &options).map_err(|_| FitError::Invalid)?;
    if records.is_empty() {
        return Err(FitError::Invalid);
    }

    let mut file_type = None;
    let mut manufacturer = None;
    let mut sessions = Vec::new();
    let mut laps = Vec::new();
    let mut raw_records = Vec::new();
    let mut timer_events = Vec::new();
    let mut utc_offset_s = None;

    for record in &records {
        let fields = Fields(record);
        match record.kind() {
            MesgNum::FileId => {
                file_type = fields.text("type");
                manufacturer = fields.text("manufacturer");
            }
            MesgNum::Session => sessions.push(session(&fields)),
            MesgNum::Lap => laps.push(lap(&fields)),
            MesgNum::Record => {
                if let Some(at) = fields.instant_s("timestamp") {
                    raw_records.push((at, record));
                }
            }
            MesgNum::Event => {
                if fields.text("event").as_deref() == Some("timer")
                    && let (Some(at), Some(kind)) = (fields.instant_s("timestamp"), fields.text("event_type"))
                {
                    timer_events.push((at, kind));
                }
            }
            MesgNum::Activity => {
                if let (Some(utc), Some(local)) = (fields.instant_s("timestamp"), fields.local_s("local_timestamp")) {
                    utc_offset_s = utc_offset(utc, local);
                }
            }
            _ => {}
        }
    }

    if file_type.as_deref() != Some("activity") {
        return Err(FitError::NotActivity);
    }
    if sessions.is_empty() && raw_records.is_empty() {
        return Err(FitError::Empty);
    }

    let start_s = sessions
        .iter()
        .map(|s| s.start_at / 1000)
        .chain(raw_records.iter().map(|(at, _)| *at))
        .min()
        .expect("a session or a record");
    sessions.sort_by_key(|s| s.start_at);
    laps.sort_by_key(|l| l.start_at);

    let streams = streams(&raw_records, &sessions, start_s);
    let pauses = pauses(timer_events, start_s);
    let local_date = utc_offset_s.and_then(|offset| local_date(start_s, offset));

    Ok(ParsedFit { start_at: start_s * 1000, utc_offset_s, local_date, manufacturer, sessions, laps, streams, pauses })
}

/// Whether cadence in `sport` is counted per leg in the file and shown as steps per minute (both legs).
fn on_foot(sport: &str) -> bool {
    matches!(sport, "running" | "walking" | "hiking" | "transition")
}

/// A cadence from the file in Pulse's unit: steps per minute on foot, the file's own unit otherwise.
fn cadence(sport: Option<&str>, whole: Option<f64>, fraction: Option<f64>) -> Option<f64> {
    let cadence = whole? + fraction.unwrap_or(0.0);
    Some(if sport.is_some_and(on_foot) { cadence * 2.0 } else { cadence })
}

fn session(fields: &Fields<'_>) -> Session {
    let sport = fields.text("sport").unwrap_or_else(|| "generic".to_owned());
    Session {
        sub_sport: fields.text("sub_sport"),
        start_at: fields.instant_s("start_time").or_else(|| fields.instant_s("timestamp")).unwrap_or(0) * 1000,
        elapsed_s: fields.num("total_elapsed_time"),
        timer_s: fields.num("total_timer_time"),
        moving_s: fields.num("total_moving_time"),
        distance_m: fields.num("total_distance"),
        calories_kcal: fields.num("total_calories"),
        avg_hr_bpm: fields.num("avg_heart_rate"),
        max_hr_bpm: fields.num("max_heart_rate"),
        min_hr_bpm: fields.num("min_heart_rate"),
        avg_power_w: fields.num("avg_power"),
        max_power_w: fields.num("max_power"),
        device_normalized_power_w: fields.num("normalized_power"),
        device_intensity_factor: fields.num("intensity_factor"),
        device_tss: fields.num("training_stress_score"),
        device_threshold_power_w: fields.num("threshold_power"),
        avg_speed_mps: fields.num("enhanced_avg_speed").or_else(|| fields.num("avg_speed")),
        max_speed_mps: fields.num("enhanced_max_speed").or_else(|| fields.num("max_speed")),
        avg_cadence: cadence(Some(&sport), fields.num("avg_cadence"), fields.num("avg_fractional_cadence")),
        max_cadence: cadence(Some(&sport), fields.num("max_cadence"), fields.num("max_fractional_cadence")),
        ascent_m: fields.num("total_ascent"),
        descent_m: fields.num("total_descent"),
        training_effect_aerobic: fields.num("total_training_effect"),
        training_effect_anaerobic: fields.num("total_anaerobic_training_effect"),
        training_load_peak: fields.num("training_load_peak"),
        running_dynamics: running_dynamics(fields),
        pool_length_m: fields.num("pool_length"),
        first_lap_index: fields.num("first_lap_index").map(|n| n as i64),
        num_laps: fields.num("num_laps").map(|n| n as i64),
        sport,
    }
}

fn lap(fields: &Fields<'_>) -> Lap {
    let sport = fields.text("sport");
    Lap {
        start_at: fields.instant_s("start_time").or_else(|| fields.instant_s("timestamp")).unwrap_or(0) * 1000,
        elapsed_s: fields.num("total_elapsed_time"),
        timer_s: fields.num("total_timer_time"),
        distance_m: fields.num("total_distance"),
        calories_kcal: fields.num("total_calories"),
        avg_hr_bpm: fields.num("avg_heart_rate"),
        max_hr_bpm: fields.num("max_heart_rate"),
        avg_power_w: fields.num("avg_power"),
        max_power_w: fields.num("max_power"),
        device_normalized_power_w: fields.num("normalized_power"),
        avg_speed_mps: fields.num("enhanced_avg_speed").or_else(|| fields.num("avg_speed")),
        max_speed_mps: fields.num("enhanced_max_speed").or_else(|| fields.num("max_speed")),
        avg_cadence: cadence(sport.as_deref(), fields.num("avg_cadence"), fields.num("avg_fractional_cadence")),
        max_cadence: cadence(sport.as_deref(), fields.num("max_cadence"), fields.num("max_fractional_cadence")),
        ascent_m: fields.num("total_ascent"),
        descent_m: fields.num("total_descent"),
        trigger: fields.text("lap_trigger"),
        intensity: fields.text("intensity"),
        running_dynamics: running_dynamics(fields),
        sport,
    }
}

fn running_dynamics(fields: &Fields<'_>) -> RunningDynamics {
    RunningDynamics {
        vertical_oscillation_mm: fields.num("avg_vertical_oscillation"),
        stance_time_ms: fields.num("avg_stance_time"),
        stance_time_pct: fields.num("avg_stance_time_percent"),
        stance_time_balance_pct: fields.num("avg_stance_time_balance"),
        step_length_mm: fields.num("avg_step_length"),
        vertical_ratio_pct: fields.num("avg_vertical_ratio"),
    }
}

/// The streams of `records` (each with its time in Unix seconds), in time order, relative to `start_s`.
fn streams(records: &[(i64, &FitDataRecord)], sessions: &[Session], start_s: i64) -> Streams {
    let mut records = records.to_vec();
    records.sort_by_key(|(at, _)| *at);

    let mut columns = Columns::default();
    let mut time_s = Vec::with_capacity(records.len());
    for (at, record) in &records {
        let fields = Fields(record);
        time_s.push(at - start_s);
        let sport = sport_at(sessions, *at);

        let speed = fields.num("enhanced_speed").or_else(|| fields.num("speed"));
        columns.heart_rate.push(fields.num("heart_rate"));
        columns.power.push(fields.num("power"));
        columns.speed.push(speed);
        columns.pace.push(speed.filter(|v| *v > 0.0).map(|v| 1000.0 / v));
        columns.distance.push(fields.num("distance"));
        columns.cadence.push(cadence(sport, fields.num("cadence"), fields.num("fractional_cadence")));
        columns.altitude.push(fields.num("enhanced_altitude").or_else(|| fields.num("altitude")));
        columns.latitude.push(fields.num("position_lat").map(|v| v * DEGREES_PER_SEMICIRCLE));
        columns.longitude.push(fields.num("position_long").map(|v| v * DEGREES_PER_SEMICIRCLE));
        columns.temperature.push(fields.num("temperature"));
        columns.vertical_oscillation.push(fields.num("vertical_oscillation"));
        columns.stance_time.push(fields.num("stance_time"));
        columns.stance_time_balance.push(fields.num("stance_time_balance"));
        columns.step_length.push(fields.num("step_length"));
        columns.vertical_ratio.push(fields.num("vertical_ratio"));
        columns
            .respiration_rate
            .push(fields.num("enhanced_respiration_rate").or_else(|| fields.num("respiration_rate")));
        columns.performance_condition.push(
            fields
                .num(PERFORMANCE_CONDITION_FIELD)
                .filter(|v| (-PERFORMANCE_CONDITION_MAX..=PERFORMANCE_CONDITION_MAX).contains(v)),
        );
    }

    Streams {
        time_s,
        heart_rate_bpm: recorded(columns.heart_rate),
        power_w: recorded(columns.power),
        speed_mps: recorded(columns.speed),
        pace_s_per_km: recorded(columns.pace),
        distance_m: recorded(columns.distance),
        cadence: recorded(columns.cadence),
        altitude_m: recorded(columns.altitude),
        latitude_deg: recorded(columns.latitude),
        longitude_deg: recorded(columns.longitude),
        temperature_c: recorded(columns.temperature),
        vertical_oscillation_mm: recorded(columns.vertical_oscillation),
        stance_time_ms: recorded(columns.stance_time),
        stance_time_balance_pct: recorded(columns.stance_time_balance),
        step_length_mm: recorded(columns.step_length),
        vertical_ratio_pct: recorded(columns.vertical_ratio),
        respiration_rate_brpm: recorded(columns.respiration_rate),
        performance_condition: recorded(columns.performance_condition),
    }
}

#[derive(Default)]
struct Columns {
    heart_rate: Vec<Option<f64>>,
    power: Vec<Option<f64>>,
    speed: Vec<Option<f64>>,
    pace: Vec<Option<f64>>,
    distance: Vec<Option<f64>>,
    cadence: Vec<Option<f64>>,
    altitude: Vec<Option<f64>>,
    latitude: Vec<Option<f64>>,
    longitude: Vec<Option<f64>>,
    temperature: Vec<Option<f64>>,
    vertical_oscillation: Vec<Option<f64>>,
    stance_time: Vec<Option<f64>>,
    stance_time_balance: Vec<Option<f64>>,
    step_length: Vec<Option<f64>>,
    vertical_ratio: Vec<Option<f64>>,
    respiration_rate: Vec<Option<f64>>,
    performance_condition: Vec<Option<f64>>,
}

/// A channel, or `None` when no record carried it.
fn recorded(column: Vec<Option<f64>>) -> Option<Vec<Option<f64>>> {
    column.iter().any(Option::is_some).then_some(column)
}

/// The sport of the session `at` (Unix seconds) falls in: the last session that started at or before it, or the first
/// session for a record before every session.
fn sport_at(sessions: &[Session], at: i64) -> Option<&str> {
    sessions.iter().rev().find(|s| s.start_at / 1000 <= at).or(sessions.first()).map(|s| s.sport.as_str())
}

/// The timer pauses from the timer events (each with its time in Unix seconds), relative to `start_s`.
fn pauses(mut events: Vec<(i64, String)>, start_s: i64) -> Vec<Pause> {
    events.sort_by_key(|(at, _)| *at);
    let mut pauses: Vec<Pause> = Vec::new();
    for (at, kind) in events {
        let open = pauses.last().is_some_and(|p| p.end_s.is_none());
        match kind.as_str() {
            "stop" | "stop_all" | "stop_disable" | "stop_disable_all" if !open => {
                pauses.push(Pause { start_s: at - start_s, end_s: None });
            }
            "start" if open => {
                if let Some(pause) = pauses.last_mut() {
                    pause.end_s = Some(at - start_s);
                }
            }
            _ => {}
        }
    }
    // The watch stops the timer when the activity is saved: a pause that never ends isn't one.
    if pauses.last().is_some_and(|p| p.end_s.is_none()) {
        pauses.pop();
    }
    pauses
}

/// The UTC offset from the same instant as UTC seconds and as local seconds (both since the FIT epoch), rounded to
/// 15 minutes. `None` when it is beyond any real offset.
fn utc_offset(utc_s: i64, local_fit_s: i64) -> Option<i64> {
    let raw = local_fit_s - (utc_s - FIT_EPOCH_S);
    let rounded = (raw as f64 / 900.0).round() as i64 * 900;
    (rounded.abs() <= MAX_UTC_OFFSET_S).then_some(rounded)
}

fn local_date(utc_s: i64, offset_s: i64) -> Option<String> {
    DateTime::from_timestamp(utc_s + offset_s, 0).map(|t| t.date_naive().format("%Y-%m-%d").to_string())
}

/// The fields of one decoded message, by name.
pub(crate) struct Fields<'a>(pub(crate) &'a FitDataRecord);

impl Fields<'_> {
    fn value(&self, name: &str) -> Option<&Value> {
        self.0.fields().iter().find(|f| f.name() == name).map(|f| f.value())
    }

    /// A number, scaled by the profile. `None` when missing, invalid or not a number.
    pub(crate) fn num(&self, name: &str) -> Option<f64> {
        let value = match self.value(name)? {
            Value::Byte(v) | Value::UInt8(v) | Value::UInt8z(v) | Value::Enum(v) => f64::from(*v),
            Value::SInt8(v) => f64::from(*v),
            Value::SInt16(v) => f64::from(*v),
            Value::UInt16(v) | Value::UInt16z(v) => f64::from(*v),
            Value::SInt32(v) => f64::from(*v),
            Value::UInt32(v) | Value::UInt32z(v) => f64::from(*v),
            Value::SInt64(v) => *v as f64,
            Value::UInt64(v) | Value::UInt64z(v) => *v as f64,
            Value::Float32(v) => f64::from(*v),
            Value::Float64(v) => *v,
            Value::Timestamp(_) | Value::String(_) | Value::Array(_) | Value::Invalid => return None,
        };
        value.is_finite().then_some(value)
    }

    /// An enum's name, or its number when the profile has no name for it.
    fn text(&self, name: &str) -> Option<String> {
        match self.value(name)? {
            Value::String(s) => Some(s.clone()),
            Value::Timestamp(_) | Value::Array(_) | Value::Invalid => None,
            _ => self.num(name).map(|n| (n as i64).to_string()),
        }
    }

    /// A `date_time` field as Unix seconds.
    pub(crate) fn instant_s(&self, name: &str) -> Option<i64> {
        match self.value(name)? {
            Value::Timestamp(t) => Some(t.timestamp()),
            _ => None,
        }
    }

    /// A `local_date_time` field as the seconds it holds since the FIT epoch in local time. `fitparser` reads it as a
    /// time in the server's time zone; undoing that gives back the raw value, whatever the server's zone.
    fn local_s(&self, name: &str) -> Option<i64> {
        match self.value(name)? {
            Value::Timestamp(t) => Some(t.timestamp() - local_fit_epoch().timestamp()),
            _ => None,
        }
    }
}

/// The FIT epoch read in the server's time zone, as `fitparser` reads `local_date_time` fields.
fn local_fit_epoch() -> DateTime<Local> {
    let epoch = NaiveDate::from_ymd_opt(1989, 12, 31).and_then(|d| d.and_hms_opt(0, 0, 0)).expect("a valid date");
    Local.from_local_datetime(&epoch).earliest().expect("midnight exists")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_round_to_fifteen_minutes() {
        let utc = FIT_EPOCH_S + 1_000_000;
        assert_eq!(utc_offset(utc, 1_000_000 - 5 * 3600 + 2), Some(-5 * 3600));
        assert_eq!(utc_offset(utc, 1_000_000 + 5 * 3600 + 1800), Some(5 * 3600 + 1800));
        assert_eq!(utc_offset(utc, 1_000_000 + 20 * 3600), None);
    }

    #[test]
    fn the_local_date_follows_the_offset() {
        // 2026-03-02T02:00:00Z is still 1 March at UTC-5.
        let utc = 1_772_416_800;
        assert_eq!(local_date(utc, -5 * 3600).as_deref(), Some("2026-03-01"));
        assert_eq!(local_date(utc, 0).as_deref(), Some("2026-03-02"));
    }

    #[test]
    fn cadence_on_foot_counts_both_legs() {
        assert_eq!(cadence(Some("running"), Some(85.0), Some(0.5)), Some(171.0));
        assert_eq!(cadence(Some("cycling"), Some(90.0), None), Some(90.0));
        assert_eq!(cadence(Some("running"), None, Some(0.5)), None);
    }

    #[test]
    fn pauses_pair_stops_with_starts_and_drop_the_final_stop() {
        let events = vec![
            (100, "start".to_owned()),
            (160, "stop_all".to_owned()),
            (190, "start".to_owned()),
            (400, "stop_all".to_owned()),
        ];
        assert_eq!(pauses(events, 100), vec![Pause { start_s: 60, end_s: Some(90) }]);
    }

    #[test]
    fn a_channel_with_no_samples_is_left_out() {
        assert_eq!(recorded(vec![None, None]), None);
        assert_eq!(recorded(vec![None, Some(1.0)]), Some(vec![None, Some(1.0)]));
    }
}
