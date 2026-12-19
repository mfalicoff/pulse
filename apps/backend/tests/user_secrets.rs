//! Each user's encrypted secrets (`src/user_secrets.rs`) on SQLite and Postgres (`tests/common`). Two invented users,
//! so every case also checks that one never sees, reads or changes the other's secrets. Every secret is invented.

mod common;

use pulse_api::scope::UserScope;
use pulse_api::secret_box::{OpenError, Secret, SecretKind, ServerKey};
use pulse_api::user_secrets::{self, SecretError};

const ALICE_GARMIN: &str = "invented-garmin-key-alice-1234";
const BOB_GARMIN: &str = "invented-garmin-key-bob-5678";
const ALICE_INTERVALS: &str = "invented-intervals-key-alice-abcd";

fn alice() -> UserScope {
    UserScope::system("user-a")
}

fn bob() -> UserScope {
    UserScope::system("user-b")
}

fn key() -> ServerKey {
    ServerKey::from_bytes([42; 32])
}

#[tokio::test]
async fn a_stored_secret_is_shown_by_its_last_4_and_revealed_only_with_the_key() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let k = key();

        let summary =
            user_secrets::put_at(pool, Some(&k), &alice(), SecretKind::Garmin, &format!("  {ALICE_GARMIN}\n"), 1_000)
                .await
                .unwrap();
        assert_eq!(summary.kind, SecretKind::Garmin, "{kind}");
        assert_eq!(summary.last4, "1234", "{kind}");
        assert_eq!((summary.created_at, summary.updated_at), (1_000, 1_000), "{kind}");

        let revealed = user_secrets::reveal(pool, Some(&k), &alice(), SecretKind::Garmin).await.unwrap();
        assert_eq!(revealed, Some(Secret::new(ALICE_GARMIN)), "{kind}");
        assert_eq!(
            user_secrets::reveal(pool, Some(&k), &alice(), SecretKind::IntervalsIcu).await.unwrap(),
            None,
            "{kind}"
        );

        // The row holds the stored format and the last 4, never the secret.
        let (ciphertext, last4): (String, String) =
            sqlx::query_as("SELECT ciphertext, last4 FROM user_secrets WHERE user_id = 'user-a' AND kind = 'garmin'")
                .fetch_one(pool)
                .await
                .unwrap();
        assert!(ciphertext.starts_with(&format!("v1:{}:", k.id())), "{kind}");
        assert!(!ciphertext.contains(ALICE_GARMIN), "{kind}");
        assert_eq!(last4, "1234", "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn storing_again_replaces_the_secret_and_keeps_its_creation_time() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let k = key();
        user_secrets::put_at(pool, Some(&k), &alice(), SecretKind::Garmin, ALICE_GARMIN, 1_000).await.unwrap();
        let summary =
            user_secrets::put_at(pool, Some(&k), &alice(), SecretKind::Garmin, "invented-rotated-key-9999", 2_000)
                .await
                .unwrap();
        assert_eq!(summary.last4, "9999", "{kind}");
        assert_eq!((summary.created_at, summary.updated_at), (1_000, 2_000), "{kind}");
        let revealed = user_secrets::reveal(pool, Some(&k), &alice(), SecretKind::Garmin).await.unwrap();
        assert_eq!(revealed, Some(Secret::new("invented-rotated-key-9999")), "{kind}");
        assert_eq!(user_secrets::list(pool, &alice()).await.unwrap().len(), 1, "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn without_the_server_key_secrets_are_listed_and_deleted_but_never_stored_or_read() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        user_secrets::put(pool, Some(&key()), &alice(), SecretKind::Garmin, ALICE_GARMIN).await.unwrap();

        let err = user_secrets::put(pool, None, &alice(), SecretKind::IntervalsIcu, ALICE_INTERVALS).await.unwrap_err();
        assert!(matches!(err, SecretError::NotConfigured), "{kind}: {err}");
        let err = user_secrets::reveal(pool, None, &alice(), SecretKind::Garmin).await.unwrap_err();
        assert!(matches!(err, SecretError::NotConfigured), "{kind}: {err}");

        let listed = user_secrets::list(pool, &alice()).await.unwrap();
        assert_eq!(listed.iter().map(|s| s.last4.as_str()).collect::<Vec<_>>(), ["1234"], "{kind}");
        assert!(user_secrets::delete(pool, &alice(), SecretKind::Garmin).await.unwrap(), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn another_server_key_cannot_read_a_secret() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        user_secrets::put(pool, Some(&key()), &alice(), SecretKind::Garmin, ALICE_GARMIN).await.unwrap();
        let other = ServerKey::from_bytes([7; 32]);
        let err = user_secrets::reveal(pool, Some(&other), &alice(), SecretKind::Garmin).await.unwrap_err();
        assert!(matches!(err, SecretError::Unreadable(OpenError::OtherKey)), "{kind}: {err}");
        assert!(!err.to_string().contains(ALICE_GARMIN), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn short_long_or_spaced_secrets_are_refused() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let long = "k".repeat(user_secrets::MAX_SECRET_CHARS + 1);
        for value in ["", "   ", "short12", "invented key with spaces", long.as_str()] {
            let err = user_secrets::put(pool, Some(&key()), &alice(), SecretKind::Garmin, value).await.unwrap_err();
            assert!(matches!(err, SecretError::Invalid), "{kind}: {value:?}");
            assert!(value.trim().is_empty() || !err.to_string().contains(value.trim()), "{kind}: {value:?}");
        }
        assert!(user_secrets::list(pool, &alice()).await.unwrap().is_empty(), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn one_user_never_sees_reads_or_deletes_another_users_secrets() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let k = key();
        user_secrets::put(pool, Some(&k), &alice(), SecretKind::Garmin, ALICE_GARMIN).await.unwrap();
        user_secrets::put(pool, Some(&k), &alice(), SecretKind::IntervalsIcu, ALICE_INTERVALS).await.unwrap();
        user_secrets::put(pool, Some(&k), &bob(), SecretKind::Garmin, BOB_GARMIN).await.unwrap();

        let kinds =
            |list: Vec<user_secrets::SecretSummary>| list.into_iter().map(|s| (s.kind, s.last4)).collect::<Vec<_>>();
        assert_eq!(
            kinds(user_secrets::list(pool, &alice()).await.unwrap()),
            [(SecretKind::Garmin, "1234".to_owned()), (SecretKind::IntervalsIcu, "abcd".to_owned())],
            "{kind}"
        );
        assert_eq!(
            kinds(user_secrets::list(pool, &bob()).await.unwrap()),
            [(SecretKind::Garmin, "5678".to_owned())],
            "{kind}"
        );
        assert_eq!(user_secrets::get(pool, &bob(), SecretKind::IntervalsIcu).await.unwrap(), None, "{kind}");
        assert_eq!(
            user_secrets::reveal(pool, Some(&k), &bob(), SecretKind::Garmin).await.unwrap(),
            Some(Secret::new(BOB_GARMIN)),
            "{kind}"
        );
        assert_eq!(
            user_secrets::reveal(pool, Some(&k), &bob(), SecretKind::IntervalsIcu).await.unwrap(),
            None,
            "{kind}"
        );

        // Bob deleting or replacing his own secrets leaves Alice's as they were.
        assert!(!user_secrets::delete(pool, &bob(), SecretKind::IntervalsIcu).await.unwrap(), "{kind}");
        user_secrets::put(pool, Some(&k), &bob(), SecretKind::Garmin, "invented-garmin-key-bob-0000").await.unwrap();
        assert_eq!(user_secrets::delete_all(pool, &bob()).await.unwrap(), 1, "{kind}");
        assert!(user_secrets::list(pool, &bob()).await.unwrap().is_empty(), "{kind}");
        assert_eq!(user_secrets::list(pool, &alice()).await.unwrap().len(), 2, "{kind}");
        assert_eq!(
            user_secrets::reveal(pool, Some(&k), &alice(), SecretKind::Garmin).await.unwrap(),
            Some(Secret::new(ALICE_GARMIN)),
            "{kind}"
        );
        test_db.close().await;
    }
}

#[tokio::test]
async fn a_ciphertext_copied_into_another_users_row_does_not_decrypt() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let k = key();
        user_secrets::put(pool, Some(&k), &alice(), SecretKind::Garmin, ALICE_GARMIN).await.unwrap();
        user_secrets::put(pool, Some(&k), &bob(), SecretKind::Garmin, BOB_GARMIN).await.unwrap();
        user_secrets::put(pool, Some(&k), &bob(), SecretKind::IntervalsIcu, "invented-intervals-key-bob-wxyz")
            .await
            .unwrap();

        // Someone with write access to the database moves Alice's ciphertext into Bob's rows.
        let alice_row: String =
            sqlx::query_scalar("SELECT ciphertext FROM user_secrets WHERE user_id = 'user-a' AND kind = 'garmin'")
                .fetch_one(pool)
                .await
                .unwrap();
        sqlx::query("UPDATE user_secrets SET ciphertext = $1 WHERE user_id = 'user-b'")
            .bind(&alice_row)
            .execute(pool)
            .await
            .unwrap();

        for secret_kind in SecretKind::ALL {
            let err = user_secrets::reveal(pool, Some(&k), &bob(), secret_kind).await.unwrap_err();
            assert!(matches!(err, SecretError::Unreadable(OpenError::Inauthentic)), "{kind} {secret_kind:?}: {err}");
        }
        test_db.close().await;
    }
}
