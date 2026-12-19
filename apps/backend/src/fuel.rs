//! The Fuel score, 0–100, provisional during the day ([scoring.md, Fuel](../../../docs/pulse/scoring.md)): energy
//! against the day's expenditure, protein and carbohydrate against the day's targets (`nutrition::day_targets`), and
//! meal timing (protein spread over the day, no large meal within 2 h of bed). Food samples whose time is unknown
//! count toward the totals but are left out of timing. A part without its inputs drops out and the others' weights
//! re-normalise; the result names what is missing. Pure functions, no tables.

use serde::Serialize;

use crate::health_samples::{StoredSample, Values};
use crate::nutrition::{self, DayTargets, Settings};

/// The parts' weights: energy, protein, carbohydrate, timing.
pub const ENERGY_WEIGHT: f64 = 0.35;
pub const PROTEIN_WEIGHT: f64 = 0.35;
pub const CARBS_WEIGHT: f64 = 0.20;
pub const TIMING_WEIGHT: f64 = 0.10;

/// Energy scores full marks within this share of expenditure, either side.
pub const ENERGY_FULL_SHARE: f64 = 0.10;
/// And none this far from it, either side; linear between.
pub const ENERGY_ZERO_SHARE: f64 = 0.50;
/// Carbohydrate this far over the top of the day's range (as a share of the top) scores nothing; linear from the top.
pub const CARBS_OVER_ZERO_SHARE: f64 = 1.0;
/// Food entries this close to the one before them are the same meal.
pub const MEAL_GAP_MINUTES: i64 = 30;
/// A meal with this much protein per kg of body weight (at least `PROTEIN_FEEDING_MIN_G`) is a protein feeding.
pub const PROTEIN_FEEDING_G_PER_KG: f64 = 0.3;
pub const PROTEIN_FEEDING_MIN_G: f64 = 20.0;
/// Feedings for full marks on the spread: the bottom of `nutrition::PROTEIN_MEALS`.
pub const PROTEIN_FEEDINGS: i64 = nutrition::PROTEIN_MEALS.0;
/// A meal holding this share of the day's energy or more is a large meal.
pub const LARGE_MEAL_SHARE: f64 = 0.30;
/// A large meal starting within this long before bed costs the bed part.
pub const BEFORE_BED_MINUTES: i64 = 120;

const MINUTE_MS: i64 = 60_000;

/// One food entry.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FoodEntry {
    /// Unix milliseconds, UTC.
    pub at: i64,
    pub energy_kcal: Option<f64>,
    pub protein_g: Option<f64>,
    pub carbohydrate_g: Option<f64>,
    /// Stamped with a bulk sync time, not when it was logged (`health_samples::bulk_stamped`): left out of timing.
    pub time_unknown: bool,
}

impl FoodEntry {
    /// A stored food sample as an entry; `None` for any other kind.
    pub fn from_sample(sample: &StoredSample) -> Option<FoodEntry> {
        let Values::Nutrition(n) = &sample.values else { return None };
        Some(FoodEntry {
            at: sample.start_at,
            energy_kcal: n.energy_kcal,
            protein_g: n.protein_g,
            carbohydrate_g: n.carbohydrate_g,
            time_unknown: sample.time_unknown,
        })
    }
}

/// The day's intake so far. A field nothing logged is `None`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Intake {
    pub energy_kcal: Option<f64>,
    pub protein_g: Option<f64>,
    pub carbohydrate_g: Option<f64>,
}

fn add(total: Option<f64>, value: Option<f64>) -> Option<f64> {
    match (total, value) {
        (None, v) => v,
        (t, None) => t,
        (Some(t), Some(v)) => Some(t + v),
    }
}

impl Intake {
    /// The sum of the entries.
    pub fn of(entries: &[FoodEntry]) -> Intake {
        entries.iter().fold(Intake::default(), |t, e| Intake {
            energy_kcal: add(t.energy_kcal, e.energy_kcal),
            protein_g: add(t.protein_g, e.protein_g),
            carbohydrate_g: add(t.carbohydrate_g, e.carbohydrate_g),
        })
    }

    fn is_empty(&self) -> bool {
        self.energy_kcal.is_none() && self.protein_g.is_none() && self.carbohydrate_g.is_none()
    }
}

/// The day's energy target: the source's expenditure (MacroFactor) when it sent one, otherwise the resting estimate
/// for the weight plus the training's calories, as `nutrition::energy_days` reckons it. `None` without either.
pub fn energy_target(
    expenditure_kcal: Option<f64>,
    weight_kg: Option<f64>,
    settings: &Settings,
    training_kcal: f64,
) -> Option<f64> {
    expenditure_kcal
        .or_else(|| weight_kg.map(|w| nutrition::resting_estimate(w, settings.body_fat_percent) + training_kcal))
}

/// What the Fuel score reads for one day.
#[derive(Debug, Clone, Copy)]
pub struct FuelInputs<'a> {
    /// The day's totals so far (from the food entries, or a source's daily totals).
    pub intake: Intake,
    /// The day's food entries with their times, for timing. Empty when only daily totals are known.
    pub entries: &'a [FoodEntry],
    /// `energy_target`.
    pub energy_target_kcal: Option<f64>,
    /// The day's targets; `None` without a body weight.
    pub targets: Option<&'a DayTargets>,
    /// When the user went (or usually goes) to bed after this day, Unix milliseconds.
    pub bed_at: Option<i64>,
    /// The day is over: the score is final.
    pub complete: bool,
}

/// What a Fuel score couldn't use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Missing {
    /// No food logged today: no score.
    Food,
    /// No expenditure and no body weight to estimate it: no energy part.
    Expenditure,
    /// No body weight: no protein or carbohydrate targets.
    BodyWeight,
    /// No food entry with a known time: no timing part.
    MealTimes,
    /// No bedtime: timing is the protein spread alone.
    Bedtime,
}

/// The Fuel score and its parts, each 0–100.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Fuel {
    /// `None` when no part could be scored.
    pub score: Option<i64>,
    /// Scored on the day so far, against the whole day's targets.
    pub provisional: bool,
    pub energy: Option<f64>,
    pub protein: Option<f64>,
    pub carbs: Option<f64>,
    pub timing: Option<f64>,
    pub missing: Vec<Missing>,
}

/// Energy against the target: 100 within `ENERGY_FULL_SHARE` either side, 0 at `ENERGY_ZERO_SHARE`, linear between.
pub fn energy_part(intake_kcal: f64, target_kcal: f64) -> f64 {
    if target_kcal <= 0.0 {
        return 0.0;
    }
    let off = (intake_kcal - target_kcal).abs() / target_kcal;
    let fall = ENERGY_ZERO_SHARE - ENERGY_FULL_SHARE;
    100.0 * ((ENERGY_ZERO_SHARE - off) / fall).clamp(0.0, 1.0)
}

/// Protein against the bottom of the day's range: in proportion up to it, full marks at or above it.
pub fn protein_part(intake_g: f64, range: (i64, i64)) -> f64 {
    if range.0 <= 0 {
        return 100.0;
    }
    100.0 * (intake_g / range.0 as f64).clamp(0.0, 1.0)
}

/// Carbohydrate against the day's range: in proportion up to its bottom, full marks within it, then down to 0 at
/// `CARBS_OVER_ZERO_SHARE` of the top over it.
pub fn carbs_part(intake_g: f64, range: (i64, i64)) -> f64 {
    let (low, high) = (range.0 as f64, range.1 as f64);
    if intake_g < low {
        return 100.0 * (intake_g / low).max(0.0);
    }
    if intake_g <= high || high <= 0.0 {
        return 100.0;
    }
    100.0 * (1.0 - (intake_g - high) / (high * CARBS_OVER_ZERO_SHARE)).max(0.0)
}

/// A meal: entries no more than `MEAL_GAP_MINUTES` apart.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Meal {
    start: i64,
    energy_kcal: f64,
    protein_g: f64,
}

fn meals(entries: &[FoodEntry]) -> Vec<Meal> {
    let mut timed: Vec<&FoodEntry> = entries.iter().filter(|e| !e.time_unknown).collect();
    timed.sort_by_key(|e| e.at);
    let mut out: Vec<Meal> = Vec::new();
    let mut previous = None;
    for e in timed {
        let joins = previous.is_some_and(|p: i64| e.at - p <= MEAL_GAP_MINUTES * MINUTE_MS);
        if !joins {
            out.push(Meal { start: e.at, energy_kcal: 0.0, protein_g: 0.0 });
        }
        let meal = out.last_mut().expect("a meal");
        meal.energy_kcal += e.energy_kcal.unwrap_or(0.0);
        meal.protein_g += e.protein_g.unwrap_or(0.0);
        previous = Some(e.at);
    }
    out
}

/// Timing: the protein spread (feedings up to `PROTEIN_FEEDINGS`) and, with a bedtime, no large meal in the
/// `BEFORE_BED_MINUTES` before it, averaged. `None` without an entry whose time is known.
pub fn timing_part(entries: &[FoodEntry], weight_kg: Option<f64>, bed_at: Option<i64>) -> Option<f64> {
    let meals = meals(entries);
    if meals.is_empty() {
        return None;
    }
    let feeding =
        weight_kg.map_or(PROTEIN_FEEDING_MIN_G, |w| (w * PROTEIN_FEEDING_G_PER_KG).max(PROTEIN_FEEDING_MIN_G));
    let feedings = meals.iter().filter(|m| m.protein_g >= feeding).count() as f64;
    let spread = 100.0 * (feedings / PROTEIN_FEEDINGS as f64).min(1.0);
    let Some(bed) = bed_at else { return Some(spread) };
    let energy: f64 = meals.iter().map(|m| m.energy_kcal).sum();
    let late = meals.iter().any(|m| {
        m.start < bed
            && bed - m.start <= BEFORE_BED_MINUTES * MINUTE_MS
            && energy > 0.0
            && m.energy_kcal >= LARGE_MEAL_SHARE * energy
    });
    let bed_part = if late { 0.0 } else { 100.0 };
    Some((spread + bed_part) / 2.0)
}

/// The day's Fuel score.
pub fn fuel(inputs: &FuelInputs) -> Fuel {
    let mut missing = Vec::new();
    let provisional = !inputs.complete;
    if inputs.intake.is_empty() && inputs.entries.is_empty() {
        return Fuel {
            score: None,
            provisional,
            energy: None,
            protein: None,
            carbs: None,
            timing: None,
            missing: vec![Missing::Food],
        };
    }
    let intake = inputs.intake;
    let energy = match inputs.energy_target_kcal {
        Some(target) => Some(energy_part(intake.energy_kcal.unwrap_or(0.0), target)),
        None => {
            missing.push(Missing::Expenditure);
            None
        }
    };
    let (protein, carbs) = match inputs.targets {
        Some(t) => (
            Some(protein_part(intake.protein_g.unwrap_or(0.0), t.protein_g)),
            Some(carbs_part(intake.carbohydrate_g.unwrap_or(0.0), t.carbs_g)),
        ),
        None => {
            missing.push(Missing::BodyWeight);
            (None, None)
        }
    };
    let timing = timing_part(inputs.entries, inputs.targets.map(|t| t.weight_kg), inputs.bed_at);
    if timing.is_none() {
        missing.push(Missing::MealTimes);
    } else if inputs.bed_at.is_none() {
        missing.push(Missing::Bedtime);
    }
    let parts = [(energy, ENERGY_WEIGHT), (protein, PROTEIN_WEIGHT), (carbs, CARBS_WEIGHT), (timing, TIMING_WEIGHT)];
    let weight: f64 = parts.iter().filter(|(p, _)| p.is_some()).map(|(_, w)| w).sum();
    let score = (weight > 0.0).then(|| {
        let total: f64 = parts.iter().filter_map(|(p, w)| p.map(|p| p * w)).sum();
        (total / weight).round_ties_even().clamp(0.0, 100.0) as i64
    });
    Fuel { score, provisional, energy, protein, carbs, timing, missing }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn energy_is_full_within_ten_percent_and_none_at_half() {
        assert_eq!(energy_part(2700.0, 3000.0), 100.0);
        assert_eq!(energy_part(3300.0, 3000.0), 100.0);
        assert_eq!(energy_part(1500.0, 3000.0), 0.0);
        assert_eq!(energy_part(4500.0, 3000.0), 0.0);
        assert!((energy_part(2100.0, 3000.0) - 50.0).abs() < 1e-9);
    }

    #[test]
    fn protein_counts_up_to_the_bottom_of_the_range() {
        assert_eq!(protein_part(60.0, (120, 140)), 50.0);
        assert_eq!(protein_part(200.0, (120, 140)), 100.0);
    }

    #[test]
    fn carbs_fall_off_both_sides_of_the_range() {
        assert_eq!(carbs_part(215.0, (430, 720)), 50.0);
        assert_eq!(carbs_part(500.0, (430, 720)), 100.0);
        assert_eq!(carbs_part(1080.0, (430, 720)), 50.0);
        assert_eq!(carbs_part(2000.0, (430, 720)), 0.0);
    }
}
