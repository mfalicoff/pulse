//! Moving or skipping a planned session (`src/plans/moves.rs`) through the router, on SQLite and Postgres, with two
//! invented users and a fake planner that honours pins to a day and skips:
//!
//! - the options: every open day but the session's own, each a dry run with the session pinned there; a day the
//!   planner can't keep it on says why, a day it can says what else changes; the skip says what it changes; nothing
//!   stored;
//! - a move stored as the session's pin to the day (replacing an earlier one), a skip as a skip in the edits (its pin
//!   off), each asking for the week solve; a day refused; a session over, unknown or in another user's week.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{StatusCode, Uri};
use common::{call, two_users};
use pulse_api::app::AppState;
use pulse_api::scope::UserScope;
use pulse_api::solved_weeks::{self, SolvedWeek};
use serde_json::{Value, json};

/// What the fake planner was asked: each `/solve-week` body.
type Seen = Arc<Mutex<Vec<Value>>>;

/// A week solve: the last solve's placements, with each pin to a day honoured (Saturday has no window, so a pin there
/// isn't kept), the long run shortened when a session goes on its Sunday, and a skipped session left out with the easy
/// run moved to Thursday.
async fn fake(State(seen): State<Seen>, uri: Uri, body: Bytes) -> (StatusCode, String) {
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    if uri.path() != "/solve-week" {
        return (StatusCode::NOT_FOUND, String::new());
    }
    seen.lock().unwrap().push(body.clone());
    let mut placements: Vec<Value> = body["previous"].as_array().cloned().unwrap_or_default();
    let mut not_kept = serde_json::Map::new();
    for pin in body["pins"].as_array().into_iter().flatten() {
        if pin.get("window").is_some() {
            continue; // Another session's pin: kept where it was.
        }
        let (sid, day) = (pin["session_id"].as_str().unwrap(), pin["day"].as_u64().unwrap());
        if day == 5 {
            not_kept.insert(sid.into(), json!("Saturday has no training window this week"));
            continue;
        }
        for p in placements.iter_mut().filter(|p| p["session"]["id"] == sid) {
            p["day"] = json!(day);
        }
        if day == 6 {
            for p in placements.iter_mut().filter(|p| p["session"]["id"] == "long-c") {
                p["minutes"] = json!(90);
            }
        }
    }
    for choice in body["edits"]["choices"].as_array().into_iter().flatten() {
        if choice["action"] == "skip" {
            placements.retain(|p| p["session"]["id"] != choice["session"]);
            for p in placements.iter_mut().filter(|p| p["session"]["id"] == "run-a") {
                p["day"] = json!(3);
            }
        }
    }
    let out = json!({
        "week_start": body["week_start"], "placements": placements, "dropped": [], "fixed": [], "trade_offs": [],
        "decisions": [], "not_kept": not_kept, "cost": 0, "optimal": true,
    });
    (StatusCode::OK, out.to_string())
}

async fn app(pool: &sqlx::AnyPool) -> (Router, Seen) {
    let seen: Seen = Arc::default();
    let planner = Router::new().fallback(fake).with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, planner).await.unwrap() });
    let state = AppState {
        db: pool.clone(),
        http: reqwest::Client::new(),
        planner: pulse_api::planner::Planner::new(&format!("http://{addr}/")).unwrap(),
        ready_timeout: Duration::from_millis(500),
        files_dir: std::env::temp_dir().join("pulse-test-files-unused"),
        secret_key: None,
        garmin: pulse_api::garmin::Garmin::new("http://127.0.0.1:9").unwrap(),
        intervals_url: "http://127.0.0.1:9".into(),
        auth_limiter: pulse_api::auth::limits::AuthLimiter::new(Default::default()),
    };
    (pulse_api::app::router(state), seen)
}

fn placement(id: &str, name: &str, day: u32, minutes: u32) -> Value {
    json!({
        "session": { "id": id, "sport": "run", "name": name, "minutes": minutes },
        "day": day, "window": "Morning", "start": "07:00", "minutes": minutes, "indoor": false, "shortened": false,
        "plan_id": "plan-1",
    })
}

/// An invented week: an easy run on Tuesday, a swim on Wednesday, the long run on Sunday.
async fn seed(pool: &sqlx::AnyPool, user: &UserScope, week_start: &str, pins: Vec<Value>) {
    let week = SolvedWeek {
        week_start: week_start.into(),
        plans: vec![json!({ "plan_id": "plan-1", "week": { "start": week_start } })],
        edits: Some(json!({ "variants": { "run-a": 1 } })),
        pins,
        solution: serde_json::from_value(json!({
            "week_start": week_start, "fixed": [], "decisions": [], "not_kept": {}, "cost": 0, "optimal": true,
            "trade_offs": [], "dropped": [],
            "placements": [
                placement("run-a", "Invented easy run", 1, 40),
                placement("swim-b", "Invented swim", 2, 45),
                placement("long-c", "Invented long run", 6, 120),
            ],
        }))
        .unwrap(),
        solved_today: "2031-03-01".into(),
        solved_now: "06:00".into(),
        solved_at: 1_000,
    };
    solved_weeks::save(pool, user, &week).await.unwrap();
}

#[tokio::test]
async fn a_session_moves_or_is_skipped_with_each_days_fit() {
    for test_db in common::databases().await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let (app, seen) = app(pool).await;
        let users = two_users(&app).await;
        let (a, b) = (&users.a, &users.b);
        let other_pin = json!({ "session_id": "run-a", "day": 0, "window": "Morning", "start": "06:00" });
        seed(pool, &a.scope(), "2031-03-03", vec![other_pin.clone(), json!({ "session_id": "swim-b", "day": 4 })])
            .await;
        let token = Some(a.access_token.as_str());
        let base = "/api/v1/plan-weeks/2031-03-03/sessions";

        // The options: every day but Wednesday, each solved with the swim pinned there and the other pins kept.
        let (status, moves) = call(&app, "GET", &format!("{base}/swim-b/moves"), token, None).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {moves}");
        assert_eq!((moves["weekday"].clone(), moves["date"].clone()), (json!(2), json!("2031-03-05")), "{kind}");
        assert_eq!((moves["name"].clone(), moves["plan_id"].clone()), (json!("Invented swim"), json!("plan-1")));
        let days: Vec<_> = moves["days"].as_array().unwrap().iter().map(|d| d["weekday"].as_u64().unwrap()).collect();
        assert_eq!(days, [0, 1, 3, 4, 5, 6], "{kind}");
        let day = |n: u64| moves["days"].as_array().unwrap().iter().find(|d| d["weekday"] == n).unwrap().clone();
        assert_eq!(day(0), json!({ "date": "2031-03-03", "weekday": 0, "fits": true, "changes": [] }), "{kind}");
        assert_eq!(
            day(5),
            json!({ "date": "2031-03-08", "weekday": 5, "fits": false, "changes": [],
                    "reason": "Saturday has no training window this week" }),
            "{kind}"
        );
        assert_eq!(
            day(6)["changes"],
            json!([{ "session_id": "long-c", "plan_id": "plan-1", "name": "Invented long run", "change": "shortened",
                     "from_weekday": 6, "from_minutes": 120, "to_weekday": 6, "to_minutes": 90 }]),
            "{kind}"
        );
        assert_eq!(
            moves["skip"]["changes"],
            json!([{ "session_id": "run-a", "plan_id": "plan-1", "name": "Invented easy run", "change": "moved",
                     "from_weekday": 1, "from_minutes": 40, "to_weekday": 3, "to_minutes": 40 }]),
            "{kind}"
        );
        {
            let asked = seen.lock().unwrap();
            assert_eq!(asked.len(), 7, "{kind}: six days and the skip");
            for body in asked.iter() {
                let pins = body["pins"].as_array().unwrap();
                assert_eq!(pins[0], other_pin, "{kind}");
                assert_eq!(body["previous"].as_array().unwrap().len(), 3, "{kind}");
                assert_eq!(body["edits"]["variants"], json!({ "run-a": 1 }), "{kind}");
            }
            let skip = asked.iter().find(|b| b["pins"].as_array().unwrap().len() == 1).unwrap();
            assert_eq!(
                skip["edits"]["choices"],
                json!([{ "session": "swim-b", "action": "skip", "name": "Invented swim" }]),
                "{kind}"
            );
        }
        // Nothing stored, nothing asked for.
        let stored = solved_weeks::get(pool, &a.scope(), "2031-03-03").await.unwrap().unwrap();
        assert_eq!(stored.pins.len(), 2, "{kind}");
        assert!(!common::week_solve_due(pool, &a.scope()).await, "{kind}");

        // B reaches nothing of A's week.
        for (method, path, body) in [
            ("GET", format!("{base}/swim-b/moves"), None),
            ("POST", format!("{base}/swim-b/move"), Some(json!({ "weekday": 6 }))),
            ("POST", format!("{base}/swim-b/skip"), None),
        ] {
            let (status, err) = call(&app, method, &path, Some(&b.access_token), body).await;
            assert_eq!((status, err["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")), "{kind} {path}");
        }
        assert!(!common::week_solve_due(pool, &b.scope()).await, "{kind}");

        // Refused days: its own, past Sunday, a field the request doesn't have.
        for body in [json!({ "weekday": 2 }), json!({ "weekday": 7 }), json!({ "weekday": 6, "window": "Morning" })] {
            let (status, err) = call(&app, "POST", &format!("{base}/swim-b/move"), token, Some(body.clone())).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{kind} {body}: {err}");
        }

        // A move replaces the swim's earlier pin and asks for the week solve.
        let (status, _) =
            call(&app, "POST", &format!("{base}/swim-b/move"), token, Some(json!({ "weekday": 6 }))).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{kind}");
        let stored = solved_weeks::get(pool, &a.scope(), "2031-03-03").await.unwrap().unwrap();
        assert_eq!(stored.pins, [other_pin.clone(), json!({ "session_id": "swim-b", "day": 6 })], "{kind}");
        assert_eq!(stored.edits, Some(json!({ "variants": { "run-a": 1 } })), "{kind}");
        assert!(common::week_solve_due(pool, &a.scope()).await, "{kind}");
        assert!(!common::week_solve_due(pool, &b.scope()).await, "{kind}");

        // A skip takes the pin off and goes into the edits.
        let (status, _) = call(&app, "POST", &format!("{base}/swim-b/skip"), token, None).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{kind}");
        let stored = solved_weeks::get(pool, &a.scope(), "2031-03-03").await.unwrap().unwrap();
        assert_eq!(stored.pins, std::slice::from_ref(&other_pin), "{kind}");
        assert_eq!(
            stored.edits,
            Some(json!({ "variants": { "run-a": 1 },
                         "choices": [{ "session": "swim-b", "action": "skip", "name": "Invented swim" }] })),
            "{kind}"
        );

        // A later solve of the week keeps the edits and pins the user changed meanwhile.
        let mut again = stored.clone();
        again.pins = vec![];
        again.edits = None;
        solved_weeks::save(pool, &a.scope(), &again).await.unwrap();
        let kept = solved_weeks::get(pool, &a.scope(), "2031-03-03").await.unwrap().unwrap();
        assert_eq!((kept.pins, kept.edits), (stored.pins, stored.edits), "{kind}");

        // Not found: a session not placed, a week never solved. Not a Monday: refused.
        let (status, _) = call(&app, "GET", &format!("{base}/no-such/moves"), token, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{kind}");
        let (status, _) = call(&app, "GET", "/api/v1/plan-weeks/2031-03-10/sessions/swim-b/moves", token, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{kind}");
        let (status, _) = call(&app, "GET", "/api/v1/plan-weeks/2031-03-04/sessions/swim-b/moves", token, None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}");

        // A week that is over: every session stays.
        seed(pool, &a.scope(), "2020-01-06", vec![]).await;
        for (method, path, body) in [
            ("GET", "/api/v1/plan-weeks/2020-01-06/sessions/swim-b/moves", None),
            ("POST", "/api/v1/plan-weeks/2020-01-06/sessions/swim-b/move", Some(json!({ "weekday": 6 }))),
            ("POST", "/api/v1/plan-weeks/2020-01-06/sessions/swim-b/skip", None),
        ] {
            let (status, err) = call(&app, method, path, token, body).await;
            assert_eq!((status, err["code"].as_str()), (StatusCode::CONFLICT, Some("session_over")), "{kind} {path}");
        }
        test_db.close().await;
    }
}
