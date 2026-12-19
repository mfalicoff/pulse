//! `src/recovery.rs`: Recovery 0–100 on invented histories (`docs/pulse/scoring.md`, "Recovery"). Smooth made-up
//! patterns, not anyone's nights.

use chrono::{Days, NaiveDate};
use pulse_api::readiness::{HealthDay, Level, Thresholds};
use pulse_api::recovery::{self, Cap, Context, Input, Missing, Recovery, Settings, Status};

fn day0() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 2, 1).expect("a date")
}

/// An invented night `i` days after the start, wandering around a steady baseline.
fn night(i: u64) -> HealthDay {
    let wave = ((i * 7 % 11) as f64) - 5.0;
    HealthDay {
        hrv_ms: Some(62.0 + wave * 1.3),
        sleep_seconds: Some(27_000.0 + wave * 240.0),
        resting_hr: Some(50.0 + ((i * 5 % 7) as f64) - 3.0),
        body_battery_high: Some(70.0 + wave * 2.0),
        stress_avg: Some(30.0 + wave),
        ..HealthDay::new("garmin", day0() + Days::new(i))
    }
}

/// `nights` nights, then the morning scored (`nights` days after the start), changed by `edit`.
fn history(nights: u64, edit: impl FnOnce(&mut HealthDay)) -> (NaiveDate, Vec<HealthDay>) {
    let mut out: Vec<HealthDay> = (0..nights).map(night).collect();
    let mut last = night(nights);
    edit(&mut last);
    out.push(last);
    (day0() + Days::new(nights), out)
}

fn score(nights: u64, edit: impl FnOnce(&mut HealthDay), cx: Context) -> Recovery {
    let (day, history) = history(nights, edit);
    recovery::recovery(day, &history, &Thresholds::default(), &Settings::default(), &cx)
}

fn in_band(r: &Recovery) -> bool {
    let (low, high) = recovery::band(r.readiness.level.expect("a verdict"));
    r.score.is_some_and(|s| (low..=high).contains(&s))
}

#[test]
fn an_ordinary_morning_is_green_and_scored_in_its_band() {
    let r = score(28, |_| {}, Context::default());
    assert_eq!(r.status, Status::Scored);
    assert_eq!(r.readiness.level, Some(Level::Green));
    assert!(in_band(&r), "{:?}", r.score);
    assert_eq!(r.components.len(), 4);
    let total: f64 = r.components.iter().map(|c| c.weight).sum();
    assert!((total - 1.0).abs() < 1e-12);
    assert!(r.missing.is_empty());
}

#[test]
fn a_better_night_scores_higher() {
    let usual = score(28, |_| {}, Context::default()).score.expect("a score");
    let better = score(
        28,
        |n| {
            n.hrv_ms = Some(70.0);
            n.resting_hr = Some(46.0);
            n.stress_avg = Some(22.0);
        },
        Context::default(),
    )
    .score
    .expect("a score");
    assert!(better > usual, "{better} > {usual}");
}

#[test]
fn the_score_never_disagrees_with_the_verdict() {
    // Low body battery makes the day yellow; the inputs recovery weighs are great, so the raw score would be green.
    let r = score(
        28,
        |n| {
            n.body_battery_high = Some(20.0);
            n.hrv_ms = Some(70.0);
            n.resting_hr = Some(44.0);
            n.stress_avg = Some(10.0);
            n.sleep_seconds = Some(33_000.0);
        },
        Context::default(),
    );
    assert_eq!(r.readiness.level, Some(Level::Yellow));
    assert_eq!(r.score, Some(66));

    // Short sleep alone makes the day yellow, but a green-looking rest can't lift it out of the yellow band.
    let r = score(28, |n| n.sleep_seconds = Some(5.0 * 3600.0), Context::default());
    assert_eq!(r.readiness.level, Some(Level::Yellow));
    assert!(in_band(&r), "{:?}", r.score);

    // Two signals off: red, 0–33.
    let r = score(
        28,
        |n| {
            n.hrv_ms = Some(45.0);
            n.resting_hr = Some(60.0);
        },
        Context::default(),
    );
    assert_eq!(r.readiness.level, Some(Level::Red));
    assert!(in_band(&r), "{:?}", r.score);
}

#[test]
fn illness_caps_at_33() {
    let r = score(28, |_| {}, Context { ill: true, ..Context::default() });
    assert_eq!(r.score, Some(33));
    assert_eq!(r.caps, vec![Cap::Illness]);
}

#[test]
fn an_energy_deficit_over_a_quarter_caps_at_66() {
    let r = score(28, |_| {}, Context { energy_deficit: Some(0.3), ..Context::default() });
    assert_eq!(r.score, Some(66));
    assert_eq!(r.caps, vec![Cap::EnergyDeficit]);

    let at_limit = score(28, |_| {}, Context { energy_deficit: Some(0.25), ..Context::default() });
    assert!(at_limit.score.expect("a score") > 66);
    assert!(at_limit.caps.is_empty());
}

#[test]
fn a_cap_above_the_score_changes_nothing() {
    let r = score(
        28,
        |n| {
            n.hrv_ms = Some(45.0);
            n.resting_hr = Some(60.0);
        },
        Context { ill: true, energy_deficit: Some(0.5), ..Context::default() },
    );
    assert!(r.score.expect("a score") <= 33);
    assert!(r.caps.is_empty());
}

#[test]
fn the_first_14_days_are_calibrating() {
    let r = score(13, |_| {}, Context::default());
    assert_eq!(r.status, Status::Calibrating);
    assert_eq!(r.score, None);
    // Day 14 of the data: readiness still needs 14 nights before the day, which it now has.
    let r = score(14, |_| {}, Context::default());
    assert_eq!(r.status, Status::Scored);
}

#[test]
fn missing_inputs_drop_out_and_the_rest_are_reweighted() {
    let r = score(
        28,
        |n| {
            n.stress_avg = None;
            n.sleep_seconds = None;
        },
        Context::default(),
    );
    assert_eq!(r.status, Status::Scored);
    assert_eq!(r.missing, vec![(Input::Sleep, Missing::NoData), (Input::Stress, Missing::NoData)]);
    let hrv = r.components.iter().find(|c| c.input == Input::Hrv).expect("HRV counts");
    assert!((hrv.weight - 0.5 / 0.7).abs() < 1e-12);
}

#[test]
fn an_input_without_a_baseline_is_named() {
    // Stress starts being recorded on the morning scored: no baseline for it yet.
    let (day, mut history) = history(28, |_| {});
    for h in history.iter_mut().filter(|h| h.day < day) {
        h.stress_avg = None;
    }
    let r = recovery::recovery(day, &history, &Thresholds::default(), &Settings::default(), &Context::default());
    assert_eq!(r.missing, vec![(Input::Stress, Missing::BuildingBaseline)]);
}

#[test]
fn sleep_is_judged_against_the_need_when_there_is_one() {
    let usual = score(28, |_| {}, Context::default());
    let needy = score(28, |_| {}, Context { sleep_need_seconds: Some(9.0 * 3600.0), ..Context::default() });
    let z = |r: &Recovery| r.components.iter().find(|c| c.input == Input::Sleep).expect("sleep counts").z;
    assert!(z(&needy) < z(&usual));
    assert!(needy.score <= usual.score);
}

#[test]
fn nothing_to_score() {
    let r = recovery::recovery(day0(), &[], &Thresholds::default(), &Settings::default(), &Context::default());
    assert_eq!(r.status, Status::Unavailable);
    assert_eq!(r.score, None);

    // Only body battery for the morning: a verdict, but nothing recovery weighs.
    let r = score(
        28,
        |n| {
            n.hrv_ms = None;
            n.sleep_seconds = None;
            n.resting_hr = None;
            n.stress_avg = None;
        },
        Context::default(),
    );
    assert!(r.readiness.level.is_some());
    assert_eq!(r.status, Status::Unavailable);
    assert_eq!(r.missing.len(), 4);
}

#[test]
fn history_after_the_day_is_ignored() {
    let (day, mut history) = history(28, |_| {});
    let before = recovery::recovery(day, &history, &Thresholds::default(), &Settings::default(), &Context::default());
    history.extend((29..36).map(|i| HealthDay { hrv_ms: Some(95.0), ..night(i) }));
    let after = recovery::recovery(day, &history, &Thresholds::default(), &Settings::default(), &Context::default());
    assert_eq!(before, after);
}
