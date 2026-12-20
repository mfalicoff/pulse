//! Workout metrics ([scoring.md, Workout metrics](../../../docs/pulse/scoring.md#workout-metrics)): what the workout
//! detail screens show about one recording, computed from its parsed FIT file ([`ParsedFit`]) and the zones in force
//! on the day it was recorded.
//!
//! Each metric is there only when the recording and the user's set-up allow it: NP, variability index, IF and TSS
//! (scored as [`crate::load`] scores the activity, so the day's load and the workout agree), efficiency factor, aerobic
//! (pace:HR) and power:HR decoupling, the power curve and the pace curve, time in each zone, splits by distance, the
//! laps and recovery heart rate at 60 and 120 s. What a metric lacks is listed in [`WorkoutMetrics::missing`] and
//! [`WorkoutMetrics::zones_missing`].
//!
//! [`compute`] is a pure function; [`for_activity`] reads the stored FIT file and the zones through their repositories.

use std::collections::BTreeMap;

use serde::Serialize;
use sqlx::AnyPool;

use crate::activity_files::{self, StoreError};
use crate::fit::ParsedFit;
use crate::load::{self, ActivityLoad, FitSummary, Intensity};
use crate::scope::UserScope;
use crate::zones::repo::{self as zones_repo, ZonesError};
use crate::zones::{self, DistanceUnit, NumberedZone, Setup, ThresholdName, Unit, ZoneKind};

/// A gap between records longer than this is a pause, not training (as [`load::normalized_power`] counts it).
pub const MAX_GAP_S: i64 = 10;
/// m/s; slower counts as stopped.
pub const MOVING_SPEED: f64 = 0.5;
/// Decoupling compares the two halves of at least this much training.
pub const DECOUPLING_MIN_S: usize = 20 * 60;
/// The durations of the power curve, in seconds. Only those the recording is long enough for are given.
pub const POWER_CURVE_S: [usize; 14] = [1, 5, 10, 15, 30, 60, 120, 300, 600, 1200, 1800, 3600, 5400, 7200];
/// The distances of the pace curve on foot, in metres: 400 m, 1 km, 1 mile, 5 km, 10 km, half and full marathon.
pub const RUN_PACE_CURVE_M: [f64; 7] = [400.0, 1000.0, 1609.344, 5000.0, 10000.0, 21097.5, 42195.0];
/// The distances of the pace curve in the water, in metres.
pub const SWIM_PACE_CURVE_M: [f64; 5] = [100.0, 200.0, 400.0, 800.0, 1500.0];
/// Recovery heart rate is read this many seconds after the workout ends.
pub const RECOVERY_AFTER_S: [i64; 2] = [60, 120];
/// A recovery reading is the sample nearest its time, at most this many seconds off.
pub const RECOVERY_TOLERANCE_S: i64 = 5;
/// The usual recovery drop needs at least this many earlier workouts of the same sport.
pub const USUAL_RECOVERY_MIN: usize = 3;
/// A last split shorter than this, in metres, is left out.
pub const MIN_LAST_SPLIT_M: f64 = 50.0;

/// Pulse's sport for a recording, from its main session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Sport {
    Run,
    Bike,
    Swim,
    Strength,
    /// Walking or hiking: on foot, so with splits and a pace curve, scored as `other`.
    Walk,
    Other,
}

impl Sport {
    /// The sport of a FIT session (`running`, `cycling`, …) and its sub-sport.
    pub fn from_fit(sport: &str, sub_sport: Option<&str>) -> Sport {
        match sport {
            "running" => Sport::Run,
            "cycling" | "e_biking" => Sport::Bike,
            "swimming" => Sport::Swim,
            "walking" | "hiking" => Sport::Walk,
            "training" if sub_sport == Some("strength_training") => Sport::Strength,
            _ => Sport::Other,
        }
    }

    /// The sport as [`crate::load`] scores it.
    pub const fn load_sport(self) -> &'static str {
        match self {
            Sport::Run => "run",
            Sport::Bike => "bike",
            Sport::Swim => "swim",
            Sport::Strength => "strength",
            Sport::Walk | Sport::Other => "other",
        }
    }

    /// The heart rate zones the sport is counted in.
    pub const fn heart_rate_kind(self) -> ZoneKind {
        match self {
            Sport::Run => ZoneKind::HeartRateRunning,
            Sport::Bike => ZoneKind::HeartRateCycling,
            _ => ZoneKind::HeartRateOther,
        }
    }

    const fn on_foot(self) -> bool {
        matches!(self, Sport::Run | Sport::Walk)
    }
}

/// What a metric needs and the recording or the user's set-up doesn't have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Missing {
    /// No heart rate in the recording: no efficiency factor, decoupling, heart rate zones or recovery heart rate.
    HeartRate,
    /// No power in the recording: no NP, variability index or power curve.
    Power,
    /// No distance or speed in the recording: no splits, pace curve or pace zones.
    Distance,
    /// No FTP in the power zones: no IF or TSS from power.
    FtpW,
    /// No threshold pace in the run pace zones: no IF or TSS from pace.
    ThresholdPaceSPerKm,
    /// No CSS in the swim pace zones: no IF or TSS from pace.
    CssSPer100m,
    /// No lactate threshold heart rate in the sport's heart rate zones: no IF or TSS from heart rate.
    LthrBpm,
    /// No resting heart rate in the sport's heart rate zones: no IF or TSS from heart rate.
    RestingHrBpm,
    /// Under 20 minutes of training: no decoupling.
    TooShortForDecoupling,
    /// No heart rate after the workout ended: no recovery heart rate.
    HeartRateAfterEnd,
}

/// One point of the power curve: the best average power held for `duration_s`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PowerPoint {
    pub duration_s: usize,
    pub watts: f64,
}

/// One point of the pace curve: the fastest `distance_m`, in `time_s` of training.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PacePoint {
    pub distance_m: f64,
    pub time_s: f64,
    pub pace_s_per_km: f64,
}

/// The time spent in one zone.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ZoneTime {
    #[serde(flatten)]
    pub zone: NumberedZone,
    pub seconds: i64,
}

/// The time in each zone of one kind, with the zones in force that day.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TimeInZones {
    pub kind: ZoneKind,
    pub unit: Unit,
    pub method: zones::Method,
    pub zones: Vec<ZoneTime>,
    /// The seconds counted: training with a value in the stream.
    pub total_s: i64,
}

/// What a kind's zones lack to count time in them.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ZonesMissing {
    pub kind: ZoneKind,
    /// The thresholds the set-up lacks (`lthr_bpm`, `ftp_w`, …) or `bounds`; empty when the user never set the kind up.
    #[serde(serialize_with = "missing_names")]
    pub missing: Vec<zones::Missing>,
}

/// One split of `distance_m` (the split length, or less for the last one).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Split {
    /// From 1.
    pub number: usize,
    pub distance_m: f64,
    /// Timer time, pauses left out.
    pub time_s: i64,
    /// Seconds per split length (per km or per mile).
    pub pace_s: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_hr_bpm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_power_w: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_cadence: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ascent_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub descent_m: Option<f64>,
}

/// One lap as the watch recorded it, with its share of FTP.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LapMetrics {
    /// From 1.
    pub number: usize,
    /// Seconds from the start of the recording.
    pub start_s: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timer_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_hr_bpm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_hr_bpm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_power_w: Option<f64>,
    /// Average power as a percentage of FTP, when both are known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ftp_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_speed_mps: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_cadence: Option<f64>,
    /// `active`, `rest`, `warmup`, `cooldown`, … in a structured workout.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intensity: Option<String>,
}

/// Heart rate when the workout ended, and how far it dropped 60 and 120 s later.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct RecoveryHr {
    pub end_bpm: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drop_60_bpm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drop_120_bpm: Option<f64>,
}

/// Everything the workout detail screens read about one recording.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WorkoutMetrics {
    pub sport: Sport,
    /// Timer time: the seconds of training, pauses left out.
    pub duration_s: i64,
    /// Training at walking speed or faster; the timer time without a speed stream.
    pub moving_s: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_hr_bpm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_hr_bpm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_power_w: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normalized_power_w: Option<f64>,
    /// NP over average power.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variability_index: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intensity_factor: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tss: Option<f64>,
    /// How TSS and IF were scored: power, pace or heart rate.
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "method_name")]
    pub tss_method: Option<load::Method>,
    /// NP over average heart rate with power; else metres per minute (grade-adjusted on foot) over average heart rate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub efficiency_factor: Option<f64>,
    /// Pace:HR, the first half's speed per beat against the second's, in percent. Positive when heart rate drifted up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aerobic_decoupling_pct: Option<f64>,
    /// Power:HR, the same with average power.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power_hr_decoupling_pct: Option<f64>,
    pub power_curve: Vec<PowerPoint>,
    pub pace_curve: Vec<PacePoint>,
    pub time_in_zones: Vec<TimeInZones>,
    pub zones_missing: Vec<ZonesMissing>,
    pub splits: Vec<Split>,
    /// The split length in metres: 1 km or 1 mile, from the user's distance unit.
    pub split_m: f64,
    pub laps: Vec<LapMetrics>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recovery_hr: Option<RecoveryHr>,
    pub missing: Vec<Missing>,
}

fn missing_names<S: serde::Serializer>(missing: &[zones::Missing], s: S) -> Result<S::Ok, S::Error> {
    s.collect_seq(missing.iter().map(|m| m.as_str()))
}

/// The API's name for how TSS was scored: `power`, `pace`, `heart_rate` or `effort`.
fn method_name<S: serde::Serializer>(method: &Option<load::Method>, s: S) -> Result<S::Ok, S::Error> {
    match method {
        Some(load::Method::Power) => s.serialize_str("power"),
        Some(load::Method::Pace) => s.serialize_str("pace"),
        Some(load::Method::HeartRate) => s.serialize_str("heart_rate"),
        Some(load::Method::Effort) => s.serialize_str("effort"),
        None => s.serialize_none(),
    }
}

/// One second of training, the streams' values held until the next record.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Second {
    pub(crate) hr: Option<f64>,
    pub(crate) power: Option<f64>,
    pub(crate) speed: Option<f64>,
    pub(crate) distance: Option<f64>,
    pub(crate) altitude: Option<f64>,
    pub(crate) cadence: Option<f64>,
    /// The position as a pair, only when the record has both.
    pub(crate) position: Option<(f64, f64)>,
}

/// The recording turned into its seconds of training, and when the workout ended.
pub(crate) struct Timeline {
    pub(crate) seconds: Vec<Second>,
    /// Seconds from the start of the recording; records at or after it are the recovery.
    pub(crate) end_s: i64,
}

fn column(column: &Option<Vec<Option<f64>>>, i: usize) -> Option<f64> {
    column.as_ref().and_then(|c| c.get(i).copied().flatten()).filter(|v| v.is_finite())
}

/// When the workout ended: where the timer stopped for good (a pause still open at the end of the file), else the end
/// of the last session, else the last record.
fn workout_end_s(fit: &ParsedFit) -> i64 {
    let last_record = fit.streams.time_s.last().map_or(0, |t| t + 1);
    let open_pause = fit.pauses.iter().filter(|p| p.end_s.is_none()).map(|p| p.start_s).min();
    let session_end = fit
        .sessions
        .iter()
        .filter_map(|s| s.elapsed_s.map(|e| (s.start_at - fit.start_at) / 1000 + e.round() as i64))
        .max();
    [Some(last_record), open_pause, session_end].into_iter().flatten().min().unwrap_or(0)
}

fn paused(fit: &ParsedFit, t: i64) -> bool {
    fit.pauses.iter().any(|p| t >= p.start_s && p.end_s.is_none_or(|end| t < end))
}

/// The recording's seconds of training, one per second of timer time: pauses, gaps over [`MAX_GAP_S`] and the
/// recovery after the workout left out, each record's values held until the next record.
pub(crate) fn timeline(fit: &ParsedFit) -> Timeline {
    let s = &fit.streams;
    let end_s = workout_end_s(fit);
    let mut seconds = Vec::new();
    for (i, &t) in s.time_s.iter().enumerate() {
        if t >= end_s {
            break;
        }
        let next = s.time_s.get(i + 1).copied().unwrap_or(t + 1).min(end_s);
        let gap = next - t;
        if gap <= 0 || gap > MAX_GAP_S {
            continue;
        }
        let second = Second {
            hr: column(&s.heart_rate_bpm, i),
            power: column(&s.power_w, i),
            speed: column(&s.speed_mps, i),
            distance: column(&s.distance_m, i),
            altitude: column(&s.altitude_m, i),
            cadence: column(&s.cadence, i),
            position: column(&s.latitude_deg, i).zip(column(&s.longitude_deg, i)),
        };
        for k in t..next {
            if !paused(fit, k) {
                seconds.push(second);
            }
        }
    }
    Timeline { seconds, end_s }
}

fn mean(values: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, n) = values.fold((0.0, 0usize), |(sum, n), v| (sum + v, n + 1));
    (n > 0).then(|| sum / n as f64)
}

pub(crate) fn positive(value: Option<f64>) -> Option<f64> {
    value.filter(|v| v.is_finite() && *v > 0.0)
}

/// Distances held forward over the seconds where a record lacks one: the course as metres from the start.
fn distances_of(seconds: &[Second]) -> Option<Vec<f64>> {
    let mut last = None;
    let course: Vec<f64> = seconds
        .iter()
        .map(|s| {
            if let Some(d) = s.distance {
                last = Some(last.map_or(d, |l: f64| l.max(d)));
            }
            last.unwrap_or(0.0)
        })
        .collect();
    last.filter(|d| *d > 0.0).map(|_| course)
}

/// The best average of `values` over `window` consecutive seconds.
fn best_average(values: &[f64], window: usize) -> Option<f64> {
    if window == 0 || values.len() < window {
        return None;
    }
    let mut sum: f64 = values[..window].iter().sum();
    let mut best = sum;
    for i in window..values.len() {
        sum += values[i] - values[i - window];
        best = best.max(sum);
    }
    Some(best / window as f64)
}

/// The fewest seconds of training that covered `distance` metres of `course`.
fn fastest(course: &[f64], distance: f64) -> Option<usize> {
    let mut best: Option<usize> = None;
    let mut i = 0;
    for j in 0..course.len() {
        while i < j && course[j] - course[i + 1] >= distance {
            i += 1;
        }
        if course[j] - course[i] >= distance {
            let span = j - i;
            best = Some(best.map_or(span, |b| b.min(span)));
        }
    }
    best
}

/// The zone a value falls in. Heart rate and power zones hold whole numbers, `low` to `high` both included, so a value
/// between two (151.5 bpm) counts in the lower one. Pace zones share their boundaries: a pace exactly on one counts in
/// the slower zone.
pub(crate) fn zone_of(zones: &[NumberedZone], unit: Unit, value: f64) -> Option<usize> {
    // Whole beats and watts: a zone ends one above its `high`. Paces are seconds, `low` the faster boundary.
    let width = match unit {
        Unit::Bpm | Unit::W => 1,
        Unit::SPerKm | Unit::SPer100m => 0,
    };
    zones.iter().position(|z| {
        z.low.is_none_or(|low| value >= low as f64) && z.high.is_none_or(|high| value < (high + width) as f64)
    })
}

/// The time in each zone of `kind`, from the value each second has.
fn time_in(
    kind: ZoneKind,
    setup: &Setup,
    seconds: &[Second],
    value: impl Fn(&Second) -> Option<f64>,
) -> Result<TimeInZones, Vec<zones::Missing>> {
    let numbered = zones::compute(kind, setup)?;
    let mut counts = vec![0i64; numbered.len()];
    let mut total = 0;
    for second in seconds {
        if let Some(v) = value(second)
            && let Some(i) = zone_of(&numbered, kind.unit(), v)
        {
            counts[i] += 1;
            total += 1;
        }
    }
    Ok(TimeInZones {
        kind,
        unit: kind.unit(),
        method: setup.method,
        zones: numbered.into_iter().zip(counts).map(|(zone, seconds)| ZoneTime { zone, seconds }).collect(),
        total_s: total,
    })
}

/// The output per beat of a stretch of training: `output` (watts, or metres per second while moving) over heart rate.
fn per_beat(seconds: &[Second], output: impl Fn(&Second) -> Option<f64>) -> Option<f64> {
    let out = mean(seconds.iter().filter_map(&output))?;
    let hr = mean(seconds.iter().filter_map(|s| positive(s.hr)))?;
    (hr > 0.0).then_some(out / hr)
}

/// The decoupling of two halves: how much less output each beat bought in the second half, in percent.
fn decoupling(seconds: &[Second], output: impl Fn(&Second) -> Option<f64> + Copy) -> Option<f64> {
    let (first, second) = seconds.split_at(seconds.len() / 2);
    let (a, b) = (per_beat(first, output)?, per_beat(second, output)?);
    (a > 0.0).then(|| (a - b) / a * 100.0)
}

fn splits(seconds: &[Second], course: &[f64], split_m: f64) -> Vec<Split> {
    let mut splits = Vec::new();
    let mut start = 0;
    let finish = |number: usize, from: usize, to: usize, distance: f64| -> Split {
        let part = &seconds[from..to];
        let (mut ascent, mut descent, mut previous, mut any) = (0.0, 0.0, None::<f64>, false);
        for alt in part.iter().filter_map(|s| s.altitude) {
            if let Some(p) = previous {
                let change = alt - p;
                if change > 0.0 { ascent += change } else { descent -= change }
            }
            previous = Some(alt);
            any = true;
        }
        let time = (to - from) as i64;
        Split {
            number,
            distance_m: distance,
            time_s: time,
            pace_s: time as f64 / (distance / split_m),
            avg_hr_bpm: mean(part.iter().filter_map(|s| positive(s.hr))),
            avg_power_w: mean(part.iter().filter_map(|s| s.power)),
            avg_cadence: mean(part.iter().filter_map(|s| positive(s.cadence))),
            ascent_m: any.then_some(ascent),
            descent_m: any.then_some(descent),
        }
    };
    for (i, &d) in course.iter().enumerate() {
        let next = (splits.len() + 1) as f64 * split_m;
        // The course reaches the split's end at second `i`: the split is the seconds before it.
        if d >= next && i > start {
            let number = splits.len() + 1;
            splits.push(finish(number, start, i, split_m));
            start = i;
        }
    }
    if let Some(&last) = course.last() {
        let rest = last - splits.len() as f64 * split_m;
        if start < course.len() && rest >= MIN_LAST_SPLIT_M {
            let number = splits.len() + 1;
            splits.push(finish(number, start, course.len(), rest));
        }
    }
    splits
}

/// Heart rate at `at` seconds from the start: the sample nearest it, at most [`RECOVERY_TOLERANCE_S`] off.
fn heart_rate_near(fit: &ParsedFit, at: i64) -> Option<f64> {
    let s = &fit.streams;
    s.time_s
        .iter()
        .enumerate()
        .filter(|(_, t)| (**t - at).abs() <= RECOVERY_TOLERANCE_S)
        .filter_map(|(i, t)| positive(column(&s.heart_rate_bpm, i)).map(|hr| ((*t - at).abs(), hr)))
        .min_by_key(|(off, _)| *off)
        .map(|(_, hr)| hr)
}

fn recovery(fit: &ParsedFit, end_s: i64) -> Option<RecoveryHr> {
    let s = &fit.streams;
    // The last heart rate of the workout itself.
    let end_bpm = s
        .time_s
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, t)| **t < end_s && **t >= end_s - MAX_GAP_S)
        .find_map(|(i, _)| positive(column(&s.heart_rate_bpm, i)))?;
    let drop = |after: i64| heart_rate_near(fit, end_s + after).map(|hr| end_bpm - hr);
    let (drop_60_bpm, drop_120_bpm) = (drop(RECOVERY_AFTER_S[0]), drop(RECOVERY_AFTER_S[1]));
    (drop_60_bpm.is_some() || drop_120_bpm.is_some()).then_some(RecoveryHr { end_bpm, drop_60_bpm, drop_120_bpm })
}

/// A recording's sport, from its main session (the one with the longest timer time), as [`compute`] gives it.
pub fn sport_of(fit: &ParsedFit) -> Sport {
    main_sport(fit)
}

/// A recording's recovery heart rate, as [`compute`] gives it, without the rest of the metrics.
pub fn recovery_of(fit: &ParsedFit) -> Option<RecoveryHr> {
    recovery(fit, workout_end_s(fit))
}

/// The usual recovery drop for a sport: the median of the same sport's earlier drops, once there are
/// [`USUAL_RECOVERY_MIN`].
pub fn usual_recovery(drops: &[f64]) -> Option<f64> {
    let mut drops: Vec<f64> = drops.iter().copied().filter(|d| d.is_finite()).collect();
    if drops.len() < USUAL_RECOVERY_MIN {
        return None;
    }
    drops.sort_by(f64::total_cmp);
    let mid = drops.len() / 2;
    Some(if drops.len().is_multiple_of(2) { (drops[mid - 1] + drops[mid]) / 2.0 } else { drops[mid] })
}

fn threshold(setups: &BTreeMap<ZoneKind, Setup>, kind: ZoneKind, name: ThresholdName) -> Option<f64> {
    setups.get(&kind).and_then(|s| s.thresholds.get(name)).map(|t| t.value as f64).filter(|v| *v > 0.0)
}

/// The main session's sport: the session with the longest timer time.
pub(crate) fn main_sport(fit: &ParsedFit) -> Sport {
    fit.sessions
        .iter()
        .max_by(|a, b| a.timer_s.unwrap_or(0.0).total_cmp(&b.timer_s.unwrap_or(0.0)))
        .map_or(Sport::Other, |s| Sport::from_fit(&s.sport, s.sub_sport.as_deref()))
}

/// The FIT summary [`load::activity_stress`] reads, from the parsed file: NP from the power stream, moving time as
/// [`load::read_fit`] counts it, distance and the graded distance.
fn fit_summary(fit: &ParsedFit, end_s: i64) -> FitSummary {
    let s = &fit.streams;
    let mut power = Vec::new();
    let mut course = Vec::new();
    let mut moving = 0.0;
    let mut distance = positive(fit.sessions.iter().filter_map(|s| s.distance_m).reduce(|a, b| a + b));
    let mut previous: Option<(i64, Option<f64>)> = None;
    for (i, &t) in s.time_s.iter().enumerate() {
        if t >= end_s {
            break;
        }
        let speed = column(&s.speed_mps, i);
        if let Some((before, Some(was))) = previous
            && was >= MOVING_SPEED
            && t - before > 0
            && t - before <= MAX_GAP_S
        {
            moving += (t - before) as f64;
        }
        previous = Some((t, speed));
        if let Some(watts) = column(&s.power_w, i) {
            power.push((t as f64, watts));
        }
        if let Some(d) = positive(column(&s.distance_m, i)) {
            distance = Some(distance.unwrap_or(0.0).max(d));
            if let Some(alt) = column(&s.altitude_m, i)
                && course.last().is_none_or(|(last, _)| d >= *last)
            {
                course.push((d, alt));
            }
        }
    }
    FitSummary {
        normalized_power: load::normalized_power(&power),
        moving_s: positive(Some(moving)),
        distance_m: distance,
        graded_distance_m: load::graded_total(&course, distance),
        laps: Vec::new(),
    }
}

/// The metrics of one recording, with `setups` the user's zones in force on its date and `unit` the distance unit its
/// splits are counted in.
pub fn compute(fit: &ParsedFit, setups: &BTreeMap<ZoneKind, Setup>, unit: DistanceUnit) -> WorkoutMetrics {
    let sport = main_sport(fit);
    let Timeline { seconds, end_s } = timeline(fit);
    let mut missing = Vec::new();

    let has_hr = seconds.iter().any(|s| positive(s.hr).is_some());
    let has_power = seconds.iter().any(|s| s.power.is_some());
    let course = distances_of(&seconds);
    if !has_hr {
        missing.push(Missing::HeartRate);
    }
    if !has_power {
        missing.push(Missing::Power);
    }
    if course.is_none() {
        missing.push(Missing::Distance);
    }

    let duration_s = seconds.len() as i64;
    let has_speed = seconds.iter().any(|s| s.speed.is_some());
    let moving_s = if has_speed {
        seconds.iter().filter(|s| s.speed.is_some_and(|v| v >= MOVING_SPEED)).count() as i64
    } else {
        duration_s
    };
    let summary = fit_summary(fit, end_s);
    let distance_m = course.as_ref().and_then(|c| c.last().copied()).or(summary.distance_m);

    let avg_hr_bpm = mean(seconds.iter().filter_map(|s| positive(s.hr)));
    let max_hr_bpm = seconds.iter().filter_map(|s| positive(s.hr)).reduce(f64::max);
    let avg_power_w = has_power.then(|| mean(seconds.iter().filter_map(|s| s.power))).flatten();
    let normalized_power_w = summary.normalized_power;
    let variability_index = match (normalized_power_w, positive(avg_power_w)) {
        (Some(np), Some(avg)) => Some(np / avg),
        _ => None,
    };

    // IF and TSS, scored as the day's load scores the activity, against the zones' thresholds.
    let hr_kind = sport.heart_rate_kind();
    let thresholds = load::Thresholds {
        ftp_w: threshold(setups, ZoneKind::Power, ThresholdName::FtpW),
        run_pace_s_per_km: threshold(setups, ZoneKind::RunPace, ThresholdName::ThresholdPaceSPerKm),
        swim_css_s_per_100m: threshold(setups, ZoneKind::SwimPace, ThresholdName::CssSPer100m),
        threshold_hr: threshold(setups, hr_kind, ThresholdName::LthrBpm),
        resting_hr: threshold(setups, hr_kind, ThresholdName::RestingHrBpm),
    };
    let activity = ActivityLoad {
        sport: sport.load_sport().to_owned(),
        type_key: fit.sessions.first().map(|s| s.sport.clone()).unwrap_or_default(),
        name: None,
        duration_s: duration_s as f64,
        distance_m,
        avg_hr: avg_hr_bpm,
        avg_power: avg_power_w,
    };
    let stress = (duration_s > 0)
        .then(|| load::activity_stress(&activity, &thresholds, Some(&summary), Intensity::Moderate))
        .filter(|s| s.method != load::Method::Effort);
    let (tss, tss_method, intensity_factor) = match stress {
        Some(stress) => {
            let hours_100 = duration_s as f64 / 3600.0 * 100.0;
            let ratio = stress.tss / hours_100;
            let factor =
                if sport == Sport::Swim && stress.method == load::Method::Pace { ratio.cbrt() } else { ratio.sqrt() };
            (Some(stress.tss), Some(stress.method), Some(factor))
        }
        None => {
            if duration_s > 0 && matches!(sport, Sport::Run | Sport::Bike | Sport::Swim) {
                match sport {
                    Sport::Bike if has_power && thresholds.ftp_w.is_none() => missing.push(Missing::FtpW),
                    Sport::Run if course.is_some() && thresholds.run_pace_s_per_km.is_none() => {
                        missing.push(Missing::ThresholdPaceSPerKm)
                    }
                    Sport::Swim if course.is_some() && thresholds.swim_css_s_per_100m.is_none() => {
                        missing.push(Missing::CssSPer100m)
                    }
                    _ => {}
                }
                if has_hr {
                    if thresholds.threshold_hr.is_none() {
                        missing.push(Missing::LthrBpm);
                    }
                    if thresholds.resting_hr.is_none() {
                        missing.push(Missing::RestingHrBpm);
                    }
                }
            }
            (None, None, None)
        }
    };

    // Efficiency factor: NP per beat with power, else metres per minute per beat (grade-adjusted on foot).
    let efficiency_factor = avg_hr_bpm.and_then(|hr| {
        if let Some(np) = normalized_power_w {
            return Some(np / hr);
        }
        let moving = summary.moving_s.or_else(|| positive(Some(moving_s as f64)))?;
        let metres = if sport.on_foot() { summary.graded_distance_m.or(distance_m) } else { distance_m };
        positive(metres).map(|m| m / moving * 60.0 / hr)
    });

    // Decoupling over the two halves of the training.
    let long_enough = seconds.len() >= DECOUPLING_MIN_S;
    let (mut aerobic_decoupling_pct, mut power_hr_decoupling_pct) = (None, None);
    if has_hr && long_enough {
        if has_speed {
            aerobic_decoupling_pct = decoupling(&seconds, |s| s.speed.filter(|v| *v >= MOVING_SPEED));
        }
        if has_power {
            power_hr_decoupling_pct = decoupling(&seconds, |s| s.power);
        }
    } else if has_hr && (has_speed || has_power) {
        missing.push(Missing::TooShortForDecoupling);
    }

    let power_curve = if has_power {
        let watts: Vec<f64> = seconds.iter().map(|s| s.power.unwrap_or(0.0).max(0.0)).collect();
        POWER_CURVE_S
            .iter()
            .filter_map(|&d| best_average(&watts, d).map(|w| PowerPoint { duration_s: d, watts: w }))
            .collect()
    } else {
        Vec::new()
    };

    let pace_distances: &[f64] = match sport {
        Sport::Run | Sport::Walk => &RUN_PACE_CURVE_M,
        Sport::Swim => &SWIM_PACE_CURVE_M,
        _ => &[],
    };
    let pace_curve = course
        .as_ref()
        .map(|c| {
            pace_distances
                .iter()
                .filter_map(|&d| {
                    fastest(c, d).map(|t| PacePoint {
                        distance_m: d,
                        time_s: t as f64,
                        pace_s_per_km: t as f64 / d * 1000.0,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    // Time in zone, with the zones in force that day.
    let mut time_in_zones = Vec::new();
    let mut zones_missing = Vec::new();
    let mut count = |kind: ZoneKind, value: &dyn Fn(&Second) -> Option<f64>| match setups.get(&kind) {
        None => zones_missing.push(ZonesMissing { kind, missing: Vec::new() }),
        Some(setup) => match time_in(kind, setup, &seconds, value) {
            Ok(t) => time_in_zones.push(t),
            Err(m) => zones_missing.push(ZonesMissing { kind, missing: m }),
        },
    };
    if has_hr {
        count(hr_kind, &|s| positive(s.hr));
    }
    if has_power && sport == Sport::Bike {
        count(ZoneKind::Power, &|s| s.power);
    }
    if has_speed {
        let pace = |per: f64| move |s: &Second| s.speed.filter(|v| *v >= MOVING_SPEED).map(|v| per / v);
        match sport {
            Sport::Run => count(ZoneKind::RunPace, &pace(1000.0)),
            Sport::Swim => count(ZoneKind::SwimPace, &pace(100.0)),
            _ => {}
        }
    }

    let split_m = match unit {
        DistanceUnit::Km => 1000.0,
        DistanceUnit::Miles => zones::KM_PER_MILE * 1000.0,
    };
    let splits = match (&course, sport) {
        (Some(c), Sport::Run | Sport::Walk | Sport::Bike | Sport::Other) => splits(&seconds, c, split_m),
        _ => Vec::new(),
    };

    let laps = fit
        .laps
        .iter()
        .enumerate()
        .map(|(i, lap)| LapMetrics {
            number: i + 1,
            start_s: (lap.start_at - fit.start_at) / 1000,
            timer_s: lap.timer_s,
            distance_m: lap.distance_m,
            avg_hr_bpm: lap.avg_hr_bpm,
            max_hr_bpm: lap.max_hr_bpm,
            avg_power_w: lap.avg_power_w,
            ftp_pct: match (positive(lap.avg_power_w), thresholds.ftp_w) {
                (Some(w), Some(ftp)) => Some(w / ftp * 100.0),
                _ => None,
            },
            avg_speed_mps: lap.avg_speed_mps,
            avg_cadence: lap.avg_cadence,
            intensity: lap.intensity.clone(),
        })
        .collect();

    let recovery_hr = if has_hr { recovery(fit, end_s) } else { None };
    if has_hr && recovery_hr.is_none() {
        missing.push(Missing::HeartRateAfterEnd);
    }
    missing.sort();
    missing.dedup();

    WorkoutMetrics {
        sport,
        duration_s,
        moving_s,
        distance_m,
        avg_hr_bpm,
        max_hr_bpm,
        avg_power_w,
        normalized_power_w,
        variability_index,
        intensity_factor,
        tss,
        tss_method,
        efficiency_factor,
        aerobic_decoupling_pct,
        power_hr_decoupling_pct,
        power_curve,
        pace_curve,
        time_in_zones,
        zones_missing,
        splits,
        split_m,
        laps,
        recovery_hr,
        missing,
    }
}

/// Why [`for_activity`] couldn't read what it needs. No variant carries a value.
#[derive(Debug, thiserror::Error)]
pub enum MetricsError {
    #[error("the activity file could not be read: {0}")]
    File(#[from] StoreError),
    #[error("the zones could not be read: {0}")]
    Zones(#[from] ZonesError),
}

/// The local date a recording's zones are taken from: its own, else its UTC date.
pub fn zones_date(fit: &ParsedFit) -> String {
    fit.local_date.clone().unwrap_or_else(|| {
        chrono::DateTime::from_timestamp_millis(fit.start_at)
            .map_or_else(|| "1970-01-01".to_owned(), |d| d.date_naive().format("%Y-%m-%d").to_string())
    })
}

/// The fewest seconds of training that covered each of `distances` metres in the recording (as its pace curve counts
/// them), for the distances it is long enough for.
pub fn fastest_times(fit: &ParsedFit, distances: &[f64]) -> Vec<PacePoint> {
    let Some(course) = distances_of(&timeline(fit).seconds) else { return Vec::new() };
    distances
        .iter()
        .filter_map(|&d| {
            fastest(&course, d).map(|t| PacePoint {
                distance_m: d,
                time_s: t as f64,
                pace_s_per_km: t as f64 / d * 1000.0,
            })
        })
        .collect()
}

/// The metrics of `user`'s activity `activity_id`, from its stored FIT file and the zones in force on its date.
/// `None` when the activity has no stored file.
pub async fn for_activity(
    pool: &AnyPool,
    user: &UserScope,
    activity_id: &str,
    unit: DistanceUnit,
) -> Result<Option<WorkoutMetrics>, MetricsError> {
    let Some(stored) = activity_files::get(pool, user, activity_id).await? else {
        return Ok(None);
    };
    Ok(Some(for_fit(pool, user, &stored.parsed, unit).await?))
}

/// The metrics of a parsed recording of `user`'s, with the zones in force on its date.
pub async fn for_fit(
    pool: &AnyPool,
    user: &UserScope,
    fit: &ParsedFit,
    unit: DistanceUnit,
) -> Result<WorkoutMetrics, ZonesError> {
    Ok(compute(fit, &setups_for(pool, user, fit).await?, unit))
}

/// `user`'s zone set-ups in force on the recording's date ([`zones_date`]), by kind.
pub async fn setups_for(
    pool: &AnyPool,
    user: &UserScope,
    fit: &ParsedFit,
) -> Result<BTreeMap<ZoneKind, Setup>, ZonesError> {
    let date = zones_date(fit);
    Ok(zones_repo::in_effect(pool, user, Some(&date))
        .await?
        .into_iter()
        .map(|(kind, version)| (kind, version.setup))
        .collect())
}
