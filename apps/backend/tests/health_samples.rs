//! `POST /api/v1/health/samples` and the health samples repository, on SQLite and Postgres: idempotent uploads, edits,
//! deletions, the "time unknown" food rule, local dates, rejected samples, and the adaptation rules asked for when a
//! workout arrives or a record goes. Every user and value is invented.

mod common;

use axum::Router;
use axum::http::StatusCode;
use common::{TestDb, call, text};
use pulse_api::health_samples::{self, Kind, StoredSample, Values};
use pulse_api::scope::UserScope;
use serde_json::{Value, json};

/// A signed-up user on a fresh server, with the router and the database.
struct Setup {
    db: TestDb,
    app: Router,
    token: String,
    scope: UserScope,
}

async fn setups() -> Vec<Setup> {
    let mut all = Vec::new();
    for db in common::databases().await {
        let app = common::app(&db.pool);
        let session = common::sign_up(&app, "samples@example.com", None).await;
        let token = text(&session, "access_token");
        let scope = UserScope::system(text(&session["account"], "id"));
        all.push(Setup { db, app, token, scope });
    }
    all
}

impl Setup {
    async fn upload(&self, body: Value) -> Value {
        let (status, result) = call(&self.app, "POST", "/api/v1/health/samples", Some(&self.token), Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{}: {result}", self.db.kind);
        result
    }

    async fn list(&self, kind: Kind) -> Vec<StoredSample> {
        health_samples::list(&self.db.pool, &self.scope, kind, 0, i64::MAX).await.unwrap()
    }
}

fn counts(result: &Value) -> [i64; 4] {
    ["stored", "updated", "unchanged", "deleted"].map(|k| result[k].as_i64().unwrap())
}

fn batch(samples: Vec<Value>, deleted: &[&str]) -> Value {
    json!({ "source": "health_connect", "samples": samples, "deleted_record_ids": deleted })
}

fn food(record_id: &str, start: &str, meal_type: &str, kcal: f64) -> Value {
    json!({
        "record_id": record_id, "kind": "nutrition", "start": start, "utc_offset_min": 0,
        "origin": "com.example.food", "nutrition": { "meal_type": meal_type, "energy_kcal": kcal, "protein_g": 10 },
    })
}

#[tokio::test]
async fn uploads_are_idempotent_and_apply_edits_and_deletions() {
    for s in setups().await {
        let kind = s.db.kind;
        let weight = |kg: f64| {
            json!({
                "record_id": "w-1", "kind": "weight", "start": "2026-03-02T06:15:00Z", "utc_offset_min": 60,
                "weight": { "kg": kg },
            })
        };
        let steps = json!({
            "record_id": "s-1", "kind": "steps", "start": "2026-03-02T08:00:00Z", "end": "2026-03-02T09:00:00Z",
            "utc_offset_min": 60, "steps": { "count": 4321 },
        });

        let first = s.upload(batch(vec![weight(70.5), steps.clone()], &[])).await;
        assert_eq!(counts(&first), [2, 0, 0, 0], "{kind}: {first}");
        assert_eq!(first["rejected"], json!([]), "{kind}");

        // The same batch again changes nothing.
        let again = s.upload(batch(vec![weight(70.5), steps.clone()], &[])).await;
        assert_eq!(counts(&again), [0, 0, 2, 0], "{kind}: {again}");

        // An edited record replaces its row.
        let created_at = s.list(Kind::Weight).await[0].created_at;
        let edited = s.upload(batch(vec![weight(70.0)], &[])).await;
        assert_eq!(counts(&edited), [0, 1, 0, 0], "{kind}: {edited}");
        let weights = s.list(Kind::Weight).await;
        assert_eq!(weights.len(), 1, "{kind}");
        assert_eq!(weights[0].values, Values::Weight(health_samples::Weight { kg: 70.0 }), "{kind}");
        assert_eq!(weights[0].created_at, created_at, "{kind}");
        assert!(weights[0].updated_at >= created_at, "{kind}");

        // A deletion removes the record; an unknown id is ignored.
        let deleted = s.upload(batch(vec![], &["s-1", "never-sent"])).await;
        assert_eq!(counts(&deleted), [0, 0, 0, 1], "{kind}: {deleted}");
        assert!(s.list(Kind::Steps).await.is_empty(), "{kind}");
        assert_eq!(health_samples::count(&s.db.pool, &s.scope).await.unwrap(), 1, "{kind}");

        // The same record id from the other platform is another record.
        let mut other = batch(vec![weight(70.0)], &[]);
        other["source"] = json!("healthkit");
        assert_eq!(counts(&s.upload(other).await), [1, 0, 0, 0], "{kind}");
        let sources: Vec<_> = s.list(Kind::Weight).await.into_iter().map(|w| w.source).collect();
        assert_eq!(sources, [health_samples::Source::HealthConnect, health_samples::Source::Healthkit], "{kind}");

        s.db.close().await;
    }
}

#[tokio::test]
async fn samples_keep_their_offset_and_local_date() {
    for s in setups().await {
        let kind = s.db.kind;
        // 23:30 on 1 March in UTC-5 is 04:30 on 2 March in UTC.
        let late = json!({
            "record_id": "late", "kind": "nutrition", "start": "2026-03-01T23:30:00-05:00", "utc_offset_min": -300,
            "nutrition": { "energy_kcal": 250 },
        });
        s.upload(batch(vec![late], &[])).await;
        let stored = &s.list(Kind::Nutrition).await[0];
        assert_eq!((stored.local_date.as_str(), stored.utc_offset_min), ("2026-03-01", -300), "{kind}");
        assert_eq!(stored.start_at, 1_772_425_800_000, "{kind}: 2026-03-02T04:30:00Z");
        assert!(!stored.time_unknown, "{kind}");
        s.db.close().await;
    }
}

#[tokio::test]
async fn food_stamped_with_one_bulk_sync_time_is_marked_time_unknown() {
    for s in setups().await {
        let kind = s.db.kind;
        let synced = "2026-03-02T21:00:00Z";
        let time_unknown = |samples: &[StoredSample]| -> Vec<(String, bool)> {
            samples.iter().map(|f| (f.record_id.clone(), f.time_unknown)).collect()
        };

        // Several foods of one meal logged together keep their time.
        let meal: Vec<Value> = (0..3).map(|i| food(&format!("lunch-{i}"), synced, "lunch", 100.0)).collect();
        s.upload(batch(meal, &[])).await;
        assert!(s.list(Kind::Nutrition).await.iter().all(|f| !f.time_unknown), "{kind}");

        // A breakfast at the same instant means the day was stamped in bulk: every entry there is marked, and an entry
        // at another time is not.
        let more = vec![
            food("breakfast-0", synced, "breakfast", 300.0),
            food("snack-0", "2026-03-02T15:42:10Z", "snack", 90.0),
        ];
        s.upload(batch(more, &[])).await;
        assert_eq!(
            time_unknown(&s.list(Kind::Nutrition).await),
            [
                ("snack-0".to_owned(), false),
                ("breakfast-0".to_owned(), true),
                ("lunch-0".to_owned(), true),
                ("lunch-1".to_owned(), true),
                ("lunch-2".to_owned(), true),
            ],
            "{kind}"
        );

        // Deleting the breakfast leaves one meal at that instant again.
        s.upload(batch(vec![], &["breakfast-0"])).await;
        assert!(s.list(Kind::Nutrition).await.iter().all(|f| !f.time_unknown), "{kind}");

        // Moving an entry away from the instant (an edit) is decided again too: six entries mark it, five don't.
        let six: Vec<Value> = (3..6).map(|i| food(&format!("lunch-{i}"), synced, "lunch", 50.0)).collect();
        s.upload(batch(six, &[])).await;
        assert!(
            s.list(Kind::Nutrition).await.iter().filter(|f| f.record_id.starts_with("lunch")).all(|f| f.time_unknown)
        );
        s.upload(batch(vec![food("lunch-5", "2026-03-02T12:31:00Z", "lunch", 50.0)], &[])).await;
        assert!(s.list(Kind::Nutrition).await.iter().all(|f| !f.time_unknown), "{kind}");

        s.db.close().await;
    }
}

#[tokio::test]
async fn a_bad_sample_is_rejected_and_the_rest_stored() {
    for s in setups().await {
        let kind = s.db.kind;
        let bad = json!({
            "record_id": "bad-1", "kind": "weight", "start": "2026-03-02T06:15:00Z", "utc_offset_min": 0,
            "weight": { "kg": -3 },
        });
        let result = s.upload(batch(vec![bad, food("ok-1", "2026-03-02T12:00:00Z", "lunch", 500.0)], &[])).await;
        assert_eq!(counts(&result), [1, 0, 0, 0], "{kind}: {result}");
        assert_eq!(
            result["rejected"],
            json!([{ "index": 0, "record_id": "bad-1", "field": "weight.kg", "message": "Use more than 0 and at most 1000." }]),
            "{kind}"
        );
        // The message never quotes the value.
        assert!(!result["rejected"].to_string().contains("-3"), "{kind}");
        assert!(s.list(Kind::Weight).await.is_empty(), "{kind}");
        s.db.close().await;
    }
}

#[tokio::test]
async fn a_wrong_envelope_refuses_the_whole_batch() {
    for s in setups().await {
        let kind = s.db.kind;
        let mut body = batch(vec![food("ok-1", "2026-03-02T12:00:00Z", "lunch", 500.0)], &[""]);
        body["source"] = json!("fitbit");
        let (status, err) = call(&s.app, "POST", "/api/v1/health/samples", Some(&s.token), Some(body)).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::BAD_REQUEST, Some("invalid_request")), "{kind}");
        let fields: Vec<&str> =
            err["fields"].as_array().unwrap().iter().map(|f| f["field"].as_str().unwrap()).collect();
        assert_eq!(fields, ["source", "deleted_record_ids[0]"], "{kind}");
        assert!(s.list(Kind::Nutrition).await.is_empty(), "{kind}: nothing was stored");

        let (status, _) = call(&s.app, "POST", "/api/v1/health/samples", Some(&s.token), Some(json!({}))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}: no source or samples");
        let (status, _) = call(&s.app, "POST", "/api/v1/health/samples", None, Some(batch(vec![], &[]))).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{kind}");
        s.db.close().await;
    }
}

/// Whether the adaptation rules are due for the user now (`plan_adapt`).
async fn adapt_requested(s: &Setup) -> bool {
    let now = pulse_api::db::now_ms();
    let states = pulse_api::jobs::repo::states(&s.db.pool, &s.scope, now).await.unwrap();
    states.iter().any(|j| j.kind == pulse_api::plans::adapt::KIND && j.next_run_at <= now)
}

#[tokio::test]
async fn a_workout_or_a_deletion_asks_for_the_adaptation_rules() {
    for s in setups().await {
        let kind = s.db.kind;
        let weight = json!({
            "record_id": "w-1", "kind": "weight", "start": "2026-03-02T06:15:00Z", "utc_offset_min": 0,
            "weight": { "kg": 70.0 },
        });
        s.upload(batch(vec![weight], &[])).await;
        assert!(!adapt_requested(&s).await, "{kind}: a weight doesn't change the plan");

        let run = json!({
            "record_id": "run-1", "kind": "workout", "start": "2026-03-04T08:00:00Z", "end": "2026-03-04T09:00:00Z",
            "utc_offset_min": 0, "workout": { "activity_type": "running", "title": "Invented run" },
        });
        s.upload(batch(vec![run], &[])).await;
        assert!(adapt_requested(&s).await, "{kind}: a workout may");
        s.db.close().await;
    }
    for s in setups().await {
        let kind = s.db.kind;
        s.upload(batch(vec![], &["never-sent"])).await;
        assert!(!adapt_requested(&s).await, "{kind}: nothing deleted");
        let food = food("f-1", "2026-03-04T08:00:00Z", "breakfast", 400.0);
        s.upload(batch(vec![food], &[])).await;
        s.upload(batch(vec![], &["f-1"])).await;
        assert!(adapt_requested(&s).await, "{kind}: a record deleted may have been a workout");
        s.db.close().await;
    }
}
