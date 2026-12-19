//! Daily readiness: green, yellow or red from last night's HRV, sleep and resting heart rate and this morning's body
//! battery, each against the user's own baseline, with the reason in words.
//!
//! Ported from tri-planner's `readiness.py` (`apps/planner/src/tri_planner/readiness.py`); it reproduces every case in
//! `contracts/fixtures/readiness` (`tests/readiness.rs`). The rules and their evidence are in
//! `docs/training-science.md` ("Readiness"); Recovery 0–100 is built on this verdict (`src/recovery.rs`,
//! `docs/pulse/scoring.md`, "Recovery").
//!
//! A signal is either normal or clearly off: two signals clearly off make the day red, one yellow, none green. Missing
//! data never counts as off, and a day with nothing to judge has no readiness at all. [`assess`] is a pure function of
//! the health history. [`normal_range`], [`seven_day_baseline`] and [`usual_sleep`] are the baselines themselves, so
//! every screen that shows one agrees with the verdict.
//!
//! The numbers follow Python's: means are exactly rounded sums ([`fmean`], `statistics.fmean`), the standard deviation
//! is the sample one (n − 1), and text rounds a tie to the even integer (`round`).

use std::collections::BTreeMap;

use chrono::{Days, NaiveDate};
use serde::{Deserialize, Serialize, Serializer};

/// The HRV baseline shown beside last night's value: the mean of the last 7 nights, last night included.
pub const HRV_BASELINE_NIGHTS: u64 = 7;
/// Nights the 7-night HRV baseline needs.
pub const HRV_BASELINE_MIN: usize = 3;

/// When a readiness signal counts as clearly off (tri-planner's `ReadinessThresholds`; the ranges are its own).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Thresholds {
    /// Nights of history the baselines look back over (14 to 90).
    pub baseline_days: u32,
    /// How many of those nights each baseline needs (3 to 60).
    pub min_nights: u32,
    /// HRV is low below its normal range: the baseline mean minus this many standard deviations (0.25 to 3).
    pub hrv_sd: f64,
    /// Sleep is short this many minutes under the usual night, the median (15 to 240).
    pub sleep_short_minutes: u32,
    /// Resting heart rate is up this many beats a minute over its baseline (2 to 30).
    pub resting_hr_up_bpm: u32,
    /// Body battery is low under this in the morning (5 to 90).
    pub body_battery_low: u32,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            baseline_days: 28,
            min_nights: 14,
            hrv_sd: 1.0,
            sleep_short_minutes: 60,
            resting_hr_up_bpm: 5,
            body_battery_low: 25,
        }
    }
}

/// One day of recovery data from one source (Garmin, the phone's health store). Fields a source didn't send are
/// `None`.
#[derive(Debug, Clone, PartialEq)]
pub struct HealthDay {
    pub source: String,
    pub day: NaiveDate,
    /// Last night's average HRV (rMSSD), ms.
    pub hrv_ms: Option<f64>,
    pub sleep_seconds: Option<f64>,
    /// bpm.
    pub resting_hr: Option<f64>,
    /// The day's highest body battery, which is the morning's.
    pub body_battery_high: Option<f64>,
    /// Garmin's average stress for the day, 0–100. Readiness doesn't read it; Recovery does.
    pub stress_avg: Option<f64>,
}

impl HealthDay {
    /// A day from `source` with no field set.
    pub fn new(source: impl Into<String>, day: NaiveDate) -> Self {
        Self {
            source: source.into(),
            day,
            hrv_ms: None,
            sleep_seconds: None,
            resting_hr: None,
            body_battery_high: None,
            stress_avg: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Green,
    Yellow,
    Red,
}

impl Level {
    /// The Today card's title.
    pub fn title(self) -> &'static str {
        match self {
            Self::Green => "Green: ready to train",
            Self::Yellow => "Yellow: take it a little easier",
            Self::Red => "Red: recover today",
        }
    }
}

/// The signals, in the order they are stored and listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalName {
    Hrv,
    Sleep,
    RestingHr,
    BodyBattery,
}

impl SignalName {
    pub fn label(self) -> &'static str {
        match self {
            Self::Hrv => "HRV",
            Self::Sleep => "Sleep",
            Self::RestingHr => "Resting heart rate",
            Self::BodyBattery => "Body battery",
        }
    }

    /// Why the signal is off, as the start of a sentence.
    fn off_phrase(self) -> &'static str {
        match self {
            Self::Hrv => "HRV is below its normal range",
            Self::Sleep => "Sleep was short",
            Self::RestingHr => "Resting heart rate is up",
            Self::BodyBattery => "Body battery is low",
        }
    }

    /// The order the reason names normal signals in: "Sleep, HRV and resting heart rate are all normal."
    fn normal_rank(self) -> usize {
        match self {
            Self::Sleep => 0,
            Self::Hrv => 1,
            Self::RestingHr => 2,
            Self::BodyBattery => 3,
        }
    }
}

/// One signal for one day.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Signal {
    pub name: SignalName,
    /// Last night's value (HRV in ms, sleep in seconds, resting heart rate in bpm) or this morning's body battery;
    /// `None` when no source sent it.
    pub value: Option<f64>,
    /// What the value is shown against: HRV's 7-night mean, the usual night's sleep, the resting heart rate
    /// baseline; `None` for body battery, or while there isn't enough history.
    pub baseline: Option<f64>,
    /// HRV's normal range.
    pub low: Option<f64>,
    pub high: Option<f64>,
    /// Whether the value could be compared at all.
    pub judged: bool,
    /// Whether it is clearly off.
    pub off: bool,
}

impl Signal {
    fn shown(name: SignalName, value: Option<f64>) -> Self {
        Self { name, value, baseline: None, low: None, high: None, judged: false, off: false }
    }

    pub fn label(&self) -> &'static str {
        self.name.label()
    }

    /// The value against its baseline, as the Today card lists it: "61 ms · normal 55–72".
    pub fn text(&self) -> String {
        let Some(value) = self.value else {
            return "No data".to_owned();
        };
        let (head, tail) = match self.name {
            SignalName::Hrv => (
                format!("{} ms", py_round(value)),
                self.low.zip(self.high).map(|(l, h)| format!("normal {}–{}", py_round(l), py_round(h))),
            ),
            SignalName::Sleep => {
                (format!("{} min", hours(value)), self.baseline.map(|b| format!("usual {}", hours(b))))
            }
            SignalName::RestingHr => {
                (format!("{} bpm", py_round(value)), self.baseline.map(|b| format!("baseline {}", py_round(b))))
            }
            SignalName::BodyBattery => return format!("{} this morning", py_round(value)),
        };
        match tail {
            Some(tail) => format!("{head} · {tail}"),
            None => format!("{head} · building a baseline"),
        }
    }
}

/// One day's readiness. `level` is `None` when no signal could be judged.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Readiness {
    #[serde(serialize_with = "iso_date")]
    pub day: NaiveDate,
    pub level: Option<Level>,
    /// Every signal, in [`SignalName`] order.
    pub signals: [Signal; 4],
}

impl Readiness {
    pub fn off(&self) -> impl Iterator<Item = &Signal> {
        self.signals.iter().filter(|s| s.off)
    }

    pub fn title(&self) -> Option<&'static str> {
        self.level.map(Level::title)
    }

    pub fn signal(&self, name: SignalName) -> &Signal {
        &self.signals[name as usize]
    }

    /// One sentence: what is off, or that everything judged is normal.
    pub fn reason(&self) -> Option<String> {
        self.level?;
        let off: Vec<&Signal> = self.off().collect();
        if off.is_empty() {
            // Body battery, Garmin's estimate from the others, is named only when nothing else could be judged.
            let mut judged: Vec<&Signal> = self.signals.iter().filter(|s| s.judged).collect();
            judged.sort_by_key(|s| s.name.normal_rank());
            let mut names: Vec<&str> =
                judged.iter().filter(|s| s.name != SignalName::BodyBattery).map(|s| s.label()).collect();
            if names.is_empty() {
                names = judged.iter().map(|s| s.label()).collect();
            }
            let names = lowered_after_first(&names);
            return Some(match names.as_slice() {
                [one] => format!("{one} is normal."),
                [rest @ .., last] => format!("{} and {last} are all normal.", rest.join(", ")),
                [] => unreachable!("a level means a signal was judged"),
            });
        }
        let phrases: Vec<&str> = off.iter().map(|s| s.name.off_phrase()).collect();
        if let [phrase] = phrases.as_slice() {
            let others = self.signals.iter().any(|s| s.judged && !s.off);
            return Some(format!("{phrase}.{}", if others { " Your other signals are normal." } else { "" }));
        }
        let phrases = lowered_after_first(&phrases);
        let (last, rest) = phrases.split_last().expect("two or more");
        Some(format!("{} and {last}.", rest.join(", ")))
    }

    /// The signals as the Today card lists them: those clearly off first.
    pub fn ordered(&self) -> Vec<&Signal> {
        let mut out: Vec<&Signal> = self.signals.iter().collect();
        out.sort_by_key(|s| (!s.off, s.name));
        out
    }
}

/// One night per day, the sources merged.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Night {
    pub hrv: Option<f64>,
    pub sleep: Option<f64>,
    pub resting_hr: Option<f64>,
    pub body_battery: Option<f64>,
    pub stress: Option<f64>,
}

impl Night {
    /// Whether any source sent anything for the night.
    pub fn has_data(&self) -> bool {
        self.hrv.is_some()
            || self.sleep.is_some()
            || self.resting_hr.is_some()
            || self.body_battery.is_some()
            || self.stress.is_some()
    }
}

/// One night per day; with several sources, the first row that has a field wins.
pub fn nights<'a>(history: impl IntoIterator<Item = &'a HealthDay>) -> BTreeMap<NaiveDate, Night> {
    let mut out: BTreeMap<NaiveDate, Night> = BTreeMap::new();
    for h in history {
        let n = out.entry(h.day).or_default();
        n.hrv = n.hrv.or(h.hrv_ms);
        n.sleep = n.sleep.or(h.sleep_seconds);
        n.resting_hr = n.resting_hr.or(h.resting_hr);
        n.body_battery = n.body_battery.or(h.body_battery_high);
        n.stress = n.stress.or(h.stress_avg);
    }
    out
}

/// Readiness for `day` from the health history (any order, any days). Baselines use the nights before it.
pub fn assess(day: NaiveDate, history: &[HealthDay], t: &Thresholds) -> Readiness {
    assess_nights(day, &nights(history), t)
}

/// [`assess`] on nights already merged.
pub fn assess_nights(day: NaiveDate, nights: &BTreeMap<NaiveDate, Night>, t: &Thresholds) -> Readiness {
    let tonight = nights.get(&day).copied().unwrap_or_default();
    let signals = [
        hrv_signal(day, tonight.hrv, &past(day, nights, t, |n| n.hrv), nights, t),
        sleep_signal(tonight.sleep, &past(day, nights, t, |n| n.sleep), t),
        resting_hr_signal(tonight.resting_hr, &past(day, nights, t, |n| n.resting_hr), t),
        body_battery_signal(tonight.body_battery, t),
    ];
    let level = signals.iter().any(|s| s.judged).then(|| match signals.iter().filter(|s| s.off).count() {
        0 => Level::Green,
        1 => Level::Yellow,
        _ => Level::Red,
    });
    Readiness { day, level, signals }
}

/// One field's values over the window before `day` (newest first), the nights without it left out.
pub fn past(
    day: NaiveDate,
    nights: &BTreeMap<NaiveDate, Night>,
    t: &Thresholds,
    field: impl Fn(&Night) -> Option<f64>,
) -> Vec<f64> {
    (1..=u64::from(t.baseline_days))
        .filter_map(|i| day.checked_sub_days(Days::new(i)))
        .filter_map(|d| nights.get(&d).and_then(&field))
        .collect()
}

/// The days a baseline for `day` looks back over: the `baseline_days` before it, not the day itself.
pub fn window(day: NaiveDate, t: &Thresholds) -> (NaiveDate, NaiveDate) {
    (day - Days::new(u64::from(t.baseline_days)), day - Days::new(1))
}

/// The user's normal range from the values in the window: the mean, give or take `hrv_sd` standard deviations.
/// `None` until there are `min_nights` values. Readiness judges HRV against it.
pub fn normal_range(past: &[f64], t: &Thresholds) -> Option<(f64, f64)> {
    if past.len() < (t.min_nights as usize).max(2) {
        return None;
    }
    let (mean, sd) = (fmean(past), stdev(past));
    Some((mean - t.hrv_sd * sd, mean + t.hrv_sd * sd))
}

/// The mean of the last 7 days that have a value, `day` included: HRV's baseline. `None` under `minimum`.
pub fn seven_day_baseline(by_day: &BTreeMap<NaiveDate, f64>, day: NaiveDate, minimum: usize) -> Option<f64> {
    let week: Vec<f64> = (0..HRV_BASELINE_NIGHTS)
        .filter_map(|i| day.checked_sub_days(Days::new(i)))
        .filter_map(|d| by_day.get(&d).copied())
        .collect();
    (!week.is_empty() && week.len() >= minimum).then(|| fmean(&week))
}

/// The usual night (the median, in seconds) once there are `min_nights` nights.
pub fn usual_sleep(past: &[f64], t: &Thresholds) -> Option<f64> {
    (past.len() >= t.min_nights as usize && !past.is_empty()).then(|| median(past))
}

fn hrv_signal(
    day: NaiveDate,
    value: Option<f64>,
    past: &[f64],
    nights: &BTreeMap<NaiveDate, Night>,
    t: &Thresholds,
) -> Signal {
    let Some(v) = value else {
        return Signal::shown(SignalName::Hrv, None);
    };
    // Python's `if n.hrv`: a zero isn't a value.
    let by_day = nights.iter().filter_map(|(d, n)| n.hrv.filter(|h| *h != 0.0).map(|h| (*d, h))).collect();
    let baseline = seven_day_baseline(&by_day, day, HRV_BASELINE_MIN);
    let Some((low, high)) = normal_range(past, t) else {
        return Signal { baseline, ..Signal::shown(SignalName::Hrv, value) };
    };
    Signal { name: SignalName::Hrv, value, baseline, low: Some(low), high: Some(high), judged: true, off: v < low }
}

fn sleep_signal(value: Option<f64>, past: &[f64], t: &Thresholds) -> Signal {
    let (Some(v), Some(usual)) = (value, usual_sleep(past, t)) else {
        return Signal::shown(SignalName::Sleep, value);
    };
    let off = v < usual - f64::from(t.sleep_short_minutes) * 60.0;
    Signal { baseline: Some(usual), judged: true, off, ..Signal::shown(SignalName::Sleep, value) }
}

fn resting_hr_signal(value: Option<f64>, past: &[f64], t: &Thresholds) -> Signal {
    let Some(v) = value else {
        return Signal::shown(SignalName::RestingHr, None);
    };
    if past.len() < t.min_nights as usize || past.is_empty() {
        return Signal::shown(SignalName::RestingHr, value);
    }
    let baseline = fmean(past);
    let off = v >= baseline + f64::from(t.resting_hr_up_bpm);
    Signal { baseline: Some(baseline), judged: true, off, ..Signal::shown(SignalName::RestingHr, value) }
}

fn body_battery_signal(value: Option<f64>, t: &Thresholds) -> Signal {
    let Some(v) = value else {
        return Signal::shown(SignalName::BodyBattery, None);
    };
    let off = v < f64::from(t.body_battery_low);
    Signal { judged: true, off, ..Signal::shown(SignalName::BodyBattery, value) }
}

// Python's numbers.

/// The exactly rounded sum of `values`, as Python's `math.fsum` (Shewchuk's algorithm, CPython's final rounding).
pub fn fsum(values: &[f64]) -> f64 {
    let mut partials: Vec<f64> = Vec::new();
    for &value in values {
        let mut x = value;
        let mut i = 0;
        for j in 0..partials.len() {
            let mut y = partials[j];
            if x.abs() < y.abs() {
                std::mem::swap(&mut x, &mut y);
            }
            let hi = x + y;
            let lo = y - (hi - x);
            if lo != 0.0 {
                partials[i] = lo;
                i += 1;
            }
            x = hi;
        }
        partials.truncate(i);
        partials.push(x);
    }
    let Some(mut n) = partials.len().checked_sub(1) else {
        return 0.0;
    };
    let mut hi = partials[n];
    let mut lo = 0.0;
    while n > 0 {
        n -= 1;
        let x = hi;
        let y = partials[n];
        hi = x + y;
        lo = y - (hi - x);
        if lo != 0.0 {
            break;
        }
    }
    // Round half to even across the partials left, as CPython does.
    if n > 0 && ((lo < 0.0 && partials[n - 1] < 0.0) || (lo > 0.0 && partials[n - 1] > 0.0)) {
        let y = lo * 2.0;
        let x = hi + y;
        if y == x - hi {
            hi = x;
        }
    }
    hi
}

/// Python's `statistics.fmean`. `values` must not be empty.
pub fn fmean(values: &[f64]) -> f64 {
    fsum(values) / values.len() as f64
}

/// The sample standard deviation (n − 1), as Python's `statistics.stdev`. `values` needs two or more.
pub fn stdev(values: &[f64]) -> f64 {
    let mean = fmean(values);
    let deviations: Vec<f64> = values.iter().map(|v| (v - mean) * (v - mean)).collect();
    let correction: Vec<f64> = values.iter().map(|v| v - mean).collect();
    let c = fsum(&correction);
    let ss = fsum(&deviations) - c * c / values.len() as f64;
    (ss.max(0.0) / (values.len() - 1) as f64).sqrt()
}

/// Python's `statistics.median`: the middle value, or the mean of the middle two. `values` must not be empty.
pub fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 { sorted[mid] } else { (sorted[mid - 1] + sorted[mid]) / 2.0 }
}

/// Python's `round(x)`: the nearest integer, a tie to the even one.
fn py_round(x: f64) -> i64 {
    x.round_ties_even() as i64
}

/// Seconds as "7 h 05".
fn hours(seconds: f64) -> String {
    let total = py_round(seconds / 60.0);
    format!("{} h {:02}", total.div_euclid(60), total.rem_euclid(60))
}

/// Every text after the first starts lower-case, except one starting with "HRV".
fn lowered_after_first(texts: &[&str]) -> Vec<String> {
    texts
        .iter()
        .enumerate()
        .map(|(i, text)| {
            if i == 0 || text.starts_with("HRV") {
                (*text).to_owned()
            } else {
                let mut chars = text.chars();
                chars.next().map(|c| c.to_lowercase().chain(chars).collect()).unwrap_or_default()
            }
        })
        .collect()
}

fn iso_date<S: Serializer>(day: &NaiveDate, s: S) -> Result<S::Ok, S::Error> {
    s.collect_str(&day.format("%Y-%m-%d"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fsum_is_exactly_rounded() {
        assert_eq!(fsum(&[0.1; 10]), 1.0);
        assert_eq!(fsum(&[1e100, 1.0, -1e100, 1e-100]), 1.0);
        assert_eq!(fsum(&[]), 0.0);
    }

    #[test]
    fn rounds_a_tie_to_even() {
        assert_eq!(py_round(2.5), 2);
        assert_eq!(py_round(3.5), 4);
        assert_eq!(hours(7.0 * 3600.0 + 30.0), "7 h 00");
    }
}
