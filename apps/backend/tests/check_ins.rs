//! `/api/v1/check-ins` and the `Idempotency-Key` of writes, on SQLite and Postgres: saving and replacing a day,
//! answers left out, the cycle part, refused fields, ranges, and a retried write applied once. Every user and answer
//! is invented.

mod common;

use axum::Router;
use axum::http::StatusCode;
use common::{TestDb, call, call_with, text};
use pulse_api::check_ins;
use pulse_api::idempotency::{self, Claim, IdempotencyKey, KEEP_MS};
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
        let session = common::sign_up(&app, "checkins@example.com", None).await;
        let token = text(&session, "access_token");
        let scope = UserScope::system(text(&session["account"], "id"));
        all.push(Setup { db, app, token, scope });
    }
    all
}

impl Setup {
    async fn put(&self, date: &str, key: Option<&str>, body: Value) -> (StatusCode, Value) {
        let headers: Vec<(&str, &str)> = key.map(|k| ("Idempotency-Key", k)).into_iter().collect();
        let uri = format!("/api/v1/check-ins/{date}");
        call_with(&self.app, "PUT", &uri, Some(&self.token), &headers, Some(body)).await
    }

    async fn saved(&self, date: &str, key: Option<&str>, body: Value) -> Value {
        let (status, saved) = self.put(date, key, body).await;
        assert_eq!(status, StatusCode::OK, "{}: {saved}", self.db.kind);
        saved
    }

    async fn get(&self, date: &str) -> (StatusCode, Value) {
        call(&self.app, "GET", &format!("/api/v1/check-ins/{date}"), Some(&self.token), None).await
    }

    async fn list(&self, from: &str, to: &str) -> (StatusCode, Value) {
        call(&self.app, "GET", &format!("/api/v1/check-ins?from={from}&to={to}"), Some(&self.token), None).await
    }
}

/// The refused fields of an `invalid_request` answer.
fn refused(status: StatusCode, err: &Value) -> Vec<String> {
    assert_eq!((status, err["code"].as_str()), (StatusCode::BAD_REQUEST, Some("invalid_request")), "{err}");
    err["fields"].as_array().unwrap().iter().map(|f| f["field"].as_str().unwrap().to_owned()).collect()
}

fn sore_legs() -> Value {
    json!({
        "utc_offset_min": 60,
        "soreness": { "quads": "sore", "hamstrings": "light", "glutes": "none", "calves": "none", "back": "light",
                      "chest_arms": "none" },
        "energy": 4,
        "alcohol_drinks": 0,
        "ill": false,
    })
}

#[tokio::test]
async fn a_day_is_saved_read_and_replaced() {
    for s in setups().await {
        let kind = s.db.kind;
        let saved = s.saved("2026-03-02", None, sore_legs()).await;
        assert_eq!(saved["date"], "2026-03-02", "{kind}");
        assert_eq!(saved["soreness"]["quads"], "sore", "{kind}");
        assert_eq!((&saved["energy"], &saved["alcohol_drinks"], &saved["ill"]), (&json!(4), &json!(0), &json!(false)));
        assert!(saved.get("cycle").is_none(), "{kind}: {saved}");
        let (status, read) = s.get("2026-03-02").await;
        assert_eq!((status, &read), (StatusCode::OK, &saved), "{kind}");

        // Saving the day again replaces every answer: one left out is no longer there.
        let ill = json!({ "utc_offset_min": 60, "ill": true });
        let replaced = s.saved("2026-03-02", None, ill).await;
        assert_eq!(replaced["ill"], true, "{kind}");
        assert_eq!(replaced["soreness"], json!({}), "{kind}");
        assert!(replaced.get("energy").is_none() && replaced.get("alcohol_drinks").is_none(), "{kind}: {replaced}");
        assert_eq!(replaced["created_at"], saved["created_at"], "{kind}");

        // The repository reads what recovery needs.
        let stored = check_ins::get(&s.db.pool, &s.scope, "2026-03-02").await.unwrap().unwrap();
        assert!(stored.check_in.ill, "{kind}");
        assert_eq!(stored.check_in.soreness.quads, None, "{kind}");

        let (status, err) = s.get("2026-03-01").await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")), "{kind}");
        s.db.close().await;
    }
}

#[tokio::test]
async fn the_cycle_part_is_kept_as_given() {
    for s in setups().await {
        let kind = s.db.kind;
        let mut body = sore_legs();
        body["cycle"] = json!({ "period_flow": "medium", "symptoms": ["cramps", "tired"] });
        let saved = s.saved("2026-03-02", None, body).await;
        assert_eq!(saved["cycle"], json!({ "period_flow": "medium", "symptoms": ["cramps", "tired"] }), "{kind}");
        let mut symptoms_only = sore_legs();
        symptoms_only["cycle"] = json!({ "symptoms": ["low_mood"] });
        let saved = s.saved("2026-03-03", None, symptoms_only).await;
        assert_eq!(saved["cycle"], json!({ "symptoms": ["low_mood"] }), "{kind}");
        let stored = check_ins::get(&s.db.pool, &s.scope, "2026-03-03").await.unwrap().unwrap();
        assert_eq!(stored.check_in.cycle.unwrap().period_flow, None, "{kind}");
        s.db.close().await;
    }
}

#[tokio::test]
async fn refused_answers_name_their_field_and_store_nothing() {
    for s in setups().await {
        let kind = s.db.kind;
        let bad = json!({
            "utc_offset_min": 0, "energy": 9, "alcohol_drinks": 51,
            "cycle": { "symptoms": ["headache", "headache"] },
        });
        let (status, err) = s.put("2026-03-02", None, bad).await;
        assert_eq!(refused(status, &err), ["energy", "alcohol_drinks", "cycle.symptoms[1]"], "{kind}");
        // The message names the field, never the value. Only the messages are searched: the request id is random and
        // can contain the digits.
        let mut messages = vec![err["message"].as_str().unwrap()];
        messages.extend(err["fields"].as_array().unwrap().iter().map(|f| f["message"].as_str().unwrap()));
        assert!(messages.iter().all(|m| !m.contains("51")), "{kind}: {err}");

        let (status, err) = s.put("2999-01-01", None, sore_legs()).await;
        assert_eq!(refused(status, &err), ["date"], "{kind}");
        let (status, err) = s.put("2026-02-30", Some("not a key!"), sore_legs()).await;
        assert_eq!(refused(status, &err), ["date", "Idempotency-Key"], "{kind}");
        let (status, err) = s.get("yesterday").await;
        assert_eq!(refused(status, &err), ["date"], "{kind}");

        // An unknown level is not the JSON the request takes.
        let unknown = json!({ "utc_offset_min": 0, "soreness": { "quads": "extreme" } });
        let (status, err) = s.put("2026-03-02", None, unknown).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::BAD_REQUEST, Some("invalid_request")), "{kind}");

        let (_, list) = s.list("2026-01-01", "2026-12-31").await;
        assert_eq!(list["check_ins"], json!([]), "{kind}");
        s.db.close().await;
    }
}

#[tokio::test]
async fn a_range_lists_the_days_checked_in_oldest_first() {
    for s in setups().await {
        let kind = s.db.kind;
        for date in ["2026-03-04", "2026-02-28", "2026-03-01", "2025-12-31"] {
            s.saved(date, None, sore_legs()).await;
        }
        let (status, list) = s.list("2026-01-01", "2026-03-04").await;
        assert_eq!(status, StatusCode::OK, "{kind}: {list}");
        let dates: Vec<&str> =
            list["check_ins"].as_array().unwrap().iter().map(|c| c["date"].as_str().unwrap()).collect();
        assert_eq!(dates, ["2026-02-28", "2026-03-01", "2026-03-04"], "{kind}");

        let (status, err) = s.list("2026-03-04", "2026-03-01").await;
        assert_eq!(refused(status, &err), ["to"], "{kind}");
        let (status, err) = s.list("2024-01-01", "2025-06-01").await;
        assert_eq!(refused(status, &err), ["to"], "{kind}");
        let (status, err) = call(&s.app, "GET", "/api/v1/check-ins", Some(&s.token), None).await;
        assert_eq!(refused(status, &err), ["from", "to"], "{kind}");
        s.db.close().await;
    }
}

#[tokio::test]
async fn a_retried_write_is_applied_once() {
    for s in setups().await {
        let kind = s.db.kind;
        let first = s.saved("2026-03-02", Some("key-first"), sore_legs()).await;

        // The day is saved again with another key: the newer answers.
        let newer = json!({ "utc_offset_min": 60, "energy": 2 });
        let second = s.saved("2026-03-02", Some("key-second"), newer).await;
        assert_eq!(second["energy"], 2, "{kind}");

        // The first write's retry arrives late: it isn't applied again, and answers with the day as it is now.
        let retry = s.saved("2026-03-02", Some("key-first"), sore_legs()).await;
        assert_eq!(retry, second, "{kind}");
        assert_eq!(s.get("2026-03-02").await.1, second, "{kind}");
        assert_ne!(first["energy"], second["energy"], "{kind}");

        // The same key on another day is another request: refused, and nothing is written.
        let (status, err) = s.put("2026-03-03", Some("key-first"), sore_legs()).await;
        assert_eq!(
            (status, err["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some("idempotency_key_reused")),
            "{kind}"
        );
        assert_eq!(s.get("2026-03-03").await.0, StatusCode::NOT_FOUND, "{kind}");

        // A refused write doesn't use its key up.
        let (status, _) = s.put("2026-03-04", Some("key-third"), json!({ "utc_offset_min": 0, "energy": 0 })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}");
        s.saved("2026-03-04", Some("key-third"), sore_legs()).await;
        s.db.close().await;
    }
}

#[tokio::test]
async fn keys_are_forgotten_after_their_time() {
    for s in setups().await {
        let kind = s.db.kind;
        let key = IdempotencyKey::parse("an-old-key").unwrap();
        let t0 = 1_800_000_000_000;
        let mut conn = s.db.pool.acquire().await.unwrap();
        let scope = &s.scope;
        let claim = idempotency::claim(&mut conn, scope, &key, "PUT /a", t0).await.unwrap();
        assert_eq!(claim, Claim::New, "{kind}");
        let claim = idempotency::claim(&mut conn, scope, &key, "PUT /a", t0 + KEEP_MS).await.unwrap();
        assert_eq!(claim, Claim::Repeat, "{kind}");
        let claim = idempotency::claim(&mut conn, scope, &key, "PUT /b", t0 + KEEP_MS).await.unwrap();
        assert_eq!(claim, Claim::Reused, "{kind}");
        // Once older than KEEP_MS, the key is new again.
        let claim = idempotency::claim(&mut conn, scope, &key, "PUT /b", t0 + KEEP_MS + 1).await.unwrap();
        assert_eq!(claim, Claim::New, "{kind}");
        drop(conn);
        s.db.close().await;
    }
}
