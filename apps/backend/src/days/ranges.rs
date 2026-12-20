//! `/api/v1/days/{date}/recovery/range`, `/strain/range` and `/sleep/range` (`contracts/openapi.yaml`, tag `days`):
//! the Week, Month and 6M tabs of the Recovery, Strain and Sleep details. Each covers the days ending on the date (7,
//! 30, or 26 weeks), reads their inputs once ([`super::load_span`]) and sums up the day scores the Day tab shows,
//! per day, or per week for 6M ([`docs/pulse/scoring.md`, "The day endpoints"]). Nothing is computed that a day's
//! detail doesn't; the ranges only average, add up and count. Nothing of the user's data is logged.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Extension, Path, Query, State};
use chrono::{NaiveDate, TimeDelta};
use serde::{Deserialize, Serialize};

use super::Model;
use super::handlers::{
    RecoveryComponent, TrainingLoad, ZoneSeconds, check_date, clock_text, input_name, inputs_span, level_name,
    training_load, zone_of,
};
use crate::app::AppState;
use crate::auth::AuthUser;
use crate::error::{ApiError, FieldError};
use crate::macrofactor::Zone;
use crate::readiness::{Level, Night as MorningNight, SignalName};
use crate::recovery::{self, Input};
use crate::request_id::RequestId;
use crate::sleep;

/// A range a detail screen's tabs offer beyond the day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Range {
    /// The 7 days ending on the date, one point a day.
    Week,
    /// The 30 days ending on the date, one point a day.
    Month,
    /// The 26 weeks ending on the date (182 days), one point a week.
    SixMonths,
}

impl Range {
    /// How many days the range covers.
    pub fn days(self) -> i64 {
        match self {
            Range::Week => 7,
            Range::Month => 30,
            Range::SixMonths => 182,
        }
    }

    /// How many days one point covers.
    pub fn step(self) -> i64 {
        match self {
            Range::Week | Range::Month => 1,
            Range::SixMonths => 7,
        }
    }

    /// The first and last day of each point, oldest first, the last ending on `date`.
    pub fn points(self, date: NaiveDate) -> Vec<(NaiveDate, NaiveDate)> {
        let step = self.step();
        (0..self.days() / step)
            .rev()
            .map(|i| {
                let to = date - TimeDelta::days(i * step);
                (to - TimeDelta::days(step - 1), to)
            })
            .collect()
    }
}

fn ymd(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

fn days_of(from: NaiveDate, to: NaiveDate) -> impl Iterator<Item = NaiveDate> {
    from.iter_days().take_while(move |d| *d <= to)
}

fn mean(values: &[f64]) -> Option<f64> {
    (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
}

#[derive(Debug, Deserialize)]
pub struct RangeParams {
    #[serde(default)]
    pub time_zone: Option<String>,
    #[serde(default)]
    pub range: Option<String>,
}

/// One point of a range: a day (`from` = `to`), or a week for 6M.
#[derive(Debug, Serialize)]
pub struct RangeValue {
    pub from: String,
    pub to: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
}

/// A value over a range's points with its normal range on the date.
#[derive(Debug, Serialize)]
pub struct RangeSeries {
    pub points: Vec<RangeValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mean: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub low: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub high: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseline: Option<f64>,
}

/// Each point's mean of `value` over its days that have one.
fn series_of(range: Range, date: NaiveDate, value: impl Fn(NaiveDate) -> Option<f64>) -> Vec<RangeValue> {
    range
        .points(date)
        .into_iter()
        .map(|(from, to)| {
            let values: Vec<f64> = days_of(from, to).filter_map(&value).collect();
            RangeValue { from: ymd(from), to: ymd(to), value: mean(&values) }
        })
        .collect()
}

// Recovery

#[derive(Debug, Serialize)]
pub struct LevelCounts {
    pub green: u32,
    pub yellow: u32,
    pub red: u32,
}

#[derive(Debug, Serialize)]
pub struct RecoveryRange {
    pub date: String,
    pub range: Range,
    pub from: String,
    pub to: String,
    /// Mornings with a score.
    pub scored: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<&'static str>,
    pub levels: LevelCounts,
    pub components: Vec<RecoveryComponent>,
    pub hrv: RangeSeries,
    pub resting_hr: RangeSeries,
    pub history: Vec<RangeValue>,
}

/// The level whose band holds `score`.
fn level_of(score: u8) -> Level {
    [Level::Green, Level::Yellow, Level::Red]
        .into_iter()
        .find(|l| {
            let (low, high) = recovery::band(*l);
            (low..=high).contains(&score)
        })
        .unwrap_or(Level::Red)
}

pub fn recovery_range(m: &Model, range: Range) -> RecoveryRange {
    let date = m.inputs.date;
    let from = date - TimeDelta::days(range.days() - 1);
    let mornings: BTreeMap<NaiveDate, recovery::Recovery> = days_of(from, date).map(|d| (d, m.recovery(d))).collect();

    let scores: Vec<f64> = mornings.values().filter_map(|r| r.score).map(f64::from).collect();
    let score = mean(&scores).map(|s| s.round().clamp(0.0, 100.0) as u8);
    let mut levels = LevelCounts { green: 0, yellow: 0, red: 0 };
    for r in mornings.values().filter(|r| r.score.is_some()) {
        match r.readiness.level {
            Some(Level::Green) => levels.green += 1,
            Some(Level::Yellow) => levels.yellow += 1,
            Some(Level::Red) => levels.red += 1,
            None => {}
        }
    }

    // Each input over the mornings it counted in: its mean z, weight and value.
    let value_of = |input: Input, n: &MorningNight| match input {
        Input::Hrv => n.hrv,
        Input::RestingHr => n.resting_hr,
        Input::Sleep => n.sleep,
        Input::Stress => n.stress,
    };
    let components = [Input::Hrv, Input::RestingHr, Input::Sleep, Input::Stress]
        .into_iter()
        .filter_map(|input| {
            let counted: Vec<(NaiveDate, &recovery::Component)> = mornings
                .iter()
                .filter_map(|(d, r)| r.components.iter().find(|c| c.input == input).map(|c| (*d, c)))
                .collect();
            let z = mean(&counted.iter().map(|(_, c)| c.z).collect::<Vec<_>>())?;
            let weight = mean(&counted.iter().map(|(_, c)| c.weight).collect::<Vec<_>>())?;
            let values: Vec<f64> =
                counted.iter().filter_map(|(d, _)| m.nights.get(d).and_then(|n| value_of(input, n))).collect();
            Some(RecoveryComponent { input: input_name(input), z, weight, value: mean(&values), baseline: None })
        })
        .collect();

    let today = mornings.get(&date).cloned().unwrap_or_else(|| m.recovery(date));
    let series = |name: SignalName, field: fn(&MorningNight) -> Option<f64>| {
        let signal = today.readiness.signal(name);
        let values: Vec<f64> = days_of(from, date).filter_map(|d| m.nights.get(&d).and_then(field)).collect();
        RangeSeries {
            points: series_of(range, date, |d| m.nights.get(&d).and_then(field)),
            mean: mean(&values),
            low: signal.low,
            high: signal.high,
            baseline: signal.baseline,
        }
    };
    RecoveryRange {
        date: ymd(date),
        range,
        from: ymd(from),
        to: ymd(date),
        scored: scores.len() as u32,
        score,
        level: score.map(|s| level_name(level_of(s))),
        levels,
        components,
        hrv: series(SignalName::Hrv, |n| n.hrv),
        resting_hr: series(SignalName::RestingHr, |n| n.resting_hr),
        history: series_of(range, date, |d| mornings.get(&d).and_then(|r| r.score).map(f64::from)),
    }
}

// Strain

/// The activities of one kind over a range.
#[derive(Debug, Serialize)]
pub struct ActivityTotal {
    pub sport: String,
    pub type_key: String,
    pub count: u32,
    pub duration_s: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_m: Option<f64>,
    pub tss: f64,
    /// The mean of each session's own strain.
    pub strain: f64,
}

#[derive(Debug, Serialize)]
pub struct StrainRange {
    pub date: String,
    pub range: Range,
    pub from: String,
    pub to: String,
    /// The mean day's strain.
    pub strain: f64,
    /// The range's training stress, the activities' and the steps'.
    pub tss: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steps: Option<f64>,
    pub missing: Vec<&'static str>,
    pub activities: Vec<ActivityTotal>,
    pub heart_rate_zones: Vec<ZoneSeconds>,
    pub load: TrainingLoad,
    pub history: Vec<RangeValue>,
}

pub fn strain_range(m: &Model, range: Range) -> StrainRange {
    let i = m.inputs;
    let date = i.date;
    let from = date - TimeDelta::days(range.days() - 1);
    let days: Vec<NaiveDate> = days_of(from, date).collect();
    let strains: BTreeMap<NaiveDate, crate::strain::Strain> = days.iter().map(|d| (*d, m.strain(*d))).collect();

    let mut totals: BTreeMap<(String, String), ActivityTotal> = BTreeMap::new();
    let mut zones: BTreeMap<u8, i64> = BTreeMap::new();
    for s in m.scored.iter().filter(|s| s.activity.local_date >= from && s.activity.local_date <= date) {
        let a = &s.activity;
        let t = totals.entry((a.sport.clone(), a.type_key.value.clone())).or_insert_with(|| ActivityTotal {
            sport: a.sport.clone(),
            type_key: a.type_key.value.clone(),
            count: 0,
            duration_s: 0.0,
            distance_m: None,
            tss: 0.0,
            strain: 0.0,
        });
        t.count += 1;
        t.duration_s += a.duration_s.value.max(0.0);
        if let Some(d) = &a.distance_m {
            t.distance_m = Some(t.distance_m.unwrap_or(0.0) + d.value);
        }
        t.tss += s.stress.tss.max(0.0);
        // A running sum here; the mean once every session is in.
        t.strain += s.strain(&m.strain_settings);
        for (z, secs) in i.recorded.get(&a.id).map(|r| &r.heart_rate_zones).into_iter().flatten() {
            *zones.entry(*z).or_insert(0) += secs;
        }
    }
    let mut activities: Vec<ActivityTotal> = totals
        .into_values()
        .map(|mut t| {
            t.strain /= f64::from(t.count.max(1));
            t
        })
        .collect();
    activities.sort_by(|a, b| (b.tss, b.count).partial_cmp(&(a.tss, a.count)).unwrap_or(std::cmp::Ordering::Equal));

    let stepped: Vec<f64> = strains.values().filter_map(|s| s.steps).collect();
    StrainRange {
        date: ymd(date),
        range,
        from: ymd(from),
        to: ymd(date),
        strain: mean(&strains.values().map(|s| s.strain).collect::<Vec<_>>()).unwrap_or(0.0),
        tss: strains.values().map(|s| s.tss).sum(),
        steps: mean(&stepped),
        missing: if stepped.is_empty() { vec!["steps"] } else { vec![] },
        activities,
        heart_rate_zones: zones.into_iter().map(|(zone, seconds)| ZoneSeconds { zone, seconds }).collect(),
        load: training_load(m),
        history: series_of(range, date, |d| strains.get(&d).map(|s| s.strain)),
    }
}

// Sleep

/// The usual bed and wake times over a point's nights, local `HH:MM`.
#[derive(Debug, Serialize)]
pub struct RangeTimes {
    pub from: String,
    pub to: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bed: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wake: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SleepRange {
    pub date: String,
    pub range: Range,
    pub from: String,
    pub to: String,
    /// Nights recorded.
    pub nights: u32,
    /// Nights with a score.
    pub scored: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asleep_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub need_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_bed_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub efficiency: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deep_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rem_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub awake_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bed: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wake: Option<String>,
    pub consistency: Vec<RangeTimes>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drift_min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hrv_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resting_hr: Option<f64>,
}

pub fn sleep_range(m: &Model, range: Range) -> SleepRange {
    let i = m.inputs;
    let date = i.date;
    let from = date - TimeDelta::days(range.days() - 1);
    let days: Vec<NaiveDate> = days_of(from, date).collect();
    let nights: Vec<(NaiveDate, &sleep::Night)> =
        days.iter().filter_map(|d| m.history.nights.get(d).map(|n| (*d, n))).collect();
    let garmin: BTreeMap<NaiveDate, &crate::garmin::store::GarminDay> = i
        .garmin
        .iter()
        .filter_map(|g| NaiveDate::parse_from_str(&g.local_date, "%Y-%m-%d").ok().map(|d| (d, g)))
        .filter(|(d, _)| *d >= from && *d <= date)
        .collect();
    let of_nights = |f: &dyn Fn(NaiveDate, &sleep::Night) -> Option<f64>| {
        mean(&nights.iter().filter_map(|(d, n)| f(*d, n)).collect::<Vec<_>>())
    };
    let of_garmin = |f: &dyn Fn(&crate::garmin::store::GarminDay) -> Option<f64>| {
        mean(&nights.iter().filter_map(|(d, _)| garmin.get(d).and_then(|g| f(g))).collect::<Vec<_>>())
    };

    let scores: Vec<f64> = days.iter().filter_map(|d| m.sleep(*d).score).map(f64::from).collect();
    let clocks: Vec<(f64, f64)> = nights.iter().filter_map(|(_, n)| n.clock()).collect();
    let enough = clocks.len() >= m.sleep_settings.consistency_min_nights as usize;
    let usual = enough.then(|| {
        (
            sleep::clock_mean(&clocks.iter().map(|c| c.0).collect::<Vec<_>>()),
            sleep::clock_mean(&clocks.iter().map(|c| c.1).collect::<Vec<_>>()),
        )
    });
    let drift_min = usual.and_then(|(ub, uw)| {
        mean(
            &clocks
                .iter()
                .map(|(b, w)| (sleep::clock_distance(*b, ub) + sleep::clock_distance(*w, uw)) / 2.0)
                .collect::<Vec<_>>(),
        )
    });
    let consistency = range
        .points(date)
        .into_iter()
        .map(|(p_from, p_to)| {
            let c: Vec<(f64, f64)> =
                days_of(p_from, p_to).filter_map(|d| m.history.nights.get(&d).and_then(|n| n.clock())).collect();
            let at = |pick: fn(&(f64, f64)) -> f64| {
                (!c.is_empty()).then(|| clock_text(sleep::clock_mean(&c.iter().map(pick).collect::<Vec<_>>())))
            };
            RangeTimes { from: ymd(p_from), to: ymd(p_to), bed: at(|c| c.0), wake: at(|c| c.1) }
        })
        .collect();

    SleepRange {
        date: ymd(date),
        range,
        from: ymd(from),
        to: ymd(date),
        nights: nights.len() as u32,
        scored: scores.len() as u32,
        score: mean(&scores).map(|s| s.round().clamp(0.0, 100.0) as u8),
        asleep_s: of_nights(&|_, n| Some(n.asleep_s)),
        need_s: of_nights(&|d, _| Some(sleep::need(d, &m.history, &m.sleep_settings).total_s)),
        in_bed_s: of_nights(&|_, n| n.in_bed_s),
        efficiency: of_nights(&|_, n| n.in_bed_s.filter(|b| *b > 0.0).map(|b| (n.asleep_s / b).min(1.0))),
        deep_s: of_nights(&|_, n| n.deep_s),
        rem_s: of_nights(&|_, n| n.rem_s),
        light_s: of_garmin(&|g| g.sleep_light_seconds.map(|v| v as f64)),
        awake_s: of_garmin(&|g| g.sleep_awake_seconds.map(|v| v as f64)),
        bed: usual.map(|u| clock_text(u.0)),
        wake: usual.map(|u| clock_text(u.1)),
        consistency,
        drift_min,
        hrv_ms: of_garmin(&|g| g.hrv_ms),
        resting_hr: of_garmin(&|g| g.resting_hr.map(|v| v as f64)),
    }
}

// The handlers

/// The date, time zone and range a request names, or every refused field.
fn request(
    date: &str,
    params: Result<Query<RangeParams>, QueryRejection>,
    id: &RequestId,
) -> Result<(NaiveDate, Zone, Range), ApiError> {
    const RANGE: &str = "must be week, month or six_months";
    let mut fields = Vec::new();
    let date = check_date(date).map_err(|f| fields.push(f)).ok();
    let (zone, range) = match params {
        Ok(Query(p)) => {
            let zone = zone_of(p.time_zone.as_deref()).map_err(|f| fields.push(f)).ok();
            let range = match p.range.as_deref() {
                Some("week") => Some(Range::Week),
                Some("month") => Some(Range::Month),
                Some("six_months") => Some(Range::SixMonths),
                _ => {
                    fields.push(FieldError::new("range", RANGE));
                    None
                }
            };
            (zone, range)
        }
        Err(_) => {
            fields.push(FieldError::new("range", RANGE));
            (None, None)
        }
    };
    match (date, zone, range) {
        (Some(d), Some(z), Some(r)) if fields.is_empty() => Ok((d, z, r)),
        _ => Err(ApiError::invalid_request(fields, id)),
    }
}

/// `GET /api/v1/days/{date}/recovery/range?range=&time_zone=`.
pub async fn get_recovery_range(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(date): Path<String>,
    params: Result<Query<RangeParams>, QueryRejection>,
) -> Result<Json<RecoveryRange>, ApiError> {
    let (date, zone, range) = request(&date, params, &id)?;
    let inputs = inputs_span(&state, &auth, date, zone, range.days(), &id).await?;
    Ok(Json(recovery_range(&Model::new(&inputs), range)))
}

/// `GET /api/v1/days/{date}/strain/range?range=&time_zone=`.
pub async fn get_strain_range(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(date): Path<String>,
    params: Result<Query<RangeParams>, QueryRejection>,
) -> Result<Json<StrainRange>, ApiError> {
    let (date, zone, range) = request(&date, params, &id)?;
    let inputs = inputs_span(&state, &auth, date, zone, range.days(), &id).await?;
    Ok(Json(strain_range(&Model::new(&inputs), range)))
}

/// `GET /api/v1/days/{date}/sleep/range?range=&time_zone=`.
pub async fn get_sleep_range(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(date): Path<String>,
    params: Result<Query<RangeParams>, QueryRejection>,
) -> Result<Json<SleepRange>, ApiError> {
    let (date, zone, range) = request(&date, params, &id)?;
    let inputs = inputs_span(&state, &auth, date, zone, range.days(), &id).await?;
    Ok(Json(sleep_range(&Model::new(&inputs), range)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn points_end_on_the_date_oldest_first() {
        let week = Range::Week.points(d("2026-03-04"));
        assert_eq!(week.len(), 7);
        assert_eq!(week[0], (d("2026-02-26"), d("2026-02-26")));
        assert_eq!(week[6], (d("2026-03-04"), d("2026-03-04")));
        assert_eq!(Range::Month.points(d("2026-03-04")).len(), 30);
        let six = Range::SixMonths.points(d("2026-03-04"));
        assert_eq!(six.len(), 26);
        assert_eq!(six[25], (d("2026-02-26"), d("2026-03-04")));
        assert_eq!(six[0].0, d("2026-03-04") - TimeDelta::days(181));
    }

    #[test]
    fn a_mean_score_takes_the_level_of_its_band() {
        assert_eq!(level_of(67), Level::Green);
        assert_eq!(level_of(66), Level::Yellow);
        assert_eq!(level_of(34), Level::Yellow);
        assert_eq!(level_of(33), Level::Red);
    }
}
