//! The skeleton's HTTP behaviour: health checks, readiness, request ids, error bodies and the JSON logs.

use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::get;
use axum::{Json, Router};
use http_body_util::BodyExt;
use pulse_api::app::{AppState, router};
use pulse_api::config::Config;
use serde_json::{Value, json};
use tower::ServiceExt;

fn config(database_url: &str, planner_url: &str) -> Config {
    Config::load(|name| match name {
        "PULSE_DATABASE_URL" => Some(database_url.to_owned()),
        "PULSE_PLANNER_URL" => Some(planner_url.to_owned()),
        "PULSE_READY_TIMEOUT_MS" => Some("500".to_owned()),
        _ => None,
    })
    .unwrap()
}

/// A stand-in for `pulse-planner` that answers `/healthz` with `status`, on a free local port.
async fn fake_planner(status: StatusCode) -> String {
    let app = Router::new().route("/healthz", get(move || async move { (status, Json(json!({ "status": "ok" }))) }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

/// A local address nothing listens on.
async fn closed_port() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    format!("http://{addr}")
}

async fn app(database_url: &str, planner_url: &str) -> Router {
    router(AppState::from_config(&config(database_url, planner_url)).unwrap())
}

async fn call(app: Router, req: Request<Body>) -> (StatusCode, axum::http::HeaderMap, Value) {
    let res = app.oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    (status, headers, body)
}

fn get_req(path: &str) -> Request<Body> {
    Request::get(path).body(Body::empty()).unwrap()
}

#[tokio::test]
async fn healthz_answers_without_any_dependency() {
    let app = app("sqlite:///nowhere/pulse.db", &closed_port().await).await;
    let (status, headers, body) = call(app, get_req("/healthz")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({ "status": "ok" }));
    assert!(headers.contains_key("x-request-id"));
}

#[tokio::test]
async fn readyz_is_ready_when_the_database_and_planner_answer() {
    let app = app("sqlite::memory:", &fake_planner(StatusCode::OK).await).await;
    let (status, _, body) = call(app, get_req("/readyz")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({ "status": "ready", "checks": { "database": "ok", "planner": "ok" } }));
}

#[tokio::test]
async fn readyz_names_an_unreachable_planner() {
    let app = app("sqlite::memory:", &closed_port().await).await;
    let (status, _, body) = call(app, get_req("/readyz")).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body, json!({ "status": "not_ready", "checks": { "database": "ok", "planner": "failing" } }));
}

#[tokio::test]
async fn readyz_counts_a_planner_error_as_failing() {
    let app = app("sqlite::memory:", &fake_planner(StatusCode::INTERNAL_SERVER_ERROR).await).await;
    let (status, _, body) = call(app, get_req("/readyz")).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["checks"]["planner"], "failing");
}

#[tokio::test]
async fn readyz_names_an_unreachable_database() {
    // A SQLite file in a folder that doesn't exist, opened read-write without create: it can't open.
    let app = app("sqlite:///nowhere/pulse-test.db?mode=rw", &fake_planner(StatusCode::OK).await).await;
    let (status, _, body) = call(app, get_req("/readyz")).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body, json!({ "status": "not_ready", "checks": { "database": "failing", "planner": "ok" } }));
}

#[tokio::test]
async fn readyz_times_out_a_planner_that_hangs() {
    let hanging = Router::new().route(
        "/healthz",
        get(|| async {
            tokio::time::sleep(Duration::from_secs(30)).await;
            "late"
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, hanging).await.unwrap() });

    let app = app("sqlite::memory:", &format!("http://{addr}")).await;
    let started = std::time::Instant::now();
    let (status, _, body) = call(app, get_req("/readyz")).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["checks"]["planner"], "failing");
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn keeps_a_well_formed_request_id_and_replaces_others() {
    let app = app("sqlite::memory:", &closed_port().await).await;

    let req = Request::get("/healthz").header("x-request-id", "client-id-123").body(Body::empty()).unwrap();
    let (_, headers, _) = call(app.clone(), req).await;
    assert_eq!(headers["x-request-id"], "client-id-123");

    let req = Request::get("/healthz").header("x-request-id", "not ok\"}").body(Body::empty()).unwrap();
    let (_, headers, _) = call(app, req).await;
    let id = headers["x-request-id"].to_str().unwrap();
    assert_ne!(id, "not ok\"}");
    assert!(uuid::Uuid::parse_str(id).is_ok());
}

#[tokio::test]
async fn an_unknown_path_is_an_error_body_with_the_request_id() {
    let app = app("sqlite::memory:", &closed_port().await).await;
    let (status, headers, body) = call(app, get_req("/api/v1/nothing")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], "not_found");
    assert_eq!(body["request_id"], headers["x-request-id"].to_str().unwrap());
    assert!(body["message"].is_string());
    assert!(body.get("fields").is_none());
}

#[tokio::test]
async fn a_wrong_method_is_an_error_body() {
    let app = app("sqlite::memory:", &closed_port().await).await;
    let req = Request::post("/healthz").body(Body::empty()).unwrap();
    let (status, headers, body) = call(app, req).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(body["code"], "method_not_allowed");
    assert_eq!(body["request_id"], headers["x-request-id"].to_str().unwrap());
}
