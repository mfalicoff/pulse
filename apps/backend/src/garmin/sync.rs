//! The Garmin sync, one job per user on the shared scheduler (`docs/pulse/data-sources.md`, "Garmin"), as tri-planner's
//! `garmin.sync` does it:
//!
//! - **What it pulls:** the activities (each stored once per Garmin id, [`store::save_activity`]) with their FIT files
//!   ([`crate::activity_files`], downloaded once per activity), the daily metrics ([`store::save_day`]) and the
//!   watch's heart rate zones, stored in the user's zones without overriding the user's own ([`super::zones`]).
//! - **How far back:** the first sync asks for the last [`HISTORY_DAYS`] days. Later ones start [`OVERLAP_DAYS`] before
//!   the last date the previous sync reached, so an activity uploaded late, or a night's sleep scored late, isn't
//!   missed. A sync never reaches back further than [`HISTORY_DAYS`], so one run stays bounded after a long pause.
//! - **Dates** are UTC dates, and every sync asks through tomorrow's: Garmin files each day under the watch's calendar
//!   date, which can be a day ahead of UTC.
//! - **The key's expiry:** a key that is a JWT carries its expiry ([`super::key_expires_at`]), recorded each run so
//!   the app warns [`WARN_DAYS`] days before ([`KeyExpiry`]). An expired key fails the run with `key_expired`
//!   without calling Garmin.
//! - **Failures** are stable codes ([`JobError`]): Garmin's ([`super::GarminError::code`]), `server_key_missing` and
//!   `key_unreadable` for the stored key, `files_unwritable` for the files folder, `zones_unreadable` for stored zones
//!   that can't be read, `database`. What was stored before
//!   a failure stays; the next run starts from the same place.

use std::time::Duration;

use chrono::{DateTime, Days, NaiveDate};

use super::store::{self, FitFile, GarminActivity};
use super::zones::ZonesReport;
use super::{Activity, ActivityStart, Session};
use crate::activity_files::{self, StoreError};
use crate::app::AppState;
use crate::fit::ParsedFit;
use crate::instant;
use crate::jobs::{Job, JobError, JobFuture, Outcome};
use crate::notifications;
use crate::scope::UserScope;
use crate::secret_box::{Secret, SecretKind};
use crate::user_secrets::{self, SecretError};
use crate::zones::repo::ZonesError;

/// The job's kind, on the scheduler and the status endpoints.
pub const KIND: &str = "garmin_sync";
/// How often it runs for each user.
pub const EVERY: Duration = Duration::from_secs(60 * 60);
/// How far back the first sync goes, in days (8 weeks), so load has a starting point.
pub const HISTORY_DAYS: u64 = 56;
/// How far before the last date reached a later sync starts, in days, for activities uploaded late.
pub const OVERLAP_DAYS: u64 = 2;
/// How many days before the key expires the app warns.
pub const WARN_DAYS: i64 = 14;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// The Garmin sync job.
#[derive(Debug, Clone, Copy, Default)]
pub struct GarminSync;

impl Job for GarminSync {
    fn kind(&self) -> &'static str {
        KIND
    }

    fn every(&self) -> Duration {
        EVERY
    }

    fn run<'a>(&'a self, state: &'a AppState, user: &'a UserScope) -> JobFuture<'a> {
        Box::pin(run_at(state, user, crate::db::now_ms()))
    }
}

/// What one sync did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncReport {
    /// The dates asked for, inclusive.
    pub from: NaiveDate,
    pub through: NaiveDate,
    /// Activities stored for the first time.
    pub new_activities: usize,
    /// Activities seen, new or not.
    pub activities: usize,
    /// Days with at least one metric.
    pub days: usize,
    /// What the watch's heart rate zones changed in the user's zones ([`super::zones`]).
    pub zones: ZonesReport,
}

/// How close the key is to expiring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyExpiry {
    /// The key doesn't say when it expires.
    Unknown,
    /// More than [`WARN_DAYS`] days left.
    Ok,
    /// [`WARN_DAYS`] days or fewer left: the app asks for a new key.
    Expiring,
    /// It has expired: syncing has stopped until the key is replaced.
    Expired,
}

impl KeyExpiry {
    /// The expiry of a key that expires at `expires_at` (Unix milliseconds), at `now`.
    pub fn at(expires_at: Option<i64>, now: i64) -> Self {
        match expires_at {
            None => KeyExpiry::Unknown,
            Some(at) if at <= now => KeyExpiry::Expired,
            Some(at) if at - now <= WARN_DAYS * DAY_MS => KeyExpiry::Expiring,
            Some(_) => KeyExpiry::Ok,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            KeyExpiry::Unknown => "unknown",
            KeyExpiry::Ok => "ok",
            KeyExpiry::Expiring => "expiring",
            KeyExpiry::Expired => "expired",
        }
    }
}

/// Whole days left before `expires_at`, at `now`: 0 on its last day, negative once it has expired.
pub fn days_left(expires_at: i64, now: i64) -> i64 {
    (expires_at - now).div_euclid(DAY_MS)
}

/// One run for `user` at `now` (Unix milliseconds): nothing to do without a Garmin key, a failure with `key_expired`
/// for an expired one, otherwise a [`sync`]. A key about to expire or expired raises a `garmin` notification once per
/// key, and so does a sync that has been failing for [`FAILING_NOTIFY_MS`]. A sync that finished raises the morning
/// recovery and "which routine?" ([`super::notify`]).
pub async fn run_at(state: &AppState, user: &UserScope, now: i64) -> Result<Outcome, JobError> {
    let result = run_sync(state, user, now).await;
    if let Err(error) = &result
        && error.code != super::GarminError::KeyExpired.code()
    {
        notify_failing(state, user, now).await;
    }
    result
}

async fn run_sync(state: &AppState, user: &UserScope, now: i64) -> Result<Outcome, JobError> {
    let pool = &state.db;
    // `get` decrypts nothing, so a user without a key needs no server key.
    if user_secrets::get(pool, user, SecretKind::Garmin).await.map_err(secret_error)?.is_none() {
        return Ok(Outcome::NothingToDo);
    }
    let Some(key) =
        user_secrets::reveal(pool, state.secret_key.as_ref(), user, SecretKind::Garmin).await.map_err(secret_error)?
    else {
        // Disconnected in the meantime.
        return Ok(Outcome::NothingToDo);
    };
    let expires_at = super::key_expires_at(&key);
    store::set_key_expiry(pool, user, expires_at, now).await?;
    let expiry = KeyExpiry::at(expires_at, now);
    if let Some(expires_at) = expires_at {
        notify_key(state, user, expiry, expires_at, now).await;
    }
    match expiry {
        KeyExpiry::Expired => return Err(super::GarminError::KeyExpired.into()),
        KeyExpiry::Expiring => tracing::info!(job = KIND, "the user's Garmin key expires within the warning period"),
        KeyExpiry::Ok | KeyExpiry::Unknown => {}
    }
    let report = sync(state, user, &key, now).await?;
    tracing::info!(
        job = KIND,
        activities = report.activities,
        new_activities = report.new_activities,
        days = report.days,
        zone_versions = report.zones.versions,
        zone_suggestions = report.zones.suggestions,
        "Garmin sync finished"
    );
    super::notify::after_sync(pool, user, now).await;
    // What the sync brought may change the plan: the adaptation rules run next, under the user's lock.
    crate::plans::adapt::request(pool, user, now).await;
    Ok(Outcome::Done)
}

/// The app route of the Connect data screen, where a new key is added.
const CONNECT_ROUTE: &str = "/connect";

/// Raises the key's `garmin` notification when it expires within [`WARN_DAYS`] or has expired: once per key and
/// state, since the event is named by the key's expiry. A notification that can't be stored doesn't stop the sync.
async fn notify_key(state: &AppState, user: &UserScope, expiry: KeyExpiry, expires_at: i64, now: i64) {
    let (event_key, title, body) = match expiry {
        KeyExpiry::Expiring => {
            let when = match days_left(expires_at, now) {
                0 => "today".to_owned(),
                1 => "tomorrow".to_owned(),
                n => format!("in {n} days"),
            };
            (
                format!("garmin_key_expiring:{expires_at}"),
                "Your Garmin key expires soon",
                format!("It stops working {when}. Add a new key in Connect data to keep syncing."),
            )
        }
        KeyExpiry::Expired => (
            format!("garmin_key_expired:{expires_at}"),
            "Your Garmin key has expired",
            "Garmin sync has stopped. Add a new key in Connect data to start it again.".to_owned(),
        ),
        KeyExpiry::Ok | KeyExpiry::Unknown => return,
    };
    raise(state, user, &event_key, title, &body, now).await;
}

/// How long the sync must have been failing before it raises a notification.
pub const FAILING_NOTIFY_MS: i64 = DAY_MS;

/// After a failed run: raises the `garmin` notification once per streak of failures, when the streak (as the
/// scheduler recorded it before this run) is at least [`FAILING_NOTIFY_MS`] old.
async fn notify_failing(state: &AppState, user: &UserScope, now: i64) {
    let Ok(states) = crate::jobs::repo::states(&state.db, user, now).await else {
        tracing::warn!(job = KIND, "the sync's failure streak could not be read");
        return;
    };
    let since = states.iter().find(|s| s.kind == KIND).and_then(|s| s.failing_since);
    let Some(since) = since.filter(|since| now - since >= FAILING_NOTIFY_MS) else {
        return;
    };
    raise(
        state,
        user,
        &format!("garmin_sync_failing:{since}"),
        "Garmin sync keeps failing",
        "It hasn't worked for a day. Check your key in Connect data.",
        now,
    )
    .await;
}

async fn raise(state: &AppState, user: &UserScope, event_key: &str, title: &str, body: &str, now: i64) {
    let notification =
        notifications::Raise { kind: notifications::Kind::Garmin, event_key, title, body, target: Some(CONNECT_ROUTE) };
    if notifications::raise(&state.db, user, &notification, now).await.is_err() {
        tracing::warn!(job = KIND, "a Garmin notification could not be stored");
    }
}

/// Pulls the user's activities, their FIT files, the daily metrics and the heart rate zones with `key`, from the first date to ask for
/// ([`range`]) through tomorrow (UTC), and records how far it got.
pub async fn sync(state: &AppState, user: &UserScope, key: &Secret, now: i64) -> Result<SyncReport, JobError> {
    let pool = &state.db;
    let previous = store::state(pool, user).await?;
    let (from, through) = range(previous.synced_through.as_deref(), utc_date(now));

    let session = state.garmin.connect(key).await?;
    let mut report =
        SyncReport { from, through, new_activities: 0, activities: 0, days: 0, zones: ZonesReport::default() };
    for activity in session.activities(from, through).await? {
        let known = store::activity(pool, user, activity.garmin_id).await?;
        report.new_activities += usize::from(known.is_none());
        report.activities += 1;
        let row = match known {
            Some(known) => row(&activity, Some(&known), None, known.fit()),
            None => {
                let (fit_file, parsed) = download_fit(state, user, &session, activity.garmin_id).await?;
                row(&activity, None, parsed.as_ref(), fit_file)
            }
        };
        store::save_activity(pool, user, &row, crate::db::now_ms()).await?;
    }
    for day in session.daily_metrics(from, through).await?.values() {
        store::save_day(pool, user, day, crate::db::now_ms()).await?;
        report.days += 1;
    }
    let zones = session.heart_rate_zones().await?;
    let today = date_text(utc_date(now));
    report.zones = super::zones::store(pool, user, &zones, &date_text(from), &today, crate::db::now_ms())
        .await
        .map_err(zones_error)?;
    store::finish_sync(pool, user, &date_text(from), &date_text(through), crate::db::now_ms()).await?;
    Ok(report)
}

/// The dates a sync on `today` (UTC) asks for, given the last date the previous one reached: the last
/// [`HISTORY_DAYS`] days the first time, otherwise from [`OVERLAP_DAYS`] before that date (never further back than the
/// first sync would go); always through tomorrow.
pub fn range(synced_through: Option<&str>, today: NaiveDate) -> (NaiveDate, NaiveDate) {
    let through = today.checked_add_days(Days::new(1)).unwrap_or(today);
    let earliest = today.checked_sub_days(Days::new(HISTORY_DAYS)).unwrap_or(today);
    let from = match synced_through.and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()) {
        Some(last) => last.min(through).checked_sub_days(Days::new(OVERLAP_DAYS)).unwrap_or(earliest).max(earliest),
        None => earliest,
    };
    (from, through)
}

/// Downloads and stores the activity's FIT file, if Garmin has one. A file that doesn't parse is noted, not retried.
async fn download_fit(
    state: &AppState,
    user: &UserScope,
    session: &Session,
    garmin_id: i64,
) -> Result<(FitFile, Option<ParsedFit>), JobError> {
    let Some(bytes) = session.fit_file(garmin_id).await? else { return Ok((FitFile::None, None)) };
    let activity_id = fit_activity_id(garmin_id);
    match activity_files::save(&state.db, &state.files_dir, user, &activity_id, &bytes).await {
        Ok(stored) => Ok((FitFile::Stored, Some(stored.parsed))),
        Err(StoreError::Fit(_)) => {
            tracing::warn!(job = KIND, "a Garmin activity's FIT file could not be parsed; it is kept without it");
            Ok((FitFile::Unreadable, None))
        }
        Err(StoreError::Database(_)) => Err(JobError::DATABASE),
        Err(StoreError::InvalidId | StoreError::Io | StoreError::Corrupt) => Err(FILES_UNWRITABLE),
    }
}

/// The id a Garmin activity's FIT file is stored under in [`crate::activity_files`].
pub fn fit_activity_id(garmin_id: i64) -> String {
    format!("garmin:{garmin_id}")
}

/// The files folder couldn't be written.
pub const FILES_UNWRITABLE: JobError = JobError::new("files_unwritable");

/// The row to store for `activity`: its start placed with the best offset known (the activity list's, else the FIT
/// file's, else the one stored before), and its FIT file's fate.
fn row(
    activity: &Activity,
    known: Option<&GarminActivity>,
    fit: Option<&ParsedFit>,
    fit_file: FitFile,
) -> GarminActivity {
    let fit_offset = fit.and_then(|f| f.utc_offset_s).map(|s| s.div_euclid(60));
    let known_offset = known.and_then(|k| k.utc_offset_min);
    let (start_at, utc_offset_min, local_date) = match activity.start {
        ActivityStart::Utc(ms) => {
            let offset = activity.utc_offset_min.map(i64::from).or(fit_offset).or(known_offset);
            (ms, offset, instant::local_date(ms, offset.unwrap_or(0)))
        }
        // Only the watch's clock: the FIT file (or what was stored from it) gives the instant. Without either, the
        // local time stands in for the instant, with no offset.
        ActivityStart::Local(local) => {
            let local_date = date_text(local.date());
            match (fit, known) {
                (Some(f), _) => (f.start_at, fit_offset, local_date),
                (None, Some(k)) => (k.start_at, known_offset, local_date),
                (None, None) => (local.and_utc().timestamp_millis(), None, local_date),
            }
        }
    };
    GarminActivity {
        garmin_id: activity.garmin_id,
        type_key: activity.type_key.clone(),
        sport: activity.sport.as_str().to_owned(),
        name: activity.name.clone(),
        start_at,
        utc_offset_min,
        local_date,
        duration_s: activity.duration_s,
        distance_m: activity.distance_m,
        avg_hr: activity.avg_hr,
        max_hr: activity.max_hr,
        avg_power: activity.avg_power,
        max_power: activity.max_power,
        calories: activity.calories,
        fit_file: fit_file.as_str().to_owned(),
    }
}

fn zones_error(err: ZonesError) -> JobError {
    match err {
        ZonesError::Database(_) => JobError::DATABASE,
        ZonesError::Corrupt | ZonesError::WrongThreshold => JobError::new("zones_unreadable"),
    }
}

fn secret_error(err: SecretError) -> JobError {
    match err {
        SecretError::NotConfigured => JobError::new("server_key_missing"),
        SecretError::Database(_) => JobError::DATABASE,
        SecretError::Unreadable(_) | SecretError::UnknownKind | SecretError::Invalid => JobError::new("key_unreadable"),
    }
}

/// The UTC date of `ms`.
fn utc_date(ms: i64) -> NaiveDate {
    DateTime::from_timestamp_millis(ms).map_or(NaiveDate::MIN, |t| t.date_naive())
}

fn date_text(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    #[test]
    fn the_first_sync_goes_back_eight_weeks_and_later_ones_overlap_two_days() {
        let today = date("2027-03-10");
        assert_eq!(range(None, today), (date("2027-01-13"), date("2027-03-11")));
        assert_eq!(range(Some("2027-03-09"), today), (date("2027-03-07"), date("2027-03-11")));
        assert_eq!(range(Some("2027-03-11"), today), (date("2027-03-09"), date("2027-03-11")));
        // A date in the future (a clock that moved back) counts as tomorrow.
        assert_eq!(range(Some("2027-06-01"), today), (date("2027-03-09"), date("2027-03-11")));
        // After a long pause, never further back than the first sync.
        assert_eq!(range(Some("2026-01-01"), today), (date("2027-01-13"), date("2027-03-11")));
        assert_eq!(range(Some("not a date"), today), (date("2027-01-13"), date("2027-03-11")));
    }

    #[test]
    fn the_key_warns_fourteen_days_before_it_expires() {
        let now = 1_800_000_000_000;
        assert_eq!(KeyExpiry::at(None, now), KeyExpiry::Unknown);
        assert_eq!(KeyExpiry::at(Some(now + 15 * DAY_MS), now), KeyExpiry::Ok);
        assert_eq!(KeyExpiry::at(Some(now + 14 * DAY_MS), now), KeyExpiry::Expiring);
        assert_eq!(KeyExpiry::at(Some(now + 1), now), KeyExpiry::Expiring);
        assert_eq!(KeyExpiry::at(Some(now), now), KeyExpiry::Expired);
        assert_eq!(days_left(now + 12 * DAY_MS + 5, now), 12);
        assert_eq!(days_left(now + 5, now), 0);
        assert_eq!(days_left(now - 5, now), -1);
    }
}
