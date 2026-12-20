//! Fresh, migrated databases for the database tests: one SQLite file per test, and one Postgres database per test when
//! `PULSE_TEST_POSTGRES_URL` names a server. In CI (`CI` set) Postgres is required, so its tests can't be skipped by
//! accident.

#![allow(dead_code)]

pub mod fake_garmin;
pub mod fit_writer;
pub mod fixtures;
pub mod rust_sql;
pub mod workouts;
pub mod xlsx;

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

/// [`databases`], each with an account for every id of `user_ids` (an invented email, no usable password), for the
/// repository tests whose rows need their user to exist.
pub async fn databases_with_users(user_ids: &[&str]) -> Vec<TestDb> {
    let dbs = databases().await;
    for db in &dbs {
        for id in user_ids {
            sqlx::query("INSERT INTO users (id, email, password_hash, is_admin, created_at) VALUES ($1, $2, $3, 0, 0)")
                .bind(*id)
                .bind(format!("{id}@example.com"))
                .bind("not-a-hash")
                .execute(&db.pool)
                .await
                .unwrap_or_else(|err| panic!("{}: {err}", db.kind));
        }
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

/// The router on `pool`, for HTTP tests that need a database. The planner address is never called. No endpoint these
/// tests call stores a file, so the files folder is a shared one in the temporary folder: the account export writes
/// only an unnamed temporary file there, and the account delete removes only the deleted user's own folder.
pub fn app(pool: &AnyPool) -> axum::Router {
    app_with_limits(pool, Default::default())
}

/// [`app`], with these limits on sign-up, sign-in and refresh.
pub fn app_with_limits(pool: &AnyPool, limits: pulse_api::auth::limits::AuthLimits) -> axum::Router {
    pulse_api::app::router(pulse_api::app::AppState {
        db: pool.clone(),
        http: reqwest::Client::new(),
        planner: pulse_api::planner::Planner::new("http://127.0.0.1:9").unwrap(),
        ready_timeout: Duration::from_millis(500),
        files_dir: std::env::temp_dir().join("pulse-test-files-unused"),
        secret_key: None,
        garmin: pulse_api::garmin::Garmin::new("http://127.0.0.1:9").unwrap(),
        intervals_url: "http://127.0.0.1:9".into(),
        auth_limiter: pulse_api::auth::limits::AuthLimiter::new(limits),
    })
}

/// Sends one request through `app`, with `Authorization: Bearer <token>` when a token is given. Returns the status and
/// the JSON body (`Null` when empty).
pub async fn call(
    app: &axum::Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<serde_json::Value>,
) -> (axum::http::StatusCode, serde_json::Value) {
    call_with(app, method, uri, token, &[], body).await
}

/// [`call`], with extra request headers.
pub async fn call_with(
    app: &axum::Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    headers: &[(&str, &str)],
    body: Option<serde_json::Value>,
) -> (axum::http::StatusCode, serde_json::Value) {
    use axum::body::Body;
    use axum::http::{Request, header};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    let mut req = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    for (name, value) in headers {
        req = req.header(*name, *value);
    }
    let req = match body {
        Some(body) => req
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(serde_json::to_vec(&body).unwrap()))
            .unwrap(),
        None => req.body(Body::empty()).unwrap(),
    };
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    // A download (not JSON) reads as its size, so a test can still check its status.
    let body = if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or_else(|_| serde_json::json!({ "binary_bytes": bytes.len() }))
    };
    (status, body)
}

/// Signs up `email` (an invented address) with a fixed invented password, with `invite` when given. Returns the
/// session body; panics unless the server created the account.
pub async fn sign_up(app: &axum::Router, email: &str, invite: Option<&str>) -> serde_json::Value {
    let mut body = serde_json::json!({ "email": email, "password": PASSWORD, "device_name": "Test phone" });
    if let Some(code) = invite {
        body["invite_code"] = code.into();
    }
    let (status, session) = call(app, "POST", "/api/v1/auth/register", None, Some(body)).await;
    assert_eq!(status, axum::http::StatusCode::CREATED, "{session}");
    session
}

/// A new invite code from the admin whose access token is `admin_token`.
pub async fn invite(app: &axum::Router, admin_token: &str) -> String {
    let (status, invite) = call(app, "POST", "/api/v1/admin/invites", Some(admin_token), None).await;
    assert_eq!(status, axum::http::StatusCode::CREATED, "{invite}");
    invite["code"].as_str().unwrap().to_owned()
}

/// The password every test account uses. Invented.
pub const PASSWORD: &str = "invented-password-1";

/// A string field of a JSON body.
pub fn text(body: &serde_json::Value, key: &str) -> String {
    body[key].as_str().unwrap_or_else(|| panic!("no {key} in {body}")).to_owned()
}

/// One invented user of the isolation harness, signed in on one device.
#[derive(Debug, Clone)]
pub struct TestUser {
    pub email: String,
    pub user_id: String,
    pub device_id: String,
    pub access_token: String,
    pub refresh_token: String,
    /// The `account` of the session body.
    pub account: serde_json::Value,
}

impl TestUser {
    fn from_session(email: &str, session: &serde_json::Value) -> Self {
        TestUser {
            email: email.to_owned(),
            user_id: text(&session["account"], "id"),
            device_id: text(session, "device_id"),
            access_token: text(session, "access_token"),
            refresh_token: text(session, "refresh_token"),
            account: session["account"].clone(),
        }
    }

    /// The user's repository scope, to seed their data straight through the repositories.
    pub fn scope(&self) -> pulse_api::scope::UserScope {
        pulse_api::scope::UserScope::system(self.user_id.clone())
    }
}

/// The two users of every isolation case on one server: `a` is the admin (the first account), `b` a member `a`
/// invited. Seed each one's data, then check that neither sees nor changes the other's, and that being the admin
/// shows `a` nothing of `b`'s.
#[derive(Debug, Clone)]
pub struct TwoUsers {
    pub a: TestUser,
    pub b: TestUser,
}

/// Signs up the two users of [`TwoUsers`] on an empty server.
pub async fn two_users(app: &axum::Router) -> TwoUsers {
    let (email_a, email_b) = ("user-a@example.com", "user-b@example.com");
    let a = sign_up(app, email_a, None).await;
    let code = invite(app, &text(&a, "access_token")).await;
    let b = sign_up(app, email_b, Some(&code)).await;
    TwoUsers { a: TestUser::from_session(email_a, &a), b: TestUser::from_session(email_b, &b) }
}

/// Whether the week solve (`week_solve`) is due now for `user`: something asked for the weeks ahead to be solved again.
pub async fn week_solve_due(pool: &sqlx::AnyPool, user: &pulse_api::scope::UserScope) -> bool {
    let due = pulse_api::jobs::repo::due(pool, "week_solve", pulse_api::db::now_ms(), 1_000).await.unwrap();
    due.iter().any(|d| d.user.user_id() == user.user_id())
}
