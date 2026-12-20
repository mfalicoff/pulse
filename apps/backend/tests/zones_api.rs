//! Zones through the router and the repository, on SQLite and Postgres (`src/zones/`): versions by date, so earlier
//! days keep their zones; suggestions accepted, dismissed, replaced and ignored; refused set-ups. Invented users and
//! thresholds only.

mod common;

use axum::Router;
use axum::http::StatusCode;
use common::{TestUser, TwoUsers, call};
use pulse_api::zones::repo::{self as zones, NewSuggestion, Suggested};
use pulse_api::zones::{ThresholdName, ThresholdSource, ZoneKind};
use serde_json::{Value, json};
use sqlx::AnyPool;

fn token(user: &TestUser) -> Option<&str> {
    Some(&user.access_token)
}

async fn put(app: &Router, user: &TestUser, kind: &str, body: Value) -> (StatusCode, Value) {
    call(app, "PUT", &format!("/api/v1/zones/{kind}"), token(user), Some(body)).await
}

/// The zones of `kind` in `user`'s answer to `GET /api/v1/zones` (with `query`).
async fn kind_on(app: &Router, user: &TestUser, query: &str, kind: &str) -> Value {
    let (status, zones) = call(app, "GET", &format!("/api/v1/zones{query}"), token(user), None).await;
    assert_eq!(status, StatusCode::OK, "{zones}");
    zones["kinds"].as_array().unwrap().iter().find(|k| k["kind"] == kind).unwrap().clone()
}

fn lthr(value: i64, from: &str) -> Value {
    json!({
        "effective_from": from, "method": "lthr",
        "thresholds": {
            "lthr_bpm": { "value": value, "source": "garmin", "measured_on": "2026-02-01" },
            "max_hr_bpm": { "value": 191, "source": "manual" },
            "resting_hr_bpm": { "value": 50, "source": "manual" },
        },
    })
}

fn suggestion(kind: ZoneKind, threshold: ThresholdName, value: i64, source: ThresholdSource) -> NewSuggestion {
    NewSuggestion {
        kind,
        threshold,
        value,
        source,
        detected_on: "2026-03-10".to_owned(),
        basis: [("best_5min_w".to_owned(), 331.0)].into(),
    }
}

async fn suggest(pool: &AnyPool, user: &TestUser, new: NewSuggestion) -> Suggested {
    zones::suggest(pool, &user.scope(), &new, 1_772_600_000_000).await.unwrap()
}

#[tokio::test]
async fn versions_keep_earlier_days_zones() {
    for test_db in common::databases().await {
        let kind = test_db.kind;
        let app = common::app(&test_db.pool);
        let TwoUsers { a, .. } = common::two_users(&app).await;

        // Never set up: the default method, and what it needs.
        let none = kind_on(&app, &a, "", "heart_rate_running").await;
        assert_eq!((&none["method"], &none["missing"]), (&json!("lthr"), &json!(["lthr_bpm"])), "{kind}");
        assert!(none.get("zones").is_none() && none.get("effective_from").is_none(), "{kind}: {none}");

        assert!(!common::week_solve_due(&test_db.pool, &a.scope()).await, "{kind}");
        let (status, saved) = put(&app, &a, "heart_rate_running", lthr(172, "2026-01-01")).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {saved}");
        // The planned workouts' targets come from the zones: the weeks ahead are solved again.
        assert!(common::week_solve_due(&test_db.pool, &a.scope()).await, "{kind}");
        assert_eq!(saved["zones"][1], json!({ "number": 2, "low": 146, "high": 154 }), "{kind}");
        assert_eq!(saved["zones"][0], json!({ "number": 1, "high": 145 }), "{kind}");
        assert_eq!(saved["missing"], json!([]), "{kind}");

        // A later version with another method; the day before it keeps the first version.
        let mut hrr = lthr(172, "2026-03-01");
        hrr["method"] = json!("heart_rate_reserve");
        put(&app, &a, "heart_rate_running", hrr).await;
        let before = kind_on(&app, &a, "?date=2026-02-28", "heart_rate_running").await;
        assert_eq!((&before["method"], &before["effective_from"]), (&json!("lthr"), &json!("2026-01-01")), "{kind}");
        let after = kind_on(&app, &a, "?date=2026-03-01", "heart_rate_running").await;
        assert_eq!(after["method"], json!("heart_rate_reserve"), "{kind}");
        assert_eq!(after["zones"][0], json!({ "number": 1, "low": 120, "high": 134 }), "{kind}");
        let latest = kind_on(&app, &a, "", "heart_rate_running").await;
        assert_eq!(latest["effective_from"], json!("2026-03-01"), "{kind}");
        // Before any version, nothing.
        let earlier = kind_on(&app, &a, "?date=2025-12-31", "heart_rate_running").await;
        assert!(earlier.get("effective_from").is_none(), "{kind}: {earlier}");

        // Saving again on the same day replaces that day's version.
        put(&app, &a, "heart_rate_running", lthr(180, "2026-03-01")).await;
        let replaced = kind_on(&app, &a, "", "heart_rate_running").await;
        assert_eq!((&replaced["method"], &replaced["thresholds"]["lthr_bpm"]["value"]), (&json!("lthr"), &json!(180)));
        assert_eq!(zones::list(&test_db.pool, &a.scope()).await.unwrap().len(), 2, "{kind}");

        // Kinds are independent: cycling has its own threshold.
        assert!(kind_on(&app, &a, "", "heart_rate_cycling").await.get("zones").is_none(), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn refused_set_ups_name_their_fields() {
    for test_db in common::databases().await {
        let kind = test_db.kind;
        let app = common::app(&test_db.pool);
        let TwoUsers { a, .. } = common::two_users(&app).await;
        let fields = |err: &Value| -> Vec<String> {
            err["fields"].as_array().unwrap().iter().map(|f| f["field"].as_str().unwrap().to_owned()).collect()
        };
        let body = json!({
            "effective_from": "2999-01-01", "method": "coggan", "bounds": [1, 2, 3, 4],
            "thresholds": { "ftp_w": { "value": 250, "source": "manual" } },
        });
        let (status, err) = put(&app, &a, "heart_rate_other", body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}");
        assert_eq!(fields(&err), ["effective_from", "method", "thresholds.ftp_w", "bounds"], "{kind}");
        let (status, err) = put(&app, &a, "rowing", json!({ "effective_from": "2026-03-01", "method": "x" })).await;
        assert_eq!((status, fields(&err)), (StatusCode::BAD_REQUEST, vec!["kind".into(), "method".into()]), "{kind}");
        let (status, _) = call(&app, "GET", "/api/v1/zones?date=yesterday", token(&a), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn suggestions_change_the_zones_only_when_accepted() {
    for test_db in common::databases().await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let app = common::app(pool);
        let TwoUsers { a, .. } = common::two_users(&app).await;
        let (power, ftp) = (ZoneKind::Power, ThresholdName::FtpW);
        put(&app, &a, "heart_rate_cycling", lthr(165, "2026-01-01")).await;
        let mut hrr = lthr(165, "2026-01-01");
        hrr["method"] = json!("heart_rate_reserve");
        put(&app, &a, "heart_rate_cycling", hrr).await;

        // A threshold the kind doesn't keep is a job's mistake.
        let wrong = suggestion(power, ThresholdName::LthrBpm, 170, ThresholdSource::Garmin);
        assert!(zones::suggest(pool, &a.scope(), &wrong, 0).await.is_err(), "{kind}");

        // A newer suggestion replaces the pending one for the same threshold.
        let Suggested::Stored(first) = suggest(pool, &a, suggestion(power, ftp, 280, ThresholdSource::Workout)).await
        else {
            panic!("{kind}: not stored")
        };
        let Suggested::Stored(second) = suggest(pool, &a, suggestion(power, ftp, 292, ThresholdSource::Workout)).await
        else {
            panic!("{kind}: not stored")
        };
        let (_, all) = call(&app, "GET", "/api/v1/zones", token(&a), None).await;
        assert_eq!(all["suggestions"].as_array().unwrap().len(), 1, "{kind}: {all}");
        assert_eq!(all["suggestions"][0]["id"], json!(second), "{kind}");
        assert_eq!(all["suggestions"][0]["basis"], json!({ "best_5min_w": 331.0 }), "{kind}");
        assert!(all["suggestions"][0].get("current").is_none(), "{kind}: no FTP yet");
        let body = json!({ "effective_from": "2026-03-11" });
        let uri = format!("/api/v1/zone-suggestions/{first}/accept");
        assert_eq!(call(&app, "POST", &uri, token(&a), Some(body.clone())).await.0, StatusCode::NOT_FOUND, "{kind}");
        assert!(kind_on(&app, &a, "", "power").await.get("zones").is_none(), "{kind}: unchanged until accepted");

        // Accepting saves a version from the date with the new threshold, its source and date, and asks for the week
        // solve.
        let later = pulse_api::db::now_ms() + 86_400_000;
        let solved = pulse_api::jobs::repo::RunStatus::Ok;
        pulse_api::jobs::repo::finished(pool, &a.scope(), "week_solve", solved, None, 0, later).await.unwrap();
        assert!(!common::week_solve_due(pool, &a.scope()).await, "{kind}");
        let uri = format!("/api/v1/zone-suggestions/{second}/accept");
        let (status, accepted) = call(&app, "POST", &uri, token(&a), Some(body.clone())).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {accepted}");
        assert!(common::week_solve_due(pool, &a.scope()).await, "{kind}");
        assert_eq!(accepted["effective_from"], json!("2026-03-11"), "{kind}");
        assert_eq!(
            accepted["thresholds"]["ftp_w"],
            json!({ "value": 292, "source": "workout", "measured_on": "2026-03-10" }),
            "{kind}"
        );
        assert_eq!(accepted["zones"].as_array().unwrap().len(), 7, "{kind}");
        assert_eq!(call(&app, "POST", &uri, token(&a), Some(body)).await.0, StatusCode::NOT_FOUND, "{kind}");

        // The value in use isn't suggested again.
        assert_eq!(suggest(pool, &a, suggestion(power, ftp, 292, ThresholdSource::Test)).await, Suggested::Unchanged);

        // Accepting a heart rate threshold keeps the kind's method and its other thresholds.
        let cycling = ZoneKind::HeartRateCycling;
        let Suggested::Stored(max) =
            suggest(pool, &a, suggestion(cycling, ThresholdName::MaxHrBpm, 195, ThresholdSource::Garmin)).await
        else {
            panic!("{kind}: not stored")
        };
        let uri = format!("/api/v1/zone-suggestions/{max}/accept");
        let (_, accepted) = call(&app, "POST", &uri, token(&a), Some(json!({ "effective_from": "2026-03-12" }))).await;
        assert_eq!(accepted["method"], json!("heart_rate_reserve"), "{kind}");
        assert_eq!(accepted["thresholds"]["resting_hr_bpm"]["value"], json!(50), "{kind}");
        assert_eq!(accepted["thresholds"]["max_hr_bpm"]["value"], json!(195), "{kind}");
        let before = kind_on(&app, &a, "?date=2026-03-11", "heart_rate_cycling").await;
        assert_eq!(before["thresholds"]["max_hr_bpm"]["value"], json!(191), "{kind}: earlier days keep theirs");

        // Dismissed: gone, the zones as they were.
        let Suggested::Stored(other) = suggest(pool, &a, suggestion(power, ftp, 300, ThresholdSource::Race)).await
        else {
            panic!("{kind}: not stored")
        };
        let uri = format!("/api/v1/zone-suggestions/{other}/dismiss");
        assert_eq!(call(&app, "POST", &uri, token(&a), None).await.0, StatusCode::NO_CONTENT, "{kind}");
        assert_eq!(call(&app, "POST", &uri, token(&a), None).await.0, StatusCode::NOT_FOUND, "{kind}");
        assert_eq!(kind_on(&app, &a, "", "power").await["thresholds"]["ftp_w"]["value"], json!(292), "{kind}");

        // Garmin off: its pending suggestions are dismissed and new ones ignored; other sources still suggest.
        let pending =
            suggest(pool, &a, suggestion(cycling, ThresholdName::LthrBpm, 170, ThresholdSource::Garmin)).await;
        assert!(matches!(pending, Suggested::Stored(_)), "{kind}");
        let off = json!({ "update_from_garmin": false });
        let (status, saved) = call(&app, "PUT", "/api/v1/zone-preferences", token(&a), Some(off.clone())).await;
        assert_eq!((status, saved), (StatusCode::OK, off), "{kind}");
        let (_, all) = call(&app, "GET", "/api/v1/zones", token(&a), None).await;
        assert_eq!((&all["suggestions"], &all["update_from_garmin"]), (&json!([]), &json!(false)), "{kind}");
        assert_eq!(
            suggest(pool, &a, suggestion(cycling, ThresholdName::LthrBpm, 171, ThresholdSource::Garmin)).await,
            Suggested::GarminOff,
            "{kind}"
        );
        let test = suggest(pool, &a, suggestion(cycling, ThresholdName::LthrBpm, 171, ThresholdSource::Test)).await;
        assert!(matches!(test, Suggested::Stored(_)), "{kind}");
        test_db.close().await;
    }
}
