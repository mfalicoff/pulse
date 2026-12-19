//! Nutrition targets, ported from tri-planner's `nutrition.py`: the day's carbohydrate band and targets from its
//! planned training (loading before a race over 90 minutes, the under-fuelling raise), fuelling during a session, the
//! weight trend, the resting estimate, energy balance and availability, and the under-fuelling window. Every figure is
//! in the constants below, with its source in `docs/training-science.md` (Nutrition). Pure functions, no tables; the
//! Rust matches every case in `contracts/fixtures/nutrition` (`tests/nutrition.rs`).
//!
//! The Python's page and chart code (the retired web design) isn't ported: the app draws its own screens.

use std::borrow::Cow;
use std::collections::BTreeMap;

use chrono::{Datelike, Duration, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::load::Intensity;
use crate::zones::DistanceUnit;

// The table: every figure in one place (docs/training-science.md, Nutrition)

/// A daily carbohydrate band, in g per kg of body weight.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CarbBand {
    pub key: Cow<'static, str>,
    pub low: f64,
    pub high: f64,
    /// What kind of day it is.
    pub label: Cow<'static, str>,
}

const fn band(key: &'static str, low: f64, high: f64, label: &'static str) -> CarbBand {
    CarbBand { key: Cow::Borrowed(key), low, high, label: Cow::Borrowed(label) }
}

// The daily bands by the day's training (IOC consensus 2011; ACSM, Academy and Dietitians of Canada 2016).
pub const REST: CarbBand = band("rest", 3.0, 5.0, "Rest or under 1 h of training");
pub const MODERATE: CarbBand = band("moderate", 5.0, 7.0, "About 1 h of training");
pub const HIGH: CarbBand = band("high", 6.0, 10.0, "1–4 h of training");
pub const VERY_HIGH: CarbBand = band("very-high", 8.0, 12.0, "Over 4 h of training");
pub const LOADING: CarbBand = band("loading", 10.0, 12.0, "Carbohydrate loading, the 2 days before a race over 90 min");

pub const REST_MAX_MINUTES: i64 = 60;
pub const MODERATE_MAX_MINUTES: i64 = 90;
pub const VERY_HIGH_MIN_MINUTES: i64 = 240;
/// A long session or brick of this length or more makes its day a long-session day.
pub const LONG_DAY_MIN_MINUTES: i64 = 150;
/// A race over this long has carbohydrate loading the `LOADING_DAYS` days before it.
pub const LOADING_FROM_MINUTES: i64 = 90;
pub const LOADING_DAYS: i64 = 2;
pub const PRE_RACE_G_PER_KG: (f64, f64) = (1.0, 4.0);
/// The under-fuelling rule raises the bottom of the day's band by this much, never past its top.
pub const RAISED_CARBS_G_PER_KG: f64 = 1.0;
pub const PROTEIN_G_PER_KG: (f64, f64) = (1.6, 2.0);
pub const PROTEIN_MEALS: (i64, i64) = (3, 5);

pub const WATER_ONLY_MINUTES: i64 = 60;
pub const CARBS_PER_HOUR: (i64, i64) = (30, 60);
/// Beyond 2.5 h: up to 90 g an hour, from glucose and fructose together.
pub const LONG_CARBS_FROM_MINUTES: i64 = 150;
pub const LONG_CARBS_PER_HOUR: (i64, i64) = (60, 90);
pub const START_FUELLING_BY_MINUTES: i64 = 20;
/// Session details shows its Fuelling card on sessions over this long.
pub const FUELLING_CARD_MINUTES: i64 = 90;

pub const FLUID_ML_PER_HOUR: (i64, i64) = (400, 800);
pub const MAX_LOSS_SHARE: f64 = 0.02;
pub const SODIUM_FROM_MINUTES: i64 = 120;
pub const SODIUM_MG_PER_HOUR: (i64, i64) = (300, 600);
pub const HOT_FLUID_ML_PER_HOUR: (i64, i64) = (600, 1000);
pub const HOT_SODIUM_FROM_MINUTES: i64 = 60;
pub const HOT_SODIUM_MG_PER_HOUR: (i64, i64) = (300, 700);

/// Cunningham's equation: 500 + 22 kcal per kg of fat-free mass.
pub const CUNNINGHAM: (f64, f64) = (500.0, 22.0);
pub const RESTING_KCAL_PER_KG: f64 = 24.0;
pub const DAILY_LIVING: f64 = 1.3;
/// The default "well under" balance; each user's is `Adaptation::low_balance_kcal`.
pub const LOW_BALANCE_KCAL: f64 = -500.0;
pub const LOW_DAYS_IN_WEEK: i64 = 3;
/// Intake is stale when the newest day logged is more than this many days before today.
pub const STALE_INTAKE_DAYS: i64 = 3;
/// Energy availability under this (kcal per kg of fat-free mass a day) is a note, never a limit.
pub const LOW_ENERGY_AVAILABILITY: f64 = 30.0;

pub const TREND_DAYS: i64 = 7;
/// A weigh-in further than this share from the median of its 7 days is left out of the average.
pub const OUTLIER_SHARE: f64 = 0.10;
pub const FAST_LOSS_SHARE_PER_WEEK: f64 = 0.01;
pub const FAST_LOSS_WEEKS: i64 = 2;
/// A trend weight this recent sets the targets; older ones fall back to the weight in Settings.
pub const RECENT_WEIGHT_DAYS: i64 = 14;
/// The body weights Settings accepts, kg: a trend outside them is never used.
pub const BODY_WEIGHT_KG: (f64, f64) = (20.0, 300.0);
pub const KG_PER_LB: f64 = 0.45359237;

pub const RAISED_NOTE: &str = "Raised a little this week, since intake was well under what you burned.";

// Settings

/// Body weight before and after one session, and what was drunk during it: a personal sweat rate.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SweatTest {
    pub before_kg: f64,
    pub after_kg: f64,
    #[serde(default)]
    pub drunk_ml: f64,
    pub minutes: f64,
}

impl SweatTest {
    /// Sweat lost per hour: the weight lost plus what was drunk (1 kg of sweat is about 1 L).
    pub fn litres_per_hour(&self) -> f64 {
        (self.before_kg - self.after_kg + self.drunk_ml / 1000.0).max(0.0) / (self.minutes / 60.0)
    }
}

/// The under-fuelling thresholds of a user's adaptation settings.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Adaptation {
    /// A day more than this many kcal under expenditure is "well under".
    pub low_balance_kcal: f64,
    /// This many of the last 7 days well under raises the targets.
    pub low_days: i64,
}

impl Default for Adaptation {
    fn default() -> Self {
        Adaptation { low_balance_kcal: 500.0, low_days: LOW_DAYS_IN_WEEK }
    }
}

/// The user settings nutrition reads, with tri-planner's defaults.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub distance_unit: DistanceUnit,
    pub sweat_test: Option<SweatTest>,
    pub body_weight_kg: Option<f64>,
    pub body_fat_percent: Option<f64>,
    pub adaptation: Adaptation,
}

impl Settings {
    fn miles(&self) -> bool {
        self.distance_unit == DistanceUnit::Miles
    }

    /// Body weight follows the distance unit: pounds with miles, else kilograms.
    pub fn weight_unit(&self) -> &'static str {
        if self.miles() { "lb" } else { "kg" }
    }

    /// A weight in kilograms, in the user's unit (one decimal).
    pub fn weight_shown(&self, kg: f64) -> f64 {
        if self.miles() { round_to(kg / KG_PER_LB, 1) } else { round_to(kg, 1) }
    }
}

// Python's number formatting and rounding

/// Python's `round(x, digits)`: the nearest decimal, a tie (on the exact binary value) to the even digit.
pub fn round_to(x: f64, digits: usize) -> f64 {
    format!("{x:.digits$}").parse().expect("a formatted float")
}

/// `_round`: to the nearest `step`, a tie to the even multiple (`_round(125) == 120`).
pub fn round_step(x: f64, step: i64) -> i64 {
    ((x / step as f64).round_ties_even() * step as f64) as i64
}

/// Python's `%g`: 6 significant digits, trailing zeros dropped.
pub fn fmt_g(x: f64) -> String {
    if x == 0.0 {
        return "0".into();
    }
    if !x.is_finite() {
        return x.to_string();
    }
    // The exponent after rounding to 6 significant digits.
    let sci = format!("{x:.5e}");
    let (mantissa, exp) = sci.split_once('e').expect("an exponent");
    let exp: i32 = exp.parse().expect("an integer exponent");
    if !(-4..6).contains(&exp) {
        let mantissa = trim_zeros(mantissa);
        let sign = if exp < 0 { '-' } else { '+' };
        return format!("{mantissa}e{sign}{:02}", exp.abs());
    }
    let decimals = (5 - exp).max(0) as usize;
    trim_zeros(&format!("{x:.decimals$}")).to_string()
}

fn trim_zeros(s: &str) -> &str {
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { s }
}

/// A range as the screens print it: "700–740", or one number when both ends print the same ("740").
pub fn span(lo: &str, hi: &str, sep: &str) -> String {
    if lo == hi { lo.to_string() } else { format!("{lo}{sep}{hi}") }
}

fn span_i(r: (i64, i64), sep: &str) -> String {
    span(&r.0.to_string(), &r.1.to_string(), sep)
}

fn span_g(r: (f64, f64)) -> String {
    span(&fmt_g(r.0), &fmt_g(r.1), "–")
}

/// "Monday".
fn weekday(d: NaiveDate) -> String {
    d.format("%A").to_string()
}

/// "Nov 1".
fn short_day(d: NaiveDate) -> String {
    format!("{} {}", d.format("%b"), d.day())
}

// Daily targets

/// One planned session or other activity on a day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Training {
    pub name: String,
    pub sport: String,
    pub minutes: i64,
    pub intensity: Intensity,
    #[serde(default)]
    pub long: bool,
    #[serde(default)]
    pub race: bool,
}

/// Each day's planned training.
pub type TrainingByDay = BTreeMap<NaiveDate, Vec<Training>>;

/// The day's carbohydrate and protein targets.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DayTargets {
    pub day: NaiveDate,
    pub band: CarbBand,
    pub weight_kg: f64,
    pub carbs_g: (i64, i64),
    pub protein_g: (i64, i64),
    /// The day of a long session or brick of `LONG_DAY_MIN_MINUTES` or more, a race or its loading.
    pub long_day: bool,
    /// Why the band is what it is, for a note under the targets.
    pub reason: String,
    /// Carbohydrate during today's sessions, part of `carbs_g`.
    pub during_g: Option<(i64, i64)>,
    /// The under-fuelling rule raised the bottom of the day's carbohydrate range.
    pub raised: bool,
    /// The race is today.
    pub race_day: bool,
    /// The weight as the user reads it: "75 kg", or "165 lb" with miles.
    pub weight_words: String,
}

impl DayTargets {
    pub fn carbs_g_per_kg(&self) -> (f64, f64) {
        if self.raised { raised_carbs(&self.band) } else { (self.band.low, self.band.high) }
    }

    pub fn carbs_per_kg(&self) -> String {
        format!("{} g per kg", span_g(self.carbs_g_per_kg()))
    }

    /// The Fuelling card's badge on a long day: "Race day", "Carbohydrate loading" or "Long-session day".
    pub fn badge(&self) -> &'static str {
        if self.race_day {
            "Race day"
        } else if self.band.key == LOADING.key {
            "Carbohydrate loading"
        } else {
            "Long-session day"
        }
    }

    pub fn protein_per_kg(&self) -> String {
        format!("{:.1}–{:.1} g per kg", PROTEIN_G_PER_KG.0, PROTEIN_G_PER_KG.1)
    }
}

/// A band as the under-fuelling rule raises it: the bottom up by `RAISED_CARBS_G_PER_KG`, capped at the top.
pub fn raised_carbs(band: &CarbBand) -> (f64, f64) {
    ((band.low + RAISED_CARBS_G_PER_KG).min(band.high), band.high)
}

/// Grams for a range per kg, each to the nearest 10.
pub fn grams(per_kg: (f64, f64), weight_kg: f64) -> (i64, i64) {
    (round_step(per_kg.0 * weight_kg, 10), round_step(per_kg.1 * weight_kg, 10))
}

/// A long session or brick long enough to make its day a long-session day.
pub fn raises_carbs(t: &Training) -> bool {
    t.long && t.minutes >= LONG_DAY_MIN_MINUTES
}

/// A race long enough for carbohydrate loading the days before it.
pub fn loads_for(t: &Training) -> bool {
    t.race && t.minutes > LOADING_FROM_MINUTES
}

fn on(training: &TrainingByDay, day: NaiveDate) -> &[Training] {
    training.get(&day).map(Vec::as_slice).unwrap_or(&[])
}

/// The race in the next `LOADING_DAYS` days that `day` loads for.
fn loading_race(training: &TrainingByDay, day: NaiveDate) -> Option<(NaiveDate, &Training)> {
    (1..=LOADING_DAYS).find_map(|ahead| {
        let date = day + Duration::days(ahead);
        on(training, date).iter().find(|t| loads_for(t)).map(|t| (date, t))
    })
}

/// The day's band from its minutes of training: under 1 h, about 1 h (to 90 min), 1–4 h, over 4 h.
pub fn carb_band(today: &[Training]) -> CarbBand {
    let minutes: i64 = today.iter().map(|t| t.minutes).sum();
    if minutes > VERY_HIGH_MIN_MINUTES {
        VERY_HIGH
    } else if minutes < REST_MAX_MINUTES {
        REST
    } else if minutes <= MODERATE_MAX_MINUTES {
        MODERATE
    } else {
        HIGH
    }
}

/// A session's name inside a sentence: its first letter lower-cased, unless it starts with an acronym ("FTP").
fn long_name(t: &Training) -> String {
    let mut chars = t.name.chars();
    let first = chars.next();
    let second = chars.next();
    match first {
        Some(c) if c.is_uppercase() && !second.is_some_and(char::is_uppercase) => {
            c.to_lowercase().chain(t.name.chars().skip(1)).collect()
        }
        _ => t.name.clone(),
    }
}

/// The day's targets. `raised` (the under-fuelling rule) raises the bottom of the carbohydrate range a little.
pub fn day_targets(
    training: &TrainingByDay,
    day: NaiveDate,
    weight_kg: f64,
    settings: Option<&Settings>,
    raised: bool,
) -> DayTargets {
    let today = on(training, day);
    let mut band = carb_band(today);
    let long_today = today.iter().find(|t| raises_carbs(t));
    let mut long_day = long_today.is_some();
    let race_today = today.iter().find(|t| t.race);
    let loading = if race_today.is_none() { loading_race(training, day) } else { None };
    let mut reason = if let Some((date, _)) = loading {
        band = LOADING;
        long_day = true;
        let when = if date == day + Duration::days(1) { "tomorrow".to_string() } else { weekday(date) };
        format!(
            "Carbohydrate loading for {when}'s race: {}–{} g per kg in the {LOADING_DAYS} days before it.",
            fmt_g(band.low),
            fmt_g(band.high)
        )
    } else if let Some(race) = race_today {
        long_day = long_day || race.minutes > LOADING_FROM_MINUTES;
        format!("Race day: {} g per kg 1–4 h before the start, then fuel during the race.", span_g(PRE_RACE_G_PER_KG))
    } else if let Some(t) = long_today {
        format!("Today's {} raises carbohydrate to {}–{} g per kg.", long_name(t), fmt_g(band.low), fmt_g(band.high))
    } else {
        String::new()
    };
    if raised {
        reason = if reason.is_empty() { RAISED_NOTE.to_string() } else { format!("{reason} {RAISED_NOTE}") };
    }
    let during: Vec<(i64, i64)> = today
        .iter()
        .filter(|t| t.sport != "other")
        .filter_map(|t| session_fuelling(t.minutes, Some(weight_kg), settings, false).carbs_total_g)
        .collect();
    let per_kg = if raised { raised_carbs(&band) } else { (band.low, band.high) };
    DayTargets {
        day,
        weight_kg,
        carbs_g: grams(per_kg, weight_kg),
        protein_g: grams(PROTEIN_G_PER_KG, weight_kg),
        long_day,
        reason,
        during_g: (!during.is_empty()).then(|| (during.iter().map(|g| g.0).sum(), during.iter().map(|g| g.1).sum())),
        raised,
        race_day: race_today.is_some(),
        weight_words: weight_words(weight_kg, settings),
        band,
    }
}

/// A body weight in the user's unit, to the kilogram or pound: "75 kg", or "165 lb" with miles.
pub fn weight_words(weight_kg: f64, settings: Option<&Settings>) -> String {
    match settings {
        None => format!("{weight_kg:.0} kg"),
        Some(s) => format!("{:.0} {}", s.weight_shown(weight_kg), s.weight_unit()),
    }
}

/// The pre-race meal's carbohydrate, 1–4 h before the start.
pub fn pre_race_g(weight_kg: f64) -> (i64, i64) {
    grams(PRE_RACE_G_PER_KG, weight_kg)
}

/// A note for an ordinary day about the next long session within `days_ahead`, when its day's band is above today's:
/// "Saturday's long ride raises carbohydrate to 6–10 g per kg."
pub fn next_long_note(training: &TrainingByDay, day: NaiveDate, days_ahead: i64) -> String {
    let today = carb_band(on(training, day));
    for ahead in 1..=days_ahead {
        let date = day + Duration::days(ahead);
        let Some(t) = on(training, date).iter().find(|t| raises_carbs(t)) else {
            continue;
        };
        let band = carb_band(on(training, date));
        if band.low <= today.low && band.high <= today.high {
            return String::new();
        }
        let when = if ahead == 1 { "Tomorrow".to_string() } else { weekday(date) };
        return format!(
            "{when}'s {} raises carbohydrate to {}–{} g per kg.",
            long_name(t),
            fmt_g(band.low),
            fmt_g(band.high)
        );
    }
    String::new()
}

// During sessions

/// Fuelling during one session.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionFuelling {
    pub minutes: i64,
    /// `None`: water is enough.
    pub carbs_per_hour_g: Option<(i64, i64)>,
    pub carbs_total_g: Option<(i64, i64)>,
    pub fluid_ml_per_hour: (i64, i64),
    /// From the user's sweat test.
    pub personal_fluid: bool,
    /// `None`: the session is too short to need it.
    pub sodium_mg_per_hour: Option<(i64, i64)>,
    /// An hour of it feels as hot as the heat limit: more to drink, sodium from an hour.
    pub hot: bool,
}

impl SessionFuelling {
    /// " Take about 300–600 mg of sodium an hour, from drinks or salt tabs; more if you're a salty sweater."
    pub fn sodium(&self) -> String {
        match self.sodium_mg_per_hour {
            None => String::new(),
            Some(r) => format!(
                " Take about {} mg of sodium an hour, from drinks or salt tabs; more if you're a salty sweater.",
                span_i(r, "–")
            ),
        }
    }

    /// Whether Session details shows its Fuelling card: sessions over 90 minutes, and in heat from an hour.
    pub fn card(&self) -> bool {
        self.minutes > FUELLING_CARD_MINUTES || (self.hot && self.minutes >= HOT_SODIUM_FROM_MINUTES)
    }

    pub fn heat(&self) -> &'static str {
        if self.hot { " It's hot: drink from the start, and expect to go slower at the same effort." } else { "" }
    }

    pub fn summary(&self) -> String {
        match self.carbs_per_hour_g {
            None => "Under 1 h: water is enough".into(),
            Some(r) => format!("{} g carbohydrate an hour", span_i(r, "–")),
        }
    }

    fn drink(&self) -> String {
        let sweat = if self.personal_fluid { ", from your sweat test" } else { "" };
        format!("about {} ml an hour{sweat}", span_i(self.fluid_ml_per_hour, "–"))
    }

    fn total(&self) -> String {
        span_i(self.carbs_total_g.unwrap_or((0, 0)), "–")
    }

    /// The sentence under a session's fuelling: when to start and how much to drink.
    pub fn detail(&self) -> String {
        let drink = format!("drink {}", self.drink());
        match self.carbs_per_hour_g {
            None => format!("Water is enough; {drink}.{}{}", self.sodium(), self.heat()),
            Some(r) => {
                let mix = if r.1 > 60 { " Above 60 g an hour, use a glucose and fructose mix." } else { "" };
                format!(
                    "{}, {} g in all. Start in the first {START_FUELLING_BY_MINUTES} minutes and {drink}.{mix}{}{}",
                    self.summary(),
                    self.total(),
                    self.sodium(),
                    self.heat()
                )
            }
        }
    }

    /// Today's fuel box, in bold: "60–90 g carbohydrate an hour, 180–270 g in all."
    pub fn headline(&self) -> String {
        match self.carbs_per_hour_g {
            None => "Water is enough.".into(),
            Some(_) => format!("{}, {} g in all.", self.summary(), self.total()),
        }
    }

    /// Today's fuel box, after the headline: when to start and how much to drink.
    pub fn advice(&self) -> String {
        match self.carbs_per_hour_g {
            None => format!("Drink {}.", self.drink()),
            Some(_) => {
                format!("Start in the first {START_FUELLING_BY_MINUTES} minutes and keep drinking, {}.", self.drink())
            }
        }
    }
}

/// Fluids an hour, and whether they come from the user's sweat test.
pub fn fluid_range(minutes: i64, weight_kg: Option<f64>, settings: Option<&Settings>, hot: bool) -> ((i64, i64), bool) {
    let test = settings.and_then(|s| s.sweat_test);
    let (Some(test), Some(weight_kg)) = (test, weight_kg) else {
        return (if hot { HOT_FLUID_ML_PER_HOUR } else { FLUID_ML_PER_HOUR }, false);
    };
    if minutes <= 0 {
        return (if hot { HOT_FLUID_ML_PER_HOUR } else { FLUID_ML_PER_HOUR }, false);
    }
    let sweat = test.litres_per_hour() * 1000.0;
    let hours = minutes as f64 / 60.0;
    // Drink enough that the session's loss stays under 2% of body weight, and no more than is sweated.
    let low = (sweat - MAX_LOSS_SHARE * weight_kg * 1000.0 / hours).max(0.0);
    let (low, high) = (round_step(low, 50), round_step(sweat, 50).max(50));
    ((low.min(high), high), true)
}

/// Fuelling during a session of `minutes`; `hot` when an hour of it feels as hot as the heat limit.
pub fn session_fuelling(
    minutes: i64,
    weight_kg: Option<f64>,
    settings: Option<&Settings>,
    hot: bool,
) -> SessionFuelling {
    let (fluid, personal) = fluid_range(minutes, weight_kg, settings, hot);
    let sodium = if hot && minutes >= HOT_SODIUM_FROM_MINUTES {
        Some(HOT_SODIUM_MG_PER_HOUR)
    } else {
        (minutes > SODIUM_FROM_MINUTES).then_some(SODIUM_MG_PER_HOUR)
    };
    let mut f = SessionFuelling {
        minutes,
        carbs_per_hour_g: None,
        carbs_total_g: None,
        fluid_ml_per_hour: fluid,
        personal_fluid: personal,
        sodium_mg_per_hour: sodium,
        hot,
    };
    if minutes >= WATER_ONLY_MINUTES {
        let per_hour = if minutes > LONG_CARBS_FROM_MINUTES { LONG_CARBS_PER_HOUR } else { CARBS_PER_HOUR };
        let hours = minutes as f64 / 60.0;
        f.carbs_per_hour_g = Some(per_hour);
        f.carbs_total_g = Some((round_step(per_hour.0 as f64 * hours, 10), round_step(per_hour.1 as f64 * hours, 10)));
    }
    f
}

/// The fuelling line sent with a workout to the watch.
pub fn workout_note(minutes: i64, weight_kg: Option<f64>, settings: Option<&Settings>) -> String {
    let f = session_fuelling(minutes, weight_kg, settings, false);
    let drink = span_i(f.fluid_ml_per_hour, "-");
    let Some(per_hour) = f.carbs_per_hour_g else {
        return format!("Fuel: water is enough. Drink about {drink} ml an hour.");
    };
    let salt =
        f.sodium_mg_per_hour.map(|s| format!(" Sodium about {} mg an hour.", span_i(s, "-"))).unwrap_or_default();
    format!(
        "Fuel: {} g carbs an hour ({} g in all), from {START_FUELLING_BY_MINUTES} min in. Drink about {drink} ml an \
         hour.{salt}",
        span_i(per_hour, "-"),
        span_i(f.carbs_total_g.unwrap_or((0, 0)), "-"),
    )
}

// Weight

/// One day of nutrition from one source. Fields the source didn't send are `None`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NutritionDay {
    pub day: NaiveDate,
    #[serde(default)]
    pub calories_kcal: Option<f64>,
    #[serde(default)]
    pub carbohydrate_g: Option<f64>,
    #[serde(default)]
    pub protein_g: Option<f64>,
    #[serde(default)]
    pub fat_g: Option<f64>,
    #[serde(default)]
    pub weight_kg: Option<f64>,
    #[serde(default)]
    pub expenditure_kcal: Option<f64>,
    #[serde(default)]
    pub trend_weight_kg: Option<f64>,
}

/// A value by local date.
pub type ByDay = BTreeMap<NaiveDate, f64>;

/// The trend weight per day: the source's trend where it sent one, otherwise the average of the last 7 days'
/// weigh-ins, leaving out any more than `OUTLIER_SHARE` from their median. A day gets a trend only when there is a
/// weigh-in in the 7 days up to it.
pub fn weight_trend(days: &[NutritionDay]) -> ByDay {
    let mut weighed = BTreeMap::new();
    let mut given = BTreeMap::new();
    for d in days {
        if let Some(w) = d.weight_kg {
            weighed.insert(d.day, w);
        }
        if let Some(w) = d.trend_weight_kg {
            given.insert(d.day, w);
        }
    }
    let (Some(first), Some(last)) =
        (weighed.keys().chain(given.keys()).min().copied(), weighed.keys().chain(given.keys()).max().copied())
    else {
        return ByDay::new();
    };
    let mut trend = ByDay::new();
    let mut day = first;
    while day <= last {
        if let Some(&w) = given.get(&day) {
            trend.insert(day, w);
        } else {
            let recent: Vec<f64> =
                (0..TREND_DAYS).filter_map(|i| weighed.get(&(day - Duration::days(i))).copied()).collect();
            let recent = without_outliers(recent);
            if !recent.is_empty() {
                trend.insert(day, recent.iter().sum::<f64>() / recent.len() as f64);
            }
        }
        day += Duration::days(1);
    }
    trend
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let n = sorted.len();
    if n % 2 == 1 { sorted[n / 2] } else { (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0 }
}

/// The weigh-ins within `OUTLIER_SHARE` of their median.
fn without_outliers(weights: Vec<f64>) -> Vec<f64> {
    if weights.len() < 3 {
        return weights;
    }
    let middle = median(&weights);
    weights.into_iter().filter(|w| (w - middle).abs() <= OUTLIER_SHARE * middle).collect()
}

fn plausible_weight(kg: f64) -> bool {
    (BODY_WEIGHT_KG.0..=BODY_WEIGHT_KG.1).contains(&kg)
}

/// The weight targets use: the latest trend weight from the last 2 weeks (one decimal), otherwise the one in Settings.
pub fn current_weight(trend: &ByDay, settings: &Settings, today: NaiveDate) -> Option<f64> {
    let from = today - Duration::days(RECENT_WEIGHT_DAYS);
    trend
        .range(from..=today)
        .rev()
        .find(|(_, w)| plausible_weight(**w))
        .map(|(_, w)| round_to(*w, 1))
        .or(settings.body_weight_kg)
}

/// (from, to) kg when the trend fell more than `share` a week in each of the last `weeks` weeks.
pub fn fast_loss(trend: &ByDay, today: NaiveDate, share: f64, weeks: i64) -> Option<(f64, f64)> {
    let end = *trend.range(..=today).next_back()?.0;
    let points: Vec<NaiveDate> = (0..=weeks).rev().map(|i| end - Duration::days(7 * i)).collect();
    let values: Vec<f64> = points.iter().map(|p| trend.get(p).copied()).collect::<Option<_>>()?;
    if values.windows(2).any(|w| w[1] > w[0] * (1.0 - share)) {
        return None;
    }
    Some((values[0], values[values.len() - 1]))
}

// Energy

/// Resting energy a day, with daily living, when no source sends expenditure.
pub fn resting_estimate(weight_kg: f64, body_fat_percent: Option<f64>) -> f64 {
    let resting = match body_fat_percent {
        Some(fat) => CUNNINGHAM.0 + CUNNINGHAM.1 * weight_kg * (1.0 - fat / 100.0),
        None => RESTING_KCAL_PER_KG * weight_kg,
    };
    resting * DAILY_LIVING
}

/// A day's intake against its expenditure.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EnergyDay {
    pub day: NaiveDate,
    pub intake: f64,
    pub expenditure: f64,
    /// The source's expenditure (MacroFactor), not the estimate.
    pub from_source: bool,
    /// Calories of synced activities.
    pub training: f64,
    /// A balance under this is "well under".
    pub limit: f64,
}

impl EnergyDay {
    pub fn balance(&self) -> f64 {
        self.intake - self.expenditure
    }

    pub fn low(&self) -> bool {
        self.balance() < self.limit
    }
}

/// Each day with intake, against the source's expenditure or else the resting estimate plus training.
pub fn energy_days(
    days: &[NutritionDay],
    training_kcal: &ByDay,
    trend: &ByDay,
    settings: &Settings,
) -> BTreeMap<NaiveDate, EnergyDay> {
    let limit = -settings.adaptation.low_balance_kcal;
    let mut out = BTreeMap::new();
    for d in days {
        let Some(intake) = d.calories_kcal else { continue };
        let training = training_kcal.get(&d.day).copied().unwrap_or(0.0);
        let (expenditure, from_source) = match d.expenditure_kcal {
            Some(e) => (e, true),
            None => {
                let weight =
                    trend.get(&d.day).copied().filter(|w| *w != 0.0).or_else(|| current_weight(trend, settings, d.day));
                let Some(weight) = weight else { continue };
                (resting_estimate(weight, settings.body_fat_percent) + training, false)
            }
        };
        out.insert(d.day, EnergyDay { day: d.day, intake, expenditure, from_source, training, limit });
    }
    out
}

/// The 7 days ending `last`: the days with intake logged, and those of them well under expenditure.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LowIntake {
    pub last: NaiveDate,
    pub logged: Vec<NaiveDate>,
    pub low: Vec<NaiveDate>,
}

impl LowIntake {
    /// "3 of the last 7 days", or with days missing "3 of the 5 days logged in the last 7".
    pub fn share(&self) -> String {
        let (n, m) = (self.low.len(), self.logged.len());
        if m == 7 { format!("{n} of the last 7 days") } else { format!("{n} of the {m} days logged in the last 7") }
    }

    /// For the rule's reason, which names its days: "3 of the 7 days to Feb 15 (Feb 10, 12 and 14)". `None` without
    /// a low day.
    pub fn dated(&self) -> Option<String> {
        let (first, last) = (*self.low.first()?, *self.low.last()?);
        let to = short_day(self.last);
        let m = self.logged.len();
        let days = if m == 7 { format!("7 days to {to}") } else { format!("{m} days logged in the 7 to {to}") };
        let which = if self.low.len() > 2 && (last - first).num_days() == self.low.len() as i64 - 1 {
            format!("{} – {}", short_day(first), short_day(last))
        } else {
            join_days(&self.low)
        };
        Some(format!("{} of the {days} ({which})", self.low.len()))
    }
}

/// "Feb 10, 12 and 14", or across months "Jan 30, Feb 2 and 4".
pub fn join_days(days: &[NaiveDate]) -> String {
    let mut parts = Vec::new();
    let mut month = None;
    for d in days {
        parts.push(if Some(d.month()) != month { short_day(*d) } else { d.day().to_string() });
        month = Some(d.month());
    }
    match parts.split_last() {
        None => String::new(),
        Some((only, [])) => only.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

/// The 7 days ending `last`. Only days with intake logged count: a day with nothing logged is neither low nor fine.
pub fn low_intake(energy: &BTreeMap<NaiveDate, EnergyDay>, last: NaiveDate) -> LowIntake {
    let logged: Vec<NaiveDate> =
        (0..7).rev().map(|i| last - Duration::days(i)).filter(|d| energy.contains_key(d)).collect();
    let low = logged.iter().copied().filter(|d| energy[d].low()).collect();
    LowIntake { last, logged, low }
}

/// The newest day with intake logged, when it is more than `STALE_INTAKE_DAYS` before today.
pub fn stale_since(rows: &[NutritionDay], today: NaiveDate) -> Option<NaiveDate> {
    let newest = rows.iter().filter(|r| r.calories_kcal.is_some() && r.day <= today).map(|r| r.day).max()?;
    (newest < today - Duration::days(STALE_INTAKE_DAYS)).then_some(newest)
}

/// Average (intake − training energy) per kg of fat-free mass over the 7 days to `last`; only with a body-fat
/// percentage.
pub fn energy_availability(
    energy: &BTreeMap<NaiveDate, EnergyDay>,
    weight_kg: Option<f64>,
    settings: &Settings,
    last: NaiveDate,
) -> Option<f64> {
    let (fat, weight) = (settings.body_fat_percent?, weight_kg?);
    let week: Vec<&EnergyDay> = (0..7).filter_map(|i| energy.get(&(last - Duration::days(i)))).collect();
    if week.is_empty() {
        return None;
    }
    let lean = weight * (1.0 - fat / 100.0);
    Some(week.iter().map(|e| e.intake - e.training).sum::<f64>() / week.len() as f64 / lean)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn general_format_matches_python() {
        for (x, s) in [
            (6.0, "6"),
            (6.5, "6.5"),
            (0.1, "0.1"),
            (12.0, "12"),
            (1.0 / 3.0, "0.333333"),
            (123456.0, "123456"),
            (1234567.0, "1.23457e+06"),
            (0.00001, "1e-05"),
            (-2.5, "-2.5"),
        ] {
            assert_eq!(fmt_g(x), s, "{x}");
        }
    }

    #[test]
    fn rounding_matches_python() {
        assert_eq!(round_step(125.0, 10), 120);
        assert_eq!(round_step(135.0, 10), 140);
        assert_eq!(round_to(72.25, 1), 72.2);
        assert_eq!(round_to(158.73, 1), 158.7);
    }
}
