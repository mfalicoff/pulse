//! Strain 0–21, live during the day, and today's strain target ([scoring.md, Strain](../../../docs/pulse/scoring.md)).
//!
//! Strain = 21 × (1 − e^(−TSS_day / k)), k = 90 by default. TSS_day is the TSS of the day's activities so far
//! (`load::activity_stress`) plus a small TSS-equivalent for the steps taken outside them (10,000 steps ≈ 10). It
//! moves as activities and steps arrive: the caller scores whatever the day holds when it asks.
//!
//! The target comes from the morning's recovery: green 14–18, yellow 10–14, red 0–10, by the band the recovery score
//! falls in (so a capped score, an ill day for one, gets the lower target). Narrowing it by the plan's session for the
//! day comes with the plans (v2).
//!
//! Pure functions, no tables. Every constant is a setting with a default.

use serde::{Deserialize, Serialize};

use crate::health_samples::{StoredSample, Values};
use crate::readiness::Level;
use crate::recovery::{self, Recovery};

/// The constants of the score and the target, each a setting with a default (`docs/pulse/scoring.md`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The top of the scale, never reached.
    pub max: f64,
    /// The TSS that takes strain to 1 − 1/e of `max`: the larger, the more TSS a high strain needs.
    pub k: f64,
    /// Steps worth one TSS.
    pub steps_per_tss: f64,
    pub green_target: Target,
    pub yellow_target: Target,
    pub red_target: Target,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            max: 21.0,
            k: 90.0,
            steps_per_tss: 1_000.0,
            green_target: Target { low: 14.0, high: 18.0 },
            yellow_target: Target { low: 10.0, high: 14.0 },
            red_target: Target { low: 0.0, high: 10.0 },
        }
    }
}

/// A strain range for the day.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub low: f64,
    pub high: f64,
}

/// One activity's part in the day's strain.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ActivityPart {
    /// The merged activity's id (`activities::Activity::id`).
    pub id: String,
    pub tss: f64,
}

/// What a day's strain is computed from, so far.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Day {
    pub activities: Vec<ActivityPart>,
    /// Steps taken outside the activities (`steps_outside`), `None` when no source sent steps.
    pub steps: Option<f64>,
}

/// An input the score had no data for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Missing {
    /// No source sent the day's steps: the strain is the activities' alone.
    Steps,
}

/// A day's strain so far.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Strain {
    /// 0 to `max`, unrounded.
    pub strain: f64,
    /// The day's TSS: the activities' and the steps'.
    pub tss: f64,
    pub activities: Vec<ActivityPart>,
    /// The steps counted, outside the activities.
    pub steps: Option<f64>,
    /// The TSS-equivalent of `steps`.
    pub steps_tss: f64,
    /// The steps' share of `strain`: the day's strain less its strain without `steps_tss`. The curve flattens, so
    /// the same steps add less on a harder day.
    pub steps_strain: f64,
    pub missing: Vec<Missing>,
}

/// Strain on the 0–`max` scale for a day's TSS. Negative or unknown TSS counts as none.
pub fn from_tss(tss: f64, s: &Settings) -> f64 {
    let tss = if tss.is_finite() { tss.max(0.0) } else { 0.0 };
    if s.k <= 0.0 {
        return if tss > 0.0 { s.max } else { 0.0 };
    }
    s.max * (1.0 - (-tss / s.k).exp())
}

/// The TSS-equivalent of a number of steps.
pub fn steps_tss(steps: f64, s: &Settings) -> f64 {
    if !steps.is_finite() || steps <= 0.0 || s.steps_per_tss <= 0.0 {
        return 0.0;
    }
    steps / s.steps_per_tss
}

/// The day's strain so far.
pub fn strain(day: &Day, s: &Settings) -> Strain {
    let activity_tss: f64 = day.activities.iter().map(|a| a.tss).filter(|t| t.is_finite() && *t > 0.0).sum();
    let steps_tss = day.steps.map_or(0.0, |n| steps_tss(n, s));
    let tss = activity_tss + steps_tss;
    let strain = from_tss(tss, s);
    Strain {
        strain,
        tss,
        activities: day.activities.clone(),
        steps: day.steps,
        steps_tss,
        steps_strain: (strain - from_tss(activity_tss, s)).max(0.0),
        missing: if day.steps.is_none() { vec![Missing::Steps] } else { Vec::new() },
    }
}

/// The target for a recovery level.
pub fn target_for(level: Level, s: &Settings) -> Target {
    match level {
        Level::Green => s.green_target,
        Level::Yellow => s.yellow_target,
        Level::Red => s.red_target,
    }
}

/// Today's strain target from the morning's recovery: the band its score falls in. `None` while recovery has no
/// score (calibrating, or nothing to score).
pub fn target(recovery: &Recovery, s: &Settings) -> Option<Target> {
    let score = recovery.score?;
    let level = [Level::Green, Level::Yellow, Level::Red].into_iter().find(|l| {
        let (low, high) = recovery::band(*l);
        (low..=high).contains(&score)
    })?;
    Some(target_for(level, s))
}

/// A stretch of steps: Unix milliseconds, `end` after `start`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepCount {
    pub start: i64,
    pub end: i64,
    pub count: f64,
}

impl StepCount {
    /// A stored steps sample; `None` for any other kind. A sample without an end is an instant.
    pub fn from_sample(sample: &StoredSample) -> Option<StepCount> {
        let Values::Steps(steps) = &sample.values else { return None };
        Some(StepCount {
            start: sample.start_at,
            end: sample.end_at.unwrap_or(sample.start_at).max(sample.start_at),
            count: steps.count as f64,
        })
    }
}

/// The steps taken outside the activities (each `(start, end)` in Unix milliseconds), so a run's steps aren't
/// counted twice. A stretch that overlaps an activity keeps the share of its steps outside it, assuming an even pace;
/// an instant inside an activity counts for none. `None` when there are no stretches at all.
pub fn steps_outside(steps: &[StepCount], activities: &[(i64, i64)]) -> Option<f64> {
    if steps.is_empty() {
        return None;
    }
    let mut windows: Vec<(i64, i64)> = activities.iter().copied().filter(|(a, b)| b > a).collect();
    windows.sort_unstable();
    let mut merged: Vec<(i64, i64)> = Vec::new();
    for (a, b) in windows {
        match merged.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    let total = steps
        .iter()
        .map(|s| {
            let count = s.count.max(0.0);
            if s.end <= s.start {
                let inside = merged.iter().any(|(a, b)| (*a..*b).contains(&s.start));
                return if inside { 0.0 } else { count };
            }
            let covered: i64 = merged.iter().map(|(a, b)| (s.end.min(*b) - s.start.max(*a)).max(0)).sum();
            count * (1.0 - covered as f64 / (s.end - s.start) as f64)
        })
        .sum();
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_matches_the_spec() {
        let s = Settings::default();
        assert_eq!(from_tss(0.0, &s), 0.0);
        assert!((from_tss(50.0, &s) - 9.0).abs() < 0.3);
        assert!((from_tss(100.0, &s) - 14.0).abs() < 0.3);
        assert!((from_tss(150.0, &s) - 17.0).abs() < 0.3);
        assert!((from_tss(200.0, &s) - 19.0).abs() < 0.3);
        assert!(from_tss(10_000.0, &s) <= 21.0);
    }

    #[test]
    fn bad_tss_counts_as_none() {
        let s = Settings::default();
        assert_eq!(from_tss(-5.0, &s), 0.0);
        assert_eq!(from_tss(f64::NAN, &s), 0.0);
    }

    #[test]
    fn the_steps_share_is_the_strain_they_add() {
        let s = Settings::default();
        let part = |tss: f64| ActivityPart { id: "garmin:1".into(), tss };

        // Steps alone: the whole strain is theirs.
        let alone = strain(&Day { activities: vec![], steps: Some(6_000.0) }, &s);
        assert!((alone.steps_strain - alone.strain).abs() < 1e-9);
        assert!((alone.steps_strain - from_tss(6.0, &s)).abs() < 1e-9);

        // After a hard session the same steps add less, and the parts add up to the day.
        let hard = strain(&Day { activities: vec![part(120.0)], steps: Some(6_000.0) }, &s);
        assert!((hard.steps_strain - (from_tss(126.0, &s) - from_tss(120.0, &s))).abs() < 1e-9);
        assert!(hard.steps_strain < alone.steps_strain);
        assert!((from_tss(120.0, &s) + hard.steps_strain - hard.strain).abs() < 1e-9);

        // No steps, no share.
        let none = strain(&Day { activities: vec![part(50.0)], steps: None }, &s);
        assert_eq!(none.steps_strain, 0.0);
    }
}
