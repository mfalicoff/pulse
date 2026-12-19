//! `src/strain.rs`: strain 0–21 and today's target (`docs/pulse/scoring.md`, "Strain") on invented days.

use chrono::{Days, NaiveDate};
use pulse_api::readiness::{HealthDay, Level, Thresholds};
use pulse_api::recovery::{self, Context};
use pulse_api::strain::{self, ActivityPart, Day, Missing, Settings, StepCount, Target};

fn part(id: &str, tss: f64) -> ActivityPart {
    ActivityPart { id: id.to_owned(), tss }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn a_rest_day_with_no_steps_is_zero_and_says_steps_are_missing() {
    let s = strain::strain(&Day::default(), &Settings::default());
    assert_eq!(s.strain, 0.0);
    assert_eq!(s.tss, 0.0);
    assert_eq!(s.missing, vec![Missing::Steps]);
}

#[test]
fn the_days_activities_add_up() {
    let st = Settings::default();
    let s = strain::strain(&Day { activities: vec![part("a", 60.0), part("b", 40.0)], steps: Some(0.0) }, &st);
    assert!(close(s.tss, 100.0));
    assert!(close(s.strain, 21.0 * (1.0 - (-100.0_f64 / 90.0).exp())));
    assert!((s.strain - 14.0).abs() < 0.2, "{}", s.strain);
    assert!(s.missing.is_empty());
    assert_eq!(s.activities.len(), 2);
}

#[test]
fn ten_thousand_steps_are_about_ten_tss() {
    let s = strain::strain(&Day { activities: vec![], steps: Some(10_000.0) }, &Settings::default());
    assert!(close(s.steps_tss, 10.0));
    assert!(close(s.tss, 10.0));
    assert!(s.strain > 2.0 && s.strain < 2.5, "{}", s.strain);
}

#[test]
fn strain_rises_live_as_the_day_fills_in() {
    let st = Settings::default();
    let morning = strain::strain(&Day { activities: vec![], steps: Some(2_000.0) }, &st);
    let noon = strain::strain(&Day { activities: vec![part("run", 70.0)], steps: Some(5_000.0) }, &st);
    let evening =
        strain::strain(&Day { activities: vec![part("run", 70.0), part("lift", 35.0)], steps: Some(9_000.0) }, &st);
    assert!(morning.strain < noon.strain && noon.strain < evening.strain);
    assert!(evening.strain < 21.0);
}

#[test]
fn bad_activity_tss_counts_as_none() {
    let s = strain::strain(
        &Day { activities: vec![part("a", f64::NAN), part("b", -10.0), part("c", 20.0)], steps: None },
        &Settings::default(),
    );
    assert!(close(s.tss, 20.0));
}

#[test]
fn every_constant_is_a_setting() {
    let st = Settings { max: 10.0, k: 50.0, steps_per_tss: 500.0, ..Settings::default() };
    let s = strain::strain(&Day { activities: vec![part("a", 40.0)], steps: Some(5_000.0) }, &st);
    assert!(close(s.steps_tss, 10.0));
    assert!(close(s.strain, 10.0 * (1.0 - (-1.0_f64).exp())));

    // A stored setting names only what it changes; the rest keep their defaults.
    let partial: Settings =
        serde_json::from_str(r#"{"k": 120, "red_target": {"low": 0, "high": 8}}"#).expect("settings");
    assert_eq!(partial.k, 120.0);
    assert_eq!(partial.red_target, Target { low: 0.0, high: 8.0 });
    assert_eq!(partial.green_target, Settings::default().green_target);
    assert_eq!(partial.max, 21.0);
}

#[test]
fn the_target_follows_the_recovery_level() {
    let s = Settings::default();
    assert_eq!(strain::target_for(Level::Green, &s), Target { low: 14.0, high: 18.0 });
    assert_eq!(strain::target_for(Level::Yellow, &s), Target { low: 10.0, high: 14.0 });
    assert_eq!(strain::target_for(Level::Red, &s), Target { low: 0.0, high: 10.0 });
}

// Recovery on an invented, steady history (as in `tests/recovery.rs`).

fn day0() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 3, 1).expect("a date")
}

fn night(i: u64) -> HealthDay {
    let wave = ((i * 7 % 11) as f64) - 5.0;
    HealthDay {
        hrv_ms: Some(60.0 + wave * 1.2),
        sleep_seconds: Some(26_500.0 + wave * 200.0),
        resting_hr: Some(52.0 + ((i * 5 % 7) as f64) - 3.0),
        body_battery_high: Some(72.0 + wave * 2.0),
        stress_avg: Some(28.0 + wave),
        ..HealthDay::new("garmin", day0() + Days::new(i))
    }
}

fn recovery_after(nights: u64, cx: Context) -> recovery::Recovery {
    let history: Vec<HealthDay> = (0..=nights).map(night).collect();
    recovery::recovery(
        day0() + Days::new(nights),
        &history,
        &Thresholds::default(),
        &recovery::Settings::default(),
        &cx,
    )
}

#[test]
fn an_ordinary_green_morning_targets_green() {
    let r = recovery_after(28, Context::default());
    assert_eq!(r.readiness.level, Some(Level::Green));
    assert_eq!(strain::target(&r, &Settings::default()), Some(Target { low: 14.0, high: 18.0 }));
}

#[test]
fn a_capped_score_gets_the_lower_target() {
    // Ill: the score is capped into red even though the verdict is green.
    let r = recovery_after(28, Context { ill: true, ..Context::default() });
    assert_eq!(r.readiness.level, Some(Level::Green));
    assert_eq!(strain::target(&r, &Settings::default()), Some(Target { low: 0.0, high: 10.0 }));

    // An energy deficit: capped into yellow.
    let r = recovery_after(28, Context { energy_deficit: Some(0.4), ..Context::default() });
    assert_eq!(strain::target(&r, &Settings::default()), Some(Target { low: 10.0, high: 14.0 }));
}

#[test]
fn no_recovery_score_means_no_target() {
    let r = recovery_after(5, Context::default());
    assert_eq!(r.status, recovery::Status::Calibrating);
    assert_eq!(strain::target(&r, &Settings::default()), None);
}

// Steps outside activities

const MIN: i64 = 60_000;

fn steps(start_min: i64, end_min: i64, count: f64) -> StepCount {
    StepCount { start: start_min * MIN, end: end_min * MIN, count }
}

#[test]
fn no_step_data_is_none() {
    assert_eq!(strain::steps_outside(&[], &[(0, 60 * MIN)]), None);
}

#[test]
fn steps_inside_an_activity_are_not_counted_twice() {
    let samples = [steps(0, 60, 1_000.0), steps(60, 120, 6_000.0), steps(120, 180, 500.0)];
    let run = [(60 * MIN, 120 * MIN)];
    assert_eq!(strain::steps_outside(&samples, &run), Some(1_500.0));
    assert_eq!(strain::steps_outside(&samples, &[]), Some(7_500.0));
}

#[test]
fn a_stretch_partly_inside_keeps_its_share_outside() {
    // Half the stretch is inside the activity; overlapping activities count once.
    let samples = [steps(0, 60, 1_200.0)];
    let windows = [(30 * MIN, 50 * MIN), (40 * MIN, 60 * MIN), (500 * MIN, 400 * MIN)];
    let out = strain::steps_outside(&samples, &windows).expect("steps");
    assert!(close(out, 600.0), "{out}");
}

#[test]
fn an_instant_counts_unless_it_is_inside_an_activity() {
    let samples = [steps(10, 10, 300.0), steps(90, 90, 200.0)];
    assert_eq!(strain::steps_outside(&samples, &[(0, 60 * MIN)]), Some(200.0));
}
