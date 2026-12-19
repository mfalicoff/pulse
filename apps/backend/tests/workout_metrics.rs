//! Workout metrics (`src/workout_metrics.rs`) on invented recordings: NP, VI, IF and TSS, efficiency factor,
//! decoupling, the power and pace curves, time in zone with the zones in force that day, splits, laps, recovery heart
//! rate and what is missing; and `for_activity` through the repositories on SQLite and Postgres with two users.
//! Invented users, streams and thresholds only.

mod common;

use std::collections::BTreeMap;

use common::fit_writer::{Activity, Sample, SessionSpec, sport};
use pulse_api::activity_files;
use pulse_api::fit::{Lap, ParsedFit, Pause, Session, Streams};
use pulse_api::load;
use pulse_api::scope::UserScope;
use pulse_api::workout_metrics::{self, Missing, Sport, WorkoutMetrics};
use pulse_api::zones::repo as zones_repo;
use pulse_api::zones::{DistanceUnit, Method, Setup, Threshold, ThresholdName, ThresholdSource, ZoneKind};

const START_MS: i64 = 1_772_416_800_000;

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-9, "{actual} is not {expected}");
}

fn some_close(actual: Option<f64>, expected: f64) {
    close(actual.unwrap_or_else(|| panic!("expected {expected}, got None")), expected);
}

/// A recording of one session of `sport`, one record per second at `time_s`.
fn recording(sport: &str, time_s: Vec<i64>) -> ParsedFit {
    let elapsed = time_s.last().map_or(0, |t| t + 1) as f64;
    ParsedFit {
        start_at: START_MS,
        utc_offset_s: Some(0),
        local_date: Some("2026-03-02".to_owned()),
        manufacturer: Some("garmin".to_owned()),
        sessions: vec![Session {
            sport: sport.to_owned(),
            start_at: START_MS,
            elapsed_s: Some(elapsed),
            timer_s: Some(elapsed),
            ..Session::default()
        }],
        laps: Vec::new(),
        streams: Streams { time_s, ..Streams::default() },
        pauses: Vec::new(),
    }
}

fn seconds(n: i64) -> Vec<i64> {
    (0..n).collect()
}

fn channel(values: impl IntoIterator<Item = f64>) -> Option<Vec<Option<f64>>> {
    Some(values.into_iter().map(Some).collect())
}

fn threshold(value: i64) -> Option<Threshold> {
    Some(Threshold { value, source: ThresholdSource::Manual, measured_on: None })
}

fn setup(kind: ZoneKind, set: &[(ThresholdName, i64)]) -> Setup {
    let mut setup = Setup::new(kind);
    for (name, value) in set {
        setup.thresholds.set(*name, threshold(*value));
    }
    setup
}

fn zones(setups: &[(ZoneKind, Setup)]) -> BTreeMap<ZoneKind, Setup> {
    setups.iter().cloned().collect()
}

/// Seconds in each zone of `kind`, zone 1 first.
fn time_in(metrics: &WorkoutMetrics, kind: ZoneKind) -> Vec<i64> {
    let t = metrics.time_in_zones.iter().find(|t| t.kind == kind).unwrap_or_else(|| panic!("no {kind:?} zones"));
    t.zones.iter().map(|z| z.seconds).collect()
}

/// A steady hour on the bike: 200 W at 150 bpm.
fn steady_ride() -> ParsedFit {
    let mut fit = recording("cycling", seconds(3600));
    fit.streams.power_w = channel((0..3600).map(|_| 200.0));
    fit.streams.heart_rate_bpm = channel((0..3600).map(|_| 150.0));
    fit
}

#[test]
fn a_steady_ride_scores_from_power() {
    let setups = zones(&[
        (ZoneKind::Power, setup(ZoneKind::Power, &[(ThresholdName::FtpW, 250)])),
        (ZoneKind::HeartRateCycling, setup(ZoneKind::HeartRateCycling, &[(ThresholdName::LthrBpm, 160)])),
    ]);
    let m = workout_metrics::compute(&steady_ride(), &setups, DistanceUnit::Km);

    assert_eq!(m.sport, Sport::Bike);
    assert_eq!(m.duration_s, 3600);
    assert_eq!(m.moving_s, 3600, "no speed stream: the timer time");
    some_close(m.avg_power_w, 200.0);
    some_close(m.normalized_power_w, 200.0);
    some_close(m.variability_index, 1.0);
    some_close(m.intensity_factor, 0.8);
    some_close(m.tss, 64.0);
    assert_eq!(m.tss_method, Some(load::Method::Power));
    some_close(m.efficiency_factor, 200.0 / 150.0);
    some_close(m.power_hr_decoupling_pct, 0.0);
    assert_eq!(m.aerobic_decoupling_pct, None, "no speed");

    let durations: Vec<usize> = m.power_curve.iter().map(|p| p.duration_s).collect();
    assert_eq!(durations, [1, 5, 10, 15, 30, 60, 120, 300, 600, 1200, 1800, 3600]);
    assert!(m.power_curve.iter().all(|p| (p.watts - 200.0).abs() < 1e-9));

    // Coggan at 250 W: zone 3 is 190–227 W. LTHR 160: zone 3 is 144–151 bpm.
    assert_eq!(time_in(&m, ZoneKind::Power), [0, 0, 3600, 0, 0, 0, 0]);
    assert_eq!(time_in(&m, ZoneKind::HeartRateCycling), [0, 0, 3600, 0, 0]);
    assert!(m.pace_curve.is_empty() && m.splits.is_empty());
    assert_eq!(m.missing, [Missing::Distance, Missing::HeartRateAfterEnd]);
    assert!(m.zones_missing.is_empty());
}

#[test]
fn intervals_raise_normalised_power_above_the_average() {
    let mut fit = recording("cycling", seconds(1800));
    // 5 minutes at 300 W, 5 minutes at 100 W, three times.
    let power: Vec<f64> = (0..1800).map(|t| if (t / 300) % 2 == 0 { 300.0 } else { 100.0 }).collect();
    let samples: Vec<(f64, f64)> = power.iter().enumerate().map(|(t, w)| (t as f64, *w)).collect();
    fit.streams.power_w = channel(power);
    let setups = zones(&[(ZoneKind::Power, setup(ZoneKind::Power, &[(ThresholdName::FtpW, 250)]))]);
    let m = workout_metrics::compute(&fit, &setups, DistanceUnit::Km);

    some_close(m.avg_power_w, 200.0);
    let np = load::normalized_power(&samples).unwrap();
    some_close(m.normalized_power_w, np);
    assert!(np > 200.0);
    some_close(m.variability_index, np / 200.0);
    some_close(m.intensity_factor, np / 250.0);
    some_close(m.tss, load::power_tss(1800.0, np, 250.0));
    let best_5min = m.power_curve.iter().find(|p| p.duration_s == 300).unwrap();
    close(best_5min.watts, 300.0);
    let best_10min = m.power_curve.iter().find(|p| p.duration_s == 600).unwrap();
    close(best_10min.watts, 200.0);
    assert_eq!(time_in(&m, ZoneKind::Power), [900, 0, 0, 0, 900, 0, 0], "100 W in zone 1, 300 W in zone 5");
    assert!(m.missing.contains(&Missing::HeartRate));
    assert!(m.zones_missing.is_empty(), "heart rate zones aren't asked for without heart rate");
}

/// 40 minutes at 4 m/s (4:10 /km), heart rate climbing from 140 to 160 bpm.
fn drifting_run() -> ParsedFit {
    let n = 2400;
    let mut fit = recording("running", seconds(n));
    fit.streams.speed_mps = channel((0..n).map(|_| 4.0));
    fit.streams.distance_m = channel((0..n).map(|t| 4.0 * t as f64));
    fit.streams.heart_rate_bpm = channel((0..n).map(|t| if t < n / 2 { 145.0 } else { 155.0 }));
    fit.streams.cadence = channel((0..n).map(|_| 176.0));
    fit
}

#[test]
fn a_run_has_splits_a_pace_curve_and_aerobic_decoupling() {
    let setups = zones(&[
        (ZoneKind::RunPace, setup(ZoneKind::RunPace, &[(ThresholdName::ThresholdPaceSPerKm, 250)])),
        (ZoneKind::HeartRateRunning, setup(ZoneKind::HeartRateRunning, &[(ThresholdName::LthrBpm, 170)])),
    ]);
    let m = workout_metrics::compute(&drifting_run(), &setups, DistanceUnit::Km);

    assert_eq!(m.sport, Sport::Run);
    assert_eq!(m.duration_s, 2400);
    assert_eq!(m.moving_s, 2400);
    some_close(m.distance_m, 9596.0);
    // At threshold pace: IF 1, so 40 minutes is 66.7.
    assert_eq!(m.tss_method, Some(load::Method::Pace));
    some_close(m.intensity_factor, 1.0);
    some_close(m.tss, 2400.0 / 3600.0 * 100.0);
    some_close(m.avg_hr_bpm, 150.0);
    some_close(m.efficiency_factor, 9596.0 / 2399.0 * 60.0 / 150.0);
    // The same speed for 10 beats more: (1/145 − 1/155) / (1/145).
    some_close(m.aerobic_decoupling_pct, (1.0 - 145.0 / 155.0) * 100.0);
    assert_eq!(m.power_hr_decoupling_pct, None);

    let curve: Vec<(f64, f64)> = m.pace_curve.iter().map(|p| (p.distance_m, p.time_s)).collect();
    assert_eq!(curve, [(400.0, 100.0), (1000.0, 250.0), (1609.344, 403.0), (5000.0, 1250.0)]);
    close(m.pace_curve[1].pace_s_per_km, 250.0);

    assert_eq!(m.split_m, 1000.0);
    assert_eq!(m.splits.len(), 10, "nine whole kilometres and the last 596 m");
    for split in &m.splits[..9] {
        assert_eq!(split.time_s, 250);
        close(split.pace_s, 250.0);
        close(split.distance_m, 1000.0);
        some_close(split.avg_cadence, 176.0);
        assert_eq!(split.ascent_m, None, "no altitude");
    }
    some_close(m.splits[0].avg_hr_bpm, 145.0);
    some_close(m.splits[8].avg_hr_bpm, 155.0);
    let last = m.splits[9];
    assert_eq!((last.number, last.time_s), (10, 150));
    close(last.distance_m, 596.0);
    close(last.pace_s, 150.0 / 0.596);

    // Threshold pace 4:10: zone 4 is 4:08–4:25. LTHR 170: zone 2 is 144–152 bpm, zone 3 153–161.
    assert_eq!(time_in(&m, ZoneKind::RunPace), [0, 0, 0, 2400, 0]);
    assert_eq!(time_in(&m, ZoneKind::HeartRateRunning), [0, 1200, 1200, 0, 0]);
}

#[test]
fn miles_split_by_the_mile() {
    let m = workout_metrics::compute(&drifting_run(), &BTreeMap::new(), DistanceUnit::Miles);
    close(m.split_m, 1609.344);
    assert_eq!(m.splits.len(), 6);
    assert_eq!(m.splits[0].time_s, 403, "the first record at or past a mile is at 403 s");
    close(m.splits[0].pace_s, 403.0);
}

#[test]
fn a_short_run_has_no_decoupling() {
    let mut fit = drifting_run();
    let n = 600;
    fit.streams.time_s.truncate(n);
    for c in [&mut fit.streams.speed_mps, &mut fit.streams.distance_m, &mut fit.streams.heart_rate_bpm] {
        c.as_mut().unwrap().truncate(n);
    }
    let m = workout_metrics::compute(&fit, &BTreeMap::new(), DistanceUnit::Km);
    assert_eq!(m.aerobic_decoupling_pct, None);
    assert!(m.missing.contains(&Missing::TooShortForDecoupling));
}

#[test]
fn without_zones_the_metrics_say_what_is_missing() {
    let m = workout_metrics::compute(&drifting_run(), &BTreeMap::new(), DistanceUnit::Km);
    assert_eq!(m.tss, None);
    assert_eq!(m.intensity_factor, None);
    assert!(m.time_in_zones.is_empty());
    let kinds: Vec<ZoneKind> = m.zones_missing.iter().map(|z| z.kind).collect();
    assert_eq!(kinds, [ZoneKind::HeartRateRunning, ZoneKind::RunPace]);
    assert!(m.zones_missing.iter().all(|z| z.missing.is_empty()), "never set up");
    assert_eq!(
        m.missing,
        [
            Missing::Power,
            Missing::ThresholdPaceSPerKm,
            Missing::LthrBpm,
            Missing::RestingHrBpm,
            Missing::HeartRateAfterEnd
        ]
    );
    assert!(!m.splits.is_empty() && !m.pace_curve.is_empty(), "the recording's own metrics stay");

    // Zones set up with no threshold name what they lack.
    let setups = zones(&[(ZoneKind::RunPace, Setup::new(ZoneKind::RunPace))]);
    let m = workout_metrics::compute(&drifting_run(), &setups, DistanceUnit::Km);
    let run_pace = m.zones_missing.iter().find(|z| z.kind == ZoneKind::RunPace).unwrap();
    assert_eq!(run_pace.missing, [pulse_api::zones::Missing::Threshold(ThresholdName::ThresholdPaceSPerKm)]);
}

#[test]
fn heart_rate_scores_a_ride_without_power() {
    let mut fit = recording("cycling", seconds(3600));
    fit.streams.heart_rate_bpm = channel((0..3600).map(|_| 140.0));
    let setups = zones(&[(
        ZoneKind::HeartRateCycling,
        setup(ZoneKind::HeartRateCycling, &[(ThresholdName::LthrBpm, 170), (ThresholdName::RestingHrBpm, 50)]),
    )]);
    let m = workout_metrics::compute(&fit, &setups, DistanceUnit::Km);
    assert_eq!(m.tss_method, Some(load::Method::HeartRate));
    some_close(m.intensity_factor, 0.75);
    some_close(m.tss, 56.25);
    assert_eq!(m.efficiency_factor, None, "no power, no distance");
    assert!(m.power_curve.is_empty());
    assert!(m.missing.contains(&Missing::Power));
}

#[test]
fn pauses_and_gaps_are_left_out() {
    let mut fit = steady_ride();
    fit.pauses = vec![Pause { start_s: 100, end_s: Some(160) }];
    // A 30-second gap in the records counts as a pause too.
    let keep: Vec<usize> = (0..3600).filter(|t| !(1000..1030).contains(t)).collect();
    let s = &mut fit.streams;
    s.time_s = keep.iter().map(|t| *t as i64).collect();
    s.power_w = channel(keep.iter().map(|_| 200.0));
    s.heart_rate_bpm = channel(keep.iter().map(|_| 150.0));
    let m = workout_metrics::compute(&fit, &BTreeMap::new(), DistanceUnit::Km);
    // 3600 s, less the 60 s pause, the 30 s gap and the second before it, which can't hold over the gap.
    assert_eq!(m.duration_s, 3600 - 60 - 31);
}

#[test]
fn recovery_heart_rate_is_read_after_the_workout_ends() {
    // Ten minutes, then the timer stops for good and the watch keeps recording heart rate for two minutes.
    let mut fit = recording("running", seconds(741));
    fit.sessions[0].elapsed_s = Some(741.0);
    fit.pauses = vec![Pause { start_s: 600, end_s: None }];
    fit.streams.heart_rate_bpm = channel((0..741).map(|t| match t {
        ..600 => 170.0,
        600..660 => 150.0,
        660..720 => 140.0,
        _ => 120.0,
    }));
    let m = workout_metrics::compute(&fit, &BTreeMap::new(), DistanceUnit::Km);
    assert_eq!(m.duration_s, 600, "the recovery isn't training");
    let r = m.recovery_hr.unwrap();
    close(r.end_bpm, 170.0);
    some_close(r.drop_60_bpm, 30.0);
    some_close(r.drop_120_bpm, 50.0);
    assert!(!m.missing.contains(&Missing::HeartRateAfterEnd));
    some_close(m.max_hr_bpm, 170.0);
}

#[test]
fn the_usual_recovery_is_the_median_of_three_or_more() {
    assert_eq!(workout_metrics::usual_recovery(&[20.0, 30.0]), None);
    some_close(workout_metrics::usual_recovery(&[30.0, 20.0, 40.0]), 30.0);
    some_close(workout_metrics::usual_recovery(&[10.0, 40.0, 20.0, 30.0]), 25.0);
}

#[test]
fn laps_carry_their_share_of_ftp() {
    let mut fit = steady_ride();
    fit.laps = vec![
        Lap { start_at: START_MS, timer_s: Some(240.0), avg_power_w: Some(300.0), ..Lap::default() },
        Lap {
            start_at: START_MS + 240_000,
            timer_s: Some(180.0),
            avg_power_w: Some(120.0),
            intensity: Some("rest".to_owned()),
            ..Lap::default()
        },
    ];
    let setups = zones(&[(ZoneKind::Power, setup(ZoneKind::Power, &[(ThresholdName::FtpW, 250)]))]);
    let m = workout_metrics::compute(&fit, &setups, DistanceUnit::Km);
    assert_eq!(m.laps.len(), 2);
    assert_eq!((m.laps[1].number, m.laps[1].start_s), (2, 240));
    some_close(m.laps[0].ftp_pct, 120.0);
    some_close(m.laps[1].ftp_pct, 48.0);
    assert_eq!(m.laps[1].intensity.as_deref(), Some("rest"));

    let m = workout_metrics::compute(&fit, &BTreeMap::new(), DistanceUnit::Km);
    assert_eq!(m.laps[0].ftp_pct, None, "no FTP");
}

#[test]
fn a_strength_session_has_heart_rate_only() {
    let mut fit = recording("training", seconds(1800));
    fit.sessions[0].sub_sport = Some("strength_training".to_owned());
    fit.streams.heart_rate_bpm = channel((0..1800).map(|_| 110.0));
    let m = workout_metrics::compute(&fit, &BTreeMap::new(), DistanceUnit::Km);
    assert_eq!(m.sport, Sport::Strength);
    assert_eq!(m.tss, None);
    assert!(m.splits.is_empty() && m.pace_curve.is_empty() && m.power_curve.is_empty());
    assert_eq!(m.zones_missing.iter().map(|z| z.kind).collect::<Vec<_>>(), [ZoneKind::HeartRateOther]);
    assert!(!m.missing.contains(&Missing::LthrBpm), "strength isn't scored from heart rate");
}

#[test]
fn an_empty_recording_has_nothing() {
    let m = workout_metrics::compute(&recording("running", Vec::new()), &BTreeMap::new(), DistanceUnit::Km);
    assert_eq!(m.duration_s, 0);
    assert_eq!(m.tss, None);
    assert_eq!(m.missing, [Missing::HeartRate, Missing::Power, Missing::Distance]);
}

fn hr_zones(lthr: i64) -> Setup {
    setup(ZoneKind::HeartRateRunning, &[(ThresholdName::LthrBpm, lthr)])
}

#[tokio::test]
async fn for_activity_uses_the_zones_in_force_that_day() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let files = tempfile::tempdir().unwrap();
        let (alice, bob) = (UserScope::system("user-a"), UserScope::system("user-b"));

        // A run on 2026-03-01 (local), at 160 bpm for a minute.
        let samples = (0..60).map(|_| Sample { heart_rate: Some(160), ..Sample::default() }).collect();
        let mut activity =
            Activity::new(START_MS / 1000, vec![SessionSpec { sport: sport::RUNNING, samples, laps: vec![] }]);
        activity.utc_offset_s = Some(-5 * 3600);
        activity_files::save(pool, files.path(), &alice, "garmin:1", &activity.encode()).await.unwrap();

        // LTHR 150 until the run's day, 170 from the next one.
        zones_repo::put(pool, &alice, ZoneKind::HeartRateRunning, "2026-01-01", &hr_zones(150), 1).await.unwrap();
        zones_repo::put(pool, &alice, ZoneKind::HeartRateRunning, "2026-03-02", &hr_zones(170), 2).await.unwrap();

        let m = workout_metrics::for_activity(pool, &alice, "garmin:1", DistanceUnit::Km).await.unwrap().unwrap();
        let t = &m.time_in_zones[0];
        assert_eq!(t.kind, ZoneKind::HeartRateRunning, "{kind}");
        assert_eq!(t.method, Method::Lthr, "{kind}");
        // LTHR 150: zone 5 from 150 bpm. (With 170, 160 bpm would be zone 3.)
        assert_eq!(time_in(&m, ZoneKind::HeartRateRunning), [0, 0, 0, 0, 60], "{kind}");
        assert_eq!(t.zones[4].zone.low, Some(150), "{kind}");

        // Bob neither sees Alice's activity nor has zones of his own.
        let none = workout_metrics::for_activity(pool, &bob, "garmin:1", DistanceUnit::Km).await.unwrap();
        assert_eq!(none, None, "{kind}");
        test_db.close().await;
    }
}
