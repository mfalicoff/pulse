//! Fresh, migrated databases for the database tests: one SQLite file per test, and one Postgres database per test when
//! `PULSE_TEST_POSTGRES_URL` names a server. In CI (`CI` set) Postgres is required, so its tests can't be skipped by
//! accident.

#![allow(dead_code)]

pub mod fit_writer;

use std::time::Duration;

use pulse_api::db;
use sqlx::{AnyPool, AssertSqlSafe, Connection};

/// A migrated database that a test owns. Call [`TestDb::close`] at the end to drop it.
pub struct TestDb {
    /// `sqlite` or `postgres`, for assertion messages.
    pub kind: &'static str,
    pub pool: AnyPool,
    cleanup: Cleanup,
}

enum Cleanup {
    Sqlite(tempfile::TempDir),
    Postgres { admin_url: String, name: String },
}

impl TestDb {
    pub async fn close(self) {
        self.pool.close().await;
        match self.cleanup {
            Cleanup::Sqlite(dir) => drop(dir),
            Cleanup::Postgres { admin_url, name } => {
                let mut conn = sqlx::AnyConnection::connect(&admin_url).await.unwrap();
                // `name` is generated here (a UUID), never input.
                sqlx::query(AssertSqlSafe(format!(r#"DROP DATABASE IF EXISTS "{name}" WITH (FORCE)"#)))
                    .execute(&mut conn)
                    .await
                    .unwrap();
            }
        }
    }
}

/// An empty database of each kind this run tests, not yet migrated.
pub async fn empty_databases() -> Vec<TestDb> {
    let mut dbs = vec![empty_sqlite()];
    match std::env::var("PULSE_TEST_POSTGRES_URL").ok().filter(|url| !url.is_empty()) {
        Some(url) => dbs.push(empty_postgres(&url).await),
        None if std::env::var_os("CI").is_some() => {
            panic!("PULSE_TEST_POSTGRES_URL is required in CI: the database tests run on SQLite and on Postgres")
        }
        None => eprintln!("PULSE_TEST_POSTGRES_URL is not set: this test ran on SQLite only"),
    }
    dbs
}

/// A migrated database of each kind this run tests.
pub async fn databases() -> Vec<TestDb> {
    let dbs = empty_databases().await;
    for db in &dbs {
        db::migrate(&db.pool).await.unwrap_or_else(|err| panic!("{}: {err}", db.kind));
    }
    dbs
}

fn empty_sqlite() -> TestDb {
    let dir = tempfile::tempdir().unwrap();
    let url = format!("sqlite://{}?mode=rwc", dir.path().join("pulse.db").display());
    let pool = db::connect_lazy(&url, Duration::from_secs(10)).unwrap();
    TestDb { kind: "sqlite", pool, cleanup: Cleanup::Sqlite(dir) }
}

async fn empty_postgres(admin_url: &str) -> TestDb {
    sqlx::any::install_default_drivers();
    let name = format!("pulse_test_{}", uuid::Uuid::new_v4().simple());
    let mut conn = sqlx::AnyConnection::connect(admin_url)
        .await
        .unwrap_or_else(|_| panic!("cannot connect to PULSE_TEST_POSTGRES_URL"));
    sqlx::query(AssertSqlSafe(format!(r#"CREATE DATABASE "{name}""#))).execute(&mut conn).await.unwrap();
    conn.close().await.unwrap();
    let pool = db::connect_lazy(&with_database(admin_url, &name), Duration::from_secs(10)).unwrap();
    TestDb { kind: "postgres", pool, cleanup: Cleanup::Postgres { admin_url: admin_url.to_owned(), name } }
}

/// `url` with its database name replaced by `name`, keeping any query string.
fn with_database(url: &str, name: &str) -> String {
    let (base, query) = match url.split_once('?') {
        Some((base, query)) => (base, Some(query)),
        None => (url, None),
    };
    let authority_start = base.find("://").map_or(0, |i| i + 3);
    let base = match base[authority_start..].find('/') {
        Some(slash) => &base[..authority_start + slash],
        None => base,
    };
    match query {
        Some(query) => format!("{base}/{name}?{query}"),
        None => format!("{base}/{name}"),
    }
}

#[test]
fn the_database_name_is_replaced() {
    assert_eq!(with_database("postgres://u:p@h:5432/pulse", "t1"), "postgres://u:p@h:5432/t1");
    assert_eq!(with_database("postgres://u@h/pulse?sslmode=disable", "t1"), "postgres://u@h/t1?sslmode=disable");
    assert_eq!(with_database("postgres://u@h", "t1"), "postgres://u@h/t1");
}
