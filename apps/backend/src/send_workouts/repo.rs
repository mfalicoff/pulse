//! What was sent to intervals.icu for each user (`watch_workouts`) and the last daily send's summary (`watch_sends`).
//!
//! Every public function takes the [`UserScope`] whose rows it reads or writes, and every query is scoped to it.

use chrono::{DateTime, NaiveDate, Utc};
use sqlx::AnyPool;

use super::{LastSend, Rows, Sent, StoreFailed};
use crate::scope::UserScope;

#[derive(sqlx::FromRow)]
struct Row {
    workout_key: String,
    week_start: String,
    session_id: String,
    part: String,
    day: String,
    event_id: Option<String>,
    fingerprint: Option<String>,
    sent_at: Option<i64>,
    updated_at: Option<i64>,
    error: Option<String>,
    failed_at: Option<i64>,
}

fn date(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()
}

fn ymd(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

fn instant(ms: Option<i64>) -> Option<DateTime<Utc>> {
    ms.and_then(DateTime::from_timestamp_millis)
}

impl Row {
    fn into_sent(self) -> Option<Sent> {
        Some(Sent {
            key: self.workout_key,
            week_start: date(&self.week_start)?,
            session_id: self.session_id,
            part: self.part,
            day: date(&self.day)?,
            event_id: self.event_id,
            fingerprint: self.fingerprint,
            sent_at: instant(self.sent_at),
            updated_at: instant(self.updated_at),
            error: self.error,
            failed_at: instant(self.failed_at),
        })
    }
}

/// Every workout sent (or tried) for `user`, by key. A row whose dates can't be read is left out.
pub async fn sent(pool: &AnyPool, user: &UserScope) -> Result<Vec<Sent>, sqlx::Error> {
    let rows = crate::query_as!(
        Row,
        "SELECT workout_key, week_start, session_id, part, day, event_id, fingerprint, sent_at, updated_at, error,
                failed_at
         FROM watch_workouts WHERE user_id = $1 ORDER BY workout_key",
        user.user_id()
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().filter_map(Row::into_sent).collect())
}

/// Keeps `row` for `user`, replacing the one with its key.
pub async fn save(pool: &AnyPool, user: &UserScope, row: &Sent) -> Result<(), sqlx::Error> {
    crate::query!(
        "INSERT INTO watch_workouts
            (user_id, workout_key, week_start, session_id, part, day, event_id, fingerprint, sent_at, updated_at,
             error, failed_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
         ON CONFLICT (user_id, workout_key) DO UPDATE SET
            week_start = excluded.week_start, session_id = excluded.session_id, part = excluded.part,
            day = excluded.day, event_id = excluded.event_id, fingerprint = excluded.fingerprint,
            sent_at = excluded.sent_at, updated_at = excluded.updated_at, error = excluded.error,
            failed_at = excluded.failed_at",
        user.user_id(),
        &row.key,
        ymd(row.week_start),
        &row.session_id,
        &row.part,
        ymd(row.day),
        row.event_id.as_deref(),
        row.fingerprint.as_deref(),
        row.sent_at.map(|t| t.timestamp_millis()),
        row.updated_at.map(|t| t.timestamp_millis()),
        row.error.as_deref(),
        row.failed_at.map(|t| t.timestamp_millis())
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Forgets `user`'s row with `key`.
pub async fn forget(pool: &AnyPool, user: &UserScope, key: &str) -> Result<(), sqlx::Error> {
    crate::query!("DELETE FROM watch_workouts WHERE user_id = $1 AND workout_key = $2", user.user_id(), key)
        .execute(pool)
        .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct SendRow {
    sent_at: i64,
    workouts: i64,
    sent: i64,
    error: Option<String>,
    first_day: String,
    last_day: String,
}

/// `user`'s last daily send, if there was one since the key was saved.
pub async fn last_send(pool: &AnyPool, user: &UserScope) -> Result<Option<LastSend>, sqlx::Error> {
    let row = crate::query_as!(
        SendRow,
        "SELECT sent_at, workouts, sent, error, first_day, last_day FROM watch_sends WHERE user_id = $1",
        user.user_id()
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(|r| {
        Some(LastSend {
            at: DateTime::from_timestamp_millis(r.sent_at)?,
            workouts: r.workouts,
            sent: r.sent,
            error: r.error,
            first: date(&r.first_day)?,
            last: date(&r.last_day)?,
        })
    }))
}

/// Keeps `user`'s last daily send.
pub async fn set_last_send(pool: &AnyPool, user: &UserScope, last: &LastSend) -> Result<(), sqlx::Error> {
    crate::query!(
        "INSERT INTO watch_sends (user_id, sent_at, workouts, sent, error, first_day, last_day)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (user_id) DO UPDATE SET
            sent_at = excluded.sent_at, workouts = excluded.workouts, sent = excluded.sent, error = excluded.error,
            first_day = excluded.first_day, last_day = excluded.last_day",
        user.user_id(),
        last.at.timestamp_millis(),
        last.workouts,
        last.sent,
        last.error.as_deref(),
        ymd(last.first),
        ymd(last.last)
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Forgets `user`'s last daily send (on disconnecting).
pub async fn clear_last_send(pool: &AnyPool, user: &UserScope) -> Result<(), sqlx::Error> {
    crate::query!("DELETE FROM watch_sends WHERE user_id = $1", user.user_id()).execute(pool).await?;
    Ok(())
}

/// The send's rows in the database, for one user.
pub struct DbRows<'a> {
    pub pool: &'a AnyPool,
    pub user: &'a UserScope,
}

impl Rows for DbRows<'_> {
    async fn save(&mut self, row: &Sent) -> Result<(), StoreFailed> {
        save(self.pool, self.user, row).await.map_err(|_| StoreFailed)
    }

    async fn forget(&mut self, key: &str) -> Result<(), StoreFailed> {
        forget(self.pool, self.user, key).await.map_err(|_| StoreFailed)
    }
}
