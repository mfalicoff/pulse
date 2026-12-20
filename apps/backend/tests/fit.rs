//! FIT parsing (`src/fit.rs`) on synthetic FIT files written by `tests/common/fit_writer.rs`: invented activities,
//! never a recording of a real one.

mod common;

use common::fit_writer::{Activity, F, FitWriter, Sample, SessionSpec, fit_time, mesg, sport};
use pulse_api::fit::{self, FitError, Pause};

/// 2026-03-02T02:00:00Z: still 1 March at UTC-5.
const START: i64 = 1_772_416_800;

fn close(actual: Option<f64>, expected: f64, tolerance: f64) -> bool {
    actual.is_some_and(|a| (a - expected).abs() <= tolerance)
}

/// An invented run: `seconds` samples at a steady 3.5 m/s with heart rate, power, GPS, cadence and running dynamics.
fn run_samples(seconds: usize) -> Vec<Sample> {
    (0..seconds)
        .map(|i| {
            let i_f = i as f64;
            Sample {
                heart_rate: Some(120 + u8::try_from(i % 30).unwrap()),
                power: Some(250 + u16::try_from(i % 10).unwrap()),
                speed: Some(3.5),
                distance: Some(3.5 * i_f),
                cadence: Some(85),
                fractional_cadence: Some(0.5),
                altitude: Some(100.0 + i_f * 0.2),
                position: Some((10.0 + i_f * 0.0001, 20.0 - i_f * 0.0001)),
                temperature: Some(18),
                vertical_oscillation: Some(85.5),
                stance_time: Some(245.0),
                stance_time_balance: Some(50.3),
                step_length: Some(1230.0),
                vertical_ratio: Some(7.1),
                performance_condition: None,
                heart_rate_dropout: false,
            }
        })
        .collect()
}

/// An invented ride: power, heart rate and cadence only, no GPS.
fn ride_samples(seconds: usize) -> Vec<Sample> {
    (0..seconds)
        .map(|i| Sample {
            heart_rate: Some(130),
            power: Some(200 + u16::try_from(i % 50).unwrap()),
            cadence: Some(90),
            ..Sample::default()
        })
        .collect()
}

#[test]
fn a_run_gives_its_session_laps_and_streams() {
    let mut activity =
        Activity::new(START, vec![SessionSpec { sport: sport::RUNNING, samples: run_samples(120), laps: vec![60] }]);
    activity.utc_offset_s = Some(-5 * 3600);
    let parsed = fit::parse(&activity.encode()).unwrap();

    assert_eq!(parsed.start_at, START * 1000);
    assert_eq!(parsed.utc_offset_s, Some(-5 * 3600));
    assert_eq!(parsed.local_date.as_deref(), Some("2026-03-01"));
    assert_eq!(parsed.manufacturer.as_deref(), Some("garmin"));

    assert_eq!(parsed.sessions.len(), 1);
    let session = &parsed.sessions[0];
    assert_eq!(session.sport, "running");
    assert_eq!(session.start_at, START * 1000);
    assert_eq!(session.elapsed_s, Some(120.0));
    assert_eq!(session.timer_s, Some(120.0));
    assert!(close(session.distance_m, 3.5 * 119.0, 0.01), "{:?}", session.distance_m);
    assert!(session.avg_hr_bpm.is_some() && session.max_hr_bpm == Some(149.0), "{session:?}");
    assert!(close(session.avg_power_w, 254.5, 0.5), "{:?}", session.avg_power_w);
    // 85 strides a minute per leg: 170 steps a minute.
    assert_eq!(session.avg_cadence, Some(170.0));
    assert_eq!(session.training_effect_aerobic, Some(3.1));
    assert_eq!(session.training_effect_anaerobic, Some(1.2));
    assert_eq!(session.num_laps, Some(2));
    assert!(close(session.running_dynamics.vertical_oscillation_mm, 85.5, 0.1), "{:?}", session.running_dynamics);

    assert_eq!(parsed.laps.len(), 2);
    assert_eq!(parsed.laps[0].start_at, START * 1000);
    assert_eq!(parsed.laps[1].start_at, (START + 60) * 1000);
    assert_eq!(parsed.laps[0].timer_s, Some(60.0));
    assert_eq!(parsed.laps[0].sport.as_deref(), Some("running"));
    assert_eq!(parsed.laps[0].trigger.as_deref(), Some("manual"));
    assert_eq!(parsed.laps[0].intensity.as_deref(), Some("active"));
    assert_eq!(parsed.laps[1].avg_cadence, Some(170.0));
    assert!(parsed.laps[1].avg_hr_bpm.is_some());

    let streams = &parsed.streams;
    assert_eq!(streams.time_s, (0..120).collect::<Vec<i64>>());
    let at = |column: &Option<Vec<Option<f64>>>, i: usize| column.as_ref().unwrap()[i];
    assert_eq!(at(&streams.heart_rate_bpm, 5), Some(125.0));
    assert_eq!(at(&streams.power_w, 3), Some(253.0));
    assert!(close(at(&streams.speed_mps, 10), 3.5, 1e-9));
    assert!(close(at(&streams.pace_s_per_km, 10), 1000.0 / 3.5, 1e-6));
    assert!(close(at(&streams.distance_m, 10), 35.0, 1e-9));
    assert_eq!(at(&streams.cadence, 0), Some(171.0));
    assert!(close(at(&streams.altitude_m, 10), 102.0, 0.2));
    assert!(close(at(&streams.latitude_deg, 10), 10.001, 1e-6));
    assert!(close(at(&streams.longitude_deg, 10), 19.999, 1e-6));
    assert_eq!(at(&streams.temperature_c, 0), Some(18.0));
    assert!(close(at(&streams.vertical_oscillation_mm, 0), 85.5, 1e-9));
    assert!(close(at(&streams.stance_time_ms, 0), 245.0, 1e-9));
    assert!(close(at(&streams.stance_time_balance_pct, 0), 50.3, 1e-9));
    assert!(close(at(&streams.step_length_mm, 0), 1230.0, 1e-9));
    assert!(close(at(&streams.vertical_ratio_pct, 0), 7.1, 1e-9));
    assert_eq!(streams.respiration_rate_brpm, None);
    for column in [&streams.heart_rate_bpm, &streams.power_w, &streams.speed_mps, &streams.cadence] {
        assert_eq!(column.as_ref().unwrap().len(), 120);
    }
}

#[test]
fn a_ride_without_gps_leaves_those_channels_out() {
    let activity =
        Activity::new(START, vec![SessionSpec { sport: sport::CYCLING, samples: ride_samples(90), laps: vec![] }]);
    let parsed = fit::parse(&activity.encode()).unwrap();

    assert_eq!(parsed.sessions[0].sport, "cycling");
    // On a bike, cadence stays in revolutions per minute.
    assert_eq!(parsed.sessions[0].avg_cadence, Some(90.0));
    assert_eq!(parsed.streams.cadence.as_ref().unwrap()[0], Some(90.0));
    assert!(parsed.streams.power_w.is_some());
    assert_eq!(parsed.streams.latitude_deg, None);
    assert_eq!(parsed.streams.longitude_deg, None);
    assert_eq!(parsed.streams.speed_mps, None);
    assert_eq!(parsed.streams.pace_s_per_km, None);
    assert_eq!(parsed.streams.vertical_oscillation_mm, None);
    // No local time in the file: no offset and no local date, rather than a guess.
    assert_eq!(parsed.utc_offset_s, None);
    assert_eq!(parsed.local_date, None);

    // Absent channels are left out of the stored JSON.
    let json = serde_json::to_value(&parsed.streams).unwrap();
    assert!(json.get("latitude_deg").is_none());
    assert!(json.get("power_w").is_some());
}

#[test]
fn a_multisport_file_gives_one_session_per_sport_and_cadence_follows_each() {
    let activity = Activity::new(
        START,
        vec![
            SessionSpec { sport: sport::CYCLING, samples: ride_samples(60), laps: vec![] },
            SessionSpec { sport: sport::TRANSITION, samples: ride_samples(10), laps: vec![] },
            SessionSpec { sport: sport::RUNNING, samples: run_samples(60), laps: vec![] },
        ],
    );
    let parsed = fit::parse(&activity.encode()).unwrap();

    let sports: Vec<&str> = parsed.sessions.iter().map(|s| s.sport.as_str()).collect();
    assert_eq!(sports, ["cycling", "transition", "running"]);
    assert_eq!(parsed.sessions[2].start_at, (START + 70) * 1000);
    assert_eq!(parsed.laps.len(), 3);
    assert_eq!(parsed.streams.time_s.len(), 130);
    let cadence = parsed.streams.cadence.as_ref().unwrap();
    assert_eq!(cadence[0], Some(90.0), "bike: rpm");
    assert_eq!(cadence[75], Some(171.0), "run: steps per minute");
}

#[test]
fn a_sensor_dropout_is_a_gap_in_the_stream() {
    let mut samples = run_samples(10);
    samples[4].heart_rate_dropout = true;
    samples[5].heart_rate = None;
    let activity = Activity::new(START, vec![SessionSpec { sport: sport::RUNNING, samples, laps: vec![] }]);
    let parsed = fit::parse(&activity.encode()).unwrap();

    let hr = parsed.streams.heart_rate_bpm.unwrap();
    assert_eq!(hr.len(), 10);
    assert_eq!(hr[3], Some(123.0));
    assert_eq!(hr[4], None);
    assert_eq!(hr[5], None);
    assert_eq!(hr[6], Some(126.0));
}

#[test]
fn garmins_performance_condition_is_read_from_the_records() {
    let mut samples = run_samples(20);
    for (i, s) in samples.iter_mut().enumerate().skip(10) {
        s.performance_condition = Some(if i < 15 { 2 } else { -1 });
    }
    // The invalid signed byte is no reading.
    samples[19].performance_condition = Some(i8::MAX);
    let activity = Activity::new(START, vec![SessionSpec { sport: sport::RUNNING, samples, laps: vec![] }]);
    let parsed = fit::parse(&activity.encode()).unwrap();

    let pc = parsed.streams.performance_condition.unwrap();
    assert_eq!(pc[9], None, "nothing before the watch gives one");
    assert_eq!((pc[10], pc[14], pc[15]), (Some(2.0), Some(2.0), Some(-1.0)));
    assert_eq!(pc[19], None);

    let without =
        Activity::new(START, vec![SessionSpec { sport: sport::RUNNING, samples: run_samples(5), laps: vec![] }]);
    assert_eq!(fit::parse(&without.encode()).unwrap().streams.performance_condition, None);
}

#[test]
fn timer_pauses_are_kept() {
    let mut activity =
        Activity::new(START, vec![SessionSpec { sport: sport::RUNNING, samples: run_samples(100), laps: vec![] }]);
    activity.pauses = vec![(30, 45), (70, 80)];
    let parsed = fit::parse(&activity.encode()).unwrap();

    assert_eq!(
        parsed.pauses,
        vec![Pause { start_s: 30, end_s: Some(45) }, Pause { start_s: 70, end_s: Some(80) }],
        "the stop when the activity is saved is not a pause"
    );
}

#[test]
fn the_parsed_form_survives_a_json_round_trip() {
    let mut activity =
        Activity::new(START, vec![SessionSpec { sport: sport::RUNNING, samples: run_samples(30), laps: vec![10] }]);
    activity.utc_offset_s = Some(3600);
    let parsed = fit::parse(&activity.encode()).unwrap();
    let json = serde_json::to_string(&parsed).unwrap();
    assert_eq!(serde_json::from_str::<fit::ParsedFit>(&json).unwrap(), parsed);
}

#[test]
fn a_file_that_is_not_fit_is_refused() {
    assert_eq!(fit::parse(b""), Err(FitError::Invalid));
    assert_eq!(fit::parse(b"definitely not a FIT file"), Err(FitError::Invalid));

    let mut bytes =
        Activity::new(START, vec![SessionSpec { sport: sport::RUNNING, samples: run_samples(10), laps: vec![] }])
            .encode();
    let last = bytes.len() - 3;
    bytes[last] ^= 0xFF;
    assert_eq!(fit::parse(&bytes), Err(FitError::Invalid), "a corrupted file fails its CRC");

    let truncated = &bytes[..bytes.len() / 2];
    assert_eq!(fit::parse(truncated), Err(FitError::Invalid));
}

#[test]
fn a_fit_file_that_is_not_an_activity_is_refused() {
    // A course file (type 6).
    let mut activity =
        Activity::new(START, vec![SessionSpec { sport: sport::RUNNING, samples: run_samples(10), laps: vec![] }]);
    activity.file_type = 6;
    assert_eq!(fit::parse(&activity.encode()), Err(FitError::NotActivity));

    // No file_id at all.
    let mut w = FitWriter::new();
    w.message(mesg::RECORD, &[(253, fit_time(START)), (3, F::U8(120))]);
    assert_eq!(fit::parse(&w.finish()), Err(FitError::NotActivity));
}

#[test]
fn an_activity_with_nothing_recorded_is_refused() {
    let mut w = FitWriter::new();
    w.message(mesg::FILE_ID, &[(0, F::Enum(4)), (4, fit_time(START))]);
    assert_eq!(fit::parse(&w.finish()), Err(FitError::Empty));
}

#[test]
fn records_without_a_session_still_give_streams() {
    // A watch that crashed before writing the summary messages.
    let mut w = FitWriter::new();
    w.message(mesg::FILE_ID, &[(0, F::Enum(4)), (4, fit_time(START))]);
    for i in 0..5 {
        w.message(mesg::RECORD, &[(253, fit_time(START + 10 + i)), (3, F::U8(110))]);
    }
    let parsed = fit::parse(&w.finish()).unwrap();
    assert!(parsed.sessions.is_empty());
    assert_eq!(parsed.start_at, (START + 10) * 1000);
    assert_eq!(parsed.streams.time_s, vec![0, 1, 2, 3, 4]);
    assert_eq!(parsed.streams.heart_rate_bpm.unwrap(), vec![Some(110.0); 5]);
}
