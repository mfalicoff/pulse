//! The planner client (`src/planner.rs`) and a week's solve (`src/planner/solve.rs`, `src/solved_weeks.rs`):
//!
//! - every case in `contracts/fixtures/planner/` read through the client's request and response types, losing nothing;
//! - the client against a fake planner on a local port: the calls, the errors, `/healthz`;
//! - a solve on SQLite and Postgres with two invented users: the request built from the user's own data (activities,
//!   readiness, load, units, thresholds), the answer stored per user, `previous` and `day_before` from the stored
//!   weeks, nothing stored when the planner fails, and neither user reaching the other's weeks.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, Uri};
use chrono::{NaiveDate, TimeDelta};
use common::fixtures::{self, Case};
use pulse_api::garmin::DailyMetrics;
use pulse_api::garmin::store::{self as garmin_store, GarminActivity};
use pulse_api::macrofactor::Zone;
use pulse_api::planner::solve::{self, RECENT_LOAD_DAYS, SolveError, WeekInput};
use pulse_api::planner::{
    AdaptRequest, AdaptResponse, BuildPlanRequest, BuildPlanResponse, Planner, PlannerError, SolveWeekRequest,
    SolveWeekResponse,
};
use pulse_api::scope::UserScope;
use pulse_api::solved_weeks;
use pulse_api::user_settings::{self, Units};
use pulse_api::zones::repo as zones_repo;
use pulse_api::zones::{DistanceUnit, Setup, Threshold, ThresholdName, ThresholdSource, ZoneKind};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

const TOLERANCE: f64 = 1e-9;

// Contract types against the fixtures

/// `value` without object keys whose value is `null`, and without top-level empty arrays: an absent optional field and
/// a null or empty one mean the same to the planner.
fn normalized(value: &Value, top: bool) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(_, v)| !v.is_null() && !(top && v.as_array().is_some_and(Vec::is_empty)))
                .map(|(k, v)| (k.clone(), normalized(v, false)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(|v| normalized(v, false)).collect()),
        other => other.clone(),
    }
}

/// Reads `value` as `T` and writes it back, failing when anything was lost or changed.
fn round_trip<T: Serialize + DeserializeOwned>(case: &Case, what: &str, value: &Value) {
    let typed: T = serde_json::from_value(value.clone()).unwrap_or_else(|e| panic!("{}: {what}: {e}", case.name));
    let back = serde_json::to_value(&typed).unwrap();
    if let Some(path) = fixtures::difference(&normalized(&back, true), &normalized(value, true), TOLERANCE) {
        panic!("{}: {what} changed at {path}", case.name);
    }
}

fn check_cases<Req, Res>(function: &str)
where
    Req: Serialize + DeserializeOwned,
    Res: Serialize + DeserializeOwned,
{
    let cases = fixtures::cases("planner", function);
    assert!(!cases.is_empty(), "no {function} cases");
    for case in &cases {
        round_trip::<Req>(case, "input", &case.input);
        if case.output.get("error").is_none() {
            round_trip::<Res>(case, "output", &case.output);
        }
    }
}

#[test]
fn every_solve_week_case_reads_through_the_client_types() {
    check_cases::<SolveWeekRequest, SolveWeekResponse>("solve-week");
}

#[test]
fn every_build_plan_case_reads_through_the_client_types() {
    check_cases::<BuildPlanRequest, BuildPlanResponse>("build-plan");
}

#[test]
fn every_adapt_case_reads_through_the_client_types() {
    check_cases::<AdaptRequest, AdaptResponse>("adapt");
}

#[test]
fn the_fixtures_cover_every_endpoint() {
    assert_eq!(fixtures::functions("planner"), ["adapt", "build-plan", "solve-week"]);
}

// A fake planner

/// What the fake answers and what it was asked.
#[derive(Default)]
struct FakePlanner {
    /// Every request: method, path, content type and body.
    seen: Vec<(String, String, String, Value)>,
    /// The next answer to a POST, as status and raw body; `None` answers 500.
    answer: Option<(u16, String)>,
}

type Shared = Arc<Mutex<FakePlanner>>;

async fn fake(
    State(fake): State<Shared>,
    method: axum::http::Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> (StatusCode, String) {
    let mut f = fake.lock().unwrap();
    let content_type = headers.get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_owned();
    let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
    f.seen.push((method.to_string(), uri.path().to_owned(), content_type, body));
    if uri.path() == "/healthz" {
        return (StatusCode::OK, r#"{"status":"ok"}"#.to_owned());
    }
    match &f.answer {
        Some((status, body)) => (StatusCode::from_u16(*status).unwrap(), body.clone()),
        None => (StatusCode::INTERNAL_SERVER_ERROR, String::new()),
    }
}

async fn start_fake() -> (Shared, Planner) {
    let shared: Shared = Arc::default();
    let app = Router::new().fallback(fake).with_state(shared.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (shared, Planner::new(&format!("http://{addr}/")).unwrap())
}

/// A planner nobody listens for.
async fn closed_port() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    format!("http://{addr}")
}

fn case(function: &str, name: &str) -> Case {
    fixtures::cases("planner", function)
        .into_iter()
        .find(|c| c.name == format!("{function}/{name}.json"))
        .unwrap_or_else(|| panic!("no case {function}/{name}"))
}

#[tokio::test]
async fn the_client_posts_json_and_reads_each_endpoints_answer() {
    let (fake, planner) = start_fake().await;
    assert_eq!(planner.base_url().matches("//").count(), 1, "the trailing slash is dropped");

    let solve = case("solve-week", "midweek_after_done_monday");
    fake.lock().unwrap().answer = Some((200, solve.output.to_string()));
    let request: SolveWeekRequest = serde_json::from_value(solve.input.clone()).unwrap();
    let answer = planner.solve_week(&request).await.unwrap();
    assert_eq!(answer, serde_json::from_value::<SolveWeekResponse>(solve.output.clone()).unwrap());
    assert!(!answer.placements.is_empty());

    let build = case("build-plan", "olympic_from_february");
    fake.lock().unwrap().answer = Some((200, build.output.to_string()));
    let answer = planner.build_plan(&serde_json::from_value(build.input.clone()).unwrap()).await.unwrap();
    assert!(!answer.weeks.is_empty());

    let adapt = case("adapt", "missed_key_session");
    fake.lock().unwrap().answer = Some((200, adapt.output.to_string()));
    let answer = planner.adapt(&serde_json::from_value(adapt.input.clone()).unwrap()).await.unwrap();
    assert!(!answer.changes.is_empty());

    let seen = fake.lock().unwrap().seen.clone();
    let paths: Vec<&str> = seen.iter().map(|(_, p, _, _)| p.as_str()).collect();
    assert_eq!(paths, ["/solve-week", "/build-plan", "/adapt"]);
    for (method, _, content_type, _) in &seen {
        assert_eq!(method, "POST");
        assert_eq!(content_type, "application/json");
    }
    let sent = &seen[0].3;
    assert!(fixtures::difference(&normalized(sent, true), &normalized(&solve.input, true), TOLERANCE).is_none());
}

#[tokio::test]
async fn the_client_maps_each_failure_to_a_code() {
    let (fake, planner) = start_fake().await;
    let build = case("build-plan", "race_too_soon");
    let request: BuildPlanRequest = serde_json::from_value(build.input.clone()).unwrap();

    let cases = [
        (
            (422, r#"{"code":"invalid_goal","message":"race_date is too soon"}"#),
            PlannerError::InvalidGoal,
            "invalid_goal",
        ),
        (
            (422, r#"{"code":"invalid_request","message":"settings.max_hours"}"#),
            PlannerError::InvalidRequest,
            "planner_invalid_request",
        ),
        ((422, "not json"), PlannerError::InvalidRequest, "planner_invalid_request"),
        ((503, ""), PlannerError::Failed { status: 503 }, "planner_failed"),
        ((404, "{}"), PlannerError::Failed { status: 404 }, "planner_failed"),
        ((200, r#"{"weeks": "not a list"}"#), PlannerError::Unexpected, "planner_unexpected"),
        ((200, "<html>"), PlannerError::Unexpected, "planner_unexpected"),
    ];
    for ((status, body), error, code) in cases {
        fake.lock().unwrap().answer = Some((status, body.to_owned()));
        assert_eq!(planner.build_plan(&request).await, Err(error), "{status} {body}");
        assert_eq!(error.code(), code);
    }

    let gone = Planner::new(&closed_port().await).unwrap();
    assert_eq!(gone.build_plan(&request).await, Err(PlannerError::Unreachable));
    assert_eq!(PlannerError::Unreachable.code(), "planner_unreachable");
}

#[tokio::test]
async fn healthz_answers_whether_the_planner_is_up() {
    let (_fake, planner) = start_fake().await;
    assert!(planner.healthz(Duration::from_secs(2)).await);
    let gone = Planner::new(&closed_port().await).unwrap();
    assert!(!gone.healthz(Duration::from_secs(2)).await);
}

// Solving a user's week

const A: &str = "planner-user-a";
const B: &str = "planner-user-b";
/// A Monday.
const WEEK: &str = "2031-03-03";
/// Wednesday of that week, 10:30 in Paris (UTC+1).
const NOW: &str = "2031-03-05T09:30:00Z";

fn ms(rfc3339: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(rfc3339).unwrap().timestamp_millis()
}

fn date(text: &str) -> NaiveDate {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap()
}

fn zone() -> Zone {
    Zone::get("Europe/Paris").unwrap()
}

/// An invented Garmin activity starting at `start` (UTC) with the watch an hour ahead of UTC.
fn activity(id: i64, sport: &str, type_key: &str, start: &str, minutes: f64, hr: f64) -> GarminActivity {
    let start_at = ms(start);
    GarminActivity {
        garmin_id: id,
        type_key: type_key.to_owned(),
        sport: sport.to_owned(),
        name: None,
        start_at,
        utc_offset_min: Some(60),
        local_date: chrono::DateTime::from_timestamp_millis(start_at + 3_600_000)
            .unwrap()
            .date_naive()
            .format("%Y-%m-%d")
            .to_string(),
        duration_s: minutes * 60.0,
        distance_m: None,
        avg_hr: Some(hr),
        max_hr: None,
        avg_power: None,
        max_power: None,
        calories: None,
        fit_file: "none".to_owned(),
    }
}

/// 40 invented Garmin days to `last`: steady nights, HRV and resting heart rate, except `last` itself, whose HRV is
/// far under the usual and resting heart rate far over it.
async fn seed_garmin_days(pool: &sqlx::AnyPool, user: &UserScope, last: NaiveDate) {
    for i in 0..40 {
        let d = last - TimeDelta::days(i);
        let wobble = [0, 3, -2, 5, -4, 1, -1][i as usize % 7];
        let mut m = DailyMetrics::empty(d);
        m.hrv_ms = Some(if i == 0 { 30.0 } else { 60.0 + f64::from(wobble) });
        m.resting_hr = Some(if i == 0 { 62 } else { 50 + i64::from(wobble) / 2 });
        m.sleep_seconds = Some(if i == 0 { 14_400 } else { 27_000 + i64::from(wobble) * 120 });
        m.body_battery_high = Some(if i == 0 { 20 } else { 80 });
        m.stress_avg = Some(30);
        garmin_store::save_day(pool, user, &m, 1).await.unwrap();
    }
}

async fn seed_a(pool: &sqlx::AnyPool, a: &UserScope) {
    // Monday 06:00 local: a run in the week. Wednesday 18:00 local: after "now", not done yet. Sunday before: outside
    // the week, but in the recent load.
    garmin_store::save_activity(pool, a, &activity(1, "run", "running", "2031-03-03T05:00:00Z", 45.0, 150.0), 1)
        .await
        .unwrap();
    garmin_store::save_activity(pool, a, &activity(2, "bike", "cycling", "2031-03-05T17:00:00Z", 60.0, 140.0), 1)
        .await
        .unwrap();
    garmin_store::save_activity(pool, a, &activity(3, "bike", "cycling", "2031-03-02T08:00:00Z", 90.0, 135.0), 1)
        .await
        .unwrap();
    seed_garmin_days(pool, a, date("2031-03-05")).await;
    let units = Units { distance: DistanceUnit::Miles, ..Units::default() };
    user_settings::set_units(pool, a, &units, 1).await.unwrap();
    let threshold = |value| Some(Threshold { value, source: ThresholdSource::Manual, measured_on: None });
    let mut power = Setup::new(ZoneKind::Power);
    power.thresholds.set(ThresholdName::FtpW, threshold(250));
    zones_repo::put(pool, a, ZoneKind::Power, "2031-01-01", &power, 1).await.unwrap();
    // Out of the planner's range (120–720 s/km): left out rather than refusing the whole request.
    let mut pace = Setup::new(ZoneKind::RunPace);
    pace.thresholds.set(ThresholdName::ThresholdPaceSPerKm, threshold(100));
    zones_repo::put(pool, a, ZoneKind::RunPace, "2031-01-01", &pace, 1).await.unwrap();
}

fn input(week_start: &str, now: &str, planning: Value) -> WeekInput {
    let plan = case("solve-week", "midweek_after_done_monday").input["plans"].clone();
    WeekInput {
        week_start: date(week_start),
        zone: zone(),
        now_ms: ms(now),
        planning: planning.as_object().cloned().unwrap_or_default(),
        plans: plan.as_array().cloned().unwrap(),
        edits: Some(json!({ "keeps": [] })),
        pins: vec![],
        forecast: vec![],
    }
}

fn solution(week_start: &str, function_case: &str) -> String {
    let mut out = case("solve-week", function_case).output;
    out["week_start"] = json!(week_start);
    out.to_string()
}

#[tokio::test]
async fn a_solve_sends_the_users_own_data_and_stores_the_answer() {
    for db in common::databases_with_users(&[A, B]).await {
        let pool = &db.pool;
        let (a, b) = (UserScope::system(A), UserScope::system(B));
        seed_a(pool, &a).await;
        // B's own activity in the same week: never in A's request.
        garmin_store::save_activity(
            pool,
            &b,
            &activity(9, "swim", "lap_swimming", "2031-03-04T06:00:00Z", 30.0, 120.0),
            1,
        )
        .await
        .unwrap();
        let (fake, planner) = start_fake().await;
        fake.lock().unwrap().answer = Some((200, solution(WEEK, "midweek_after_done_monday")));

        let planning = json!({ "max_hours": 10, "timezone": "Somewhere/Else", "distance_unit": "km", "ftp_w": 999,
                               "run_threshold_s_per_km": 300 });
        let week = solve::solve(pool, &planner, &a, &input(WEEK, NOW, planning)).await.unwrap();

        let sent = fake.lock().unwrap().seen[0].3.clone();
        let sent: SolveWeekRequest = serde_json::from_value(sent).unwrap();
        assert_eq!((sent.week_start.as_str(), sent.today.as_str(), sent.now.as_str()), (WEEK, "2031-03-05", "10:30"));
        // The caller's planning settings, with what Pulse knows written over them.
        assert_eq!(sent.settings["max_hours"], json!(10));
        assert_eq!(sent.settings["timezone"], json!("Europe/Paris"));
        assert_eq!(sent.settings["distance_unit"], json!("mi"));
        assert_eq!(sent.settings["temperature_unit"], json!("c"));
        assert_eq!(sent.settings["week_start"], json!("monday"));
        assert_eq!(sent.settings["ftp_w"], json!(250));
        assert!(!sent.settings.contains_key("run_threshold_s_per_km"), "{:?}", sent.settings);
        assert!(!sent.settings.contains_key("threshold_hr"));
        assert_eq!(sent.settings["activities"], json!([]));
        // Done: Monday's run only (Wednesday's ride hasn't started, Sunday's is last week, B's is B's).
        assert_eq!(sent.done.len(), 1, "{:?}", sent.done);
        let run = &sent.done[0];
        assert_eq!(
            (run.sport.as_str(), run.date.as_str(), run.start.as_str(), run.minutes),
            ("run", WEEK, "06:00", 45)
        );
        assert_eq!(run.session_id, None);
        // Readiness from the Sunday before through today; today's bad night is red.
        let dates: Vec<&str> = sent.readiness.iter().map(|r| r.date.as_str()).collect();
        assert_eq!(dates, ["2031-03-02", "2031-03-03", "2031-03-04", "2031-03-05"], "{:?}", sent.readiness);
        assert_eq!(sent.readiness.last().unwrap().level, "red");
        assert!(sent.readiness[..3].iter().all(|r| r.level == "green"), "{:?}", sent.readiness);
        // The recent load: one entry a day to today, the Sunday ride and Monday run in it, Wednesday's not yet.
        assert_eq!(sent.recent_load.len() as i64, RECENT_LOAD_DAYS);
        assert_eq!(sent.recent_load.last().unwrap().date, "2031-03-05");
        let tss = |d: &str| sent.recent_load.iter().find(|l| l.date == d).unwrap().tss;
        assert!(tss("2031-03-02") > 0.0 && tss(WEEK) > 0.0, "{:?}", sent.recent_load);
        assert_eq!(tss("2031-03-05"), 0.0);
        assert_eq!(tss("2031-03-04"), 0.0);
        // A first solve, with no week before it solved.
        assert_eq!((sent.previous.clone(), sent.day_before.clone()), (None, None));
        assert_eq!(sent.edits, Some(json!({ "keeps": [] })));

        // Stored for A, as the planner answered.
        let stored = solved_weeks::get(pool, &a, WEEK).await.unwrap().unwrap();
        assert_eq!(stored, week);
        assert_eq!(
            stored.solution,
            serde_json::from_str::<SolveWeekResponse>(&solution(WEEK, "midweek_after_done_monday")).unwrap()
        );
        assert_eq!(
            (stored.solved_today.as_str(), stored.solved_now.as_str(), stored.solved_at),
            ("2031-03-05", "10:30", ms(NOW))
        );
        assert_eq!(stored.plans, input(WEEK, NOW, json!({})).plans);
        // B has no week, and can't reach A's.
        assert_eq!(solved_weeks::get(pool, &b, WEEK).await.unwrap(), None);
        assert!(solved_weeks::list(pool, &b, "2031-01-01", "2031-12-31").await.unwrap().is_empty());
        assert!(!solved_weeks::delete(pool, &b, WEEK).await.unwrap());
        assert!(solved_weeks::get(pool, &a, WEEK).await.unwrap().is_some());

        // B's own solve sends B's activity only, and no readiness (no nights).
        fake.lock().unwrap().answer = Some((200, solution(WEEK, "no_active_plan")));
        solve::solve(pool, &planner, &b, &input(WEEK, NOW, json!({}))).await.unwrap();
        let sent: SolveWeekRequest = serde_json::from_value(fake.lock().unwrap().seen[1].3.clone()).unwrap();
        let ids: Vec<&str> = sent.done.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["garmin:9"]);
        assert!(sent.readiness.is_empty());
        assert_eq!(sent.settings["distance_unit"], json!("km"));
        assert!(!sent.settings.contains_key("ftp_w"));
        // Each user keeps their own week.
        assert_eq!(solved_weeks::get(pool, &a, WEEK).await.unwrap().unwrap(), week);
        assert_ne!(solved_weeks::get(pool, &b, WEEK).await.unwrap().unwrap().solution, week.solution);
        db.close().await;
    }
}

#[tokio::test]
async fn the_next_solves_send_the_stored_placements_and_sunday() {
    for db in common::databases_with_users(&[A, B]).await {
        let pool = &db.pool;
        let (a, b) = (UserScope::system(A), UserScope::system(B));
        let (fake, planner) = start_fake().await;
        let answer = solution(WEEK, "midweek_after_done_monday");
        fake.lock().unwrap().answer = Some((200, answer.clone()));
        let first = solve::solve(pool, &planner, &a, &input(WEEK, NOW, json!({}))).await.unwrap();
        assert!(first.solution.day_after.is_some());

        // The same week again: its placements go back as `previous`, and the new answer replaces the old. The edits
        // stay as stored: only the user and the rules change them.
        let mut again = input(WEEK, "2031-03-06T09:30:00Z", json!({}));
        again.edits = None;
        let second = solve::solve(pool, &planner, &a, &again).await.unwrap();
        let sent: SolveWeekRequest = serde_json::from_value(fake.lock().unwrap().seen[1].3.clone()).unwrap();
        assert_eq!(sent.previous, Some(first.solution.placements.clone()));
        assert_eq!(sent.day_before, None);
        assert_eq!(sent.edits, None);
        let stored = solved_weeks::get(pool, &a, WEEK).await.unwrap().unwrap();
        assert_eq!(stored, second);
        assert_eq!((stored.solved_today.as_str(), stored.edits.clone()), ("2031-03-06", Some(json!({ "keeps": [] }))));

        // The week after: the stored week's Sunday goes as `day_before`; nothing to keep yet.
        let next = "2031-03-10";
        fake.lock().unwrap().answer = Some((200, solution(next, "week_not_started")));
        solve::solve(pool, &planner, &a, &input(next, "2031-03-06T09:30:00Z", json!({}))).await.unwrap();
        let sent: SolveWeekRequest = serde_json::from_value(fake.lock().unwrap().seen[2].3.clone()).unwrap();
        assert_eq!(sent.day_before, first.solution.day_after.clone());
        assert_eq!(sent.previous, None);
        // A week not started: nothing done and no readiness in it, the recent load to today.
        assert!(sent.done.is_empty());
        assert_eq!(sent.readiness, vec![]);
        assert_eq!(sent.recent_load.last().unwrap().date, "2031-03-06");
        let weeks = solved_weeks::list(pool, &a, WEEK, next).await.unwrap();
        assert_eq!(weeks.iter().map(|w| w.week_start.as_str()).collect::<Vec<_>>(), [WEEK, next]);

        // B's solves see none of A's weeks.
        fake.lock().unwrap().answer = Some((200, solution(next, "week_not_started")));
        solve::solve(pool, &planner, &b, &input(next, "2031-03-06T09:30:00Z", json!({}))).await.unwrap();
        let sent: SolveWeekRequest = serde_json::from_value(fake.lock().unwrap().seen[3].3.clone()).unwrap();
        assert_eq!((sent.previous, sent.day_before), (None, None));
        db.close().await;
    }
}

#[tokio::test]
async fn a_failed_solve_stores_nothing() {
    for db in common::databases_with_users(&[A]).await {
        let pool = &db.pool;
        let a = UserScope::system(A);
        let (fake, planner) = start_fake().await;
        fake.lock().unwrap().answer = Some((422, r#"{"code":"invalid_request","message":"plans"}"#.to_owned()));
        let err = solve::solve(pool, &planner, &a, &input(WEEK, NOW, json!({}))).await.unwrap_err();
        assert_eq!(err, SolveError::Planner(PlannerError::InvalidRequest));
        assert_eq!(err.code(), "planner_invalid_request");
        assert_eq!(solved_weeks::get(pool, &a, WEEK).await.unwrap(), None);

        let gone = Planner::new(&closed_port().await).unwrap();
        let err = solve::solve(pool, &gone, &a, &input(WEEK, NOW, json!({}))).await.unwrap_err();
        assert_eq!(err, SolveError::Planner(PlannerError::Unreachable));
        assert_eq!(solved_weeks::get(pool, &a, WEEK).await.unwrap(), None);

        // A week that doesn't start on a Monday never reaches the planner.
        let before = fake.lock().unwrap().seen.len();
        let err = solve::solve(pool, &planner, &a, &input("2031-03-04", NOW, json!({}))).await.unwrap_err();
        assert_eq!((err, err.code()), (SolveError::NotMonday, "not_monday"));
        assert_eq!(fake.lock().unwrap().seen.len(), before);
        db.close().await;
    }
}

#[tokio::test]
async fn stored_weeks_list_by_range_and_delete_one() {
    for db in common::databases_with_users(&[A]).await {
        let pool = &db.pool;
        let a = UserScope::system(A);
        let (fake, planner) = start_fake().await;
        for (week, now) in [("2031-03-03", NOW), ("2031-03-10", NOW), ("2031-03-17", NOW)] {
            fake.lock().unwrap().answer = Some((200, solution(week, "week_not_started")));
            solve::solve(pool, &planner, &a, &input(week, now, json!({}))).await.unwrap();
        }
        let listed = |from, to| {
            let pool = pool.clone();
            let a = a.clone();
            async move {
                solved_weeks::list(&pool, &a, from, to)
                    .await
                    .unwrap()
                    .into_iter()
                    .map(|w| w.week_start)
                    .collect::<Vec<_>>()
            }
        };
        assert_eq!(listed("2031-03-04", "2031-03-17").await, ["2031-03-10", "2031-03-17"]);
        assert!(solved_weeks::delete(pool, &a, "2031-03-10").await.unwrap());
        assert!(!solved_weeks::delete(pool, &a, "2031-03-10").await.unwrap());
        assert_eq!(listed("2031-01-01", "2031-12-31").await, ["2031-03-03", "2031-03-17"]);
        // An answer's later fields are kept.
        let mut extra: Map<String, Value> = serde_json::from_str(&solution("2031-03-24", "week_not_started")).unwrap();
        extra.insert("a_later_field".into(), json!({ "kept": true }));
        fake.lock().unwrap().answer = Some((200, Value::Object(extra).to_string()));
        solve::solve(pool, &planner, &a, &input("2031-03-24", NOW, json!({}))).await.unwrap();
        let stored = solved_weeks::get(pool, &a, "2031-03-24").await.unwrap().unwrap();
        assert_eq!(stored.solution.extra["a_later_field"], json!({ "kept": true }));
        db.close().await;
    }
}
