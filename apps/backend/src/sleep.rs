//! Sleep need and the sleep score, 0–100 ([scoring.md, Sleep](../../../docs/pulse/scoring.md)).
//!
//! **Need** for the night that ends on a date is the user's baseline need (8 h, or learned from the nights after rest
//! days), plus a strain adjustment for the day before, plus a share of the sleep debt of the 7 nights before, minus
//! the naps taken the day before ([`need`]). **The score** blends four parts: duration against that need (50%),
//! consistency of bed and wake times against the nights before (20%), efficiency, asleep over in bed (15%), and the
//! deep + REM share against the user's own 30-night share (15%) ([`score`]). A part without its inputs drops out and
//! the others' weights re-normalise; the result names what is missing. The first 14 days of a user's sleep data are
//! "calibrating": a need, but no score yet.
//!
//! Nights come from Garmin's daily sleep summary, or from the phone's sleep sessions (Health Connect, HealthKit) on a
//! date Garmin has no sleep for ([`History::from_sources`]). A night belongs to the local date it ends on (the
//! morning); a nap to the local date it starts on. Strain per day is the caller's (the strain score's).
//!
//! Pure functions, no tables. Every constant is a setting with a default ([`Settings`]).

use std::collections::BTreeMap;

use chrono::{Days, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::garmin::store::GarminDay;
use crate::health_samples::{SleepStageKind, StoredSample, Values};

const MINUTE_S: f64 = 60.0;
const DAY_MINUTES: f64 = 1440.0;

/// The constants of the need and the score, each a setting with a default (`docs/pulse/scoring.md`, "Sleep").
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub duration_weight: f64,
    pub consistency_weight: f64,
    pub efficiency_weight: f64,
    pub restorative_weight: f64,
    /// The baseline need until one is learned, in minutes.
    pub baseline_minutes: f64,
    /// A learned baseline is held within these, in minutes.
    pub baseline_min_minutes: f64,
    pub baseline_max_minutes: f64,
    /// The baseline is learned from the nights after rest days in this many nights before the night...
    pub learn_nights: u32,
    /// ...once there are at least this many of them.
    pub learn_min_nights: u32,
    /// A day with strain under this is a rest day.
    pub rest_strain: f64,
    /// Strain over this adds `strain_minutes_per_point` minutes of need per point.
    pub strain_from: f64,
    pub strain_minutes_per_point: f64,
    /// Sleep debt is counted over this many nights before the night...
    pub debt_nights: u32,
    /// ...and this share of it is added to the need...
    pub debt_share: f64,
    /// ...up to this many minutes.
    pub debt_max_minutes: f64,
    /// Bed and wake times are compared with the mean of this many nights before...
    pub consistency_nights: u32,
    /// ...once at least this many of them have times.
    pub consistency_min_nights: u32,
    /// Consistency is full marks with bed and wake drifting this many minutes or less on average, none at
    /// `drift_zero_minutes`, linear between.
    pub drift_full_minutes: f64,
    pub drift_zero_minutes: f64,
    /// Efficiency (asleep ÷ in bed) scores nothing at or under `efficiency_zero`, full marks at or over
    /// `efficiency_full`, linear between.
    pub efficiency_zero: f64,
    pub efficiency_full: f64,
    /// The usual deep + REM share is the mean of this many nights before...
    pub restorative_nights: u32,
    /// ...once at least this many of them have stages.
    pub restorative_min_nights: u32,
    /// A phone sleep session shorter than this, starting in the daytime, is a nap, in minutes.
    pub nap_max_minutes: f64,
    /// Daytime, for naps: from this local hour until `nap_until_hour`.
    pub nap_from_hour: u32,
    pub nap_until_hour: u32,
    /// Phone sleep sessions this close together are one night, in minutes.
    pub session_gap_minutes: f64,
    /// Days from the user's first night before there is a score.
    pub calibration_days: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            duration_weight: 0.50,
            consistency_weight: 0.20,
            efficiency_weight: 0.15,
            restorative_weight: 0.15,
            baseline_minutes: 480.0,
            baseline_min_minutes: 420.0,
            baseline_max_minutes: 600.0,
            learn_nights: 60,
            learn_min_nights: 7,
            rest_strain: 7.0,
            strain_from: 10.0,
            strain_minutes_per_point: 5.0,
            debt_nights: 7,
            debt_share: 0.25,
            debt_max_minutes: 90.0,
            consistency_nights: 7,
            consistency_min_nights: 3,
            drift_full_minutes: 30.0,
            drift_zero_minutes: 90.0,
            efficiency_zero: 0.70,
            efficiency_full: 0.90,
            restorative_nights: 30,
            restorative_min_nights: 7,
            nap_max_minutes: 180.0,
            nap_from_hour: 10,
            nap_until_hour: 20,
            session_gap_minutes: 60.0,
            calibration_days: 14,
        }
    }
}

/// One night's sleep, the main sleep of the local date it ends on.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Night {
    /// Time asleep, in seconds.
    pub asleep_s: f64,
    /// Time in bed (the sleep window, awake time included), in seconds, when known.
    pub in_bed_s: Option<f64>,
    /// Deep and REM sleep, in seconds, when the source staged the night.
    pub deep_s: Option<f64>,
    pub rem_s: Option<f64>,
    /// When the night began and ended, Unix milliseconds (UTC), when known.
    pub bed_at: Option<i64>,
    pub wake_at: Option<i64>,
    /// The clock's UTC offset that night, in minutes; UTC when unknown.
    pub utc_offset_min: Option<i64>,
}

impl Night {
    /// Bed and wake as minutes past local midnight.
    pub fn clock(&self) -> Option<(f64, f64)> {
        let offset = self.utc_offset_min.unwrap_or(0) as f64;
        let minute = |ms: i64| (ms as f64 / 60_000.0 + offset).rem_euclid(DAY_MINUTES);
        Some((minute(self.bed_at?), minute(self.wake_at?)))
    }

    /// Deep + REM over time asleep, when the night is staged.
    fn restorative_share(&self) -> Option<f64> {
        let staged = self.deep_s? + self.rem_s?;
        (self.asleep_s > 0.0).then(|| (staged / self.asleep_s).clamp(0.0, 1.0))
    }
}

/// A user's sleep history: nights by the date they end on, naps and strain by the date they happen on.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct History {
    pub nights: BTreeMap<NaiveDate, Night>,
    /// Naps, in seconds.
    pub naps: BTreeMap<NaiveDate, f64>,
    /// The day's strain, 0–21.
    pub strain: BTreeMap<NaiveDate, f64>,
}

fn date(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()
}

fn local_date(ms: i64, offset_min: i64) -> Option<NaiveDate> {
    date(&crate::instant::local_date(ms, offset_min))
}

/// A phone sleep session, read from its stages.
#[derive(Debug, Clone, Copy)]
struct Session {
    start: i64,
    end: i64,
    offset: i64,
    asleep_s: f64,
    deep_s: f64,
    rem_s: f64,
    staged: bool,
}

impl Session {
    fn of(sample: &StoredSample) -> Option<Session> {
        let Values::Sleep(sleep) = &sample.values else { return None };
        let last_stage = sleep.stages.iter().map(|s| s.end_at).max();
        let end = sample.end_at.or(last_stage)?;
        let start = sample.start_at;
        if end <= start {
            return None;
        }
        let mut s = Session {
            start,
            end,
            offset: sample.utc_offset_min,
            asleep_s: 0.0,
            deep_s: 0.0,
            rem_s: 0.0,
            staged: false,
        };
        if sleep.stages.is_empty() {
            s.asleep_s = (end - start) as f64 / 1000.0;
        }
        for stage in &sleep.stages {
            let seconds = (stage.end_at - stage.start_at).max(0) as f64 / 1000.0;
            match stage.stage {
                SleepStageKind::Asleep | SleepStageKind::Unknown => s.asleep_s += seconds,
                SleepStageKind::Light => {
                    s.asleep_s += seconds;
                    s.staged = true;
                }
                SleepStageKind::Deep => {
                    s.asleep_s += seconds;
                    s.deep_s += seconds;
                    s.staged = true;
                }
                SleepStageKind::Rem => {
                    s.asleep_s += seconds;
                    s.rem_s += seconds;
                    s.staged = true;
                }
                SleepStageKind::Awake | SleepStageKind::InBed | SleepStageKind::OutOfBed => {}
            }
        }
        Some(s)
    }

    fn join(&mut self, next: &Session) {
        self.end = self.end.max(next.end);
        self.asleep_s += next.asleep_s;
        self.deep_s += next.deep_s;
        self.rem_s += next.rem_s;
        self.staged |= next.staged;
    }

    fn night(&self) -> Night {
        Night {
            asleep_s: self.asleep_s,
            in_bed_s: Some((self.end - self.start) as f64 / 1000.0),
            deep_s: self.staged.then_some(self.deep_s),
            rem_s: self.staged.then_some(self.rem_s),
            bed_at: Some(self.start),
            wake_at: Some(self.end),
            utc_offset_min: Some(self.offset),
        }
    }

    fn is_nap(&self, s: &Settings) -> bool {
        let start_minute = (self.start as f64 / 60_000.0 + self.offset as f64).rem_euclid(DAY_MINUTES);
        let daytime = (f64::from(s.nap_from_hour) * 60.0..f64::from(s.nap_until_hour) * 60.0).contains(&start_minute);
        daytime && self.asleep_s < s.nap_max_minutes * MINUTE_S
    }
}

impl History {
    /// The history from Garmin's days and the phone's sleep samples (other kinds are ignored), with the strain per
    /// day. A date with Garmin sleep takes its night and naps from Garmin; the phone's count on the other dates.
    pub fn from_sources(
        garmin: &[GarminDay],
        samples: &[StoredSample],
        strain: BTreeMap<NaiveDate, f64>,
        s: &Settings,
    ) -> History {
        let mut h = History { strain, ..History::default() };

        // The phone's sessions: those close together joined into one, then naps told from nights.
        let mut sessions: Vec<Session> = samples.iter().filter_map(Session::of).collect();
        sessions.sort_by_key(|x| (x.start, x.end));
        let mut joined: Vec<Session> = Vec::new();
        for x in sessions {
            match joined.last_mut() {
                Some(last) if (x.start - last.end) as f64 <= s.session_gap_minutes * 60_000.0 => last.join(&x),
                _ => joined.push(x),
            }
        }
        for x in &joined {
            if x.is_nap(s) {
                if let Some(d) = local_date(x.start, x.offset) {
                    *h.naps.entry(d).or_insert(0.0) += x.asleep_s;
                }
                continue;
            }
            let Some(d) = local_date(x.end, x.offset) else { continue };
            let longer = h.nights.get(&d).is_none_or(|n| x.asleep_s > n.asleep_s);
            if longer {
                h.nights.insert(d, x.night());
            }
        }

        for g in garmin {
            let (Some(d), Some(asleep)) = (date(&g.local_date), g.sleep_seconds) else { continue };
            let window = match (g.sleep_start_at, g.sleep_end_at) {
                (Some(a), Some(b)) if b > a => Some((a, b)),
                _ => None,
            };
            let in_bed = window
                .map(|(a, b)| (b - a) as f64 / 1000.0)
                .or_else(|| g.sleep_awake_seconds.map(|w| (asleep + w) as f64));
            let staged = g.sleep_deep_seconds.is_some() && g.sleep_rem_seconds.is_some();
            h.nights.insert(
                d,
                Night {
                    asleep_s: asleep as f64,
                    in_bed_s: in_bed,
                    deep_s: staged.then(|| g.sleep_deep_seconds.unwrap_or(0) as f64),
                    rem_s: staged.then(|| g.sleep_rem_seconds.unwrap_or(0) as f64),
                    bed_at: window.map(|w| w.0),
                    wake_at: window.map(|w| w.1),
                    utc_offset_min: g.sleep_utc_offset_min,
                },
            );
            h.naps.insert(d, g.nap_seconds.unwrap_or(0) as f64);
        }
        h
    }

    fn nap_s(&self, day: NaiveDate) -> f64 {
        self.naps.get(&day).copied().unwrap_or(0.0)
    }

    /// The nights in the `count` dates before `night` (the night itself left out), oldest first.
    fn before(&self, night: NaiveDate, count: u32) -> impl Iterator<Item = (NaiveDate, &Night)> {
        let from = night.checked_sub_days(Days::new(u64::from(count))).unwrap_or(NaiveDate::MIN);
        self.nights.range(from..night).map(|(d, n)| (*d, n))
    }
}

fn previous(day: NaiveDate) -> NaiveDate {
    day.pred_opt().unwrap_or(day)
}

/// The night's sleep need, and what it is made of. Every figure is in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Need {
    pub total_s: f64,
    /// The baseline: learned from the nights after rest days, or the default.
    pub baseline_s: f64,
    pub baseline_learned: bool,
    /// Added for the day before's strain.
    pub strain_s: f64,
    /// The debt of the nights before against the baseline, and the share of it added.
    pub debt_s: f64,
    pub repayment_s: f64,
    /// Naps the day before, taken off.
    pub naps_s: f64,
}

/// The baseline need for the night ending on `night`: the median sleep (night and the day before's naps) of the
/// nights after a rest day among the `learn_nights` before, once there are `learn_min_nights`, held within the
/// bounds; the default until then. Also whether it was learned.
pub fn baseline(night: NaiveDate, h: &History, s: &Settings) -> (f64, bool) {
    let rested: Vec<f64> = h
        .before(night, s.learn_nights)
        .filter(|(d, _)| h.strain.get(&previous(*d)).is_some_and(|v| *v < s.rest_strain))
        .map(|(d, n)| n.asleep_s + h.nap_s(previous(d)))
        .collect();
    if rested.len() < s.learn_min_nights as usize {
        return (s.baseline_minutes * MINUTE_S, false);
    }
    let learned = crate::readiness::median(&rested);
    (learned.clamp(s.baseline_min_minutes * MINUTE_S, s.baseline_max_minutes * MINUTE_S), true)
}

/// The sleep need for the night ending on `night` ("tonight's need" is the one ending tomorrow).
pub fn need(night: NaiveDate, h: &History, s: &Settings) -> Need {
    let (baseline_s, baseline_learned) = baseline(night, h, s);
    let day_before = previous(night);
    let strain = h.strain.get(&day_before).copied().unwrap_or(0.0);
    let strain_s = (strain - s.strain_from).max(0.0) * s.strain_minutes_per_point * MINUTE_S;
    let debt_s: f64 =
        h.before(night, s.debt_nights).map(|(d, n)| (baseline_s - n.asleep_s - h.nap_s(previous(d))).max(0.0)).sum();
    let repayment_s = (debt_s * s.debt_share).min(s.debt_max_minutes * MINUTE_S);
    let naps_s = h.nap_s(day_before);
    let total_s = (baseline_s + strain_s + repayment_s - naps_s).max(0.0);
    Need { total_s, baseline_s, baseline_learned, strain_s, debt_s, repayment_s, naps_s }
}

/// A part of the score.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Duration,
    Consistency,
    Efficiency,
    Restorative,
}

/// Why a part didn't count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Missing {
    /// The night has no bed and wake times, no time in bed, or no stages.
    NoData,
    /// Too few nights before with times (consistency) or stages (restorative) to compare with.
    BuildingBaseline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// There is a score.
    Scored,
    /// Within the first `calibration_days` of the user's sleep data.
    Calibrating,
    /// No sleep recorded for the night.
    NoSleep,
}

/// One part's score, 0–100, and its weight after re-weighting (the weights that count add up to 1).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Component {
    pub part: Part,
    pub score: f64,
    pub weight: f64,
}

/// One night's sleep score.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SleepScore {
    pub status: Status,
    /// 0–100, when `status` is `Scored`.
    pub score: Option<u8>,
    /// The night's need, whatever the status.
    pub need: Need,
    pub night: Option<Night>,
    pub components: Vec<Component>,
    /// The parts that didn't count, and why.
    pub missing: Vec<(Part, Missing)>,
}

/// Duration: time asleep against the need, in proportion, full marks at or over it.
pub fn duration_part(asleep_s: f64, need_s: f64) -> f64 {
    if need_s <= 0.0 {
        return 100.0;
    }
    100.0 * (asleep_s / need_s).clamp(0.0, 1.0)
}

/// The circular mean of clock minutes, so 23:50 and 00:10 average to midnight.
pub fn clock_mean(minutes: &[f64]) -> f64 {
    let angle = |m: f64| m / DAY_MINUTES * std::f64::consts::TAU;
    let (sin, cos) = minutes.iter().fold((0.0, 0.0), |(s, c), m| (s + angle(*m).sin(), c + angle(*m).cos()));
    (sin.atan2(cos) / std::f64::consts::TAU * DAY_MINUTES).rem_euclid(DAY_MINUTES)
}

/// Minutes between two clock times, the short way round.
pub fn clock_distance(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(DAY_MINUTES);
    d.min(DAY_MINUTES - d)
}

/// Consistency: the mean drift of bed and wake times from their usual (the circular mean of the nights before), full
/// marks at `drift_full_minutes` or less, none at `drift_zero_minutes`, linear between.
pub fn consistency_part(drift_minutes: f64, s: &Settings) -> f64 {
    let fall = s.drift_zero_minutes - s.drift_full_minutes;
    if fall <= 0.0 {
        return if drift_minutes <= s.drift_full_minutes { 100.0 } else { 0.0 };
    }
    100.0 * ((s.drift_zero_minutes - drift_minutes) / fall).clamp(0.0, 1.0)
}

/// Efficiency: asleep ÷ in bed, none at `efficiency_zero`, full marks at `efficiency_full`, linear between.
pub fn efficiency_part(asleep_s: f64, in_bed_s: f64, s: &Settings) -> f64 {
    if in_bed_s <= 0.0 {
        return 0.0;
    }
    let efficiency = (asleep_s / in_bed_s).min(1.0);
    let rise = s.efficiency_full - s.efficiency_zero;
    if rise <= 0.0 {
        return if efficiency >= s.efficiency_full { 100.0 } else { 0.0 };
    }
    100.0 * ((efficiency - s.efficiency_zero) / rise).clamp(0.0, 1.0)
}

/// Restorative: the night's deep + REM share against the usual share, in proportion, full marks at or over it.
pub fn restorative_part(share: f64, usual: f64) -> f64 {
    if usual <= 0.0 {
        return 100.0;
    }
    100.0 * (share / usual).clamp(0.0, 1.0)
}

/// The sleep score of the night ending on `night`.
pub fn score(night: NaiveDate, h: &History, s: &Settings) -> SleepScore {
    let need = need(night, h, s);
    let tonight = h.nights.get(&night).copied().filter(|n| n.asleep_s > 0.0);
    let mut out =
        SleepScore { status: Status::NoSleep, score: None, need, night: tonight, components: vec![], missing: vec![] };
    let Some(n) = tonight else { return out };

    let mut parts: Vec<(Part, f64, f64)> =
        vec![(Part::Duration, duration_part(n.asleep_s, need.total_s), s.duration_weight)];
    let mut part = |p: Part, weight: f64, value: Result<f64, Missing>| match value {
        Ok(v) => parts.push((p, v, weight)),
        Err(why) => out.missing.push((p, why)),
    };

    let clocks: Vec<(f64, f64)> = h.before(night, s.consistency_nights).filter_map(|(_, n)| n.clock()).collect();
    part(
        Part::Consistency,
        s.consistency_weight,
        match n.clock() {
            None => Err(Missing::NoData),
            Some(_) if clocks.len() < s.consistency_min_nights as usize => Err(Missing::BuildingBaseline),
            Some((bed, wake)) => {
                let usual_bed = clock_mean(&clocks.iter().map(|c| c.0).collect::<Vec<_>>());
                let usual_wake = clock_mean(&clocks.iter().map(|c| c.1).collect::<Vec<_>>());
                let drift = (clock_distance(bed, usual_bed) + clock_distance(wake, usual_wake)) / 2.0;
                Ok(consistency_part(drift, s))
            }
        },
    );

    part(
        Part::Efficiency,
        s.efficiency_weight,
        match n.in_bed_s {
            Some(in_bed) if in_bed > 0.0 => Ok(efficiency_part(n.asleep_s, in_bed, s)),
            _ => Err(Missing::NoData),
        },
    );

    let shares: Vec<f64> = h.before(night, s.restorative_nights).filter_map(|(_, n)| n.restorative_share()).collect();
    part(
        Part::Restorative,
        s.restorative_weight,
        match n.restorative_share() {
            None => Err(Missing::NoData),
            Some(_) if shares.len() < s.restorative_min_nights as usize => Err(Missing::BuildingBaseline),
            Some(share) => Ok(restorative_part(share, crate::readiness::fmean(&shares))),
        },
    );

    let total: f64 = parts.iter().map(|(_, _, w)| w).sum();
    out.components = parts
        .into_iter()
        .map(|(part, score, weight)| Component { part, score, weight: if total > 0.0 { weight / total } else { 0.0 } })
        .collect();

    let first = h.nights.iter().find(|(_, n)| n.asleep_s > 0.0).map(|(d, _)| *d).unwrap_or(night);
    if (night - first).num_days() < i64::from(s.calibration_days) {
        out.status = Status::Calibrating;
        return out;
    }
    let weighted: f64 = out.components.iter().map(|c| c.score * c.weight).sum();
    out.status = Status::Scored;
    out.score = Some(weighted.round_ties_even().clamp(0.0, 100.0) as u8);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_mean_wraps_round_midnight() {
        assert!(
            (clock_mean(&[1430.0, 10.0]) - 0.0).abs() < 1e-9 || (clock_mean(&[1430.0, 10.0]) - 1440.0).abs() < 1e-9
        );
        assert!((clock_mean(&[1380.0, 1400.0]) - 1390.0).abs() < 1e-9);
        assert_eq!(clock_distance(1430.0, 10.0), 20.0);
        assert_eq!(clock_distance(600.0, 540.0), 60.0);
    }

    #[test]
    fn parts_fall_linearly() {
        let s = Settings::default();
        assert_eq!(duration_part(6.0 * 3600.0, 8.0 * 3600.0), 75.0);
        assert_eq!(duration_part(9.0 * 3600.0, 8.0 * 3600.0), 100.0);
        assert_eq!(consistency_part(20.0, &s), 100.0);
        assert!((consistency_part(60.0, &s) - 50.0).abs() < 1e-9);
        assert_eq!(consistency_part(120.0, &s), 0.0);
        assert!((efficiency_part(0.8, 1.0, &s) - 50.0).abs() < 1e-9);
        assert_eq!(efficiency_part(0.95, 1.0, &s), 100.0);
        assert_eq!(efficiency_part(0.6, 1.0, &s), 0.0);
        assert!((restorative_part(0.3, 0.4) - 75.0).abs() < 1e-9);
        assert_eq!(restorative_part(0.5, 0.4), 100.0);
    }
}
