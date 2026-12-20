//! Garmin's heart rate zones, as the sync stores them in the user's zones ([`crate::zones::repo`],
//! `docs/pulse/scoring.md`, "Zones"). The user's own set-up always wins over the watch's:
//!
//! - **A kind the user never set up** gets a version from Garmin: the watch's LTHR, max and resting heart rate (source
//!   `garmin`, measured on the sync's date) and, when the watch sends all four zone floors, its boundaries with the
//!   `garmin` method (else the kind's default method). It starts on the first date the sync asked for, so the history
//!   the sync brought in is scored with it.
//! - **A kind set up to use Garmin's zones** follows the watch: new floors start a new version on the sync's date,
//!   keeping the kind's thresholds.
//! - **Any other kind** keeps its set-up. A new LTHR or max HR from the watch is suggested
//!   ([`repo::suggest`] with [`ThresholdSource::Garmin`]), which respects the Update from Garmin preference and
//!   suggests each value once.
//!
//! Running and cycling read the watch's zones for their sport, else its default ones; every other sport reads the
//! default ones. Garmin's swimming zones have no kind of their own and are left out. Nothing here logs a value.

use std::collections::BTreeMap;

use sqlx::AnyPool;

use super::{HeartRateZones, ZoneSport};
use crate::scope::UserScope;
use crate::zones::repo::{self, NewSuggestion, Suggested, ZonesError};
use crate::zones::{Method, Setup, Threshold, ThresholdName, ThresholdSource, Thresholds, ZoneKind};

/// The heart rate kinds the watch's zones fill.
const KINDS: [ZoneKind; 3] = [ZoneKind::HeartRateRunning, ZoneKind::HeartRateCycling, ZoneKind::HeartRateOther];

/// The thresholds a new value from the watch is suggested for. The resting heart rate moves day to day, so it only
/// fills a version from Garmin.
const SUGGESTED: [ThresholdName; 2] = [ThresholdName::LthrBpm, ThresholdName::MaxHrBpm];

/// What storing the watch's zones did, as counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ZonesReport {
    /// Versions saved: kinds set up from Garmin, and Garmin zones that followed the watch.
    pub versions: usize,
    /// Threshold suggestions stored.
    pub suggestions: usize,
}

/// The watch's zones `kind` reads: its sport's, else the default ones.
pub fn for_kind(zones: &BTreeMap<ZoneSport, HeartRateZones>, kind: ZoneKind) -> Option<&HeartRateZones> {
    let own = match kind {
        ZoneKind::HeartRateRunning => zones.get(&ZoneSport::Run),
        ZoneKind::HeartRateCycling => zones.get(&ZoneSport::Bike),
        _ => None,
    };
    own.or_else(|| zones.get(&ZoneSport::Default))
}

/// A heart rate from the watch as a threshold's value: whole beats, rounded half to even, within the threshold's range.
fn value(name: ThresholdName, bpm: Option<f64>) -> Option<i64> {
    let (lo, hi) = name.range();
    bpm.map(|v| v.round_ties_even() as i64).filter(|v| (lo..=hi).contains(v))
}

/// The watch's value of a heart rate threshold.
fn watch_value(watch: &HeartRateZones, name: ThresholdName) -> Option<i64> {
    let bpm = match name {
        ThresholdName::LthrBpm => watch.threshold_hr,
        ThresholdName::MaxHrBpm => watch.max_hr,
        ThresholdName::RestingHrBpm => watch.resting_hr,
        _ => None,
    };
    value(name, bpm)
}

/// A kind's set-up from the watch alone, measured on `on`; `None` when the watch gives nothing usable for it.
pub fn setup_from(kind: ZoneKind, watch: &HeartRateZones, on: &str) -> Option<Setup> {
    let mut thresholds = Thresholds::default();
    for name in kind.thresholds() {
        let threshold = watch_value(watch, *name).map(|value| Threshold {
            value,
            source: ThresholdSource::Garmin,
            measured_on: Some(on.to_owned()),
        });
        thresholds.set(*name, threshold);
    }
    if let (Some(max), Some(rest)) = (&thresholds.max_hr_bpm, &thresholds.resting_hr_bpm)
        && rest.value >= max.value
    {
        thresholds.resting_hr_bpm = None;
    }
    let bounds = watch.bounds();
    let method = if bounds.is_some() { Method::Garmin } else { kind.default_method() };
    let setup = Setup { method, thresholds, bounds };
    let empty = setup.thresholds == Thresholds::default() && setup.bounds.is_none();
    (!empty && crate::zones::check(kind, &setup).is_ok()).then_some(setup)
}

/// Stores the watch's `zones` for `user` ([module docs](self)): a version from `from` for a kind never set up, the
/// watch's new floors from `today` for a kind on Garmin's zones, and new thresholds suggested, measured on `today`.
pub async fn store(
    pool: &AnyPool,
    user: &UserScope,
    zones: &BTreeMap<ZoneSport, HeartRateZones>,
    from: &str,
    today: &str,
    at: i64,
) -> Result<ZonesReport, ZonesError> {
    let mut report = ZonesReport::default();
    if zones.is_empty() {
        return Ok(report);
    }
    let latest = repo::in_effect(pool, user, None).await?;
    for kind in KINDS {
        let Some(watch) = for_kind(zones, kind) else { continue };
        let Some(current) = latest.get(&kind) else {
            if let Some(setup) = setup_from(kind, watch, today) {
                repo::put(pool, user, kind, from, &setup, at).await?;
                report.versions += 1;
            }
            continue;
        };
        if current.setup.method == Method::Garmin
            && let Some(bounds) = watch.bounds()
            && current.setup.bounds.as_ref() != Some(&bounds)
        {
            let setup = Setup { bounds: Some(bounds), ..current.setup.clone() };
            if crate::zones::check(kind, &setup).is_ok() {
                // A version can start on a later date than the UTC one (a user ahead of UTC): that one follows.
                let on = current.effective_from.as_str().max(today);
                repo::put(pool, user, kind, on, &setup, at).await?;
                report.versions += 1;
            }
        }
        for name in SUGGESTED {
            let Some(value) = watch_value(watch, name) else { continue };
            let new = NewSuggestion {
                kind,
                threshold: name,
                value,
                source: ThresholdSource::Garmin,
                detected_on: today.to_owned(),
                basis: BTreeMap::new(),
            };
            match repo::suggest(pool, user, &new, at).await? {
                Suggested::Stored(_) => report.suggestions += 1,
                Suggested::GarminOff => break,
                Suggested::Unchanged | Suggested::AlreadySuggested => {}
            }
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn watch(lthr: f64, max: f64, rest: f64, floors: [f64; 4]) -> HeartRateZones {
        HeartRateZones { threshold_hr: Some(lthr), max_hr: Some(max), resting_hr: Some(rest), floors: floors.map(Some) }
    }

    #[test]
    fn running_and_cycling_fall_back_to_the_default_zones() {
        let default = watch(160.0, 190.0, 50.0, [120.0, 140.0, 155.0, 170.0]);
        let run = watch(165.0, 192.0, 50.0, [125.0, 145.0, 158.0, 172.0]);
        let zones = BTreeMap::from([(ZoneSport::Default, default), (ZoneSport::Run, run)]);
        assert_eq!(for_kind(&zones, ZoneKind::HeartRateRunning), Some(&run));
        assert_eq!(for_kind(&zones, ZoneKind::HeartRateCycling), Some(&default));
        assert_eq!(for_kind(&zones, ZoneKind::HeartRateOther), Some(&default));
        let swim_only = BTreeMap::from([(ZoneSport::Swim, run)]);
        assert_eq!(for_kind(&swim_only, ZoneKind::HeartRateOther), None);
    }

    #[test]
    fn a_setup_from_the_watch_uses_its_floors_and_thresholds() {
        let setup = setup_from(
            ZoneKind::HeartRateRunning,
            &watch(165.4, 190.5, 48.0, [131.0, 148.0, 160.0, 172.0]),
            "2027-03-10",
        )
        .unwrap();
        assert_eq!(setup.method, Method::Garmin);
        assert_eq!(setup.bounds, Some(vec![131, 148, 160, 172]));
        let garmin =
            |value| Some(Threshold { value, source: ThresholdSource::Garmin, measured_on: Some("2027-03-10".into()) });
        assert_eq!(setup.thresholds.lthr_bpm, garmin(165));
        // Half to even.
        assert_eq!(setup.thresholds.max_hr_bpm, garmin(190));
        assert_eq!(setup.thresholds.resting_hr_bpm, garmin(48));
    }

    #[test]
    fn without_all_four_floors_the_kind_keeps_its_default_method() {
        let mut w = watch(165.0, 190.0, 48.0, [131.0, 148.0, 160.0, 172.0]);
        w.floors[1] = None;
        let setup = setup_from(ZoneKind::HeartRateOther, &w, "2027-03-10").unwrap();
        assert_eq!((setup.method, setup.bounds), (Method::Lthr, None));
        // Floors out of order aren't boundaries either.
        w.floors = [Some(150.0), Some(140.0), Some(160.0), Some(170.0)];
        assert_eq!(setup_from(ZoneKind::HeartRateOther, &w, "2027-03-10").unwrap().bounds, None);
    }

    #[test]
    fn values_out_of_range_are_left_out_and_nothing_usable_is_no_setup() {
        let w = HeartRateZones {
            threshold_hr: Some(300.0),
            max_hr: Some(180.0),
            resting_hr: Some(185.0),
            floors: [None; 4],
        };
        let setup = setup_from(ZoneKind::HeartRateCycling, &w, "2027-03-10").unwrap();
        assert_eq!(setup.thresholds.lthr_bpm, None, "out of range");
        assert_eq!(setup.thresholds.resting_hr_bpm, None, "not below max");
        assert_eq!(setup.thresholds.max_hr_bpm.map(|t| t.value), Some(180));
        let nothing = HeartRateZones { threshold_hr: Some(10.0), ..HeartRateZones::default() };
        assert_eq!(setup_from(ZoneKind::HeartRateCycling, &nothing, "2027-03-10"), None);
    }
}
