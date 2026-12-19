//! Sleep need and the sleep score (`src/sleep.rs`): the need's parts, each part of the score, re-weighting, calibration,
//! and the history read from Garmin's days and the phone's sleep sessions, with Garmin's sleep window through the
//! repository on SQLite and Postgres. Every night is invented.

mod common;

use std::collections::BTreeMap;

use chrono::{Days, NaiveDate, NaiveDateTime};
use pulse_api::garmin::DailyMetrics;
use pulse_api::garmin::store::{self, GarminDay};
use pulse_api::health_samples::{Sleep, SleepStage, SleepStageKind, Source, StoredSample, Values};
use pulse_api::scope::UserScope;
use pulse_api::sleep::{self, History, Missing, Night, Part, Settings, Status};

const HOUR_S: f64 = 3600.0;
const HOUR_MS: i64 = 3_600_000;

fn date(text: &str) -> NaiveDate {
    text.parse().unwrap()
}

fn instant(text: &str) -> i64 {
    NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap().and_utc().timestamp_millis()
}

fn day(n: u64) -> NaiveDate {
    date("2027-04-01").checked_add_days(Days::new(n)).unwrap()
}

/// A night ending on `wake`'s date: in bed from 23:00 UTC the evening before for `in_bed_h`, asleep `asleep_h`, a
/// fifth of it deep and a fifth REM.
fn night(wake: NaiveDate, asleep_h: f64, in_bed_h: f64) -> Night {
    let bed = instant(&format!("{} 23:00", wake.pred_opt().unwrap()));
    Night {
        asleep_s: asleep_h * HOUR_S,
        in_bed_s: Some(in_bed_h * HOUR_S),
        deep_s: Some(asleep_h * HOUR_S * 0.2),
        rem_s: Some(asleep_h * HOUR_S * 0.2),
        bed_at: Some(bed),
        wake_at: Some(bed + (in_bed_h * HOUR_MS as f64) as i64),
        utc_offset_min: Some(0),
    }
}

/// `count` nights ending on day 0 to `count - 1`, each 8 h asleep out of 8.5 h in bed, with moderate strain.
fn steady(count: u64) -> History {
    let mut h = History::default();
    for n in 0..count {
        h.nights.insert(day(n), night(day(n), 8.0, 8.5));
        h.strain.insert(day(n), 10.0);
    }
    h
}

fn minutes(seconds: f64) -> f64 {
    seconds / 60.0
}

#[test]
fn the_need_starts_at_the_default_baseline() {
    let need = sleep::need(day(0), &History::default(), &Settings::default());
    assert_eq!(need.total_s, 8.0 * HOUR_S);
    assert!(!need.baseline_learned);
    assert_eq!((need.strain_s, need.debt_s, need.repayment_s, need.naps_s), (0.0, 0.0, 0.0, 0.0));
}

#[test]
fn strain_debt_and_naps_move_the_need() {
    let s = Settings::default();
    let mut h = History::default();
    // Strain 16 the day before: 6 points over 10, 5 minutes each.
    h.strain.insert(day(9), 16.0);
    assert_eq!(minutes(sleep::need(day(10), &h, &s).strain_s), 30.0);

    // Two short nights in the week before, 1 h and 3 h under the baseline: 4 h of debt, a quarter of it repaid.
    h.nights.insert(day(5), night(day(5), 7.0, 7.5));
    h.nights.insert(day(8), night(day(8), 5.0, 5.5));
    // Nights before the week don't count.
    h.nights.insert(day(1), night(day(1), 4.0, 4.5));
    let need = sleep::need(day(10), &h, &s);
    assert_eq!(minutes(need.debt_s), 240.0);
    assert_eq!(minutes(need.repayment_s), 60.0);

    // A 40-minute nap the day before the night comes off; a nap the day before that pays debt instead.
    h.naps.insert(day(9), 40.0 * 60.0);
    h.naps.insert(day(7), 60.0 * 60.0);
    let need = sleep::need(day(10), &h, &s);
    assert_eq!(minutes(need.naps_s), 40.0);
    assert_eq!(minutes(need.debt_s), 180.0);
    assert_eq!(minutes(need.total_s), 480.0 + 30.0 + 45.0 - 40.0);
}

#[test]
fn debt_repayment_is_capped() {
    let s = Settings::default();
    let mut h = History::default();
    for n in 0..7 {
        h.nights.insert(day(n), night(day(n), 5.0, 5.5));
    }
    let need = sleep::need(day(7), &h, &s);
    assert_eq!(minutes(need.debt_s), 7.0 * 180.0);
    assert_eq!(minutes(need.repayment_s), s.debt_max_minutes);
}

#[test]
fn the_baseline_is_learned_from_nights_after_rest_days() {
    let s = Settings::default();
    let mut h = History::default();
    for n in 1..=7 {
        h.nights.insert(day(n), night(day(n), 7.5, 8.0));
        h.strain.insert(day(n - 1), 3.0);
    }
    // A night after a hard day isn't a rest night.
    h.nights.insert(day(8), night(day(8), 9.5, 10.0));
    h.strain.insert(day(7), 15.0);
    let (baseline, learned) = sleep::baseline(day(20), &h, &s);
    assert!(learned);
    assert_eq!(baseline, 7.5 * HOUR_S);

    // Six rest nights aren't enough.
    h.nights.remove(&day(1));
    assert_eq!(sleep::baseline(day(20), &h, &s), (8.0 * HOUR_S, false));

    // A learned baseline is held within 7 and 10 hours.
    for n in 1..=7 {
        h.nights.insert(day(n), night(day(n), 5.0, 5.5));
    }
    assert_eq!(sleep::baseline(day(20), &h, &s), (7.0 * HOUR_S, true));
}

#[test]
fn a_steady_night_scores_full_marks_but_efficiency() {
    let s = Settings::default();
    let h = steady(31);
    let score = sleep::score(day(30), &h, &s);
    assert_eq!(score.status, Status::Scored);
    assert!(score.missing.is_empty(), "{:?}", score.missing);
    let parts: BTreeMap<Part, (f64, f64)> = score.components.iter().map(|c| (c.part, (c.score, c.weight))).collect();
    assert_eq!(parts[&Part::Duration], (100.0, 0.5));
    assert_eq!(parts[&Part::Consistency], (100.0, 0.2));
    assert_eq!(parts[&Part::Restorative], (100.0, 0.15));
    // 8 h of 8.5 h is 94% efficient: full marks.
    assert_eq!(parts[&Part::Efficiency], (100.0, 0.15));
    assert_eq!(score.score, Some(100));
}

#[test]
fn each_part_falls_with_its_input() {
    let s = Settings::default();
    let mut h = steady(31);
    // 6 h asleep of 8 h in bed (75%), in bed at 00:30 and up at 08:30, a third of the usual deep + REM share.
    let mut n = night(day(30), 6.0, 8.0);
    n.bed_at = Some(n.bed_at.unwrap() + 90 * 60_000);
    n.wake_at = Some(n.wake_at.unwrap() + 90 * 60_000);
    n.deep_s = Some(6.0 * HOUR_S * 0.2 / 3.0);
    n.rem_s = Some(6.0 * HOUR_S * 0.2 / 3.0);
    h.nights.insert(day(30), n);
    let score = sleep::score(day(30), &h, &s);
    let parts: BTreeMap<Part, f64> = score.components.iter().map(|c| (c.part, c.score)).collect();
    assert_eq!(score.need.total_s, 8.0 * HOUR_S);
    assert_eq!(parts[&Part::Duration], 75.0);
    // The usual night is 23:00 to 07:30: bed 90 min off and wake 60, a mean drift of 75 min.
    assert!((parts[&Part::Consistency] - 25.0).abs() < 1e-6, "{parts:?}");
    assert!((parts[&Part::Efficiency] - 25.0).abs() < 1e-9);
    assert!((parts[&Part::Restorative] - 100.0 / 3.0).abs() < 1e-9);
    let expected: f64 = 0.5 * 75.0 + 0.2 * 25.0 + 0.15 * 25.0 + 0.15 * 100.0 / 3.0;
    assert_eq!(score.score, Some(expected.round() as u8));
}

#[test]
fn consistency_wraps_round_midnight() {
    let s = Settings::default();
    let mut h = steady(31);
    // In bed at 00:20 rather than 23:00 and up at 07:20 rather than 07:30: 80 and 10 minutes off.
    let mut n = night(day(30), 7.0, 7.0);
    n.bed_at = Some(n.bed_at.unwrap() + 80 * 60_000);
    n.wake_at = Some(n.bed_at.unwrap() + 7 * HOUR_MS);
    h.nights.insert(day(30), n);
    let score = sleep::score(day(30), &h, &s);
    let consistency = score.components.iter().find(|c| c.part == Part::Consistency).unwrap().score;
    // Mean drift 45 min: three quarters of the way from 90 to 30.
    assert!((consistency - 75.0).abs() < 1e-6, "{consistency}");
}

#[test]
fn missing_parts_drop_out_and_the_rest_reweight() {
    let s = Settings::default();
    let mut h = steady(31);
    h.nights.insert(day(30), Night { asleep_s: 4.0 * HOUR_S, ..Night::default() });
    let score = sleep::score(day(30), &h, &s);
    assert_eq!(
        score.missing,
        vec![
            (Part::Consistency, Missing::NoData),
            (Part::Efficiency, Missing::NoData),
            (Part::Restorative, Missing::NoData)
        ]
    );
    assert_eq!(score.components.len(), 1);
    assert_eq!((score.components[0].part, score.components[0].weight), (Part::Duration, 1.0));
    assert_eq!(score.score, Some(50));

    // Times and stages tonight, but too few nights before to compare with.
    let mut h = History::default();
    for n in 25..=30 {
        h.nights.insert(day(n), Night { asleep_s: 8.0 * HOUR_S, ..Night::default() });
    }
    h.nights.insert(day(1), Night { asleep_s: 8.0 * HOUR_S, ..Night::default() });
    h.nights.insert(day(30), night(day(30), 8.0, 8.5));
    let score = sleep::score(day(30), &h, &s);
    assert_eq!(
        score.missing,
        vec![(Part::Consistency, Missing::BuildingBaseline), (Part::Restorative, Missing::BuildingBaseline)]
    );
    assert_eq!(score.status, Status::Scored);
}

#[test]
fn the_first_two_weeks_calibrate_and_no_sleep_has_no_score() {
    let s = Settings::default();
    let h = steady(14);
    let score = sleep::score(day(13), &h, &s);
    assert_eq!((score.status, score.score), (Status::Calibrating, None));
    assert_eq!(score.need.total_s, 8.0 * HOUR_S);
    assert!(!score.components.is_empty());

    let h = steady(15);
    assert_eq!(sleep::score(day(14), &h, &s).status, Status::Scored);

    let score = sleep::score(day(20), &h, &s);
    assert_eq!((score.status, score.score, score.night), (Status::NoSleep, None, None));
}

fn sample(start: &str, end: &str, offset: i64, stages: Vec<(SleepStageKind, &str, &str)>) -> StoredSample {
    let start_at = instant(start);
    StoredSample {
        source: Source::HealthConnect,
        record_id: format!("invented-{start}"),
        start_at,
        end_at: Some(instant(end)),
        utc_offset_min: offset,
        local_date: pulse_api::instant::local_date(start_at, offset),
        origin: None,
        values: Values::Sleep(Sleep {
            stages: stages
                .into_iter()
                .map(|(stage, a, b)| SleepStage { stage, start_at: instant(a), end_at: instant(b) })
                .collect(),
        }),
        time_unknown: false,
        created_at: 0,
        updated_at: 0,
    }
}

#[test]
fn phone_sessions_become_nights_and_naps() {
    let s = Settings::default();
    use SleepStageKind::*;
    let samples = vec![
        // A night split by getting up, at UTC−5, ending on the 2nd: one night.
        sample(
            "2027-04-02 03:30",
            "2027-04-02 07:00",
            -300,
            vec![
                (Light, "2027-04-02 03:30", "2027-04-02 05:00"),
                (Deep, "2027-04-02 05:00", "2027-04-02 06:00"),
                (Awake, "2027-04-02 06:00", "2027-04-02 06:30"),
                (Rem, "2027-04-02 06:30", "2027-04-02 07:00"),
            ],
        ),
        sample("2027-04-02 07:30", "2027-04-02 10:30", -300, vec![(Light, "2027-04-02 07:30", "2027-04-02 10:30")]),
        // An afternoon nap at 14:00 local, with no stages.
        sample("2027-04-02 19:00", "2027-04-02 19:45", -300, vec![]),
        // A short night with no stages, starting at 01:00 local: a night, not a nap.
        sample("2027-04-04 06:00", "2027-04-04 08:30", -300, vec![]),
    ];
    let h = History::from_sources(&[], &samples, BTreeMap::new(), &s);
    assert_eq!(h.nights.keys().copied().collect::<Vec<_>>(), vec![date("2027-04-02"), date("2027-04-04")]);
    let first = h.nights[&date("2027-04-02")];
    assert_eq!(first.asleep_s, 6.0 * HOUR_S);
    assert_eq!(first.in_bed_s, Some(7.0 * HOUR_S));
    assert_eq!((first.deep_s, first.rem_s), (Some(HOUR_S), Some(0.5 * HOUR_S)));
    assert_eq!((first.bed_at, first.wake_at), (Some(instant("2027-04-02 03:30")), Some(instant("2027-04-02 10:30"))));
    let short = h.nights[&date("2027-04-04")];
    assert_eq!((short.asleep_s, short.deep_s), (2.5 * HOUR_S, None));
    assert_eq!(h.naps, BTreeMap::from([(date("2027-04-02"), 45.0 * 60.0)]));
}

fn garmin_day(local_date: &str) -> GarminDay {
    GarminDay {
        local_date: local_date.into(),
        hrv_ms: None,
        sleep_seconds: None,
        sleep_score: None,
        sleep_deep_seconds: None,
        sleep_light_seconds: None,
        sleep_rem_seconds: None,
        sleep_awake_seconds: None,
        sleep_start_at: None,
        sleep_end_at: None,
        sleep_utc_offset_min: None,
        nap_seconds: None,
        resting_hr: None,
        body_battery_high: None,
        body_battery_low: None,
        stress_avg: None,
        steps: None,
        spo2_avg: None,
        vo2max_run: None,
        vo2max_bike: None,
    }
}

#[test]
fn garmin_wins_where_it_has_sleep() {
    let s = Settings::default();
    let samples = vec![
        sample("2027-04-01 23:00", "2027-04-02 07:00", 0, vec![]),
        sample("2027-04-02 23:00", "2027-04-03 07:00", 0, vec![]),
        sample("2027-04-02 13:00", "2027-04-02 13:30", 0, vec![]),
    ];
    let mut with_window = garmin_day("2027-04-02");
    with_window.sleep_seconds = Some(25_200);
    with_window.sleep_awake_seconds = Some(1_800);
    with_window.sleep_deep_seconds = Some(5_000);
    with_window.sleep_rem_seconds = Some(6_000);
    with_window.sleep_start_at = Some(instant("2027-04-01 22:00"));
    with_window.sleep_end_at = Some(instant("2027-04-02 06:00"));
    with_window.sleep_utc_offset_min = Some(120);
    with_window.nap_seconds = Some(600);
    // A Garmin day with no sleep (only steps) leaves the phone's night.
    let mut steps_only = garmin_day("2027-04-03");
    steps_only.steps = Some(9_000);
    let h = History::from_sources(&[with_window, steps_only], &samples, BTreeMap::new(), &s);

    let garmin = h.nights[&date("2027-04-02")];
    assert_eq!(garmin.asleep_s, 25_200.0);
    assert_eq!(garmin.in_bed_s, Some(8.0 * HOUR_S));
    assert_eq!((garmin.deep_s, garmin.rem_s), (Some(5_000.0), Some(6_000.0)));
    assert_eq!(garmin.utc_offset_min, Some(120));
    assert_eq!(h.naps[&date("2027-04-02")], 600.0);
    assert_eq!(h.nights[&date("2027-04-03")].asleep_s, 8.0 * HOUR_S);

    // Without a window, time in bed is asleep plus awake, and there are no bed and wake times.
    let mut no_window = garmin_day("2027-04-02");
    no_window.sleep_seconds = Some(25_200);
    no_window.sleep_awake_seconds = Some(1_800);
    let h = History::from_sources(&[no_window], &[], BTreeMap::new(), &s);
    let n = h.nights[&date("2027-04-02")];
    assert_eq!((n.in_bed_s, n.bed_at, n.deep_s), (Some(27_000.0), None, None));
}

#[tokio::test]
async fn garmin_sleep_windows_are_stored() {
    let user = UserScope::system("user-a");
    for db in common::databases_with_users(&["user-a"]).await {
        let mut d = DailyMetrics::empty(date("2027-04-02"));
        d.sleep_seconds = Some(25_200);
        d.sleep_start_at = Some(instant("2027-04-01 22:00"));
        d.sleep_end_at = Some(instant("2027-04-02 06:00"));
        d.sleep_utc_offset_min = Some(-300);
        d.nap_seconds = Some(900);
        store::save_day(&db.pool, &user, &d, 1).await.unwrap();
        // A later sync without the window keeps it.
        let mut later = DailyMetrics::empty(date("2027-04-02"));
        later.steps = Some(8_000);
        store::save_day(&db.pool, &user, &later, 2).await.unwrap();

        let days = store::days(&db.pool, &user, "2027-04-02", "2027-04-02").await.unwrap();
        let g = &days[0];
        assert_eq!(
            (g.sleep_start_at, g.sleep_end_at, g.sleep_utc_offset_min, g.nap_seconds, g.steps),
            (Some(instant("2027-04-01 22:00")), Some(instant("2027-04-02 06:00")), Some(-300), Some(900), Some(8_000)),
            "{}",
            db.kind
        );
        db.close().await;
    }
}
