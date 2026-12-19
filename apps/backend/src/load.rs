//! Training load: a training stress score (TSS) per activity, and fitness, fatigue and form per day.
//!
//! Ported from tri-planner's `load.py` (`apps/planner/src/tri_planner/load.py`); it reproduces every case in
//! `contracts/fixtures/load` (`tests/load.rs`). The formulas and their sources are in `docs/training-science.md` and
//! `docs/pulse/scoring.md` ("Training load").
//!
//! TSS puts every session on one scale: 100 is one hour at threshold. Each activity is scored with the best data it
//! has ([`activity_stress`]): power against FTP for a ride, grade-adjusted pace against threshold pace for a run, swim
//! pace against CSS, heart rate against threshold and resting heart rate, then duration times a perceived effort.
//! Strength and other activities are scored from duration times effort. A session logged by hand is scored from its
//! minutes and its effort out of 10 ([`logged_tss`]), a planned one from its minutes and intensity
//! ([`placement_tss`]).
//!
//! Fitness (CTL) is the exponentially weighted average of daily TSS over 42 days, fatigue (ATL) over 7 days, and form
//! (TSB) is fitness minus fatigue ([`load_series`]). The acute:chronic ratio ([`LoadDay::acute_chronic`]) and the
//! weekly ramp ([`ramp`]) come from the same series.
//!
//! Python truthiness is kept where `load.py` relies on it: a zero threshold, distance, speed or power counts as
//! unknown, exactly as it does there.

use std::collections::{BTreeMap, HashSet};

use chrono::{Days, NaiveDate};
use fitparser::de::{DecodeOption, from_bytes_with_options};
use fitparser::profile::MesgNum;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::fit::Fields;

/// Days in fitness's (CTL's) exponentially weighted average.
pub const FITNESS_DAYS: f64 = 42.0;
/// Days in fatigue's (ATL's) exponentially weighted average.
pub const FATIGUE_DAYS: f64 = 7.0;
/// The red line on the form chart: form below it is a sign of too much fatigue.
pub const FORM_FLOOR: f64 = -30.0;
/// The days the ramp measures fitness's rise over.
pub const RAMP_DAYS: usize = 7;

/// A logged session's effort out of 10 when none was given: moderate.
const MODERATE_EFFORT: i64 = 6;
/// A race is held at a lower fraction of threshold the longer it lasts: (up to this many minutes, IF).
const RACE_FACTOR: [(f64, f64); 4] = [(90.0, 0.95), (180.0, 0.88), (360.0, 0.8), (f64::INFINITY, 0.7)];
/// The 30-second rolling average behind normalised power.
const NP_WINDOW_S: usize = 30;
/// A gap between FIT records longer than this is a pause, not riding or running.
const MAX_GAP_S: f64 = 10.0;
/// m/s; slower counts as stopped.
const MOVING_SPEED: f64 = 0.5;
/// Threshold heart rate when only the maximum is known.
const HR_THRESHOLD_OF_MAX: f64 = 0.9;
/// A grade is measured over at least this much distance, to ride out altitude noise.
const GRADE_SEGMENT_M: f64 = 20.0;
/// Grades are held within the range Minetti's cost of running was measured over.
const MAX_GRADE: f64 = 0.45;
/// J/kg/m, running on the flat.
const FLAT_COST: f64 = 3.6;

/// Why a load formula can't be computed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LoadError {
    #[error("the threshold heart rate is not above the resting heart rate")]
    ThresholdNotAboveResting,
}

impl LoadError {
    /// The error's code, as the fixtures name it.
    pub fn code(self) -> &'static str {
        match self {
            LoadError::ThresholdNotAboveResting => "threshold_not_above_resting",
        }
    }
}

/// A perceived effort, or a planned session's intensity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Intensity {
    Easy,
    #[default]
    Moderate,
    Hard,
}

impl Intensity {
    /// The intensity factor (fraction of threshold): TSS per hour is IF² × 100, so easy 42, moderate 64, hard 81.
    pub fn factor(self) -> f64 {
        match self {
            Intensity::Easy => 0.65,
            Intensity::Moderate => 0.8,
            Intensity::Hard => 0.9,
        }
    }
}

// Thresholds

/// What an activity is scored against. Any of them may be unknown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Thresholds {
    pub ftp_w: Option<f64>,
    /// Threshold pace.
    pub run_pace_s_per_km: Option<f64>,
    /// Critical swim speed, as a pace.
    pub swim_css_s_per_100m: Option<f64>,
    pub threshold_hr: Option<f64>,
    pub resting_hr: Option<f64>,
}

/// The athlete's test results from their settings, the thresholds they set themselves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThresholdSettings {
    pub ftp_w: Option<f64>,
    pub run_threshold_s_per_km: Option<f64>,
    pub swim_css_s_per_100m: Option<f64>,
    pub threshold_hr: Option<f64>,
}

/// Garmin's heart rate settings for one sport (or the default), as the sync saves them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HeartRateZones {
    pub threshold_hr: Option<f64>,
    pub max_hr: Option<f64>,
    pub resting_hr: Option<f64>,
    pub zone5_floor: Option<f64>,
}

impl HeartRateZones {
    /// The lactate threshold heart rate, else the floor of zone 5, else 90% of the maximum.
    pub fn threshold(&self) -> Option<f64> {
        known(self.threshold_hr)
            .or(known(self.zone5_floor))
            .or_else(|| known(self.max_hr).map(|max| max * HR_THRESHOLD_OF_MAX))
    }
}

/// Garmin's sports in its heart rate zones answer, and the sport each is kept as.
fn zone_sport(garmin: &str) -> Option<&'static str> {
    match garmin {
        "DEFAULT" => Some("default"),
        "RUNNING" => Some("run"),
        "CYCLING" => Some("bike"),
        "SWIMMING" => Some("swim"),
        _ => None,
    }
}

/// Garmin's `get_heart_rate_zones` answer, by sport (`default`, `run`, `bike`, `swim`). Only positive numbers count;
/// a row with none, an unknown sport or anything but an object is left out.
pub fn parse_heart_rate_zones(payload: &Value) -> BTreeMap<String, HeartRateZones> {
    let rows: &[Value] = match payload {
        Value::Array(rows) => rows,
        Value::Object(_) => std::slice::from_ref(payload),
        _ => &[],
    };
    let mut zones = BTreeMap::new();
    for row in rows {
        let Value::Object(row) = row else { continue };
        let sport = match row.get("sport") {
            // Python's `row.get("sport") or "DEFAULT"`: a missing or empty sport is the default zones.
            None | Some(Value::Null) | Some(Value::Bool(false)) => "DEFAULT".to_owned(),
            Some(Value::String(s)) if s.is_empty() => "DEFAULT".to_owned(),
            Some(Value::Number(n)) if n.as_f64() == Some(0.0) => "DEFAULT".to_owned(),
            Some(Value::String(s)) => s.to_uppercase(),
            Some(_) => continue,
        };
        let Some(sport) = zone_sport(&sport) else { continue };
        let found = HeartRateZones {
            threshold_hr: positive(row.get("lactateThresholdHeartRateUsed")),
            max_hr: positive(row.get("maxHeartRateUsed")),
            resting_hr: positive(row.get("restingHeartRateUsed")),
            zone5_floor: positive(row.get("zone5Floor")),
        };
        if found != HeartRateZones::default() {
            zones.insert(sport.to_owned(), found);
        }
    }
    zones
}

/// Thresholds for a sport: the athlete's from their settings, and heart rate from the threshold heart rate in the
/// settings, else the sport's own Garmin zones, else the default ones. The resting heart rate is the zones' (the
/// sport's, then the default's), else `resting_hr`, the recent one.
pub fn thresholds_for(
    sport: &str,
    zones: &BTreeMap<String, HeartRateZones>,
    resting_hr: Option<f64>,
    settings: Option<&ThresholdSettings>,
) -> Thresholds {
    let default = zones.get("default").copied().unwrap_or_default();
    let z = zones.get(sport).copied().unwrap_or(default);
    Thresholds {
        ftp_w: settings.and_then(|s| s.ftp_w),
        run_pace_s_per_km: settings.and_then(|s| s.run_threshold_s_per_km),
        swim_css_s_per_100m: settings.and_then(|s| s.swim_css_s_per_100m),
        threshold_hr: known(settings.and_then(|s| s.threshold_hr)).or(z.threshold()).or(default.threshold()),
        resting_hr: known(z.resting_hr).or(known(default.resting_hr)).or(resting_hr),
    }
}

// Formulas

/// Training stress: hours × IF² × 100, so an hour at threshold (IF 1) is 100.
pub fn tss(seconds: f64, intensity_factor: f64) -> f64 {
    seconds / 3600.0 * intensity_factor.powi(2) * 100.0
}

/// Coggan's TSS from normalised power: IF = NP / FTP.
pub fn power_tss(seconds: f64, normalized_power: f64, ftp_w: f64) -> f64 {
    tss(seconds, normalized_power / ftp_w)
}

/// Run TSS from pace: IF = speed / threshold speed.
pub fn run_pace_tss(seconds: f64, speed_mps: f64, threshold_pace_s_per_km: f64) -> f64 {
    tss(seconds, speed_mps / (1000.0 / threshold_pace_s_per_km))
}

/// Swim TSS from pace against CSS. Water resistance grows steeply with speed, so IF is cubed: hours × IF³ × 100.
pub fn swim_tss(seconds: f64, speed_mps: f64, css_s_per_100m: f64) -> f64 {
    let intensity_factor = speed_mps / (100.0 / css_s_per_100m);
    seconds / 3600.0 * intensity_factor.powi(3) * 100.0
}

/// TSS from heart rate: IF is the average's share of the heart rate reserve up to threshold, held within 0 and 1.5.
pub fn heart_rate_tss(seconds: f64, avg_hr: f64, threshold_hr: f64, resting_hr: f64) -> Result<f64, LoadError> {
    if threshold_hr <= resting_hr {
        return Err(LoadError::ThresholdNotAboveResting);
    }
    let intensity_factor = ((avg_hr - resting_hr) / (threshold_hr - resting_hr)).clamp(0.0, 1.5);
    Ok(tss(seconds, intensity_factor))
}

/// TSS from duration times a perceived effort.
pub fn effort_tss(seconds: f64, intensity: Intensity) -> f64 {
    tss(seconds, intensity.factor())
}

/// The intensity factor of a logged effort, 1 (very easy) to 10 (all out): 0.5 + 0.05 × effort, so 3, 6 and 8 give
/// the easy, moderate and hard factors.
pub fn effort_factor(effort: i64) -> f64 {
    0.5 + 0.05 * effort as f64
}

/// TSS of a session logged done: its minutes at its effort out of 10, moderate (6) when none was given.
pub fn logged_tss(minutes: f64, effort: Option<i64>) -> f64 {
    let effort = effort.filter(|e| *e != 0).unwrap_or(MODERATE_EFFORT);
    tss(minutes * 60.0, effort_factor(effort))
}

/// TSS of a race: the longer it lasts, the lower the fraction of threshold it is held at.
pub fn race_tss(minutes: f64) -> f64 {
    let factor = RACE_FACTOR.iter().find(|(limit, _)| minutes <= *limit).map_or(0.7, |(_, f)| *f);
    tss(minutes * 60.0, factor)
}

/// Projected TSS for a planned session: duration × IF² × 100.
pub fn placement_tss(minutes: f64, intensity: Intensity) -> f64 {
    effort_tss(minutes * 60.0, intensity)
}

/// Energy cost of running at a grade (rise over distance), in J/kg/m (Minetti et al. 2002).
pub fn running_cost(grade: f64) -> f64 {
    let i = grade.clamp(-MAX_GRADE, MAX_GRADE);
    155.4 * i.powi(5) - 30.4 * i.powi(4) - 43.3 * i.powi(3) + 46.3 * i.powi(2) + 19.5 * i + FLAT_COST
}

/// Flat-ground distance that would cost as much as a course of (distance m, altitude m) points.
///
/// Each stretch of at least 20 m counts its distance times the cost of running at its grade over the cost on the
/// flat; a last stretch too short to measure a grade on counts as flat. `None` without at least two points.
pub fn graded_distance(points: &[(f64, f64)]) -> Option<f64> {
    let (&first, rest) = points.split_first()?;
    if rest.is_empty() {
        return None;
    }
    let mut total = 0.0;
    let (mut start_d, mut start_alt) = first;
    for &(d, alt) in rest {
        let run = d - start_d;
        if run < GRADE_SEGMENT_M {
            continue;
        }
        total += run * running_cost((alt - start_alt) / run) / FLAT_COST;
        (start_d, start_alt) = (d, alt);
    }
    let last = points[points.len() - 1].0 - start_d;
    if last > 0.0 {
        total += last;
    }
    Some(total)
}

/// Normalised power from (seconds since start, watts) samples, recorded every second or less often.
///
/// Each sample holds until the next one (gaps are rounded to whole seconds, and pauses longer than 10 s are left
/// out), then the 30-second rolling average is raised to the 4th power, averaged, and its 4th root taken. `None`
/// under 30 seconds.
pub fn normalized_power(samples: &[(f64, f64)]) -> Option<f64> {
    let mut per_second: Vec<f64> = Vec::new();
    for pair in samples.windows(2) {
        let ((t, watts), (t_next, _)) = (pair[0], pair[1]);
        // Python's round() rounds halves to even.
        let gap = (t_next - t).round_ties_even();
        if gap > 0.0 && gap <= MAX_GAP_S {
            per_second.extend(std::iter::repeat_n(watts.max(0.0), gap as usize));
        }
    }
    if per_second.len() < NP_WINDOW_S {
        return None;
    }
    let mut window: f64 = per_second[..NP_WINDOW_S].iter().sum();
    let mut rolling = vec![window / NP_WINDOW_S as f64];
    for i in NP_WINDOW_S..per_second.len() {
        window += per_second[i] - per_second[i - NP_WINDOW_S];
        rolling.push(window / NP_WINDOW_S as f64);
    }
    let mean = rolling.iter().map(|r| r.powi(4)).sum::<f64>() / rolling.len() as f64;
    Some(mean.powf(0.25))
}

// FIT files

/// What load needs from an activity's FIT file. `None` where the file doesn't have it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FitSummary {
    pub normalized_power: Option<f64>,
    pub moving_s: Option<f64>,
    pub distance_m: Option<f64>,
    /// The flat-ground distance that would cost as much ([`graded_distance`]); `None` without altitude.
    pub graded_distance_m: Option<f64>,
    /// The laps in order, as (timer seconds, metres): a watch following a workout records one per step.
    pub laps: Vec<(f64, f64)>,
}

/// Normalised power, moving time, distance, graded distance and laps from a FIT file; `None` if it can't be read.
///
/// Records are read in the file's order. Normalised power comes from the records' power, else the session's;
/// moving time adds each gap of at most 10 s that starts at 0.5 m/s or faster; distance is the session's total, or
/// the furthest record.
pub fn read_fit(bytes: &[u8]) -> Option<FitSummary> {
    let options: HashSet<DecodeOption> =
        [DecodeOption::SkipHeaderCrcValidation, DecodeOption::SkipDataCrcValidation].into_iter().collect();
    let records = from_bytes_with_options(bytes, &options).ok()?;

    let mut power: Vec<(f64, f64)> = Vec::new();
    let mut laps: Vec<(f64, f64)> = Vec::new();
    let mut course: Vec<(f64, f64)> = Vec::new();
    let mut moving = 0.0;
    let mut distance: Option<f64> = None;
    let mut session_np: Option<f64> = None;
    let mut previous: Option<(f64, Option<f64>)> = None;
    let mut start: Option<i64> = None;

    for record in &records {
        let fields = Fields(record);
        match record.kind() {
            MesgNum::Lap => {
                if let Some(seconds) = fields.num("total_timer_time") {
                    laps.push((seconds, fields.num("total_distance").unwrap_or(0.0)));
                }
            }
            MesgNum::Session => {
                session_np = fields.num("normalized_power").filter(|v| *v > 0.0);
                distance = fields.num("total_distance").filter(|v| *v > 0.0).or(distance);
            }
            MesgNum::Record => {
                let Some(stamp) = fields.instant_s("timestamp") else { continue };
                let start = *start.get_or_insert(stamp);
                let t = (stamp - start) as f64;
                let speed = fields.num("enhanced_speed").or_else(|| fields.num("speed"));
                if let Some((before, Some(was))) = previous
                    && was >= MOVING_SPEED
                    && t - before > 0.0
                    && t - before <= MAX_GAP_S
                {
                    moving += t - before;
                }
                previous = Some((t, speed));
                if let Some(watts) = fields.num("power") {
                    power.push((t, watts));
                }
                if let Some(d) = fields.num("distance").filter(|v| *v > 0.0) {
                    distance = Some(distance.unwrap_or(0.0).max(d));
                    let altitude = fields.num("enhanced_altitude").or_else(|| fields.num("altitude"));
                    if let Some(altitude) = altitude
                        && course.last().is_none_or(|(last, _)| d >= *last)
                    {
                        course.push((d, altitude));
                    }
                }
            }
            _ => {}
        }
    }
    if start.is_none() && session_np.is_none() {
        return None;
    }
    Some(FitSummary {
        normalized_power: known(normalized_power(&power)).or(session_np),
        moving_s: known(Some(moving)),
        distance_m: distance,
        graded_distance_m: graded_total(&course, distance),
        laps,
    })
}

/// The whole activity's graded distance: the course's grade factor applied to its full distance.
pub fn graded_total(course: &[(f64, f64)], distance: Option<f64>) -> Option<f64> {
    let graded = graded_distance(course)?;
    let span = match (course.first(), course.last()) {
        (Some(first), Some(last)) => last.0 - first.0,
        _ => 0.0,
    };
    let distance = known(distance)?;
    (span > 0.0).then(|| distance * graded / span)
}

// Scoring an activity

/// The fields of an activity the scoring reads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActivityLoad {
    /// `swim`, `bike`, `run`, `strength` or `other`.
    pub sport: String,
    /// The activity's own type (Garmin's type key, such as `indoor_climbing`).
    #[serde(default)]
    pub type_key: String,
    #[serde(default)]
    pub name: Option<String>,
    pub duration_s: f64,
    #[serde(default)]
    pub distance_m: Option<f64>,
    #[serde(default)]
    pub avg_hr: Option<f64>,
    #[serde(default)]
    pub avg_power: Option<f64>,
}

/// How an activity's TSS was scored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Method {
    #[serde(rename = "power")]
    Power,
    #[serde(rename = "pace")]
    Pace,
    #[serde(rename = "heart rate")]
    HeartRate,
    #[serde(rename = "effort")]
    Effort,
}

/// One activity's training stress, and how it was scored.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Stress {
    pub tss: f64,
    pub method: Method,
}

/// Scores one activity with the best data it has.
///
/// Rides use power when there is an FTP and power data; runs (grade-adjusted when the FIT file has altitude) and swims
/// use pace when their threshold is known; then heart rate against threshold and resting heart rate. Strength and
/// other activities, and anything left, use duration times `effort`.
pub fn activity_stress(
    activity: &ActivityLoad,
    thresholds: &Thresholds,
    fit: Option<&FitSummary>,
    effort: Intensity,
) -> Stress {
    let seconds = activity.duration_s;
    let by_effort = Stress { tss: effort_tss(seconds, effort), method: Method::Effort };
    if matches!(activity.sport.as_str(), "strength" | "other") {
        return by_effort;
    }
    let th = thresholds;
    let distance = known(fit.and_then(|f| f.distance_m)).or(known(activity.distance_m));
    let moving = known(fit.and_then(|f| f.moving_s)).unwrap_or(seconds);
    let speed = match distance {
        Some(distance) if moving != 0.0 => Some(distance / moving),
        _ => None,
    };
    if activity.sport == "bike"
        && let Some(ftp) = known(th.ftp_w)
        && let Some(watts) = known(fit.and_then(|f| f.normalized_power)).or(known(activity.avg_power))
    {
        return Stress { tss: power_tss(seconds, watts, ftp), method: Method::Power };
    }
    if activity.sport == "run"
        && let (Some(pace), Some(speed)) = (known(th.run_pace_s_per_km), known(speed))
    {
        let speed = known(fit.and_then(|f| f.graded_distance_m)).map_or(speed, |graded| graded / moving);
        return Stress { tss: run_pace_tss(seconds, speed, pace), method: Method::Pace };
    }
    if activity.sport == "swim"
        && let (Some(css), Some(speed)) = (known(th.swim_css_s_per_100m), known(speed))
    {
        return Stress { tss: swim_tss(seconds, speed, css), method: Method::Pace };
    }
    if let (Some(avg), Some(threshold), Some(resting)) =
        (known(activity.avg_hr), known(th.threshold_hr), known(th.resting_hr))
        && let Ok(tss) = heart_rate_tss(seconds, avg, threshold, resting)
    {
        return Stress { tss, method: Method::HeartRate };
    }
    by_effort
}

/// An activity the athlete does outside swim, bike and run, from their settings, with how hard it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OtherActivity {
    pub name: String,
    pub intensity: Intensity,
}

/// The perceived effort of an activity scored without data: an other activity's intensity when a word of its name
/// (longer than two letters) is in the activity's name or type, the first such one; moderate for any other strength
/// or other activity; easy for swim, bike and run (most endurance training is easy).
pub fn activity_effort(activity: &ActivityLoad, activities: &[OtherActivity]) -> Intensity {
    if !matches!(activity.sport.as_str(), "strength" | "other") {
        return Intensity::Easy;
    }
    let text =
        format!("{} {}", activity.name.as_deref().unwrap_or(""), activity.type_key).to_lowercase().replace('_', " ");
    for other in activities {
        let name = other.name.to_lowercase();
        let mut words = name.split_whitespace().filter(|w| w.chars().count() > 2).peekable();
        if words.peek().is_some() && words.any(|w| text.contains(w)) {
            return other.intensity;
        }
    }
    Intensity::Moderate
}

// Fitness, fatigue and form

/// One day of the load series.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LoadDay {
    pub day: NaiveDate,
    pub tss: f64,
    /// CTL: the 42-day exponentially weighted average of daily TSS.
    pub fitness: f64,
    /// ATL: the 7-day exponentially weighted average of daily TSS.
    pub fatigue: f64,
    /// After the day the series was projected from: planned load, not done.
    pub projected: bool,
}

impl LoadDay {
    /// TSB: fitness minus fatigue.
    pub fn form(&self) -> f64 {
        self.fitness - self.fatigue
    }

    /// The acute:chronic ratio, fatigue over fitness; `None` while fitness is zero or below.
    pub fn acute_chronic(&self) -> Option<f64> {
        (self.fitness > 0.0).then(|| self.fatigue / self.fitness)
    }
}

/// Fitness and fatigue for each day from `start` to `end`, both starting from `seed` (zero by default).
///
/// Each day moves fitness 1/42 and fatigue 1/7 of the way towards that day's TSS (a day without one is 0). Days after
/// `projected_after` are marked projected. An `end` before `start` is no days.
pub fn load_series(
    daily_tss: &BTreeMap<NaiveDate, f64>,
    start: NaiveDate,
    end: NaiveDate,
    projected_after: NaiveDate,
    seed: f64,
) -> Vec<LoadDay> {
    let (mut fitness, mut fatigue) = (seed, seed);
    let mut days = Vec::new();
    let mut d = start;
    while d <= end {
        let value = daily_tss.get(&d).copied().unwrap_or(0.0);
        fitness += (value - fitness) / FITNESS_DAYS;
        fatigue += (value - fatigue) / FATIGUE_DAYS;
        days.push(LoadDay { day: d, tss: value, fitness, fatigue, projected: d > projected_after });
        let Some(next) = d.checked_add_days(Days::new(1)) else { break };
        d = next;
    }
    days
}

/// The weekly ramp: how much fitness rose over the last 7 days of `series` (its last day against the day a week
/// before). `None` with under 8 days.
pub fn ramp(series: &[LoadDay]) -> Option<f64> {
    let last = series.last()?;
    let before = series.len().checked_sub(RAMP_DAYS + 1).map(|i| series[i])?;
    Some(last.fitness - before.fitness)
}

/// A known value: Python's truthiness on an optional number, where zero counts as unknown.
fn known(value: Option<f64>) -> Option<f64> {
    value.filter(|v| *v != 0.0)
}

/// A positive, finite JSON number; anything else (text, booleans, zero, negatives) is `None`.
fn positive(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(n) => n.as_f64().filter(|v| v.is_finite() && *v > 0.0),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(s: &str) -> NaiveDate {
        s.parse().expect("a date")
    }

    #[test]
    fn steady_load_reaches_its_level_and_form_settles() {
        let start = day("2026-01-01");
        let daily: BTreeMap<_, _> = (0..1000).map(|i| (start + Days::new(i), 50.0)).collect();
        let series = load_series(&daily, start, start + Days::new(999), start + Days::new(999), 0.0);
        let last = series.last().expect("days");
        assert!((last.fitness - 50.0).abs() < 1e-3);
        assert!(last.form().abs() < 1e-3);
        assert!((last.acute_chronic().expect("fitness") - 1.0).abs() < 1e-3);
        assert!(ramp(&series).expect("a week").abs() < 1e-3);
    }

    #[test]
    fn ramp_needs_a_week_and_measures_seven_days() {
        let start = day("2026-03-02");
        let daily = BTreeMap::from([(start, 100.0)]);
        let series = load_series(&daily, start, start + Days::new(6), start, 0.0);
        assert_eq!(ramp(&series), None);
        let series = load_series(&daily, start, start + Days::new(7), start, 0.0);
        assert_eq!(ramp(&series), Some(series[7].fitness - series[0].fitness));
    }

    #[test]
    fn no_fitness_has_no_acute_chronic_ratio() {
        let start = day("2026-03-02");
        let series = load_series(&BTreeMap::new(), start, start, start, 0.0);
        assert_eq!(series[0].acute_chronic(), None);
    }

    #[test]
    fn a_threshold_of_zero_is_unknown() {
        let activity = ActivityLoad {
            sport: "bike".into(),
            type_key: "cycling".into(),
            name: None,
            duration_s: 3600.0,
            distance_m: None,
            avg_hr: None,
            avg_power: Some(200.0),
        };
        let th = Thresholds { ftp_w: Some(0.0), ..Thresholds::default() };
        let stress = activity_stress(&activity, &th, None, Intensity::Easy);
        assert_eq!(stress.method, Method::Effort);
    }
}
