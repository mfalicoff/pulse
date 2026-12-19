//! Recovery 0–100, each morning, built on the readiness verdict (`src/readiness.rs`). The rules are in
//! `docs/pulse/scoring.md`, "Recovery".
//!
//! Each input is a z-score against the user's own baseline over the same window readiness uses (the
//! `baseline_days` nights before the day, at least `min_nights` of them): HRV as ln(rMSSD), resting heart rate
//! (inverted), sleep against the night's need, and Garmin's stress (inverted). The z-scores are weighted (an input
//! without data or a baseline drops out and the rest are re-weighted), and the score is 100 × Φ(z / scale). The score
//! is then held inside the verdict's band, so the number and the colour never disagree: green 67–100, yellow 34–66,
//! red 0–33. A check-in that says ill caps it at 33, and an energy deficit over 25% at 66. The first 14 days of a
//! user's data are "calibrating": no score yet.
//!
//! A pure function: the caller gathers the health history, the check-in, the sleep need and the energy deficit.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::readiness::{self, HealthDay, Level, Readiness, Thresholds};

/// The constants of the score, each a setting with a default (`docs/pulse/scoring.md`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub hrv_weight: f64,
    pub resting_hr_weight: f64,
    pub sleep_weight: f64,
    pub stress_weight: f64,
    /// The weighted z-score is divided by this before Φ: a wider scale keeps more mornings near the middle.
    pub scale: f64,
    /// Each z-score is held within ± this, so one extreme night can't outweigh the rest.
    pub z_limit: f64,
    /// Days from the user's first night of data before there is a score.
    pub calibration_days: u32,
    /// The most an ill day can score.
    pub illness_cap: u8,
    /// An energy deficit over this fraction of the day's target caps the score at `deficit_cap`.
    pub deficit_limit: f64,
    pub deficit_cap: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hrv_weight: 0.5,
            resting_hr_weight: 0.2,
            sleep_weight: 0.2,
            stress_weight: 0.1,
            scale: 1.2,
            z_limit: 3.0,
            calibration_days: 14,
            illness_cap: 33,
            deficit_limit: 0.25,
            deficit_cap: 66,
        }
    }
}

/// What a morning's recovery is scored from, besides the health history.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Context {
    /// Tonight's sleep need in seconds (the sleep score's), or `None` to judge sleep against the usual night.
    pub sleep_need_seconds: Option<f64>,
    /// The morning's check-in says ill.
    pub ill: bool,
    /// Yesterday's energy deficit as a fraction of the target (0.3 is 30% under), `None` when unknown.
    pub energy_deficit: Option<f64>,
}

/// An input of the score.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    Hrv,
    RestingHr,
    Sleep,
    Stress,
}

/// Why an input didn't count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Missing {
    /// No source sent it for the night.
    NoData,
    /// Too few nights before the day for a baseline.
    BuildingBaseline,
}

/// One input's part in the score.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Component {
    pub input: Input,
    /// Positive is better than usual, held within ± `z_limit`.
    pub z: f64,
    /// The input's weight after re-weighting: the weights that count add up to 1.
    pub weight: f64,
}

/// A cap that lowered the score.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cap {
    Illness,
    EnergyDeficit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// There is a score.
    Scored,
    /// Within the first `calibration_days` of the user's data.
    Calibrating,
    /// Nothing to score: no verdict, or no input with a baseline.
    Unavailable,
}

/// One morning's recovery.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Recovery {
    pub status: Status,
    /// 0–100, when `status` is `Scored`.
    pub score: Option<u8>,
    /// The readiness verdict the score is held to, with its signals and reason.
    pub readiness: Readiness,
    pub components: Vec<Component>,
    /// The inputs that didn't count, and why.
    pub missing: Vec<(Input, Missing)>,
    /// The caps that lowered the score.
    pub caps: Vec<Cap>,
}

/// The score's band for each verdict.
pub fn band(level: Level) -> (u8, u8) {
    match level {
        Level::Green => (67, 100),
        Level::Yellow => (34, 66),
        Level::Red => (0, 33),
    }
}

/// Recovery for `day` from the health history (any order, any days).
pub fn recovery(day: NaiveDate, history: &[HealthDay], t: &Thresholds, s: &Settings, cx: &Context) -> Recovery {
    let nights = readiness::nights(history);
    let readiness = readiness::assess_nights(day, &nights, t);
    let tonight = nights.get(&day).copied().unwrap_or_default();

    let past = |field: fn(&readiness::Night) -> Option<f64>| readiness::past(day, &nights, t, field);
    let enough = |values: &[f64]| values.len() >= (t.min_nights as usize).max(2);

    let mut parts: Vec<(Input, f64, f64)> = Vec::new();
    let mut missing = Vec::new();
    let mut part = |input: Input, weight: f64, z: Result<f64, Missing>| match z {
        Ok(z) => parts.push((input, z, weight)),
        Err(why) => missing.push((input, why)),
    };

    // HRV: ln(rMSSD) against the ln of the window's nights. A zero can't be logged, so it isn't a value.
    let hrv_past: Vec<f64> = past(|n| n.hrv).into_iter().filter(|v| *v > 0.0).map(f64::ln).collect();
    part(
        Input::Hrv,
        s.hrv_weight,
        match tonight.hrv.filter(|v| *v > 0.0) {
            None => Err(Missing::NoData),
            Some(_) if !enough(&hrv_past) => Err(Missing::BuildingBaseline),
            Some(v) => Ok(z(v.ln(), readiness::fmean(&hrv_past), readiness::stdev(&hrv_past), s)),
        },
    );

    let rhr_past = past(|n| n.resting_hr);
    part(
        Input::RestingHr,
        s.resting_hr_weight,
        match tonight.resting_hr {
            None => Err(Missing::NoData),
            Some(_) if !enough(&rhr_past) => Err(Missing::BuildingBaseline),
            Some(v) => Ok(-z(v, readiness::fmean(&rhr_past), readiness::stdev(&rhr_past), s)),
        },
    );

    // Sleep against the night's need, or the usual night until there is one, in the window's standard deviations.
    let sleep_past = past(|n| n.sleep);
    part(
        Input::Sleep,
        s.sleep_weight,
        match tonight.sleep {
            None => Err(Missing::NoData),
            Some(_) if !enough(&sleep_past) => Err(Missing::BuildingBaseline),
            Some(v) => {
                let need = cx.sleep_need_seconds.unwrap_or_else(|| readiness::median(&sleep_past));
                Ok(z(v, need, readiness::stdev(&sleep_past), s))
            }
        },
    );

    let stress_past = past(|n| n.stress);
    part(
        Input::Stress,
        s.stress_weight,
        match tonight.stress {
            None => Err(Missing::NoData),
            Some(_) if !enough(&stress_past) => Err(Missing::BuildingBaseline),
            Some(v) => Ok(-z(v, readiness::fmean(&stress_past), readiness::stdev(&stress_past), s)),
        },
    );

    let total: f64 = parts.iter().map(|(_, _, w)| w).sum();
    let components: Vec<Component> = if total > 0.0 {
        parts.into_iter().map(|(input, z, weight)| Component { input, z, weight: weight / total }).collect()
    } else {
        Vec::new()
    };

    let mut out =
        Recovery { status: Status::Unavailable, score: None, readiness, components, missing, caps: Vec::new() };

    let first = nights.iter().find(|(_, n)| n.has_data()).map(|(d, _)| *d);
    let Some(first) = first.filter(|f| *f <= day) else {
        return out;
    };
    if (day - first).num_days() < i64::from(s.calibration_days) {
        out.status = Status::Calibrating;
        return out;
    }
    let Some(level) = out.readiness.level else {
        return out;
    };
    if out.components.is_empty() {
        return out;
    }

    let weighted: f64 = out.components.iter().map(|c| c.z * c.weight).sum();
    let (low, high) = band(level);
    let mut score = (100.0 * normal_cdf(weighted / s.scale)).round().clamp(f64::from(low), f64::from(high)) as u8;
    if cx.ill && score > s.illness_cap {
        score = s.illness_cap;
        out.caps.push(Cap::Illness);
    }
    if cx.energy_deficit.is_some_and(|d| d > s.deficit_limit) && score > s.deficit_cap {
        score = s.deficit_cap;
        out.caps.push(Cap::EnergyDeficit);
    }
    out.status = Status::Scored;
    out.score = Some(score);
    out
}

/// How far `value` is from `mean` in standard deviations, held within ± `z_limit`. With no spread at all, the value
/// is either the usual one (0) or as far off as the limit allows.
fn z(value: f64, mean: f64, sd: f64, s: &Settings) -> f64 {
    let raw = if sd > 0.0 {
        (value - mean) / sd
    } else if value == mean {
        0.0
    } else {
        (value - mean).signum() * s.z_limit
    };
    raw.clamp(-s.z_limit, s.z_limit)
}

/// Φ, the standard normal CDF.
pub fn normal_cdf(x: f64) -> f64 {
    0.5 * erfc(-x / std::f64::consts::SQRT_2)
}

/// The complementary error function, with a fractional error under 1.2e-7 (Numerical Recipes' Chebyshev fit), far
/// finer than a whole-number score needs.
fn erfc(x: f64) -> f64 {
    let z = x.abs();
    let t = 1.0 / (1.0 + 0.5 * z);
    let poly = -z * z - 1.265_512_23
        + t * (1.000_023_68
            + t * (0.374_091_96
                + t * (0.096_784_18
                    + t * (-0.186_288_06
                        + t * (0.278_868_07
                            + t * (-1.135_203_98 + t * (1.488_515_87 + t * (-0.822_152_23 + t * 0.170_872_77))))))));
    let r = t * poly.exp();
    if x >= 0.0 { r } else { 2.0 - r }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_cdf_is_close() {
        assert!((normal_cdf(0.0) - 0.5).abs() < 1e-7);
        assert!((normal_cdf(1.0) - 0.841_344_746).abs() < 1e-7);
        assert!((normal_cdf(-1.96) - 0.024_997_895).abs() < 1e-7);
    }

    #[test]
    fn z_is_held_within_the_limit() {
        let s = Settings::default();
        assert_eq!(z(10.0, 0.0, 1.0, &s), 3.0);
        assert_eq!(z(1.0, 1.0, 0.0, &s), 0.0);
        assert_eq!(z(0.0, 1.0, 0.0, &s), -3.0);
    }
}
