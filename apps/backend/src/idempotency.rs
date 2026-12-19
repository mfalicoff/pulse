//! The `Idempotency-Key` header of the app's writes (`contracts/openapi.yaml`, `IdempotencyKey`), kept per user in
//! `idempotency_keys`.
//!
//! The app's write queue (`apps/mobile/lib/offline/write_queue.dart`) sends each queued write with a random key and
//! retries it after a timeout, when nobody knows whether the first attempt arrived. A write endpoint that takes the
//! header reads it with [`IdempotencyKey::from_headers`] and calls [`claim`] in the transaction of its write: the first
//! time a user sends a key it is recorded and the write goes ahead ([`Claim::New`]); a repeat of a key already applied
//! is not applied again ([`Claim::Repeat`]), and the endpoint answers with the data as it is now. A key sent again with
//! another request is refused ([`Claim::Reused`]).
//!
//! The key, and the request it came with (method and path, never a body), are all that is stored. Keys are kept for
//! [`KEEP_MS`], longer than the queue keeps a write waiting.

use axum::http::HeaderMap;
use sqlx::AnyConnection;

use crate::error::FieldError;
use crate::scope::UserScope;

/// The header's name.
pub const HEADER: &str = "idempotency-key";
/// The longest key accepted, in characters.
pub const MAX_KEY_CHARS: usize = 64;
/// How long a key is remembered: 30 days.
pub const KEEP_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// A checked `Idempotency-Key`: 1 to [`MAX_KEY_CHARS`] letters, digits, `-` or `_` (a UUID, or the queue's hex id).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdempotencyKey(String);

impl IdempotencyKey {
    pub fn parse(text: &str) -> Option<IdempotencyKey> {
        let ok = !text.is_empty()
            && text.len() <= MAX_KEY_CHARS
            && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        ok.then(|| IdempotencyKey(text.to_owned()))
    }

    /// The request's key: `None` without the header, refused when it is malformed or sent twice.
    pub fn from_headers(headers: &HeaderMap) -> Result<Option<IdempotencyKey>, FieldError> {
        let mut values = headers.get_all(HEADER).iter();
        let Some(value) = values.next() else { return Ok(None) };
        let refused = || FieldError::new("Idempotency-Key", "Use 1 to 64 letters, digits, - or _, once.");
        if values.next().is_some() {
            return Err(refused());
        }
        let text = value.to_str().map_err(|_| refused())?;
        IdempotencyKey::parse(text).map(Some).ok_or_else(refused)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// What a key means for the write it came with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Claim {
    /// The user hasn't sent this key: it is recorded, and the write goes ahead.
    New,
    /// The user already sent this key with this request: the write was applied then, so it isn't applied again.
    Repeat,
    /// The user already sent this key with another request.
    Reused,
}

/// Records `key` for `user` with `request` (a method and a path, such as `PUT /api/v1/check-ins/2026-03-02`), on
/// `conn`, which should be the transaction of the write the key came with: if the write fails, the key isn't kept.
/// Keys of `user` older than [`KEEP_MS`] are dropped first.
pub async fn claim(
    conn: &mut AnyConnection,
    user: &UserScope,
    key: &IdempotencyKey,
    request: &str,
    at: i64,
) -> Result<Claim, sqlx::Error> {
    let user_id = user.user_id();
    crate::query!(
        "DELETE FROM idempotency_keys WHERE user_id = $1 AND created_at < $2",
        user_id,
        at.saturating_sub(KEEP_MS)
    )
    .execute(&mut *conn)
    .await?;
    let inserted = crate::query!(
        "INSERT INTO idempotency_keys (user_id, idempotency_key, request, created_at) VALUES ($1, $2, $3, $4)
         ON CONFLICT (user_id, idempotency_key) DO NOTHING",
        user_id,
        key.as_str(),
        request,
        at
    )
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if inserted == 1 {
        return Ok(Claim::New);
    }
    let first = crate::query_scalar!(
        String,
        "SELECT request FROM idempotency_keys WHERE user_id = $1 AND idempotency_key = $2",
        user_id,
        key.as_str()
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(if first == request { Claim::Repeat } else { Claim::Reused })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_short_plain_tokens() {
        assert!(IdempotencyKey::parse("0f1e2d3c4b5a69788796a5b4c3d2e1f0").is_some());
        assert!(IdempotencyKey::parse("6f9619ff-8b86-d011-b42d-00cf4fc964ff").is_some());
        assert!(IdempotencyKey::parse(&"a".repeat(MAX_KEY_CHARS)).is_some());
        for bad in ["", " ", "a b", "key\n", "ключ", "a/b"] {
            assert!(IdempotencyKey::parse(bad).is_none(), "{bad:?}");
        }
        assert!(IdempotencyKey::parse(&"a".repeat(MAX_KEY_CHARS + 1)).is_none());
    }

    #[test]
    fn the_header_is_optional_but_must_be_well_formed_and_single() {
        let mut headers = HeaderMap::new();
        assert_eq!(IdempotencyKey::from_headers(&headers), Ok(None));
        headers.insert(HEADER, "abc-123".parse().unwrap());
        assert_eq!(IdempotencyKey::from_headers(&headers).unwrap().unwrap().as_str(), "abc-123");
        headers.append(HEADER, "abc-456".parse().unwrap());
        assert!(IdempotencyKey::from_headers(&headers).is_err());
        headers.insert(HEADER, "not a key".parse().unwrap());
        let refused = IdempotencyKey::from_headers(&headers).unwrap_err();
        assert_eq!(refused.field, "Idempotency-Key");
        assert!(!refused.message.contains("not a key"));
    }
}
