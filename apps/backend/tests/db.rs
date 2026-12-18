//! The migrations and the repositories, on SQLite and on Postgres (`tests/common`).

mod common;

use pulse_api::db;
use pulse_api::server_settings;

#[tokio::test]
async fn every_migration_applies_and_a_second_run_changes_nothing() {
    for test_db in common::empty_databases().await {
        let kind = test_db.kind;
        db::migrate(&test_db.pool).await.unwrap_or_else(|err| panic!("{kind}: {err}"));
        db::migrate(&test_db.pool).await.unwrap_or_else(|err| panic!("{kind}, second run: {err}"));

        // `success` is a BOOLEAN, which the Any driver can't read from SQLite, so it is only filtered on.
        let applied: Vec<i64> =
            sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success ORDER BY version")
                .fetch_all(&test_db.pool)
                .await
                .unwrap();
        let embedded: Vec<i64> = db::MIGRATOR.iter().map(|m| m.version).collect();
        assert_eq!(applied, embedded, "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn migration_versions_are_unique_and_named() {
    let mut versions: Vec<i64> = db::MIGRATOR.iter().map(|m| m.version).collect();
    let count = versions.len();
    versions.dedup();
    assert_eq!(versions.len(), count, "two migrations share a version");
    for migration in db::MIGRATOR.iter() {
        assert!(!migration.description.is_empty(), "migration {} has no description", migration.version);
    }
}

#[tokio::test]
async fn a_setting_is_missing_until_written() {
    for test_db in common::databases().await {
        let pool = &test_db.pool;
        assert_eq!(server_settings::get(pool, "instance_name").await.unwrap(), None, "{}", test_db.kind);
        assert_eq!(server_settings::count(pool).await.unwrap(), 0, "{}", test_db.kind);
        test_db.close().await;
    }
}

#[tokio::test]
async fn writing_a_setting_twice_keeps_one_row_with_the_last_value() {
    for test_db in common::databases().await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        server_settings::set_at(pool, "instance_name", "first", 1_000).await.unwrap();
        server_settings::set_at(pool, "instance_name", "second", 2_000).await.unwrap();

        let setting = server_settings::get(pool, "instance_name").await.unwrap().unwrap();
        assert_eq!(setting.value, "second", "{kind}");
        assert_eq!(setting.updated_at, 2_000, "{kind}");
        assert_eq!(server_settings::count(pool).await.unwrap(), 1, "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn settings_are_kept_apart_by_key_and_deleted_one_by_one() {
    for test_db in common::databases().await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        server_settings::set(pool, "a", "1").await.unwrap();
        server_settings::set(pool, "b", "2").await.unwrap();

        assert!(server_settings::delete(pool, "a").await.unwrap(), "{kind}");
        assert!(!server_settings::delete(pool, "a").await.unwrap(), "{kind}");
        assert_eq!(server_settings::get(pool, "a").await.unwrap(), None, "{kind}");
        assert_eq!(server_settings::get(pool, "b").await.unwrap().unwrap().value, "2", "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn timestamps_round_trip_as_utc_milliseconds() {
    for test_db in common::databases().await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        // Past 2038 and past what a 32-bit column holds, so a narrower type on either database fails here.
        let far = 4_102_444_800_123_i64;
        server_settings::set_at(pool, "k", "v", far).await.unwrap();
        assert_eq!(server_settings::get(pool, "k").await.unwrap().unwrap().updated_at, far, "{kind}");

        let before = db::now_ms();
        server_settings::set(pool, "k", "v").await.unwrap();
        let written = server_settings::get(pool, "k").await.unwrap().unwrap().updated_at;
        assert!(written >= before && written <= db::now_ms(), "{kind}");
        test_db.close().await;
    }
}
