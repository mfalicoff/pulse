//! Each user's zones in `zone_versions`, the threshold suggestions in `zone_suggestions` and the preferences in
//! `zone_preferences` (`migrations/…_zones.sql`).
//!
//! A version is one kind's [`Setup`] in effect from a local date until the kind's next version, so a past workout
//! reads the zones it was recorded with ([`in_effect`] on its date). A suggestion is a new threshold the user accepts
//! ([`accept`], which saves a new version) or dismisses; nothing changes the zones without the user. Every public
//! function takes the [`UserScope`] the data belongs to, and every query is scoped to it.

use std::collections::BTreeMap;

use serde_json::{Map, Value};
use sqlx::AnyPool;

use super::{Derived, Method, Setup, Threshold, ThresholdName, ThresholdSource, Thresholds, ZoneKind};
use crate::scope::UserScope;

/// One kind's set-up from `effective_from`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub kind: ZoneKind,
    /// `YYYY-MM-DD`, the user's local date the version starts on.
    pub effective_from: String,
    pub setup: Setup,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Whether a suggestion is still waiting for the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Pending,
    Accepted,
    Dismissed,
}

impl Status {
    pub const fn as_str(self) -> &'static str {
        match self {
            Status::Pending => "pending",
            Status::Accepted => "accepted",
            Status::Dismissed => "dismissed",
        }
    }
}

/// A new threshold for the user to accept or dismiss, as a job (the Garmin sync, threshold detection) proposes it.
#[derive(Debug, Clone, PartialEq)]
pub struct NewSuggestion {
    pub kind: ZoneKind,
    pub threshold: ThresholdName,
    pub value: i64,
    pub source: ThresholdSource,
    /// `YYYY-MM-DD`, the user's local date it was detected on.
    pub detected_on: String,
    /// The numbers it rests on, by name (`best_5min_w`, `best_20min_w`, `days`), for the app to explain it.
    pub basis: BTreeMap<String, f64>,
    /// How Pulse worked it out, for a max or resting HR from the user's own data; `days` in `basis` is the window.
    pub derived: Option<Derived>,
}

/// A stored suggestion.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub id: String,
    pub kind: ZoneKind,
    pub threshold: ThresholdName,
    pub value: i64,
    pub source: ThresholdSource,
    pub detected_on: String,
    pub basis: BTreeMap<String, f64>,
    pub derived: Option<Derived>,
    pub created_at: i64,
}

/// What proposing a suggestion did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Suggested {
    /// Stored for the user to decide, replacing a pending one for the same kind and threshold.
    Stored(String),
    /// Not stored: the kind's current zones already use this value.
    Unchanged,
    /// Not stored: the latest suggestion of this threshold from the same source had this value, whether it is still
    /// pending or the user accepted or dismissed it. A job that sees the same value every run suggests it once.
    AlreadySuggested,
    /// Not stored: the user turned off suggestions from Garmin.
    GarminOff,
}

/// Why reading or writing zones failed. No variant carries a value, so each can be logged as it is.
#[derive(Debug, thiserror::Error)]
pub enum ZonesError {
    #[error("the database refused the query or could not be reached")]
    Database(#[from] sqlx::Error),
    #[error("stored zones could not be read")]
    Corrupt,
    #[error("the suggestion names a threshold its kind doesn't keep")]
    WrongThreshold,
}

#[derive(sqlx::FromRow)]
struct VersionRow {
    kind: String,
    effective_from: String,
    method: String,
    thresholds: String,
    bounds: Option<String>,
    created_at: i64,
    updated_at: i64,
}

impl VersionRow {
    fn into_version(self) -> Result<Version, ZonesError> {
        let kind = ZoneKind::parse(&self.kind).ok_or(ZonesError::Corrupt)?;
        let method = Method::parse(&self.method).ok_or(ZonesError::Corrupt)?;
        let thresholds: Thresholds = serde_json::from_str(&self.thresholds).map_err(|_| ZonesError::Corrupt)?;
        let bounds = match self.bounds {
            Some(json) => Some(serde_json::from_str(&json).map_err(|_| ZonesError::Corrupt)?),
            None => None,
        };
        Ok(Version {
            kind,
            effective_from: self.effective_from,
            setup: Setup { method, thresholds, bounds },
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

#[derive(sqlx::FromRow)]
struct SuggestionRow {
    id: String,
    kind: String,
    threshold: String,
    value: i64,
    source: String,
    detected_on: String,
    basis: String,
    derived: Option<String>,
    created_at: i64,
}

impl SuggestionRow {
    fn into_suggestion(self) -> Result<Suggestion, ZonesError> {
        Ok(Suggestion {
            id: self.id,
            kind: ZoneKind::parse(&self.kind).ok_or(ZonesError::Corrupt)?,
            threshold: ThresholdName::parse(&self.threshold).ok_or(ZonesError::Corrupt)?,
            value: self.value,
            source: ThresholdSource::parse(&self.source).ok_or(ZonesError::Corrupt)?,
            detected_on: self.detected_on,
            basis: serde_json::from_str(&self.basis).map_err(|_| ZonesError::Corrupt)?,
            derived: match self.derived {
                Some(text) => Some(Derived::parse(&text).ok_or(ZonesError::Corrupt)?),
                None => None,
            },
            created_at: self.created_at,
        })
    }
}

/// Plain structs of enums, strings and numbers always serialize.
fn to_json<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".to_owned())
}

/// Saves `user`'s set-up of `kind` from `effective_from` (`YYYY-MM-DD`), replacing a version that starts the same day.
/// The set-up is assumed checked ([`super::check`]).
pub async fn put(
    pool: &AnyPool,
    user: &UserScope,
    kind: ZoneKind,
    effective_from: &str,
    setup: &Setup,
    at: i64,
) -> Result<Version, ZonesError> {
    let mut conn = pool.acquire().await?;
    put_on(&mut conn, user, kind, effective_from, setup, at).await
}

async fn put_on(
    conn: &mut sqlx::AnyConnection,
    user: &UserScope,
    kind: ZoneKind,
    effective_from: &str,
    setup: &Setup,
    at: i64,
) -> Result<Version, ZonesError> {
    let thresholds = to_json(&setup.thresholds);
    let bounds = setup.bounds.as_ref().map(to_json);
    crate::query!(
        "INSERT INTO zone_versions (user_id, kind, effective_from, method, thresholds, bounds, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $7)
         ON CONFLICT (user_id, kind, effective_from) DO UPDATE SET
            method = excluded.method, thresholds = excluded.thresholds, bounds = excluded.bounds,
            updated_at = excluded.updated_at",
        user.user_id(),
        kind.as_str(),
        effective_from,
        setup.method.as_str(),
        thresholds,
        bounds,
        at
    )
    .execute(&mut *conn)
    .await?;
    let row = crate::query_as!(
        VersionRow,
        "SELECT kind, effective_from, method, thresholds, bounds, created_at, updated_at
         FROM zone_versions WHERE user_id = $1 AND kind = $2 AND effective_from = $3",
        user.user_id(),
        kind.as_str(),
        effective_from
    )
    .fetch_one(&mut *conn)
    .await?;
    row.into_version()
}

/// `user`'s version of each kind in effect on `on` (`YYYY-MM-DD`): the latest that starts on or before it. Without
/// `on`, the latest of each kind. A kind the user never set up is left out.
pub async fn in_effect(
    pool: &AnyPool,
    user: &UserScope,
    on: Option<&str>,
) -> Result<BTreeMap<ZoneKind, Version>, ZonesError> {
    let mut conn = pool.acquire().await?;
    in_effect_on(&mut conn, user, on).await
}

async fn in_effect_on(
    conn: &mut sqlx::AnyConnection,
    user: &UserScope,
    on: Option<&str>,
) -> Result<BTreeMap<ZoneKind, Version>, ZonesError> {
    // Dates sort as text; "9999-12-31" is after every real one.
    let on = on.unwrap_or("9999-12-31");
    let rows = crate::query_as!(
        VersionRow,
        "SELECT kind, effective_from, method, thresholds, bounds, created_at, updated_at
         FROM zone_versions WHERE user_id = $1 AND effective_from <= $2
         ORDER BY kind, effective_from",
        user.user_id(),
        on
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut latest = BTreeMap::new();
    for row in rows {
        let version = row.into_version()?;
        // Oldest first, so each kind ends on its latest.
        latest.insert(version.kind, version);
    }
    Ok(latest)
}

/// Every version of `user`'s, by kind and date.
pub async fn list(pool: &AnyPool, user: &UserScope) -> Result<Vec<Version>, ZonesError> {
    let rows = crate::query_as!(
        VersionRow,
        "SELECT kind, effective_from, method, thresholds, bounds, created_at, updated_at
         FROM zone_versions WHERE user_id = $1 ORDER BY kind, effective_from",
        user.user_id()
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(VersionRow::into_version).collect()
}

/// Whether a new max HR, LTHR or FTP from Garmin is suggested to `user` (the default) or ignored.
pub async fn update_from_garmin(pool: &AnyPool, user: &UserScope) -> Result<bool, ZonesError> {
    let mut conn = pool.acquire().await?;
    update_from_garmin_on(&mut conn, user).await
}

async fn update_from_garmin_on(conn: &mut sqlx::AnyConnection, user: &UserScope) -> Result<bool, ZonesError> {
    let stored =
        crate::query_scalar!(i64, "SELECT update_from_garmin FROM zone_preferences WHERE user_id = $1", user.user_id())
            .fetch_optional(&mut *conn)
            .await?;
    Ok(stored.is_none_or(|on| on != 0))
}

/// Sets whether a new max HR, LTHR or FTP from Garmin is suggested to `user`. Turning it off dismisses the pending
/// suggestions from Garmin.
pub async fn set_update_from_garmin(pool: &AnyPool, user: &UserScope, on: bool, at: i64) -> Result<(), ZonesError> {
    let mut tx = pool.begin().await?;
    crate::query!(
        "INSERT INTO zone_preferences (user_id, update_from_garmin, updated_at) VALUES ($1, $2, $3)
         ON CONFLICT (user_id) DO UPDATE SET
            update_from_garmin = excluded.update_from_garmin, updated_at = excluded.updated_at",
        user.user_id(),
        i64::from(on),
        at
    )
    .execute(&mut *tx)
    .await?;
    if !on {
        crate::query!(
            "UPDATE zone_suggestions SET status = $2, decided_at = $3
             WHERE user_id = $1 AND status = $4 AND source = $5",
            user.user_id(),
            Status::Dismissed.as_str(),
            at,
            Status::Pending.as_str(),
            ThresholdSource::Garmin.as_str()
        )
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Proposes a new threshold to `user`, for a job that found one. It is stored unless the kind's latest zones already
/// use the value, the latest suggestion of it from the same source had the value ([`Suggested::AlreadySuggested`]),
/// or it comes from Garmin and the user turned that off; it replaces a pending suggestion for the same kind and
/// threshold.
pub async fn suggest(pool: &AnyPool, user: &UserScope, new: &NewSuggestion, at: i64) -> Result<Suggested, ZonesError> {
    if !new.kind.thresholds().contains(&new.threshold) {
        return Err(ZonesError::WrongThreshold);
    }
    let mut tx = pool.begin().await?;
    if new.source == ThresholdSource::Garmin && !update_from_garmin_on(&mut tx, user).await? {
        return Ok(Suggested::GarminOff);
    }
    let current = in_effect_on(&mut tx, user, None).await?;
    let in_use = current.get(&new.kind).and_then(|v| v.setup.thresholds.get(new.threshold)).map(|t| t.value);
    if in_use == Some(new.value) {
        return Ok(Suggested::Unchanged);
    }
    let last = crate::query_scalar!(
        i64,
        "SELECT value FROM zone_suggestions WHERE user_id = $1 AND kind = $2 AND threshold = $3 AND source = $4
         ORDER BY created_at DESC, id DESC LIMIT 1",
        user.user_id(),
        new.kind.as_str(),
        new.threshold.as_str(),
        new.source.as_str()
    )
    .fetch_optional(&mut *tx)
    .await?;
    if last == Some(new.value) {
        return Ok(Suggested::AlreadySuggested);
    }
    crate::query!(
        "DELETE FROM zone_suggestions WHERE user_id = $1 AND kind = $2 AND threshold = $3 AND status = $4",
        user.user_id(),
        new.kind.as_str(),
        new.threshold.as_str(),
        Status::Pending.as_str()
    )
    .execute(&mut *tx)
    .await?;
    let id = uuid::Uuid::new_v4().to_string();
    let basis = to_json(&new.basis);
    crate::query!(
        "INSERT INTO zone_suggestions
            (id, user_id, kind, threshold, value, source, detected_on, basis, derived, status, created_at, decided_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, NULL)",
        &id,
        user.user_id(),
        new.kind.as_str(),
        new.threshold.as_str(),
        new.value,
        new.source.as_str(),
        &new.detected_on,
        basis,
        new.derived.map(Derived::as_str),
        Status::Pending.as_str(),
        at
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Suggested::Stored(id))
}

/// `user`'s pending suggestions, oldest first.
pub async fn pending(pool: &AnyPool, user: &UserScope) -> Result<Vec<Suggestion>, ZonesError> {
    let rows = crate::query_as!(
        SuggestionRow,
        "SELECT id, kind, threshold, value, source, detected_on, basis, derived, created_at
         FROM zone_suggestions WHERE user_id = $1 AND status = $2 ORDER BY created_at, id",
        user.user_id(),
        Status::Pending.as_str()
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(SuggestionRow::into_suggestion).collect()
}

async fn take_pending(
    conn: &mut sqlx::AnyConnection,
    user: &UserScope,
    id: &str,
    status: Status,
    at: i64,
) -> Result<Option<Suggestion>, ZonesError> {
    let row = crate::query_as!(
        SuggestionRow,
        "SELECT id, kind, threshold, value, source, detected_on, basis, derived, created_at
         FROM zone_suggestions WHERE user_id = $1 AND id = $2 AND status = $3",
        user.user_id(),
        id,
        Status::Pending.as_str()
    )
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row else { return Ok(None) };
    crate::query!(
        "UPDATE zone_suggestions SET status = $3, decided_at = $4 WHERE user_id = $1 AND id = $2",
        user.user_id(),
        id,
        status.as_str(),
        at
    )
    .execute(&mut *conn)
    .await?;
    row.into_suggestion().map(Some)
}

/// Accepts `user`'s pending suggestion `id`: the kind's set-up in effect on `effective_from` (or its default) gets the
/// new threshold, saved as the version from `effective_from`. `None` when the user has no such pending suggestion.
pub async fn accept(
    pool: &AnyPool,
    user: &UserScope,
    id: &str,
    effective_from: &str,
    at: i64,
) -> Result<Option<Version>, ZonesError> {
    let mut tx = pool.begin().await?;
    let Some(suggestion) = take_pending(&mut tx, user, id, Status::Accepted, at).await? else {
        return Ok(None);
    };
    let mut setup = in_effect_on(&mut tx, user, Some(effective_from))
        .await?
        .remove(&suggestion.kind)
        .map_or_else(|| Setup::new(suggestion.kind), |v| v.setup);
    let days = suggestion.derived.and(suggestion.basis.get("days")).map(|d| d.round() as i64);
    let threshold = Threshold {
        derived: suggestion.derived,
        days: days.filter(|d| (1..=super::DERIVED_DAYS_MAX).contains(d)),
        ..Threshold::new(suggestion.value, suggestion.source, Some(suggestion.detected_on))
    };
    setup.thresholds.set(suggestion.threshold, Some(threshold));
    let version = put_on(&mut tx, user, suggestion.kind, effective_from, &setup, at).await?;
    tx.commit().await?;
    Ok(Some(version))
}

/// Dismisses `user`'s pending suggestion `id`. `false` when the user has no such pending suggestion.
pub async fn dismiss(pool: &AnyPool, user: &UserScope, id: &str, at: i64) -> Result<bool, ZonesError> {
    let mut tx = pool.begin().await?;
    let taken = take_pending(&mut tx, user, id, Status::Dismissed, at).await?.is_some();
    tx.commit().await?;
    Ok(taken)
}

/// A suggestion's basis as a JSON object, for the API and the export.
pub fn basis_json(basis: &BTreeMap<String, f64>) -> Value {
    Value::Object(basis.iter().map(|(k, v)| (k.clone(), serde_json::json!(v))).collect::<Map<String, Value>>())
}
