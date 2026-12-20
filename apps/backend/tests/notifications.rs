//! Notifications through the router and the repository, on SQLite and Postgres: settings and their defaults, raising
//! once per event and not for a type turned off, pending per device, delivered and opened, quiet hours, the inbox's
//! pages, and a revoked device's deliveries. Every user and notification is invented.

mod common;

use axum::Router;
use axum::http::StatusCode;
use common::{PASSWORD, TestDb, call, text};
use pulse_api::db;
use pulse_api::notifications::{self, Kind, Raise};
use pulse_api::scope::UserScope;
use serde_json::{Value, json};

/// A user signed in on two devices of a fresh server.
struct Setup {
    db: TestDb,
    app: Router,
    phone: String,
    tablet: String,
    tablet_device: String,
    scope: UserScope,
}

async fn setups() -> Vec<Setup> {
    let mut all = Vec::new();
    for db in common::databases().await {
        let app = common::app(&db.pool);
        let email = "notifications@example.com";
        let session = common::sign_up(&app, email, None).await;
        let body = json!({ "email": email, "password": PASSWORD, "device_name": "Test tablet" });
        let (status, tablet) = call(&app, "POST", "/api/v1/auth/sign-in", None, Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{tablet}");
        all.push(Setup {
            phone: text(&session, "access_token"),
            tablet: text(&tablet, "access_token"),
            tablet_device: text(&tablet, "device_id"),
            scope: UserScope::system(text(&session["account"], "id")),
            app,
            db,
        });
    }
    all
}

fn garmin<'a>(event_key: &'a str) -> Raise<'a> {
    Raise { kind: Kind::Garmin, event_key, title: "Invented title", body: "Invented body", target: Some("/connect") }
}

/// Settings with no quiet hours, so the pending list answers whatever the time.
fn no_quiet() -> Value {
    json!({
        "which_routine": true, "morning_recovery": true, "check_in_reminder": true, "check_in_time": "07:30",
        "garmin": true, "quiet_hours": false, "quiet_from": "22:00", "quiet_to": "06:30",
    })
}

impl Setup {
    async fn put_settings(&self, body: Value) -> (StatusCode, Value) {
        call(&self.app, "PUT", "/api/v1/notification-settings", Some(&self.phone), Some(body)).await
    }

    async fn pending(&self, token: &str) -> Value {
        let (status, pending) = call(&self.app, "GET", "/api/v1/notifications/pending", Some(token), None).await;
        assert_eq!(status, StatusCode::OK, "{}: {pending}", self.db.kind);
        pending
    }

    async fn pending_ids(&self, token: &str) -> Vec<String> {
        ids(&self.pending(token).await)
    }

    async fn raise(&self, event_key: &str, at: i64) -> Option<String> {
        notifications::raise(&self.db.pool, &self.scope, &garmin(event_key), at).await.unwrap()
    }
}

fn ids(list: &Value) -> Vec<String> {
    list["notifications"].as_array().unwrap().iter().map(|n| text(n, "id")).collect()
}

#[tokio::test]
async fn settings_start_at_the_defaults_and_are_replaced() {
    for s in setups().await {
        let kind = s.db.kind;
        let (status, defaults) = call(&s.app, "GET", "/api/v1/notification-settings", Some(&s.phone), None).await;
        assert_eq!(status, StatusCode::OK, "{kind}");
        assert_eq!(
            defaults,
            json!({
                "which_routine": true, "morning_recovery": true, "check_in_reminder": true, "check_in_time": "07:30",
                "garmin": true, "quiet_hours": true, "quiet_from": "22:00", "quiet_to": "06:30",
            }),
            "{kind}"
        );
        let mut changed = no_quiet();
        changed["garmin"] = json!(false);
        changed["check_in_time"] = json!("08:05");
        let (status, saved) = s.put_settings(changed.clone()).await;
        assert_eq!((status, &saved), (StatusCode::OK, &changed), "{kind}");
        // Read from the other device: the settings are the account's.
        let (_, read) = call(&s.app, "GET", "/api/v1/notification-settings", Some(&s.tablet), None).await;
        assert_eq!(read, changed, "{kind}");

        let mut bad = no_quiet();
        bad["check_in_time"] = json!("7:30");
        bad["quiet_to"] = json!("24:00");
        let (status, err) = s.put_settings(bad).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}");
        let fields: Vec<_> = err["fields"].as_array().unwrap().iter().map(|f| text(f, "field")).collect();
        assert_eq!(fields, ["check_in_time", "quiet_to"], "{kind}");
        s.db.close().await;
    }
}

#[tokio::test]
async fn an_event_is_raised_once_and_not_when_its_type_is_off() {
    for s in setups().await {
        let kind = s.db.kind;
        let now = db::now_ms();
        let first = s.raise("garmin_key_expiring:1", now).await;
        assert!(first.is_some(), "{kind}");
        assert_eq!(s.raise("garmin_key_expiring:1", now + 1).await, None, "{kind}: the same event again");

        let mut off = no_quiet();
        off["garmin"] = json!(false);
        assert_eq!(s.put_settings(off).await.0, StatusCode::OK, "{kind}");
        assert_eq!(s.raise("garmin_key_expiring:2", now).await, None, "{kind}: turned off");
        // A type turned off stops its waiting notifications being pending, and they come back when it is on again.
        assert!(s.pending_ids(&s.phone).await.is_empty(), "{kind}");
        assert_eq!(s.put_settings(no_quiet()).await.0, StatusCode::OK, "{kind}");
        assert_eq!(s.pending_ids(&s.phone).await, [first.unwrap()], "{kind}");
        s.db.close().await;
    }
}

#[tokio::test]
async fn each_device_shows_a_notification_once_until_it_is_opened() {
    for s in setups().await {
        let kind = s.db.kind;
        assert_eq!(s.put_settings(no_quiet()).await.0, StatusCode::OK, "{kind}");
        let now = db::now_ms();
        s.raise("old", now - 4 * 24 * 3_600_000).await.unwrap();
        let first = s.raise("first", now - 2_000).await.unwrap();
        let second = s.raise("second", now - 1_000).await.unwrap();

        let pending = s.pending(&s.phone).await;
        assert_eq!(ids(&pending), [first.clone(), second.clone()], "{kind}: oldest first, the stale one left out");
        assert_eq!(pending.get("quiet_until"), None, "{kind}");
        let n = &pending["notifications"][0];
        assert_eq!(
            (n["kind"].as_str(), n["title"].as_str(), n["target"].as_str()),
            (Some("garmin"), Some("Invented title"), Some("/connect")),
            "{kind}"
        );
        assert_eq!(n.get("opened_at"), None, "{kind}");

        // The phone showed the first; ids it doesn't have are skipped, and a repeat changes nothing.
        let body = json!({ "ids": [first, "not-a-notification"] });
        for _ in 0..2 {
            let (status, _) =
                call(&s.app, "POST", "/api/v1/notifications/delivered", Some(&s.phone), Some(body.clone())).await;
            assert_eq!(status, StatusCode::NO_CONTENT, "{kind}");
        }
        assert_eq!(s.pending_ids(&s.phone).await, std::slice::from_ref(&second), "{kind}");
        assert_eq!(s.pending_ids(&s.tablet).await, [first.clone(), second.clone()], "{kind}: the tablet hasn't");

        // Opened on the tablet: off every device's list.
        let uri = format!("/api/v1/notifications/{second}/opened");
        let (status, opened) = call(&s.app, "POST", &uri, Some(&s.tablet), None).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {opened}");
        let opened_at = text(&opened, "opened_at");
        let (_, again) = call(&s.app, "POST", &uri, Some(&s.phone), None).await;
        assert_eq!(text(&again, "opened_at"), opened_at, "{kind}: the first time is kept");
        assert!(s.pending_ids(&s.phone).await.is_empty(), "{kind}");
        assert_eq!(s.pending_ids(&s.tablet).await, std::slice::from_ref(&first), "{kind}");

        let (status, _) = call(&s.app, "POST", "/api/v1/notifications/nope/opened", Some(&s.phone), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{kind}");

        let too_many = json!({ "ids": (0..101).map(|i| i.to_string()).collect::<Vec<_>>() });
        let (status, _) = call(&s.app, "POST", "/api/v1/notifications/delivered", Some(&s.phone), Some(too_many)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}");
        s.db.close().await;
    }
}

#[tokio::test]
async fn nothing_is_pending_during_quiet_hours() {
    for s in setups().await {
        let kind = s.db.kind;
        let now = db::now_ms();
        s.raise("waiting", now - 1_000).await.unwrap();
        // Quiet from an hour ago to an hour from now, in UTC.
        let minute = now / 60_000 % 1_440;
        let hhmm = |m: i64| format!("{:02}:{:02}", m.rem_euclid(1_440) / 60, m.rem_euclid(1_440) % 60);
        let mut quiet = no_quiet();
        quiet["quiet_hours"] = json!(true);
        quiet["quiet_from"] = json!(hhmm(minute - 60));
        quiet["quiet_to"] = json!(hhmm(minute + 60));
        assert_eq!(s.put_settings(quiet).await.0, StatusCode::OK, "{kind}");

        let pending = s.pending(&s.phone).await;
        assert!(ids(&pending).is_empty(), "{kind}");
        let until = pulse_api::instant::parse_rfc3339(&text(&pending, "quiet_until")).unwrap();
        assert!(until > now && until <= now + 3_600_000 + 60_000, "{kind}");

        // Three hours east, the quiet hours are over.
        let uri = "/api/v1/notifications/pending?utc_offset_min=180";
        let (status, east) = call(&s.app, "GET", uri, Some(&s.phone), None).await;
        assert_eq!((status, ids(&east).len()), (StatusCode::OK, 1), "{kind}: {east}");

        for bad in ["900", "-841", "abc"] {
            let uri = format!("/api/v1/notifications/pending?utc_offset_min={bad}");
            let (status, _) = call(&s.app, "GET", &uri, Some(&s.phone), None).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}: {bad}");
        }
        s.db.close().await;
    }
}

#[tokio::test]
async fn the_inbox_lists_every_notification_newest_first_in_pages() {
    for s in setups().await {
        let kind = s.db.kind;
        let (_, empty) = call(&s.app, "GET", "/api/v1/notifications", Some(&s.phone), None).await;
        assert_eq!(empty, json!({ "notifications": [] }), "{kind}");

        let now = db::now_ms();
        let mut raised = Vec::new();
        for i in 0..5 {
            raised.push(s.raise(&format!("event-{i}"), now - 10_000 + i).await.unwrap());
        }
        // Over 90 days old: dropped when the next one is raised.
        notifications::raise(&s.db.pool, &s.scope, &garmin("ancient"), now - 91 * 24 * 3_600_000).await.unwrap();
        raised.push(s.raise("event-5", now).await.unwrap());
        raised.reverse();

        let (status, page) = call(&s.app, "GET", "/api/v1/notifications?limit=4", Some(&s.phone), None).await;
        assert_eq!(status, StatusCode::OK, "{kind}");
        assert_eq!(ids(&page), raised[..4], "{kind}");
        let uri = format!("/api/v1/notifications?limit=4&before={}", text(&page, "next_before"));
        let (_, rest) = call(&s.app, "GET", &uri, Some(&s.phone), None).await;
        assert_eq!(ids(&rest), raised[4..], "{kind}");
        assert_eq!(rest.get("next_before"), None, "{kind}");

        for bad in ["limit=0", "limit=101", "limit=x", "before=unknown"] {
            let (status, _) = call(&s.app, "GET", &format!("/api/v1/notifications?{bad}"), Some(&s.phone), None).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}: {bad}");
        }
        s.db.close().await;
    }
}

#[tokio::test]
async fn revoking_a_device_forgets_what_it_showed() {
    for s in setups().await {
        let kind = s.db.kind;
        let id = s.raise("shown", db::now_ms()).await.unwrap();
        let body = json!({ "ids": [id] });
        let (status, _) = call(&s.app, "POST", "/api/v1/notifications/delivered", Some(&s.tablet), Some(body)).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{kind}");
        let uri = format!("/api/v1/devices/{}", s.tablet_device);
        let (status, _) = call(&s.app, "DELETE", &uri, Some(&s.phone), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{kind}");
        let left = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM notification_deliveries")
            .fetch_one(&s.db.pool)
            .await
            .unwrap();
        assert_eq!(left, 0, "{kind}");
        s.db.close().await;
    }
}
