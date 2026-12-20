//! The thresholds Pulse works out from the user's own data (`docs/pulse/scoring.md`, "Zones", Derived thresholds),
//! proposed as suggestions the user accepts or dismisses, never applied on their own ([`super::repo::suggest`]):
//!
//! - **Max HR**, per heart rate kind: the highest believable heart rate seen in that sport's activities over the last
//!   [`HIGHEST_SEEN_DAYS`] days ([`Derived::HighestSeen`]). Running is runs, cycling is rides, every other sport is
//!   "other". It is suggested when the kind has no max HR or the highest seen is above it: an old peak falling out of
//!   the window doesn't lower it.
//! - **Resting HR**, for every heart rate kind: the average of the nightly resting heart rate over the last
//!   [`SLEEP_AVERAGE_DAYS`] nights ([`Derived::SleepAverage`]), with at least [`SLEEP_AVERAGE_MIN_NIGHTS`] of them. It
//!   is suggested when the kind has none, or it is [`RESTING_HR_STEP`] or more away from the one in use, so a
//!   day-to-day wobble suggests nothing.
//!
//! The `zone_derive` job runs it once a day for each user. Both carry [`ThresholdSource::Workout`] (a value Pulse
//! worked out) with `derived` saying how; accepting one keeps that on the threshold, so the app can say where it came
//! from. Nothing here logs a value.

use std::collections::BTreeMap;
use std::time::Duration;

use chrono::{DateTime, NaiveDate, TimeDelta};

use super::repo::{self, NewSuggestion, Suggested, ZonesError};
use super::{Derived, ThresholdName, ThresholdSource, ZoneKind};
use crate::activities::{self, ActivitiesError, Activity};
use crate::app::AppState;
use crate::garmin::store as garmin_store;
use crate::jobs::{Job, JobError, JobFuture, Outcome};
use crate::macrofactor::Zone;
use crate::scope::UserScope;
use sqlx::AnyPool;

/// The job's kind, as stored and shown on the status endpoints.
pub const KIND: &str = "zone_derive";
/// How often it runs for each user.
pub const EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// How far back max HR looks: 12 months.
pub const HIGHEST_SEEN_DAYS: i64 = 365;
/// How many activities with a heart rate a sport needs before its highest is suggested.
pub const HIGHEST_SEEN_MIN_ACTIVITIES: usize = 3;
/// How many nights resting HR averages.
pub const SLEEP_AVERAGE_DAYS: i64 = 7;
/// How many of those nights need a resting heart rate.
pub const SLEEP_AVERAGE_MIN_NIGHTS: usize = 3;
/// How far, in bpm, the average must move from the resting HR in use to be suggested.
pub const RESTING_HR_STEP: i64 = 3;

const HEART_RATE_KINDS: [ZoneKind; 3] =
    [ZoneKind::HeartRateRunning, ZoneKind::HeartRateCycling, ZoneKind::HeartRateOther];

/// A threshold worked out from the user's data, before it is compared with the one in use.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub value: i64,
    /// The local date it rests on: the activity of the highest heart rate, or the last night averaged.
    pub on: NaiveDate,
    /// How many activities or nights it read.
    pub count: usize,
}

/// The heart rate kind an activity of `sport` counts in, as the scores read it.
pub fn kind_of(sport: &str) -> ZoneKind {
    match sport {
        "run" => ZoneKind::HeartRateRunning,
        "bike" => ZoneKind::HeartRateCycling,
        _ => ZoneKind::HeartRateOther,
    }
}

/// Each heart rate kind's highest believable max HR in `seen` (`(kind, local date, max HR)`), when the kind has at
/// least [`HIGHEST_SEEN_MIN_ACTIVITIES`] of them. Values outside max HR's range are glitches and left out.
pub fn highest_seen(seen: &[(ZoneKind, NaiveDate, f64)]) -> BTreeMap<ZoneKind, Found> {
    let (lo, hi) = ThresholdName::MaxHrBpm.range();
    let mut by_kind: BTreeMap<ZoneKind, Vec<(NaiveDate, i64)>> = BTreeMap::new();
    for (kind, date, hr) in seen {
        if !hr.is_finite() {
            continue;
        }
        let bpm = hr.round() as i64;
        if (lo..=hi).contains(&bpm) {
            by_kind.entry(*kind).or_default().push((*date, bpm));
        }
    }
    by_kind
        .into_iter()
        .filter(|(_, v)| v.len() >= HIGHEST_SEEN_MIN_ACTIVITIES)
        .filter_map(|(kind, v)| {
            let count = v.len();
            // The highest, and the latest day it was seen on.
            let (on, value) = v.into_iter().max_by_key(|(d, bpm)| (*bpm, *d))?;
            Some((kind, Found { value, on, count }))
        })
        .collect()
}

/// The average resting heart rate of `nights` (`(local date, bpm)`) in the [`SLEEP_AVERAGE_DAYS`] days up to `today`,
/// rounded to a whole beat, when at least [`SLEEP_AVERAGE_MIN_NIGHTS`] of them have one in resting HR's range.
pub fn sleep_average(nights: &[(NaiveDate, i64)], today: NaiveDate) -> Option<Found> {
    let (lo, hi) = ThresholdName::RestingHrBpm.range();
    let first = today - TimeDelta::days(SLEEP_AVERAGE_DAYS - 1);
    let mut latest = BTreeMap::new();
    for (d, bpm) in nights {
        if *d >= first && *d <= today && (lo..=hi).contains(bpm) {
            latest.insert(*d, *bpm);
        }
    }
    if latest.len() < SLEEP_AVERAGE_MIN_NIGHTS {
        return None;
    }
    let on = *latest.keys().next_back()?;
    let mean = latest.values().sum::<i64>() as f64 / latest.len() as f64;
    Some(Found { value: mean.round() as i64, on, count: latest.len() })
}

/// Whether a derived `value` is worth suggesting over the one in use, `current`.
pub fn worth_suggesting(derived: Derived, current: Option<i64>, value: i64) -> bool {
    match (derived, current) {
        (_, None) => true,
        (Derived::HighestSeen, Some(c)) => value > c,
        (Derived::SleepAverage, Some(c)) => (value - c).abs() >= RESTING_HR_STEP,
    }
}

/// What a run proposed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// Whether the user had any activity with a heart rate or any night with a resting heart rate.
    pub had_data: bool,
    /// How many suggestions were stored.
    pub suggested: usize,
}

/// Why a run failed. No variant carries a value.
#[derive(Debug, thiserror::Error)]
pub enum DeriveError {
    #[error("the database refused the query or could not be reached")]
    Database,
    #[error("stored data could not be read")]
    Corrupt,
}

impl From<sqlx::Error> for DeriveError {
    fn from(_: sqlx::Error) -> Self {
        DeriveError::Database
    }
}

impl From<ZonesError> for DeriveError {
    fn from(e: ZonesError) -> Self {
        match e {
            ZonesError::Database(_) => DeriveError::Database,
            _ => DeriveError::Corrupt,
        }
    }
}

impl From<ActivitiesError> for DeriveError {
    fn from(e: ActivitiesError) -> Self {
        match e {
            ActivitiesError::Database(_) => DeriveError::Database,
            ActivitiesError::Corrupt => DeriveError::Corrupt,
        }
    }
}

fn ymd(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// Works out `user`'s max and resting HR on `today` (their local date) and suggests the ones worth it, at `now`.
pub async fn derive(
    pool: &AnyPool,
    user: &UserScope,
    today: NaiveDate,
    zone: &Zone,
    now: i64,
) -> Result<Report, DeriveError> {
    let from = today - TimeDelta::days(HIGHEST_SEEN_DAYS - 1);
    let seen: Vec<(ZoneKind, NaiveDate, f64)> = activities::between(pool, user, from, today, zone)
        .await?
        .iter()
        .filter_map(|a: &Activity| Some((kind_of(&a.sport), a.local_date, a.max_hr.as_ref()?.value)))
        .collect();
    let nights: Vec<(NaiveDate, i64)> =
        garmin_store::days(pool, user, &ymd(today - TimeDelta::days(SLEEP_AVERAGE_DAYS - 1)), &ymd(today))
            .await?
            .into_iter()
            .filter_map(|d| Some((NaiveDate::parse_from_str(&d.local_date, "%Y-%m-%d").ok()?, d.resting_hr?)))
            .collect();
    let mut report = Report { had_data: !seen.is_empty() || !nights.is_empty(), suggested: 0 };

    let current = repo::in_effect(pool, user, None).await?;
    let in_use = |kind: ZoneKind, name: ThresholdName| {
        current.get(&kind).and_then(|v| v.setup.thresholds.get(name)).map(|t| t.value)
    };
    let mut proposals: Vec<(ZoneKind, Derived, Found, i64)> = Vec::new();
    for (kind, found) in highest_seen(&seen) {
        proposals.push((kind, Derived::HighestSeen, found, HIGHEST_SEEN_DAYS));
    }
    if let Some(found) = sleep_average(&nights, today) {
        for kind in HEART_RATE_KINDS {
            proposals.push((kind, Derived::SleepAverage, found.clone(), SLEEP_AVERAGE_DAYS));
        }
    }
    for (kind, derived, found, days) in proposals {
        let name = derived.threshold();
        let current = in_use(kind, name);
        if !worth_suggesting(derived, current, found.value) {
            continue;
        }
        // A resting HR must stay below the kind's max HR, as a saved set-up must.
        if derived == Derived::SleepAverage
            && in_use(kind, ThresholdName::MaxHrBpm).is_some_and(|max| found.value >= max)
        {
            continue;
        }
        let count_key = match derived {
            Derived::HighestSeen => "activities",
            Derived::SleepAverage => "nights",
        };
        let new = NewSuggestion {
            kind,
            threshold: name,
            value: found.value,
            source: ThresholdSource::Workout,
            detected_on: ymd(found.on),
            basis: [("days".to_owned(), days as f64), (count_key.to_owned(), found.count as f64)].into(),
            derived: Some(derived),
        };
        if let Suggested::Stored(_) = repo::suggest(pool, user, &new, now).await? {
            report.suggested += 1;
        }
    }
    Ok(report)
}

/// The daily job that runs [`derive`] for each user.
#[derive(Debug, Clone, Copy, Default)]
pub struct ZoneDerive;

/// Runs [`derive`] for `user` at `now`, on their local date (their planning time zone, else UTC).
pub async fn run_at(state: &AppState, user: &UserScope, now: i64) -> Result<Report, JobError> {
    let planning = crate::plans::planning_settings(&state.db, user).await.map_err(|e| match e {
        crate::plans::PlanError::Corrupt => JobError::new("corrupt"),
        _ => JobError::DATABASE,
    })?;
    let zone = planning.time_zone.as_deref().and_then(Zone::get).unwrap_or_else(Zone::utc);
    let today = zone.local(DateTime::from_timestamp_millis(now).unwrap_or_default()).date();
    derive(&state.db, user, today, &zone, now).await.map_err(|e| match e {
        DeriveError::Database => JobError::DATABASE,
        DeriveError::Corrupt => JobError::new("corrupt"),
    })
}

impl Job for ZoneDerive {
    fn kind(&self) -> &'static str {
        KIND
    }

    fn every(&self) -> Duration {
        EVERY
    }

    fn run<'a>(&'a self, state: &'a AppState, user: &'a UserScope) -> JobFuture<'a> {
        Box::pin(async move {
            let report = run_at(state, user, crate::db::now_ms()).await?;
            tracing::info!(job = KIND, suggested = report.suggested, "derived thresholds checked");
            Ok(if report.had_data { Outcome::Done } else { Outcome::NothingToDo })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn the_highest_heart_rate_per_sport_needs_three_activities() {
        let seen = [
            (ZoneKind::HeartRateRunning, day("2027-01-02"), 181.0),
            (ZoneKind::HeartRateRunning, day("2027-02-03"), 188.4),
            (ZoneKind::HeartRateRunning, day("2027-03-04"), 185.0),
            (ZoneKind::HeartRateRunning, day("2027-03-05"), 251.0),
            (ZoneKind::HeartRateCycling, day("2027-01-02"), 176.0),
            (ZoneKind::HeartRateCycling, day("2027-01-03"), 179.0),
        ];
        let found = highest_seen(&seen);
        assert_eq!(found.len(), 1, "cycling has only two rides");
        assert_eq!(found[&ZoneKind::HeartRateRunning], Found { value: 188, on: day("2027-02-03"), count: 3 });
    }

    #[test]
    fn the_sleep_average_reads_the_last_seven_nights() {
        let today = day("2027-03-10");
        let nights =
            [(day("2027-03-01"), 40), (day("2027-03-04"), 50), (day("2027-03-08"), 51), (day("2027-03-09"), 53)];
        assert_eq!(sleep_average(&nights, today), Some(Found { value: 51, on: day("2027-03-09"), count: 3 }));
        assert_eq!(sleep_average(&nights[..3], today), None, "two nights in the window are too few");
    }

    #[test]
    fn only_a_higher_max_or_a_resting_hr_that_moved_is_suggested() {
        assert!(worth_suggesting(Derived::HighestSeen, None, 180));
        assert!(worth_suggesting(Derived::HighestSeen, Some(185), 188));
        assert!(!worth_suggesting(Derived::HighestSeen, Some(190), 188));
        assert!(worth_suggesting(Derived::SleepAverage, None, 50));
        assert!(!worth_suggesting(Derived::SleepAverage, Some(50), 52));
        assert!(worth_suggesting(Derived::SleepAverage, Some(50), 47));
    }

    #[test]
    fn sports_count_in_their_heart_rate_kind() {
        assert_eq!(kind_of("run"), ZoneKind::HeartRateRunning);
        assert_eq!(kind_of("bike"), ZoneKind::HeartRateCycling);
        assert_eq!(kind_of("swim"), ZoneKind::HeartRateOther);
    }
}
