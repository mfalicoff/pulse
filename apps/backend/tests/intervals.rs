//! `/api/v1/intervals` and the `workout_send` job, end to end: a key saved through the API, a solved week sent to a
//! fake intervals.icu on a local port (created once, left alone when nothing changed, removed when the re-plan drops
//! it), a refused key, and disconnecting, which removes what was sent. Every key, session and event is invented.

mod common;

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use base64::Engine;
use chrono::NaiveDateTime;
use common::{call, fake_garmin, two_users};
use pulse_api::app::router;
use pulse_api::jobs::{Outcome, repo as jobs};
use pulse_api::scope::UserScope;
use pulse_api::send_workouts::job::{KIND, run_at};
use pulse_api::solved_weeks::{self, SolvedWeek};
use serde_json::{Value, json};
use sqlx::AnyPool;

const KEY: &str = "inventedIntervalsKey42";

/// intervals.icu's events endpoints, in memory.
#[derive(Default)]
struct Fake {
    /// Each call: the verb and path, and the posted event.
    calls: Vec<(String, String, Option<Value>)>,
    events: Vec<i64>,
    next_id: i64,
    /// Answer every call with this status instead.
    refuse: Option<u16>,
}

type Shared = Arc<Mutex<Fake>>;

async fn handle(
    State(fake): State<Shared>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> (StatusCode, String) {
    let mut f = fake.lock().unwrap();
    let event: Option<Value> = serde_json::from_slice(&body).ok();
    f.calls.push((method.to_string(), uri.path().to_owned(), event));
    let expected = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("API_KEY:{KEY}")));
    if headers.get("authorization").and_then(|v| v.to_str().ok()) != Some(expected.as_str()) {
        return (StatusCode::UNAUTHORIZED, "{}".into());
    }
    if let Some(status) = f.refuse {
        return (StatusCode::from_u16(status).unwrap(), "{}".into());
    }
    let id: Option<i64> = uri.path().strip_prefix("/api/v1/athlete/0/events/").and_then(|s| s.parse().ok());
    match (method, id) {
        (Method::POST, None) if uri.query() == Some("upsertOnUid=false") => {
            f.next_id += 1;
            let new = 9000 + f.next_id;
            f.events.push(new);
            (StatusCode::OK, json!({ "id": new }).to_string())
        }
        (Method::PUT, Some(id)) if f.events.contains(&id) => (StatusCode::OK, json!({ "id": id }).to_string()),
        (Method::DELETE, Some(id)) if f.events.contains(&id) => {
            f.events.retain(|e| *e != id);
            (StatusCode::OK, "{}".into())
        }
        _ => (StatusCode::NOT_FOUND, "{}".into()),
    }
}

async fn start() -> (Shared, String) {
    let fake: Shared = Arc::default();
    let app = Router::new().fallback(handle).with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (fake, format!("http://{addr}"))
}

fn instant(text: &str) -> i64 {
    NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").unwrap().and_utc().timestamp_millis()
}

/// The week of 2027-03-01, solved with `placements`.
async fn solve(pool: &AnyPool, user: &UserScope, placements: Vec<Value>) {
    let week = SolvedWeek {
        week_start: "2027-03-01".into(),
        plans: vec![],
        edits: None,
        pins: vec![],
        solution: serde_json::from_value(json!({
            "week_start": "2027-03-01", "placements": placements, "dropped": [], "fixed": [], "trade_offs": [],
            "decisions": [], "not_kept": {}, "cost": 0, "optimal": true, "day_after": null,
        }))
        .unwrap(),
        solved_today: "2027-03-01".into(),
        solved_now: "07:00".into(),
        solved_at: instant("2027-03-01 07:00:00"),
    };
    solved_weeks::save(pool, user, &week).await.unwrap();
}

/// An easy run on Thursday 2027-03-04, and strength on Friday (nothing for the watch).
fn placements() -> Vec<Value> {
    vec![
        json!({
            "session": { "id": "run-1", "sport": "run", "name": "Easy run", "minutes": 45 },
            "day": 3, "window": "Morning", "start": "06:30", "minutes": 45, "indoor": false, "shortened": false,
            "legs": [], "race_effort": { "swim_css_plus_s": 9.0, "bike_ftp": 0.77, "run_threshold": 0.9 },
        }),
        json!({
            "session": { "id": "strength-1", "sport": "strength", "name": "Strength", "minutes": 40 },
            "day": 4, "window": "Evening", "start": "18:00", "minutes": 40, "indoor": true, "shortened": false,
            "legs": [],
        }),
    ]
}

fn calls(fake: &Shared) -> Vec<(String, String)> {
    fake.lock().unwrap().calls.iter().map(|(verb, path, _)| (verb.clone(), path.clone())).collect()
}

#[tokio::test]
async fn planned_workouts_reach_intervals_icu_and_leave_it_on_disconnect() {
    for test_db in common::databases().await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let files = tempfile::tempdir().unwrap();
        let (fake, url) = start().await;
        let mut state = fake_garmin::state(pool, files.path(), "http://127.0.0.1:9");
        state.intervals_url = url;
        let app = router(state.clone());
        let users = two_users(&app).await;
        let (a, b) = (&users.a, &users.b);
        let token = Some(a.access_token.as_str());
        let now = instant("2027-03-03 06:00:00");

        // Not connected: nothing to send, and a send can't be asked for.
        let (status, body) = call(&app, "GET", "/api/v1/intervals", token, None).await;
        assert_eq!((status, &body), (StatusCode::OK, &json!({ "connected": false })), "{kind}");
        let (status, body) = call(&app, "POST", "/api/v1/intervals/send", token, None).await;
        assert_eq!((status, body["code"].as_str()), (StatusCode::CONFLICT, Some("intervals_not_connected")), "{kind}");
        assert!(matches!(run_at(&state, &a.scope(), now).await, Ok(Outcome::NothingToDo)), "{kind}");

        // A key too short is refused; a good one is saved, shown by its last 4 characters, and makes a send due.
        let (status, _) = call(&app, "PUT", "/api/v1/intervals/key", token, Some(json!({ "key": "short" }))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}");
        let (status, body) = call(&app, "PUT", "/api/v1/intervals/key", token, Some(json!({ "key": KEY }))).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {body}");
        assert_eq!((&body["connected"], &body["key"]["last4"]), (&json!(true), &json!("ey42")), "{kind}");
        assert!(!body.to_string().contains(KEY), "{kind}: the key is never returned");
        let due = jobs::due(pool, KIND, pulse_api::db::now_ms(), 10).await.unwrap();
        assert_eq!(due.iter().map(|d| d.user.user_id()).collect::<Vec<_>>(), [a.user_id.as_str()], "{kind}");
        let (status, _) = call(&app, "POST", "/api/v1/intervals/send", token, None).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{kind}");

        // The run is created; strength isn't sent. B, with the same week and no key, sends nothing.
        solve(pool, &a.scope(), placements()).await;
        solve(pool, &b.scope(), placements()).await;
        assert!(matches!(run_at(&state, &a.scope(), now).await, Ok(Outcome::Done)), "{kind}");
        assert!(matches!(run_at(&state, &b.scope(), now).await, Ok(Outcome::NothingToDo)), "{kind}");
        assert_eq!(calls(&fake), [("POST".into(), "/api/v1/athlete/0/events".into())], "{kind}");
        let posted = fake.lock().unwrap().calls[0].2.clone().unwrap();
        assert_eq!(
            (&posted["external_id"], &posted["start_date_local"], &posted["type"], &posted["target"]),
            (&json!("2027-03-01/run-1"), &json!("2027-03-04T06:30:00"), &json!("Run"), &json!("AUTO")),
            "{kind}"
        );
        let (_, body) = call(&app, "GET", "/api/v1/intervals", token, None).await;
        assert_eq!(
            body["last_send"],
            json!({ "at": "2027-03-03T06:00:00Z", "workouts": 1, "sent": 1, "first": "2027-03-03", "last": "2027-03-09" }),
            "{kind}"
        );

        // Nothing changed: no call. The re-plan drops the run: it is removed.
        assert!(matches!(run_at(&state, &a.scope(), now).await, Ok(Outcome::Done)), "{kind}");
        assert_eq!(calls(&fake).len(), 1, "{kind}");
        solve(pool, &a.scope(), vec![]).await;
        assert!(matches!(run_at(&state, &a.scope(), now).await, Ok(Outcome::Done)), "{kind}");
        assert_eq!(calls(&fake)[1], ("DELETE".into(), "/api/v1/athlete/0/events/9001".into()), "{kind}");
        assert!(fake.lock().unwrap().events.is_empty(), "{kind}");

        // A refused key fails the job, and the last send says why.
        solve(pool, &a.scope(), placements()).await;
        fake.lock().unwrap().refuse = Some(401);
        let failed = run_at(&state, &a.scope(), now).await;
        assert_eq!(failed.err().map(|e| e.code), Some("intervals_key_rejected"), "{kind}");
        let (_, body) = call(&app, "GET", "/api/v1/intervals", token, None).await;
        assert_eq!(body["last_send"]["sent"], json!(0), "{kind}");
        assert!(body["last_send"]["error"].as_str().unwrap().contains("refused the API key"), "{kind}");

        // Sent again, then disconnected: the workout is removed from intervals.icu, and the key is gone.
        fake.lock().unwrap().refuse = None;
        assert!(matches!(run_at(&state, &a.scope(), now).await, Ok(Outcome::Done)), "{kind}");
        assert_eq!(fake.lock().unwrap().events, [9002], "{kind}");
        let (status, _) = call(&app, "DELETE", "/api/v1/intervals/key", Some(b.access_token.as_str()), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{kind}: B has no key");
        let (status, body) = call(&app, "DELETE", "/api/v1/intervals/key", token, None).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {body}");
        assert_eq!(
            body,
            json!({
                "removed": 1, "left": 0,
                "message": "The 1 workout sent to intervals.icu was removed from its calendar and your watch.",
            }),
            "{kind}"
        );
        assert!(fake.lock().unwrap().events.is_empty(), "{kind}");
        let (_, body) = call(&app, "GET", "/api/v1/intervals", token, None).await;
        assert_eq!(body, json!({ "connected": false }), "{kind}");
        let (status, _) = call(&app, "DELETE", "/api/v1/intervals/key", token, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{kind}");
        test_db.close().await;
    }
}
