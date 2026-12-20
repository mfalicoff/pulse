//! The day and score endpoints (`/api/v1/days/{date}…`): everything one day's scores need, read once through the
//! repositories, and the scores computed from it, so the app computes nothing. The rules are in
//! `docs/pulse/scoring.md`; this module only gathers the inputs and calls the pure score functions:
//!
//! - each activity's training stress ([`load::activity_stress`] against the zones in force on its date), and each
//!   day's strain from it and the steps outside the activities ([`strain`]);
//! - the sleep history and each night's score and need ([`sleep`]), with the day before's strain;
//! - each morning's recovery ([`recovery`]) from Garmin's HRV, resting heart rate and stress, the night's sleep (Garmin's
//!   or the phone's), the night's need, the check-in's illness and the day before's energy deficit;
//! - the day's Fuel ([`fuel`]) from the phone's food entries or MacroFactor's daily totals;
//! - muscle readiness ([`muscle_readiness`]) from the strength sessions' sets, runs and rides, and each day's recovery
//!   context;
//! - training load ([`load::load_series`]).
//!
//! HRV is Garmin's only: Garmin sends rMSSD, which recovery takes as ln(rMSSD) against its own baseline, and phone HRV
//! (HealthKit's SDNN) is on another scale, so it isn't mixed into that baseline. Nothing is logged here but what ran.

pub mod handlers;
pub mod ranges;

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Days, NaiveDate, NaiveTime, TimeDelta};
use sqlx::AnyPool;

use crate::activities::{self, ActivitiesError, Activity};
use crate::activity_files::{self, StoreError};
use crate::check_ins::{self, CheckInError, StoredCheckIn};
use crate::exercises::{ExerciseError, Muscle, Resolver, Role};
use crate::fuel::{self, FoodEntry, Fuel, FuelInputs, Intake};
use crate::garmin::store::{self as garmin_store, GarminDay};
use crate::health_samples::{self, Kind, SampleError, StoredSample, Values};
use crate::load::{self, ActivityLoad, Intensity, LoadDay, Stress};
use crate::load_state;
use crate::macrofactor::{self, NutritionDayRow, SetRow, Zone};
use crate::muscle_calibration::{self, CalibrationError};
use crate::muscle_readiness::{self as mr, Cardio, DayContext, MuscleReadiness, WorkSet};
use crate::nutrition::{self, EnergyDay, NutritionDay, Training, TrainingByDay};
use crate::readiness::{self, HealthDay};
use crate::recovery::{self, Recovery};
use crate::routines::{self, Routine, RoutineError};
use crate::scope::UserScope;
use crate::sleep::{self, History, SleepScore};
use crate::strain::{self, ActivityPart, StepCount, Strain};
use crate::strength::{self, Link, StrengthSession};
use crate::workout_metrics::{self, WorkoutMetrics};
use crate::zones::repo::{self as zones_repo, Version, ZonesError};
use crate::zones::{DistanceUnit, Setup, ThresholdName, ZoneKind};

/// How far back the inputs are read: the sleep baseline's 60 nights and recovery's 28 behind the oldest day shown,
/// and enough days for fitness (a 42-day average) to settle.
pub const LOOKBACK_DAYS: i64 = 120;
/// How far back strength sessions, runs and rides load the muscles, and rank the next routine.
pub const MUSCLE_DAYS: i64 = strength::HISTORY_DAYS;
/// The weekly hard sets per muscle group that suit growth.
pub const GROWTH_SETS: (f64, f64) = (10.0, 20.0);
/// The readiness a muscle is ready at.
pub const READY: f64 = 80.0;
/// A muscle under this needs rest.
pub const REST: f64 = 40.0;

const HOUR_MS: f64 = 3_600_000.0;

/// Why reading a day's inputs failed. No variant carries a value, so each can be logged as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DaysError {
    #[error("the database refused the query or could not be reached")]
    Database,
    #[error("stored data could not be read")]
    Corrupt,
}

impl From<sqlx::Error> for DaysError {
    fn from(_: sqlx::Error) -> Self {
        DaysError::Database
    }
}

impl From<ActivitiesError> for DaysError {
    fn from(e: ActivitiesError) -> Self {
        match e {
            ActivitiesError::Database(_) => DaysError::Database,
            ActivitiesError::Corrupt => DaysError::Corrupt,
        }
    }
}

impl From<SampleError> for DaysError {
    fn from(e: SampleError) -> Self {
        match e {
            SampleError::Database(_) => DaysError::Database,
            SampleError::Corrupt => DaysError::Corrupt,
        }
    }
}

impl From<CheckInError> for DaysError {
    fn from(_: CheckInError) -> Self {
        DaysError::Database
    }
}

impl From<ZonesError> for DaysError {
    fn from(_: ZonesError) -> Self {
        DaysError::Database
    }
}

impl From<RoutineError> for DaysError {
    fn from(_: RoutineError) -> Self {
        DaysError::Database
    }
}

impl From<ExerciseError> for DaysError {
    fn from(_: ExerciseError) -> Self {
        DaysError::Database
    }
}

impl From<CalibrationError> for DaysError {
    fn from(e: CalibrationError) -> Self {
        match e {
            CalibrationError::Database(_) => DaysError::Database,
            CalibrationError::Corrupt => DaysError::Corrupt,
        }
    }
}

impl From<StoreError> for DaysError {
    fn from(_: StoreError) -> Self {
        DaysError::Corrupt
    }
}

/// What an activity's recording adds beyond its summary: from its FIT file and the zones in force on its date.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recorded {
    /// Total descent, metres.
    pub descent_m: Option<f64>,
    /// Minutes at zone 3 or above: power zones for a ride with power, else the sport's heart rate zones.
    pub hard_minutes: Option<f64>,
    /// Seconds in each heart rate zone, by zone number.
    pub heart_rate_zones: BTreeMap<u8, i64>,
}

/// Everything the day's scores are computed from, read once.
pub struct Inputs {
    /// The day asked for, a local date.
    pub date: NaiveDate,
    pub zone: Zone,
    /// The moment the day is scored at: now, or the end of the date when it is over.
    pub now: i64,
    /// The user's local date now.
    pub today: NaiveDate,
    /// The first date read.
    pub from: NaiveDate,
    pub garmin: Vec<GarminDay>,
    pub sleep_samples: Vec<StoredSample>,
    pub step_samples: Vec<StoredSample>,
    pub food_samples: Vec<StoredSample>,
    pub weight_samples: Vec<StoredSample>,
    /// One per real session, merged from every source, in start order.
    pub activities: Vec<Activity>,
    pub check_ins: BTreeMap<NaiveDate, StoredCheckIn>,
    pub zones: Vec<Version>,
    pub nutrition: Vec<NutritionDayRow>,
    pub links: Vec<Link>,
    pub routines: Vec<Routine>,
    pub sets: Vec<SetRow>,
    pub resolver: Resolver,
    /// By activity id, for the activities with a stored recording that the scores read (the date's, and the runs and
    /// rides that load the muscles).
    pub recorded: BTreeMap<String, Recorded>,
    /// When the last Garmin sync finished.
    pub synced_at: Option<i64>,
    /// The user's learned half-life factors by muscle ([`crate::muscle_calibration`]).
    pub half_life_factors: BTreeMap<Muscle, f64>,
}

fn ymd(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

fn parse_date(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()
}

/// The instant local midnight starts `d` in `zone`, Unix milliseconds.
pub fn day_start(zone: &Zone, d: NaiveDate) -> i64 {
    let midnight = d.and_time(NaiveTime::MIN);
    zone.instant(midnight).map_or_else(|| midnight.and_utc().timestamp_millis(), |(t, _)| t.timestamp_millis())
}

/// The local date of the instant `ms` in `zone`.
pub fn local_date(zone: &Zone, ms: i64) -> NaiveDate {
    let at = DateTime::from_timestamp_millis(ms).unwrap_or_default();
    zone.local(at).date()
}

/// Reads everything the scores of `date` need, for `user`, with `now_ms` the current time.
pub async fn load(
    pool: &AnyPool,
    user: &UserScope,
    date: NaiveDate,
    zone: Zone,
    now_ms: i64,
) -> Result<Inputs, DaysError> {
    load_span(pool, user, date, zone, now_ms, 1).await
}

/// Reads everything the scores of the `days` days ending on `date` need: [`LOOKBACK_DAYS`] behind the oldest of them,
/// and the recordings of every activity among them (their time in heart rate zones).
pub async fn load_span(
    pool: &AnyPool,
    user: &UserScope,
    date: NaiveDate,
    zone: Zone,
    now_ms: i64,
    days: i64,
) -> Result<Inputs, DaysError> {
    let today = local_date(&zone, now_ms);
    let end_of_date = day_start(&zone, date + TimeDelta::days(1));
    let now = now_ms.min(end_of_date);
    let shown_from = date - TimeDelta::days(days.max(1) - 1);
    let from = shown_from - TimeDelta::days(LOOKBACK_DAYS);

    let garmin = garmin_store::days(pool, user, &ymd(from), &ymd(date)).await?;
    // Samples by their start: a night ending on `from` starts the day before; two days of slack either way cover any
    // UTC offset.
    let window = (day_start(&zone, from - TimeDelta::days(2)), day_start(&zone, date + TimeDelta::days(2)));
    let in_range = |samples: Vec<StoredSample>| -> Vec<StoredSample> {
        samples
            .into_iter()
            .filter(|s| parse_date(&s.local_date).is_some_and(|d| d >= from - TimeDelta::days(1) && d <= date))
            .collect()
    };
    let sleep_samples = in_range(health_samples::list(pool, user, Kind::Sleep, window.0, window.1).await?);
    let step_samples = in_range(health_samples::list(pool, user, Kind::Steps, window.0, window.1).await?);
    let food_samples = in_range(health_samples::list(pool, user, Kind::Nutrition, window.0, window.1).await?);
    let weight_samples = in_range(health_samples::list(pool, user, Kind::Weight, window.0, window.1).await?);
    let activities = activities::between(pool, user, from, date, &zone).await?;
    let check_ins = check_ins::list(pool, user, &ymd(date - TimeDelta::days(MUSCLE_DAYS + 1)), &ymd(date))
        .await?
        .into_iter()
        .filter_map(|c| parse_date(&c.local_date).map(|d| (d, c)))
        .collect();
    let zones = zones_repo::list(pool, user).await?;
    let nutrition = macrofactor::nutrition_days(pool, user, &ymd(from), &ymd(date)).await?;
    let links = strength::links(pool, user).await?;
    let routines = routines::list(pool, user).await?;
    // A day either side, as the merge reads: an imported workout can join a session on a padded date.
    let muscle_from = date - TimeDelta::days(MUSCLE_DAYS);
    let sets =
        macrofactor::sets(pool, user, &ymd(muscle_from - TimeDelta::days(1)), &ymd(date + TimeDelta::days(1))).await?;
    let resolver = Resolver::load(pool, user).await?;
    let synced_at = garmin_store::state(pool, user).await?.last_synced_at;
    let half_life_factors = muscle_calibration::factors(pool, user).await?;

    let mut recorded = BTreeMap::new();
    for a in &activities {
        let wanted = (a.local_date >= shown_from && a.local_date <= date)
            || (a.local_date >= muscle_from && matches!(a.sport.as_str(), "run" | "bike"));
        let Some((source, source_id)) = a.streams.as_ref().filter(|_| wanted) else { continue };
        let Some(stored) = activity_files::get(pool, user, &format!("{source}:{source_id}")).await? else { continue };
        let setups = setups_on(&zones, &workout_metrics::zones_date(&stored.parsed));
        let metrics = workout_metrics::compute(&stored.parsed, &setups, DistanceUnit::Km);
        let descent: Vec<f64> = stored.parsed.sessions.iter().filter_map(|s| s.descent_m).collect();
        recorded.insert(
            a.id.clone(),
            Recorded {
                descent_m: (!descent.is_empty()).then(|| descent.iter().sum()),
                hard_minutes: hard_minutes(&metrics),
                heart_rate_zones: heart_rate_zones(&metrics),
            },
        );
    }

    Ok(Inputs {
        date,
        zone,
        now,
        today,
        from,
        garmin,
        sleep_samples,
        step_samples,
        food_samples,
        weight_samples,
        activities,
        check_ins,
        zones,
        nutrition,
        links,
        routines,
        sets,
        resolver,
        recorded,
        synced_at,
        half_life_factors,
    })
}

fn is_heart_rate(kind: ZoneKind) -> bool {
    matches!(kind, ZoneKind::HeartRateRunning | ZoneKind::HeartRateCycling | ZoneKind::HeartRateOther)
}

fn hard_minutes(metrics: &WorkoutMetrics) -> Option<f64> {
    let pick = metrics
        .time_in_zones
        .iter()
        .find(|t| t.kind == ZoneKind::Power && t.total_s > 0)
        .or_else(|| metrics.time_in_zones.iter().find(|t| is_heart_rate(t.kind) && t.total_s > 0))?;
    Some(pick.zones.iter().filter(|z| z.zone.number >= 3).map(|z| z.seconds).sum::<i64>() as f64 / 60.0)
}

fn heart_rate_zones(metrics: &WorkoutMetrics) -> BTreeMap<u8, i64> {
    let mut out = BTreeMap::new();
    for t in metrics.time_in_zones.iter().filter(|t| is_heart_rate(t.kind)) {
        for z in &t.zones {
            *out.entry(z.zone.number).or_insert(0) += z.seconds;
        }
    }
    out
}

/// Each kind's set-up in force on `date` (`YYYY-MM-DD`): the latest version starting on or before it.
pub fn setups_on(versions: &[Version], date: &str) -> BTreeMap<ZoneKind, Setup> {
    let mut out = BTreeMap::new();
    for v in versions.iter().filter(|v| v.effective_from.as_str() <= date) {
        // Oldest first within a kind, so each ends on its latest.
        out.insert(v.kind, v.setup.clone());
    }
    out
}

fn threshold(setups: &BTreeMap<ZoneKind, Setup>, kind: ZoneKind, name: ThresholdName) -> Option<f64> {
    setups.get(&kind).and_then(|s| s.thresholds.get(name)).map(|t| t.value as f64).filter(|v| *v > 0.0)
}

/// The thresholds an activity of `sport` is scored against, from the zones in force.
fn thresholds(setups: &BTreeMap<ZoneKind, Setup>, sport: &str) -> load::Thresholds {
    let hr = match sport {
        "run" => ZoneKind::HeartRateRunning,
        "bike" => ZoneKind::HeartRateCycling,
        _ => ZoneKind::HeartRateOther,
    };
    load::Thresholds {
        ftp_w: threshold(setups, ZoneKind::Power, ThresholdName::FtpW),
        run_pace_s_per_km: threshold(setups, ZoneKind::RunPace, ThresholdName::ThresholdPaceSPerKm),
        swim_css_s_per_100m: threshold(setups, ZoneKind::SwimPace, ThresholdName::CssSPer100m),
        threshold_hr: threshold(setups, hr, ThresholdName::LthrBpm),
        resting_hr: threshold(setups, hr, ThresholdName::RestingHrBpm),
    }
}

/// An activity with its training stress.
#[derive(Debug, Clone)]
pub struct Scored {
    pub activity: Activity,
    pub stress: Stress,
    /// Unix milliseconds: its end.
    pub end_at: i64,
}

impl Scored {
    pub fn strain(&self, s: &strain::Settings) -> f64 {
        strain::from_tss(self.stress.tss, s)
    }
}

/// One activity's training stress, scored as the day's load scores it: from its summary, against the zones in force
/// on its date.
pub fn score_activity(a: &Activity, versions: &[Version]) -> Stress {
    let setups = setups_on(versions, &ymd(a.local_date));
    let al = ActivityLoad {
        sport: a.sport.clone(),
        type_key: a.type_key.value.clone(),
        name: a.name.as_ref().map(|n| n.value.clone()),
        duration_s: a.duration_s.value.max(0.0),
        distance_m: a.distance_m.as_ref().map(|d| d.value),
        avg_hr: a.avg_hr.as_ref().map(|d| d.value),
        avg_power: a.avg_power.as_ref().map(|d| d.value),
    };
    let effort = load::activity_effort(&al, &[]);
    load::activity_stress(&al, &thresholds(&setups, &a.sport), None, effort)
}

/// The scores, computed from the inputs.
pub struct Model<'a> {
    pub inputs: &'a Inputs,
    pub strain_settings: strain::Settings,
    pub sleep_settings: sleep::Settings,
    pub recovery_settings: recovery::Settings,
    pub nutrition_settings: nutrition::Settings,
    pub muscle_settings: mr::Settings,
    pub load_state_settings: load_state::Settings,
    pub thresholds: readiness::Thresholds,
    /// Every activity read, scored, in start order.
    pub scored: Vec<Scored>,
    /// Each day's strain, from the first date read to the date.
    pub strain: BTreeMap<NaiveDate, Strain>,
    /// Each day's stretches of steps (the phone's, else Garmin's day as one stretch).
    pub steps: BTreeMap<NaiveDate, Vec<StepCount>>,
    pub history: History,
    pub health: Vec<HealthDay>,
    pub nights: BTreeMap<NaiveDate, readiness::Night>,
    /// Each day's nutrition, the sources merged.
    pub nutrition: Vec<NutritionDay>,
    pub trend: nutrition::ByDay,
    pub energy: BTreeMap<NaiveDate, EnergyDay>,
    /// Each morning's recovery, for the days muscle readiness and the screens look back over.
    pub recovery: BTreeMap<NaiveDate, Recovery>,
}

impl<'a> Model<'a> {
    pub fn new(inputs: &'a Inputs) -> Model<'a> {
        let strain_settings = strain::Settings::default();
        let sleep_settings = sleep::Settings::default();
        let date = inputs.date;
        let zone = &inputs.zone;

        let scored: Vec<Scored> = inputs
            .activities
            .iter()
            .map(|a| Scored {
                activity: a.clone(),
                stress: score_activity(a, &inputs.zones),
                end_at: a.start_at.value + (a.duration_s.value.max(0.0) * 1000.0) as i64,
            })
            .collect();

        // Steps: the phone's stretches; on a day without them, Garmin's daily count as one stretch over the day (so far).
        let mut steps: BTreeMap<NaiveDate, Vec<StepCount>> = BTreeMap::new();
        for s in &inputs.step_samples {
            if let (Some(d), Some(count)) = (parse_date(&s.local_date), StepCount::from_sample(s)) {
                steps.entry(d).or_default().push(count);
            }
        }
        for g in &inputs.garmin {
            let (Some(d), Some(count)) = (parse_date(&g.local_date), g.steps) else { continue };
            if steps.contains_key(&d) {
                continue;
            }
            let start = day_start(zone, d);
            let end = day_start(zone, d + TimeDelta::days(1)).min(inputs.now.max(start + 1));
            steps.insert(d, vec![StepCount { start, end, count: count as f64 }]);
        }

        let mut strain_by_day = BTreeMap::new();
        let mut d = inputs.from;
        while d <= date {
            let today: Vec<&Scored> = scored.iter().filter(|s| s.activity.local_date == d).collect();
            let windows: Vec<(i64, i64)> = today.iter().map(|s| (s.activity.start_at.value, s.end_at)).collect();
            let day = strain::Day {
                activities: today
                    .iter()
                    .map(|s| ActivityPart { id: s.activity.id.clone(), tss: s.stress.tss })
                    .collect(),
                steps: steps.get(&d).and_then(|st| strain::steps_outside(st, &windows)),
            };
            strain_by_day.insert(d, strain::strain(&day, &strain_settings));
            d += TimeDelta::days(1);
        }

        let strain_values: BTreeMap<NaiveDate, f64> = strain_by_day.iter().map(|(d, s)| (*d, s.strain)).collect();
        let history = History::from_sources(&inputs.garmin, &inputs.sleep_samples, strain_values, &sleep_settings);

        // Recovery's history: Garmin's HRV, resting heart rate, body battery and stress, and each night's sleep from
        // the sleep history (Garmin's night, else the phone's).
        let mut by_date: BTreeMap<NaiveDate, HealthDay> = BTreeMap::new();
        for g in &inputs.garmin {
            let Some(d) = parse_date(&g.local_date) else { continue };
            let mut h = HealthDay::new("garmin", d);
            h.hrv_ms = g.hrv_ms;
            h.resting_hr = g.resting_hr.map(|v| v as f64);
            h.body_battery_high = g.body_battery_high.map(|v| v as f64);
            h.stress_avg = g.stress_avg.map(|v| v as f64);
            by_date.insert(d, h);
        }
        for (d, n) in &history.nights {
            by_date.entry(*d).or_insert_with(|| HealthDay::new("phone", *d)).sleep_seconds = Some(n.asleep_s);
        }
        let health: Vec<HealthDay> = by_date.into_values().collect();
        let nights = readiness::nights(&health);

        // Nutrition by day: MacroFactor's daily row, the phone's food totals where MacroFactor has no intake, and the
        // phone's weigh-ins where it has no weight.
        let mut food: BTreeMap<NaiveDate, Vec<FoodEntry>> = BTreeMap::new();
        for s in &inputs.food_samples {
            if let (Some(d), Some(e)) = (parse_date(&s.local_date), FoodEntry::from_sample(s)) {
                food.entry(d).or_default().push(e);
            }
        }
        let mut weighed: BTreeMap<NaiveDate, f64> = BTreeMap::new();
        for s in &inputs.weight_samples {
            if let (Some(d), Values::Weight(w)) = (parse_date(&s.local_date), &s.values) {
                weighed.insert(d, w.kg);
            }
        }
        let mut nutrition_by_day: BTreeMap<NaiveDate, NutritionDay> = BTreeMap::new();
        for row in &inputs.nutrition {
            let Some(d) = parse_date(&row.local_date) else { continue };
            let n = nutrition_by_day.entry(d).or_insert_with(|| NutritionDay { day: d, ..NutritionDay::default() });
            n.calories_kcal = n.calories_kcal.or(row.calories_kcal);
            n.protein_g = n.protein_g.or(row.protein_g);
            n.carbohydrate_g = n.carbohydrate_g.or(row.carbohydrate_g);
            n.fat_g = n.fat_g.or(row.fat_g);
            n.weight_kg = n.weight_kg.or(row.weight_kg);
            n.expenditure_kcal = n.expenditure_kcal.or(row.expenditure_kcal);
            n.trend_weight_kg = n.trend_weight_kg.or(row.trend_weight_kg);
        }
        for (d, entries) in &food {
            let intake = Intake::of(entries);
            let n = nutrition_by_day.entry(*d).or_insert_with(|| NutritionDay { day: *d, ..NutritionDay::default() });
            if n.calories_kcal.is_none() && n.protein_g.is_none() && n.carbohydrate_g.is_none() {
                n.calories_kcal = intake.energy_kcal;
                n.protein_g = intake.protein_g;
                n.carbohydrate_g = intake.carbohydrate_g;
            }
        }
        for (d, kg) in &weighed {
            let n = nutrition_by_day.entry(*d).or_insert_with(|| NutritionDay { day: *d, ..NutritionDay::default() });
            n.weight_kg = n.weight_kg.or(Some(*kg));
        }
        let nutrition_days: Vec<NutritionDay> = nutrition_by_day.into_values().collect();
        let nutrition_settings = nutrition::Settings::default();
        let trend = nutrition::weight_trend(&nutrition_days);
        let mut training_kcal = nutrition::ByDay::new();
        for s in &scored {
            if let Some(c) = &s.activity.calories {
                *training_kcal.entry(s.activity.local_date).or_insert(0.0) += c.value;
            }
        }
        // Only days that are over: today's intake so far isn't a deficit.
        let complete: Vec<NutritionDay> = nutrition_days.iter().filter(|n| n.day < inputs.today).cloned().collect();
        let energy = nutrition::energy_days(&complete, &training_kcal, &trend, &nutrition_settings);

        let mut model = Model {
            inputs,
            strain_settings,
            sleep_settings,
            recovery_settings: recovery::Settings::default(),
            nutrition_settings,
            muscle_settings: mr::Settings {
                half_life_factors: inputs.half_life_factors.clone(),
                ..mr::Settings::default()
            },
            load_state_settings: load_state::Settings::default(),
            thresholds: readiness::Thresholds::default(),
            scored,
            strain: strain_by_day,
            steps,
            history,
            health,
            nights,
            nutrition: nutrition_days,
            trend,
            energy,
            recovery: BTreeMap::new(),
        };
        let mut d = date - TimeDelta::days(MUSCLE_DAYS);
        while d <= date {
            let r = model.recovery_on(d);
            model.recovery.insert(d, r);
            d += TimeDelta::days(1);
        }
        model
    }

    /// The morning of `d`'s recovery.
    fn recovery_on(&self, d: NaiveDate) -> Recovery {
        let need = sleep::need(d, &self.history, &self.sleep_settings);
        let ill = self.inputs.check_ins.get(&d).is_some_and(|c| c.check_in.ill);
        let energy_deficit = self
            .energy
            .get(&(d - TimeDelta::days(1)))
            .filter(|e| e.expenditure > 0.0)
            .map(|e| (e.expenditure - e.intake) / e.expenditure);
        let cx = recovery::Context { sleep_need_seconds: Some(need.total_s), ill, energy_deficit };
        recovery::recovery(d, &self.health, &self.thresholds, &self.recovery_settings, &cx)
    }

    pub fn recovery(&self, d: NaiveDate) -> Recovery {
        self.recovery.get(&d).cloned().unwrap_or_else(|| self.recovery_on(d))
    }

    /// The date's strain target, from its recovery.
    pub fn strain_target(&self, d: NaiveDate) -> Option<strain::Target> {
        strain::target(&self.recovery(d), &self.strain_settings)
    }

    pub fn strain(&self, d: NaiveDate) -> Strain {
        self.strain.get(&d).cloned().unwrap_or_else(|| strain::strain(&strain::Day::default(), &self.strain_settings))
    }

    pub fn sleep(&self, d: NaiveDate) -> SleepScore {
        sleep::score(d, &self.history, &self.sleep_settings)
    }

    /// The activities of `d`, scored, in start order.
    pub fn activities_on(&self, d: NaiveDate) -> Vec<&Scored> {
        self.scored.iter().filter(|s| s.activity.local_date == d).collect()
    }

    /// The day's food entries, from the phone.
    pub fn food_on(&self, d: NaiveDate) -> Vec<(FoodEntry, &StoredSample)> {
        let ds = ymd(d);
        self.inputs
            .food_samples
            .iter()
            .filter(|s| s.local_date == ds)
            .filter_map(|s| FoodEntry::from_sample(s).map(|e| (e, s)))
            .collect()
    }

    /// The weight targets use on `d`.
    pub fn weight(&self, d: NaiveDate) -> Option<f64> {
        nutrition::current_weight(&self.trend, &self.nutrition_settings, d)
    }

    /// The day's Fuel score (the phone's food entries, or MacroFactor's daily totals without them), its intake, the
    /// energy target and the carbohydrate and protein targets (with a weight).
    pub fn fuel(&self, d: NaiveDate) -> (Fuel, Intake, Option<f64>, Option<nutrition::DayTargets>) {
        let entries: Vec<FoodEntry> = self.food_on(d).into_iter().map(|(e, _)| e).collect();
        let row = self.inputs.nutrition.iter().find(|r| parse_date(&r.local_date) == Some(d));
        let intake = if entries.is_empty() {
            Intake {
                energy_kcal: row.and_then(|r| r.calories_kcal),
                protein_g: row.and_then(|r| r.protein_g),
                carbohydrate_g: row.and_then(|r| r.carbohydrate_g),
            }
        } else {
            Intake::of(&entries)
        };
        let weight = self.weight(d);
        let training: Vec<&Scored> = self.activities_on(d);
        let training_kcal: f64 = training.iter().filter_map(|s| s.activity.calories.as_ref().map(|c| c.value)).sum();
        let target =
            fuel::energy_target(row.and_then(|r| r.expenditure_kcal), weight, &self.nutrition_settings, training_kcal);
        let mut by_day = TrainingByDay::new();
        by_day.insert(
            d,
            training
                .iter()
                .map(|s| {
                    let a = &s.activity;
                    let minutes = (a.duration_s.value / 60.0).round() as i64;
                    let intensity = match s.stress.method {
                        load::Method::Effort => Intensity::Moderate,
                        _ => intensity_of(s.stress.tss, a.duration_s.value),
                    };
                    Training {
                        name: a.name.as_ref().map_or_else(|| a.type_key.value.clone(), |n| n.value.clone()),
                        sport: a.sport.clone(),
                        minutes,
                        intensity,
                        long: false,
                        race: false,
                    }
                })
                .collect(),
        );
        let targets = weight.map(|w| nutrition::day_targets(&by_day, d, w, Some(&self.nutrition_settings), false));
        // Bed after the day: the night ending the next day.
        let bed_at = self.history.nights.get(&(d + TimeDelta::days(1))).and_then(|n| n.bed_at);
        let fuel = fuel::fuel(&FuelInputs {
            intake,
            entries: &entries,
            energy_target_kcal: target,
            targets: targets.as_ref(),
            bed_at,
            complete: d < self.inputs.today,
        });
        (fuel, intake, target, targets)
    }

    /// Each day's recovery context for muscle readiness, from `MUSCLE_DAYS` before the date.
    fn day_contexts(&self) -> Vec<DayContext> {
        let date = self.inputs.date;
        let mut out = Vec::new();
        let mut d = date - TimeDelta::days(MUSCLE_DAYS);
        while d <= date {
            let complete = d < self.inputs.today;
            let weight = self.weight(d);
            let protein = self.nutrition.iter().find(|n| n.day == d).and_then(|n| n.protein_g);
            out.push(DayContext {
                start: day_start(&self.inputs.zone, d),
                recovery: self.recovery.get(&d).and_then(|r| r.score).map(f64::from),
                sleep_h: self.history.nights.get(&d).map(|n| n.asleep_s / 3600.0),
                energy_balance_pct: self
                    .energy
                    .get(&d)
                    .filter(|e| complete && e.expenditure > 0.0)
                    .map(|e| (e.intake - e.expenditure) / e.expenditure * 100.0),
                protein_g_per_kg: match (protein, weight) {
                    (Some(p), Some(w)) if complete && w > 0.0 => Some(p / w),
                    _ => None,
                },
            });
            d += TimeDelta::days(1);
        }
        out
    }

    /// The strength sessions of the last `MUSCLE_DAYS`, with their routines and sets.
    pub fn strength_sessions(&self) -> Vec<StrengthSession> {
        let i = self.inputs;
        strength::sessions(
            &i.activities,
            i.date - TimeDelta::days(MUSCLE_DAYS),
            i.date,
            &i.links,
            &i.routines,
            &i.sets,
            &i.resolver,
        )
    }

    /// The strength session `id` (its own id or any of its recordings' `<source>:<source_id>`), among those of the
    /// [`LOOKBACK_DAYS`] through the date.
    pub fn strength_session(&self, id: &str) -> Option<StrengthSession> {
        let i = self.inputs;
        strength::sessions(
            &i.activities,
            i.date - TimeDelta::days(LOOKBACK_DAYS),
            i.date,
            &i.links,
            &i.routines,
            &i.sets,
            &i.resolver,
        )
        .into_iter()
        .find(|s| {
            s.activity.id == id || s.activity.recordings.iter().any(|r| format!("{}:{}", r.source, r.source_id) == id)
        })
    }

    /// The runs and rides of the last `MUSCLE_DAYS`, with their descent and time in zone where recorded.
    pub fn cardio(&self) -> Vec<Cardio> {
        let from = self.inputs.date - TimeDelta::days(MUSCLE_DAYS);
        self.inputs
            .activities
            .iter()
            .filter(|a| a.local_date >= from)
            .filter_map(|a| {
                let r = self.inputs.recorded.get(&a.id);
                Cardio::from_activity(a, r.and_then(|r| r.descent_m), r.and_then(|r| r.hard_minutes))
            })
            .collect()
    }

    /// Muscle readiness now, from `sets` (the strength sessions' and any added) and the runs and rides.
    pub fn muscles(&self, sets: &[WorkSet], cardio: &[Cardio]) -> MuscleReadiness {
        self.muscles_at(self.inputs.now, sets, cardio)
    }

    /// Muscle readiness at `at` (Unix milliseconds, on or before the date), from `sets` and the runs and rides.
    pub fn muscles_at(&self, at: i64, sets: &[WorkSet], cardio: &[Cardio]) -> MuscleReadiness {
        mr::readiness(at, sets, cardio, &self.day_contexts(), &self.muscle_settings)
    }

    /// Fitness, fatigue and form for each day from [`LOOKBACK_DAYS`] before the date, through the date: the same
    /// series however far back the inputs were read.
    pub fn load_series(&self) -> Vec<LoadDay> {
        let from = (self.inputs.date - TimeDelta::days(LOOKBACK_DAYS)).max(self.inputs.from);
        let mut tss: BTreeMap<NaiveDate, f64> = BTreeMap::new();
        for s in self.scored.iter().filter(|s| s.activity.local_date >= from) {
            *tss.entry(s.activity.local_date).or_insert(0.0) += s.stress.tss;
        }
        load::load_series(&tss, from, self.inputs.date, self.inputs.date, 0.0)
    }
}

/// The effort of a session scored from data: the intensity whose factor (`Intensity::factor`) its own is nearest.
fn intensity_of(tss: f64, duration_s: f64) -> Intensity {
    if duration_s <= 0.0 {
        return Intensity::Moderate;
    }
    let factor = (tss / (duration_s / 3600.0 * 100.0)).sqrt();
    let mid = |a: Intensity, b: Intensity| (a.factor() + b.factor()) / 2.0;
    if factor >= mid(Intensity::Moderate, Intensity::Hard) {
        Intensity::Hard
    } else if factor >= mid(Intensity::Easy, Intensity::Moderate) {
        Intensity::Moderate
    } else {
        Intensity::Easy
    }
}

/// The weight a set counts in a muscle's hard sets: 1 primary, 0.5 secondary, nothing as a stabiliser.
pub fn set_weight(role: Role) -> f64 {
    match role {
        Role::Primary => 1.0,
        Role::Secondary => 0.5,
        Role::Stabiliser => 0.0,
    }
}

/// What last trained a muscle.
#[derive(Debug, Clone, PartialEq)]
pub struct LastTrained {
    pub date: NaiveDate,
    /// Hard sets on it that day; `None` when that day's load was cardio alone.
    pub sets: Option<f64>,
    /// The one thing that trained it that day: an exercise's name, or `run` or `ride`.
    pub what: Option<String>,
}

/// The local date each muscle was last trained, with its sets that day and what trained it.
pub fn last_trained(
    sets: &[WorkSet],
    cardio: &[Cardio],
    s: &mr::Settings,
    zone: &Zone,
    now: i64,
) -> BTreeMap<Muscle, LastTrained> {
    // By muscle and date: (weighted sets, the exercises and cardio kinds).
    let mut days: BTreeMap<(Muscle, NaiveDate), (f64, bool, BTreeSet<String>)> = BTreeMap::new();
    for w in sets.iter().filter(|w| w.at <= now && w.sets > 0.0) {
        let Some(mapping) = &w.mapping else { continue };
        let d = local_date(zone, w.at);
        for m in mapping.muscles.iter().filter(|m| set_weight(m.role) > 0.0) {
            let e = days.entry((m.muscle, d)).or_default();
            e.0 += w.sets * set_weight(m.role);
            e.1 = true;
            e.2.insert(w.exercise.clone());
        }
    }
    for c in cardio.iter().filter(|c| c.at <= now && c.sets(s).is_some()) {
        let d = local_date(zone, c.at);
        let name = match c.kind {
            mr::CardioKind::Run => "run",
            mr::CardioKind::Ride => "ride",
        };
        for m in c.kind.muscles() {
            days.entry((m.muscle, d)).or_default().2.insert(name.to_owned());
        }
    }
    let mut out = BTreeMap::new();
    for ((muscle, d), (n, strength, what)) in days {
        // Dates ascend within a muscle, so each ends on its latest.
        out.insert(
            muscle,
            LastTrained {
                date: d,
                sets: strength.then_some(n),
                what: (what.len() == 1).then(|| what.into_iter().next().unwrap_or_default()),
            },
        );
    }
    out
}

/// When a muscle with fatigue `fatigue` reaches [`READY`] at the recovery rate `rate`, Unix milliseconds; `None` when it
/// already has.
pub fn ready_at(muscle: Muscle, fatigue: f64, rate: f64, now: i64, s: &mr::Settings) -> Option<i64> {
    let capacity = s.capacity(muscle);
    let target = -capacity * (READY / 100.0).ln();
    if fatigue <= target || target <= 0.0 || rate <= 0.0 {
        return None;
    }
    let hours = s.half_life_h(muscle) * (fatigue / target).log2() / rate;
    Some(now + (hours * HOUR_MS).ceil() as i64)
}

/// The hard sets each muscle got from `from` to `to` (local dates): 1 per set where primary, 0.5 where secondary.
pub fn weekly_sets(sets: &[WorkSet], zone: &Zone, from: NaiveDate, to: NaiveDate, now: i64) -> BTreeMap<Muscle, f64> {
    let mut out = BTreeMap::new();
    for w in sets.iter().filter(|w| w.at <= now) {
        let d = local_date(zone, w.at);
        if d < from || d > to {
            continue;
        }
        let Some(mapping) = &w.mapping else { continue };
        for m in &mapping.muscles {
            *out.entry(m.muscle).or_insert(0.0) += w.sets * set_weight(m.role);
        }
    }
    out
}

/// The muscle groups the weekly sets are shown by.
pub const GROUPS: [(&str, &[Muscle]); 7] = [
    ("chest", &[Muscle::Chest]),
    ("back", &[Muscle::Lats, Muscle::UpperBack, Muscle::LowerBack]),
    ("shoulders", &[Muscle::FrontDelts, Muscle::SideDelts, Muscle::RearDelts]),
    ("arms", &[Muscle::Biceps, Muscle::Triceps, Muscle::Forearms]),
    ("quads", &[Muscle::Quads]),
    ("hamstrings", &[Muscle::Hamstrings]),
    ("glutes", &[Muscle::Glutes]),
];

/// The routine likeliest next on `date` (the day after once a linked session is done on it), from the linked
/// sessions of the last `MUSCLE_DAYS`.
pub fn next_routine<'r>(sessions: &[StrengthSession], routines: &'r [Routine], date: NaiveDate) -> Option<&'r Routine> {
    let history: Vec<(NaiveDate, &str)> = sessions
        .iter()
        .filter_map(|s| s.routine.as_ref().map(|(r, _)| (s.activity.local_date, r.id.as_str())))
        .collect();
    strength::next_routine(&history, routines, date)
}

/// The hard sets a routine's template adds if it is done at `at`, unscaled and estimated.
pub fn routine_sets(routine: &Routine, resolver: &Resolver, at: i64) -> Vec<WorkSet> {
    template_sets(&strength::template(routine, 0.0, resolver), resolver, at)
}

/// The hard sets `template` adds if it is done at `at`, estimated.
pub fn template_sets(template: &strength::Template, resolver: &Resolver, at: i64) -> Vec<WorkSet> {
    template
        .exercises
        .iter()
        .filter(|e| e.sets > 0.0)
        .map(|e| {
            let resolved = resolver.resolve(e.exercise_id.as_deref(), &e.name);
            WorkSet {
                at,
                exercise: e.name.clone(),
                exercise_id: resolved.as_ref().map(|r| r.exercise_id.clone()),
                mapping: resolved.map(|r| r.mapping),
                sets: e.sets,
                weight_kg: None,
                reps: None,
                rir: Some(e.rir),
                estimated: true,
            }
        })
        .collect()
}

/// A routine's primary muscles, in [`Muscle::ALL`]'s order.
pub fn primary_muscles(sets: &[WorkSet]) -> Vec<Muscle> {
    let primary: BTreeSet<Muscle> = sets
        .iter()
        .filter_map(|w| w.mapping.as_ref())
        .flat_map(|m| m.muscles.iter().filter(|r| r.role == Role::Primary).map(|r| r.muscle))
        .collect();
    Muscle::ALL.into_iter().filter(|m| primary.contains(m)).collect()
}

/// The days `count` days back to `date`, oldest first.
pub fn days_ending(date: NaiveDate, count: u64) -> Vec<NaiveDate> {
    (0..count).rev().filter_map(|i| date.checked_sub_days(Days::new(i))).collect()
}
