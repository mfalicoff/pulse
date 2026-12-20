//! What the Training zones screen shows beside the thresholds (`docs/pulse/scoring.md`, "Zones", Estimates): the body
//! weight (the trend weight, as the fuel targets use it), W/kg from FTP, and critical speed estimated from the user's
//! runs. Each is there only with the data it needs; `missing` says what it lacks.
//!
//! [`body_weight`], [`critical_speed`] and [`estimates`] are pure; [`load`] reads the inputs through the user-scoped
//! repositories. Nothing here is logged.

use std::collections::BTreeMap;

use chrono::{NaiveDate, TimeDelta};
use serde::Serialize;
use sqlx::AnyPool;

use crate::activity_files::{self, StoreError};
use crate::health_samples::{self, Kind, SampleError, StoredSample, Values};
use crate::macrofactor::{self, NutritionDayRow};
use crate::nutrition::{self, NutritionDay};
use crate::scope::UserScope;
use crate::workout_metrics::{self, Sport};

/// Critical speed reads the runs of this many days, up to the date.
pub const CRITICAL_SPEED_DAYS: i64 = 90;
/// The best efforts critical speed is fitted to, in metres: 400 m to 5 km (Smyth and Muniz-Pumares, 2020).
pub const CRITICAL_SPEED_DISTANCES_M: [f64; 4] = [400.0, 1000.0, 1609.344, 5000.0];
/// The fit needs at least this many of those distances.
pub const CRITICAL_SPEED_MIN_EFFORTS: usize = 3;
/// A critical speed outside this range, in m/s, is not believed.
pub const CRITICAL_SPEED_RANGE: (f64, f64) = (1.5, 7.0);
/// A D′ outside this range, in metres, is not believed.
pub const D_PRIME_RANGE_M: (f64, f64) = (10.0, 1000.0);

/// What the weight row reads from: MacroFactor's trend weight, or the phone's weigh-ins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WeightSource {
    Macrofactor,
    HealthConnect,
    Healthkit,
}

/// The body weight in use on a date.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BodyWeight {
    /// One decimal.
    pub kg: f64,
    /// The latest day the weight comes from.
    pub measured_on: String,
    pub source: WeightSource,
    /// The app that wrote the latest weigh-in, as the platform names it (phone weigh-ins only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}

/// One run's best over a distance.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Effort {
    pub distance_m: f64,
    pub time_s: f64,
    pub local_date: String,
}

/// Critical speed and D′, fitted to the best efforts.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CriticalSpeed {
    /// Two decimals.
    pub m_per_s: f64,
    /// The same speed as a pace, whole seconds per km.
    pub pace_s_per_km: i64,
    /// The distance that can be run above critical speed, whole metres.
    pub d_prime_m: i64,
    /// The days of runs read, up to the date.
    pub days: i64,
    /// The efforts it was fitted to, shortest first.
    pub efforts: Vec<Effort>,
}

/// What an estimate lacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Missing {
    /// No weigh-in in the 14 days up to the date: no weight or W/kg.
    Weight,
    /// No FTP on the date: no W/kg.
    FtpW,
    /// Not enough best efforts from 400 m to 5 km in the last 90 days, or they don't fit: no critical speed.
    RunBests,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Estimates {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight: Option<BodyWeight>,
    /// Two decimals.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub w_per_kg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub critical_speed: Option<CriticalSpeed>,
    pub missing: Vec<Missing>,
}

/// A phone weigh-in.
#[derive(Debug, Clone, PartialEq)]
pub struct WeighIn {
    pub day: NaiveDate,
    pub kg: f64,
    pub source: WeightSource,
    pub origin: Option<String>,
}

fn round_to(x: f64, digits: i32) -> f64 {
    let f = 10f64.powi(digits);
    (x * f).round() / f
}

/// The weight in use on `date`, as the fuel targets read it ([`nutrition::current_weight`]): the latest believable trend
/// weight in the 14 days up to it, MacroFactor's trend where it sent one, else the average of the week's weigh-ins
/// (MacroFactor's weight of a day before the phone's). Its source is the latest weigh-in the trend reads.
pub fn body_weight(rows: &[NutritionDayRow], weigh_ins: &[WeighIn], date: NaiveDate) -> Option<BodyWeight> {
    let mut days: BTreeMap<NaiveDate, NutritionDay> = BTreeMap::new();
    for r in rows {
        let Ok(d) = NaiveDate::parse_from_str(&r.local_date, "%Y-%m-%d") else { continue };
        let n = days.entry(d).or_insert_with(|| NutritionDay { day: d, ..NutritionDay::default() });
        n.weight_kg = n.weight_kg.or(r.weight_kg);
        n.trend_weight_kg = n.trend_weight_kg.or(r.trend_weight_kg);
    }
    // The latest weigh-in of each day from the phone, where MacroFactor has no weight.
    let mut phone: BTreeMap<NaiveDate, &WeighIn> = BTreeMap::new();
    for w in weigh_ins {
        phone.insert(w.day, w);
    }
    for (d, w) in &phone {
        let n = days.entry(*d).or_insert_with(|| NutritionDay { day: *d, ..NutritionDay::default() });
        n.weight_kg = n.weight_kg.or(Some(w.kg));
    }
    let days: Vec<NutritionDay> = days.into_values().collect();
    let trend = nutrition::weight_trend(&days);
    let settings = nutrition::Settings::default();
    let kg = nutrition::current_weight(&trend, &settings, date)?;
    let on = *trend
        .range(date - TimeDelta::days(nutrition::RECENT_WEIGHT_DAYS)..=date)
        .rev()
        .find(|(_, w)| round_to(**w, 1) == kg)?
        .0;
    let day = days.iter().find(|d| d.day == on);
    if day.is_some_and(|d| d.trend_weight_kg.is_some()) {
        return Some(BodyWeight { kg, measured_on: ymd(on), source: WeightSource::Macrofactor, origin: None });
    }
    // The latest weigh-in of the week the trend averages.
    let last = days
        .iter()
        .rev()
        .find(|d| d.day <= on && d.day > on - TimeDelta::days(nutrition::TREND_DAYS) && d.weight_kg.is_some())?;
    let from_phone = phone.get(&last.day).filter(|w| Some(w.kg) == last.weight_kg);
    Some(match from_phone {
        Some(w) => BodyWeight { kg, measured_on: ymd(last.day), source: w.source, origin: w.origin.clone() },
        None => BodyWeight { kg, measured_on: ymd(last.day), source: WeightSource::Macrofactor, origin: None },
    })
}

/// Critical speed fitted to `efforts` (any runs' bests): the best time over each distance in
/// [`CRITICAL_SPEED_DISTANCES_M`], and the least-squares line of distance on time, `d = CS·t + D′` (Monod and Scherrer's
/// model, as Smyth and Muniz-Pumares fit it to training data). `None` with fewer than [`CRITICAL_SPEED_MIN_EFFORTS`]
/// distances, or a fit outside [`CRITICAL_SPEED_RANGE`] or [`D_PRIME_RANGE_M`].
pub fn critical_speed(efforts: &[Effort]) -> Option<CriticalSpeed> {
    let mut best: Vec<Effort> = Vec::new();
    for &d in &CRITICAL_SPEED_DISTANCES_M {
        let fastest = efforts
            .iter()
            .filter(|e| e.distance_m == d && e.time_s.is_finite() && e.time_s > 0.0)
            .min_by(|a, b| a.time_s.total_cmp(&b.time_s).then_with(|| a.local_date.cmp(&b.local_date)));
        best.extend(fastest.cloned());
    }
    if best.len() < CRITICAL_SPEED_MIN_EFFORTS {
        return None;
    }
    let n = best.len() as f64;
    let mean_t = best.iter().map(|e| e.time_s).sum::<f64>() / n;
    let mean_d = best.iter().map(|e| e.distance_m).sum::<f64>() / n;
    let sxx: f64 = best.iter().map(|e| (e.time_s - mean_t).powi(2)).sum();
    if sxx <= 0.0 {
        return None;
    }
    let sxy: f64 = best.iter().map(|e| (e.time_s - mean_t) * (e.distance_m - mean_d)).sum();
    let cs = sxy / sxx;
    let d_prime = mean_d - cs * mean_t;
    let believable = (CRITICAL_SPEED_RANGE.0..=CRITICAL_SPEED_RANGE.1).contains(&cs)
        && d_prime >= D_PRIME_RANGE_M.0
        && d_prime <= D_PRIME_RANGE_M.1;
    if !believable {
        return None;
    }
    Some(CriticalSpeed {
        m_per_s: round_to(cs, 2),
        pace_s_per_km: (1000.0 / cs).round() as i64,
        d_prime_m: d_prime.round() as i64,
        days: CRITICAL_SPEED_DAYS,
        efforts: best,
    })
}

/// The estimates on a date, from the weight, the FTP in effect and the runs' efforts.
pub fn estimates(weight: Option<BodyWeight>, ftp_w: Option<i64>, efforts: &[Effort]) -> Estimates {
    let mut missing = Vec::new();
    if weight.is_none() {
        missing.push(Missing::Weight);
    }
    if ftp_w.is_none() {
        missing.push(Missing::FtpW);
    }
    let w_per_kg = match (&weight, ftp_w) {
        (Some(w), Some(ftp)) if w.kg > 0.0 => Some(round_to(ftp as f64 / w.kg, 2)),
        _ => None,
    };
    let critical_speed = critical_speed(efforts);
    if critical_speed.is_none() {
        missing.push(Missing::RunBests);
    }
    Estimates { weight, w_per_kg, critical_speed, missing }
}

/// Why reading the estimates' inputs failed. No variant carries a value.
#[derive(Debug, thiserror::Error)]
pub enum EstimatesError {
    #[error("the database refused the query or could not be reached")]
    Database(#[from] sqlx::Error),
    #[error("health samples could not be read")]
    Samples(#[from] SampleError),
    #[error("FIT files could not be read")]
    Files(#[from] StoreError),
}

/// Reads `user`'s weight and runs up to `date` and gives the estimates, with `ftp_w` the FTP in effect on it.
pub async fn load(
    pool: &AnyPool,
    user: &UserScope,
    date: NaiveDate,
    ftp_w: Option<i64>,
) -> Result<Estimates, EstimatesError> {
    // The trend of the first day it can use averages the week before it.
    let from = date - TimeDelta::days(nutrition::RECENT_WEIGHT_DAYS + nutrition::TREND_DAYS);
    let rows = macrofactor::nutrition_days(pool, user, &ymd(from), &ymd(date)).await?;
    // Samples by their start, with two days of slack either way for any UTC offset; then by their local date.
    let ms = |d: NaiveDate| d.and_hms_opt(0, 0, 0).map_or(0, |t| t.and_utc().timestamp_millis());
    let samples =
        health_samples::list(pool, user, Kind::Weight, ms(from - TimeDelta::days(2)), ms(date + TimeDelta::days(3)))
            .await?;
    let weigh_ins: Vec<WeighIn> = samples.iter().filter_map(|s| weigh_in(s, from, date)).collect();
    let weight = body_weight(&rows, &weigh_ins, date);

    let runs_from = date - TimeDelta::days(CRITICAL_SPEED_DAYS - 1);
    let mut efforts = Vec::new();
    for run in activity_files::runs_between(pool, user, &ymd(runs_from), &ymd(date)).await? {
        if workout_metrics::sport_of(&run.parsed) != Sport::Run {
            continue;
        }
        let local_date = workout_metrics::zones_date(&run.parsed);
        for p in workout_metrics::fastest_times(&run.parsed, &CRITICAL_SPEED_DISTANCES_M) {
            efforts.push(Effort { distance_m: p.distance_m, time_s: p.time_s, local_date: local_date.clone() });
        }
    }
    Ok(estimates(weight, ftp_w, &efforts))
}

fn weigh_in(s: &StoredSample, from: NaiveDate, to: NaiveDate) -> Option<WeighIn> {
    let Values::Weight(w) = &s.values else { return None };
    let day = NaiveDate::parse_from_str(&s.local_date, "%Y-%m-%d").ok().filter(|d| *d >= from && *d <= to)?;
    let source = match s.source {
        health_samples::Source::HealthConnect => WeightSource::HealthConnect,
        health_samples::Source::Healthkit => WeightSource::Healthkit,
    };
    Some(WeighIn { day, kg: w.kg, source, origin: s.origin.clone() })
}

fn ymd(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn row(date: &str, weight: Option<f64>, trend: Option<f64>) -> NutritionDayRow {
        NutritionDayRow {
            source: "macrofactor".into(),
            local_date: date.into(),
            calories_kcal: None,
            carbohydrate_g: None,
            protein_g: None,
            fat_g: None,
            weight_kg: weight,
            expenditure_kcal: None,
            trend_weight_kg: trend,
            steps: None,
            updated_at: 0,
        }
    }

    fn phone(date: &str, kg: f64) -> WeighIn {
        WeighIn { day: day(date), kg, source: WeightSource::HealthConnect, origin: Some("com.example.scale".into()) }
    }

    fn effort(distance_m: f64, time_s: f64, date: &str) -> Effort {
        Effort { distance_m, time_s, local_date: date.into() }
    }

    #[test]
    fn the_weight_is_the_phones_weekly_average_with_its_latest_weigh_in() {
        let w = [phone("2026-03-01", 70.0), phone("2026-03-03", 71.0), phone("2026-03-04", 70.6)];
        let got = body_weight(&[], &w, day("2026-03-05")).unwrap();
        assert_eq!(got.kg, 70.5);
        // The trend of 5 March averages the week; its latest weigh-in is the 4th.
        assert_eq!(got.measured_on, "2026-03-04");
        assert_eq!(got.source, WeightSource::HealthConnect);
        assert_eq!(got.origin.as_deref(), Some("com.example.scale"));
    }

    #[test]
    fn macrofactors_trend_comes_first() {
        let rows = [row("2026-03-04", Some(70.9), Some(70.24))];
        let got = body_weight(&rows, &[phone("2026-03-04", 69.0)], day("2026-03-05")).unwrap();
        assert_eq!(got.kg, 70.2);
        assert_eq!(got.measured_on, "2026-03-04");
        assert_eq!(got.source, WeightSource::Macrofactor);
        assert_eq!(got.origin, None);
    }

    #[test]
    fn macrofactors_weight_without_a_trend_names_macrofactor() {
        let rows = [row("2026-03-04", Some(80.0), None)];
        let got = body_weight(&rows, &[phone("2026-03-04", 79.0)], day("2026-03-04")).unwrap();
        assert_eq!((got.kg, got.source), (80.0, WeightSource::Macrofactor));
    }

    #[test]
    fn an_old_or_implausible_weight_is_no_weight() {
        assert_eq!(body_weight(&[], &[phone("2026-02-01", 70.0)], day("2026-03-05")), None);
        assert_eq!(body_weight(&[], &[phone("2026-03-04", 900.0)], day("2026-03-05")), None);
        assert_eq!(body_weight(&[], &[], day("2026-03-05")), None);
    }

    #[test]
    fn critical_speed_fits_the_best_of_each_distance() {
        // An invented runner at 4.0 m/s with 200 m of D′, plus slower efforts that are not their bests.
        let cs = 4.0;
        let dp = 200.0;
        let t = |d: f64| (d - dp) / cs;
        let efforts = [
            effort(400.0, t(400.0), "2026-01-10"),
            effort(1000.0, t(1000.0), "2026-01-20"),
            effort(1000.0, t(1000.0) + 30.0, "2026-02-01"),
            effort(5000.0, t(5000.0), "2026-02-10"),
            effort(5000.0, t(5000.0) + 90.0, "2026-02-20"),
            effort(10000.0, 2000.0, "2026-02-20"),
        ];
        let got = critical_speed(&efforts).unwrap();
        assert_eq!(got.m_per_s, 4.0);
        assert_eq!(got.pace_s_per_km, 250);
        assert_eq!(got.d_prime_m, 200);
        assert_eq!(got.days, 90);
        assert_eq!(got.efforts.iter().map(|e| e.distance_m).collect::<Vec<_>>(), [400.0, 1000.0, 5000.0]);
        assert_eq!(got.efforts[1].local_date, "2026-01-20");
    }

    #[test]
    fn critical_speed_needs_three_distances_that_fit() {
        assert_eq!(critical_speed(&[effort(1000.0, 250.0, "2026-01-01"), effort(5000.0, 1250.0, "2026-01-02")]), None);
        // Even pacing over every distance: no D′.
        let even = [effort(400.0, 100.0, "d"), effort(1000.0, 250.0, "d"), effort(5000.0, 1250.0, "d")];
        assert_eq!(critical_speed(&even), None);
        // Faster over 5 km than 1 km: a slope no runner has.
        let odd = [effort(400.0, 300.0, "d"), effort(1000.0, 200.0, "d"), effort(5000.0, 100.0, "d")];
        assert_eq!(critical_speed(&odd), None);
    }

    #[test]
    fn estimates_say_what_they_miss() {
        let w =
            BodyWeight { kg: 78.4, measured_on: "2026-03-04".into(), source: WeightSource::Healthkit, origin: None };
        let got = estimates(Some(w.clone()), Some(285), &[]);
        assert_eq!(got.w_per_kg, Some(3.64));
        assert_eq!(got.missing, [Missing::RunBests]);
        let got = estimates(Some(w), None, &[]);
        assert_eq!((got.w_per_kg, got.missing), (None, vec![Missing::FtpW, Missing::RunBests]));
        let got = estimates(None, Some(285), &[]);
        assert_eq!((got.w_per_kg, got.missing), (None, vec![Missing::Weight, Missing::RunBests]));
        assert_eq!(
            serde_json::to_value(estimates(None, None, &[])).unwrap(),
            serde_json::json!({"missing": ["weight", "ftp_w", "run_bests"]})
        );
    }
}
