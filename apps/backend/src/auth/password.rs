//! Passwords, hashed with Argon2id (the crate's defaults: 19 MiB, 2 passes, 1 lane, OWASP's minimum) to a PHC string.
//! Hashing is slow on purpose, so it runs on the blocking pool.

use std::sync::LazyLock;

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};

/// A hash no password matches, checked when an email is unknown so sign-in takes as long either way.
static DUMMY_HASH: LazyLock<Option<String>> = LazyLock::new(|| hash_now(&crate::auth::tokens::new_token()));

/// The Argon2id PHC string of `password`, with a random salt. `None` only if the hasher fails.
pub async fn hash(password: String) -> Option<String> {
    tokio::task::spawn_blocking(move || hash_now(&password)).await.ok().flatten()
}

/// Whether `password` matches `stored`, a PHC string. With no stored hash (an unknown email), checks a dummy one and
/// answers `false`.
pub async fn verify(password: String, stored: Option<String>) -> bool {
    tokio::task::spawn_blocking(move || match stored {
        Some(stored) => verify_now(&password, &stored),
        None => {
            if let Some(dummy) = DUMMY_HASH.as_deref() {
                verify_now(&password, dummy);
            }
            false
        }
    })
    .await
    .unwrap_or(false)
}

fn hash_now(password: &str) -> Option<String> {
    Argon2::default().hash_password(password.as_bytes()).ok().map(|h| h.to_string())
}

fn verify_now(password: &str, stored: &str) -> bool {
    PasswordHash::new(stored)
        .is_ok_and(|parsed| Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_password_verifies_against_its_own_hash_only() {
        let stored = hash("correct horse battery".to_owned()).await.unwrap();
        assert!(stored.starts_with("$argon2id$v=19$"), "{stored}");
        assert!(!stored.contains("correct horse"));
        assert!(verify("correct horse battery".to_owned(), Some(stored.clone())).await);
        assert!(!verify("wrong horse battery".to_owned(), Some(stored.clone())).await);
        assert_ne!(hash("correct horse battery".to_owned()).await.unwrap(), stored, "a new salt each time");
    }

    #[tokio::test]
    async fn an_unknown_account_or_a_broken_hash_never_verifies() {
        assert!(!verify("anything".to_owned(), None).await);
        assert!(!verify("anything".to_owned(), Some("not a phc string".to_owned())).await);
    }
}
