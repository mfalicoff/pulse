//! The JSON logs. In its own test binary: tracing caches which log lines are wanted per process, so a logger set for
//! one test while others run without one in the same process can miss lines.

use std::io::Write;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use pulse_api::app::{AppState, router};
use pulse_api::config::Config;
use serde_json::Value;
use tower::ServiceExt;

fn app(planner_url: &str) -> Router {
    let config = Config::load(|name| match name {
        "PULSE_DATABASE_URL" => Some("sqlite::memory:".to_owned()),
        "PULSE_PLANNER_URL" => Some(planner_url.to_owned()),
        "PULSE_READY_TIMEOUT_MS" => Some("500".to_owned()),
        _ => None,
    })
    .unwrap();
    router(AppState::from_config(&config).unwrap())
}

async fn closed_port() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    format!("http://{addr}")
}

async fn call(app: Router, req: Request<Body>) -> StatusCode {
    let res = app.oneshot(req).await.unwrap();
    let status = res.status();
    res.into_body().collect().await.unwrap();
    status
}

/// Collects what the logger writes.
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Captured {
    fn lines(&self) -> Vec<Value> {
        let text = String::from_utf8(self.0.lock().unwrap().clone()).unwrap();
        text.lines().map(|line| serde_json::from_str(line).expect("every log line is JSON")).collect()
    }
}

#[tokio::test(flavor = "current_thread")]
async fn logs_are_json_lines_carrying_the_request_id_and_route_not_the_path() {
    let captured = Captured::default();
    let writer = captured.clone();
    let _guard = tracing::subscriber::set_default(pulse_api::logging::subscriber("info", move || writer.clone()));

    let app = app(&closed_port().await);
    let req = Request::get("/readyz?invented=query").header("x-request-id", "log-test-1").body(Body::empty()).unwrap();
    let status = call(app.clone(), req).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let req =
        Request::get("/api/v1/users/invented-id").header("x-request-id", "log-test-2").body(Body::empty()).unwrap();
    call(app, req).await;

    let lines = captured.lines();
    let finished: Vec<&Value> = lines.iter().filter(|l| l["message"] == "request finished").collect();
    assert_eq!(finished.len(), 2, "{lines:#?}");

    assert_eq!(finished[0]["span"]["request_id"], "log-test-1");
    assert_eq!(finished[0]["span"]["route"], "/readyz");
    assert_eq!(finished[0]["span"]["method"], "GET");
    assert_eq!(finished[0]["status"], 503);
    assert!(finished[0]["latency_ms"].is_u64());

    assert_eq!(finished[1]["span"]["request_id"], "log-test-2");
    assert_eq!(finished[1]["span"]["route"], "unmatched");

    let failed = lines.iter().find(|l| l["message"] == "readiness check failed").expect("the planner check failed");
    assert_eq!(failed["check"], "planner");
    assert_eq!(failed["span"]["request_id"], "log-test-1");

    let text = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(!text.contains("invented=query"), "the query string is never logged");
    assert!(!text.contains("invented-id"), "the raw path is never logged");
}
