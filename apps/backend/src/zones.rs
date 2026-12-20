//! Training zones (`docs/pulse/scoring.md`, "Zones"): per sport and per user, versioned by date so past workouts keep
//! the zones they were recorded with. Served by [`handlers`] (`/api/v1/zones`), stored by [`repo`].
//!
//! Two parts, both pure:
//!
//! - **tri-planner's zones**, ported from `apps/planner/src/tri_planner/zones.py`: [`zones`] (the five zones per sport
//!   that tri-planner's Settings shows, as text), [`format_pace`], [`parse_pace`], [`run_pace_shown`] and
//!   [`run_pace_stored`]. They reproduce every case in `contracts/fixtures/zones` (`tests/zones.rs`). Rounding is
//!   Python's `round`, half to even.
//! - **Pulse's zones**, one [`ZoneKind`] per sport and type, each set up with a [`Method`] and the user's
//!   [`Thresholds`]: [`compute`] gives the zones as numbers, or what is missing. Heart rate by % LTHR (Friel), % heart
//!   rate reserve (Karvonen), % max HR, Garmin's or custom boundaries; run pace by % of threshold pace; power by
//!   Coggan's levels of FTP; swim pace by offsets from CSS. Each zone starts at its share of the threshold, rounded half
//!   to even, as tri-planner rounds.

pub mod derive;
pub mod estimates;
pub mod handlers;
pub mod repo;

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------------------------------------------------
// tri-planner's zones (zones.py)
// ---------------------------------------------------------------------------------------------------------------------

/// The five zones' names in tri-planner's Settings.
pub const ZONE_NAMES: [&str; 5] = ["Recovery", "Endurance", "Tempo", "Threshold", "VO2 max"];
/// Bike power as a share of FTP (Coggan: 55, 75, 90 and 105%).
pub const POWER_BOUNDS: [f64; 4] = [0.55, 0.75, 0.90, 1.05];
/// Bike heart rate as a share of threshold heart rate (Coggan: 68, 83, 94 and 105%).
pub const HEART_RATE_BOUNDS: [f64; 4] = [0.68, 0.83, 0.94, 1.05];
/// Run pace (time per km) as a share of threshold pace (Friel: 129, 114, 106 and 99%).
pub const RUN_PACE_BOUNDS: [f64; 4] = [1.29, 1.14, 1.06, 0.99];
/// Swim pace as seconds per 100 m added to CSS.
pub const SWIM_OFFSETS_S: [i64; 4] = [18, 7, 3, -2];
pub const KM_PER_MILE: f64 = 1.609344;

/// The distance unit paces are shown in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DistanceUnit {
    #[default]
    #[serde(rename = "km")]
    Km,
    #[serde(rename = "mi")]
    Miles,
}

/// The thresholds tri-planner's Settings holds, as [`zones`] reads them. Zero counts as unset, as in Python.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub distance_unit: DistanceUnit,
    pub ftp_w: Option<f64>,
    pub threshold_hr: Option<f64>,
    pub run_threshold_s_per_km: Option<f64>,
    pub swim_css_s_per_100m: Option<f64>,
}

/// One row of tri-planner's zones table: a zone's range for each sport, as text (`–` without a threshold).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Zone {
    pub number: u8,
    pub name: &'static str,
    pub bike: String,
    pub run: String,
    pub swim: String,
}

/// Text that isn't a pace written `m:ss`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("write paces as m:ss, for example 4:45")]
pub struct InvalidPace;

impl InvalidPace {
    /// The error's code, as the fixtures write it.
    pub const fn code(self) -> &'static str {
        "invalid_pace"
    }
}

/// Python's `round` to a whole number: half to even.
fn round_even(x: f64) -> i64 {
    x.round_ties_even() as i64
}

fn set(x: Option<f64>) -> Option<f64> {
    x.filter(|v| *v != 0.0)
}

/// `4:45` from 285 seconds.
pub fn format_pace(seconds: f64) -> String {
    let whole = round_even(seconds);
    format!("{}:{:02}", whole.div_euclid(60), whole.rem_euclid(60))
}

/// Seconds from `m:ss`; empty (or blank) text is an unknown pace.
pub fn parse_pace(text: &str) -> Result<Option<i64>, InvalidPace> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let (minutes, seconds) = text.split_once(':').ok_or(InvalidPace)?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(minutes) || !digits(seconds) || seconds.len() != 2 {
        return Err(InvalidPace);
    }
    let seconds: i64 = seconds.parse().map_err(|_| InvalidPace)?;
    let minutes: i64 = minutes.parse().map_err(|_| InvalidPace)?;
    if seconds >= 60 {
        return Err(InvalidPace);
    }
    Ok(Some(minutes * 60 + seconds))
}

/// Seconds per km in the athlete's distance unit.
pub fn run_pace_shown(unit: DistanceUnit, s_per_km: f64) -> f64 {
    match unit {
        DistanceUnit::Miles => s_per_km * KM_PER_MILE,
        DistanceUnit::Km => s_per_km,
    }
}

/// Seconds per km from a pace in the athlete's distance unit.
pub fn run_pace_stored(unit: DistanceUnit, shown: i64) -> i64 {
    match unit {
        DistanceUnit::Miles => round_even(shown as f64 / KM_PER_MILE),
        DistanceUnit::Km => shown,
    }
}

/// Five zone ranges from four boundary values, easiest first. `step` is +1 when a higher value is harder (watts, heart
/// rate) and -1 when a lower one is (pace). A boundary starts the harder zone, except the last, which ends zone 4.
fn ranges(values: [f64; 4], step: f64, fmt: fn(f64) -> String, below: &str, above: &str) -> Vec<String> {
    let mut out = vec![format!("{below} {}", fmt(values[0]))];
    for i in 1..4 {
        let end = if i == 3 { values[i] } else { values[i] - step };
        let (lo, hi) = (values[i - 1].min(end), values[i - 1].max(end));
        out.push(format!("{}–{}", fmt(lo), fmt(hi)));
    }
    out.push(format!("{above} {}", fmt(values[3])));
    out
}

/// A whole number as Python's `str` writes it.
fn whole(x: f64) -> String {
    (x as i64).to_string()
}

/// The five zones for each sport with a threshold; `None` when no threshold is set.
pub fn zones(settings: &Settings) -> Option<Vec<Zone>> {
    let shares = |threshold: f64, bounds: [f64; 4]| bounds.map(|b| round_even(threshold * b) as f64);
    let bike = if let Some(ftp) = set(settings.ftp_w) {
        let ranges = ranges(shares(ftp, POWER_BOUNDS), 1.0, whole, "under", "over");
        Some(ranges.into_iter().map(|r| format!("{r} W")).collect::<Vec<_>>())
    } else {
        set(settings.threshold_hr).map(|hr| {
            let ranges = ranges(shares(hr, HEART_RATE_BOUNDS), 1.0, whole, "under", "over");
            ranges.into_iter().map(|r| format!("{r} bpm")).collect()
        })
    };
    let run = set(settings.run_threshold_s_per_km).map(|t| {
        let threshold = run_pace_shown(settings.distance_unit, t);
        ranges(shares(threshold, RUN_PACE_BOUNDS), -1.0, format_pace, "slower than", "faster than")
    });
    let swim = set(settings.swim_css_s_per_100m).map(|css| {
        let paces = SWIM_OFFSETS_S.map(|o| css + o as f64);
        ranges(paces, -1.0, format_pace, "slower than", "faster than")
    });
    if bike.is_none() && run.is_none() && swim.is_none() {
        return None;
    }
    let cell =
        |column: &Option<Vec<String>>, i: usize| column.as_ref().map_or_else(|| "–".to_owned(), |c| c[i].clone());
    Some(
        ZONE_NAMES
            .iter()
            .enumerate()
            .map(|(i, name)| Zone {
                number: i as u8 + 1,
                name,
                bike: cell(&bike, i),
                run: cell(&run, i),
                swim: cell(&swim, i),
            })
            .collect(),
    )
}

// ---------------------------------------------------------------------------------------------------------------------
// Pulse's zones
// ---------------------------------------------------------------------------------------------------------------------

/// A set of zones Pulse keeps per user: heart rate for each sport, run pace, power and swim pace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoneKind {
    HeartRateRunning,
    HeartRateCycling,
    HeartRateOther,
    RunPace,
    Power,
    SwimPace,
}

impl ZoneKind {
    pub const ALL: [ZoneKind; 6] = [
        ZoneKind::HeartRateRunning,
        ZoneKind::HeartRateCycling,
        ZoneKind::HeartRateOther,
        ZoneKind::RunPace,
        ZoneKind::Power,
        ZoneKind::SwimPace,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            ZoneKind::HeartRateRunning => "heart_rate_running",
            ZoneKind::HeartRateCycling => "heart_rate_cycling",
            ZoneKind::HeartRateOther => "heart_rate_other",
            ZoneKind::RunPace => "run_pace",
            ZoneKind::Power => "power",
            ZoneKind::SwimPace => "swim_pace",
        }
    }

    pub fn parse(text: &str) -> Option<ZoneKind> {
        ZoneKind::ALL.into_iter().find(|k| k.as_str() == text)
    }

    pub const fn is_heart_rate(self) -> bool {
        matches!(self, ZoneKind::HeartRateRunning | ZoneKind::HeartRateCycling | ZoneKind::HeartRateOther)
    }

    /// The unit of the zones' boundaries.
    pub const fn unit(self) -> Unit {
        match self {
            ZoneKind::HeartRateRunning | ZoneKind::HeartRateCycling | ZoneKind::HeartRateOther => Unit::Bpm,
            ZoneKind::RunPace => Unit::SPerKm,
            ZoneKind::Power => Unit::W,
            ZoneKind::SwimPace => Unit::SPer100m,
        }
    }

    /// The method a kind starts with.
    pub const fn default_method(self) -> Method {
        match self {
            ZoneKind::HeartRateRunning | ZoneKind::HeartRateCycling | ZoneKind::HeartRateOther => Method::Lthr,
            ZoneKind::RunPace => Method::ThresholdPace,
            ZoneKind::Power => Method::Coggan,
            ZoneKind::SwimPace => Method::Css,
        }
    }

    /// The methods a kind can use.
    pub fn methods(self) -> &'static [Method] {
        match self {
            ZoneKind::HeartRateRunning | ZoneKind::HeartRateCycling | ZoneKind::HeartRateOther => {
                &[Method::Lthr, Method::HeartRateReserve, Method::MaxHr, Method::Garmin, Method::Custom]
            }
            ZoneKind::RunPace => &[Method::ThresholdPace],
            ZoneKind::Power => &[Method::Coggan],
            ZoneKind::SwimPace => &[Method::Css],
        }
    }

    /// The thresholds a kind keeps.
    pub fn thresholds(self) -> &'static [ThresholdName] {
        match self {
            ZoneKind::HeartRateRunning | ZoneKind::HeartRateCycling | ZoneKind::HeartRateOther => {
                &[ThresholdName::LthrBpm, ThresholdName::MaxHrBpm, ThresholdName::RestingHrBpm]
            }
            ZoneKind::RunPace => &[ThresholdName::ThresholdPaceSPerKm],
            ZoneKind::Power => &[ThresholdName::FtpW],
            ZoneKind::SwimPace => &[ThresholdName::CssSPer100m],
        }
    }
}

/// The unit of a kind's zone boundaries. Paces are seconds per km (run) or per 100 m (swim), whatever unit the user
/// sees them in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    Bpm,
    W,
    SPerKm,
    #[serde(rename = "s_per_100m")]
    SPer100m,
}

/// How a kind's zones are worked out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// % of lactate threshold heart rate (Friel).
    Lthr,
    /// % of heart rate reserve (Karvonen): max and resting heart rate.
    HeartRateReserve,
    /// % of max heart rate (Garmin's default).
    MaxHr,
    /// The boundaries set on the watch, copied from Garmin.
    Garmin,
    /// Boundaries the user typed.
    Custom,
    /// % of threshold pace (Friel).
    ThresholdPace,
    /// Coggan's levels, % of FTP.
    Coggan,
    /// Offsets from critical swim speed.
    Css,
}

impl Method {
    pub const fn as_str(self) -> &'static str {
        match self {
            Method::Lthr => "lthr",
            Method::HeartRateReserve => "heart_rate_reserve",
            Method::MaxHr => "max_hr",
            Method::Garmin => "garmin",
            Method::Custom => "custom",
            Method::ThresholdPace => "threshold_pace",
            Method::Coggan => "coggan",
            Method::Css => "css",
        }
    }

    pub fn parse(text: &str) -> Option<Method> {
        [
            Method::Lthr,
            Method::HeartRateReserve,
            Method::MaxHr,
            Method::Garmin,
            Method::Custom,
            Method::ThresholdPace,
            Method::Coggan,
            Method::Css,
        ]
        .into_iter()
        .find(|m| m.as_str() == text)
    }

    /// Whether the method reads boundaries instead of a formula.
    pub const fn takes_bounds(self) -> bool {
        matches!(self, Method::Garmin | Method::Custom)
    }
}

/// A threshold a kind keeps, by its name in the API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThresholdName {
    LthrBpm,
    MaxHrBpm,
    RestingHrBpm,
    FtpW,
    ThresholdPaceSPerKm,
    #[serde(rename = "css_s_per_100m")]
    CssSPer100m,
}

impl ThresholdName {
    pub const ALL: [ThresholdName; 6] = [
        ThresholdName::LthrBpm,
        ThresholdName::MaxHrBpm,
        ThresholdName::RestingHrBpm,
        ThresholdName::FtpW,
        ThresholdName::ThresholdPaceSPerKm,
        ThresholdName::CssSPer100m,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            ThresholdName::LthrBpm => "lthr_bpm",
            ThresholdName::MaxHrBpm => "max_hr_bpm",
            ThresholdName::RestingHrBpm => "resting_hr_bpm",
            ThresholdName::FtpW => "ftp_w",
            ThresholdName::ThresholdPaceSPerKm => "threshold_pace_s_per_km",
            ThresholdName::CssSPer100m => "css_s_per_100m",
        }
    }

    pub fn parse(text: &str) -> Option<ThresholdName> {
        ThresholdName::ALL.into_iter().find(|t| t.as_str() == text)
    }

    /// The values a threshold can take, both included.
    pub const fn range(self) -> (i64, i64) {
        match self {
            ThresholdName::LthrBpm => (80, 230),
            ThresholdName::MaxHrBpm => (100, 240),
            ThresholdName::RestingHrBpm => (25, 120),
            ThresholdName::FtpW => (30, 2000),
            // 2:00 to 20:00 per km.
            ThresholdName::ThresholdPaceSPerKm => (120, 1200),
            // 0:45 to 5:00 per 100 m.
            ThresholdName::CssSPer100m => (45, 300),
        }
    }
}

/// Where a threshold came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThresholdSource {
    /// Typed by the user.
    Manual,
    /// Detected by the watch, read from Garmin.
    Garmin,
    /// A threshold test (`threshold_tests.py`).
    Test,
    /// A race result.
    Race,
    /// Implied by a workout (a 5-minute power best, a faster LTHR).
    Workout,
}

impl ThresholdSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            ThresholdSource::Manual => "manual",
            ThresholdSource::Garmin => "garmin",
            ThresholdSource::Test => "test",
            ThresholdSource::Race => "race",
            ThresholdSource::Workout => "workout",
        }
    }

    pub fn parse(text: &str) -> Option<ThresholdSource> {
        [
            ThresholdSource::Manual,
            ThresholdSource::Garmin,
            ThresholdSource::Test,
            ThresholdSource::Race,
            ThresholdSource::Workout,
        ]
        .into_iter()
        .find(|s| s.as_str() == text)
    }
}

/// The test or race a threshold came from: a test's protocol, or a race's distance. The user picks it from a short
/// list when entering a threshold from a test or a race ([`Protocol::allowed`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Protocol {
    /// A ramp test (FTP).
    #[serde(rename = "ramp")]
    Ramp,
    /// A 20-minute test (FTP, or LTHR on the bike).
    #[serde(rename = "20_min")]
    TwentyMinutes,
    /// A 30-minute test (LTHR, threshold pace).
    #[serde(rename = "30_min")]
    ThirtyMinutes,
    /// A 400 m and a 200 m swim (CSS).
    #[serde(rename = "400_200")]
    FourHundredTwoHundred,
    /// A 5 km race.
    #[serde(rename = "5k")]
    FiveK,
    /// A 10 km race.
    #[serde(rename = "10k")]
    TenK,
    /// A half marathon.
    #[serde(rename = "half_marathon")]
    HalfMarathon,
    /// A marathon.
    #[serde(rename = "marathon")]
    Marathon,
}

impl Protocol {
    const RACES: &'static [Protocol] = &[Protocol::FiveK, Protocol::TenK, Protocol::HalfMarathon, Protocol::Marathon];

    /// The protocols a threshold from `source` may name: tests for a test, distances for a race, none otherwise.
    pub fn allowed(name: ThresholdName, source: ThresholdSource) -> &'static [Protocol] {
        match (source, name) {
            (ThresholdSource::Test, ThresholdName::LthrBpm) => &[Protocol::TwentyMinutes, Protocol::ThirtyMinutes],
            (ThresholdSource::Test, ThresholdName::FtpW) => &[Protocol::Ramp, Protocol::TwentyMinutes],
            (ThresholdSource::Test, ThresholdName::ThresholdPaceSPerKm) => &[Protocol::ThirtyMinutes],
            (ThresholdSource::Test, ThresholdName::CssSPer100m) => &[Protocol::FourHundredTwoHundred],
            (ThresholdSource::Race, ThresholdName::LthrBpm | ThresholdName::ThresholdPaceSPerKm) => Protocol::RACES,
            _ => &[],
        }
    }
}

/// A threshold Pulse worked out from the user's own data, as a suggestion they accepted
/// (`docs/pulse/scoring.md`, "Zones", Derived thresholds). Its source is [`ThresholdSource::Workout`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Derived {
    /// Max HR: the highest heart rate seen in the kind's sport over the last `days` days.
    HighestSeen,
    /// Resting HR: the average of the last `days` nights' resting heart rate.
    SleepAverage,
}

impl Derived {
    pub const fn as_str(self) -> &'static str {
        match self {
            Derived::HighestSeen => "highest_seen",
            Derived::SleepAverage => "sleep_average",
        }
    }

    pub fn parse(text: &str) -> Option<Derived> {
        [Derived::HighestSeen, Derived::SleepAverage].into_iter().find(|d| d.as_str() == text)
    }

    /// The one threshold each derivation gives.
    pub const fn threshold(self) -> ThresholdName {
        match self {
            Derived::HighestSeen => ThresholdName::MaxHrBpm,
            Derived::SleepAverage => ThresholdName::RestingHrBpm,
        }
    }
}

/// The longest window a derived threshold may say it read, in days.
pub const DERIVED_DAYS_MAX: i64 = 3660;

/// A threshold's value and where it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Threshold {
    pub value: i64,
    pub source: ThresholdSource,
    /// The local date it was measured or detected on (`YYYY-MM-DD`), when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured_on: Option<String>,
    /// For a test or a race: which test, or which distance, when the user said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<Protocol>,
    /// For a value Pulse worked out ([`ThresholdSource::Workout`]): how.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub derived: Option<Derived>,
    /// With `derived`: how many days of data it read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<i64>,
}

impl Threshold {
    /// A threshold with no protocol and no derivation.
    pub fn new(value: i64, source: ThresholdSource, measured_on: Option<String>) -> Threshold {
        Threshold { value, source, measured_on, protocol: None, derived: None, days: None }
    }
}

/// A kind's thresholds. One the user never set is `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thresholds {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lthr_bpm: Option<Threshold>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_hr_bpm: Option<Threshold>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resting_hr_bpm: Option<Threshold>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ftp_w: Option<Threshold>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold_pace_s_per_km: Option<Threshold>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "css_s_per_100m")]
    pub css_s_per_100m: Option<Threshold>,
}

impl Thresholds {
    pub fn get(&self, name: ThresholdName) -> Option<&Threshold> {
        match name {
            ThresholdName::LthrBpm => self.lthr_bpm.as_ref(),
            ThresholdName::MaxHrBpm => self.max_hr_bpm.as_ref(),
            ThresholdName::RestingHrBpm => self.resting_hr_bpm.as_ref(),
            ThresholdName::FtpW => self.ftp_w.as_ref(),
            ThresholdName::ThresholdPaceSPerKm => self.threshold_pace_s_per_km.as_ref(),
            ThresholdName::CssSPer100m => self.css_s_per_100m.as_ref(),
        }
    }

    pub fn set(&mut self, name: ThresholdName, threshold: Option<Threshold>) {
        let slot = match name {
            ThresholdName::LthrBpm => &mut self.lthr_bpm,
            ThresholdName::MaxHrBpm => &mut self.max_hr_bpm,
            ThresholdName::RestingHrBpm => &mut self.resting_hr_bpm,
            ThresholdName::FtpW => &mut self.ftp_w,
            ThresholdName::ThresholdPaceSPerKm => &mut self.threshold_pace_s_per_km,
            ThresholdName::CssSPer100m => &mut self.css_s_per_100m,
        };
        *slot = threshold;
    }

    fn value(&self, name: ThresholdName) -> Option<i64> {
        self.get(name).map(|t| t.value)
    }
}

/// How one kind's zones are set up: a version of them, in effect from a date until the next version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setup {
    pub method: Method,
    pub thresholds: Thresholds,
    /// For [`Method::Garmin`] and [`Method::Custom`]: where zones 2 to 5 start, ascending.
    pub bounds: Option<Vec<i64>>,
}

impl Setup {
    /// A kind's set-up before the user sets anything: its default method and no threshold.
    pub fn new(kind: ZoneKind) -> Setup {
        Setup { method: kind.default_method(), thresholds: Thresholds::default(), bounds: None }
    }
}

/// How many boundaries a heart rate method with boundaries takes: where zones 2 to 5 start.
pub const BOUNDS: usize = 4;
/// The heart rates a boundary can be, both included.
pub const BOUND_RANGE: (i64, i64) = (30, 250);

/// One of a kind's zones. `low` and `high` are in the kind's [`Unit`], `None` where the zone is open.
///
/// Heart rate and power are whole beats and watts: a zone covers `low` to `high`, both included, and the next starts
/// one above. Paces are continuous, so neighbouring pace zones share their boundary; zone 1 is the slowest, with only
/// a `low` (slower than it), and the last the fastest, with only a `high`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct NumberedZone {
    pub number: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub low: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub high: Option<i64>,
}

/// What a set-up lacks to give zones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Missing {
    Threshold(ThresholdName),
    Bounds,
}

impl Missing {
    pub const fn as_str(self) -> &'static str {
        match self {
            Missing::Threshold(name) => name.as_str(),
            Missing::Bounds => "bounds",
        }
    }
}

/// Heart rate as % of LTHR (Friel): zone 2 from 85%, 3 from 90%, 4 from 95%, 5 from 100%.
pub const LTHR_STARTS: [f64; 4] = [0.85, 0.90, 0.95, 1.00];
/// % of heart rate reserve (Karvonen) and % of max HR: zone 1 from 50%, then 60, 70, 80 and 90%.
pub const RESERVE_STARTS: [f64; 5] = [0.50, 0.60, 0.70, 0.80, 0.90];
/// Coggan's power levels as % of FTP: level 1 up to 55%, 2 from 56%, 3 from 76%, 4 from 91%, 5 from 106%, 6 from 121%
/// and 7 from 151%.
pub const COGGAN_STARTS: [f64; 6] = [0.56, 0.76, 0.91, 1.06, 1.21, 1.51];

/// Zones that start at `starts` (ascending), the first from `floor` (or open), the last open above.
fn ascending(floor: Option<i64>, starts: &[i64]) -> Vec<NumberedZone> {
    let mut zones = vec![NumberedZone { number: 1, low: floor, high: Some(starts[0] - 1) }];
    for (i, start) in starts.iter().enumerate() {
        let high = starts.get(i + 1).map(|next| next - 1);
        zones.push(NumberedZone { number: i as u8 + 2, low: Some(*start), high });
    }
    zones
}

/// Pace zones from four boundaries, slowest first: zone 1 slower than the first, zone 5 faster than the last.
fn paces(bounds: [i64; 4]) -> Vec<NumberedZone> {
    let mut zones = vec![NumberedZone { number: 1, low: Some(bounds[0]), high: None }];
    for i in 1..4 {
        zones.push(NumberedZone { number: i as u8 + 1, low: Some(bounds[i]), high: Some(bounds[i - 1]) });
    }
    zones.push(NumberedZone { number: 5, low: None, high: Some(bounds[3]) });
    zones
}

/// The zones of `kind` set up as `setup`, or what it lacks. The set-up is assumed checked (its method one of the kind's,
/// its bounds ascending).
pub fn compute(kind: ZoneKind, setup: &Setup) -> Result<Vec<NumberedZone>, Vec<Missing>> {
    debug_assert!(kind.methods().contains(&setup.method));
    let t = &setup.thresholds;
    let need = |names: &[ThresholdName]| -> Result<Vec<i64>, Vec<Missing>> {
        let missing: Vec<Missing> =
            names.iter().filter(|n| t.value(**n).is_none()).map(|n| Missing::Threshold(*n)).collect();
        if missing.is_empty() { Ok(names.iter().filter_map(|n| t.value(*n)).collect()) } else { Err(missing) }
    };
    let share = |of: i64, p: f64| round_even(of as f64 * p);
    match setup.method {
        Method::Lthr => {
            let lthr = need(&[ThresholdName::LthrBpm])?[0];
            Ok(ascending(None, &LTHR_STARTS.map(|p| share(lthr, p))))
        }
        Method::HeartRateReserve => {
            let v = need(&[ThresholdName::MaxHrBpm, ThresholdName::RestingHrBpm])?;
            let (max, rest) = (v[0], v[1]);
            let at = |p: f64| rest + share(max - rest, p);
            Ok(ascending(Some(at(RESERVE_STARTS[0])), &RESERVE_STARTS[1..].iter().map(|p| at(*p)).collect::<Vec<_>>()))
        }
        Method::MaxHr => {
            let max = need(&[ThresholdName::MaxHrBpm])?[0];
            let at = |p: f64| share(max, p);
            Ok(ascending(Some(at(RESERVE_STARTS[0])), &RESERVE_STARTS[1..].iter().map(|p| at(*p)).collect::<Vec<_>>()))
        }
        Method::Garmin | Method::Custom => match &setup.bounds {
            Some(bounds) if bounds.len() == BOUNDS => Ok(ascending(None, bounds)),
            _ => Err(vec![Missing::Bounds]),
        },
        Method::ThresholdPace => {
            let pace = need(&[ThresholdName::ThresholdPaceSPerKm])?[0];
            Ok(paces(RUN_PACE_BOUNDS.map(|b| share(pace, b))))
        }
        Method::Coggan => {
            let ftp = need(&[ThresholdName::FtpW])?[0];
            Ok(ascending(None, &COGGAN_STARTS.map(|p| share(ftp, p))))
        }
        Method::Css => {
            let css = need(&[ThresholdName::CssSPer100m])?[0];
            Ok(paces(SWIM_OFFSETS_S.map(|o| css + o)))
        }
    }
}

/// Whether `text` is a real date written `YYYY-MM-DD`, from 2000-01-01.
pub fn is_date(text: &str) -> bool {
    text.len() == 10 && text >= "2000-01-01" && chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").is_ok()
}

/// Why a set-up was refused: the field (`method`, `thresholds.<name>`, `bounds`) and a message without its value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub field: String,
    pub message: &'static str,
}

/// Checks a set-up for `kind`: a method of the kind's, only the kind's thresholds and each in its range, the resting
/// heart rate below the max, and bounds only for Garmin's or custom zones, four of them, ascending.
pub fn check(kind: ZoneKind, setup: &Setup) -> Result<(), Vec<Refused>> {
    let mut refused = Vec::new();
    let mut refuse = |field: String, message| refused.push(Refused { field, message });
    if !kind.methods().contains(&setup.method) {
        refuse("method".to_owned(), "Use one of this kind's methods.");
    }
    for name in ThresholdName::ALL {
        let Some(threshold) = setup.thresholds.get(name) else { continue };
        let field = format!("thresholds.{}", name.as_str());
        let (lo, hi) = name.range();
        if !kind.thresholds().contains(&name) {
            refuse(field, "This kind doesn't keep this threshold.");
        } else if !(lo..=hi).contains(&threshold.value) {
            refuse(field, "Out of range for this threshold.");
        } else if threshold.measured_on.as_deref().is_some_and(|d| !is_date(d)) {
            refuse(format!("{field}.measured_on"), "Use a date, as YYYY-MM-DD.");
        } else if threshold.protocol.is_some_and(|p| !Protocol::allowed(name, threshold.source).contains(&p)) {
            refuse(format!("{field}.protocol"), "Use one of the tests or races this threshold and source take.");
        } else if threshold
            .derived
            .is_some_and(|d| d.threshold() != name || threshold.source != ThresholdSource::Workout)
        {
            refuse(format!("{field}.derived"), "Only a max or resting heart rate from Pulse is derived.");
        } else if threshold.days.is_some_and(|d| threshold.derived.is_none() || !(1..=DERIVED_DAYS_MAX).contains(&d)) {
            refuse(format!("{field}.days"), "Give days only with derived, from 1 to 3660.");
        }
    }
    if let (Some(max), Some(rest)) =
        (setup.thresholds.value(ThresholdName::MaxHrBpm), setup.thresholds.value(ThresholdName::RestingHrBpm))
        && rest >= max
    {
        refuse("thresholds.resting_hr_bpm".to_owned(), "Resting heart rate must be below max heart rate.");
    }
    match (&setup.bounds, setup.method.takes_bounds()) {
        (Some(_), false) => refuse("bounds".to_owned(), "Only Garmin's or custom zones take bounds."),
        (Some(bounds), true) => {
            let (lo, hi) = BOUND_RANGE;
            if bounds.len() != BOUNDS
                || bounds.windows(2).any(|w| w[0] >= w[1])
                || bounds.iter().any(|b| !(lo..=hi).contains(b))
            {
                refuse(
                    "bounds".to_owned(),
                    "Give where zones 2 to 5 start: four heart rates from 30 to 250, ascending.",
                );
            }
        }
        (None, _) => {}
    }
    if refused.is_empty() { Ok(()) } else { Err(refused) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn threshold(value: i64) -> Option<Threshold> {
        Some(Threshold::new(value, ThresholdSource::Manual, None))
    }

    fn setup(method: Method, set: &[(ThresholdName, i64)]) -> Setup {
        let mut thresholds = Thresholds::default();
        for (name, value) in set {
            thresholds.set(*name, threshold(*value));
        }
        Setup { method, thresholds, bounds: None }
    }

    fn ranges(zones: &[NumberedZone]) -> Vec<(Option<i64>, Option<i64>)> {
        zones.iter().map(|z| (z.low, z.high)).collect()
    }

    #[test]
    fn lthr_zones_start_at_85_90_95_and_100_percent() {
        let zones = compute(ZoneKind::HeartRateRunning, &setup(Method::Lthr, &[(ThresholdName::LthrBpm, 172)]));
        // 146.2, 154.8, 163.4, 172.
        assert_eq!(
            ranges(&zones.unwrap()),
            [
                (None, Some(145)),
                (Some(146), Some(154)),
                (Some(155), Some(162)),
                (Some(163), Some(171)),
                (Some(172), None)
            ]
        );
    }

    #[test]
    fn reserve_zones_add_shares_of_the_reserve_to_resting() {
        let s = setup(Method::HeartRateReserve, &[(ThresholdName::MaxHrBpm, 191), (ThresholdName::RestingHrBpm, 50)]);
        // Reserve 141: 70.5 → 70 (half to even), 84.6, 98.7, 112.8, 126.9.
        assert_eq!(
            ranges(&compute(ZoneKind::HeartRateCycling, &s).unwrap()),
            [
                (Some(120), Some(134)),
                (Some(135), Some(148)),
                (Some(149), Some(162)),
                (Some(163), Some(176)),
                (Some(177), None)
            ]
        );
        let s = setup(Method::HeartRateReserve, &[(ThresholdName::MaxHrBpm, 191)]);
        assert_eq!(compute(ZoneKind::HeartRateCycling, &s), Err(vec![Missing::Threshold(ThresholdName::RestingHrBpm)]));
    }

    #[test]
    fn max_hr_zones_are_shares_of_max() {
        let s = setup(Method::MaxHr, &[(ThresholdName::MaxHrBpm, 190)]);
        assert_eq!(
            ranges(&compute(ZoneKind::HeartRateOther, &s).unwrap()),
            [
                (Some(95), Some(113)),
                (Some(114), Some(132)),
                (Some(133), Some(151)),
                (Some(152), Some(170)),
                (Some(171), None)
            ]
        );
    }

    #[test]
    fn garmin_and_custom_zones_use_their_bounds() {
        let mut s = setup(Method::Custom, &[]);
        assert_eq!(compute(ZoneKind::HeartRateRunning, &s), Err(vec![Missing::Bounds]));
        s.bounds = Some(vec![130, 145, 160, 175]);
        assert_eq!(
            ranges(&compute(ZoneKind::HeartRateRunning, &s).unwrap()),
            [
                (None, Some(129)),
                (Some(130), Some(144)),
                (Some(145), Some(159)),
                (Some(160), Some(174)),
                (Some(175), None)
            ]
        );
    }

    #[test]
    fn power_zones_are_coggans_seven_levels() {
        let zones = compute(ZoneKind::Power, &setup(Method::Coggan, &[(ThresholdName::FtpW, 285)])).unwrap();
        // 159.6, 216.6, 259.35, 302.1, 344.85, 430.35.
        assert_eq!(
            ranges(&zones),
            [
                (None, Some(159)),
                (Some(160), Some(216)),
                (Some(217), Some(258)),
                (Some(259), Some(301)),
                (Some(302), Some(344)),
                (Some(345), Some(429)),
                (Some(430), None)
            ]
        );
    }

    #[test]
    fn pace_zones_share_their_boundaries() {
        let run =
            compute(ZoneKind::RunPace, &setup(Method::ThresholdPace, &[(ThresholdName::ThresholdPaceSPerKm, 260)]));
        // 335.4, 296.4, 275.6, 257.4.
        assert_eq!(
            ranges(&run.unwrap()),
            [
                (Some(335), None),
                (Some(296), Some(335)),
                (Some(276), Some(296)),
                (Some(257), Some(276)),
                (None, Some(257))
            ]
        );
        let swim = compute(ZoneKind::SwimPace, &setup(Method::Css, &[(ThresholdName::CssSPer100m, 105)]));
        assert_eq!(
            ranges(&swim.unwrap()),
            [
                (Some(123), None),
                (Some(112), Some(123)),
                (Some(108), Some(112)),
                (Some(103), Some(108)),
                (None, Some(103))
            ]
        );
        assert_eq!(
            compute(ZoneKind::SwimPace, &setup(Method::Css, &[])),
            Err(vec![Missing::Threshold(ThresholdName::CssSPer100m)])
        );
    }

    #[test]
    fn checks_refuse_by_field() {
        let fields =
            |kind, s: &Setup| -> Vec<String> { check(kind, s).unwrap_err().into_iter().map(|r| r.field).collect() };
        let mut s = setup(Method::Coggan, &[(ThresholdName::LthrBpm, 300), (ThresholdName::MaxHrBpm, 50)]);
        s.bounds = Some(vec![1]);
        assert_eq!(
            fields(ZoneKind::HeartRateRunning, &s),
            ["method", "thresholds.lthr_bpm", "thresholds.max_hr_bpm", "bounds"]
        );
        let s = setup(Method::Lthr, &[(ThresholdName::FtpW, 250)]);
        assert_eq!(fields(ZoneKind::HeartRateRunning, &s), ["thresholds.ftp_w"]);
        let s = setup(Method::MaxHr, &[(ThresholdName::MaxHrBpm, 110), (ThresholdName::RestingHrBpm, 110)]);
        assert_eq!(fields(ZoneKind::HeartRateOther, &s), ["thresholds.resting_hr_bpm"]);
        let mut s = setup(Method::Custom, &[]);
        s.bounds = Some(vec![130, 130, 160, 175]);
        assert_eq!(fields(ZoneKind::HeartRateOther, &s), ["bounds"]);
        s.bounds = Some(vec![130, 145, 160, 175]);
        assert!(check(ZoneKind::HeartRateOther, &s).is_ok());
        let mut s = setup(Method::Css, &[(ThresholdName::CssSPer100m, 100)]);
        s.thresholds.css_s_per_100m.as_mut().unwrap().measured_on = Some("2026-02-30".to_owned());
        assert_eq!(fields(ZoneKind::SwimPace, &s), ["thresholds.css_s_per_100m.measured_on"]);
    }

    #[test]
    fn names_round_trip() {
        for kind in ZoneKind::ALL {
            assert_eq!(ZoneKind::parse(kind.as_str()), Some(kind));
            assert_eq!(serde_json::to_value(kind).unwrap(), kind.as_str());
            for method in kind.methods() {
                assert_eq!(Method::parse(method.as_str()), Some(*method));
                assert_eq!(serde_json::to_value(method).unwrap(), method.as_str());
            }
        }
        for name in ThresholdName::ALL {
            assert_eq!(ThresholdName::parse(name.as_str()), Some(name));
            assert_eq!(serde_json::to_value(name).unwrap(), name.as_str());
        }
        assert_eq!(serde_json::to_value(Unit::SPer100m).unwrap(), "s_per_100m");
    }
}
