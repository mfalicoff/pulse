//! Server-wide settings: one text value per key, in `server_settings`. Nothing here belongs to a user, so these
//! queries take no user; user data goes through the user-scoped repositories instead.

use sqlx::AnyPool;

use crate::db;

/// One stored setting.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ServerSetting {
    pub key: String,
    pub value: String,
    /// When it was last written, in Unix milliseconds (UTC).
    pub updated_at: i64,
}

/// The setting `key`, if it was ever written.
pub async fn get(pool: &AnyPool, key: &str) -> Result<Option<ServerSetting>, sqlx::Error> {
    crate::query_as!(ServerSetting, "SELECT key, value, updated_at FROM server_settings WHERE key = $1", key)
        .fetch_optional(pool)
        .await
}

/// Writes `value` under `key`, replacing what was there.
pub async fn set(pool: &AnyPool, key: &str, value: &str) -> Result<(), sqlx::Error> {
    set_at(pool, key, value, db::now_ms()).await
}

/// [`set`] with the write time given, so tests can order writes.
pub async fn set_at(pool: &AnyPool, key: &str, value: &str, at: i64) -> Result<(), sqlx::Error> {
    crate::query!(
        "INSERT INTO server_settings (key, value, updated_at) VALUES ($1, $2, $3)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        key,
        value,
        at
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Removes `key`. Returns whether it existed.
pub async fn delete(pool: &AnyPool, key: &str) -> Result<bool, sqlx::Error> {
    let done = crate::query!("DELETE FROM server_settings WHERE key = $1", key).execute(pool).await?;
    Ok(done.rows_affected() > 0)
}

/// How many settings are stored.
pub async fn count(pool: &AnyPool) -> Result<i64, sqlx::Error> {
    crate::query_scalar!(i64, r#"SELECT count(*) AS "count!" FROM server_settings"#).fetch_one(pool).await
}
