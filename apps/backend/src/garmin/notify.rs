//! The notifications a Garmin sync raises once it has stored what it pulled (`docs/pulse/notifications.md`, "What
//! needs a notification"). Both wait in the notification table for the phone ([`crate::notifications`]).
//!
//! - **Morning recovery** ([`morning_recovery`]): once the night's data for the watch's latest day has arrived (HRV or
//!   sleep, the night ending within [`MORNING_WINDOW_MS`]), and that morning's recovery has a score, "Your recovery is
//!   ready" with the score and the day's strain target. Once per day. A morning still calibrating, or with nothing to
//!   score, raises nothing. The text carries the score and the target only: never another value or the cycle.
//! - **Which routine?** ([`which_routine`]): a strength session the watch recorded that ended within
//!   [`ROUTINE_WINDOW_MS`] and has no routine (its title names none and nobody picked one) raises the prompt, once per
//!   session, when there is a routine to suggest. A session Health Connect recorded too is left to the Android
//!   phone, which raises the prompt itself with its routines as actions when it uploads the session.
//!
//! The key's expiry and a failing sync raise theirs in [`super::sync`]. A notification that can't be raised is
//! logged without values and never fails the sync.

use chrono::{DateTime, NaiveDate, TimeDelta, Timelike};
use sqlx::AnyPool;

use super::store;
use crate::activities::{self, GARMIN};
use crate::days::{self, DaysError};
use crate::exercises::Resolver;
use crate::macrofactor::{self, Zone};
use crate::notifications::{self, Kind, NotificationError, Raise};
use crate::routines;
use crate::scope::UserScope;
use crate::strength;

/// How long after the night ends the morning recovery is still news.
pub const MORNING_WINDOW_MS: i64 = 18 * HOUR_MS;
/// How long after a strength session ends its "which routine?" prompt is still worth raising, as on the phone.
pub const ROUTINE_WINDOW_MS: i64 = 24 * HOUR_MS;

const HOUR_MS: i64 = 60 * 60 * 1000;
const MINUTE_MS: i64 = 60 * 1000;

/// The health store whose phone raises "which routine?" itself (Android). iOS doesn't raise it yet.
const PHONE_PROMPTS: &str = "health_connect";

/// The log line's job, as the sync's.
const JOB: &str = super::sync::KIND;

/// Why a notification couldn't be raised. No variant carries a value, so each can be logged as it is.
#[derive(Debug, thiserror::Error)]
pub enum NotifyError {
    #[error("the database refused the query or could not be reached")]
    Database,
    #[error("stored data could not be read")]
    Corrupt,
}

impl From<sqlx::Error> for NotifyError {
    fn from(_: sqlx::Error) -> Self {
        NotifyError::Database
    }
}

impl From<NotificationError> for NotifyError {
    fn from(e: NotificationError) -> Self {
        match e {
            NotificationError::Database(_) => NotifyError::Database,
            NotificationError::Corrupt => NotifyError::Corrupt,
        }
    }
}

impl From<DaysError> for NotifyError {
    fn from(e: DaysError) -> Self {
        match e {
            DaysError::Database => NotifyError::Database,
            DaysError::Corrupt => NotifyError::Corrupt,
        }
    }
}

impl From<activities::ActivitiesError> for NotifyError {
    fn from(e: activities::ActivitiesError) -> Self {
        match e {
            activities::ActivitiesError::Database(_) => NotifyError::Database,
            activities::ActivitiesError::Corrupt => NotifyError::Corrupt,
        }
    }
}

impl From<routines::RoutineError> for NotifyError {
    fn from(_: routines::RoutineError) -> Self {
        NotifyError::Database
    }
}

impl From<crate::exercises::ExerciseError> for NotifyError {
    fn from(_: crate::exercises::ExerciseError) -> Self {
        NotifyError::Database
    }
}

/// After a sync that finished: raises what it brought. Failures are logged, never returned.
pub async fn after_sync(pool: &AnyPool, user: &UserScope, now: i64) {
    if let Err(e) = morning_recovery(pool, user, now).await {
        tracing::warn!(job = JOB, error = %e, "the morning recovery notification could not be raised");
    }
    if let Err(e) = which_routine(pool, user, now).await {
        tracing::warn!(job = JOB, error = %e, "a which-routine notification could not be raised");
    }
}

/// The event that names the morning recovery of `date`.
pub fn morning_event(date: NaiveDate) -> String {
    format!("morning_recovery:{}", date.format("%Y-%m-%d"))
}

/// Raises "Your recovery is ready" for the watch's latest day, when its night has just arrived and its recovery has
/// a score. Returns the date it was raised for.
pub async fn morning_recovery(pool: &AnyPool, user: &UserScope, now: i64) -> Result<Option<NaiveDate>, NotifyError> {
    if !notifications::settings(pool, user).await?.allows(Kind::MorningRecovery) {
        return Ok(None);
    }
    // The watch's calendar can be a day ahead of UTC.
    let today = utc_date(now);
    let range = |d: NaiveDate| d.format("%Y-%m-%d").to_string();
    let days = store::days(pool, user, &range(today - TimeDelta::days(1)), &range(today + TimeDelta::days(1))).await?;
    let Some(day) = days.iter().rev().find(|d| d.hrv_ms.is_some() || d.sleep_seconds.is_some()) else {
        return Ok(None);
    };
    let Some(date) = parse_date(&day.local_date) else { return Err(NotifyError::Corrupt) };
    // A night known to have ended long ago (a sync after a long pause) is no longer this morning's news.
    if day.sleep_end_at.is_some_and(|end| now - end > MORNING_WINDOW_MS) {
        return Ok(None);
    }
    let event_key = morning_event(date);
    if notifications::raised(pool, user, &event_key).await? {
        return Ok(None);
    }
    let zone = day.sleep_utc_offset_min.and_then(fixed_zone).unwrap_or_else(Zone::utc);
    let inputs = days::load(pool, user, date, zone, now).await?;
    let model = days::Model::new(&inputs);
    let recovery = model.recovery(date);
    let (Some(score), Some(target)) = (recovery.score, model.strain_target(date)) else {
        return Ok(None);
    };
    let body = format!("Recovery {score}. Today's strain target is {}–{}.", strain(target.low), strain(target.high));
    let target_route = format!("/recovery?date={}", date.format("%Y-%m-%d"));
    let raise = Raise {
        kind: Kind::MorningRecovery,
        event_key: &event_key,
        title: "Your recovery is ready",
        body: &body,
        target: Some(&target_route),
    };
    Ok(notifications::raise(pool, user, &raise, now).await?.map(|_| date))
}

/// Raises "which routine?" for each strength session the watch recorded that ended within [`ROUTINE_WINDOW_MS`] and
/// has no routine, once per session. Returns how many it raised.
pub async fn which_routine(pool: &AnyPool, user: &UserScope, now: i64) -> Result<usize, NotifyError> {
    if !notifications::settings(pool, user).await?.allows(Kind::WhichRoutine) {
        return Ok(0);
    }
    let today = utc_date(now);
    let (from, to) = (today - TimeDelta::days(2), today + TimeDelta::days(1));
    let text = |d: NaiveDate| d.format("%Y-%m-%d").to_string();
    // Cheap first: most runs have no new strength session from the watch.
    let recent = store::activities(pool, user, &text(from), &text(to)).await?;
    if !recent.iter().any(|a| a.sport == macrofactor::SPORT && ended_recently(a.start_at, a.duration_s, now)) {
        return Ok(0);
    }
    let zone = Zone::utc();
    let activities = activities::between(pool, user, from - TimeDelta::days(strength::HISTORY_DAYS), to, &zone).await?;
    let links = strength::links(pool, user).await?;
    let routines = routines::list(pool, user).await?;
    let sets = macrofactor::sets(pool, user, &text(from - TimeDelta::days(1)), &text(to + TimeDelta::days(1))).await?;
    let resolver = Resolver::load(pool, user).await?;
    let mut raised = 0;
    for session in strength::sessions(&activities, from, to, &links, &routines, &sets, &resolver) {
        let a = &session.activity;
        if !a.recorded_by(GARMIN)
            || a.recorded_by(PHONE_PROMPTS)
            || session.routine.is_some()
            || session.suggestions.is_empty()
            || !ended_recently(a.start_at.value, a.duration_s.value, now)
        {
            continue;
        }
        let Some(garmin) = a.recordings.iter().find(|r| r.source == GARMIN) else { continue };
        let event_key = format!("which_routine:{GARMIN}:{}", garmin.source_id);
        let offset = a.utc_offset_min.as_ref().map_or(0, |o| o.value);
        let title = format!("Strength session {}", when(a.start_at.value, now, offset));
        let target = format!("/train/log?session={}", url_component(&a.id));
        let raise = Raise {
            kind: Kind::WhichRoutine,
            event_key: &event_key,
            title: &title,
            body: "Which routine? Tap to pick it.",
            target: Some(&target),
        };
        if notifications::raise(pool, user, &raise, now).await?.is_some() {
            raised += 1;
        }
    }
    Ok(raised)
}

/// Whether something that started at `start_at` and lasted `duration_s` ended within [`ROUTINE_WINDOW_MS`] of `now`.
fn ended_recently(start_at: i64, duration_s: f64, now: i64) -> bool {
    let end = start_at + (duration_s.max(0.0) * 1000.0) as i64;
    end <= now && now - end <= ROUTINE_WINDOW_MS
}

/// When `start_at` was, said without a clock (the phone knows whether the user reads 12 or 24 hours, the server
/// doesn't): "this morning", "yesterday evening", for someone `offset_min` ahead of UTC.
pub fn when(start_at: i64, now: i64, offset_min: i64) -> String {
    let local = |ms: i64| DateTime::from_timestamp_millis(ms + offset_min * MINUTE_MS).unwrap_or_default().naive_utc();
    let (start, today) = (local(start_at), local(now).date());
    let part = match start.hour() {
        0..=11 => "morning",
        12..=16 => "afternoon",
        _ => "evening",
    };
    match (today - start.date()).num_days() {
        0 => format!("this {part}"),
        1 => format!("yesterday {part}"),
        _ => format!("on {}", start.format("%A")),
    }
}

/// A strain target's end: whole numbers without a decimal.
fn strain(value: f64) -> String {
    if value.fract() == 0.0 { format!("{value:.0}") } else { format!("{value:.1}") }
}

/// The IANA zone of a fixed offset in whole hours (`Etc/GMT-1` is UTC+1), so the day's bounds fall where the user's
/// do. `None` for an offset the database has no fixed zone for.
fn fixed_zone(offset_min: i64) -> Option<Zone> {
    if offset_min % 60 != 0 {
        return None;
    }
    let hours = -offset_min / 60;
    let name = if hours == 0 { "UTC".to_owned() } else { format!("Etc/GMT{hours:+}") };
    Zone::get(&name)
}

/// Escapes what a query value can't hold as it is. Activity ids are `<source>:<id>`.
fn url_component(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn utc_date(ms: i64) -> NaiveDate {
    DateTime::from_timestamp_millis(ms).map_or(NaiveDate::MIN, |t| t.date_naive())
}

fn parse_date(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY_MS: i64 = 24 * HOUR_MS;
    /// 2027-03-10 12:00 UTC.
    const NOW: i64 = 1_804_680_000_000;

    #[test]
    fn a_session_is_placed_by_its_local_day_part() {
        assert_eq!(utc_date(NOW).to_string(), "2027-03-10");
        assert_eq!(when(NOW - 4 * HOUR_MS, NOW, 0), "this morning");
        assert_eq!(when(NOW + HOUR_MS, NOW + 2 * HOUR_MS, 0), "this afternoon");
        assert_eq!(when(NOW - 17 * HOUR_MS, NOW, 0), "yesterday evening");
        // At UTC-5, 01:00 UTC is 20:00 the day before.
        assert_eq!(when(NOW - 11 * HOUR_MS, NOW, -300), "yesterday evening");
        assert_eq!(when(NOW + 8 * HOUR_MS, NOW + 9 * HOUR_MS, 0), "this evening");
        assert_eq!(when(NOW - 3 * DAY_MS, NOW, 0), "on Sunday");
    }

    #[test]
    fn fixed_offsets_in_whole_hours_have_a_zone() {
        assert_eq!(fixed_zone(60).unwrap().name(), "Etc/GMT-1");
        assert_eq!(fixed_zone(-300).unwrap().name(), "Etc/GMT+5");
        assert_eq!(fixed_zone(0).unwrap().name(), "UTC");
        assert!(fixed_zone(330).is_none());
    }

    #[test]
    fn targets_and_ids_are_written_plainly() {
        assert_eq!((strain(14.0), strain(10.5)), ("14".to_owned(), "10.5".to_owned()));
        assert_eq!(url_component("garmin:123"), "garmin%3A123");
        assert!(ended_recently(NOW - HOUR_MS, 1800.0, NOW));
        assert!(!ended_recently(NOW - 26 * HOUR_MS, 1800.0, NOW));
        assert!(!ended_recently(NOW - 10 * 60_000, 1800.0, NOW), "still going");
    }
}
