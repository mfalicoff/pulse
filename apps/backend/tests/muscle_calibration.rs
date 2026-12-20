//! The muscle calibration (`src/muscle_calibration.rs`) on SQLite and Postgres, with two invented users: a sore check-in
//! after a leg session raises the quads' half-life once, the day's muscle readiness uses it, the other user's
//! half-lives stay untouched, and saving a sore check-in asks for a run. Every value is invented.

mod common;

use axum::Router;
use axum::http::StatusCode;
use chrono::{NaiveDate, TimeDelta};
use common::{TestUser, call};
use pulse_api::days::{self, Model};
use pulse_api::exercises::Muscle;
use pulse_api::jobs::repo as jobs;
use pulse_api::macrofactor::Zone;
use pulse_api::muscle_calibration::{self, KIND};
use pulse_api::muscle_readiness as mr;
use pulse_api::scope::UserScope;
use serde_json::{Value, json};

/// The check-in's day; the leg session is two days before it.
const DATE: &str = "2026-03-04";
const HOUR: i64 = 3_600_000;

fn date() -> NaiveDate {
    NaiveDate::parse_from_str(DATE, "%Y-%m-%d").unwrap()
}

/// The morning after the check-in's day, 08:00 UTC.
fn next_morning() -> i64 {
    (date() + TimeDelta::days(1)).and_hms_opt(8, 0, 0).unwrap().and_utc().timestamp_millis()
}

/// A leg routine and a strength session from the phone titled with it, two days before [`DATE`] (UTC+1).
async fn seed_legs(app: &Router, user: &TestUser) {
    let legs = json!({ "name": "Invented Legs", "exercises": [
        { "name": "Back Squat", "sets": 4, "reps_min": 5, "reps_max": 6 } ] });
    let (status, body) = call(app, "POST", "/api/v1/routines", Some(&user.access_token), Some(legs)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let batch = json!({ "source": "health_connect", "samples": [
        { "record_id": "lift-legs", "kind": "workout", "start": "2026-03-02T17:00:00Z", "end": "2026-03-02T17:50:00Z",
          "utc_offset_min": 60, "workout": { "activity_type": "strength_training", "title": "Invented Legs" } } ] });
    let (status, body) = call(app, "POST", "/api/v1/health/samples", Some(&user.access_token), Some(batch)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

async fn check_in(app: &Router, user: &TestUser, day: &str, soreness: Value) {
    let body = json!({ "utc_offset_min": 60, "soreness": soreness, "ill": false });
    let uri = format!("/api/v1/check-ins/{day}");
    let (status, body) = call(app, "PUT", &uri, Some(&user.access_token), Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

/// The quads' readiness at the end of [`DATE`], as the day's scores compute it.
async fn quads(pool: &sqlx::AnyPool, scope: &UserScope) -> (f64, Option<f64>) {
    let zone = Zone::fixed(60).unwrap();
    let inputs = days::load(pool, scope, date(), zone, next_morning()).await.unwrap();
    let model = Model::new(&inputs);
    let sets = mr::work_sets(&model.strength_sessions(), &inputs.resolver);
    let r = model.muscles(&sets, &model.cardio());
    let q = r.muscles.iter().find(|m| m.muscle == Muscle::Quads).unwrap();
    (q.readiness, inputs.half_life_factors.get(&Muscle::Quads).copied())
}

#[tokio::test]
async fn a_sore_check_in_after_training_raises_that_users_half_life_once() {
    for db in common::databases().await {
        let (pool, kind) = (&db.pool, db.kind);
        let app = common::app(pool);
        let users = common::two_users(&app).await;
        let (a, b) = (&users.a, &users.b);
        seed_legs(&app, a).await;
        seed_legs(&app, b).await;
        let (before, factor) = quads(pool, &a.scope()).await;
        assert_eq!(factor, None, "{kind}");
        assert!(before >= days::READY, "{kind}: two days on, the model says the quads are ready: {before}");

        // A sore check-in for the quads, and only light elsewhere; B reports nothing sore.
        check_in(&app, a, DATE, json!({ "quads": "sore", "back": "light" })).await;
        check_in(&app, b, DATE, json!({ "quads": "light" })).await;
        let due = |user: &TestUser| {
            let scope = user.scope();
            async move {
                jobs::states(pool, &scope, next_morning())
                    .await
                    .unwrap()
                    .into_iter()
                    .any(|s| s.kind == KIND && s.next_run_at <= pulse_api::db::now_ms())
            }
        };
        assert!(due(a).await, "{kind}: a sore check-in asks for a run now");
        assert!(!due(b).await, "{kind}: a light one doesn't");

        let report = muscle_calibration::calibrate(pool, &a.scope(), next_morning()).await.unwrap();
        assert_eq!(report.sore_check_ins, 1, "{kind}");
        assert_eq!(report.raised.len(), 1, "{kind}: {report:?}");
        let (muscle, on, factor) = report.raised[0];
        assert_eq!((muscle, on), (Muscle::Quads, date()), "{kind}");
        assert!((factor - 1.1).abs() < 1e-12, "{kind}");

        // The day's scores use it: the quads keep more fatigue.
        let (after, factor) = quads(pool, &a.scope()).await;
        assert!(factor.is_some_and(|f| (f - 1.1).abs() < 1e-12), "{kind}: {factor:?}");
        assert!(after < before, "{kind}: {after} < {before}");

        // The same check-in never raises it again.
        let again = muscle_calibration::calibrate(pool, &a.scope(), next_morning() + HOUR).await.unwrap();
        assert!(again.raised.is_empty(), "{kind}: {again:?}");

        // The other user's half-lives are their own: nothing sore, nothing to do, nothing learned.
        let other = muscle_calibration::calibrate(pool, &b.scope(), next_morning()).await.unwrap();
        assert_eq!((other.sore_check_ins, other.raised.len()), (0, 0), "{kind}");
        assert!(muscle_calibration::list(pool, &b.scope()).await.unwrap().is_empty(), "{kind}");
        assert_eq!(muscle_calibration::list(pool, &a.scope()).await.unwrap().len(), 1, "{kind}");
        db.close().await;
    }
}

#[tokio::test]
async fn soreness_without_recent_training_or_while_not_ready_learns_nothing() {
    for db in common::databases().await {
        let (pool, kind) = (&db.pool, db.kind);
        let app = common::app(pool);
        let users = common::two_users(&app).await;
        let (a, b) = (&users.a, &users.b);

        // A: sore quads with no training at all.
        check_in(&app, a, DATE, json!({ "quads": "very" })).await;
        let report = muscle_calibration::calibrate(pool, &a.scope(), next_morning()).await.unwrap();
        assert_eq!((report.sore_check_ins, report.raised.len()), (1, 0), "{kind}");

        // B: sore the evening of the session: the quads aren't ready yet, so the model already agrees.
        seed_legs(&app, b).await;
        check_in(&app, b, "2026-03-02", json!({ "quads": "sore" })).await;
        let morning = date().and_hms_opt(8, 0, 0).unwrap().and_utc().timestamp_millis() - 2 * 24 * HOUR + 14 * HOUR;
        let report = muscle_calibration::calibrate(pool, &b.scope(), morning).await.unwrap();
        assert_eq!((report.sore_check_ins, report.raised.len()), (1, 0), "{kind}: {report:?}");
        assert!(muscle_calibration::list(pool, &b.scope()).await.unwrap().is_empty(), "{kind}");
        db.close().await;
    }
}
