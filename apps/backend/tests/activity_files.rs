//! The FIT file store (`src/activity_files.rs`) on SQLite and Postgres (`tests/common`), with a temporary files
//! folder. Two invented users, so every case also checks that one never sees the other's files.

mod common;

use std::path::Path;

use common::fit_writer::{Activity, Sample, SessionSpec, sport};
use pulse_api::activity_files::{self, StoreError};
use pulse_api::fit::{FitError, PARSER_VERSION};
use pulse_api::scope::UserScope;

const START: i64 = 1_772_416_800;
fn alice() -> UserScope {
    UserScope::system("user-a")
}

fn bob() -> UserScope {
    UserScope::system("user-b")
}

fn fit_file(seconds: usize, heart_rate: u8) -> Vec<u8> {
    let samples = (0..seconds).map(|_| Sample { heart_rate: Some(heart_rate), ..Sample::default() }).collect();
    let mut activity = Activity::new(START, vec![SessionSpec { sport: sport::RUNNING, samples, laps: vec![] }]);
    activity.utc_offset_s = Some(-5 * 3600);
    activity.encode()
}

/// Every regular file under `dir`, relative to it, sorted.
fn files_under(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                out.push(path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

#[tokio::test]
async fn a_saved_file_is_kept_on_disk_and_read_back_parsed() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let files = tempfile::tempdir().unwrap();
        let bytes = fit_file(30, 140);

        let stored = activity_files::save_at(pool, files.path(), &alice(), "garmin:1", &bytes, 1_000).await.unwrap();
        assert_eq!(stored.activity_id, "garmin:1", "{kind}");
        assert_eq!(stored.file_size, i64::try_from(bytes.len()).unwrap(), "{kind}");
        assert_eq!(stored.parser_version, PARSER_VERSION, "{kind}");
        assert_eq!(stored.created_at, 1_000, "{kind}");
        assert_eq!(stored.parsed.sessions[0].sport, "running", "{kind}");
        assert_eq!(stored.parsed.local_date.as_deref(), Some("2026-03-01"), "{kind}");
        assert_eq!(stored.parsed.streams.heart_rate_bpm.as_ref().unwrap().len(), 30, "{kind}");

        let read = activity_files::get(pool, &alice(), "garmin:1").await.unwrap().unwrap();
        assert_eq!(read, stored, "{kind}");

        let on_disk = files_under(files.path());
        assert_eq!(on_disk.len(), 1, "{kind}: {on_disk:?}");
        assert!(on_disk[0].starts_with("user-a/fit/") && on_disk[0].ends_with(".fit"), "{kind}: {on_disk:?}");
        let raw = activity_files::raw(pool, files.path(), &alice(), "garmin:1").await.unwrap();
        assert_eq!(raw, Some(bytes), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn saving_again_replaces_the_row_and_the_file() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let files = tempfile::tempdir().unwrap();

        activity_files::save_at(pool, files.path(), &alice(), "garmin:1", &fit_file(30, 140), 1_000).await.unwrap();
        let second = fit_file(40, 150);
        let stored = activity_files::save_at(pool, files.path(), &alice(), "garmin:1", &second, 2_000).await.unwrap();

        assert_eq!(stored.created_at, 1_000, "{kind}");
        assert_eq!(stored.updated_at, 2_000, "{kind}");
        assert_eq!(stored.parsed.streams.time_s.len(), 40, "{kind}");
        assert_eq!(activity_files::activity_ids(pool, &alice()).await.unwrap(), ["garmin:1"], "{kind}");
        assert_eq!(files_under(files.path()).len(), 1, "{kind}: the old file is removed");
        assert_eq!(
            activity_files::raw(pool, files.path(), &alice(), "garmin:1").await.unwrap(),
            Some(second),
            "{kind}"
        );
        test_db.close().await;
    }
}

#[tokio::test]
async fn a_file_that_does_not_parse_stores_nothing() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let files = tempfile::tempdir().unwrap();

        let err = activity_files::save(pool, files.path(), &alice(), "garmin:1", b"not a FIT file").await.unwrap_err();
        assert!(matches!(err, StoreError::Fit(FitError::Invalid)), "{kind}: {err:?}");
        assert_eq!(activity_files::get(pool, &alice(), "garmin:1").await.unwrap(), None, "{kind}");
        assert!(files_under(files.path()).is_empty(), "{kind}");

        let err =
            activity_files::save(pool, files.path(), &UserScope::system("../escape"), "garmin:1", &fit_file(5, 120))
                .await;
        assert!(matches!(err, Err(StoreError::InvalidId)), "{kind}");
        assert!(files_under(files.path()).is_empty(), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn one_user_never_sees_another_users_fit_files() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let files = tempfile::tempdir().unwrap();

        // The same activity id for both users: each keeps their own.
        activity_files::save(pool, files.path(), &alice(), "garmin:1", &fit_file(30, 140)).await.unwrap();
        activity_files::save(pool, files.path(), &bob(), "garmin:1", &fit_file(20, 110)).await.unwrap();
        activity_files::save(pool, files.path(), &alice(), "garmin:2", &fit_file(10, 130)).await.unwrap();

        let alices = activity_files::get(pool, &alice(), "garmin:1").await.unwrap().unwrap();
        let bobs = activity_files::get(pool, &bob(), "garmin:1").await.unwrap().unwrap();
        assert_eq!(alices.parsed.streams.time_s.len(), 30, "{kind}");
        assert_eq!(bobs.parsed.streams.time_s.len(), 20, "{kind}");
        assert_eq!(activity_files::get(pool, &bob(), "garmin:2").await.unwrap(), None, "{kind}");
        assert_eq!(activity_files::raw(pool, files.path(), &bob(), "garmin:2").await.unwrap(), None, "{kind}");
        assert_eq!(activity_files::activity_ids(pool, &bob()).await.unwrap(), ["garmin:1"], "{kind}");
        assert!(!activity_files::delete(pool, files.path(), &bob(), "garmin:2").await.unwrap(), "{kind}");
        assert!(activity_files::get(pool, &alice(), "garmin:2").await.unwrap().is_some(), "{kind}");

        // Deleting one user's files leaves the other's.
        assert_eq!(activity_files::delete_all(pool, files.path(), &alice()).await.unwrap(), 2, "{kind}");
        assert!(activity_files::activity_ids(pool, &alice()).await.unwrap().is_empty(), "{kind}");
        assert!(activity_files::get(pool, &bob(), "garmin:1").await.unwrap().is_some(), "{kind}");
        let left = files_under(files.path());
        assert_eq!(left.len(), 1, "{kind}: {left:?}");
        assert!(left[0].starts_with("user-b/"), "{kind}: {left:?}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn deleting_one_activity_removes_its_row_and_file() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let files = tempfile::tempdir().unwrap();
        activity_files::save(pool, files.path(), &alice(), "garmin:1", &fit_file(30, 140)).await.unwrap();

        assert!(activity_files::delete(pool, files.path(), &alice(), "garmin:1").await.unwrap(), "{kind}");
        assert_eq!(activity_files::get(pool, &alice(), "garmin:1").await.unwrap(), None, "{kind}");
        assert!(files_under(files.path()).is_empty(), "{kind}");
        assert!(!activity_files::delete(pool, files.path(), &alice(), "garmin:1").await.unwrap(), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn files_from_an_older_parser_are_parsed_again() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let files = tempfile::tempdir().unwrap();
        activity_files::save(pool, files.path(), &alice(), "garmin:1", &fit_file(30, 140)).await.unwrap();
        activity_files::save(pool, files.path(), &bob(), "garmin:1", &fit_file(30, 140)).await.unwrap();
        for user in [alice(), bob()] {
            sqlx::query("UPDATE activity_fit_files SET parser_version = 0, parsed = '{}' WHERE user_id = $1")
                .bind(user.user_id().to_owned())
                .execute(pool)
                .await
                .unwrap();
        }
        assert!(
            matches!(activity_files::get(pool, &alice(), "garmin:1").await, Err(StoreError::Corrupt)),
            "{kind}: unreadable parsed data is an error, not a panic"
        );

        assert_eq!(activity_files::reparse_outdated(pool, files.path(), &alice()).await.unwrap(), 1, "{kind}");
        let stored = activity_files::get(pool, &alice(), "garmin:1").await.unwrap().unwrap();
        assert_eq!(stored.parser_version, PARSER_VERSION, "{kind}");
        assert_eq!(stored.parsed.streams.time_s.len(), 30, "{kind}");
        assert_eq!(files_under(files.path()).len(), 2, "{kind}");
        assert!(
            matches!(activity_files::get(pool, &bob(), "garmin:1").await, Err(StoreError::Corrupt)),
            "{kind}: only the given user's files are parsed again"
        );
        assert_eq!(activity_files::reparse_outdated(pool, files.path(), &alice()).await.unwrap(), 0, "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn a_file_for_a_user_that_does_not_exist_is_refused_and_not_kept() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let files = tempfile::tempdir().unwrap();
        // The foreign key to `users`: a job writing for an account deleted meanwhile stores nothing.
        let gone = UserScope::system("user-deleted");
        let saved = activity_files::save(pool, files.path(), &gone, "garmin:1", &fit_file(5, 120)).await;
        assert!(matches!(saved, Err(StoreError::Database(_))), "{kind}: {saved:?}");
        assert!(files_under(files.path()).is_empty(), "{kind}: the raw file was removed again");
        test_db.close().await;
    }
}
