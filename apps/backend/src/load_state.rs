//! The training-load state on Strain's training load card ([scoring.md, Fitness trend](../../../docs/pulse/scoring.md)):
//! Building, Maintaining, Detraining or Overreaching, from the weekly ramp (fitness on the date minus fitness 7 days
//! before, `load::ramp`) and the date's form.
//!
//! - **Overreaching:** form below −30, or fitness rising more than 8 a week.
//! - **Building:** fitness rising 2 to 8 a week.
//! - **Maintaining:** fitness changing by less than 2 a week either way.
//! - **Detraining:** fitness falling more than 2 a week.
//!
//! No state while fitness is 0 (nothing trained yet), and none from the ramp with under 8 days of history (form alone
//! can still say Overreaching). Pulse's own rule, not ported from tri-planner. Pure functions, no tables. Every
//! threshold is a setting with a default.

use serde::{Deserialize, Serialize};

use crate::load::{self, LoadDay};

/// The thresholds, each a setting with a default (`docs/pulse/scoring.md`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Form below this is Overreaching, whatever the ramp.
    pub overreaching_form: f64,
    /// A weekly ramp above this is Overreaching.
    pub overreaching_ramp: f64,
    /// A weekly ramp from this up to `overreaching_ramp` is Building.
    pub building_ramp: f64,
    /// A weekly ramp below this is Detraining; from it up to `building_ramp` (excluded), Maintaining.
    pub detraining_ramp: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self { overreaching_form: -30.0, overreaching_ramp: 8.0, building_ramp: 2.0, detraining_ramp: -2.0 }
    }
}

/// Where the training load is heading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Building,
    Maintaining,
    Detraining,
    Overreaching,
}

/// The state from a ramp and a form, or `None` without a ramp unless the form alone is Overreaching.
pub fn classify(ramp: Option<f64>, form: f64, s: &Settings) -> Option<State> {
    if form < s.overreaching_form {
        return Some(State::Overreaching);
    }
    let ramp = ramp?;
    Some(if ramp > s.overreaching_ramp {
        State::Overreaching
    } else if ramp >= s.building_ramp {
        State::Building
    } else if ramp >= s.detraining_ramp {
        State::Maintaining
    } else {
        State::Detraining
    })
}

/// The state on the last day of `series`: `None` with no days, or while fitness is 0 or below.
pub fn state(series: &[LoadDay], s: &Settings) -> Option<State> {
    let last = series.last()?;
    if last.fitness <= 0.0 {
        return None;
    }
    classify(load::ramp(series), last.form(), s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_thresholds() {
        let s = Settings::default();
        assert_eq!(classify(Some(0.0), -31.0, &s), Some(State::Overreaching));
        assert_eq!(classify(None, -30.5, &s), Some(State::Overreaching));
        assert_eq!(classify(Some(8.1), 0.0, &s), Some(State::Overreaching));
        assert_eq!(classify(Some(8.0), -30.0, &s), Some(State::Building));
        assert_eq!(classify(Some(2.0), 0.0, &s), Some(State::Building));
        assert_eq!(classify(Some(1.9), 0.0, &s), Some(State::Maintaining));
        assert_eq!(classify(Some(-2.0), 0.0, &s), Some(State::Maintaining));
        assert_eq!(classify(Some(-2.1), 0.0, &s), Some(State::Detraining));
        assert_eq!(classify(None, 0.0, &s), None);
    }

    #[test]
    fn thresholds_are_settings() {
        let s =
            Settings { overreaching_form: -20.0, overreaching_ramp: 5.0, building_ramp: 1.0, detraining_ramp: -1.0 };
        assert_eq!(classify(Some(0.0), -25.0, &s), Some(State::Overreaching));
        assert_eq!(classify(Some(6.0), 0.0, &s), Some(State::Overreaching));
        assert_eq!(classify(Some(1.5), 0.0, &s), Some(State::Building));
        assert_eq!(classify(Some(-1.5), 0.0, &s), Some(State::Detraining));
    }
}
