//! The Fuel score (`src/fuel.rs`) on invented days: the parts and their weights, meal timing with entries whose time
//! is unknown, what is missing, and provisional scores.

use chrono::{NaiveDate, NaiveTime};
use pulse_api::fuel::{self, FoodEntry, FuelInputs, Intake, Missing};
use pulse_api::health_samples::{MealType, Nutrition, Source, StoredSample, Values, Weight};
use pulse_api::nutrition::{self, DayTargets, Settings, TrainingByDay};

const WEIGHT_KG: f64 = 72.0;

fn day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 6, 1).expect("a date")
}

/// Unix milliseconds of `hh:mm` on the invented day, in UTC.
fn at(hh: u32, mm: u32) -> i64 {
    day().and_time(NaiveTime::from_hms_opt(hh, mm, 0).expect("a time")).and_utc().timestamp_millis()
}

fn entry(hh: u32, mm: u32, kcal: f64, protein: f64, carbs: f64) -> FoodEntry {
    FoodEntry {
        at: at(hh, mm),
        energy_kcal: Some(kcal),
        protein_g: Some(protein),
        carbohydrate_g: Some(carbs),
        time_unknown: false,
    }
}

/// A rest day at 72 kg: carbohydrate 220–360 g, protein 120–140 g.
fn rest_day() -> DayTargets {
    let t = nutrition::day_targets(&TrainingByDay::new(), day(), WEIGHT_KG, None, false);
    assert_eq!((t.carbs_g, t.protein_g), ((220, 360), (120, 140)));
    t
}

/// Breakfast (two entries 10 minutes apart), lunch and dinner, and a bulk-stamped snack whose time is unknown:
/// 2,800 kcal, 130 g protein, 320 g carbohydrate in all.
fn eaten(dinner: (u32, u32)) -> Vec<FoodEntry> {
    let mut snack = entry(0, 0, 300.0, 10.0, 20.0);
    snack.time_unknown = true;
    vec![
        entry(7, 0, 600.0, 30.0, 80.0),
        entry(7, 10, 200.0, 5.0, 30.0),
        entry(12, 30, 800.0, 40.0, 100.0),
        entry(dinner.0, dinner.1, 900.0, 45.0, 90.0),
        snack,
    ]
}

fn inputs<'a>(entries: &'a [FoodEntry], targets: Option<&'a DayTargets>, bed: Option<i64>) -> FuelInputs<'a> {
    FuelInputs {
        intake: Intake::of(entries),
        entries,
        energy_target_kcal: Some(2800.0),
        targets,
        bed_at: bed,
        complete: true,
    }
}

#[test]
fn a_day_on_target_scores_100() {
    let targets = rest_day();
    let entries = eaten((19, 0));
    let f = fuel::fuel(&inputs(&entries, Some(&targets), Some(at(23, 0))));
    assert_eq!(f.score, Some(100));
    assert_eq!((f.energy, f.protein, f.carbs, f.timing), (Some(100.0), Some(100.0), Some(100.0), Some(100.0)));
    assert!(f.missing.is_empty());
    assert!(!f.provisional);
}

#[test]
fn a_large_meal_close_to_bed_costs_the_bed_half_of_timing() {
    let targets = rest_day();
    let entries = eaten((22, 0));
    let f = fuel::fuel(&inputs(&entries, Some(&targets), Some(at(23, 0))));
    assert_eq!(f.timing, Some(50.0));
    assert_eq!(f.score, Some(95));
}

#[test]
fn entries_with_unknown_times_count_toward_totals_but_not_timing() {
    let targets = rest_day();
    let mut entries = eaten((19, 0));
    // Lunch and dinner bulk-stamped: one protein feeding is left, a third of the spread.
    entries[2].time_unknown = true;
    entries[3].time_unknown = true;
    let f = fuel::fuel(&inputs(&entries, Some(&targets), None));
    assert_eq!(f.protein, Some(100.0));
    assert!((f.timing.expect("timing") - 100.0 / 3.0).abs() < 1e-9);
    assert_eq!(f.missing, vec![Missing::Bedtime]);
    // Every entry bulk-stamped: no timing part, and the other weights re-normalise.
    for e in &mut entries {
        e.time_unknown = true;
    }
    let f = fuel::fuel(&inputs(&entries, Some(&targets), None));
    assert_eq!(f.timing, None);
    assert_eq!(f.missing, vec![Missing::MealTimes]);
    assert_eq!(f.score, Some(100));
}

#[test]
fn small_meals_are_not_protein_feedings() {
    let targets = rest_day();
    // 21.6 g is a feeding at 72 kg; 20 g isn't.
    let entries = [entry(8, 0, 400.0, 20.0, 50.0), entry(13, 0, 400.0, 21.6, 50.0)];
    let f = fuel::fuel(&inputs(&entries, Some(&targets), None));
    assert!((f.timing.expect("timing") - 100.0 / 3.0).abs() < 1e-9);
}

#[test]
fn partway_through_the_day_the_score_is_provisional() {
    let targets = rest_day();
    let entries = [entry(7, 0, 700.0, 35.0, 110.0)];
    let mut i = inputs(&entries, Some(&targets), None);
    i.complete = false;
    let f = fuel::fuel(&i);
    assert!(f.provisional);
    // 700 of 2,800 kcal, 35 of 120 g protein, 110 of 220 g carbohydrate, one feeding of three.
    assert_eq!(f.energy, Some(0.0));
    assert!((f.protein.expect("protein") - 100.0 * 35.0 / 120.0).abs() < 1e-9);
    assert_eq!(f.carbs, Some(50.0));
    let expected: f64 = (0.35 * 0.0 + 0.35 * (100.0 * 35.0 / 120.0) + 0.2 * 50.0 + 0.1 * (100.0 / 3.0)) / 1.0;
    assert_eq!(f.score, Some(expected.round() as i64));
}

#[test]
fn without_a_weight_or_expenditure_only_timing_is_left() {
    let entries = eaten((19, 0));
    let mut i = inputs(&entries, None, Some(at(23, 0)));
    i.energy_target_kcal = fuel::energy_target(None, None, &Settings::default(), 0.0);
    let f = fuel::fuel(&i);
    assert_eq!(f.missing, vec![Missing::Expenditure, Missing::BodyWeight]);
    assert_eq!((f.energy, f.protein, f.carbs), (None, None, None));
    // Feedings judged against 20 g without a weight: all three meals.
    assert_eq!(f.score, Some(100));
}

#[test]
fn no_food_no_score() {
    let targets = rest_day();
    let f = fuel::fuel(&inputs(&[], Some(&targets), None));
    assert_eq!(f.score, None);
    assert_eq!(f.missing, vec![Missing::Food]);
}

#[test]
fn only_daily_totals_still_score_without_timing() {
    let targets = rest_day();
    let i = FuelInputs {
        intake: Intake { energy_kcal: Some(2800.0), protein_g: Some(130.0), carbohydrate_g: Some(300.0) },
        entries: &[],
        energy_target_kcal: Some(2800.0),
        targets: Some(&targets),
        bed_at: None,
        complete: true,
    };
    let f = fuel::fuel(&i);
    assert_eq!(f.score, Some(100));
    assert_eq!(f.missing, vec![Missing::MealTimes]);
}

#[test]
fn the_energy_target_is_the_source_or_the_estimate() {
    let settings = Settings::default();
    assert_eq!(fuel::energy_target(Some(2900.0), Some(WEIGHT_KG), &settings, 500.0), Some(2900.0));
    let estimate = nutrition::resting_estimate(WEIGHT_KG, None) + 500.0;
    assert_eq!(fuel::energy_target(None, Some(WEIGHT_KG), &settings, 500.0), Some(estimate));
}

#[test]
fn food_samples_become_entries() {
    let sample = |values: Values, time_unknown: bool| StoredSample {
        source: Source::HealthConnect,
        record_id: "invented".into(),
        start_at: at(12, 0),
        end_at: None,
        utc_offset_min: 0,
        local_date: day().to_string(),
        origin: None,
        values,
        time_unknown,
        created_at: 0,
        updated_at: 0,
    };
    let food = Nutrition {
        meal_type: Some(MealType::Lunch),
        energy_kcal: Some(650.0),
        protein_g: Some(32.0),
        carbohydrate_g: Some(75.0),
        ..Nutrition::default()
    };
    let e = FoodEntry::from_sample(&sample(Values::Nutrition(food), true)).expect("an entry");
    assert_eq!(
        e,
        FoodEntry {
            at: at(12, 0),
            energy_kcal: Some(650.0),
            protein_g: Some(32.0),
            carbohydrate_g: Some(75.0),
            time_unknown: true
        }
    );
    assert_eq!(FoodEntry::from_sample(&sample(Values::Weight(Weight { kg: 70.0 }), false)), None);
}
