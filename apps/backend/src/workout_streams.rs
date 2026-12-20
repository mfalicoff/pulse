//! The streams and the route the workout detail screens draw: heart rate, power, speed and pace, cadence, elevation and
//! distance over the workout, downsampled for a phone screen, and the GPS route simplified, each point with the
//! values (and zones) of the stretch it ends, for colouring the route by heart-rate zone, pace zone or elevation.
//!
//! Both come from the recording's seconds of training ([`workout_metrics::timeline`]): time is timer time, pauses and
//! the recovery after the workout left out, so a chart's axis ends at the metrics' `duration_s`.
//!
//! The route is location data: nothing here is logged. [`compute`] is a pure function.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::fit::ParsedFit;
use crate::workout_metrics::{self, MOVING_SPEED, Second, Sport, positive, zone_of};
use crate::zones::{self, NumberedZone, Setup, ZoneKind};

/// At most this many samples per stream: about one per point of a phone's chart.
pub const MAX_STREAM_POINTS: usize = 300;
/// At most this many points on the route.
pub const MAX_ROUTE_POINTS: usize = 500;
/// The route keeps every point further than this, in metres, from the line through the points kept around it
/// (Douglas–Peucker), doubled until the route fits in [`MAX_ROUTE_POINTS`].
pub const ROUTE_TOLERANCE_M: f64 = 2.0;
/// The route keeps a point at least this often, in seconds of training, so its colours follow the effort on long
/// straight stretches; doubled with the tolerance.
pub const ROUTE_MAX_SEGMENT_S: i64 = 30;

/// Mean Earth radius, metres.
const EARTH_RADIUS_M: f64 = 6_371_008.8;

/// One stream's samples: `values[i]` at `time_s[i]`. A sample with no value is left out, so a gap longer than the
/// interval is a stretch the recording lacks (or, for pace, a stop).
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Stream {
    pub time_s: Vec<i64>,
    pub values: Vec<f64>,
}

/// The workout's streams, each sample the mean over `interval_s` seconds of training starting at its time (distance:
/// the furthest reached in it). A stream the recording lacks is `None`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Streams {
    pub sport: Sport,
    /// Seconds of training, as the metrics' `duration_s`.
    pub duration_s: i64,
    /// The seconds each sample covers.
    pub interval_s: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heart_rate_bpm: Option<Stream>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power_w: Option<Stream>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed_mps: Option<Stream>,
    /// From each sample's mean speed; left out where it is under [`MOVING_SPEED`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pace_s_per_km: Option<Stream>,
    /// In the recording's units, as the watch's average cadence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cadence: Option<Stream>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub altitude_m: Option<Stream>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_m: Option<Stream>,
}

/// One point of the route. Its values are the means over the stretch from the point before it to it (the first point:
/// its own second), and its zones are the zones those means fall in.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RoutePoint {
    /// Seconds of training.
    pub time_s: i64,
    pub latitude_deg: f64,
    pub longitude_deg: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub altitude_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heart_rate_bpm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pace_s_per_km: Option<f64>,
    /// The number of the heart-rate zone ([`Route::heart_rate_zone_kind`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heart_rate_zone: Option<u8>,
    /// The number of the pace zone ([`Route::pace_zone_kind`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pace_zone: Option<u8>,
}

/// The GPS route, simplified, in order.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Route {
    /// The zones `heart_rate_zone` counts in: the sport's heart-rate zones, when the user's set-up gives them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heart_rate_zone_kind: Option<ZoneKind>,
    /// The zones `pace_zone` counts in: run pace for a run, swim pace for a swim, when the set-up gives them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pace_zone_kind: Option<ZoneKind>,
    pub points: Vec<RoutePoint>,
}

/// A recording's streams and route. `streams` is `None` when it has no seconds of training, `route` when it has fewer
/// than two positions.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkoutStreams {
    pub streams: Option<Streams>,
    pub route: Option<Route>,
}

/// The streams and route of a recording, with `setups` the user's zones in force on its date.
pub fn compute(fit: &ParsedFit, setups: &BTreeMap<ZoneKind, Setup>) -> WorkoutStreams {
    let seconds = workout_metrics::timeline(fit).seconds;
    if seconds.is_empty() {
        return WorkoutStreams { streams: None, route: None };
    }
    let sport = workout_metrics::main_sport(fit);
    WorkoutStreams { streams: Some(streams(sport, &seconds)), route: route(sport, &seconds, setups) }
}

fn round_to(value: f64, step: f64) -> f64 {
    (value / step).round() * step
}

fn mean(values: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, n) = values.fold((0.0, 0usize), |(sum, n), v| (sum + v, n + 1));
    (n > 0).then(|| sum / n as f64)
}

fn heart_rate(s: &Second) -> Option<f64> {
    positive(s.hr)
}

/// `per` metres' pace, in seconds, at `speed` m/s; `None` when stopped.
fn pace(speed: Option<f64>, per: f64) -> Option<f64> {
    speed.filter(|v| *v >= MOVING_SPEED).map(|v| per / v)
}

fn streams(sport: Sport, seconds: &[Second]) -> Streams {
    let duration_s = seconds.len() as i64;
    let interval = seconds.len().div_ceil(MAX_STREAM_POINTS).max(1);
    let buckets: Vec<(i64, &[Second])> =
        seconds.chunks(interval).enumerate().map(|(i, chunk)| ((i * interval) as i64, chunk)).collect();
    // One stream from each bucket's value; `None` when no bucket has one.
    let stream = |value: &dyn Fn(&[Second]) -> Option<f64>, step: f64| {
        let mut out = Stream::default();
        for (t, chunk) in &buckets {
            if let Some(v) = value(chunk) {
                out.time_s.push(*t);
                out.values.push(round_to(v, step));
            }
        }
        (!out.values.is_empty()).then_some(out)
    };
    let speed = |c: &[Second]| mean(c.iter().filter_map(|s| s.speed));
    Streams {
        sport,
        duration_s,
        interval_s: interval as i64,
        heart_rate_bpm: stream(&|c| mean(c.iter().filter_map(heart_rate)), 0.1),
        power_w: stream(&|c| mean(c.iter().filter_map(|s| s.power)), 0.1),
        speed_mps: stream(&speed, 0.001),
        pace_s_per_km: stream(&|c| pace(speed(c), 1000.0), 0.1),
        cadence: stream(&|c| mean(c.iter().filter_map(|s| s.cadence)), 0.1),
        altitude_m: stream(&|c| mean(c.iter().filter_map(|s| s.altitude)), 0.1),
        distance_m: stream(&|c| c.iter().filter_map(|s| s.distance).reduce(f64::max), 0.1),
    }
}

/// The zones of `kind` from the user's set-up, when it gives them.
fn numbered(setups: &BTreeMap<ZoneKind, Setup>, kind: ZoneKind) -> Option<(ZoneKind, Vec<NumberedZone>)> {
    let zones = zones::compute(kind, setups.get(&kind)?).ok()?;
    Some((kind, zones))
}

fn zone_number(zones: &Option<(ZoneKind, Vec<NumberedZone>)>, value: Option<f64>) -> Option<u8> {
    let (kind, zones) = zones.as_ref()?;
    zone_of(zones, kind.unit(), value?).map(|i| zones[i].number)
}

fn route(sport: Sport, seconds: &[Second], setups: &BTreeMap<ZoneKind, Setup>) -> Option<Route> {
    // Each position once, with the second of training it was first recorded at.
    let mut positions: Vec<(usize, (f64, f64))> = Vec::new();
    for (i, s) in seconds.iter().enumerate() {
        if let Some(p) = s.position
            && positions.last().is_none_or(|(_, last)| *last != p)
        {
            positions.push((i, p));
        }
    }
    if positions.len() < 2 {
        return None;
    }

    let (lat0, lon0) = positions[0].1;
    let cos0 = lat0.to_radians().cos();
    let xy: Vec<(f64, f64)> = positions
        .iter()
        .map(|(_, (lat, lon))| {
            ((lon - lon0).to_radians() * cos0 * EARTH_RADIUS_M, (lat - lat0).to_radians() * EARTH_RADIUS_M)
        })
        .collect();
    let times: Vec<i64> = positions.iter().map(|(i, _)| *i as i64).collect();
    let (mut tolerance, mut max_segment) = (ROUTE_TOLERANCE_M, ROUTE_MAX_SEGMENT_S);
    let kept = loop {
        let kept = simplify(&xy, &times, tolerance, max_segment);
        if kept.len() <= MAX_ROUTE_POINTS {
            break kept;
        }
        tolerance *= 2.0;
        max_segment *= 2;
    };

    let hr_zones = numbered(setups, sport.heart_rate_kind());
    let (pace_zones, per) = match sport {
        Sport::Run => (numbered(setups, ZoneKind::RunPace), 1000.0),
        Sport::Swim => (numbered(setups, ZoneKind::SwimPace), 100.0),
        _ => (None, 1000.0),
    };
    // The furthest distance reached by each second.
    let mut furthest = Vec::with_capacity(seconds.len());
    let mut reached: Option<f64> = None;
    for s in seconds {
        if let Some(d) = s.distance {
            reached = Some(reached.map_or(d, |r| r.max(d)));
        }
        furthest.push(reached);
    }

    let mut points = Vec::with_capacity(kept.len());
    let mut from = positions[kept[0]].0;
    for &k in &kept {
        let (second, (lat, lon)) = positions[k];
        let stretch = &seconds[from..=second];
        let speed = mean(stretch.iter().filter_map(|s| s.speed));
        let heart_rate_bpm = mean(stretch.iter().filter_map(heart_rate));
        points.push(RoutePoint {
            time_s: second as i64,
            latitude_deg: round_to(lat, 1e-6),
            longitude_deg: round_to(lon, 1e-6),
            distance_m: furthest[second].map(|d| round_to(d, 0.1)),
            altitude_m: mean(stretch.iter().filter_map(|s| s.altitude)).map(|v| round_to(v, 0.1)),
            heart_rate_bpm: heart_rate_bpm.map(|v| round_to(v, 0.1)),
            pace_s_per_km: pace(speed, 1000.0).map(|v| round_to(v, 0.1)),
            heart_rate_zone: zone_number(&hr_zones, heart_rate_bpm),
            pace_zone: zone_number(&pace_zones, pace(speed, per)),
        });
        from = second + 1;
    }
    let has = |f: fn(&RoutePoint) -> Option<u8>| points.iter().any(|p| f(p).is_some());
    Some(Route {
        heart_rate_zone_kind: hr_zones.as_ref().filter(|_| has(|p| p.heart_rate_zone)).map(|(k, _)| *k),
        pace_zone_kind: pace_zones.as_ref().filter(|_| has(|p| p.pace_zone)).map(|(k, _)| *k),
        points,
    })
}

/// The distance from `p` to the segment `a`–`b`, in the plane.
fn distance_to_segment(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length2 = dx * dx + dy * dy;
    let t = if length2 > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / length2).clamp(0.0, 1.0) } else { 0.0 };
    let (x, y) = (a.0 + t * dx, a.1 + t * dy);
    ((p.0 - x).powi(2) + (p.1 - y).powi(2)).sqrt()
}

/// The indices of `xy` the route keeps: the ends, every point Douglas–Peucker keeps at `tolerance` metres, and a point
/// whenever `max_segment_s` seconds have passed since the last one kept.
fn simplify(xy: &[(f64, f64)], times: &[i64], tolerance: f64, max_segment_s: i64) -> Vec<usize> {
    let n = xy.len();
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    let mut stack = vec![(0, n - 1)];
    while let Some((a, b)) = stack.pop() {
        let mut far = (a, 0.0);
        for i in a + 1..b {
            let d = distance_to_segment(xy[i], xy[a], xy[b]);
            if d > far.1 {
                far = (i, d);
            }
        }
        if far.1 > tolerance {
            keep[far.0] = true;
            stack.push((a, far.0));
            stack.push((far.0, b));
        }
    }
    let mut last = 0;
    for i in 1..n {
        if keep[i] || times[i] - times[last] >= max_segment_s {
            keep[i] = true;
            last = i;
        }
    }
    (0..n).filter(|&i| keep[i]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_straight_line_keeps_its_ends() {
        let xy: Vec<(f64, f64)> = (0..100).map(|i| (f64::from(i), 0.0)).collect();
        let times: Vec<i64> = (0..100).collect();
        assert_eq!(simplify(&xy, &times, 2.0, 1000), vec![0, 99]);
        // A point at least every 30 s.
        assert_eq!(simplify(&xy, &times, 2.0, 30), vec![0, 30, 60, 90, 99]);
    }

    #[test]
    fn a_corner_is_kept() {
        let mut xy: Vec<(f64, f64)> = (0..50).map(|i| (f64::from(i), 0.0)).collect();
        xy.extend((1..50).map(|i| (49.0, f64::from(i))));
        let times: Vec<i64> = (0..xy.len() as i64).collect();
        assert_eq!(simplify(&xy, &times, 2.0, 1000), vec![0, 49, 98]);
    }

    #[test]
    fn distance_to_a_segment() {
        assert!((distance_to_segment((5.0, 3.0), (0.0, 0.0), (10.0, 0.0)) - 3.0).abs() < 1e-12);
        assert!((distance_to_segment((13.0, 4.0), (0.0, 0.0), (10.0, 0.0)) - 5.0).abs() < 1e-12);
        assert!((distance_to_segment((3.0, 4.0), (0.0, 0.0), (0.0, 0.0)) - 5.0).abs() < 1e-12);
    }
}
