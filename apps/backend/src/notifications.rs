//! Notifications (`docs/pulse/notifications.md`, "Decision (2026-12-18): local notifications for now"): the server's
//! events wait in `notifications` until each of the user's phones fetches them after an upload and raises them itself.
//! There is no push service. Served by [`handlers`] (`/api/v1/notifications`, `/api/v1/notification-settings`).
//!
//! - **Raising** ([`raise`]): a job names the event with a key unique per user, so the same event is never stored
//!   twice; a type the user turned off raises nothing. Old notifications go after [`KEEP_DAYS`].
//! - **Pending** ([`pending`]): what a device hasn't shown yet and nobody has opened, from the last [`PENDING_DAYS`],
//!   of the types still on. During the user's quiet hours nothing is pending; the phone asks again after they end
//!   ([`quiet_until`]) and shows what waited together.
//! - **Delivered and opened**: a device records what it showed ([`delivered`]), so it never shows one twice; opening
//!   one on any device ([`opened`]) takes it off every device's pending list. The inbox ([`inbox`]) lists them all,
//!   newest first.
//!
//! Text is the phone's to show: never a health value, a key, an email or cycle data. Every public function takes the
//! [`UserScope`] the data belongs to, and every query is scoped to it.

pub mod handlers;

use serde::{Deserialize, Serialize};
use sqlx::AnyPool;

use crate::scope::UserScope;

/// How long a notification stays pending: a phone that was off for longer doesn't raise stale events.
pub const PENDING_DAYS: i64 = 3;
/// How long a notification is kept for the inbox.
pub const KEEP_DAYS: i64 = 90;
/// The most notifications one pending or inbox request answers.
pub const MAX_PAGE: i64 = 100;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const MINUTE_MS: i64 = 60 * 1000;

/// The types of server notification, each turned off by its own setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// "Strength session 6:10–7:02 pm. Which routine?"
    WhichRoutine,
    /// The morning recovery score and strain target are ready.
    MorningRecovery,
    /// The Garmin key expires soon or has expired, or the sync keeps failing.
    Garmin,
}

impl Kind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Kind::WhichRoutine => "which_routine",
            Kind::MorningRecovery => "morning_recovery",
            Kind::Garmin => "garmin",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "which_routine" => Some(Kind::WhichRoutine),
            "morning_recovery" => Some(Kind::MorningRecovery),
            "garmin" => Some(Kind::Garmin),
            _ => None,
        }
    }
}

/// A time of day, in minutes after midnight (0 to 1439), written `HH:MM`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimeOfDay(u16);

impl TimeOfDay {
    pub const fn new(hour: u16, minute: u16) -> Option<Self> {
        if hour < 24 && minute < 60 { Some(TimeOfDay(hour * 60 + minute)) } else { None }
    }

    pub const fn minutes(self) -> i64 {
        self.0 as i64
    }

    /// `HH:MM`, two digits each.
    pub fn parse(value: &str) -> Option<Self> {
        let (h, m) = value.split_once(':')?;
        if h.len() != 2 || m.len() != 2 || !h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit()) {
            return None;
        }
        TimeOfDay::new(h.parse().ok()?, m.parse().ok()?)
    }
}

impl std::fmt::Display for TimeOfDay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:02}:{:02}", self.0 / 60, self.0 % 60)
    }
}

/// Which notifications the user wants and when. The phone raises the check-in reminder itself, at `check_in_time`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub which_routine: bool,
    pub morning_recovery: bool,
    pub check_in_reminder: bool,
    pub check_in_time: TimeOfDay,
    pub garmin: bool,
    pub quiet_hours: bool,
    pub quiet_from: TimeOfDay,
    pub quiet_to: TimeOfDay,
}

impl Default for Settings {
    /// Every type on, the reminder at 7:30, quiet from 22:00 to 6:30: the settings card's defaults.
    fn default() -> Self {
        Settings {
            which_routine: true,
            morning_recovery: true,
            check_in_reminder: true,
            check_in_time: TimeOfDay(7 * 60 + 30),
            garmin: true,
            quiet_hours: true,
            quiet_from: TimeOfDay(22 * 60),
            quiet_to: TimeOfDay(6 * 60 + 30),
        }
    }
}

impl Settings {
    /// Whether notifications of `kind` are on.
    pub const fn allows(&self, kind: Kind) -> bool {
        match kind {
            Kind::WhichRoutine => self.which_routine,
            Kind::MorningRecovery => self.morning_recovery,
            Kind::Garmin => self.garmin,
        }
    }
}

/// When the user's quiet hours end, if `now` (Unix milliseconds) falls inside them for someone at `utc_offset_min`.
/// From and to the same time means no quiet hours; from after to runs over midnight (22:00 to 06:30). The end is the
/// first instant at `quiet_to`, local time.
pub fn quiet_until(settings: &Settings, now: i64, utc_offset_min: i64) -> Option<i64> {
    if !settings.quiet_hours {
        return None;
    }
    let (from, to) = (settings.quiet_from.minutes(), settings.quiet_to.minutes());
    let local_ms = now + utc_offset_min * MINUTE_MS;
    let minute = local_ms.div_euclid(MINUTE_MS).rem_euclid(24 * 60);
    let quiet = match from.cmp(&to) {
        std::cmp::Ordering::Equal => false,
        std::cmp::Ordering::Less => from <= minute && minute < to,
        std::cmp::Ordering::Greater => minute >= from || minute < to,
    };
    if !quiet {
        return None;
    }
    let minutes_left = (to - minute).rem_euclid(24 * 60);
    Some(now - local_ms.rem_euclid(MINUTE_MS) + minutes_left * MINUTE_MS)
}

/// A notification to raise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Raise<'a> {
    pub kind: Kind,
    /// Names the event, unique per user: raising the same key again does nothing.
    pub event_key: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    /// The app route a tap opens (`/connect`).
    pub target: Option<&'a str>,
}

/// A stored notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub body: String,
    pub target: Option<String>,
    pub created_at: i64,
    pub opened_at: Option<i64>,
}

/// Why reading or writing notifications failed. No variant carries a value, so each can be logged as it is.
#[derive(Debug, thiserror::Error)]
pub enum NotificationError {
    #[error("the database refused the query or could not be reached")]
    Database(#[from] sqlx::Error),
    #[error("a stored notification or setting could not be read")]
    Corrupt,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: String,
    kind: String,
    title: String,
    body: String,
    target: Option<String>,
    created_at: i64,
    opened_at: Option<i64>,
}

impl Row {
    fn into_notification(self) -> Result<Notification, NotificationError> {
        Ok(Notification {
            id: self.id,
            kind: Kind::parse(&self.kind).ok_or(NotificationError::Corrupt)?,
            title: self.title,
            body: self.body,
            target: self.target,
            created_at: self.created_at,
            opened_at: self.opened_at,
        })
    }
}

#[derive(sqlx::FromRow)]
struct SettingsRow {
    which_routine: i64,
    morning_recovery: i64,
    check_in_reminder: i64,
    check_in_time: String,
    garmin: i64,
    quiet_hours: i64,
    quiet_from: String,
    quiet_to: String,
}

impl SettingsRow {
    fn into_settings(self) -> Result<Settings, NotificationError> {
        let time = |value: &str| TimeOfDay::parse(value).ok_or(NotificationError::Corrupt);
        Ok(Settings {
            which_routine: self.which_routine != 0,
            morning_recovery: self.morning_recovery != 0,
            check_in_reminder: self.check_in_reminder != 0,
            check_in_time: time(&self.check_in_time)?,
            garmin: self.garmin != 0,
            quiet_hours: self.quiet_hours != 0,
            quiet_from: time(&self.quiet_from)?,
            quiet_to: time(&self.quiet_to)?,
        })
    }
}

/// `user`'s notification settings, the defaults until they save their own.
pub async fn settings(pool: &AnyPool, user: &UserScope) -> Result<Settings, NotificationError> {
    let row = crate::query_as!(
        SettingsRow,
        "SELECT which_routine, morning_recovery, check_in_reminder, check_in_time, garmin, quiet_hours, quiet_from,
                quiet_to
         FROM notification_settings WHERE user_id = $1",
        user.user_id()
    )
    .fetch_optional(pool)
    .await?;
    row.map_or(Ok(Settings::default()), SettingsRow::into_settings)
}

/// Saves `user`'s notification settings, replacing them.
pub async fn set_settings(
    pool: &AnyPool,
    user: &UserScope,
    settings: &Settings,
    at: i64,
) -> Result<(), NotificationError> {
    crate::query!(
        "INSERT INTO notification_settings
            (user_id, which_routine, morning_recovery, check_in_reminder, check_in_time, garmin, quiet_hours, quiet_from,
             quiet_to, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
         ON CONFLICT (user_id) DO UPDATE SET
            which_routine = excluded.which_routine, morning_recovery = excluded.morning_recovery,
            check_in_reminder = excluded.check_in_reminder, check_in_time = excluded.check_in_time,
            garmin = excluded.garmin, quiet_hours = excluded.quiet_hours, quiet_from = excluded.quiet_from,
            quiet_to = excluded.quiet_to, updated_at = excluded.updated_at",
        user.user_id(),
        i64::from(settings.which_routine),
        i64::from(settings.morning_recovery),
        i64::from(settings.check_in_reminder),
        settings.check_in_time.to_string(),
        i64::from(settings.garmin),
        i64::from(settings.quiet_hours),
        settings.quiet_from.to_string(),
        settings.quiet_to.to_string(),
        at
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Raises `notification` for `user` at `at`, unless they turned its type off or its event was raised before. Returns
/// the new notification's id. Notifications older than [`KEEP_DAYS`] are dropped on the way.
pub async fn raise(
    pool: &AnyPool,
    user: &UserScope,
    notification: &Raise<'_>,
    at: i64,
) -> Result<Option<String>, NotificationError> {
    if !settings(pool, user).await?.allows(notification.kind) {
        return Ok(None);
    }
    let mut tx = pool.begin().await?;
    let cutoff = at - KEEP_DAYS * DAY_MS;
    crate::query!(
        "DELETE FROM notification_deliveries WHERE user_id = $1 AND notification_id IN
            (SELECT id FROM notifications WHERE user_id = $1 AND created_at < $2)",
        user.user_id(),
        cutoff
    )
    .execute(&mut *tx)
    .await?;
    crate::query!("DELETE FROM notifications WHERE user_id = $1 AND created_at < $2", user.user_id(), cutoff)
        .execute(&mut *tx)
        .await?;
    let id = uuid::Uuid::new_v4().to_string();
    let inserted = crate::query!(
        "INSERT INTO notifications (id, user_id, kind, event_key, title, body, target, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         ON CONFLICT (user_id, event_key) DO NOTHING",
        &id,
        user.user_id(),
        notification.kind.as_str(),
        notification.event_key,
        notification.title,
        notification.body,
        notification.target,
        at
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    tx.commit().await?;
    Ok((inserted > 0).then_some(id))
}

/// Whether `user` already has the notification of `event_key`, so a job can skip the work of raising it again.
pub async fn raised(pool: &AnyPool, user: &UserScope, event_key: &str) -> Result<bool, NotificationError> {
    let found = crate::query_scalar!(
        i64,
        r#"SELECT count(*) AS "count!" FROM notifications WHERE user_id = $1 AND event_key = $2"#,
        user.user_id(),
        event_key
    )
    .fetch_one(pool)
    .await?;
    Ok(found > 0)
}

/// What `device` of `user` hasn't shown yet: nobody opened it, it is from the last [`PENDING_DAYS`] and its type is
/// still on. Oldest first, at most [`MAX_PAGE`].
pub async fn pending(
    pool: &AnyPool,
    user: &UserScope,
    device_id: &str,
    now: i64,
) -> Result<Vec<Notification>, NotificationError> {
    let settings = settings(pool, user).await?;
    let rows = crate::query_as!(
        Row,
        "SELECT n.id, n.kind, n.title, n.body, n.target, n.created_at, n.opened_at
         FROM notifications n
         WHERE n.user_id = $1 AND n.opened_at IS NULL AND n.created_at >= $2
           AND NOT EXISTS (
               SELECT 1 FROM notification_deliveries d
               WHERE d.notification_id = n.id AND d.user_id = $1 AND d.device_id = $3)
         ORDER BY n.created_at, n.id
         LIMIT $4",
        user.user_id(),
        now - PENDING_DAYS * DAY_MS,
        device_id,
        MAX_PAGE
    )
    .fetch_all(pool)
    .await?;
    let notifications = rows.into_iter().map(Row::into_notification).collect::<Result<Vec<_>, _>>()?;
    Ok(notifications.into_iter().filter(|n| settings.allows(n.kind)).collect())
}

/// Records that `device` of `user` showed the notifications `ids`. Ids that aren't the user's, or that the device
/// already showed, are skipped.
pub async fn delivered(
    pool: &AnyPool,
    user: &UserScope,
    device_id: &str,
    ids: &[String],
    at: i64,
) -> Result<(), NotificationError> {
    let mut tx = pool.begin().await?;
    for id in ids {
        crate::query!(
            "INSERT INTO notification_deliveries (notification_id, user_id, device_id, delivered_at)
             SELECT id, user_id, $3, $4 FROM notifications WHERE id = $1 AND user_id = $2
             ON CONFLICT (notification_id, device_id) DO NOTHING",
            id,
            user.user_id(),
            device_id,
            at
        )
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Marks `user`'s notification `id` opened at `at`, unless it was already. `None` when the user has no such
/// notification.
pub async fn opened(
    pool: &AnyPool,
    user: &UserScope,
    id: &str,
    at: i64,
) -> Result<Option<Notification>, NotificationError> {
    crate::query!(
        "UPDATE notifications SET opened_at = $3 WHERE id = $1 AND user_id = $2 AND opened_at IS NULL",
        id,
        user.user_id(),
        at
    )
    .execute(pool)
    .await?;
    get(pool, user, id).await
}

/// `user`'s notification `id`.
pub async fn get(pool: &AnyPool, user: &UserScope, id: &str) -> Result<Option<Notification>, NotificationError> {
    let row = crate::query_as!(
        Row,
        "SELECT id, kind, title, body, target, created_at, opened_at FROM notifications WHERE id = $1 AND user_id = $2",
        id,
        user.user_id()
    )
    .fetch_optional(pool)
    .await?;
    row.map(Row::into_notification).transpose()
}

/// `user`'s notifications, newest first: at most `limit`, and only those before the notification `before` when it is
/// given. `None` when `before` isn't one of the user's.
pub async fn inbox(
    pool: &AnyPool,
    user: &UserScope,
    before: Option<&str>,
    limit: i64,
) -> Result<Option<Vec<Notification>>, NotificationError> {
    let rows = match before {
        None => {
            crate::query_as!(
                Row,
                "SELECT id, kind, title, body, target, created_at, opened_at FROM notifications
                 WHERE user_id = $1 ORDER BY created_at DESC, id DESC LIMIT $2",
                user.user_id(),
                limit
            )
            .fetch_all(pool)
            .await?
        }
        Some(before) => {
            let Some(cursor) = get(pool, user, before).await? else {
                return Ok(None);
            };
            crate::query_as!(
                Row,
                "SELECT id, kind, title, body, target, created_at, opened_at FROM notifications
                 WHERE user_id = $1 AND (created_at < $2 OR (created_at = $2 AND id < $3))
                 ORDER BY created_at DESC, id DESC LIMIT $4",
                user.user_id(),
                cursor.created_at,
                cursor.id,
                limit
            )
            .fetch_all(pool)
            .await?
        }
    };
    rows.into_iter().map(Row::into_notification).collect::<Result<Vec<_>, _>>().map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = MINUTE_MS;

    fn at(hour: i64, minute: i64) -> i64 {
        // 2026-03-02T00:00:00Z plus the time.
        1_772_409_600_000 + (hour * 60 + minute) * MIN
    }

    #[test]
    fn times_of_day_read_and_write_as_hh_mm() {
        assert_eq!(TimeOfDay::parse("06:30"), TimeOfDay::new(6, 30));
        assert_eq!(TimeOfDay::parse("23:59").unwrap().to_string(), "23:59");
        assert_eq!(TimeOfDay::parse("00:00").unwrap().minutes(), 0);
        for bad in ["24:00", "12:60", "6:30", "06:3", "06-30", "ab:cd", "", "+1:00", "06:30:00"] {
            assert_eq!(TimeOfDay::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn quiet_hours_over_midnight_end_at_their_local_end() {
        let s = Settings::default(); // 22:00 to 06:30
        assert_eq!(quiet_until(&s, at(21, 59), 0), None);
        assert_eq!(quiet_until(&s, at(22, 0), 0), Some(at(30, 30)));
        assert_eq!(quiet_until(&s, at(3, 15), 0), Some(at(6, 30)));
        assert_eq!(quiet_until(&s, at(6, 30), 0), None);
        // A second into the minute still ends on the minute.
        assert_eq!(quiet_until(&s, at(6, 29) + 1_500, 0), Some(at(6, 30)));
        // At UTC+1, 21:30 UTC is 22:30 local; quiet until 06:30 local, 05:30 UTC.
        assert_eq!(quiet_until(&s, at(21, 30), 60), Some(at(29, 30)));
        // At UTC-5, 03:00 UTC is 22:00 the day before.
        assert_eq!(quiet_until(&s, at(3, 0), -300), Some(at(11, 30)));
    }

    #[test]
    fn quiet_hours_within_a_day_off_or_empty() {
        let day = Settings {
            quiet_from: TimeOfDay::new(13, 0).unwrap(),
            quiet_to: TimeOfDay::new(14, 0).unwrap(),
            ..Settings::default()
        };
        assert_eq!(quiet_until(&day, at(12, 59), 0), None);
        assert_eq!(quiet_until(&day, at(13, 20), 0), Some(at(14, 0)));
        assert_eq!(quiet_until(&day, at(14, 0), 0), None);
        let off = Settings { quiet_hours: false, ..Settings::default() };
        assert_eq!(quiet_until(&off, at(23, 0), 0), None);
        let empty = Settings { quiet_to: TimeOfDay::new(22, 0).unwrap(), ..Settings::default() };
        assert_eq!(quiet_until(&empty, at(22, 0), 0), None);
    }

    #[test]
    fn each_kind_follows_its_setting() {
        let s = Settings { garmin: false, ..Settings::default() };
        assert!(s.allows(Kind::WhichRoutine) && s.allows(Kind::MorningRecovery) && !s.allows(Kind::Garmin));
        for kind in [Kind::WhichRoutine, Kind::MorningRecovery, Kind::Garmin] {
            assert_eq!(Kind::parse(kind.as_str()), Some(kind));
        }
    }
}
