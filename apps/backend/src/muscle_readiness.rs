//! Muscle fatigue and muscle readiness, per muscle and overall ([scoring.md, Muscle readiness](../../../docs/pulse/scoring.md#muscle-readiness-per-muscle-and-overall)).
//!
//! Each hard set adds fatigue to the muscles its exercise trains:
//!
//! F_set = w_m × E(RIR) × K(%1RM) × X_ex
//!
//! with `w_m` the muscle's weight in the exercise (1.0 primary, 0.5 secondary, 0.25 stabiliser), `E` the effort from
//! the reps in reserve, `K` the load against the lift's estimated 1RM and `X` the exercise modifier
//! ([`crate::exercises`]). A routine's template sets ([`crate::strength::Template`]) count at their exercise's RIR (2
//! unless the routine sets one) and K = 1, and are marked estimated: the muscles they reach get a range, from the same
//! sets at one RIR fewer and one more (RIR 1 and 3 by default).
//!
//! Cardio adds load at a lower weight, as hard-set equivalents: running per km (calves and quads, hamstrings and
//! glutes less, more with descent), cycling per 10 minutes at zone 3 or above (quads and glutes, calves less).
//!
//! Fatigue decays with a half-life by muscle size (18, 24 or 30 h), scaled by the recovery rate `r` of each day: the
//! day's recovery score, sleep, energy balance and protein. A slow day (`r` < 1) stretches the half-life, a good one
//! (`r` up to 1.15) shortens it. Readiness per muscle = 100 × e^(−F/C), with C the muscle's capacity in hard sets
//! (scaled by training age); overall = the mean readiness of the 6 muscles trained most in the last 14 days.
//!
//! Each user's half-lives can be longer than the defaults: [`Settings::half_life_factors`], learned from soreness
//! check-ins by [`crate::muscle_calibration`].
//!
//! Pure functions, no tables. Every constant is a setting with a default.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::activities::Activity;
use crate::exercises::{Mapping, Muscle, MuscleRole, Resolver, Role};
use crate::strength::StrengthSession;

const HOUR_MS: f64 = 3_600_000.0;
const DAY_MS: i64 = 86_400_000;

/// How long someone has trained: it scales every muscle's capacity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrainingAge {
    Beginner,
    Intermediate,
    Advanced,
}

/// A muscle's size class, which sets its half-life and capacity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Size {
    /// Biceps, triceps, side and rear delts, calves, forearms, abs.
    Small,
    /// Chest, front delts, lats, upper back.
    Medium,
    /// Quads, glutes, hamstrings, adductors, lower back: large or eccentric-loaded.
    Large,
}

/// The size class of a muscle.
pub fn size(muscle: Muscle) -> Size {
    use Muscle::*;
    match muscle {
        Biceps | Triceps | SideDelts | RearDelts | Calves | Forearms | Abs => Size::Small,
        Chest | FrontDelts | Lats | UpperBack => Size::Medium,
        Quads | Glutes | Hamstrings | Adductors | LowerBack => Size::Large,
    }
}

/// The constants of the model, each a setting with a default (`docs/pulse/scoring.md`, the model doc).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Half-lives in hours, by size.
    pub half_life_small_h: f64,
    pub half_life_medium_h: f64,
    pub half_life_large_h: f64,
    /// The user's own half-lives: a muscle's default half-life is multiplied by its factor here (learned from soreness
    /// check-ins, [`crate::muscle_calibration`]). A muscle without one keeps the default.
    pub half_life_factors: BTreeMap<Muscle, f64>,
    /// Capacities `C` in hard sets, by size.
    pub capacity_small: f64,
    pub capacity_medium: f64,
    pub capacity_large: f64,
    pub training_age: TrainingAge,
    /// `C` multiplier per training age.
    pub beginner_capacity: f64,
    pub advanced_capacity: f64,
    /// `E` at RIR 0, 1, 2, 3 and 4; RIR 5 and over is `effort_5_plus`. A fractional RIR is interpolated.
    pub effort: [f64; 5],
    pub effort_5_plus: f64,
    /// The RIR a set without one is taken at, and a template set's.
    pub default_rir: f64,
    /// The RIRs a template set's range is computed at: the high fatigue end and the low one. A template set with its
    /// own RIR moves its range by as much as its RIR differs from `default_rir`.
    pub range_rir_hard: f64,
    pub range_rir_easy: f64,
    /// `K`: below `low_pct` of 1RM, `low_load`, unless the set was at most `near_failure_rir` from failure; above
    /// `heavy_pct`, `heavy_load`; 1 in between.
    pub low_pct: f64,
    pub heavy_pct: f64,
    pub low_load: f64,
    pub heavy_load: f64,
    pub near_failure_rir: f64,
    /// Running: hard-set equivalents per km, and the km each 100 m of descent adds.
    pub run_per_km: f64,
    pub run_km_per_100m_descent: f64,
    /// Cycling: hard-set equivalents per 10 minutes at zone 3 or above.
    pub ride_per_10_hard_min: f64,
    /// The recovery rate `r`: each slowing condition multiplies it by `slow_factor`, never below `min_rate`.
    pub slow_factor: f64,
    pub min_rate: f64,
    pub slow_recovery_below: f64,
    pub slow_sleep_below_h: f64,
    /// Energy balance as a share of expenditure, in percent: a deficit over 25% is −25.
    pub slow_energy_below_pct: f64,
    pub slow_protein_below_g_per_kg: f64,
    /// `r` is `max_rate` with recovery at or above `fast_recovery_from`, energy balance at or above
    /// `fast_energy_from_pct` and protein at or above `fast_protein_from_g_per_kg`, with no slowing condition.
    pub max_rate: f64,
    pub fast_recovery_from: f64,
    pub fast_energy_from_pct: f64,
    pub fast_protein_from_g_per_kg: f64,
    /// Overall: the mean of this many muscles, the most trained in the last `overall_window_days`.
    pub overall_muscles: usize,
    pub overall_window_days: i64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            half_life_small_h: 18.0,
            half_life_medium_h: 24.0,
            half_life_large_h: 30.0,
            half_life_factors: BTreeMap::new(),
            capacity_small: 6.0,
            capacity_medium: 8.0,
            capacity_large: 8.0,
            training_age: TrainingAge::Intermediate,
            beginner_capacity: 0.75,
            advanced_capacity: 1.25,
            effort: [1.0, 0.9, 0.8, 0.65, 0.5],
            effort_5_plus: 0.3,
            default_rir: 2.0,
            range_rir_hard: 1.0,
            range_rir_easy: 3.0,
            low_pct: 0.60,
            heavy_pct: 0.85,
            low_load: 0.85,
            heavy_load: 1.15,
            near_failure_rir: 1.0,
            run_per_km: 0.15,
            run_km_per_100m_descent: 1.0,
            ride_per_10_hard_min: 0.15,
            slow_factor: 0.85,
            min_rate: 0.6,
            slow_recovery_below: 50.0,
            slow_sleep_below_h: 6.0,
            slow_energy_below_pct: -25.0,
            slow_protein_below_g_per_kg: 1.2,
            max_rate: 1.15,
            fast_recovery_from: 67.0,
            fast_energy_from_pct: 0.0,
            fast_protein_from_g_per_kg: 1.6,
            overall_muscles: 6,
            overall_window_days: 14,
        }
    }
}

impl Settings {
    /// The muscle's half-life in hours: its size's, times the user's factor for it.
    pub fn half_life_h(&self, muscle: Muscle) -> f64 {
        let base = match size(muscle) {
            Size::Small => self.half_life_small_h,
            Size::Medium => self.half_life_medium_h,
            Size::Large => self.half_life_large_h,
        };
        let factor = self.half_life_factors.get(&muscle).copied().filter(|f| f.is_finite() && *f > 0.0);
        base * factor.unwrap_or(1.0)
    }

    /// `C`: the muscle's capacity in hard sets, scaled by training age.
    pub fn capacity(&self, muscle: Muscle) -> f64 {
        let base = match size(muscle) {
            Size::Small => self.capacity_small,
            Size::Medium => self.capacity_medium,
            Size::Large => self.capacity_large,
        };
        base * match self.training_age {
            TrainingAge::Beginner => self.beginner_capacity,
            TrainingAge::Intermediate => 1.0,
            TrainingAge::Advanced => self.advanced_capacity,
        }
    }

    /// `E`: the effort of a set ending `rir` reps from failure.
    pub fn effort(&self, rir: f64) -> f64 {
        if !rir.is_finite() || rir <= 0.0 {
            return self.effort[0];
        }
        if rir >= 5.0 {
            return self.effort_5_plus;
        }
        let low = rir.floor() as usize;
        let high = if low + 1 >= 5 { self.effort_5_plus } else { self.effort[low + 1] };
        let t = rir - low as f64;
        self.effort[low] + (high - self.effort[low]) * t
    }

    /// `K`: the load factor of a set at `pct` of 1RM (0–1), ending `rir` reps from failure.
    pub fn load(&self, pct: f64, rir: f64) -> f64 {
        if !pct.is_finite() || pct <= 0.0 {
            1.0
        } else if pct > self.heavy_pct {
            self.heavy_load
        } else if pct < self.low_pct && rir > self.near_failure_rir {
            self.low_load
        } else {
            1.0
        }
    }
}

/// Epley's estimated 1RM, counting the reps left in reserve: load × (1 + (reps + RIR) / 30).
pub fn e1rm(weight_kg: f64, reps: f64, rir: f64) -> f64 {
    weight_kg * (1.0 + (reps + rir.max(0.0)) / 30.0)
}

/// Some hard sets of one exercise, done at one time.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkSet {
    /// Unix milliseconds, UTC: when the fatigue lands (the session's end).
    pub at: i64,
    pub exercise: String,
    /// The exercise it resolved to, `None` while unmapped.
    pub exercise_id: Option<String>,
    /// What it trains, `None` while unmapped: an unmapped exercise adds no fatigue.
    pub mapping: Option<Mapping>,
    /// How many sets, fractional for a scaled template.
    pub sets: f64,
    pub weight_kg: Option<f64>,
    pub reps: Option<f64>,
    pub rir: Option<f64>,
    /// A template set: its exercise's RIR, else [`Settings::default_rir`], K = 1, and a range.
    pub estimated: bool,
}

/// The hard sets of strength sessions: each logged set but the warm-ups, or the template's sets when the session has
/// none logged. Each lands at the session's end.
pub fn work_sets(sessions: &[StrengthSession], resolver: &Resolver) -> Vec<WorkSet> {
    let mut out = Vec::new();
    for session in sessions {
        let a = &session.activity;
        let at = a.start_at.value + (a.duration_s.value.max(0.0) * 1000.0) as i64;
        if let Some(logged) = &session.logged {
            for set in logged.sets.iter().filter(|s| !s.warmup && s.reps != Some(0.0)) {
                let resolved = resolver.resolve(set.exercise_id.as_deref(), &set.exercise);
                out.push(WorkSet {
                    at,
                    exercise: set.exercise.clone(),
                    exercise_id: resolved.as_ref().map(|r| r.exercise_id.clone()),
                    mapping: resolved.map(|r| r.mapping),
                    sets: 1.0,
                    weight_kg: set.weight_kg,
                    reps: set.reps,
                    rir: set.rir,
                    estimated: false,
                });
            }
        } else if let Some(template) = &session.template {
            for e in template.exercises.iter().filter(|e| e.sets > 0.0) {
                let resolved = resolver.resolve(e.exercise_id.as_deref(), &e.name);
                out.push(WorkSet {
                    at,
                    exercise: e.name.clone(),
                    exercise_id: resolved.as_ref().map(|r| r.exercise_id.clone()),
                    mapping: resolved.map(|r| r.mapping),
                    sets: e.sets,
                    weight_kg: None,
                    reps: None,
                    rir: Some(e.rir),
                    estimated: true,
                });
            }
        }
    }
    out
}

/// A cardio sport that loads the legs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardioKind {
    Run,
    Ride,
}

impl CardioKind {
    /// The muscles it loads: running calves and quads (hamstrings and glutes less), cycling quads and glutes (calves
    /// less).
    pub fn muscles(self) -> &'static [MuscleRole] {
        const RUN: [MuscleRole; 4] = [
            MuscleRole { muscle: Muscle::Calves, role: Role::Primary },
            MuscleRole { muscle: Muscle::Quads, role: Role::Primary },
            MuscleRole { muscle: Muscle::Hamstrings, role: Role::Secondary },
            MuscleRole { muscle: Muscle::Glutes, role: Role::Secondary },
        ];
        const RIDE: [MuscleRole; 3] = [
            MuscleRole { muscle: Muscle::Quads, role: Role::Primary },
            MuscleRole { muscle: Muscle::Glutes, role: Role::Primary },
            MuscleRole { muscle: Muscle::Calves, role: Role::Secondary },
        ];
        match self {
            CardioKind::Run => &RUN,
            CardioKind::Ride => &RIDE,
        }
    }
}

/// A run or a ride.
#[derive(Debug, Clone, PartialEq)]
pub struct Cardio {
    /// The merged activity's id.
    pub id: String,
    /// Unix milliseconds, UTC: its end.
    pub at: i64,
    pub kind: CardioKind,
    pub distance_m: Option<f64>,
    /// Total descent, from the FIT file's session.
    pub descent_m: Option<f64>,
    /// Minutes at zone 3 or above, from the time in zone.
    pub hard_minutes: Option<f64>,
}

impl Cardio {
    /// A run (`run`) or ride (`bike`) activity; `None` for any other sport. The descent and the minutes at zone 3 and
    /// above come from its FIT file and zones, when it has them.
    pub fn from_activity(activity: &Activity, descent_m: Option<f64>, hard_minutes: Option<f64>) -> Option<Cardio> {
        let kind = match activity.sport.as_str() {
            "run" => CardioKind::Run,
            "bike" => CardioKind::Ride,
            _ => return None,
        };
        Some(Cardio {
            id: activity.id.clone(),
            at: activity.start_at.value + (activity.duration_s.value.max(0.0) * 1000.0) as i64,
            kind,
            distance_m: activity.distance_m.as_ref().map(|d| d.value),
            descent_m,
            hard_minutes,
        })
    }

    /// Its load in hard-set equivalents; `None` when it lacks the data (a run's distance, a ride's time in zone).
    pub fn sets(&self, s: &Settings) -> Option<f64> {
        match self.kind {
            CardioKind::Run => {
                let km = self.distance_m.filter(|d| d.is_finite() && *d >= 0.0)? / 1000.0;
                let descent = self.descent_m.filter(|d| d.is_finite() && *d > 0.0).unwrap_or(0.0);
                Some((km + descent / 100.0 * s.run_km_per_100m_descent) * s.run_per_km)
            }
            CardioKind::Ride => {
                let minutes = self.hard_minutes.filter(|m| m.is_finite() && *m >= 0.0)?;
                Some(minutes / 10.0 * s.ride_per_10_hard_min)
            }
        }
    }
}

/// What the day did to recovery, from its start (Unix milliseconds, UTC) until the next day's.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DayContext {
    pub start: i64,
    /// The recovery score, 0–100.
    pub recovery: Option<f64>,
    pub sleep_h: Option<f64>,
    /// (intake − expenditure) ÷ expenditure, in percent: −30 is a 30% deficit.
    pub energy_balance_pct: Option<f64>,
    pub protein_g_per_kg: Option<f64>,
}

/// The recovery rate `r` of a day: 1 normally, under 1 (slower) for each of recovery under 50, sleep under 6 h, an
/// energy deficit over 25% and protein under 1.2 g/kg, up to 1.15 with high recovery, no deficit and enough protein.
/// An input the day doesn't have counts as neither slow nor fast.
pub fn rate(day: &DayContext, s: &Settings) -> f64 {
    let below = |v: Option<f64>, limit: f64| v.is_some_and(|v| v < limit);
    let at_least = |v: Option<f64>, limit: f64| v.is_some_and(|v| v >= limit);
    let slow = [
        below(day.recovery, s.slow_recovery_below),
        below(day.sleep_h, s.slow_sleep_below_h),
        below(day.energy_balance_pct, s.slow_energy_below_pct),
        below(day.protein_g_per_kg, s.slow_protein_below_g_per_kg),
    ]
    .into_iter()
    .filter(|b| *b)
    .count();
    if slow > 0 {
        return s.slow_factor.powi(slow as i32).max(s.min_rate);
    }
    if at_least(day.recovery, s.fast_recovery_from)
        && at_least(day.energy_balance_pct, s.fast_energy_from_pct)
        && at_least(day.protein_g_per_kg, s.fast_protein_from_g_per_kg)
    {
        return s.max_rate;
    }
    1.0
}

/// The hours of recovery between `from` and `to` (Unix milliseconds): each stretch of real time weighted by its day's
/// [`rate`]. Before the first day, and without days, the rate is 1.
fn effective_hours(from: i64, to: i64, days: &[DayContext], s: &Settings) -> f64 {
    if to <= from {
        return 0.0;
    }
    let mut total = 0.0;
    let mut t = from;
    let rate_at = |t: i64| days.iter().rev().find(|d| d.start <= t).map_or(1.0, |d| rate(d, s));
    while t < to {
        let next = days.iter().map(|d| d.start).filter(|&b| b > t).min().unwrap_or(i64::MAX).min(to);
        total += (next - t) as f64 / HOUR_MS * rate_at(t);
        t = next;
    }
    total
}

/// Readiness bands: 80–100 ready, 60–79 trainable (lighter), 40–59 recovering, under 40 rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Band {
    Ready,
    Trainable,
    Recovering,
    Rest,
}

pub fn band(readiness: f64) -> Band {
    if readiness >= 80.0 {
        Band::Ready
    } else if readiness >= 60.0 {
        Band::Trainable
    } else if readiness >= 40.0 {
        Band::Recovering
    } else {
        Band::Rest
    }
}

/// A readiness range, for muscles that template sets reached: `low` from the sets at RIR 1, `high` at RIR 3.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Range {
    pub low: f64,
    pub high: f64,
}

/// One muscle's state.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MuscleState {
    pub muscle: Muscle,
    /// F, in hard sets, decayed to now.
    pub fatigue: f64,
    /// 0–100, unrounded.
    pub readiness: f64,
    pub band: Band,
    /// Template sets still count in its fatigue: its readiness is estimated.
    pub estimated: bool,
    pub range: Option<Range>,
    /// Its load in the last [`Settings::overall_window_days`], undecayed: what ranks it for the overall.
    pub recent_load: f64,
}

/// The overall muscle readiness.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Overall {
    pub readiness: f64,
    pub band: Band,
    pub estimated: bool,
    pub range: Option<Range>,
    /// The muscles it is the mean of, most trained first.
    pub muscles: Vec<Muscle>,
}

/// An input the score had no data for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Missing {
    /// No strength sets at all: readiness comes from cardio alone.
    Sets,
    /// An exercise isn't mapped to muscles, so its sets add nothing (`unmapped` names them).
    ExerciseMapping,
    /// A run without a distance adds nothing.
    RunDistance,
    /// A ride without time in zone adds nothing.
    RideIntensity,
    /// Today has no recovery score, sleep, energy balance or protein: that part of the recovery rate is left at 1.
    Recovery,
    Sleep,
    EnergyBalance,
    Protein,
}

/// Muscle readiness at a moment.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MuscleReadiness {
    /// Unix milliseconds, UTC.
    pub at: i64,
    /// Every muscle, in [`Muscle::ALL`]'s order.
    pub muscles: Vec<MuscleState>,
    /// `None` when no muscle was trained in the window.
    pub overall: Option<Overall>,
    /// The recovery rate in force now.
    pub rate: f64,
    pub missing: Vec<Missing>,
    /// The exercises not mapped to muscles, each once, in the order met.
    pub unmapped: Vec<String>,
}

/// Fatigue added to one muscle by one input: the point value and, for template sets, both ends of the range.
struct Hit {
    muscle: Muscle,
    at: i64,
    fatigue: f64,
    hard: f64,
    easy: f64,
    estimated: bool,
}

/// The fatigue each set adds, per muscle. A logged set's %1RM is its weight against the best estimated 1RM of that
/// exercise so far (its own included), so the first set of a lift is scored against itself.
fn strength_hits(sets: &[WorkSet], s: &Settings, unmapped: &mut Vec<String>) -> Vec<Hit> {
    let mut order: Vec<&WorkSet> = sets.iter().collect();
    order.sort_by_key(|w| w.at);
    let mut best: HashMap<&str, f64> = HashMap::new();
    let mut hits = Vec::new();
    for w in order {
        let Some(mapping) = &w.mapping else {
            if !unmapped.contains(&w.exercise) {
                unmapped.push(w.exercise.clone());
            }
            continue;
        };
        if !(w.sets.is_finite() && w.sets > 0.0) {
            continue;
        }
        let x = mapping.modifier.factor();
        let (fatigue, hard, easy) = if w.estimated {
            // The range sits around the set's own RIR as it sits around the default.
            let rir = w.rir.filter(|r| r.is_finite()).unwrap_or(s.default_rir);
            let hard = (rir - (s.default_rir - s.range_rir_hard)).max(0.0);
            let easy = rir + (s.range_rir_easy - s.default_rir);
            (s.effort(rir), s.effort(hard), s.effort(easy))
        } else {
            let rir = w.rir.filter(|r| r.is_finite()).unwrap_or(s.default_rir);
            let mut k = 1.0;
            if let (Some(kg), Some(reps), Some(id)) = (w.weight_kg, w.reps, w.exercise_id.as_deref())
                && kg.is_finite()
                && kg > 0.0
                && reps.is_finite()
                && reps > 0.0
            {
                let own = e1rm(kg, reps, rir);
                let top = best.entry(id).or_insert(own);
                *top = top.max(own);
                k = s.load(kg / *top, rir);
            }
            let f = s.effort(rir) * k;
            (f, f, f)
        };
        for m in &mapping.muscles {
            let scale = m.role.weight() * x * w.sets;
            hits.push(Hit {
                muscle: m.muscle,
                at: w.at,
                fatigue: fatigue * scale,
                hard: hard * scale,
                easy: easy * scale,
                estimated: w.estimated,
            });
        }
    }
    hits
}

/// Muscle readiness at `now` (Unix milliseconds, UTC) from the hard sets, the runs and rides, and each day's recovery
/// context (any order; the one starting last at or before `now` is today's). Inputs after `now` don't count.
pub fn readiness(now: i64, sets: &[WorkSet], cardio: &[Cardio], days: &[DayContext], s: &Settings) -> MuscleReadiness {
    let mut days: Vec<DayContext> = days.to_vec();
    days.sort_by_key(|d| d.start);
    let mut missing = Vec::new();
    let mut unmapped = Vec::new();

    let past: Vec<WorkSet> = sets.iter().filter(|w| w.at <= now).cloned().collect();
    if past.is_empty() {
        missing.push(Missing::Sets);
    }
    let mut hits = strength_hits(&past, s, &mut unmapped);
    if !unmapped.is_empty() {
        missing.push(Missing::ExerciseMapping);
    }
    for c in cardio.iter().filter(|c| c.at <= now) {
        let Some(load) = c.sets(s) else {
            let m = match c.kind {
                CardioKind::Run => Missing::RunDistance,
                CardioKind::Ride => Missing::RideIntensity,
            };
            if !missing.contains(&m) {
                missing.push(m);
            }
            continue;
        };
        for m in c.kind.muscles() {
            let f = load * m.role.weight();
            hits.push(Hit { muscle: m.muscle, at: c.at, fatigue: f, hard: f, easy: f, estimated: false });
        }
    }

    let today = days.iter().rev().find(|d| d.start <= now).copied();
    let today_ctx = today.unwrap_or_default();
    for (value, m) in [
        (today_ctx.recovery, Missing::Recovery),
        (today_ctx.sleep_h, Missing::Sleep),
        (today_ctx.energy_balance_pct, Missing::EnergyBalance),
        (today_ctx.protein_g_per_kg, Missing::Protein),
    ] {
        if value.is_none() {
            missing.push(m);
        }
    }

    let window_start = now - s.overall_window_days * DAY_MS;
    let mut hours_since: HashMap<i64, f64> = HashMap::new();
    let muscles: Vec<MuscleState> = Muscle::ALL
        .into_iter()
        .map(|muscle| {
            let half_life = s.half_life_h(muscle);
            let capacity = s.capacity(muscle);
            let (mut f, mut hard, mut easy, mut recent, mut estimated) = (0.0, 0.0, 0.0, 0.0, false);
            for h in hits.iter().filter(|h| h.muscle == muscle) {
                let elapsed = *hours_since.entry(h.at).or_insert_with(|| effective_hours(h.at, now, &days, s));
                let decay = if half_life > 0.0 { (-elapsed / half_life).exp2() } else { 0.0 };
                f += h.fatigue * decay;
                hard += h.hard * decay;
                easy += h.easy * decay;
                if h.estimated && h.fatigue * decay > 1e-6 {
                    estimated = true;
                }
                if h.at >= window_start {
                    recent += h.fatigue;
                }
            }
            let ready = |f: f64| if capacity > 0.0 { 100.0 * (-f / capacity).exp() } else { 100.0 };
            let readiness = ready(f);
            MuscleState {
                muscle,
                fatigue: f,
                readiness,
                band: band(readiness),
                estimated,
                range: estimated.then(|| Range { low: ready(hard), high: ready(easy) }),
                recent_load: recent,
            }
        })
        .collect();

    MuscleReadiness {
        at: now,
        overall: overall(&muscles, s),
        muscles,
        rate: today.map_or(1.0, |d| rate(&d, s)),
        missing,
        unmapped,
    }
}

/// The mean readiness of the [`Settings::overall_muscles`] muscles with the most recent load (ties in
/// [`Muscle::ALL`]'s order), so muscles that weren't trained don't inflate it. `None` when none was trained.
pub fn overall(muscles: &[MuscleState], s: &Settings) -> Option<Overall> {
    let mut trained: Vec<&MuscleState> = muscles.iter().filter(|m| m.recent_load > 0.0).collect();
    trained.sort_by(|a, b| b.recent_load.total_cmp(&a.recent_load));
    trained.truncate(s.overall_muscles.max(1));
    if trained.is_empty() {
        return None;
    }
    let n = trained.len() as f64;
    let mean = |f: fn(&MuscleState) -> f64| trained.iter().map(|m| f(m)).sum::<f64>() / n;
    let readiness = mean(|m| m.readiness);
    let estimated = trained.iter().any(|m| m.estimated);
    Some(Overall {
        readiness,
        band: band(readiness),
        estimated,
        range: estimated.then(|| Range {
            low: mean(|m| m.range.map_or(m.readiness, |r| r.low)),
            high: mean(|m| m.range.map_or(m.readiness, |r| r.high)),
        }),
        muscles: trained.iter().map(|m| m.muscle).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exercises::Modifier;

    const H: i64 = 3_600_000;

    fn mapping(muscles: &[(Muscle, Role)], modifier: Modifier) -> Mapping {
        Mapping { muscles: muscles.iter().map(|&(muscle, role)| MuscleRole { muscle, role }).collect(), modifier }
    }

    fn bench() -> Mapping {
        mapping(
            &[
                (Muscle::Chest, Role::Primary),
                (Muscle::FrontDelts, Role::Secondary),
                (Muscle::Triceps, Role::Secondary),
            ],
            Modifier::Standard,
        )
    }

    fn set(at: i64, map: Mapping, rir: Option<f64>) -> WorkSet {
        WorkSet {
            at,
            exercise: "Bench".into(),
            exercise_id: Some("bench".into()),
            mapping: Some(map),
            sets: 1.0,
            weight_kg: None,
            reps: None,
            rir,
            estimated: false,
        }
    }

    fn state(r: &MuscleReadiness, m: Muscle) -> &MuscleState {
        r.muscles.iter().find(|x| x.muscle == m).unwrap()
    }

    #[test]
    fn effort_follows_the_table_and_interpolates() {
        let s = Settings::default();
        assert_eq!(s.effort(0.0), 1.0);
        assert_eq!(s.effort(1.0), 0.9);
        assert_eq!(s.effort(2.0), 0.8);
        assert_eq!(s.effort(3.0), 0.65);
        assert_eq!(s.effort(4.0), 0.5);
        assert_eq!(s.effort(5.0), 0.3);
        assert_eq!(s.effort(9.0), 0.3);
        assert!((s.effort(2.5) - 0.725).abs() < 1e-12);
        assert!((s.effort(4.5) - 0.4).abs() < 1e-12);
        assert_eq!(s.effort(-1.0), 1.0);
    }

    #[test]
    fn load_factor_by_share_of_1rm() {
        let s = Settings::default();
        assert_eq!(s.load(0.75, 2.0), 1.0);
        assert_eq!(s.load(0.90, 2.0), 1.15);
        assert_eq!(s.load(0.50, 3.0), 0.85);
        // Light but near failure.
        assert_eq!(s.load(0.50, 1.0), 1.0);
    }

    #[test]
    fn one_set_at_failure_on_a_primary_muscle() {
        let s = Settings::default();
        let r = readiness(0, &[set(0, bench(), Some(0.0))], &[], &[], &s);
        let chest = state(&r, Muscle::Chest);
        assert!((chest.fatigue - 1.0).abs() < 1e-12);
        assert!((chest.readiness - 100.0 * (-1.0f64 / 8.0).exp()).abs() < 1e-9);
        let triceps = state(&r, Muscle::Triceps);
        assert!((triceps.fatigue - 0.5).abs() < 1e-12);
        assert!((triceps.readiness - 100.0 * (-0.5f64 / 6.0).exp()).abs() < 1e-9);
        assert_eq!(state(&r, Muscle::Quads).readiness, 100.0);
    }

    #[test]
    fn fatigue_halves_each_half_life_by_size() {
        let s = Settings::default();
        let r = readiness(24 * H, &[set(0, bench(), Some(0.0))], &[], &[], &s);
        // Chest (medium, 24 h) halves; triceps (small, 18 h) more.
        assert!((state(&r, Muscle::Chest).fatigue - 0.5).abs() < 1e-12);
        assert!((state(&r, Muscle::Triceps).fatigue - 0.5 * 2f64.powf(-24.0 / 18.0)).abs() < 1e-12);
    }

    #[test]
    fn missing_rir_counts_as_two_and_the_modifier_applies() {
        let s = Settings::default();
        let machine = mapping(&[(Muscle::Chest, Role::Primary)], Modifier::Machine);
        let r = readiness(0, &[set(0, machine, None)], &[], &[], &s);
        assert!((state(&r, Muscle::Chest).fatigue - 0.8 * 0.8).abs() < 1e-12);
        let ecc = mapping(&[(Muscle::Hamstrings, Role::Primary)], Modifier::Eccentric);
        let r = readiness(0, &[set(0, ecc, Some(0.0))], &[], &[], &s);
        assert!((state(&r, Muscle::Hamstrings).fatigue - 1.2).abs() < 1e-12);
    }

    #[test]
    fn a_heavy_set_against_the_best_e1rm_costs_more() {
        let s = Settings::default();
        let chest = mapping(&[(Muscle::Chest, Role::Primary)], Modifier::Standard);
        // 100 kg × 10 at RIR 0: e1RM 133.3. Then 120 kg × 2 at RIR 0 is 90% of it: heavy.
        let mut a = set(0, chest.clone(), Some(0.0));
        a.weight_kg = Some(100.0);
        a.reps = Some(10.0);
        let mut b = set(H, chest.clone(), Some(0.0));
        b.weight_kg = Some(120.0);
        b.reps = Some(2.0);
        // 50 kg × 5 at RIR 4: 37.5%, light and far from failure.
        let mut c = set(2 * H, chest, Some(4.0));
        c.weight_kg = Some(50.0);
        c.reps = Some(5.0);
        let mut unmapped = Vec::new();
        let hits = strength_hits(&[c, b, a], &s, &mut unmapped);
        let f: Vec<f64> = hits.iter().map(|h| h.fatigue).collect();
        assert_eq!(f, vec![1.0, 1.15, 0.5 * 0.85]);
    }

    #[test]
    fn template_sets_are_estimated_with_a_range() {
        let s = Settings::default();
        let mut w = set(0, bench(), Some(2.0));
        w.estimated = true;
        w.sets = 3.0;
        let r = readiness(0, &[w], &[], &[], &s);
        let chest = state(&r, Muscle::Chest);
        assert!(chest.estimated);
        assert!((chest.fatigue - 2.4).abs() < 1e-12);
        let range = chest.range.unwrap();
        assert!((range.low - 100.0 * (-2.7f64 / 8.0).exp()).abs() < 1e-9);
        assert!((range.high - 100.0 * (-1.95f64 / 8.0).exp()).abs() < 1e-9);
        assert!(range.low < chest.readiness && chest.readiness < range.high);
        let overall = r.overall.as_ref().unwrap();
        assert!(overall.estimated);
        assert!(overall.range.is_some());
        assert!(!state(&r, Muscle::Quads).estimated);
    }

    #[test]
    fn unmapped_exercises_add_nothing_and_are_named() {
        let s = Settings::default();
        let mut w = set(0, bench(), Some(0.0));
        w.mapping = None;
        w.exercise = "Mystery press".into();
        let r = readiness(0, &[w.clone(), w], &[], &[], &s);
        assert_eq!(r.unmapped, vec!["Mystery press".to_string()]);
        assert!(r.missing.contains(&Missing::ExerciseMapping));
        assert!(r.overall.is_none());
    }

    #[test]
    fn cardio_loads_the_legs_at_a_lower_weight() {
        let s = Settings::default();
        let run = Cardio {
            id: "r".into(),
            at: 0,
            kind: CardioKind::Run,
            distance_m: Some(10_000.0),
            descent_m: Some(200.0),
            hard_minutes: None,
        };
        let ride = Cardio {
            id: "b".into(),
            at: 0,
            kind: CardioKind::Ride,
            distance_m: Some(40_000.0),
            descent_m: None,
            hard_minutes: Some(30.0),
        };
        let r = readiness(0, &[], &[run], &[], &s);
        // 10 km + 2 km for the descent, × 0.15.
        assert!((state(&r, Muscle::Calves).fatigue - 1.8).abs() < 1e-12);
        assert!((state(&r, Muscle::Quads).fatigue - 1.8).abs() < 1e-12);
        assert!((state(&r, Muscle::Glutes).fatigue - 0.9).abs() < 1e-12);
        assert!(r.missing.contains(&Missing::Sets));
        let r = readiness(0, &[], &[ride], &[], &s);
        assert!((state(&r, Muscle::Quads).fatigue - 0.45).abs() < 1e-12);
        assert!((state(&r, Muscle::Calves).fatigue - 0.225).abs() < 1e-12);
        assert_eq!(state(&r, Muscle::Hamstrings).fatigue, 0.0);
    }

    #[test]
    fn cardio_without_its_data_is_missing() {
        let s = Settings::default();
        let run = Cardio {
            id: "r".into(),
            at: 0,
            kind: CardioKind::Run,
            distance_m: None,
            descent_m: None,
            hard_minutes: None,
        };
        let ride = Cardio { kind: CardioKind::Ride, ..run.clone() };
        let r = readiness(0, &[], &[run, ride], &[], &s);
        assert!(r.missing.contains(&Missing::RunDistance));
        assert!(r.missing.contains(&Missing::RideIntensity));
        assert!(r.overall.is_none());
    }

    #[test]
    fn the_recovery_rate() {
        let s = Settings::default();
        assert_eq!(rate(&DayContext::default(), &s), 1.0);
        let poor = DayContext { recovery: Some(40.0), sleep_h: Some(5.0), ..Default::default() };
        assert!((rate(&poor, &s) - 0.85 * 0.85).abs() < 1e-12);
        let awful = DayContext {
            recovery: Some(10.0),
            sleep_h: Some(4.0),
            energy_balance_pct: Some(-40.0),
            protein_g_per_kg: Some(0.8),
            start: 0,
        };
        assert_eq!(rate(&awful, &s), 0.6);
        let good = DayContext {
            recovery: Some(85.0),
            sleep_h: Some(8.0),
            energy_balance_pct: Some(5.0),
            protein_g_per_kg: Some(1.8),
            start: 0,
        };
        assert_eq!(rate(&good, &s), 1.15);
        // Good but without protein data: not fast.
        assert_eq!(rate(&DayContext { protein_g_per_kg: None, ..good }, &s), 1.0);
    }

    #[test]
    fn a_slow_day_stretches_the_half_life_from_its_start() {
        let s = Settings::default();
        let poor = DayContext { start: 12 * H, recovery: Some(30.0), ..Default::default() };
        // 12 h at r = 1, then 12 h at r = 0.85.
        let r = readiness(24 * H, &[set(0, bench(), Some(0.0))], &[], &[poor], &s);
        let expected = 2f64.powf(-(12.0 + 12.0 * 0.85) / 24.0);
        assert!((state(&r, Muscle::Chest).fatigue - expected).abs() < 1e-12);
        assert!((r.rate - 0.85).abs() < 1e-12);
        assert!(r.missing.contains(&Missing::Sleep));
        assert!(!r.missing.contains(&Missing::Recovery));
    }

    #[test]
    fn overall_is_the_mean_of_the_six_most_trained() {
        let s = Settings::default();
        let legs = mapping(
            &[
                (Muscle::Quads, Role::Primary),
                (Muscle::Glutes, Role::Primary),
                (Muscle::Adductors, Role::Secondary),
                (Muscle::LowerBack, Role::Stabiliser),
                (Muscle::Abs, Role::Stabiliser),
                (Muscle::Hamstrings, Role::Stabiliser),
                (Muscle::Calves, Role::Stabiliser),
            ],
            Modifier::Standard,
        );
        let mut w = set(0, legs, Some(0.0));
        w.sets = 4.0;
        let r = readiness(0, &[w], &[], &[], &s);
        let overall = r.overall.as_ref().unwrap();
        assert_eq!(overall.muscles.len(), 6);
        assert_eq!(&overall.muscles[..3], &[Muscle::Glutes, Muscle::Quads, Muscle::Adductors]);
        // Ties go in the model doc's order: glutes before quads, and calves, the last stabiliser, is left out.
        assert!(!overall.muscles.contains(&Muscle::Calves));
        let mean = overall.muscles.iter().map(|m| state(&r, *m).readiness).sum::<f64>() / 6.0;
        assert!((overall.readiness - mean).abs() < 1e-12);
        assert!(!overall.estimated);
    }

    #[test]
    fn training_older_than_the_window_doesnt_rank_and_future_sets_dont_count() {
        let s = Settings::default();
        let r = readiness(15 * 24 * H, &[set(0, bench(), Some(0.0))], &[], &[], &s);
        assert!(r.overall.is_none());
        let r = readiness(0, &[set(H, bench(), Some(0.0))], &[], &[], &s);
        assert_eq!(state(&r, Muscle::Chest).fatigue, 0.0);
        assert!(r.missing.contains(&Missing::Sets));
    }

    #[test]
    fn training_age_scales_capacity() {
        let s = Settings { training_age: TrainingAge::Beginner, ..Settings::default() };
        assert_eq!(s.capacity(Muscle::Chest), 6.0);
        let s = Settings { training_age: TrainingAge::Advanced, ..Settings::default() };
        assert_eq!(s.capacity(Muscle::Biceps), 7.5);
    }

    #[test]
    fn a_users_factor_lengthens_that_muscles_half_life_only() {
        let s = Settings {
            half_life_factors: BTreeMap::from([(Muscle::Chest, 1.21), (Muscle::Quads, f64::NAN)]),
            ..Settings::default()
        };
        assert!((s.half_life_h(Muscle::Chest) - 24.0 * 1.21).abs() < 1e-12);
        assert_eq!(s.half_life_h(Muscle::FrontDelts), 24.0);
        // A factor that isn't a positive number is ignored.
        assert_eq!(s.half_life_h(Muscle::Quads), 30.0);

        // One half-life of the default later, the chest keeps more of its fatigue than with the default.
        let sets = [set(0, bench(), Some(0.0))];
        let at = 24 * H;
        let default = readiness(at, &sets, &[], &[], &Settings::default());
        let learned = readiness(at, &sets, &[], &[], &s);
        assert!(state(&learned, Muscle::Chest).fatigue > state(&default, Muscle::Chest).fatigue);
        assert_eq!(state(&learned, Muscle::Triceps).fatigue, state(&default, Muscle::Triceps).fatigue);
    }

    #[test]
    fn bands() {
        assert_eq!(band(100.0), Band::Ready);
        assert_eq!(band(80.0), Band::Ready);
        assert_eq!(band(79.9), Band::Trainable);
        assert_eq!(band(60.0), Band::Trainable);
        assert_eq!(band(45.0), Band::Recovering);
        assert_eq!(band(39.0), Band::Rest);
    }
}
