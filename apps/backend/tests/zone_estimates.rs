//! The zones screen's estimates through the router, on SQLite and Postgres (`src/zones/estimates.rs`): the weight from
//! the phone's weigh-ins and its source, W/kg from the FTP in effect, critical speed from an invented runner's bests in
//! the last 90 days, and what each lacks. Invented users, weigh-ins and runs only.

mod common;

use axum::Router;
use axum::http::StatusCode;
use common::fit_writer::{Activity, Sample, SessionSpec, sport};
use common::{TestUser, TwoUsers, call};
use pulse_api::activity_files;
use serde_json::{Value, json};
use sqlx::AnyPool;

/// 2026-03-04T00:00:00Z.
const DAY_S: i64 = 1_772_582_400;

async fn estimates(app: &Router, user: &TestUser, query: &str) -> Value {
    let (status, zones) = call(app, "GET", &format!("/api/v1/zones{query}"), Some(&user.access_token), None).await;
    assert_eq!(status, StatusCode::OK, "{zones}");
    zones["estimates"].clone()
}

async fn upload(app: &Router, user: &TestUser, samples: Value) {
    let batch = json!({ "source": "health_connect", "samples": samples });
    let (status, result) = call(app, "POST", "/api/v1/health/samples", Some(&user.access_token), Some(batch)).await;
    assert_eq!(status, StatusCode::OK, "{result}");
}

/// A run starting `days_before` 2026-03-04 at 07:00 UTC: `hard_m` metres at `hard_speed` m/s, then 10 minutes at
/// 2.5 m/s.
async fn save_run(pool: &AnyPool, user: &TestUser, id: &str, days_before: i64, hard_m: f64, hard_speed: f64) {
    let hard_s = (hard_m / hard_speed).ceil() as usize;
    let mut distance = 0.0;
    let mut samples = Vec::new();
    for i in 0..hard_s + 600 {
        let speed = if i < hard_s { hard_speed } else { 2.5 };
        samples.push(Sample {
            heart_rate: Some(150),
            speed: Some(speed),
            distance: Some(distance),
            ..Sample::default()
        });
        distance += speed;
    }
    let mut activity = Activity::new(
        DAY_S - days_before * 86_400 + 7 * 3600,
        vec![SessionSpec { sport: sport::RUNNING, samples, laps: vec![] }],
    );
    activity.utc_offset_s = Some(0);
    let files = tempfile::tempdir().unwrap();
    activity_files::save(pool, files.path(), &user.scope(), id, &activity.encode()).await.unwrap();
}

#[tokio::test]
async fn estimates_come_from_the_users_own_weight_ftp_and_runs() {
    for test_db in common::databases().await {
        let kind = test_db.kind;
        let pool = &test_db.pool;
        let app = common::app(pool);
        let TwoUsers { a, b } = common::two_users(&app).await;

        // Nothing yet: each says what it lacks.
        let none = estimates(&app, &a, "?date=2026-03-04").await;
        assert_eq!(none, json!({ "missing": ["weight", "ftp_w", "run_bests"] }), "{kind}");

        upload(
            &app,
            &a,
            json!([
                { "record_id": "w1", "kind": "weight", "start": "2026-03-01T06:00:00Z", "utc_offset_min": 0,
                  "origin": "com.example.scale", "weight": { "kg": 78.0 } },
                { "record_id": "w2", "kind": "weight", "start": "2026-03-03T06:00:00Z", "utc_offset_min": 0,
                  "origin": "com.example.scale", "weight": { "kg": 78.8 } },
            ]),
        )
        .await;
        let ftp = json!({
            "effective_from": "2026-01-01", "method": "coggan",
            "thresholds": { "ftp_w": { "value": 285, "source": "test", "measured_on": "2026-01-01" } },
        });
        let (status, _) = call(&app, "PUT", "/api/v1/zones/power", Some(&a.access_token), Some(ftp)).await;
        assert_eq!(status, StatusCode::OK, "{kind}");
        // Bests over 400 m, 1 km and 5 km on three days, an invented runner at about 4 m/s with 100 m of D′.
        save_run(pool, &a, "run-400", 3, 400.0, 400.0 / 75.0).await;
        save_run(pool, &a, "run-1k", 10, 1000.0, 1000.0 / 225.0).await;
        save_run(pool, &a, "run-5k", 20, 5000.0, 5000.0 / 1225.0).await;
        // Older than 90 days: left out.
        save_run(pool, &a, "run-old", 150, 1000.0, 6.0).await;

        let got = estimates(&app, &a, "?date=2026-03-04").await;
        assert_eq!(
            got["weight"],
            json!({ "kg": 78.4, "measured_on": "2026-03-03", "source": "health_connect", "origin": "com.example.scale" }),
            "{kind}"
        );
        assert_eq!(got["w_per_kg"], json!(3.64), "{kind}");
        assert_eq!(got["missing"], json!([]), "{kind}");
        let cs = &got["critical_speed"];
        let speed = cs["m_per_s"].as_f64().unwrap();
        assert!((3.9..=4.2).contains(&speed), "{kind}: {cs}");
        assert_eq!(cs["days"], json!(90), "{kind}");
        let distances: Vec<f64> =
            cs["efforts"].as_array().unwrap().iter().map(|e| e["distance_m"].as_f64().unwrap()).collect();
        assert_eq!(distances, [400.0, 1000.0, 1609.344, 5000.0], "{kind}");
        assert_eq!(cs["efforts"][1]["local_date"], json!("2026-02-22"), "{kind}: the 1 km best is the newer run's");

        // Before the runs and the weigh-ins: none of them.
        let before = estimates(&app, &a, "?date=2026-02-01").await;
        assert_eq!(before, json!({ "missing": ["weight", "run_bests"] }), "{kind}");

        // The other user sees none of A's.
        assert_eq!(estimates(&app, &b, "").await, json!({ "missing": ["weight", "ftp_w", "run_bests"] }), "{kind}");
        test_db.close().await;
    }
}
