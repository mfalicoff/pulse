//! Each user's secrets for the services Pulse connects to (the Garmin Personal API key, the intervals.icu key), in
//! `user_secrets`, encrypted with the server key ([`crate::secret_box`]).
//!
//! A secret is shown again only by its last 4 characters ([`list`] and [`put`] decrypt nothing and return no secret).
//! [`reveal`] decrypts one for the job that calls the service it belongs to; nothing returned by the API ever carries
//! it, and the account export leaves secrets out. Without a server key ([`crate::config::Config::secret_key`] unset),
//! storing or reading one answers [`SecretError::NotConfigured`]; listing and deleting still work.
//!
//! Every public function takes the [`UserScope`] the secret belongs to, and every query is scoped to it.

use sqlx::AnyPool;

use crate::db;
use crate::scope::UserScope;
use crate::secret_box::{self, OpenError, Secret, SecretKind, ServerKey};

/// The fewest characters a secret may have: with fewer, its last 4 would show most of it.
pub const MIN_SECRET_CHARS: usize = 8;
/// The most characters a secret may have.
pub const MAX_SECRET_CHARS: usize = 512;

/// What is shown of a stored secret: its kind and last 4 characters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretSummary {
    pub kind: SecretKind,
    pub last4: String,
    /// Unix milliseconds, UTC.
    pub created_at: i64,
    pub updated_at: i64,
}

/// Why storing or reading a secret failed. No variant carries the secret, the stored value or the key.
#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    #[error("the server key is not configured")]
    NotConfigured,
    #[error("the secret must be {MIN_SECRET_CHARS} to {MAX_SECRET_CHARS} characters with no spaces")]
    Invalid,
    #[error("the stored secret could not be decrypted: {0}")]
    Unreadable(#[from] OpenError),
    #[error("the stored secret is of an unknown kind")]
    UnknownKind,
    #[error("the database refused the query or could not be reached")]
    Database(#[from] sqlx::Error),
}

#[derive(sqlx::FromRow)]
struct SummaryRow {
    kind: String,
    last4: String,
    created_at: i64,
    updated_at: i64,
}

impl SummaryRow {
    fn into_summary(self) -> Result<SecretSummary, SecretError> {
        let kind = SecretKind::from_name(&self.kind).ok_or(SecretError::UnknownKind)?;
        Ok(SecretSummary { kind, last4: self.last4, created_at: self.created_at, updated_at: self.updated_at })
    }
}

/// Encrypts `value` (surrounding whitespace removed) and stores it as the user's secret of `kind`, replacing any
/// earlier one.
pub async fn put(
    pool: &AnyPool,
    key: Option<&ServerKey>,
    user: &UserScope,
    kind: SecretKind,
    value: &str,
) -> Result<SecretSummary, SecretError> {
    put_at(pool, key, user, kind, value, db::now_ms()).await
}

/// [`put`] with the write time given, so tests can order writes.
pub async fn put_at(
    pool: &AnyPool,
    key: Option<&ServerKey>,
    user: &UserScope,
    kind: SecretKind,
    value: &str,
    at: i64,
) -> Result<SecretSummary, SecretError> {
    let key = key.ok_or(SecretError::NotConfigured)?;
    let secret = validate(value)?;
    let ciphertext = secret_box::seal(key, user, kind, &secret);
    let last4 = secret.last4();
    crate::query!(
        "INSERT INTO user_secrets (user_id, kind, ciphertext, last4, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $5)
         ON CONFLICT (user_id, kind) DO UPDATE
            SET ciphertext = excluded.ciphertext, last4 = excluded.last4, updated_at = excluded.updated_at",
        user.user_id(),
        kind.as_str(),
        ciphertext,
        last4,
        at
    )
    .execute(pool)
    .await?;
    get(pool, user, kind).await?.ok_or(SecretError::UnknownKind)
}

/// The user's secret of `kind`, as shown: its last 4 characters. Decrypts nothing.
pub async fn get(pool: &AnyPool, user: &UserScope, kind: SecretKind) -> Result<Option<SecretSummary>, SecretError> {
    crate::query_as!(
        SummaryRow,
        "SELECT kind, last4, created_at, updated_at FROM user_secrets WHERE user_id = $1 AND kind = $2",
        user.user_id(),
        kind.as_str()
    )
    .fetch_optional(pool)
    .await?
    .map(SummaryRow::into_summary)
    .transpose()
}

/// Every secret the user stored, as shown, by kind. Decrypts nothing.
pub async fn list(pool: &AnyPool, user: &UserScope) -> Result<Vec<SecretSummary>, SecretError> {
    let rows = crate::query_as!(
        SummaryRow,
        "SELECT kind, last4, created_at, updated_at FROM user_secrets WHERE user_id = $1 ORDER BY kind",
        user.user_id()
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(SummaryRow::into_summary).collect()
}

/// The user's secret of `kind` in plain text, for the job that sends it to its service. Never return it from the API
/// or log it.
pub async fn reveal(
    pool: &AnyPool,
    key: Option<&ServerKey>,
    user: &UserScope,
    kind: SecretKind,
) -> Result<Option<Secret>, SecretError> {
    let key = key.ok_or(SecretError::NotConfigured)?;
    let stored = crate::query_scalar!(
        String,
        "SELECT ciphertext FROM user_secrets WHERE user_id = $1 AND kind = $2",
        user.user_id(),
        kind.as_str()
    )
    .fetch_optional(pool)
    .await?;
    stored.map(|stored| secret_box::open(key, user, kind, &stored).map_err(SecretError::from)).transpose()
}

/// Removes the user's secret of `kind`. Returns whether there was one.
pub async fn delete(pool: &AnyPool, user: &UserScope, kind: SecretKind) -> Result<bool, SecretError> {
    let done =
        crate::query!("DELETE FROM user_secrets WHERE user_id = $1 AND kind = $2", user.user_id(), kind.as_str())
            .execute(pool)
            .await?;
    Ok(done.rows_affected() > 0)
}

/// Removes every secret of the user, for the account delete. Returns how many it removed.
pub async fn delete_all(pool: &AnyPool, user: &UserScope) -> Result<u64, SecretError> {
    let done = crate::query!("DELETE FROM user_secrets WHERE user_id = $1", user.user_id()).execute(pool).await?;
    Ok(done.rows_affected())
}

/// `value` (surrounding whitespace removed) as a secret, if [`put`] would take it: [`MIN_SECRET_CHARS`] to
/// [`MAX_SECRET_CHARS`] characters with no spaces. Lets a handler check a key before sending it anywhere.
pub fn validate(value: &str) -> Result<Secret, SecretError> {
    let value = value.trim();
    let chars = value.chars().count();
    if !(MIN_SECRET_CHARS..=MAX_SECRET_CHARS).contains(&chars)
        || value.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(SecretError::Invalid);
    }
    Ok(Secret::new(value))
}
