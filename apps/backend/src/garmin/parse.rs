//! Reading Garmin's JSON, as tri-planner's `garmin.py` (and `load.parse_heart_rate_zones`) reads it. Field names follow
//! Garmin Connect's JSON, with the alternatives tri-planner accepts; a field that is missing, not a number or out of
//! range is `None`. Numbers that are whole (heart rates, seconds, steps) are rounded half to even, as Python's
//! `round` does.

use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDate, NaiveDateTime};
use serde_json::{Map, Value};

/// The sports Pulse tells apart in an activity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sport {
    Swim,
    Bike,
    Run,
    Strength,
    Other,
}

impl Sport {
    pub const fn as_str(self) -> &'static str {
        match self {
            Sport::Swim => "swim",
            Sport::Bike => "bike",
            Sport::Run => "run",
            Sport::Strength => "strength",
            Sport::Other => "other",
        }
    }

    /// Garmin's activity type key as a sport: multisport and everything not listed (hockey, yoga) is `Other`.
    pub fn from_type_key(type_key: &str) -> Sport {
        let key = type_key.to_lowercase();
        if ["multi_sport", "triathlon", "duathlon"].iter().any(|w| key.contains(w)) {
            return Sport::Other;
        }
        let sports: [(Sport, &[&str]); 4] = [
            (Sport::Swim, &["swim"]),
            (Sport::Strength, &["strength"]),
            (Sport::Bike, &["cycling", "biking", "bike", "ride", "spinning"]),
            (Sport::Run, &["run"]),
        ];
        sports.into_iter().find(|(_, words)| words.iter().any(|w| key.contains(w))).map_or(Sport::Other, |(s, _)| s)
    }
}

/// When an activity started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityStart {
    /// The instant, in Unix milliseconds UTC.
    Utc(i64),
    /// Only the watch's local time came, with no zone: the user's time zone places it.
    Local(NaiveDateTime),
}

/// One row of the activity list.
#[derive(Debug, Clone, PartialEq)]
pub struct Activity {
    /// Garmin's activity id: every activity is stored once per id.
    pub garmin_id: i64,
    /// Garmin's activity type key (`running`, `lap_swimming`, `ice_hockey`).
    pub type_key: String,
    pub sport: Sport,
    pub name: Option<String>,
    pub start: ActivityStart,
    /// Minutes the watch's clock was ahead of UTC at the start, when Garmin sent both the local and the UTC start and
    /// they differ by a real offset (−12 h to +14 h, in quarter hours).
    pub utc_offset_min: Option<i32>,
    pub duration_s: f64,
    pub distance_m: Option<f64>,
    pub avg_hr: Option<f64>,
    pub max_hr: Option<f64>,
    pub avg_power: Option<f64>,
    pub max_power: Option<f64>,
    pub calories: Option<f64>,
}

/// One day of Garmin's daily metrics. A metric the watch doesn't record stays `None`.
#[derive(Debug, Clone, PartialEq)]
pub struct DailyMetrics {
    pub date: NaiveDate,
    /// Last night's average HRV, in milliseconds.
    pub hrv_ms: Option<f64>,
    pub sleep_seconds: Option<i64>,
    /// Garmin's sleep score, 0 to 100.
    pub sleep_score: Option<i64>,
    pub sleep_deep_seconds: Option<i64>,
    pub sleep_light_seconds: Option<i64>,
    pub sleep_rem_seconds: Option<i64>,
    pub sleep_awake_seconds: Option<i64>,
    /// When the night's sleep began and ended (Unix milliseconds, UTC): the sleep window, awake time included.
    pub sleep_start_at: Option<i64>,
    pub sleep_end_at: Option<i64>,
    /// Minutes the watch's clock was ahead of UTC that night.
    pub sleep_utc_offset_min: Option<i64>,
    /// Naps on the calendar date, in seconds.
    pub nap_seconds: Option<i64>,
    pub resting_hr: Option<i64>,
    pub body_battery_high: Option<i64>,
    pub body_battery_low: Option<i64>,
    /// The day's average stress, 0 to 100.
    pub stress_avg: Option<i64>,
    pub steps: Option<i64>,
    /// Average SpO2, in percent.
    pub spo2_avg: Option<f64>,
    /// VO2 max for running (or Garmin's generic value), in ml/kg/min.
    pub vo2max_run: Option<f64>,
    /// VO2 max for cycling, in ml/kg/min.
    pub vo2max_bike: Option<f64>,
}

impl DailyMetrics {
    /// A day with nothing known.
    pub fn empty(date: NaiveDate) -> Self {
        DailyMetrics {
            date,
            hrv_ms: None,
            sleep_seconds: None,
            sleep_score: None,
            sleep_deep_seconds: None,
            sleep_light_seconds: None,
            sleep_rem_seconds: None,
            sleep_awake_seconds: None,
            sleep_start_at: None,
            sleep_end_at: None,
            sleep_utc_offset_min: None,
            nap_seconds: None,
            resting_hr: None,
            body_battery_high: None,
            body_battery_low: None,
            stress_avg: None,
            steps: None,
            spo2_avg: None,
            vo2max_run: None,
            vo2max_bike: None,
        }
    }

    /// Takes every metric `other` knows, keeping this day's value where `other` has none.
    pub fn merge(&mut self, other: &DailyMetrics) {
        fn take<T: Copy>(mine: &mut Option<T>, theirs: Option<T>) {
            if theirs.is_some() {
                *mine = theirs;
            }
        }
        take(&mut self.hrv_ms, other.hrv_ms);
        take(&mut self.sleep_seconds, other.sleep_seconds);
        take(&mut self.sleep_score, other.sleep_score);
        take(&mut self.sleep_deep_seconds, other.sleep_deep_seconds);
        take(&mut self.sleep_light_seconds, other.sleep_light_seconds);
        take(&mut self.sleep_rem_seconds, other.sleep_rem_seconds);
        take(&mut self.sleep_awake_seconds, other.sleep_awake_seconds);
        take(&mut self.sleep_start_at, other.sleep_start_at);
        take(&mut self.sleep_end_at, other.sleep_end_at);
        take(&mut self.sleep_utc_offset_min, other.sleep_utc_offset_min);
        take(&mut self.nap_seconds, other.nap_seconds);
        take(&mut self.resting_hr, other.resting_hr);
        take(&mut self.body_battery_high, other.body_battery_high);
        take(&mut self.body_battery_low, other.body_battery_low);
        take(&mut self.stress_avg, other.stress_avg);
        take(&mut self.steps, other.steps);
        take(&mut self.spo2_avg, other.spo2_avg);
        take(&mut self.vo2max_run, other.vo2max_run);
        take(&mut self.vo2max_bike, other.vo2max_bike);
    }
}

/// The sports Garmin keeps heart rate zones for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ZoneSport {
    Default,
    Run,
    Bike,
    Swim,
}

impl ZoneSport {
    pub const fn as_str(self) -> &'static str {
        match self {
            ZoneSport::Default => "default",
            ZoneSport::Run => "run",
            ZoneSport::Bike => "bike",
            ZoneSport::Swim => "swim",
        }
    }
}

/// Garmin's heart rate settings for one sport (or the default), in beats per minute. Each is `None` unless positive.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HeartRateZones {
    pub threshold_hr: Option<f64>,
    pub max_hr: Option<f64>,
    pub resting_hr: Option<f64>,
    /// Where zones 2 to 5 start on the watch (`zone2Floor` to `zone5Floor`).
    pub floors: [Option<f64>; 4],
}

impl HeartRateZones {
    /// The watch's zone floors as Pulse's Garmin boundaries ([`crate::zones::Setup::bounds`]): where zones 2 to 5
    /// start, whole beats, ascending, each in [`crate::zones::BOUND_RANGE`]. `None` unless all four are.
    pub fn bounds(&self) -> Option<Vec<i64>> {
        let (lo, hi) = crate::zones::BOUND_RANGE;
        let bounds: Vec<i64> =
            self.floors.iter().map(|f| f.map(|v| v.round_ties_even() as i64)).collect::<Option<_>>()?;
        let fits = bounds.iter().all(|b| (lo..=hi).contains(b)) && bounds.windows(2).all(|w| w[0] < w[1]);
        fits.then_some(bounds)
    }
}

/// The objects in a list Garmin sent, bare or under the first of `keys` that holds a list.
pub fn rows<'a>(payload: Option<&'a Value>, keys: &[&str]) -> Vec<&'a Map<String, Value>> {
    let list = match payload {
        Some(Value::Array(list)) => Some(list),
        Some(Value::Object(object)) => keys.iter().find_map(|k| object.get(*k).and_then(Value::as_array)),
        _ => None,
    };
    list.map(|list| list.iter().filter_map(Value::as_object).collect()).unwrap_or_default()
}

/// One row of the activity list, or `None` without an id, a start or a duration.
pub fn activity(row: &Map<String, Value>) -> Option<Activity> {
    let garmin_id = match row.get("activityId")? {
        Value::Number(n) => n.as_i64()?,
        Value::String(s) => s.trim().parse().ok()?,
        _ => return None,
    };
    let start = start(row)?;
    let duration_s = num(row, &["duration", "elapsedDuration", "movingDuration"])?;
    let type_key = match row.get("activityType") {
        Some(Value::Object(t)) => t.get("typeKey").and_then(text),
        Some(other) => text(other),
        None => None,
    }
    .unwrap_or_else(|| "other".to_owned());
    Some(Activity {
        garmin_id,
        sport: Sport::from_type_key(&type_key),
        type_key,
        name: row.get("activityName").and_then(Value::as_str).map(str::to_owned),
        start,
        utc_offset_min: offset(row, start),
        duration_s,
        distance_m: num(row, &["distance"]),
        avg_hr: num(row, &["averageHR", "averageHeartRate"]),
        max_hr: num(row, &["maxHR", "maxHeartRate"]),
        avg_power: num(row, &["avgPower", "averagePower"]),
        max_power: num(row, &["maxPower"]),
        calories: num(row, &["calories"]),
    })
}

/// A JSON value as text: a non-empty string, or a number written out.
fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// The start: `startTimeGMT` (UTC unless it names its offset), else `startTimeLocal` (the user's zone unless it names
/// its offset).
fn start(row: &Map<String, Value>) -> Option<ActivityStart> {
    for (field, utc) in [("startTimeGMT", true), ("startTimeLocal", false)] {
        let Some(value) = row.get(field).and_then(Value::as_str).filter(|v| !v.is_empty()) else { continue };
        match parse_time(value) {
            Some(Time::Zoned(ms)) => return Some(ActivityStart::Utc(ms)),
            Some(Time::Naive(t)) if utc => return Some(ActivityStart::Utc(t.and_utc().timestamp_millis())),
            Some(Time::Naive(t)) => return Some(ActivityStart::Local(t)),
            None => continue,
        }
    }
    None
}

/// Minutes the watch's clock was ahead of UTC: its local start (with no zone) against the UTC start. Only when Garmin
/// sent `startTimeGMT` and the difference is a real offset.
fn offset(row: &Map<String, Value>, start: ActivityStart) -> Option<i32> {
    let Some(Time::Naive(local)) = row.get("startTimeLocal").and_then(Value::as_str).and_then(parse_time) else {
        return None;
    };
    row.get("startTimeGMT")?.as_str()?;
    let ActivityStart::Utc(ms) = start else { return None };
    let utc = DateTime::from_timestamp_millis(ms)?.naive_utc();
    let seconds = (local - utc).num_milliseconds() as f64 / 1000.0;
    let minutes = (seconds / 60.0).round_ties_even() as i64;
    ((-12 * 60..=14 * 60).contains(&minutes) && minutes % 15 == 0).then_some(minutes as i32)
}

enum Time {
    /// An instant, in Unix milliseconds.
    Zoned(i64),
    Naive(NaiveDateTime),
}

/// An ISO 8601 date and time, with a space or a `T`, with or without an offset; a bare date is its midnight.
fn parse_time(value: &str) -> Option<Time> {
    let value = value.trim().replacen(' ', "T", 1);
    if let Ok(t) = DateTime::parse_from_rfc3339(&value) {
        return Some(Time::Zoned(t.timestamp_millis()));
    }
    for format in ["%Y-%m-%dT%H:%M:%S%.f%:z", "%Y-%m-%dT%H:%M%:z", "%Y-%m-%dT%H:%M:%S%.f%z"] {
        if let Ok(t) = DateTime::parse_from_str(&value, format) {
            return Some(Time::Zoned(t.timestamp_millis()));
        }
    }
    for format in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M"] {
        if let Ok(t) = NaiveDateTime::parse_from_str(&value, format) {
            return Some(Time::Naive(t));
        }
    }
    NaiveDate::parse_from_str(&value, "%Y-%m-%d").ok().and_then(|d| d.and_hms_opt(0, 0, 0)).map(Time::Naive)
}

/// The row's `calendarDate`, else its `date`: the first 10 characters as a date.
fn day(row: &Map<String, Value>) -> Option<NaiveDate> {
    let value = ["calendarDate", "date"].iter().find_map(|k| row.get(*k).and_then(text))?;
    NaiveDate::parse_from_str(value.get(..10)?, "%Y-%m-%d").ok()
}

/// The first of `names` that holds a finite number (not a boolean).
fn num(row: &Map<String, Value>, names: &[&str]) -> Option<f64> {
    names.iter().find_map(|name| row.get(*name).and_then(Value::as_f64).filter(|v| v.is_finite()))
}

/// [`num`] rounded half to even, as Python's `round`.
fn int(row: &Map<String, Value>, names: &[&str]) -> Option<i64> {
    num(row, names).map(|v| v.round_ties_even() as i64)
}

/// Garmin's stats endpoints nest the day's figures under `values`.
fn values(row: &Map<String, Value>) -> &Map<String, Value> {
    row.get("values").and_then(Value::as_object).unwrap_or(row)
}

/// The day's average stress (0 to 100). Garmin sends −1 or −2 when there wasn't enough data.
fn stress_level(row: &Map<String, Value>) -> Option<i64> {
    int(values(row), &["overallStressLevel", "averageStressLevel"]).filter(|v| *v >= 0)
}

/// `get_daily_hrv_summaries`: last night's average HRV.
pub fn hrv(payload: Option<&Value>) -> Vec<DailyMetrics> {
    rows(payload, &["hrvSummaries"])
        .into_iter()
        .filter_map(|row| {
            let mut m = DailyMetrics::empty(day(row)?);
            m.hrv_ms = num(row, &["lastNightAvg", "lastNight5MinHigh"]);
            Some(m)
        })
        .collect()
}

/// `get_daily_sleep_summaries`: sleep time, score and stages, the sleep window and the day's naps. The window and naps
/// are Pulse's own reading (tri-planner doesn't keep them), for the sleep score's consistency, efficiency and need.
pub fn sleep(payload: Option<&Value>) -> Vec<DailyMetrics> {
    rows(payload, &["dailySleepDTOList", "sleepSummaries", "data"])
        .into_iter()
        .filter_map(|row| {
            let row = row.get("dailySleepDTO").and_then(Value::as_object).unwrap_or(row);
            let mut m = DailyMetrics::empty(day(row)?);
            m.sleep_seconds = int(row, &["sleepTimeSeconds", "sleepDurationInSeconds"]);
            m.sleep_score = sleep_score(row);
            m.sleep_deep_seconds = int(row, &["deepSleepSeconds", "deepSleepDurationInSeconds"]);
            m.sleep_light_seconds = int(row, &["lightSleepSeconds", "lightSleepDurationInSeconds"]);
            m.sleep_rem_seconds = int(row, &["remSleepSeconds", "remSleepInSeconds"]);
            m.sleep_awake_seconds = int(row, &["awakeSleepSeconds", "awakeDurationInSeconds"]);
            if let Some((start, end, offset)) = sleep_window(row) {
                m.sleep_start_at = Some(start);
                m.sleep_end_at = Some(end);
                m.sleep_utc_offset_min = offset;
            }
            m.nap_seconds = int(row, &["napTimeSeconds", "napDurationInSeconds"]).filter(|v| *v >= 0);
            Some(m)
        })
        .collect()
}

/// The sleep window, `(start, end, offset)`: Garmin Connect's `sleepStartTimestampGMT` and `sleepEndTimestampGMT`
/// (Unix milliseconds), with the offset from the `…Local` twin of the start; or the Personal API's
/// `startTimeInSeconds` and `durationInSeconds` with `startTimeOffsetInSeconds`. Only a window that ends after it
/// starts and lasts under a day; an offset only when it is a real one (a multiple of 15 minutes, −12 h to +14 h).
fn sleep_window(row: &Map<String, Value>) -> Option<(i64, i64, Option<i64>)> {
    let real = |seconds: f64| {
        let minutes = (seconds / 60.0).round_ties_even() as i64;
        ((-12 * 60..=14 * 60).contains(&minutes) && minutes % 15 == 0).then_some(minutes)
    };
    let (start, end, offset) = match (num(row, &["sleepStartTimestampGMT"]), num(row, &["sleepEndTimestampGMT"])) {
        (Some(start), Some(end)) => {
            let local = num(row, &["sleepStartTimestampLocal"]);
            (start as i64, end as i64, local.and_then(|l| real((l - start) / 1000.0)))
        }
        _ => {
            let start = num(row, &["startTimeInSeconds"])?;
            let duration = num(row, &["durationInSeconds"])?;
            let offset = num(row, &["startTimeOffsetInSeconds"]).and_then(real);
            ((start * 1000.0) as i64, ((start + duration) * 1000.0) as i64, offset)
        }
    };
    (end > start && end - start < 24 * 3_600_000).then_some((start, end, offset))
}

fn sleep_score(row: &Map<String, Value>) -> Option<i64> {
    let overall = row.get("sleepScores").and_then(Value::as_object).and_then(|s| s.get("overall"));
    overall
        .and_then(Value::as_object)
        .and_then(|o| int(o, &["value"]))
        .or_else(|| int(row, &["sleepScore", "overallScore"]))
}

/// `get_daily_summaries`: resting heart rate, body battery, stress, steps and SpO2.
pub fn daily_summaries(payload: Option<&Value>) -> Vec<DailyMetrics> {
    rows(payload, &["data", "dailySummaries"])
        .into_iter()
        .filter_map(|row| {
            let mut m = DailyMetrics::empty(day(row)?);
            m.resting_hr = int(row, &["restingHeartRate", "restingHeartRateInBeatsPerMinute"]);
            m.body_battery_high = int(row, &["bodyBatteryHighestValue"]);
            m.body_battery_low = int(row, &["bodyBatteryLowestValue"]);
            m.stress_avg = stress_level(row);
            m.steps = int(row, &["totalSteps", "steps"]);
            m.spo2_avg = num(row, &["averageSpo2", "averageSpO2"]);
            Some(m)
        })
        .collect()
}

/// `get_daily_body_battery`: the day's highest and lowest, from the summary fields or else the readings.
pub fn body_battery(payload: Option<&Value>) -> Vec<DailyMetrics> {
    rows(payload, &["bodyBattery", "data"])
        .into_iter()
        .filter_map(|row| {
            let mut m = DailyMetrics::empty(day(row)?);
            let mut high = int(row, &["highest", "bodyBatteryHighestValue"]);
            let mut low = int(row, &["lowest", "bodyBatteryLowestValue"]);
            let readings: Vec<f64> = row
                .get("bodyBatteryValuesArray")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_array().filter(|v| v.len() > 1).and_then(|v| v[1].as_f64()))
                .filter(|v| v.is_finite())
                .collect();
            if !readings.is_empty() {
                let max = readings.iter().copied().fold(f64::MIN, f64::max);
                let min = readings.iter().copied().fold(f64::MAX, f64::min);
                high = high.or(Some(max.round_ties_even() as i64));
                low = low.or(Some(min.round_ties_even() as i64));
            }
            m.body_battery_high = high;
            m.body_battery_low = low;
            Some(m)
        })
        .collect()
}

/// `get_daily_stress`: the day's average stress.
pub fn stress(payload: Option<&Value>) -> Vec<DailyMetrics> {
    rows(payload, &["values", "data", "stress"])
        .into_iter()
        .filter_map(|row| {
            let mut m = DailyMetrics::empty(day(row)?);
            m.stress_avg = stress_level(row);
            Some(m)
        })
        .collect()
}

/// `get_daily_steps`: the day's steps.
pub fn steps(payload: Option<&Value>) -> Vec<DailyMetrics> {
    rows(payload, &["values", "data", "steps"])
        .into_iter()
        .filter_map(|row| {
            let mut m = DailyMetrics::empty(day(row)?);
            m.steps = int(values(row), &["totalSteps", "steps"]);
            Some(m)
        })
        .collect()
}

/// `get_daily_vo2_max`: VO2 max for running (Garmin's generic value, replaced by the running one) and cycling. Each
/// sport's part carries its own date, else the row's.
pub fn vo2_max(payload: Option<&Value>) -> Vec<DailyMetrics> {
    let mut found = Vec::new();
    for row in rows(payload, &["data", "maxMet"]) {
        for (sport, run) in [("generic", true), ("running", true), ("cycling", false)] {
            let Some(part) = row.get(sport).and_then(Value::as_object) else { continue };
            let Some(date) = day(part).or_else(|| day(row)) else { continue };
            let Some(value) = num(part, &["vo2MaxPreciseValue", "vo2MaxValue"]) else { continue };
            let mut m = DailyMetrics::empty(date);
            if run {
                m.vo2max_run = Some(value);
            } else {
                m.vo2max_bike = Some(value);
            }
            found.push(m);
        }
    }
    found
}

/// `get_daily_spo2`: one day's average SpO2.
pub fn spo2(payload: Option<&Value>) -> Option<f64> {
    num(payload?.as_object()?, &["averageSpO2", "averageSpo2", "avgSleepSpO2"])
}

/// `get_heart_rate_zones`: by sport, the sports Pulse uses only, each with at least one positive value. A row without
/// a sport is the default.
pub fn heart_rate_zones(payload: Option<&Value>) -> BTreeMap<ZoneSport, HeartRateZones> {
    let rows: Vec<&Map<String, Value>> = match payload {
        Some(Value::Array(list)) => list.iter().filter_map(Value::as_object).collect(),
        Some(Value::Object(row)) => vec![row],
        _ => Vec::new(),
    };
    let mut zones = BTreeMap::new();
    for row in rows {
        let name = row.get("sport").and_then(text).unwrap_or_else(|| "DEFAULT".to_owned()).to_uppercase();
        let sport = match name.as_str() {
            "DEFAULT" => ZoneSport::Default,
            "RUNNING" => ZoneSport::Run,
            "CYCLING" => ZoneSport::Bike,
            "SWIMMING" => ZoneSport::Swim,
            _ => continue,
        };
        let positive = |name: &str| num(row, &[name]).filter(|v| *v > 0.0);
        let found = HeartRateZones {
            threshold_hr: positive("lactateThresholdHeartRateUsed"),
            max_hr: positive("maxHeartRateUsed"),
            resting_hr: positive("restingHeartRateUsed"),
            floors: ["zone2Floor", "zone3Floor", "zone4Floor", "zone5Floor"].map(positive),
        };
        if found != HeartRateZones::default() {
            zones.insert(sport, found);
        }
    }
    zones
}
