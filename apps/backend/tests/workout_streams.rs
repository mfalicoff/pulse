//! Workout streams and routes (`src/workout_streams.rs`) on invented recordings: downsampling to the phone's charts,
//! gaps, pauses, the recovery left out, the route simplified with each stretch's values and zones. Invented streams,
//! thresholds and routes only (an oval around an invented point).

use std::collections::BTreeMap;

use pulse_api::fit::{ParsedFit, Pause, Session, Streams};
use pulse_api::workout_metrics::Sport;
use pulse_api::workout_streams::{self, MAX_ROUTE_POINTS, MAX_STREAM_POINTS};
use pulse_api::zones::{Setup, Threshold, ThresholdName, ThresholdSource, ZoneKind};

const START_MS: i64 = 1_772_416_800_000;
/// The invented route's centre.
const CENTRE: (f64, f64) = (10.0, 20.0);

/// A run of `n` seconds, one record per second, with no streams yet.
fn run(n: i64) -> ParsedFit {
    ParsedFit {
        start_at: START_MS,
        utc_offset_s: Some(0),
        local_date: Some("2026-03-02".to_owned()),
        manufacturer: Some("garmin".to_owned()),
        sessions: vec![Session {
            sport: "running".to_owned(),
            start_at: START_MS,
            elapsed_s: Some(n as f64),
            timer_s: Some(n as f64),
            ..Session::default()
        }],
        laps: Vec::new(),
        streams: Streams { time_s: (0..n).collect(), ..Streams::default() },
        pauses: Vec::new(),
    }
}

fn channel(n: i64, value: impl Fn(i64) -> Option<f64>) -> Option<Vec<Option<f64>>> {
    Some((0..n).map(value).collect())
}

/// `fit` with a position each second on an oval of about 400 m around [`CENTRE`], once round every `lap_s`.
fn with_oval(mut fit: ParsedFit, lap_s: f64) -> ParsedFit {
    let n = fit.streams.time_s.len() as i64;
    let angle = |t: i64| t as f64 / lap_s * std::f64::consts::TAU;
    fit.streams.latitude_deg = channel(n, |t| Some(CENTRE.0 + 0.0009 * angle(t).sin()));
    fit.streams.longitude_deg = channel(n, |t| Some(CENTRE.1 + 0.0018 * angle(t).cos()));
    fit
}

fn setups() -> BTreeMap<ZoneKind, Setup> {
    let setup = |kind, name, value| {
        let mut s = Setup::new(kind);
        s.thresholds.set(name, Some(Threshold { value, source: ThresholdSource::Manual, measured_on: None }));
        (kind, s)
    };
    [
        setup(ZoneKind::HeartRateRunning, ThresholdName::LthrBpm, 170),
        setup(ZoneKind::RunPace, ThresholdName::ThresholdPaceSPerKm, 250),
    ]
    .into_iter()
    .collect()
}

#[test]
fn streams_are_downsampled_for_a_phone() {
    let n = 3600;
    let mut fit = run(n);
    fit.streams.heart_rate_bpm = channel(n, |t| Some(if t % 2 == 0 { 150.0 } else { 152.0 }));
    fit.streams.speed_mps = channel(n, |_| Some(4.0));
    fit.streams.distance_m = channel(n, |t| Some(t as f64 * 4.0));
    fit.streams.altitude_m = channel(n, |t| Some(100.0 + (t / 600) as f64));
    fit.streams.cadence = channel(n, |_| Some(88.0));

    let out = workout_streams::compute(&fit, &BTreeMap::new());
    let s = out.streams.expect("streams");
    assert_eq!((s.sport, s.duration_s, s.interval_s), (Sport::Run, 3600, 12));
    let hr = s.heart_rate_bpm.expect("heart rate");
    assert_eq!(hr.time_s.len(), MAX_STREAM_POINTS);
    assert_eq!(&hr.time_s[..3], [0, 12, 24]);
    assert!(hr.values.iter().all(|v| *v == 151.0), "the mean of each 12 s");
    assert!(s.pace_s_per_km.unwrap().values.iter().all(|v| *v == 250.0));
    assert!(s.speed_mps.unwrap().values.iter().all(|v| *v == 4.0));
    assert!(s.cadence.unwrap().values.iter().all(|v| *v == 88.0));
    let distance = s.distance_m.unwrap();
    assert_eq!((distance.values[0], distance.values[1]), (44.0, 92.0), "the furthest reached in each sample");
    assert_eq!(s.altitude_m.unwrap().values[50], 101.0);
    assert!(s.power_w.is_none(), "no power recorded");
    assert!(out.route.is_none(), "no positions");
}

#[test]
fn a_short_workout_keeps_every_second() {
    let mut fit = run(120);
    fit.streams.heart_rate_bpm = channel(120, |_| Some(140.0));
    let s = workout_streams::compute(&fit, &BTreeMap::new()).streams.unwrap();
    assert_eq!((s.duration_s, s.interval_s), (120, 1));
    assert_eq!(s.heart_rate_bpm.unwrap().time_s, (0..120).collect::<Vec<_>>());
}

#[test]
fn gaps_stops_pauses_and_the_recovery_are_left_out() {
    let n = 600;
    let mut fit = run(n);
    // The strap drops out from 100 to 199 s; the runner stops from 300 to 359 s; the timer pauses from 400 to 459 s.
    fit.streams.heart_rate_bpm = channel(n, |t| (!(100..200).contains(&t)).then_some(150.0));
    fit.streams.speed_mps = channel(n, |t| Some(if (300..360).contains(&t) { 0.0 } else { 3.0 }));
    fit.pauses = vec![Pause { start_s: 400, end_s: Some(460) }];
    // Records after the timer stopped for good: the recovery, not the workout.
    fit.sessions[0].timer_s = Some(540.0);
    fit.streams.time_s.extend(600..720);
    if let Some(hr) = fit.streams.heart_rate_bpm.as_mut() {
        hr.extend((600..720).map(|_| Some(120.0)));
    }
    fit.pauses.push(Pause { start_s: 600, end_s: None });

    let s = workout_streams::compute(&fit, &BTreeMap::new()).streams.unwrap();
    assert_eq!((s.duration_s, s.interval_s), (540, 2), "timer time: the pause and the recovery left out");
    let hr = s.heart_rate_bpm.unwrap();
    assert!(!hr.time_s.iter().any(|t| (100..200).contains(t)), "the dropout is a gap");
    assert!(hr.values.iter().all(|v| *v == 150.0), "no recovery values");
    let pace = s.pace_s_per_km.unwrap();
    assert!(!pace.time_s.iter().any(|t| (300..360).contains(t)), "no pace while stopped");
    assert_eq!(*pace.time_s.last().unwrap(), 538);
}

#[test]
fn the_route_is_simplified_and_coloured_by_stretch() {
    let n = 1200;
    let mut fit = with_oval(run(n), 300.0);
    // An easy first half (zone 2, slower than threshold pace), a hard second (zone 3, at threshold pace).
    fit.streams.heart_rate_bpm = channel(n, |t| Some(if t < 600 { 148.0 } else { 158.0 }));
    fit.streams.speed_mps = channel(n, |t| Some(if t < 600 { 3.0 } else { 4.0 }));
    fit.streams.distance_m = channel(n, |t| Some(t as f64 * 3.5));
    fit.streams.altitude_m = channel(n, |t| Some(50.0 + t as f64 / 100.0));

    let route = workout_streams::compute(&fit, &setups()).route.expect("a route");
    assert_eq!(route.heart_rate_zone_kind, Some(ZoneKind::HeartRateRunning));
    assert_eq!(route.pace_zone_kind, Some(ZoneKind::RunPace));
    let points = &route.points;
    assert!(points.len() > 40 && points.len() < 300, "{} points for 1200 positions", points.len());
    assert_eq!((points[0].time_s, points.last().unwrap().time_s), (0, 1199), "both ends kept");
    assert_eq!((points[0].latitude_deg, points[0].longitude_deg), (CENTRE.0, CENTRE.1 + 0.0018));
    assert!(points.windows(2).all(|w| w[1].time_s - w[0].time_s <= 30), "a point at least every 30 s");
    for p in points {
        let first_half = p.time_s < 600;
        assert_eq!(p.heart_rate_zone, Some(if first_half { 2 } else { 3 }), "at {} s", p.time_s);
        assert_eq!(p.pace_zone, Some(if first_half { 1 } else { 4 }), "at {} s: {:?}", p.time_s, p.pace_s_per_km);
        assert!(p.altitude_m.is_some() && p.distance_m.is_some());
    }
}

#[test]
fn a_long_route_fits_the_cap() {
    // Five hours of tight zig-zags: every position is a corner.
    let n = 5 * 3600;
    let mut fit = run(n);
    fit.streams.latitude_deg = channel(n, |t| Some(CENTRE.0 + t as f64 * 1e-5));
    fit.streams.longitude_deg = channel(n, |t| Some(CENTRE.1 + if t % 2 == 0 { 0.0 } else { 1e-4 }));
    let route = workout_streams::compute(&fit, &BTreeMap::new()).route.unwrap();
    assert!(route.points.len() <= MAX_ROUTE_POINTS && route.points.len() > 2, "{}", route.points.len());
    assert!(route.heart_rate_zone_kind.is_none() && route.pace_zone_kind.is_none(), "no zones set up");
    assert!(route.points.iter().all(|p| p.heart_rate_zone.is_none() && p.heart_rate_bpm.is_none()));
}

#[test]
fn a_recording_without_seconds_has_neither() {
    let out = workout_streams::compute(&run(0), &setups());
    assert!(out.streams.is_none() && out.route.is_none());
    // A single position is no route.
    let mut fit = run(60);
    fit.streams.latitude_deg = channel(60, |_| Some(CENTRE.0));
    fit.streams.longitude_deg = channel(60, |_| Some(CENTRE.1));
    let out = workout_streams::compute(&fit, &setups());
    assert!(out.streams.is_some() && out.route.is_none());
}
