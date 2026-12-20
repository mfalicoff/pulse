//! `/api/v1/days/{date}…` (`contracts/openapi.yaml`, tag `days`): the day's scores assembled for Today, the
//! Recovery, Strain and Sleep details, and Train. Each handler reads the day's inputs once ([`super::load`]), computes
//! the scores ([`super::Model`]) and shapes what its screen shows. Messages name the field, never its value, and
//! nothing of the user's data is logged.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Extension, Path, Query, State};
use chrono::{Datelike, NaiveDate, TimeDelta};
use serde::{Deserialize, Serialize};

use super::{
    DaysError, GROUPS, GROWTH_SETS, Inputs, LastTrained, Model, REST, Scored, day_start, days_ending, last_trained,
    local_date, next_routine, primary_muscles, ready_at, routine_sets, template_sets, weekly_sets,
};
use crate::app::AppState;
use crate::auth::AuthUser;
use crate::db;
use crate::error::{ApiError, FieldError};
use crate::exercises::Muscle;
use crate::fuel;
use crate::health_samples::{MealType, Values};
use crate::insights::{self, Factor, Insight, MuscleNow, Note};
use crate::instant::rfc3339;
use crate::load::{self, Intensity, Method};
use crate::load_state;
use crate::macrofactor::Zone;
use crate::muscle_readiness::{self as mr, Band, MuscleReadiness};
use crate::readiness::{Level, SignalName};
use crate::recovery::{self, Cap, Input, Recovery};
use crate::request_id::RequestId;
use crate::sleep::{self, Missing as SleepMissingReason, Need, Part, SleepScore};
use crate::strain::{self, Target};
use crate::strength::{self, StrengthSession};

/// The earliest date the endpoints answer for.
pub const FIRST_DATE: &str = "2000-01-01";

#[derive(Debug, Deserialize)]
pub struct DayParams {
    #[serde(default)]
    pub time_zone: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct TrainParams {
    #[serde(default)]
    pub time_zone: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
}

// Shared parts

#[derive(Debug, Serialize)]
pub struct TargetView {
    pub low: f64,
    pub high: f64,
}

impl From<Target> for TargetView {
    fn from(t: Target) -> Self {
        TargetView { low: t.low, high: t.high }
    }
}

#[derive(Debug, Serialize)]
pub struct DayValue {
    pub date: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct DayActivity {
    pub id: String,
    pub sport: String,
    pub type_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub start_at: String,
    pub duration_s: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub utc_offset_min: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_hr: Option<f64>,
    pub sources: Vec<String>,
    pub tss: f64,
    pub tss_method: &'static str,
    pub strain: f64,
}

fn method_name(m: Method) -> &'static str {
    match m {
        Method::Power => "power",
        Method::Pace => "pace",
        Method::HeartRate => "heart_rate",
        Method::Effort => "effort",
    }
}

impl DayActivity {
    fn of(s: &Scored, settings: &strain::Settings) -> DayActivity {
        let a = &s.activity;
        let mut sources: Vec<String> = Vec::new();
        for r in &a.recordings {
            if !sources.contains(&r.source) {
                sources.push(r.source.clone());
            }
        }
        DayActivity {
            id: a.id.clone(),
            sport: a.sport.clone(),
            type_key: a.type_key.value.clone(),
            name: a.name.as_ref().map(|n| n.value.clone()),
            start_at: rfc3339(a.start_at.value),
            duration_s: a.duration_s.value.max(0.0),
            utc_offset_min: a.utc_offset_min.as_ref().map(|o| o.value),
            distance_m: a.distance_m.as_ref().map(|d| d.value),
            avg_hr: a.avg_hr.as_ref().map(|d| d.value),
            sources,
            tss: s.stress.tss.max(0.0),
            tss_method: method_name(s.stress.method),
            strain: s.strain(settings),
        }
    }
}

pub(super) fn level_name(l: Level) -> &'static str {
    match l {
        Level::Green => "green",
        Level::Yellow => "yellow",
        Level::Red => "red",
    }
}

fn recovery_status(r: &Recovery) -> &'static str {
    match r.status {
        recovery::Status::Scored => "scored",
        recovery::Status::Calibrating => "calibrating",
        recovery::Status::Unavailable => "unavailable",
    }
}

pub(super) fn input_name(i: Input) -> &'static str {
    match i {
        Input::Hrv => "hrv",
        Input::RestingHr => "resting_hr",
        Input::Sleep => "sleep",
        Input::Stress => "stress",
    }
}

fn sleep_status(s: &SleepScore) -> &'static str {
    match s.status {
        sleep::Status::Scored => "scored",
        sleep::Status::Calibrating => "calibrating",
        sleep::Status::NoSleep => "no_sleep",
    }
}

fn band_name(b: Band) -> &'static str {
    match b {
        Band::Ready => "ready",
        Band::Trainable => "trainable",
        Band::Recovering => "recovering",
        Band::Rest => "rest",
    }
}

pub(super) fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

// Today

#[derive(Debug, Serialize)]
pub struct Day {
    pub date: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub synced_at: Option<String>,
    pub recovery: RecoverySummary,
    pub strain: StrainSummary,
    pub sleep: SleepSummary,
    pub fuel: FuelSummary,
    pub muscles: MuscleSummary,
    pub timeline: Vec<TimelineItem>,
    pub insights: Vec<Insight>,
}

#[derive(Debug, Serialize)]
pub struct RecoverySummary {
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hrv_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hrv_change_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resting_hr: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resting_hr_change: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asleep_s: Option<f64>,
    pub missing: Vec<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct StrainSummary {
    pub strain: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<TargetView>,
    pub missing: Vec<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct SleepSummary {
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asleep_s: Option<f64>,
    pub need_s: f64,
}

#[derive(Debug, Serialize)]
pub struct FuelSummary {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<i64>,
    pub provisional: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub energy_kcal: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub energy_target_kcal: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protein_g: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub carbohydrate_g: Option<f64>,
    pub missing: Vec<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct RangeView {
    pub low: f64,
    pub high: f64,
}

impl From<mr::Range> for RangeView {
    fn from(r: mr::Range) -> Self {
        RangeView { low: r.low, high: r.high }
    }
}

#[derive(Debug, Serialize)]
pub struct MuscleOverall {
    pub readiness: f64,
    pub band: &'static str,
    pub estimated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<RangeView>,
}

#[derive(Debug, Serialize)]
pub struct MuscleSummary {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overall: Option<MuscleOverall>,
    pub rest: Vec<Muscle>,
}

#[derive(Debug, Serialize)]
pub struct TimelineItem {
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_at: Option<String>,
    pub sources: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meals: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meal_details: Option<Vec<TimelineMeal>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub energy_kcal: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activity: Option<DayActivity>,
    #[serde(skip)]
    order: i64,
}

/// One meal of the day's timeline: when it started and, when its entries name one, its meal type.
#[derive(Debug, PartialEq, Serialize)]
pub struct TimelineMeal {
    pub start_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meal_type: Option<MealType>,
}

/// The day's meals from its food entries whose time is known, `(start, meal type)` with each entry's
/// `(time, meal type)`: entries no more than [`fuel::MEAL_GAP_MINUTES`] apart are one meal (as Fuel's timing counts
/// them). A meal's type is the one most of its entries name, the earliest of a tie; `None` when none names one.
fn meal_groups(mut entries: Vec<(i64, Option<MealType>)>) -> Vec<(i64, Option<MealType>)> {
    entries.sort_by_key(|(at, _)| *at);
    let mut groups: Vec<(i64, Vec<MealType>)> = Vec::new();
    let mut last: Option<i64> = None;
    for (at, meal_type) in entries {
        if last.is_none_or(|l| at - l > fuel::MEAL_GAP_MINUTES * 60_000) {
            groups.push((at, Vec::new()));
        }
        let group = groups.last_mut().expect("a meal");
        group.1.extend(meal_type.filter(|t| *t != MealType::Unknown));
        last = Some(at);
    }
    groups
        .into_iter()
        .map(|(start, types)| {
            let mut best: Option<(MealType, usize)> = None;
            for t in &types {
                let n = types.iter().filter(|u| *u == t).count();
                if best.is_none_or(|(_, b)| n > b) {
                    best = Some((*t, n));
                }
            }
            (start, best.map(|(t, _)| t))
        })
        .collect()
}

fn recovery_summary(m: &Model) -> RecoverySummary {
    let r = m.recovery(m.inputs.date);
    let hrv = r.readiness.signal(SignalName::Hrv);
    let rhr = r.readiness.signal(SignalName::RestingHr);
    RecoverySummary {
        status: recovery_status(&r),
        score: r.score,
        level: r.readiness.level.map(level_name),
        title: r.readiness.title(),
        hrv_ms: hrv.value,
        hrv_change_pct: match (hrv.value, hrv.baseline) {
            (Some(v), Some(b)) if b > 0.0 => Some(round1((v - b) / b * 100.0)),
            _ => None,
        },
        resting_hr: rhr.value,
        resting_hr_change: rhr.value.zip(rhr.baseline).map(|(v, b)| round1(v - b)),
        asleep_s: m.history.nights.get(&m.inputs.date).map(|n| n.asleep_s),
        missing: r.missing.iter().map(|(i, _)| input_name(*i)).collect(),
    }
}

fn strain_missing(s: &strain::Strain) -> Vec<&'static str> {
    s.missing
        .iter()
        .map(|m| match m {
            strain::Missing::Steps => "steps",
        })
        .collect()
}

fn fuel_missing(m: fuel::Missing) -> &'static str {
    match m {
        fuel::Missing::Food => "food",
        fuel::Missing::Expenditure => "energy_target",
        fuel::Missing::BodyWeight => "weight",
        fuel::Missing::MealTimes => "meal_times",
        fuel::Missing::Bedtime => "bedtime",
    }
}

fn overall_view(r: &MuscleReadiness) -> Option<MuscleOverall> {
    r.overall.as_ref().map(|o| MuscleOverall {
        readiness: o.readiness,
        band: band_name(o.band),
        estimated: o.estimated,
        range: o.range.map(RangeView::from),
    })
}

/// Lowest readiness first, ties in [`Muscle::ALL`]'s order.
fn lowest_first(r: &MuscleReadiness) -> Vec<&mr::MuscleState> {
    let mut muscles: Vec<&mr::MuscleState> = r.muscles.iter().collect();
    muscles.sort_by(|a, b| a.readiness.total_cmp(&b.readiness));
    muscles
}

fn sources_of(samples: &[&crate::health_samples::StoredSample]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in samples {
        let name = s.source.as_str().to_owned();
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

fn timeline(m: &Model) -> Vec<TimelineItem> {
    let date = m.inputs.date;
    let mut items = Vec::new();
    let empty = |kind: &'static str| TimelineItem {
        kind,
        start_at: None,
        end_at: None,
        sources: Vec::new(),
        score: None,
        meals: None,
        meal_details: None,
        energy_kcal: None,
        activity: None,
        order: i64::MAX,
    };

    if let Some(night) = m.history.nights.get(&date).filter(|n| n.asleep_s > 0.0) {
        let garmin = m
            .inputs
            .garmin
            .iter()
            .any(|g| g.local_date == date.format("%Y-%m-%d").to_string() && g.sleep_seconds.is_some());
        let sources = if garmin {
            vec!["garmin".to_owned()]
        } else {
            let ds = date.format("%Y-%m-%d").to_string();
            let samples: Vec<_> = m
                .inputs
                .sleep_samples
                .iter()
                .filter(|s| {
                    s.end_at.is_some_and(|e| super::local_date(&m.inputs.zone, e) == date) || s.local_date == ds
                })
                .collect();
            sources_of(&samples)
        };
        let mut item = empty("sleep");
        item.start_at = night.bed_at.map(rfc3339);
        item.end_at = night.wake_at.map(rfc3339);
        item.order = night.bed_at.or(night.wake_at).unwrap_or(day_start(&m.inputs.zone, date));
        item.sources = sources;
        item.score = m.sleep(date).score;
        items.push(item);
    }

    let food = m.food_on(date);
    if !food.is_empty() {
        let meals = meal_groups(
            food.iter()
                .filter(|(e, _)| !e.time_unknown)
                .map(|(e, s)| {
                    let meal_type = match &s.values {
                        Values::Nutrition(n) => n.meal_type,
                        _ => None,
                    };
                    (e.at, meal_type)
                })
                .collect(),
        );
        let mut item = empty("meals");
        item.start_at = meals.first().map(|(t, _)| rfc3339(*t));
        item.order = meals.first().map_or(i64::MAX, |(t, _)| *t);
        item.sources = sources_of(&food.iter().map(|(_, s)| *s).collect::<Vec<_>>());
        item.meals = (!meals.is_empty()).then_some(meals.len() as i64);
        item.meal_details = (!meals.is_empty()).then(|| {
            meals.iter().map(|(t, meal_type)| TimelineMeal { start_at: rfc3339(*t), meal_type: *meal_type }).collect()
        });
        item.energy_kcal = fuel::Intake::of(&food.iter().map(|(e, _)| *e).collect::<Vec<_>>()).energy_kcal;
        items.push(item);
    } else if let Some(row) = m
        .inputs
        .nutrition
        .iter()
        .find(|r| r.local_date == date.format("%Y-%m-%d").to_string() && r.calories_kcal.is_some())
    {
        let mut item = empty("meals");
        item.sources = vec![row.source.clone()];
        item.energy_kcal = row.calories_kcal;
        items.push(item);
    }

    for s in m.activities_on(date) {
        let mut item = empty("activity");
        item.start_at = Some(rfc3339(s.activity.start_at.value));
        item.end_at = Some(rfc3339(s.end_at));
        item.order = s.activity.start_at.value;
        let view = DayActivity::of(s, &m.strain_settings);
        item.sources = view.sources.clone();
        item.activity = Some(view);
        items.push(item);
    }
    items.sort_by_key(|i| i.order);
    items
}

/// Each muscle as the insight rules read it: its readiness now, when it was last trained and the day it is ready.
fn muscles_now(m: &Model, r: &MuscleReadiness, last: &BTreeMap<Muscle, LastTrained>) -> Vec<MuscleNow> {
    let i = m.inputs;
    r.muscles
        .iter()
        .map(|st| MuscleNow {
            muscle: st.muscle,
            readiness: st.readiness,
            last_trained: last.get(&st.muscle).map(|l| l.date),
            ready_on: ready_at(st.muscle, st.fatigue, r.rate, i.now, &m.muscle_settings)
                .map(|t| local_date(&i.zone, t)),
        })
        .collect()
}

/// Today's "For you" cards, in the card's order: recovery and the strain target, the muscles to rest, the fuel to go.
fn day_insights(
    m: &Model,
    muscles: &[MuscleNow],
    intake: &fuel::Intake,
    targets: Option<&crate::nutrition::DayTargets>,
) -> Vec<Insight> {
    let i = m.inputs;
    let date = i.date;
    let r = m.recovery(date);
    let form = m.load_series().last().filter(|l| l.fitness > 0.0).map(|l| l.form());
    [
        insights::recovery_target(r.score, r.readiness.level, m.strain_target(date), form),
        insights::muscle_rest(muscles, date),
        insights::fuel_to_go(
            date == i.today,
            intake.carbohydrate_g,
            targets.map(|t| t.carbs_g),
            intake.protein_g,
            targets.map(|t| t.protein_g),
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn day(m: &Model) -> Day {
    let i = m.inputs;
    let date = i.date;
    let strain = m.strain(date);
    let sleep = m.sleep(date);
    let (fuel, intake, target, targets) = m.fuel(date);
    let sessions = m.strength_sessions();
    let sets = mr::work_sets(&sessions, &i.resolver);
    let cardio = m.cardio();
    let muscles = m.muscles(&sets, &cardio);
    let last = last_trained(&sets, &cardio, &m.muscle_settings, &i.zone, i.now);
    let now = muscles_now(m, &muscles, &last);
    Day {
        date: date.format("%Y-%m-%d").to_string(),
        synced_at: i.synced_at.map(rfc3339),
        recovery: recovery_summary(m),
        strain: StrainSummary {
            strain: strain.strain,
            target: m.strain_target(date).map(TargetView::from),
            missing: strain_missing(&strain),
        },
        sleep: SleepSummary {
            status: sleep_status(&sleep),
            score: sleep.score,
            asleep_s: sleep.night.map(|n| n.asleep_s),
            need_s: sleep.need.total_s,
        },
        fuel: FuelSummary {
            score: fuel.score,
            provisional: fuel.provisional,
            energy_kcal: intake.energy_kcal,
            energy_target_kcal: target,
            protein_g: intake.protein_g,
            carbohydrate_g: intake.carbohydrate_g,
            missing: fuel.missing.iter().map(|x| fuel_missing(*x)).collect(),
        },
        muscles: MuscleSummary {
            overall: overall_view(&muscles),
            rest: lowest_first(&muscles).into_iter().filter(|s| s.readiness < REST).map(|s| s.muscle).collect(),
        },
        timeline: timeline(m),
        insights: day_insights(m, &now, &intake, targets.as_ref()),
    }
}

// Recovery

#[derive(Debug, Serialize)]
pub struct RecoveryDay {
    pub date: String,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strain_target: Option<TargetView>,
    pub components: Vec<RecoveryComponent>,
    pub missing: Vec<RecoveryMissing>,
    pub caps: Vec<&'static str>,
    pub signals: Vec<RecoverySignal>,
    pub hrv: DaySeries,
    pub resting_hr: DaySeries,
    pub history: Vec<RecoveryHistoryDay>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history_note: Option<Note>,
    pub factors: Vec<Factor>,
}

#[derive(Debug, Serialize)]
pub struct RecoveryComponent {
    pub input: &'static str,
    pub z: f64,
    pub weight: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseline: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct RecoveryMissing {
    pub input: &'static str,
    pub reason: &'static str,
}

#[derive(Debug, Serialize)]
pub struct RecoverySignal {
    pub name: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseline: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub low: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub high: Option<f64>,
    pub judged: bool,
    pub off: bool,
    pub text: String,
}

#[derive(Debug, Serialize)]
pub struct DaySeries {
    pub days: Vec<DayValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub low: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub high: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseline: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct RecoveryHistoryDay {
    pub date: String,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<&'static str>,
}

fn missing_reason(why: recovery::Missing) -> &'static str {
    match why {
        recovery::Missing::NoData => "no_data",
        recovery::Missing::BuildingBaseline => "building_baseline",
    }
}

fn signal_name(n: SignalName) -> &'static str {
    match n {
        SignalName::Hrv => "hrv",
        SignalName::Sleep => "sleep",
        SignalName::RestingHr => "resting_hr",
        SignalName::BodyBattery => "body_battery",
    }
}

/// The rows of "Things that moved it": last night's drinks, the last meal before bed and a hard day before.
fn recovery_factors(m: &Model, r: &Recovery) -> Vec<Factor> {
    let i = m.inputs;
    let date = i.date;
    let drinks = i.check_ins.get(&date).and_then(|c| c.check_in.alcohol_drinks);
    let earlier: Vec<insights::Morning> = i
        .check_ins
        .iter()
        .filter(|(d, _)| **d < date)
        .map(|(d, c)| insights::Morning {
            date: *d,
            drinks: c.check_in.alcohol_drinks,
            hrv: m.nights.get(d).and_then(|n| n.hrv),
        })
        .collect();
    let bed_at = m.history.nights.get(&date).and_then(|n| n.bed_at);
    let last_meal = [date - TimeDelta::days(1), date]
        .into_iter()
        .flat_map(|d| m.food_on(d))
        .filter(|(e, _)| !e.time_unknown && bed_at.is_some_and(|b| e.at < b))
        .map(|(e, _)| e.at)
        .max();
    let strain: Vec<(NaiveDate, f64)> =
        (1..=insights::HARD_DAYS_BACK).map(|n| date - TimeDelta::days(n)).map(|d| (d, m.strain(d).strain)).collect();
    [
        insights::alcohol(drinks, &earlier),
        insights::last_meal(last_meal, bed_at),
        insights::hard_day(date, &strain, r.readiness.level),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The note under the last 7 days.
fn recovery_week_note(m: &Model) -> Option<Note> {
    let i = m.inputs;
    let week: Vec<insights::RecoveryMorning> = days_ending(i.date, 7)
        .into_iter()
        .map(|d| {
            let r = m.recovery(d);
            let check_in = i.check_ins.get(&d).map(|c| &c.check_in);
            insights::RecoveryMorning {
                date: d,
                score: r.score,
                level: r.readiness.level,
                asleep_s: m.history.nights.get(&d).map(|n| n.asleep_s),
                need_s: Some(sleep::need(d, &m.history, &m.sleep_settings).total_s),
                strain_before: (1..=2).map(|n| m.strain(d - TimeDelta::days(n)).strain).collect(),
                drinks: check_in.and_then(|c| c.alcohol_drinks),
                ill: check_in.is_some_and(|c| c.ill),
            }
        })
        .collect();
    insights::recovery_week(i.date, &week)
}

fn recovery_day(m: &Model) -> RecoveryDay {
    let date = m.inputs.date;
    let r = m.recovery(date);
    let tonight = m.nights.get(&date).copied().unwrap_or_default();
    let mean_of = |field: fn(&crate::readiness::Night) -> Option<f64>| {
        let past = crate::readiness::past(date, &m.nights, &m.thresholds, field);
        (!past.is_empty()).then(|| crate::readiness::fmean(&past))
    };
    let need = sleep::need(date, &m.history, &m.sleep_settings).total_s;
    let components = r
        .components
        .iter()
        .map(|c| {
            let (value, baseline) = match c.input {
                Input::Hrv => (tonight.hrv, mean_of(|n| n.hrv)),
                Input::RestingHr => (tonight.resting_hr, mean_of(|n| n.resting_hr)),
                Input::Sleep => (tonight.sleep, Some(need)),
                Input::Stress => (tonight.stress, mean_of(|n| n.stress)),
            };
            RecoveryComponent { input: input_name(c.input), z: c.z, weight: c.weight, value, baseline }
        })
        .collect();
    let series = |name: SignalName, field: fn(&crate::readiness::Night) -> Option<f64>| {
        let signal = r.readiness.signal(name);
        DaySeries {
            days: days_ending(date, 14)
                .into_iter()
                .map(|d| DayValue { date: d.format("%Y-%m-%d").to_string(), value: m.nights.get(&d).and_then(field) })
                .collect(),
            low: signal.low,
            high: signal.high,
            baseline: signal.baseline,
        }
    };
    RecoveryDay {
        date: date.format("%Y-%m-%d").to_string(),
        status: recovery_status(&r),
        score: r.score,
        level: r.readiness.level.map(level_name),
        title: r.readiness.title(),
        reason: r.readiness.reason(),
        strain_target: strain::target(&r, &m.strain_settings).map(TargetView::from),
        components,
        missing: r
            .missing
            .iter()
            .map(|(i, why)| RecoveryMissing { input: input_name(*i), reason: missing_reason(*why) })
            .collect(),
        caps: r
            .caps
            .iter()
            .map(|c| match c {
                Cap::Illness => "illness",
                Cap::EnergyDeficit => "energy_deficit",
            })
            .collect(),
        signals: r
            .readiness
            .signals
            .iter()
            .map(|s| RecoverySignal {
                name: signal_name(s.name),
                value: s.value,
                baseline: s.baseline,
                low: s.low,
                high: s.high,
                judged: s.judged,
                off: s.off,
                text: s.text(),
            })
            .collect(),
        hrv: series(SignalName::Hrv, |n| n.hrv),
        resting_hr: series(SignalName::RestingHr, |n| n.resting_hr),
        history: days_ending(date, 7)
            .into_iter()
            .map(|d| {
                let r = m.recovery(d);
                RecoveryHistoryDay {
                    date: d.format("%Y-%m-%d").to_string(),
                    status: recovery_status(&r),
                    score: r.score,
                    level: r.readiness.level.map(level_name),
                }
            })
            .collect(),
        history_note: recovery_week_note(m),
        factors: recovery_factors(m, &r),
    }
}

// Strain

#[derive(Debug, Serialize)]
pub struct StrainDay {
    pub date: String,
    pub strain: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<TargetView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_note: Option<Note>,
    pub tss: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steps: Option<f64>,
    pub steps_tss: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steps_strain: Option<f64>,
    pub missing: Vec<&'static str>,
    pub activities: Vec<DayActivity>,
    pub through_day: Vec<StrainPoint>,
    pub heart_rate_zones: Vec<ZoneSeconds>,
    pub load: TrainingLoad,
    pub history: Vec<DayValue>,
}

#[derive(Debug, Serialize)]
pub struct StrainPoint {
    pub at: String,
    pub strain: f64,
}

#[derive(Debug, Serialize)]
pub struct ZoneSeconds {
    pub zone: u8,
    pub seconds: i64,
}

#[derive(Debug, Serialize)]
pub struct TrainingLoad {
    pub fitness: f64,
    pub fatigue: f64,
    pub form: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acute_chronic: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ramp: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<load_state::State>,
}

/// Fitness, fatigue and form at the end of the date, with the ratio, the ramp and the state.
pub(super) fn training_load(m: &Model) -> TrainingLoad {
    let series = m.load_series();
    let last = series.last().copied();
    TrainingLoad {
        fitness: last.map_or(0.0, |l| l.fitness),
        fatigue: last.map_or(0.0, |l| l.fatigue),
        form: last.map_or(0.0, |l| l.form()),
        acute_chronic: last.and_then(|l| l.acute_chronic()),
        ramp: load::ramp(&series),
        state: load_state::state(&series, &m.load_state_settings),
    }
}

fn strain_day(m: &Model) -> StrainDay {
    let i = m.inputs;
    let date = i.date;
    let s = m.strain(date);
    let today = m.activities_on(date);
    let windows: Vec<(i64, i64)> = today.iter().map(|a| (a.activity.start_at.value, a.end_at)).collect();

    // Strain through the day: each activity's TSS at its end, each stretch of steps' TSS (outside the activities) at
    // its end.
    let mut events: Vec<(i64, f64)> = today.iter().map(|a| (a.end_at, a.stress.tss.max(0.0))).collect();
    for st in m.steps.get(&date).into_iter().flatten() {
        let outside = strain::steps_outside(std::slice::from_ref(st), &windows).unwrap_or(0.0);
        events.push((st.end.min(i.now), strain::steps_tss(outside, &m.strain_settings)));
    }
    events.sort_by_key(|a| a.0);
    let mut through_day = vec![StrainPoint { at: rfc3339(day_start(&i.zone, date)), strain: 0.0 }];
    let mut total = 0.0;
    for (at, tss) in events {
        total += tss;
        through_day.push(StrainPoint { at: rfc3339(at), strain: strain::from_tss(total, &m.strain_settings) });
    }

    let mut zones: BTreeMap<u8, i64> = BTreeMap::new();
    for a in &today {
        for (z, secs) in i.recorded.get(&a.activity.id).map(|r| &r.heart_rate_zones).into_iter().flatten() {
            *zones.entry(*z).or_insert(0) += secs;
        }
    }

    StrainDay {
        date: date.format("%Y-%m-%d").to_string(),
        strain: s.strain,
        target: m.strain_target(date).map(TargetView::from),
        target_note: insights::strain_target(s.strain, m.strain_target(date), date == i.today),
        tss: s.tss,
        steps: s.steps,
        steps_tss: s.steps_tss,
        steps_strain: s.steps.map(|_| s.steps_strain),
        missing: strain_missing(&s),
        activities: today.iter().map(|a| DayActivity::of(a, &m.strain_settings)).collect(),
        through_day,
        heart_rate_zones: zones.into_iter().map(|(zone, seconds)| ZoneSeconds { zone, seconds }).collect(),
        load: training_load(m),
        history: days_ending(date, 7)
            .into_iter()
            .map(|d| DayValue { date: d.format("%Y-%m-%d").to_string(), value: Some(m.strain(d).strain) })
            .collect(),
    }
}

// Sleep

#[derive(Debug, Serialize)]
pub struct SleepDay {
    pub date: String,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<u8>,
    pub components: Vec<SleepComponent>,
    pub missing: Vec<SleepMissing>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub night: Option<SleepNight>,
    pub need: SleepNeed,
    pub tonight: SleepTonight,
    pub consistency: Vec<SleepTimes>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drift_min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub consistency_note: Option<Note>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hrv_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resting_hr: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lowest_hr: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lowest_hr_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub breathing_rate: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overnight_note: Option<Note>,
}

#[derive(Debug, Serialize)]
pub struct SleepComponent {
    pub part: &'static str,
    pub score: f64,
    pub weight: f64,
}

#[derive(Debug, Serialize)]
pub struct SleepMissing {
    pub part: &'static str,
    pub reason: &'static str,
}

#[derive(Debug, Serialize)]
pub struct SleepNight {
    pub asleep_s: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_bed_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deep_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rem_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub awake_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub efficiency: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bed_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wake_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub utc_offset_min: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stages: Option<Vec<sleep::SpanView>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub awake_count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deep_usual: Option<sleep::Usual>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rem_usual: Option<sleep::Usual>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light_usual: Option<sleep::Usual>,
}

#[derive(Debug, Serialize)]
pub struct SleepNeed {
    pub total_s: f64,
    pub baseline_s: f64,
    pub baseline_learned: bool,
    pub strain_s: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strain: Option<f64>,
    pub debt_s: f64,
    pub repayment_s: f64,
    pub naps_s: f64,
}

#[derive(Debug, Serialize)]
pub struct SleepTonight {
    pub need: SleepNeed,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wake: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bed_by: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SleepTimes {
    pub date: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bed_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wake_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub utc_offset_min: Option<i64>,
}

fn part_name(p: Part) -> &'static str {
    match p {
        Part::Duration => "duration",
        Part::Consistency => "consistency",
        Part::Efficiency => "efficiency",
        Part::Restorative => "restorative",
    }
}

fn need_view(n: Need, strain: Option<f64>) -> SleepNeed {
    SleepNeed {
        total_s: n.total_s,
        baseline_s: n.baseline_s,
        baseline_learned: n.baseline_learned,
        strain_s: n.strain_s,
        strain,
        debt_s: n.debt_s,
        repayment_s: n.repayment_s,
        naps_s: n.naps_s,
    }
}

/// Minutes past midnight as `HH:MM`.
pub(super) fn clock_text(minutes: f64) -> String {
    let m = (minutes.round() as i64).rem_euclid(1440);
    format!("{:02}:{:02}", m / 60, m % 60)
}

fn sleep_day(m: &Model) -> SleepDay {
    let i = m.inputs;
    let date = i.date;
    let score = m.sleep(date);
    let ds = date.format("%Y-%m-%d").to_string();
    let garmin = i.garmin.iter().find(|g| g.local_date == ds);
    let stage_usual = sleep::stage_usual(date, &m.history, &m.sleep_settings);
    let night = score.night.map(|n| SleepNight {
        asleep_s: n.asleep_s,
        in_bed_s: n.in_bed_s,
        deep_s: n.deep_s,
        rem_s: n.rem_s,
        light_s: n.light_s,
        awake_s: n.awake_s,
        efficiency: n.in_bed_s.filter(|b| *b > 0.0).map(|b| (n.asleep_s / b).min(1.0)),
        bed_at: n.bed_at.map(rfc3339),
        wake_at: n.wake_at.map(rfc3339),
        utc_offset_min: n.utc_offset_min,
        stages: m.history.stages.get(&date).map(|spans| spans.iter().map(sleep::SpanView::of).collect()),
        awake_count: n.awake_count,
        deep_usual: stage_usual.deep,
        rem_usual: stage_usual.rem,
        light_usual: stage_usual.light,
    });
    let strain_before = |d: NaiveDate| m.history.strain.get(&(d - TimeDelta::days(1))).copied();

    // The week's nights, and the drift of this one from the 7 before (as the score's consistency reckons it).
    let week = days_ending(date, 7);
    let consistency = week
        .iter()
        .map(|d| {
            let n = m.history.nights.get(d);
            SleepTimes {
                date: d.format("%Y-%m-%d").to_string(),
                bed_at: n.and_then(|n| n.bed_at).map(rfc3339),
                wake_at: n.and_then(|n| n.wake_at).map(rfc3339),
                utc_offset_min: n.and_then(|n| n.utc_offset_min),
            }
        })
        .collect();
    let before: Vec<(f64, f64)> =
        days_ending(date - TimeDelta::days(1), u64::from(m.sleep_settings.consistency_nights))
            .iter()
            .filter_map(|d| m.history.nights.get(d).and_then(|n| n.clock()))
            .collect();
    let enough = |v: &[(f64, f64)]| v.len() >= m.sleep_settings.consistency_min_nights as usize;
    let usual = |v: &[(f64, f64)]| {
        (
            sleep::clock_mean(&v.iter().map(|c| c.0).collect::<Vec<_>>()),
            sleep::clock_mean(&v.iter().map(|c| c.1).collect::<Vec<_>>()),
        )
    };
    let drift_min = match score.night.and_then(|n| n.clock()) {
        Some((bed, wake)) if enough(&before) => {
            let (ub, uw) = usual(&before);
            Some((sleep::clock_distance(bed, ub) + sleep::clock_distance(wake, uw)) / 2.0)
        }
        _ => None,
    };

    // Tonight: the need of the night ending tomorrow, and a bedtime that meets it at the usual wake time.
    let tomorrow = date + TimeDelta::days(1);
    let tonight_need = sleep::need(tomorrow, &m.history, &m.sleep_settings);
    let recent: Vec<(f64, f64)> = week.iter().filter_map(|d| m.history.nights.get(d).and_then(|n| n.clock())).collect();
    let wake = enough(&recent).then(|| usual(&recent).1);
    let efficiency = night.as_ref().and_then(|n| n.efficiency).filter(|e| *e > 0.0).unwrap_or(1.0);
    let bed_by = wake.map(|w| clock_text(w - tonight_need.total_s / efficiency / 60.0));

    let nights: Vec<insights::NightTimes> = week
        .iter()
        .map(|d| {
            let n = m.history.nights.get(d);
            insights::NightTimes {
                date: *d,
                bed_min: n.and_then(|n| n.clock()).map(|c| c.0),
                asleep_s: n.map(|n| n.asleep_s),
                need_s: Some(sleep::need(*d, &m.history, &m.sleep_settings).total_s),
                recovery: m.recovery(*d).score,
            }
        })
        .collect();
    let r = m.recovery(date);
    let against = |name: SignalName| {
        let s = r.readiness.signal(name);
        s.value.zip(s.baseline)
    };

    SleepDay {
        date: ds,
        status: sleep_status(&score),
        score: score.score,
        components: score
            .components
            .iter()
            .map(|c| SleepComponent { part: part_name(c.part), score: c.score, weight: c.weight })
            .collect(),
        missing: score
            .missing
            .iter()
            .map(|(p, why)| SleepMissing {
                part: part_name(*p),
                reason: match why {
                    SleepMissingReason::NoData => "no_data",
                    SleepMissingReason::BuildingBaseline => "building_baseline",
                },
            })
            .collect(),
        night,
        need: need_view(score.need, strain_before(date)),
        tonight: SleepTonight {
            need: need_view(tonight_need, strain_before(tomorrow)),
            wake: wake.map(clock_text),
            bed_by,
        },
        consistency,
        drift_min,
        consistency_note: insights::sleep_consistency(date, &nights),
        hrv_ms: garmin.and_then(|g| g.hrv_ms),
        resting_hr: garmin.and_then(|g| g.resting_hr).map(|v| v as f64),
        lowest_hr: garmin.and_then(|g| g.sleep_lowest_hr).map(|v| v as f64),
        lowest_hr_at: garmin.and_then(|g| g.sleep_lowest_hr.and(g.sleep_lowest_hr_at)).map(rfc3339),
        breathing_rate: garmin.and_then(|g| g.sleep_respiration_avg),
        overnight_note: insights::overnight(against(SignalName::RestingHr), against(SignalName::Hrv)),
    }
}

// Train

#[derive(Debug, Serialize)]
pub struct TrainDay {
    pub date: String,
    pub at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overall: Option<MuscleOverall>,
    pub muscles: Vec<MuscleReadinessEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_routine: Option<NextRoutine>,
    pub weekly_sets: WeeklySets,
    pub routines: Vec<RoutinePreview>,
    pub missing: Vec<&'static str>,
    pub unmapped: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct MuscleReadinessEntry {
    pub muscle: Muscle,
    pub readiness: f64,
    pub band: &'static str,
    pub estimated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<RangeView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_trained: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_sets: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_activity: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ready_at: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct NextRoutine {
    pub routine_id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub est_strain: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub advice: Option<Note>,
}

#[derive(Debug, Serialize)]
pub struct WeeklySets {
    pub from: String,
    pub to: String,
    pub growth_low: f64,
    pub growth_high: f64,
    pub groups: Vec<GroupSets>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<Note>,
}

#[derive(Debug, Serialize)]
pub struct GroupSets {
    pub group: &'static str,
    pub sets: f64,
}

#[derive(Debug, Serialize)]
pub struct RoutinePreview {
    pub routine_id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    pub not_ready: Vec<Muscle>,
    pub after: Vec<MuscleAfter>,
}

#[derive(Debug, Serialize)]
pub struct MuscleAfter {
    pub muscle: Muscle,
    pub readiness: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<RangeView>,
}

fn mr_missing(x: mr::Missing) -> &'static str {
    match x {
        mr::Missing::Sets => "sets",
        mr::Missing::ExerciseMapping => "exercise_mapping",
        mr::Missing::RunDistance => "run_distance",
        mr::Missing::RideIntensity => "ride_intensity",
        mr::Missing::Recovery => "recovery",
        mr::Missing::Sleep => "sleep",
        mr::Missing::EnergyBalance => "energy_balance",
        mr::Missing::Protein => "protein",
    }
}

/// Train for the model's date. With `session`, a strength session, each routine's preview is that session done as
/// the routine: its template scaled by the session's length, landing at the session's end, the session's own sets
/// left out (so a linked session doesn't count twice), and the muscles not ready taken without it.
fn train_day(m: &Model, session: Option<&StrengthSession>) -> TrainDay {
    let i = m.inputs;
    let date = i.date;
    let s = &m.muscle_settings;
    let sessions = m.strength_sessions();
    let sets = mr::work_sets(&sessions, &i.resolver);
    let cardio = m.cardio();
    let now = m.muscles(&sets, &cardio);
    let last = last_trained(&sets, &cardio, s, &i.zone, i.now);

    let muscles = lowest_first(&now)
        .into_iter()
        .map(|st| {
            let l = last.get(&st.muscle);
            MuscleReadinessEntry {
                muscle: st.muscle,
                readiness: st.readiness,
                band: band_name(st.band),
                estimated: st.estimated,
                range: st.range.map(RangeView::from),
                last_trained: l.map(|l| l.date.format("%Y-%m-%d").to_string()),
                last_sets: l.and_then(|l| l.sets),
                last_activity: l.and_then(|l| l.what.clone()),
                ready_at: ready_at(st.muscle, st.fatigue, now.rate, i.now, s).map(rfc3339),
            }
        })
        .collect();

    let readings = muscles_now(m, &now, &last);
    let next_routine = next_routine(&sessions, &i.routines, date).map(|r| {
        let primary = primary_muscles(&routine_sets(r, &i.resolver, i.now));
        let trained: Vec<MuscleNow> = readings.iter().filter(|x| primary.contains(&x.muscle)).cloned().collect();
        NextRoutine {
            routine_id: r.id.clone(),
            name: r.name.clone(),
            est_strain: r.usual_minutes.filter(|m| *m > 0).map(|minutes| {
                strain::from_tss(load::effort_tss(minutes as f64 * 60.0, Intensity::Moderate), &m.strain_settings)
            }),
            advice: insights::routine_advice(&trained, date),
        }
    });

    let monday = date - TimeDelta::days(i64::from(date.weekday().num_days_from_monday()));
    let week = weekly_sets(&sets, &i.zone, monday, date, i.now);
    let groups: Vec<GroupSets> = GROUPS
        .iter()
        .map(|(group, muscles)| GroupSets {
            group,
            sets: muscles.iter().map(|mu| week.get(mu).copied().unwrap_or(0.0)).fold(0.0, f64::max),
        })
        .collect();
    let weekly_note = insights::weekly_sets(
        &groups.iter().map(|g| (g.group, g.sets)).collect::<Vec<_>>(),
        GROWTH_SETS.0,
        GROWTH_SETS.1,
        date,
    );

    let (base_sets, before) = match session {
        Some(session) => {
            let others: Vec<StrengthSession> =
                sessions.iter().filter(|s| s.activity.id != session.activity.id).cloned().collect();
            let base = mr::work_sets(&others, &i.resolver);
            let before = m.muscles(&base, &cardio);
            (base, Some(before))
        }
        None => (sets.clone(), None),
    };
    let before = before.as_ref().unwrap_or(&now);
    let routines = i
        .routines
        .iter()
        .map(|r| {
            let (added, scale) = match session {
                Some(session) => {
                    let a = &session.activity;
                    let duration_s = a.duration_s.value.max(0.0);
                    let template = strength::template(r, duration_s, &i.resolver);
                    let end = a.start_at.value + (duration_s * 1000.0) as i64;
                    let scale = template.scaled.then_some(template.scale);
                    (template_sets(&template, &i.resolver, end), scale)
                }
                None => (routine_sets(r, &i.resolver, i.now), None),
            };
            let primary = primary_muscles(&added);
            let mut all = base_sets.clone();
            all.extend(added);
            let after = m.muscles(&all, &cardio);
            let state = |r: &MuscleReadiness, mu: Muscle| r.muscles.iter().find(|x| x.muscle == mu).cloned();
            RoutinePreview {
                routine_id: r.id.clone(),
                name: r.name.clone(),
                scale,
                not_ready: primary
                    .iter()
                    .copied()
                    .filter(|mu| state(before, *mu).is_some_and(|x| x.readiness < REST))
                    .collect(),
                after: primary
                    .iter()
                    .filter_map(|mu| state(&after, *mu))
                    .map(|x| MuscleAfter {
                        muscle: x.muscle,
                        readiness: x.readiness,
                        range: x.range.map(RangeView::from),
                    })
                    .collect(),
            }
        })
        .collect();

    TrainDay {
        date: date.format("%Y-%m-%d").to_string(),
        at: rfc3339(i.now),
        overall: overall_view(&now),
        muscles,
        next_routine,
        weekly_sets: WeeklySets {
            from: monday.format("%Y-%m-%d").to_string(),
            to: date.format("%Y-%m-%d").to_string(),
            growth_low: GROWTH_SETS.0,
            growth_high: GROWTH_SETS.1,
            groups,
            note: weekly_note,
        },
        routines,
        missing: now.missing.iter().map(|x| mr_missing(*x)).collect(),
        unmapped: now.unmapped.clone(),
    }
}

// The handlers

/// A real date written `YYYY-MM-DD`, from [`FIRST_DATE`].
pub(super) fn check_date(date: &str) -> Result<NaiveDate, FieldError> {
    let parsed = (date.len() == 10).then(|| NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()).flatten();
    match parsed {
        Some(d) if (FIRST_DATE..="9999-12-30").contains(&date) => Ok(d),
        _ => Err(FieldError::new("date", "Use a date from 2000-01-01, as YYYY-MM-DD.")),
    }
}

pub(super) fn zone_of(name: Option<&str>) -> Result<Zone, FieldError> {
    match name {
        None => Ok(Zone::utc()),
        Some(name) => Zone::get(name)
            .ok_or_else(|| FieldError::new("time_zone", "must be an IANA time zone, such as Europe/Paris")),
    }
}

/// The date and time zone a request names, or every refused field.
fn request(
    date: &str,
    params: Result<Query<DayParams>, QueryRejection>,
    id: &RequestId,
) -> Result<(NaiveDate, Zone), ApiError> {
    let mut fields = Vec::new();
    let date = check_date(date).map_err(|f| fields.push(f)).ok();
    let zone = match params {
        Ok(Query(p)) => zone_of(p.time_zone.as_deref()).map_err(|f| fields.push(f)).ok(),
        Err(_) => {
            fields.push(FieldError::new("time_zone", "must be an IANA time zone, such as Europe/Paris"));
            None
        }
    };
    match (date, zone) {
        (Some(d), Some(z)) if fields.is_empty() => Ok((d, z)),
        _ => Err(ApiError::invalid_request(fields, id)),
    }
}

async fn inputs(
    state: &AppState,
    auth: &AuthUser,
    date: NaiveDate,
    zone: Zone,
    id: &RequestId,
) -> Result<Inputs, ApiError> {
    inputs_span(state, auth, date, zone, 1, id).await
}

/// The inputs of the `days` days ending on `date`, or the internal error, logged by kind alone.
pub(super) async fn inputs_span(
    state: &AppState,
    auth: &AuthUser,
    date: NaiveDate,
    zone: Zone,
    days: i64,
    id: &RequestId,
) -> Result<Inputs, ApiError> {
    super::load_span(&state.db, &auth.scope, date, zone, db::now_ms(), days).await.map_err(|e| {
        let kind = match e {
            DaysError::Database => "database",
            DaysError::Corrupt => "corrupt",
        };
        tracing::error!(kind, "reading a day's scores failed");
        ApiError::internal(id)
    })
}

/// `GET /api/v1/days/{date}?time_zone=`: Today.
pub async fn get_day(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(date): Path<String>,
    params: Result<Query<DayParams>, QueryRejection>,
) -> Result<Json<Day>, ApiError> {
    let (date, zone) = request(&date, params, &id)?;
    let inputs = inputs(&state, &auth, date, zone, &id).await?;
    Ok(Json(day(&Model::new(&inputs))))
}

/// `GET /api/v1/days/{date}/recovery?time_zone=`.
pub async fn get_recovery_day(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(date): Path<String>,
    params: Result<Query<DayParams>, QueryRejection>,
) -> Result<Json<RecoveryDay>, ApiError> {
    let (date, zone) = request(&date, params, &id)?;
    let inputs = inputs(&state, &auth, date, zone, &id).await?;
    Ok(Json(recovery_day(&Model::new(&inputs))))
}

/// `GET /api/v1/days/{date}/strain?time_zone=`.
pub async fn get_strain_day(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(date): Path<String>,
    params: Result<Query<DayParams>, QueryRejection>,
) -> Result<Json<StrainDay>, ApiError> {
    let (date, zone) = request(&date, params, &id)?;
    let inputs = inputs(&state, &auth, date, zone, &id).await?;
    Ok(Json(strain_day(&Model::new(&inputs))))
}

/// `GET /api/v1/days/{date}/sleep?time_zone=`.
pub async fn get_sleep_day(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(date): Path<String>,
    params: Result<Query<DayParams>, QueryRejection>,
) -> Result<Json<SleepDay>, ApiError> {
    let (date, zone) = request(&date, params, &id)?;
    let inputs = inputs(&state, &auth, date, zone, &id).await?;
    Ok(Json(sleep_day(&Model::new(&inputs))))
}

/// `GET /api/v1/days/{date}/train?time_zone=`.
pub async fn get_train_day(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(date): Path<String>,
    params: Result<Query<TrainParams>, QueryRejection>,
) -> Result<Json<TrainDay>, ApiError> {
    let (params, session_id) = match params {
        Ok(Query(p)) => (Ok(Query(DayParams { time_zone: p.time_zone })), p.session_id),
        Err(e) => (Err(e), None),
    };
    let (date, zone) = request(&date, params, &id)?;
    let inputs = inputs(&state, &auth, date, zone, &id).await?;
    let model = Model::new(&inputs);
    let session = match session_id {
        Some(session_id) => Some(model.strength_session(&session_id).ok_or_else(|| ApiError::not_found(&id))?),
        None => None,
    };
    Ok(Json(train_day(&model, session.as_ref())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meals_are_grouped_and_typed_by_most_of_their_entries() {
        const M: i64 = 60_000;
        let groups = meal_groups(vec![
            (600 * M, Some(MealType::Snack)),
            (0, Some(MealType::Unknown)),
            (10 * M, None),
            (300 * M, Some(MealType::Snack)),
            (320 * M, Some(MealType::Lunch)),
            (340 * M, Some(MealType::Lunch)),
            (370 * M, Some(MealType::Breakfast)),
            (601 * M, Some(MealType::Dinner)),
        ]);
        assert_eq!(
            groups,
            [(0, None), (300 * M, Some(MealType::Lunch)), (600 * M, Some(MealType::Snack))],
            "30 minutes apart joins; the type most entries name, the earliest of a tie; unknown names none"
        );
        assert!(meal_groups(Vec::new()).is_empty());
    }

    #[test]
    fn clock_text_wraps_round_midnight() {
        assert_eq!(clock_text(-15.0), "23:45");
        assert_eq!(clock_text(1440.0 + 61.0), "01:01");
        assert_eq!(clock_text(22.0 * 60.0 + 45.4), "22:45");
    }

    #[test]
    fn dates_are_checked() {
        assert!(check_date("2026-12-18").is_ok());
        assert!(check_date("1999-12-31").is_err());
        assert!(check_date("2026-02-30").is_err());
        assert!(check_date("2026-2-3").is_err());
    }
}
