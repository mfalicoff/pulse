//! What a workout did to the user ([scoring.md, What a workout did](../../../docs/pulse/scoring.md#what-a-workout-did)):
//! its TRIMP, Garmin's performance condition, the readiness each muscle lost, and the fuel estimates (carbohydrate
//! and fat used, glycogen left, fluid lost).
//!
//! Pure functions, no tables: [`crate::workouts`] reads the inputs. Every constant is in [`Settings`], with defaults.

use serde::{Deserialize, Serialize};

use crate::exercises::Muscle;
use crate::fit::ParsedFit;
use crate::muscle_readiness::{Band, MuscleReadiness};
use crate::user_settings::SexForCalculations;
use crate::workout_metrics::{positive, timeline};

/// The constants of the estimates, each a setting with a default (`docs/pulse/scoring.md`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Banister's TRIMP weighting, (a, b) in a × e^(b × HRr) per minute at heart rate reserve share HRr: Banister's
    /// values for men, and Morton, Fitz-Clarke and Banister's (1990) for women. A user whose sex for calculations is
    /// not set gets the average of the two ([`Settings::trimp_weighting`]).
    pub trimp_male: (f64, f64),
    pub trimp_female: (f64, f64),
    /// The share of energy from carbohydrate at each intensity, as a share of VO2max (heart rate reserve, or IF ×
    /// [`Settings::threshold_vo2max`]): points joined by straight lines, held flat beyond the ends.
    pub carbohydrate_share: Vec<(f64, f64)>,
    /// The share of VO2max at threshold (IF 1.0), to read an intensity from IF when there is no heart rate reserve.
    pub threshold_vo2max: f64,
    /// kcal per gram oxidised.
    pub carbohydrate_kcal_per_g: f64,
    pub fat_kcal_per_g: f64,
    /// Muscle and liver glycogen when full, grams per kg of body weight.
    pub glycogen_g_per_kg: f64,
    /// The share of the energy used that leaves the body as heat.
    pub heat_share: f64,
    /// kJ to evaporate a gram (millilitre) of sweat.
    pub latent_heat_kj_per_g: f64,
    /// The share of heat lost by sweating, at the coolest and warmest air temperatures (°C): linear between, held flat
    /// beyond.
    pub evaporative_share: [(f64, f64); 2],
    /// The air temperature assumed when the recording has none, °C.
    pub default_temperature_c: f64,
    /// A muscle that lost less readiness than this, in points, isn't listed.
    pub min_drop: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            trimp_male: (0.64, 1.92),
            trimp_female: (0.86, 1.67),
            carbohydrate_share: vec![(0.25, 0.10), (0.65, 0.50), (0.85, 0.72), (1.0, 0.90)],
            threshold_vo2max: 0.85,
            carbohydrate_kcal_per_g: 4.0,
            fat_kcal_per_g: 9.0,
            glycogen_g_per_kg: 8.0,
            heat_share: 0.8,
            latent_heat_kj_per_g: 2.43,
            evaporative_share: [(10.0, 0.5), (35.0, 1.0)],
            default_temperature_c: 20.0,
            min_drop: 0.5,
        }
    }
}

impl Settings {
    /// TRIMP's (a, b) for the user's sex for calculations: the men's or the women's, else the average of the two.
    pub fn trimp_weighting(&self, sex: SexForCalculations) -> (f64, f64) {
        let (m, f) = (self.trimp_male, self.trimp_female);
        match sex {
            SexForCalculations::Male => m,
            SexForCalculations::Female => f,
            SexForCalculations::NotSet => ((m.0 + f.0) / 2.0, (m.1 + f.1) / 2.0),
        }
    }
}

/// Why TRIMP couldn't be computed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TrimpMissing {
    /// No FIT file, or no heart rate in it.
    HeartRate,
    /// No resting heart rate in the sport's heart rate zones.
    RestingHrBpm,
    /// No max heart rate in the sport's heart rate zones.
    MaxHrBpm,
}

/// Banister's TRIMP and what it lacked.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Trimp {
    pub value: Option<f64>,
    pub missing: Vec<TrimpMissing>,
}

/// Banister's TRIMP over the seconds of training: Σ minutes × HRr × a × e^(b × HRr), HRr = (HR − resting) / (max −
/// resting) held within 0–1, (a, b) from [`Settings::trimp_weighting`] for `sex`. Seconds without heart rate add
/// nothing.
pub fn trimp(
    fit: Option<&ParsedFit>,
    resting_hr: Option<f64>,
    max_hr: Option<f64>,
    sex: SexForCalculations,
    s: &Settings,
) -> Trimp {
    let seconds = fit.map(|f| timeline(f).seconds).unwrap_or_default();
    let mut missing = Vec::new();
    if !seconds.iter().any(|x| positive(x.hr).is_some()) {
        missing.push(TrimpMissing::HeartRate);
    }
    let resting = positive(resting_hr);
    let max = positive(max_hr);
    if resting.is_none() {
        missing.push(TrimpMissing::RestingHrBpm);
    }
    if max.is_none() {
        missing.push(TrimpMissing::MaxHrBpm);
    }
    let (Some(rest), Some(max)) = (resting, max) else { return Trimp { value: None, missing } };
    if !missing.is_empty() || max <= rest {
        return Trimp { value: None, missing };
    }
    let (a, b) = s.trimp_weighting(sex);
    let value = seconds
        .iter()
        .filter_map(|x| positive(x.hr))
        .map(|hr| {
            let r = ((hr - rest) / (max - rest)).clamp(0.0, 1.0);
            r * a * (b * r).exp() / 60.0
        })
        .sum();
    Trimp { value: Some(value), missing }
}

/// One reading of Garmin's performance condition.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub value: f64,
    /// Seconds from the start of the recording.
    pub at_s: i64,
}

/// Garmin's performance condition: the first reading (from a few minutes in) and the last.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PerformanceCondition {
    pub first: Reading,
    pub last: Reading,
}

/// The first and last performance condition the watch recorded; `None` when it recorded none.
pub fn performance_condition(fit: &ParsedFit) -> Option<PerformanceCondition> {
    let values = fit.streams.performance_condition.as_ref()?;
    let mut readings = fit
        .streams
        .time_s
        .iter()
        .zip(values)
        .filter_map(|(t, v)| v.filter(|v| v.is_finite()).map(|value| Reading { value, at_s: *t }));
    let first = readings.next()?;
    let last = readings.next_back().unwrap_or(first);
    Some(PerformanceCondition { first, last })
}

/// The readiness one muscle lost to the workout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MuscleHit {
    pub muscle: Muscle,
    /// 0–100, unrounded: just before the workout started, and at its end.
    pub before: f64,
    pub after: f64,
    pub band_after: Band,
}

impl MuscleHit {
    pub fn drop(&self) -> f64 {
        self.before - self.after
    }
}

/// The muscles whose readiness the workout lowered, by at least [`Settings::min_drop`], the largest drop first (ties
/// in [`Muscle::ALL`]'s order): readiness at its start against readiness at its end.
pub fn muscle_hits(before: &MuscleReadiness, after: &MuscleReadiness, s: &Settings) -> Vec<MuscleHit> {
    let mut hits: Vec<MuscleHit> = after
        .muscles
        .iter()
        .filter_map(|a| {
            let b = before.muscles.iter().find(|b| b.muscle == a.muscle)?;
            let hit = MuscleHit { muscle: a.muscle, before: b.readiness, after: a.readiness, band_after: a.band };
            (hit.drop() >= s.min_drop).then_some(hit)
        })
        .collect();
    hits.sort_by(|x, y| y.drop().total_cmp(&x.drop()));
    hits
}

/// What the fuel estimates need.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FuelInputs {
    /// The energy the workout used, kcal.
    pub energy_kcal: Option<f64>,
    /// Average heart rate as a share of the heart rate reserve.
    pub heart_rate_reserve: Option<f64>,
    /// IF, when there is no heart rate reserve.
    pub intensity_factor: Option<f64>,
    pub weight_kg: Option<f64>,
    /// The recording's mean temperature, °C.
    pub temperature_c: Option<f64>,
}

/// An input a fuel estimate had no data for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FuelMissing {
    /// No energy from any recording: no estimate at all.
    Energy,
    /// No heart rate reserve (heart rate, resting and max heart rate) and no IF: no carbohydrate and fat split, no
    /// glycogen.
    Intensity,
    /// No weight: no glycogen.
    Weight,
    /// No temperature in the recording: fluid is estimated at [`Settings::default_temperature_c`].
    Temperature,
}

/// The fuel estimates of one workout.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Fuel {
    /// The intensity read, as a share of VO2max.
    pub intensity: Option<f64>,
    pub carbohydrate_g: Option<f64>,
    pub fat_g: Option<f64>,
    /// Glycogen left, as a percentage of full stores, from full.
    pub glycogen_after_pct: Option<f64>,
    /// Sweat lost, litres.
    pub fluid_l: Option<f64>,
    /// The temperature the fluid estimate used, when the recording had one.
    pub temperature_c: Option<f64>,
    pub missing: Vec<FuelMissing>,
}

/// A value on a line through `points` (sorted by x), held flat beyond the ends.
fn on_line(points: &[(f64, f64)], x: f64) -> Option<f64> {
    let (first, last) = (points.first()?, points.last()?);
    if x <= first.0 {
        return Some(first.1);
    }
    if x >= last.0 {
        return Some(last.1);
    }
    points.windows(2).find(|w| x <= w[1].0).map(|w| {
        let (a, b) = (w[0], w[1]);
        if b.0 <= a.0 { b.1 } else { a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0) }
    })
}

/// The share of energy from carbohydrate at `intensity` (a share of VO2max).
pub fn carbohydrate_share(intensity: f64, s: &Settings) -> Option<f64> {
    on_line(&s.carbohydrate_share, intensity).map(|v| v.clamp(0.0, 1.0))
}

/// The fuel estimates: the energy split by the carbohydrate share at the workout's intensity, glycogen left from full
/// stores, and the sweat that carries off the share of its heat that evaporation does at the temperature.
pub fn fuel(i: &FuelInputs, s: &Settings) -> Fuel {
    let mut missing = Vec::new();
    let Some(energy) = positive(i.energy_kcal) else {
        return Fuel { missing: vec![FuelMissing::Energy], ..Fuel::default() };
    };
    let intensity = i
        .heart_rate_reserve
        .filter(|r| r.is_finite())
        .map(|r| r.clamp(0.0, 1.0))
        .or_else(|| positive(i.intensity_factor).map(|f| f * s.threshold_vo2max));
    let share = intensity.and_then(|x| carbohydrate_share(x, s));
    if share.is_none() {
        missing.push(FuelMissing::Intensity);
    }
    let carbohydrate_g = share.map(|c| energy * c / s.carbohydrate_kcal_per_g);
    let fat_g = share.map(|c| energy * (1.0 - c) / s.fat_kcal_per_g);

    let weight = positive(i.weight_kg);
    if weight.is_none() {
        missing.push(FuelMissing::Weight);
    }
    let glycogen_after_pct = match (carbohydrate_g, weight) {
        (Some(c), Some(w)) if s.glycogen_g_per_kg > 0.0 => {
            let full = w * s.glycogen_g_per_kg;
            Some(((full - c) / full * 100.0).clamp(0.0, 100.0))
        }
        _ => None,
    };

    let temperature_c = i.temperature_c.filter(|t| t.is_finite());
    if temperature_c.is_none() {
        missing.push(FuelMissing::Temperature);
    }
    let [(cool_t, cool), (warm_t, warm)] = s.evaporative_share;
    let evaporative = on_line(&[(cool_t, cool), (warm_t, warm)], temperature_c.unwrap_or(s.default_temperature_c))
        .unwrap_or(1.0)
        .clamp(0.0, 1.0);
    let heat_kj = energy * 4.184 * s.heat_share;
    let fluid_l = (s.latent_heat_kj_per_g > 0.0).then(|| heat_kj * evaporative / s.latent_heat_kj_per_g / 1000.0);

    Fuel { intensity, carbohydrate_g, fat_g, glycogen_after_pct, fluid_l, temperature_c, missing }
}

/// The recording's mean temperature over its seconds of training, °C.
pub fn mean_temperature(fit: &ParsedFit) -> Option<f64> {
    let temps = fit.streams.temperature_c.as_ref()?;
    let values: Vec<f64> = temps.iter().flatten().copied().filter(|t| t.is_finite()).collect();
    (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_is_held_flat_beyond_its_ends() {
        let pts = [(0.25, 0.1), (0.65, 0.5)];
        assert_eq!(on_line(&pts, 0.0), Some(0.1));
        assert_eq!(on_line(&pts, 1.0), Some(0.5));
        assert!((on_line(&pts, 0.45).unwrap() - 0.3).abs() < 1e-12);
        assert_eq!(on_line(&[], 0.5), None);
    }

    #[test]
    fn trimp_is_weighted_for_the_sex_and_the_average_when_not_set() {
        let s = Settings::default();
        assert_eq!(s.trimp_weighting(SexForCalculations::Male), (0.64, 1.92));
        assert_eq!(s.trimp_weighting(SexForCalculations::Female), (0.86, 1.67));
        let (a, b) = s.trimp_weighting(SexForCalculations::NotSet);
        assert!((a - 0.75).abs() < 1e-12 && (b - 1.795).abs() < 1e-12, "{a} {b}");
    }
}
