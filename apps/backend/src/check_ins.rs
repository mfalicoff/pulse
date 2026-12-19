//! The morning check-in, per user and local date: soreness by body region, energy, yesterday's alcohol, illness and,
//! for a user who tracks their cycle, the period flow and cycle symptoms (`docs/pulse/scoring.md`, "Recovery" and
//! "Menstrual cycle"; the check-in design cards). Served by [`handlers`] (`/api/v1/check-ins`).
//!
//! One check-in per user per day: saving the day again replaces it. Recovery reads it (an illness check-in caps
//! recovery at 33), and later the learned correlations. Every public function takes the [`UserScope`] the data belongs
//! to, and every query is scoped to it. The cycle part is kept in its own column, so it can be deleted on its own.

pub mod handlers;

use serde::{Deserialize, Serialize};
use sqlx::AnyPool;

use crate::idempotency::{self, Claim, IdempotencyKey};
use crate::scope::UserScope;

/// How sore a region is, as the check-in asks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SorenessLevel {
    None,
    Light,
    Sore,
    Very,
}

/// Soreness by body region. A region the user didn't answer is `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Soreness {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quads: Option<SorenessLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hamstrings: Option<SorenessLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glutes: Option<SorenessLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calves: Option<SorenessLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back: Option<SorenessLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chest_arms: Option<SorenessLevel>,
}

/// The period flow logged in the check-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeriodFlow {
    None,
    Spotting,
    Light,
    Medium,
    Heavy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Symptom {
    Cramps,
    Bloating,
    Headache,
    BreastTenderness,
    LowMood,
    Tired,
    PoorSleep,
    Cravings,
}

/// The cycle part of a check-in, for a user who tracks their cycle.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cycle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub period_flow: Option<PeriodFlow>,
    /// Each symptom once, in the order given.
    #[serde(default)]
    pub symptoms: Vec<Symptom>,
}

/// A day's answers, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckIn {
    /// The user's UTC offset when they checked in, in minutes east of UTC.
    pub utc_offset_min: i64,
    pub soreness: Soreness,
    /// 1 (drained) to 5 (great), if answered.
    pub energy: Option<i64>,
    /// Drinks the day before, if answered.
    pub alcohol_drinks: Option<i64>,
    pub ill: bool,
    pub cycle: Option<Cycle>,
}

/// A stored check-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredCheckIn {
    /// `YYYY-MM-DD`, the user's local date.
    pub local_date: String,
    pub check_in: CheckIn,
    pub created_at: i64,
    pub updated_at: i64,
}

/// What saving a check-in did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Saved {
    /// Stored, as a new check-in for the day or replacing the day's.
    Stored(StoredCheckIn),
    /// The idempotency key was already applied with this request, so nothing was written: the day's check-in as it is.
    Repeat(StoredCheckIn),
    /// The idempotency key was already used with another request. Nothing was written.
    KeyReused,
}

/// Why reading or writing check-ins failed. No variant carries a value, so each can be logged as it is.
#[derive(Debug, thiserror::Error)]
pub enum CheckInError {
    #[error("the database refused the query or could not be reached")]
    Database(#[from] sqlx::Error),
    #[error("a stored check-in could not be read")]
    Corrupt,
}

#[derive(sqlx::FromRow)]
struct Row {
    local_date: String,
    utc_offset_min: i64,
    soreness: String,
    energy: Option<i64>,
    alcohol_drinks: Option<i64>,
    ill: i64,
    cycle: Option<String>,
    created_at: i64,
    updated_at: i64,
}

impl Row {
    fn into_stored(self) -> Result<StoredCheckIn, CheckInError> {
        let soreness = serde_json::from_str(&self.soreness).map_err(|_| CheckInError::Corrupt)?;
        let cycle = match self.cycle {
            Some(json) => Some(serde_json::from_str(&json).map_err(|_| CheckInError::Corrupt)?),
            None => None,
        };
        Ok(StoredCheckIn {
            local_date: self.local_date,
            check_in: CheckIn {
                utc_offset_min: self.utc_offset_min,
                soreness,
                energy: self.energy,
                alcohol_drinks: self.alcohol_drinks,
                ill: self.ill != 0,
                cycle,
            },
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

/// Plain structs of enums always serialize.
fn to_json<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "{}".to_owned())
}

/// Saves `user`'s check-in for `local_date` (`YYYY-MM-DD`), replacing the day's, in one transaction. With `key`, the
/// write is applied once per key ([`crate::idempotency`]); `request` names it for the key (method and path).
pub async fn put(
    pool: &AnyPool,
    user: &UserScope,
    local_date: &str,
    check_in: &CheckIn,
    key: Option<(&IdempotencyKey, &str)>,
    at: i64,
) -> Result<Saved, CheckInError> {
    let mut tx = pool.begin().await?;
    if let Some((key, request)) = key {
        match idempotency::claim(&mut tx, user, key, request, at).await? {
            Claim::New => {}
            Claim::Reused => return Ok(Saved::KeyReused),
            Claim::Repeat => {
                // The key's first write stored the day. Should the day be gone since, the write is applied again.
                if let Some(stored) = get_on(&mut tx, user, local_date).await? {
                    tx.commit().await?;
                    return Ok(Saved::Repeat(stored));
                }
            }
        }
    }
    let soreness = to_json(&check_in.soreness);
    let cycle = check_in.cycle.as_ref().map(to_json);
    crate::query!(
        "INSERT INTO check_ins
            (user_id, local_date, utc_offset_min, soreness, energy, alcohol_drinks, ill, cycle, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $9)
         ON CONFLICT (user_id, local_date) DO UPDATE SET
            utc_offset_min = excluded.utc_offset_min, soreness = excluded.soreness, energy = excluded.energy,
            alcohol_drinks = excluded.alcohol_drinks, ill = excluded.ill, cycle = excluded.cycle,
            updated_at = excluded.updated_at",
        user.user_id(),
        local_date,
        check_in.utc_offset_min,
        soreness,
        check_in.energy,
        check_in.alcohol_drinks,
        i64::from(check_in.ill),
        cycle,
        at
    )
    .execute(&mut *tx)
    .await?;
    let stored = get_on(&mut tx, user, local_date).await?.ok_or(CheckInError::Corrupt)?;
    tx.commit().await?;
    Ok(Saved::Stored(stored))
}

/// `user`'s check-in for `local_date` (`YYYY-MM-DD`), if they checked in that day.
pub async fn get(pool: &AnyPool, user: &UserScope, local_date: &str) -> Result<Option<StoredCheckIn>, CheckInError> {
    let mut conn = pool.acquire().await?;
    get_on(&mut conn, user, local_date).await
}

async fn get_on(
    conn: &mut sqlx::AnyConnection,
    user: &UserScope,
    local_date: &str,
) -> Result<Option<StoredCheckIn>, CheckInError> {
    let row = crate::query_as!(
        Row,
        "SELECT local_date, utc_offset_min, soreness, energy, alcohol_drinks, ill, cycle, created_at, updated_at
         FROM check_ins WHERE user_id = $1 AND local_date = $2",
        user.user_id(),
        local_date
    )
    .fetch_optional(&mut *conn)
    .await?;
    row.map(Row::into_stored).transpose()
}

/// `user`'s check-ins from `from` to `to` (`YYYY-MM-DD`, both included), oldest first.
pub async fn list(pool: &AnyPool, user: &UserScope, from: &str, to: &str) -> Result<Vec<StoredCheckIn>, CheckInError> {
    let rows = crate::query_as!(
        Row,
        "SELECT local_date, utc_offset_min, soreness, energy, alcohol_drinks, ill, cycle, created_at, updated_at
         FROM check_ins WHERE user_id = $1 AND local_date >= $2 AND local_date <= $3
         ORDER BY local_date",
        user.user_id(),
        from,
        to
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(Row::into_stored).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_store_as_compact_json_and_read_back() {
        let soreness =
            Soreness { quads: Some(SorenessLevel::Sore), chest_arms: Some(SorenessLevel::None), ..Soreness::default() };
        assert_eq!(to_json(&soreness), r#"{"quads":"sore","chest_arms":"none"}"#);
        assert_eq!(serde_json::from_str::<Soreness>(&to_json(&soreness)).unwrap(), soreness);
        assert_eq!(to_json(&Soreness::default()), "{}");

        let cycle = Cycle {
            period_flow: Some(PeriodFlow::Spotting),
            symptoms: vec![Symptom::BreastTenderness, Symptom::Tired],
        };
        assert_eq!(to_json(&cycle), r#"{"period_flow":"spotting","symptoms":["breast_tenderness","tired"]}"#);
        assert_eq!(serde_json::from_str::<Cycle>(&to_json(&cycle)).unwrap(), cycle);
    }
}
