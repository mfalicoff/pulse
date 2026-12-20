//! The v1 insight rules (`src/insights.rs`) on invented values: each sentence, what it is based on, and nothing when an
//! input it needs is missing.

use chrono::NaiveDate;
use pulse_api::exercises::Muscle;
use pulse_api::insights::{self, Basis, Effect, InsightId, Link, Morning, MuscleNow, NightTimes, RecoveryMorning};
use pulse_api::readiness::Level;
use pulse_api::strain::Target;

/// A Wednesday.
fn date() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 3, 4).unwrap()
}

fn day(n: i64) -> NaiveDate {
    date() + chrono::TimeDelta::days(n)
}

const TARGET: Target = Target { low: 14.0, high: 18.0 };

#[test]
fn words() {
    assert_eq!(insights::number(14.0), "14");
    assert_eq!(insights::number(7.24), "7.2");
    assert_eq!(insights::signed(4.4), "+4");
    assert_eq!(insights::signed(-2.6), "\u{2212}3");
    assert_eq!(insights::hours_minutes(21_000.0), "5 h 50 m");
    assert_eq!(insights::hours_minutes(7_200.0), "2 h");
    assert_eq!(insights::day_before(day(-2), date()), "Monday");
    assert_eq!(insights::day_before(day(-1), date()), "yesterday");
    assert_eq!(insights::day_after(day(4), date()), "Sunday");
    assert_eq!(insights::day_after(day(1), date()), "tomorrow");
    assert_eq!(insights::day_after(date(), date()), "later today");
    assert_eq!(insights::day_after(day(9), date()), "in 9 days");
    assert_eq!(insights::join_and(&["a".into(), "b".into(), "c".into()]), "a, b and c");
}

#[test]
fn the_recovery_card_needs_a_scored_morning_and_its_target() {
    let card = insights::recovery_target(Some(82), Some(Level::Green), Some(TARGET), Some(4.2)).unwrap();
    assert_eq!(card.id, InsightId::RecoveryTarget);
    assert_eq!(card.title, "Good day to push");
    assert_eq!(card.text, "Recovery is 82 and form is +4. Aim for strain 14–18.");
    assert_eq!(card.based_on, [Basis::Recovery, Basis::TrainingLoad]);
    assert_eq!(card.link, Some(Link::Recovery));

    let no_load = insights::recovery_target(Some(41), Some(Level::Red), Some(TARGET), None).unwrap();
    assert_eq!(no_load.text, "Recovery is 41. Aim for strain 14–18.");
    assert_eq!(no_load.based_on, [Basis::Recovery]);

    assert!(insights::recovery_target(None, None, None, Some(4.0)).is_none());
    assert!(insights::recovery_target(Some(60), Some(Level::Yellow), None, None).is_none());
}

fn muscle(muscle: Muscle, readiness: f64, last: Option<i64>, ready: Option<i64>) -> MuscleNow {
    MuscleNow { muscle, readiness, last_trained: last.map(day), ready_on: ready.map(day) }
}

#[test]
fn the_muscle_card_names_the_muscles_to_rest() {
    let muscles = [
        muscle(Muscle::Quads, 35.2, Some(-2), Some(4)),
        muscle(Muscle::Hamstrings, 38.0, Some(-2), Some(3)),
        muscle(Muscle::Glutes, 39.0, Some(-2), Some(3)),
        muscle(Muscle::Chest, 90.0, Some(-1), None),
    ];
    let card = insights::muscle_rest(&muscles, date()).unwrap();
    assert_eq!(card.title, "Rest your quads and hamstrings");
    assert_eq!(card.text, "Quads at 35% after Monday’s session; ready Sunday.");
    assert_eq!((card.link, card.based_on.as_slice()), (Some(Link::Train), [Basis::MuscleReadiness].as_slice()));

    assert!(insights::muscle_rest(&muscles[3..], date()).is_none(), "nothing under 40");
}

#[test]
fn the_fuel_card_is_for_today_with_targets() {
    let card = insights::fuel_to_go(true, Some(188.0), Some((290, 400)), Some(120.0), Some((115, 145))).unwrap();
    assert_eq!(card.id, InsightId::FuelToGo);
    assert_eq!(card.title, "Carbs to go");
    assert_eq!(card.text, "188 g of today’s 290–400 g carbohydrate so far; about 102 g more reaches the target.");

    let protein = insights::fuel_to_go(true, Some(280.0), Some((290, 400)), Some(40.0), Some((115, 145))).unwrap();
    assert_eq!(protein.title, "Protein to go", "the furthest behind");

    assert!(insights::fuel_to_go(false, Some(10.0), Some((290, 400)), None, None).is_none(), "a day that is over");
    assert!(insights::fuel_to_go(true, None, Some((290, 400)), None, Some((115, 145))).is_none(), "no food");
    assert!(insights::fuel_to_go(true, Some(10.0), None, Some(10.0), None).is_none(), "no weight, no targets");
    assert!(insights::fuel_to_go(true, Some(300.0), Some((290, 400)), Some(120.0), Some((115, 145))).is_none());
}

fn morning(n: i64, drinks: Option<i64>, hrv: Option<f64>) -> Morning {
    Morning { date: day(n), drinks, hrv }
}

#[test]
fn alcohol_compares_drinking_mornings_with_dry_ones() {
    let earlier = [
        morning(-20, Some(3), Some(50.0)),
        morning(-15, Some(2), Some(52.0)),
        morning(-10, Some(0), Some(60.0)),
        morning(-9, Some(0), Some(60.0)),
        morning(-8, None, Some(70.0)),
    ];
    let dry = insights::alcohol(Some(0), &earlier).unwrap();
    assert_eq!((dry.title.as_str(), dry.drinks, dry.effect), ("No alcohol", Some(0), Effect::Neutral));
    assert_eq!(dry.text, "Your last 2 drinking nights cut HRV 15%");
    assert_eq!(dry.based_on, [Basis::Hrv, Basis::CheckIn]);

    let wet = insights::alcohol(Some(1), &earlier).unwrap();
    assert_eq!((wet.title.as_str(), wet.effect), ("1 drink", Effect::Hurt));

    let no_cut = [morning(-3, Some(2), Some(61.0)), morning(-2, Some(1), Some(60.0)), earlier[2], earlier[3]];
    let same = insights::alcohol(Some(2), &no_cut).unwrap();
    assert_eq!((same.text.as_str(), same.effect), ("Your last 2 drinking nights didn’t lower HRV", Effect::Neutral));

    let alone = insights::alcohol(Some(2), &earlier[..1]).unwrap();
    assert_eq!(
        (alone.text.as_str(), alone.based_on.as_slice()),
        ("From this morning’s check-in", [Basis::CheckIn].as_slice())
    );

    assert!(insights::alcohol(None, &earlier).is_none(), "not answered");
}

#[test]
fn the_last_meal_before_bed() {
    let bed = 1_000_000_000;
    let early = insights::last_meal(Some(bed - 3 * 3_600_000 - 600_000), Some(bed)).unwrap();
    assert_eq!(
        (early.title.as_str(), early.text.as_str()),
        ("Last meal 3 h 10 m before bed", "More than 2 h before bed")
    );
    assert_eq!(early.effect, Effect::Helped);
    let late = insights::last_meal(Some(bed - 45 * 60_000), Some(bed)).unwrap();
    assert_eq!((late.text.as_str(), late.effect), ("Within 2 h of bed", Effect::Hurt));
    assert!(insights::last_meal(None, Some(bed)).is_none());
    assert!(insights::last_meal(Some(bed), None).is_none());
}

#[test]
fn a_hard_day_in_the_three_before() {
    let strain = [(day(-1), 8.0), (day(-2), 17.24), (day(-3), 15.0), (day(-4), 20.0)];
    let hard = insights::hard_day(date(), &strain, Some(Level::Yellow)).unwrap();
    assert_eq!((hard.title.as_str(), hard.text.as_str()), ("Hard session Monday", "Strain 17.2, two days ago"));
    assert_eq!(hard.effect, Effect::Hurt);
    let green = insights::hard_day(date(), &[(day(-1), 14.0)], Some(Level::Green)).unwrap();
    assert_eq!((green.title.as_str(), green.effect), ("Hard session yesterday", Effect::Neutral));
    assert!(insights::hard_day(date(), &[(day(-1), 13.9), (day(-4), 20.0)], None).is_none());
}

fn recovery_morning(n: i64, score: u8, level: Level) -> RecoveryMorning {
    RecoveryMorning {
        date: day(n),
        score: Some(score),
        level: Some(level),
        asleep_s: Some(28_800.0),
        need_s: Some(28_000.0),
        strain_before: vec![8.0, 9.0],
        drinks: None,
        ill: false,
    }
}

#[test]
fn the_week_note_explains_the_lowest_morning() {
    let mut week: Vec<RecoveryMorning> = (-6..=0).map(|n| recovery_morning(n, 75, Level::Green)).collect();
    let green = insights::recovery_week(date(), &week).unwrap();
    assert_eq!(green.text, "Every scored morning this week was green.");

    week[4] = RecoveryMorning {
        asleep_s: Some(21_000.0),
        strain_before: vec![16.0, 15.0],
        ..recovery_morning(-2, 38, Level::Red)
    };
    week[5] = recovery_morning(-1, 55, Level::Yellow);
    let low = insights::recovery_week(date(), &week).unwrap();
    assert_eq!(low.text, "Monday’s 38 followed two hard days and 5 h 50 m of sleep.");
    assert_eq!(low.based_on, [Basis::Recovery, Basis::Strain, Basis::Sleep]);

    week[4] = RecoveryMorning { drinks: Some(3), ill: true, ..recovery_morning(-2, 38, Level::Red) };
    let check_in = insights::recovery_week(date(), &week).unwrap();
    assert_eq!(check_in.text, "Monday’s 38 followed 3 drinks and feeling ill.");

    week[4] = recovery_morning(-2, 38, Level::Red);
    assert_eq!(insights::recovery_week(date(), &week).unwrap().text, "Monday’s 38 was the week’s lowest.");

    assert!(insights::recovery_week(date(), &week[..2]).is_none(), "under 3 scored mornings");
}

#[test]
fn the_strain_target_sentence() {
    let note = |strain, today| insights::strain_target(strain, Some(TARGET), today).unwrap().text;
    assert_eq!(note(6.8, true), "7.2 more to reach your target of 14–18.");
    assert_eq!(note(6.8, false), "7.2 short of the target of 14–18.");
    assert_eq!(note(15.0, true), "You’re in your target range of 14–18.");
    assert_eq!(note(19.5, true), "1.5 past the top of your target of 14–18.");
    assert!(insights::strain_target(10.0, None, true).is_none());
}

fn night(n: i64, bed_min: Option<f64>, recovery: Option<u8>) -> NightTimes {
    NightTimes { date: day(n), bed_min, asleep_s: Some(25_540.0), need_s: Some(28_000.0), recovery }
}

#[test]
fn the_consistency_note_names_a_late_bedtime() {
    // Bedtimes about 23:00, one at 00:05 (the night ending Tuesday).
    let mut week: Vec<NightTimes> = (-6..=0).map(|n| night(n, Some(1380.0), Some(70))).collect();
    week[5] = night(-1, Some(5.0), Some(38));
    let late = insights::sleep_consistency(date(), &week).unwrap();
    assert_eq!(
        late.text,
        "The bedtime before yesterday was 56 min later than your usual. The night came up 41 m short of your need and \
         that morning’s Recovery was 38."
    );
    assert_eq!(late.based_on, [Basis::Recovery, Basis::Sleep]);

    let regular: Vec<NightTimes> = (-6..=0).map(|n| night(n, Some(1380.0 + (n % 2) as f64 * 10.0), None)).collect();
    let note = insights::sleep_consistency(date(), &regular).unwrap();
    assert_eq!(note.text, "Your bedtimes stayed within 6 min of your usual this week.");

    let few: Vec<NightTimes> = (-1..=0).map(|n| night(n, Some(1380.0), None)).collect();
    assert!(insights::sleep_consistency(date(), &few).is_none());
}

#[test]
fn the_overnight_note() {
    let both = insights::overnight(Some((46.0, 48.2)), Some((58.0, 54.7))).unwrap();
    assert_eq!(both.text, "Resting heart rate was 2 bpm under your usual and HRV was 6% above your usual.");
    assert_eq!(both.based_on, [Basis::Hrv, Basis::RestingHr]);
    let hrv = insights::overnight(None, Some((50.0, 55.0))).unwrap();
    assert_eq!(hrv.text, "HRV was 9% below your usual.");
    assert!(insights::overnight(None, None).is_none());
}

#[test]
fn the_routine_advice() {
    let primary = [
        muscle(Muscle::Lats, 95.0, None, None),
        muscle(Muscle::Biceps, 88.0, None, None),
        muscle(Muscle::Quads, 35.0, Some(-1), Some(4)),
        muscle(Muscle::Hamstrings, 60.0, Some(-1), Some(4)),
        muscle(Muscle::UpperBack, 70.0, Some(-1), Some(1)),
    ];
    let advice = insights::routine_advice(&primary, date()).unwrap();
    assert_eq!(
        advice.text,
        "Lats and biceps are ready; upper back needs until tomorrow; quads and hamstrings need until Sunday. Go light \
         on quads today, or pick another routine."
    );
    assert_eq!(advice.based_on, [Basis::MuscleReadiness, Basis::Routine]);
    let ready = insights::routine_advice(&primary[..2], date()).unwrap();
    assert_eq!(ready.text, "Every muscle it trains is ready.");
    assert!(insights::routine_advice(&[], date()).is_none(), "nothing mapped");
}

#[test]
fn the_weekly_sets_note() {
    let groups = [("chest", 16.0), ("back", 12.0), ("shoulders", 6.0), ("hamstrings", 6.0), ("glutes", 22.0)];
    let note = insights::weekly_sets(&groups, 10.0, 20.0, date()).unwrap();
    assert_eq!(
        note.text,
        "Shoulders and hamstrings are under the growth range of 10–20 hard sets this week; 4 more sets of each reach \
         it by Sunday. Glutes are past the top of it."
    );
    let uneven = insights::weekly_sets(&[("chest", 9.0), ("back", 4.5)], 10.0, 20.0, day(4)).unwrap();
    assert_eq!(
        uneven.text,
        "Chest and back are under the growth range of 10–20 hard sets this week; 1 more set of chest and 5.5 of back \
         reach it today."
    );
    let one = insights::weekly_sets(&[("chest", 9.0), ("back", 12.0)], 10.0, 20.0, date()).unwrap();
    assert_eq!(
        one.text,
        "Chest is under the growth range of 10–20 hard sets this week; 1 more set reaches it by Sunday."
    );
    let fine = insights::weekly_sets(&[("chest", 12.0)], 10.0, 20.0, date()).unwrap();
    assert_eq!(fine.text, "Every group is in the growth range of 10–20 hard sets this week.");
    assert!(insights::weekly_sets(&[("chest", 0.0)], 10.0, 20.0, date()).is_none(), "nothing trained this week");
}
