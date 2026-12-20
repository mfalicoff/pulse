//! The handlers against `contracts/openapi.yaml`, the contract the app's Dart client is generated from. Drift fails the
//! build:
//!
//! - the router's operations (`pulse_api::app::routes`) and the contract's are the same set, method and path template;
//! - every response the contract documents is served by an exchange below, and each exchange matches the contract: a
//!   documented status, the documented headers and a body valid against the response's schema. A request body is
//!   checked against the operation's `requestBody` schema too;
//! - the fallbacks' bodies (unknown path, wrong method) are the contract's `Error`.
//!
//! A new endpoint adds one exchange per documented response to `exchanges`.

mod common;

use std::collections::BTreeSet;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use axum::routing::get;
use axum::{Json, Router};
use base64::Engine;
use http_body_util::BodyExt;
use pulse_api::app::{AppState, router, routes};
use pulse_api::config::Config;
use serde_json::{Value, json};
use tower::ServiceExt;

const METHODS: [&str; 8] = ["get", "put", "post", "delete", "options", "head", "patch", "trace"];

/// A parsed OpenAPI 3.1 document and the checks of an exchange against it.
struct Contract {
    doc: Value,
}

/// One request and its response, as the router served it.
struct Exchange {
    method: String,
    uri: String,
    request_body: Option<Value>,
    status: StatusCode,
    headers: HeaderMap,
    /// A JSON body.
    body: Option<Value>,
    /// A body that isn't JSON (a file download), as its bytes.
    binary: Option<Vec<u8>>,
}

impl Contract {
    fn load() -> Self {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../contracts/openapi.yaml");
        Self::parse(&std::fs::read_to_string(path).expect("contracts/openapi.yaml is readable"))
    }

    fn parse(yaml: &str) -> Self {
        let doc: Value = serde_norway::from_str(yaml).expect("the contract is valid YAML");
        Contract { doc }
    }

    /// Every (method, path template) the contract documents.
    fn operations(&self) -> BTreeSet<(String, String)> {
        let mut ops = BTreeSet::new();
        for (path, item) in self.doc["paths"].as_object().into_iter().flatten() {
            for method in METHODS {
                if item.get(method).is_some() {
                    ops.insert((method.to_owned(), path.clone()));
                }
            }
        }
        ops
    }

    /// Every (method, path template, status) the contract documents.
    fn responses(&self) -> BTreeSet<(String, String, String)> {
        let mut all = BTreeSet::new();
        for (method, path) in self.operations() {
            for status in self.doc["paths"][&path][&method]["responses"].as_object().into_iter().flatten().map(|r| r.0)
            {
                all.insert((method.clone(), path.clone(), status.clone()));
            }
        }
        all
    }

    /// The path template a request path falls under. A literal segment wins over a parameter, as OpenAPI says.
    fn template(&self, uri: &str) -> Option<String> {
        let path = uri.split('?').next().unwrap_or(uri);
        let segments: Vec<&str> = path.split('/').collect();
        let mut best: Option<(usize, &String)> = None;
        for template in self.doc["paths"].as_object().into_iter().flatten().map(|p| p.0) {
            let parts: Vec<&str> = template.split('/').collect();
            if parts.len() != segments.len() {
                continue;
            }
            let mut literals = 0;
            let fits = parts.iter().zip(&segments).all(|(t, s)| {
                if t.starts_with('{') && t.ends_with('}') {
                    !s.is_empty()
                } else {
                    literals += 1;
                    t == s
                }
            });
            if fits && best.is_none_or(|(n, _)| literals > n) {
                best = Some((literals, template));
            }
        }
        best.map(|(_, t)| t.clone())
    }

    /// Follows a `$ref` inside the document; anything else is returned as is.
    fn deref<'a>(&'a self, value: &'a Value) -> &'a Value {
        match value.get("$ref").and_then(Value::as_str).and_then(|r| r.strip_prefix('#')) {
            Some(pointer) => self.deref(self.doc.pointer(pointer).unwrap_or(&Value::Null)),
            None => value,
        }
    }

    /// Validates `instance` against the schema at `pointer` (a JSON pointer into the document).
    fn validate(&self, pointer: &str, instance: &Value) -> Result<(), String> {
        // The document itself is the schema root, so its `#/components/...` references resolve; its OpenAPI keys
        // are unknown keywords to JSON Schema, and ignored.
        let mut root = self.doc.clone();
        root["$ref"] = json!(format!("#{}", fragment(pointer)));
        let validator = jsonschema::options()
            .with_draft(jsonschema::Draft::Draft202012)
            .build(&root)
            .unwrap_or_else(|e| panic!("the schema at {pointer} doesn't compile: {e}"));
        let errors: Vec<String> =
            validator.iter_errors(instance).map(|e| format!("{} at {}", e, e.instance_path())).collect();
        if errors.is_empty() { Ok(()) } else { Err(errors.join("; ")) }
    }

    /// Checks one exchange against the contract and returns the documented response it matched
    /// (method, path template, status key).
    fn check(&self, ex: &Exchange) -> Result<(String, String, String), String> {
        let what = format!("{} {}", ex.method.to_uppercase(), ex.uri);
        let template = self.template(&ex.uri).ok_or_else(|| format!("{what}: no path in the contract"))?;
        let op_pointer = format!("/paths/{}/{}", escape(&template), ex.method);
        let op = self.doc.pointer(&op_pointer).ok_or_else(|| format!("{what}: {template} has no {}", ex.method))?;

        let request_body = op.get("requestBody").map(|b| self.deref(b));
        match (&ex.request_body, request_body) {
            (Some(body), Some(spec)) => {
                if spec.pointer("/content/application~1json/schema").is_none() {
                    return Err(format!("{what}: the request body isn't JSON in the contract"));
                }
                let pointer =
                    format!("{}/content/application~1json/schema", self.pointer_of(&op_pointer, "requestBody"));
                self.validate(&pointer, body).map_err(|e| format!("{what}: request body: {e}"))?;
            }
            (Some(_), None) => return Err(format!("{what}: sends a body the contract doesn't take")),
            (None, Some(spec)) if spec["required"] == json!(true) => {
                return Err(format!("{what}: the contract requires a request body"));
            }
            (None, _) => {}
        }

        let code = ex.status.as_str().to_owned();
        let class = format!("{}XX", &code[..1]);
        let status = [code, class, "default".to_owned()]
            .into_iter()
            .find(|s| op["responses"].get(s).is_some())
            .ok_or_else(|| format!("{what}: status {} isn't documented", ex.status))?;
        let response_pointer = self.pointer_of(&op_pointer, &format!("responses/{status}"));
        let response = self.doc.pointer(&response_pointer).unwrap_or(&Value::Null);

        for (name, _) in response["headers"].as_object().into_iter().flatten() {
            if !ex.headers.contains_key(name.as_str()) {
                return Err(format!("{what}: no {name} header"));
            }
        }

        if ex.binary.is_some() {
            // A download: its content type must be one the contract documents, other than JSON.
            let documented: Vec<&String> = response["content"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|c| c.0)
                .filter(|t| t.as_str() != "application/json")
                .collect();
            let content_type = ex.headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
            if !documented.iter().any(|t| content_type.starts_with(t.as_str())) {
                return Err(format!(
                    "{what} {}: content type {content_type:?}, the contract documents {documented:?}",
                    ex.status
                ));
            }
            return Ok((ex.method.clone(), template, status));
        }
        match (response.pointer("/content/application~1json/schema"), &ex.body) {
            (Some(_), Some(body)) => {
                let content_type = ex.headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
                if !content_type.starts_with("application/json") {
                    return Err(format!("{what}: content type {content_type:?}, the contract says application/json"));
                }
                self.validate(&format!("{response_pointer}/content/application~1json/schema"), body)
                    .map_err(|e| format!("{what} {}: {e}", ex.status))?;
            }
            (Some(_), None) => return Err(format!("{what} {}: no body, the contract documents one", ex.status)),
            (None, Some(_)) => return Err(format!("{what} {}: a body the contract doesn't document", ex.status)),
            (None, None) if response.get("content").is_some() => {
                return Err(format!("{what} {}: the contract documents a body that isn't JSON", ex.status));
            }
            (None, None) => {}
        }
        Ok((ex.method.clone(), template, status))
    }

    /// The JSON pointer of `child` (slash-separated keys) under `parent`, through a `$ref` where `child` is one.
    fn pointer_of(&self, parent: &str, child: &str) -> String {
        let mut pointer = parent.to_owned();
        for key in child.split('/') {
            pointer = format!("{pointer}/{}", escape(key));
            let value = self.doc.pointer(&pointer).unwrap_or(&Value::Null);
            if let Some(target) = value.get("$ref").and_then(Value::as_str).and_then(|r| r.strip_prefix('#')) {
                pointer = target.to_owned();
            }
        }
        pointer
    }
}

/// A JSON pointer as a URI fragment: anything a fragment can't hold (the braces of `{id}`) percent-encoded.
fn fragment(pointer: &str) -> String {
    pointer
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' | b':' | b'@' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Escapes a JSON pointer token.
fn escape(token: &str) -> String {
    token.replace('~', "~0").replace('/', "~1")
}

// ---- The server ----

/// The router on a fresh, migrated SQLite file. Keep the directory alive as long as the router.
async fn app(planner_url: &str) -> (Router, tempfile::TempDir) {
    let (router, _pool, dir) = app_with_db(planner_url).await;
    (router, dir)
}

/// [`app`], and its database, to seed what no endpoint writes.
async fn app_with_db(planner_url: &str) -> (Router, sqlx::AnyPool, tempfile::TempDir) {
    app_with_settings(planner_url, &[]).await
}

/// [`app_with_db`], with extra settings (name and value).
async fn app_with_settings(planner_url: &str, settings: &[(&str, &str)]) -> (Router, sqlx::AnyPool, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let database_url = format!("sqlite://{}?mode=rwc", dir.path().join("pulse.db").display());
    let config = Config::load(|name| match name {
        "PULSE_DATABASE_URL" => Some(database_url.clone()),
        "PULSE_PLANNER_URL" => Some(planner_url.to_owned()),
        "PULSE_READY_TIMEOUT_MS" => Some("500".to_owned()),
        "PULSE_FILES_DIR" => Some(dir.path().join("files").display().to_string()),
        _ => settings.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned()),
    })
    .unwrap();
    let state = AppState::from_config(&config).unwrap();
    pulse_api::db::migrate(&state.db).await.unwrap();
    let pool = state.db.clone();
    (router(state), pool, dir)
}

/// A planner fixture's answer (`contracts/fixtures/planner/<function>/<name>.json`).
fn planner_answer(function: &str, name: &str) -> Value {
    let path = format!("{}/../../contracts/fixtures/planner/{function}/{name}.json", env!("CARGO_MANIFEST_DIR"));
    let case: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    case["output"].clone()
}

/// A stand-in for `pulse-planner` on a free local port: `/healthz`; `/build-plan` as the fixture with a realistic goal
/// time (failing for a race named "Invented failure"); `/solve-week` as an unstarted week, placed for the first plan.
async fn fake_planner() -> String {
    let build = |Json(body): Json<Value>| async move {
        if body["goal"]["race_name"] == "Invented failure" {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "code": "internal", "message": "failed" })));
        }
        (StatusCode::OK, Json(planner_answer("build-plan", "goal_time_realistic")))
    };
    let solve = |Json(body): Json<Value>| async move {
        let mut out = planner_answer("solve-week", "week_not_started");
        out["week_start"] = body["week_start"].clone();
        for p in out["placements"].as_array_mut().unwrap() {
            p["plan_id"] = body["plans"][0]["plan_id"].clone();
        }
        Json(out)
    };
    let app = Router::new()
        .route("/healthz", get(|| async { Json(json!({ "status": "ok" })) }))
        .route("/build-plan", axum::routing::post(build))
        .route("/solve-week", axum::routing::post(solve));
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

async fn send(app: &Router, method: &str, uri: &str, request_body: Option<Value>) -> Exchange {
    send_as(app, None, method, uri, request_body).await
}

/// [`send`] with `Authorization: Bearer <token>` when a token is given.
async fn send_as(app: &Router, token: Option<&str>, method: &str, uri: &str, request_body: Option<Value>) -> Exchange {
    send_with(app, token, method, uri, &[], request_body).await
}

/// [`send_as`] with extra request headers.
async fn send_with(
    app: &Router,
    token: Option<&str>,
    method: &str,
    uri: &str,
    headers: &[(&str, &str)],
    request_body: Option<Value>,
) -> Exchange {
    let mut req = Request::builder().method(method.to_uppercase().as_str()).uri(uri);
    if let Some(token) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    for (name, value) in headers {
        req = req.header(*name, *value);
    }
    let req = match &request_body {
        Some(b) => req
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(serde_json::to_vec(b).unwrap()))
            .unwrap(),
        None => req.body(Body::empty()).unwrap(),
    };
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.starts_with("application/json"));
    let (body, binary) = match (bytes.is_empty(), json) {
        (true, _) => (None, None),
        (false, true) => (Some(serde_json::from_slice(&bytes).expect("a JSON body")), None),
        (false, false) => (None, Some(bytes.to_vec())),
    };
    Exchange { method: method.to_owned(), uri: uri.to_owned(), request_body, status, headers, body, binary }
}

/// A field of an exchange's JSON body, as a string.
fn field(ex: &Exchange, pointer: &str) -> String {
    let body = ex.body.as_ref().unwrap_or_else(|| panic!("{} {}: no body", ex.method, ex.uri));
    body.pointer(pointer)
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("{} {}: no {pointer}", ex.method, ex.uri))
        .to_owned()
}

/// One exchange per response the contract documents.
/// An `Idempotency-Key` header.
fn keyed_pick(key: &'static str) -> Vec<(&'static str, &'static str)> {
    vec![("idempotency-key", key)]
}

async fn exchanges() -> Vec<Exchange> {
    let (up, up_db, _up_dir) = app_with_db(&fake_planner().await).await;
    let (planner_down, _down_dir) = app(&closed_port().await).await;
    let mut all = vec![
        send(&up, "get", "/healthz", None).await,
        send(&up, "get", "/readyz", None).await,
        send(&planner_down, "get", "/readyz", None).await,
        send(&up, "get", "/api/v1/server", None).await,
    ];

    // The admin: the first account, no invite.
    let admin_signup = json!({ "email": "admin@example.com", "password": "invented-pass-1", "device_name": "Phone A" });
    let admin = send(&up, "post", "/api/v1/auth/register", Some(admin_signup.clone())).await;
    let admin_token = field(&admin, "/access_token");
    let admin_id = field(&admin, "/account/id");
    let admin_refresh = field(&admin, "/refresh_token");
    all.push(admin);
    all.push(send(&up, "post", "/api/v1/auth/register", Some(admin_signup)).await);
    let no_invite = json!({ "email": "member@example.com", "password": "invented-pass-2", "device_name": "Phone B" });
    all.push(send(&up, "post", "/api/v1/auth/register", Some(no_invite)).await);

    // Invites.
    let admin_auth = Some(admin_token.as_str());
    let invite = send_as(&up, admin_auth, "post", "/api/v1/admin/invites", Some(json!({ "expires_in_days": 3 }))).await;
    let code = field(&invite, "/code");
    let used_invite = field(&invite, "/id");
    all.push(invite);
    all.push(send_as(&up, admin_auth, "post", "/api/v1/admin/invites", Some(json!({ "expires_in_days": 99 }))).await);
    all.push(send(&up, "post", "/api/v1/admin/invites", None).await);
    let member_signup = json!({
        "email": "member@example.com", "password": "invented-pass-2", "device_name": "Phone B", "invite_code": code,
    });
    let member = send(&up, "post", "/api/v1/auth/register", Some(member_signup)).await;
    let member_token = field(&member, "/access_token");
    all.push(send_as(&up, Some(&member_token), "post", "/api/v1/admin/invites", None).await);

    // Sign-in.
    let sign_in = json!({ "email": "admin@example.com", "password": "invented-pass-1", "device_name": "Tablet" });
    let second = send(&up, "post", "/api/v1/auth/sign-in", Some(sign_in)).await;
    let second_device = field(&second, "/device_id");
    all.push(second);
    let wrong = json!({ "email": "admin@example.com", "password": "not-the-password", "device_name": "Tablet" });
    all.push(send(&up, "post", "/api/v1/auth/sign-in", Some(wrong)).await);
    let blank = json!({ "email": "", "password": "", "device_name": "" });
    all.push(send(&up, "post", "/api/v1/auth/sign-in", Some(blank)).await);

    // Refresh.
    let refreshed =
        send(&up, "post", "/api/v1/auth/refresh", Some(json!({ "refresh_token": admin_refresh.clone() }))).await;
    let admin_token = field(&refreshed, "/access_token");
    let admin_auth = Some(admin_token.as_str());
    all.push(refreshed);
    all.push(send(&up, "post", "/api/v1/auth/refresh", Some(json!({ "refresh_token": "invented" }))).await);
    all.push(send(&up, "post", "/api/v1/auth/refresh", Some(json!({ "refresh_token": "" }))).await);

    // Too many attempts: a server that lets one through.
    let (limited, _limited_db, _limited_dir) =
        app_with_settings(&closed_port().await, &[("PULSE_AUTH_ADDRESS_BURST", "1")]).await;
    let signup = json!({ "email": "limit@example.com", "password": "invented-pass-1", "device_name": "Phone" });
    assert_eq!(send(&limited, "post", "/api/v1/auth/register", Some(signup.clone())).await.status, StatusCode::CREATED);
    all.push(send(&limited, "post", "/api/v1/auth/register", Some(signup)).await);
    let sign_in = json!({ "email": "limit@example.com", "password": "invented-pass-1", "device_name": "Phone" });
    all.push(send(&limited, "post", "/api/v1/auth/sign-in", Some(sign_in)).await);
    all.push(send(&limited, "post", "/api/v1/auth/refresh", Some(json!({ "refresh_token": "invented" }))).await);

    // The account and its devices.
    all.push(send_as(&up, admin_auth, "get", "/api/v1/me", None).await);
    all.push(send(&up, "get", "/api/v1/me", None).await);
    let profile = json!({ "email": "Admin@Example.com ", "name": "Alex" });
    all.push(send_as(&up, admin_auth, "put", "/api/v1/me", Some(profile.clone())).await);
    all.push(send_as(&up, admin_auth, "put", "/api/v1/me", Some(json!({ "email": "not-an-email" }))).await);
    all.push(send_as(&up, admin_auth, "put", "/api/v1/me", Some(json!({ "email": "member@example.com" }))).await);
    all.push(send(&up, "put", "/api/v1/me", Some(profile)).await);
    // The same password again, so the account deletes below still use it.
    let change = json!({ "current_password": "invented-pass-1", "new_password": "invented-pass-1" });
    all.push(send_as(&up, admin_auth, "post", "/api/v1/me/password", Some(change.clone())).await);
    let short = json!({ "current_password": "invented-pass-1", "new_password": "short" });
    all.push(send_as(&up, admin_auth, "post", "/api/v1/me/password", Some(short)).await);
    let wrong = json!({ "current_password": "not-the-password", "new_password": "invented-pass-9" });
    all.push(send_as(&up, admin_auth, "post", "/api/v1/me/password", Some(wrong.clone())).await);
    all.push(send(&up, "post", "/api/v1/me/password", Some(change)).await);
    {
        // A server that locks an account after one wrong password.
        let (locking, _db, _dir) =
            app_with_settings(&closed_port().await, &[("PULSE_AUTH_ACCOUNT_FAILURES", "1")]).await;
        let signup = json!({ "email": "lock@example.com", "password": "invented-pass-1", "device_name": "Phone" });
        let session = send(&locking, "post", "/api/v1/auth/register", Some(signup)).await;
        let token = field(&session, "/access_token");
        let first = send_as(&locking, Some(&token), "post", "/api/v1/me/password", Some(wrong.clone())).await;
        assert_eq!(first.status, StatusCode::FORBIDDEN);
        all.push(send_as(&locking, Some(&token), "post", "/api/v1/me/password", Some(wrong)).await);
    }
    all.push(send_as(&up, admin_auth, "get", "/api/v1/devices", None).await);
    all.push(send(&up, "get", "/api/v1/devices", None).await);
    all.push(send_as(&up, admin_auth, "delete", &format!("/api/v1/devices/{second_device}"), None).await);
    all.push(send_as(&up, admin_auth, "delete", &format!("/api/v1/devices/{second_device}"), None).await);
    all.push(send(&up, "delete", "/api/v1/devices/anything", None).await);

    // Jobs: one that failed after an earlier success, so every optional field is served, and one never run.
    {
        use pulse_api::jobs::repo::{self, RunStatus};
        let scope = pulse_api::scope::UserScope::system(admin_id.clone());
        let (t0, next) = (1_800_000_000_000, 1_800_003_600_000);
        repo::schedule(&up_db, &scope, "garmin_sync", t0).await.unwrap();
        repo::started(&up_db, &scope, "garmin_sync", t0).await.unwrap();
        repo::finished(&up_db, &scope, "garmin_sync", RunStatus::Ok, None, t0 + 1_000, next).await.unwrap();
        repo::started(&up_db, &scope, "garmin_sync", next).await.unwrap();
        repo::finished(
            &up_db,
            &scope,
            "garmin_sync",
            RunStatus::Failed,
            Some("key_expired"),
            next + 1_000,
            next + 3_600_000,
        )
        .await
        .unwrap();
        repo::schedule(&up_db, &scope, "score_refresh", next).await.unwrap();
    }
    all.push(send_as(&up, admin_auth, "get", "/api/v1/jobs", None).await);
    all.push(send(&up, "get", "/api/v1/jobs", None).await);
    all.push(send_as(&up, admin_auth, "get", "/api/v1/admin/jobs", None).await);
    all.push(send(&up, "get", "/api/v1/admin/jobs", None).await);
    all.push(send_as(&up, Some(&member_token), "get", "/api/v1/admin/jobs", None).await);
    // The admin's users, invites and planner status: as the admin, with no token, and as the member.
    for path in ["/api/v1/admin/users", "/api/v1/admin/invites", "/api/v1/admin/planner"] {
        all.push(send_as(&up, admin_auth, "get", path, None).await);
        all.push(send(&up, "get", path, None).await);
        all.push(send_as(&up, Some(&member_token), "get", path, None).await);
    }
    let open = send_as(&up, admin_auth, "post", "/api/v1/admin/invites", None).await;
    let open_invite = format!("/api/v1/admin/invites/{}", field(&open, "/id"));
    let used_invite = format!("/api/v1/admin/invites/{used_invite}");
    all.push(send_as(&up, Some(&member_token), "delete", &open_invite, None).await);
    all.push(send(&up, "delete", &open_invite, None).await);
    all.push(send_as(&up, admin_auth, "delete", &used_invite, None).await);
    all.push(send_as(&up, admin_auth, "delete", &open_invite, None).await);
    all.push(send_as(&up, admin_auth, "delete", &open_invite, None).await);
    // Health samples: a batch with one stored and one rejected sample, a refused envelope (an empty deletion id), and no token.
    let batch = json!({
        "source": "health_connect",
        "samples": [
            {
                "record_id": "invented-weight-1", "kind": "weight", "start": "2026-03-02T06:15:00Z",
                "utc_offset_min": 60, "origin": "com.example.scale", "weight": { "kg": 70.5 },
            },
            { "record_id": "invented-steps-1", "kind": "steps", "start": "2026-03-02T06:15:00Z", "utc_offset_min": 60 },
        ],
        "deleted_record_ids": ["invented-gone-1"],
    });
    all.push(send_as(&up, admin_auth, "post", "/api/v1/health/samples", Some(batch.clone())).await);
    let empty_deletion = json!({ "source": "healthkit", "samples": [], "deleted_record_ids": [""] });
    all.push(send_as(&up, admin_auth, "post", "/api/v1/health/samples", Some(empty_deletion)).await);
    all.push(send(&up, "post", "/api/v1/health/samples", Some(batch)).await);

    // Exercises: one of the account's own the same as a catalogue exercise, one with its own muscles, a refused one,
    // a name taken, and no token.
    let same_as = json!({ "name": "Invented Smith Squat", "same_as": "back_squat" });
    let created = send_as(&up, admin_auth, "post", "/api/v1/exercises", Some(same_as.clone())).await;
    let smith = field(&created, "/id");
    all.push(created);
    let own = json!({
        "name": "Invented Sled Push", "modifier": "machine",
        "muscles": [{ "muscle": "quads", "role": "primary" }, { "muscle": "calves", "role": "secondary" }],
    });
    let created = send_as(&up, admin_auth, "post", "/api/v1/exercises", Some(own.clone())).await;
    let sled = field(&created, "/id");
    all.push(created);
    let too_long = json!({ "name": "x".repeat(101), "same_as": "back_squat" });
    all.push(send_as(&up, admin_auth, "post", "/api/v1/exercises", Some(too_long.clone())).await);
    all.push(send_as(&up, admin_auth, "post", "/api/v1/exercises", Some(same_as.clone())).await);
    all.push(send(&up, "post", "/api/v1/exercises", Some(same_as.clone())).await);
    all.push(send_as(&up, admin_auth, "get", "/api/v1/exercises", None).await);
    all.push(send(&up, "get", "/api/v1/exercises", None).await);
    let renamed = json!({ "name": "Invented Smith Machine Squat", "same_as": "hack_squat" });
    all.push(send_as(&up, admin_auth, "put", &format!("/api/v1/exercises/{smith}"), Some(renamed.clone())).await);
    all.push(send_as(&up, admin_auth, "put", &format!("/api/v1/exercises/{smith}"), Some(too_long)).await);
    all.push(send_as(&up, admin_auth, "put", "/api/v1/exercises/back_squat", Some(renamed.clone())).await);
    all.push(send_as(&up, admin_auth, "put", &format!("/api/v1/exercises/{sled}"), Some(renamed.clone())).await);
    all.push(send(&up, "put", &format!("/api/v1/exercises/{smith}"), Some(renamed)).await);

    // Routines: one with a mapped and an unmapped exercise, a refused one, a name taken, and no token.
    let routine = json!({
        "name": "Invented Upper A", "usual_minutes": 55, "in_rotation": true,
        "exercises": [
            { "name": "Bench Press", "sets": 3, "reps_min": 6, "reps_max": 8 },
            { "name": "Invented Mystery Row", "sets": 2, "reps_min": 10 },
            { "name": "Sled", "exercise_id": sled.clone(), "sets": 2, "reps_min": 12 },
        ],
    });
    let created = send_as(&up, admin_auth, "post", "/api/v1/routines", Some(routine.clone())).await;
    let routine_id = field(&created, "/id");
    all.push(created);
    let no_sets = json!({ "name": "Invented Lower", "exercises": [{ "name": "Squat", "sets": 0, "reps_min": 5 }] });
    all.push(send_as(&up, admin_auth, "post", "/api/v1/routines", Some(no_sets.clone())).await);
    all.push(send_as(&up, admin_auth, "post", "/api/v1/routines", Some(routine.clone())).await);
    all.push(send(&up, "post", "/api/v1/routines", Some(routine.clone())).await);
    all.push(send_as(&up, admin_auth, "get", "/api/v1/routines", None).await);
    all.push(send(&up, "get", "/api/v1/routines", None).await);
    all.push(send_as(&up, admin_auth, "get", &format!("/api/v1/routines/{routine_id}"), None).await);
    all.push(send_as(&up, admin_auth, "get", "/api/v1/routines/invented-missing", None).await);
    all.push(send(&up, "get", &format!("/api/v1/routines/{routine_id}"), None).await);
    let lower = json!({ "name": "Invented Lower", "exercises": [{ "name": "Squat", "sets": 3, "reps_min": 5 }] });
    let other = send_as(&up, admin_auth, "post", "/api/v1/routines", Some(lower.clone())).await;
    let lower_id = field(&other, "/id");
    let path = format!("/api/v1/routines/{routine_id}");
    all.push(send_as(&up, admin_auth, "put", &path, Some(routine.clone())).await);
    all.push(send_as(&up, admin_auth, "put", &path, Some(no_sets)).await);
    all.push(send_as(&up, admin_auth, "put", "/api/v1/routines/invented-missing", Some(routine.clone())).await);
    all.push(send_as(&up, admin_auth, "put", &format!("/api/v1/routines/{lower_id}"), Some(routine.clone())).await);
    all.push(send(&up, "put", &path, Some(routine)).await);
    all.push(send_as(&up, admin_auth, "get", "/api/v1/exercises/unmapped", None).await);
    all.push(send(&up, "get", "/api/v1/exercises/unmapped", None).await);

    // Strength sessions: one titled with the routine's name (its template), one untitled (suggestions, then picked),
    // one imported with its sets; refused ranges, picks and a reused key; no token.
    let lifts = json!({
        "source": "health_connect",
        "samples": [
            { "record_id": "invented-lift-1", "kind": "workout", "start": "2026-03-02T17:00:00Z",
              "end": "2026-03-02T18:00:00Z", "utc_offset_min": 60,
              "workout": { "activity_type": "strength_training", "title": "invented upper a" } },
            { "record_id": "invented-lift-2", "kind": "workout", "start": "2026-03-04T17:00:00Z",
              "end": "2026-03-04T17:40:00Z", "utc_offset_min": 60,
              "workout": { "activity_type": "strength_training" } },
        ],
    });
    assert_eq!(send_as(&up, admin_auth, "post", "/api/v1/health/samples", Some(lifts)).await.status, StatusCode::OK);
    let csv = "Date;Exercise name;Sets;Repetitions;Weight (kg);Workout name;Minutes\n\
               2026-03-06;Bench Press;2;8;60;Invented Bench Day;40\n";
    let import = json!({
        "time_zone": "Europe/Paris",
        "file_base64": base64::engine::general_purpose::STANDARD.encode(csv),
    });
    assert_eq!(
        send_as(&up, admin_auth, "post", "/api/v1/imports/macrofactor", Some(import)).await.status,
        StatusCode::OK
    );
    let range = "/api/v1/strength-sessions?from=2026-03-01&to=2026-03-31&time_zone=Europe/Paris";
    all.push(send_as(&up, admin_auth, "get", range, None).await);
    all.push(send_as(&up, admin_auth, "get", "/api/v1/strength-sessions?from=2026-03-01&to=2026-09-01", None).await);
    all.push(send(&up, "get", range, None).await);
    let pick = json!({ "routine_id": routine_id.clone(), "time_zone": "Europe/Paris" });
    let lift = "/api/v1/strength-sessions/health_connect:invented-lift-2/routine";
    all.push(send_with(&up, admin_auth, "put", lift, &keyed_pick("invented-pick-1"), Some(pick.clone())).await);
    let first = "/api/v1/strength-sessions/health_connect:invented-lift-1/routine";
    all.push(send_with(&up, admin_auth, "put", first, &keyed_pick("invented-pick-1"), Some(pick.clone())).await);
    let missing = "/api/v1/strength-sessions/health_connect:invented-missing/routine";
    all.push(send_as(&up, admin_auth, "put", missing, Some(pick.clone())).await);
    all.push(send_as(&up, admin_auth, "put", lift, Some(json!({ "routine_id": "invented-missing" }))).await);
    all.push(send(&up, "put", lift, Some(pick)).await);
    // The routines again, now done (when within the last year) and in the rotation, and a refused time zone.
    all.push(send_as(&up, admin_auth, "get", "/api/v1/routines?time_zone=Europe/Paris", None).await);
    all.push(send_as(&up, admin_auth, "get", "/api/v1/routines?time_zone=Mars/Olympus", None).await);

    // Days: an invented night, steps, a run and two meals from the phone on 2026-03-04 (the strength sessions above
    // load the muscles and the routine is previewed); each score endpoint, a refused date and time zone, no token.
    let day = json!({
        "source": "health_connect",
        "samples": [
            { "record_id": "invented-night-1", "kind": "sleep", "start": "2026-03-03T22:30:00Z",
              "end": "2026-03-04T06:10:00Z", "utc_offset_min": 60,
              "sleep": { "stages": [
                  { "stage": "light", "start": "2026-03-03T22:40:00Z", "end": "2026-03-04T01:00:00Z" },
                  { "stage": "deep", "start": "2026-03-04T01:00:00Z", "end": "2026-03-04T02:30:00Z" },
                  { "stage": "rem", "start": "2026-03-04T02:30:00Z", "end": "2026-03-04T04:00:00Z" },
                  { "stage": "awake", "start": "2026-03-04T04:00:00Z", "end": "2026-03-04T04:10:00Z" },
                  { "stage": "light", "start": "2026-03-04T04:10:00Z", "end": "2026-03-04T06:10:00Z" } ] } },
            { "record_id": "invented-steps-2", "kind": "steps", "start": "2026-03-04T07:00:00Z",
              "end": "2026-03-04T11:00:00Z", "utc_offset_min": 60, "steps": { "count": 5200 } },
            { "record_id": "invented-run-1", "kind": "workout", "start": "2026-03-04T08:00:00Z",
              "end": "2026-03-04T08:40:00Z", "utc_offset_min": 60,
              "workout": { "activity_type": "running", "title": "invented easy run" } },
            { "record_id": "invented-meal-1", "kind": "nutrition", "start": "2026-03-04T07:30:00Z",
              "utc_offset_min": 60, "nutrition": { "meal_type": "breakfast", "energy_kcal": 520, "protein_g": 30,
              "carbohydrate_g": 70 } },
            { "record_id": "invented-meal-2", "kind": "nutrition", "start": "2026-03-04T12:30:00Z",
              "utc_offset_min": 60, "nutrition": { "meal_type": "lunch", "energy_kcal": 780, "protein_g": 45,
              "carbohydrate_g": 90 } },
            { "record_id": "invented-weight-2", "kind": "weight", "start": "2026-03-04T06:20:00Z",
              "utc_offset_min": 60, "weight": { "kg": 70.0 } },
        ],
    });
    assert_eq!(send_as(&up, admin_auth, "post", "/api/v1/health/samples", Some(day)).await.status, StatusCode::OK);
    for part in ["", "/recovery", "/strain", "/sleep", "/train"] {
        let uri = format!("/api/v1/days/2026-03-04{part}?time_zone=Europe/Paris");
        all.push(send_as(&up, admin_auth, "get", &uri, None).await);
        all.push(send_as(&up, admin_auth, "get", &format!("/api/v1/days/2026-02-30{part}"), None).await);
        all.push(
            send_as(&up, admin_auth, "get", &format!("/api/v1/days/2026-03-04{part}?time_zone=Mars/Base"), None).await,
        );
        all.push(send(&up, "get", &uri, None).await);
    }
    let uri = "/api/v1/days/2026-03-04/train?session_id=health_connect:invented-lift-1&time_zone=Europe/Paris";
    all.push(send_as(&up, admin_auth, "get", uri, None).await);
    let uri = "/api/v1/days/2026-03-04/train?session_id=health_connect:invented-nothing&time_zone=Europe/Paris";
    all.push(send_as(&up, admin_auth, "get", uri, None).await);
    for part in ["/recovery/range", "/strain/range", "/sleep/range"] {
        for range in ["week", "month", "six_months"] {
            let uri = format!("/api/v1/days/2026-03-04{part}?range={range}&time_zone=Europe/Paris");
            all.push(send_as(&up, admin_auth, "get", &uri, None).await);
        }
        all.push(send_as(&up, admin_auth, "get", &format!("/api/v1/days/2026-03-04{part}?range=year"), None).await);
        all.push(send_as(&up, admin_auth, "get", &format!("/api/v1/days/2026-03-04{part}"), None).await);
        all.push(send(&up, "get", &format!("/api/v1/days/2026-03-04{part}?range=week"), None).await);
    }

    // Deletes last: the routine, the exercise, each again (not found), and no token.
    all.push(send_as(&up, admin_auth, "delete", &path, None).await);
    all.push(send_as(&up, admin_auth, "delete", &path, None).await);
    all.push(send(&up, "delete", &path, None).await);
    let path = format!("/api/v1/exercises/{sled}");
    all.push(send_as(&up, admin_auth, "delete", &path, None).await);
    all.push(send_as(&up, admin_auth, "delete", &path, None).await);
    all.push(send(&up, "delete", &path, None).await);
    // Check-ins: one saved with every answer, read and listed; one for a day that hasn't started; a key reused on another day; no token.
    let check_in = json!({
        "utc_offset_min": 60,
        "soreness": { "quads": "sore", "hamstrings": "light", "glutes": "none", "calves": "none", "back": "very",
                      "chest_arms": "none" },
        "energy": 4, "alcohol_drinks": 2, "ill": false,
        "cycle": { "period_flow": "spotting", "symptoms": ["cramps", "poor_sleep"] },
    });
    let keyed = |key: &'static str| vec![("idempotency-key", key)];
    let uri = "/api/v1/check-ins/2026-03-02";
    all.push(send_with(&up, admin_auth, "put", uri, &keyed("invented-key-1"), Some(check_in.clone())).await);
    let future = "/api/v1/check-ins/2999-01-01";
    all.push(send_as(&up, admin_auth, "put", future, Some(json!({ "utc_offset_min": 0 }))).await);
    let other_day = "/api/v1/check-ins/2026-03-03";
    all.push(send_with(&up, admin_auth, "put", other_day, &keyed("invented-key-1"), Some(check_in.clone())).await);
    all.push(send(&up, "put", uri, Some(check_in)).await);
    all.push(send_as(&up, admin_auth, "get", uri, None).await);
    all.push(send_as(&up, admin_auth, "get", "/api/v1/check-ins/2026-02-30", None).await);
    all.push(send_as(&up, admin_auth, "get", other_day, None).await);
    all.push(send(&up, "get", uri, None).await);
    all.push(send_as(&up, admin_auth, "get", "/api/v1/check-ins?from=2026-03-01&to=2026-03-31", None).await);
    all.push(send_as(&up, admin_auth, "get", "/api/v1/check-ins?from=2026-03-31&to=2026-03-01", None).await);
    all.push(send(&up, "get", "/api/v1/check-ins?from=2026-03-01&to=2026-03-31", None).await);

    // Garmin: the server without a server key refuses to store a key; on one with a key and a fake Garmin, every
    // answer before and after connecting.
    let garmin_key =
        json!({ "key": common::fake_garmin::jwt(chrono::Utc::now().timestamp() + 90 * 86_400, "invented") });
    all.push(send_as(&up, admin_auth, "put", "/api/v1/garmin/key", Some(garmin_key.clone())).await);
    {
        let (garmin, garmin_url) = common::fake_garmin::start().await;
        let garmin_files = tempfile::tempdir().unwrap();
        let g = common::fake_garmin::app(&up_db, garmin_files.path(), &garmin_url);
        all.push(send_as(&g, admin_auth, "get", "/api/v1/garmin", None).await);
        all.push(send(&g, "get", "/api/v1/garmin", None).await);
        all.push(send_as(&g, admin_auth, "post", "/api/v1/garmin/sync", None).await);
        all.push(send(&g, "post", "/api/v1/garmin/sync", None).await);
        all.push(send_as(&g, admin_auth, "delete", "/api/v1/garmin/key", None).await);
        all.push(send(&g, "delete", "/api/v1/garmin/key", None).await);
        all.push(send_as(&g, admin_auth, "put", "/api/v1/garmin/key", Some(json!({ "key": "short" }))).await);
        all.push(send(&g, "put", "/api/v1/garmin/key", Some(garmin_key.clone())).await);
        garmin.lock().unwrap().refuse_key = Some(401);
        all.push(send_as(&g, admin_auth, "put", "/api/v1/garmin/key", Some(garmin_key.clone())).await);
        garmin.lock().unwrap().refuse_key = Some(503);
        all.push(send_as(&g, admin_auth, "put", "/api/v1/garmin/key", Some(garmin_key.clone())).await);
        garmin.lock().unwrap().refuse_key = None;
        all.push(send_as(&g, admin_auth, "put", "/api/v1/garmin/key", Some(garmin_key)).await);
        let scope = pulse_api::scope::UserScope::system(admin_id.clone());
        pulse_api::garmin::store::finish_sync(&up_db, &scope, "2026-10-23", "2026-12-20", 1_800_000_000_000)
            .await
            .unwrap();
        all.push(send_as(&g, admin_auth, "get", "/api/v1/garmin", None).await);
        all.push(send_as(&g, admin_auth, "post", "/api/v1/garmin/sync", None).await);
        all.push(send_as(&g, admin_auth, "delete", "/api/v1/garmin/key", None).await);
    }
    // intervals.icu: the server without a server key refuses to store a key; on one with a key, every answer before
    // and after connecting, with a last send (intervals.icu itself isn't reached: nothing was sent).
    let intervals_key = json!({ "key": "inventedIntervalsKey42" });
    all.push(send_as(&up, admin_auth, "put", "/api/v1/intervals/key", Some(intervals_key.clone())).await);
    {
        let intervals_files = tempfile::tempdir().unwrap();
        let i = common::fake_garmin::app(&up_db, intervals_files.path(), "http://127.0.0.1:9");
        all.push(send_as(&i, admin_auth, "get", "/api/v1/intervals", None).await);
        all.push(send(&i, "get", "/api/v1/intervals", None).await);
        all.push(send_as(&i, admin_auth, "post", "/api/v1/intervals/send", None).await);
        all.push(send(&i, "post", "/api/v1/intervals/send", None).await);
        all.push(send_as(&i, admin_auth, "delete", "/api/v1/intervals/key", None).await);
        all.push(send(&i, "delete", "/api/v1/intervals/key", None).await);
        all.push(send_as(&i, admin_auth, "put", "/api/v1/intervals/key", Some(json!({ "key": "short" }))).await);
        all.push(send(&i, "put", "/api/v1/intervals/key", Some(intervals_key.clone())).await);
        all.push(send_as(&i, admin_auth, "put", "/api/v1/intervals/key", Some(intervals_key)).await);
        let scope = pulse_api::scope::UserScope::system(admin_id.clone());
        let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 20).unwrap();
        let last = pulse_api::send_workouts::LastSend {
            at: chrono::DateTime::from_timestamp_millis(1_800_000_000_000).unwrap(),
            workouts: 4,
            sent: 3,
            error: Some("intervals.icu is busy. The next send tries again.".into()),
            first: day,
            last: day + chrono::TimeDelta::days(6),
        };
        pulse_api::send_workouts::repo::set_last_send(&up_db, &scope, &last).await.unwrap();
        all.push(send_as(&i, admin_auth, "get", "/api/v1/intervals", None).await);
        all.push(send_as(&i, admin_auth, "post", "/api/v1/intervals/send", None).await);
        all.push(send_as(&i, admin_auth, "delete", "/api/v1/intervals/key", None).await);
    }
    // Imports: none yet, a CSV, the last import, a rejected file, a bad time zone, a file too large, and no token.
    all.push(send_as(&up, admin_auth, "get", "/api/v1/imports/macrofactor", None).await);
    let csv = base64::engine::general_purpose::STANDARD
        .encode("date,exercise,sets,reps,weight (kg)\n2026-03-02,Back Squat,3,5,100\n2026-03-02,Bench Press,2,8,60\n");
    let import = json!({ "time_zone": "Europe/Paris", "file_base64": csv });
    all.push(send_as(&up, admin_auth, "post", "/api/v1/imports/macrofactor", Some(import.clone())).await);
    all.push(send_as(&up, admin_auth, "get", "/api/v1/imports/macrofactor", None).await);
    let empty = json!({ "time_zone": "Europe/Paris", "file_base64": "" });
    all.push(send_as(&up, admin_auth, "post", "/api/v1/imports/macrofactor", Some(empty)).await);
    let nowhere = json!({ "time_zone": "Mars/Olympus_Mons", "file_base64": "%%%" });
    all.push(send_as(&up, admin_auth, "post", "/api/v1/imports/macrofactor", Some(nowhere)).await);
    let huge = json!({ "time_zone": "UTC", "file_base64": "A".repeat(70 * 1024 * 1024) });
    all.push(send_as(&up, admin_auth, "post", "/api/v1/imports/macrofactor", Some(huge)).await);
    all.push(send(&up, "post", "/api/v1/imports/macrofactor", Some(import)).await);
    all.push(send(&up, "get", "/api/v1/imports/macrofactor", None).await);

    // Zones: power set up (FTP) and heart rate with custom bounds; one refused; a suggestion accepted and one dismissed,
    // each again (not found); the zones on a date and the latest with a pending suggestion; the preferences; no token.
    {
        use pulse_api::zones::repo::{self as zones, NewSuggestion};
        use pulse_api::zones::{ThresholdName, ThresholdSource, ZoneKind};
        let power = json!({
            "effective_from": "2026-03-01", "method": "coggan",
            "thresholds": { "ftp_w": { "value": 250, "source": "test", "measured_on": "2026-02-27" } },
        });
        all.push(send_as(&up, admin_auth, "put", "/api/v1/zones/power", Some(power.clone())).await);
        let custom = json!({
            "effective_from": "2026-03-01", "method": "custom", "bounds": [130, 145, 160, 175],
            "thresholds": { "max_hr_bpm": { "value": 190, "source": "manual" } },
        });
        all.push(send_as(&up, admin_auth, "put", "/api/v1/zones/heart_rate_running", Some(custom)).await);
        let refused = json!({ "effective_from": "2999-01-01", "method": "css" });
        all.push(send_as(&up, admin_auth, "put", "/api/v1/zones/power", Some(refused)).await);
        all.push(send(&up, "put", "/api/v1/zones/power", Some(power)).await);

        let scope = pulse_api::scope::UserScope::system(admin_id.clone());
        let suggestion = |threshold, value, source| NewSuggestion {
            kind: ZoneKind::Power,
            threshold,
            value,
            source,
            detected_on: "2026-03-03".to_owned(),
            basis: [("best_20min_w".to_owned(), 281.0), ("days".to_owned(), 90.0)].into(),
            derived: None,
        };
        let at = 1_772_600_000_000;
        let stored = |s| match s {
            zones::Suggested::Stored(id) => id,
            other => panic!("not stored: {other:?}"),
        };
        let accepted = stored(
            zones::suggest(&up_db, &scope, &suggestion(ThresholdName::FtpW, 262, ThresholdSource::Workout), at)
                .await
                .unwrap(),
        );
        let path = format!("/api/v1/zone-suggestions/{accepted}/accept");
        let today = json!({ "effective_from": "2026-03-04" });
        all.push(send_as(&up, admin_auth, "post", &path, Some(json!({ "effective_from": "2026-02-30" }))).await);
        all.push(send_as(&up, admin_auth, "post", &path, Some(today.clone())).await);
        all.push(send_as(&up, admin_auth, "post", &path, Some(today.clone())).await);
        all.push(send(&up, "post", &path, Some(today)).await);
        let dismissed = stored(
            zones::suggest(&up_db, &scope, &suggestion(ThresholdName::FtpW, 240, ThresholdSource::Garmin), at)
                .await
                .unwrap(),
        );
        let path = format!("/api/v1/zone-suggestions/{dismissed}/dismiss");
        all.push(send_as(&up, admin_auth, "post", &path, None).await);
        all.push(send_as(&up, admin_auth, "post", &path, None).await);
        all.push(send(&up, "post", &path, None).await);
        zones::suggest(&up_db, &scope, &suggestion(ThresholdName::FtpW, 270, ThresholdSource::Garmin), at)
            .await
            .unwrap();
        all.push(send_as(&up, admin_auth, "get", "/api/v1/zones", None).await);
        all.push(send_as(&up, admin_auth, "get", "/api/v1/zones?date=2026-03-02", None).await);
        all.push(send_as(&up, admin_auth, "get", "/api/v1/zones?date=2026-02-30", None).await);
        all.push(send(&up, "get", "/api/v1/zones", None).await);
        let preferences = json!({ "update_from_garmin": false });
        all.push(send_as(&up, admin_auth, "put", "/api/v1/zone-preferences", Some(preferences.clone())).await);
        all.push(send(&up, "put", "/api/v1/zone-preferences", Some(preferences)).await);
    }

    // Workouts: three earlier runs and one with recovery heart rate (metrics, the usual drop, the watch's values), a
    // phone workout without streams; refused parameters, an unknown workout and no token.
    {
        use common::workouts::Run;
        let scope = pulse_api::scope::UserScope::system(admin_id.clone());
        let start = 1_935_752_400; // 2031-05-05T13:00:00Z
        for (i, after) in [(1, (140, 120)), (2, (130, 110)), (3, (120, 100))] {
            Run { after: Some(after), ..Run::new(9000 + i, start - i * 86_400) }.save(&up_db, &scope).await;
        }
        Run { after: Some((125, 105)), ..Run::new(9100, start) }.save(&up_db, &scope).await;
        let list = "/api/v1/workouts?from=2031-05-01&to=2031-05-31&time_zone=Europe/Paris";
        all.push(send_as(&up, admin_auth, "get", list, None).await);
        all.push(send_as(&up, admin_auth, "get", "/api/v1/workouts?from=2031-05-01&to=2031-09-01", None).await);
        all.push(send(&up, "get", list, None).await);
        let detail = "/api/v1/workouts/garmin:9100?time_zone=Europe/Paris&distance_unit=mi";
        let shown = send_as(&up, admin_auth, "get", detail, None).await;
        let body = shown.body.clone().unwrap();
        for pointer in [
            "/metrics/recovery_hr/drop_60_bpm",
            "/metrics/time_in_zones/0/zones/0",
            "/metrics/splits/0",
            "/usual_recovery/drop_60_bpm",
            "/recorded/running_dynamics",
            "/recorded/training_effect_aerobic",
        ] {
            assert!(body.pointer(pointer).is_some(), "the detail exercises {pointer}: {body}");
        }
        all.push(shown);
        let lift = "/api/v1/workouts/health_connect:invented-lift-1?time_zone=Europe/Paris";
        all.push(send_as(&up, admin_auth, "get", lift, None).await);
        all.push(send_as(&up, admin_auth, "get", "/api/v1/workouts/garmin:9100?distance_unit=yards", None).await);
        all.push(send_as(&up, admin_auth, "get", "/api/v1/workouts/garmin:424242", None).await);
        all.push(send(&up, "get", detail, None).await);

        // Streams: a run with a route (and zones on the route), a phone workout without streams, a refused time
        // zone, an unknown workout and no token.
        Run { gps: true, ..Run::new(9200, start + 3 * 3600) }.save(&up_db, &scope).await;
        let streams = "/api/v1/workouts/garmin:9200/streams?time_zone=Europe/Paris";
        let shown = send_as(&up, admin_auth, "get", streams, None).await;
        let body = shown.body.clone().unwrap();
        for pointer in [
            "/streams/heart_rate_bpm/values/0",
            "/streams/pace_s_per_km",
            "/route/points/1/altitude_m",
            "/route/points/1/heart_rate_zone",
            "/route/heart_rate_zone_kind",
        ] {
            assert!(body.pointer(pointer).is_some(), "the streams exercise {pointer}: {body}");
        }
        all.push(shown);
        let lift = "/api/v1/workouts/health_connect:invented-lift-1/streams?time_zone=Europe/Paris";
        all.push(send_as(&up, admin_auth, "get", lift, None).await);
        all.push(
            send_as(&up, admin_auth, "get", "/api/v1/workouts/garmin:9200/streams?time_zone=Mars/Olympus", None).await,
        );
        all.push(send_as(&up, admin_auth, "get", "/api/v1/workouts/garmin:424242/streams", None).await);
        all.push(send(&up, "get", streams, None).await);
    }

    // Settings: the units and the calculations saved, every section read; no token.
    {
        let units = json!({
            "distance": "mi", "weight": "lb", "temperature": "f", "pool": "yd", "week_start": "sunday", "clock": "12h",
        });
        all.push(send_as(&up, admin_auth, "put", "/api/v1/settings/units", Some(units.clone())).await);
        all.push(send(&up, "put", "/api/v1/settings/units", Some(units)).await);
        let calculations = json!({ "sex": "male" });
        all.push(send_as(&up, admin_auth, "put", "/api/v1/settings/calculations", Some(calculations.clone())).await);
        all.push(send(&up, "put", "/api/v1/settings/calculations", Some(calculations)).await);
        all.push(send_as(&up, admin_auth, "get", "/api/v1/settings", None).await);
        all.push(send(&up, "get", "/api/v1/settings", None).await);
    }

    // Plans: a running plan from a template started (201), a second refused (409) then merged (200), a bad one (400); the list and one
    // plan (and an unknown one); a pause, a refused priority (409) and a bad name (400); the planning settings saved,
    // refused and read; no token.
    {
        let plan = json!({
            "name": "Invented 10K", "sport": "run", "goal_type": "event", "start_date": "2030-01-07",
            "end_date": "2030-03-10", "priority": "primary",
            "goal": {
                "template": "5k-10k", "event_name": "Invented 10K", "distance_km": 10, "target_seconds": 2700,
                "sessions_per_week": 3, "long_run_day": 5, "recent_race": { "distance_km": 5, "seconds": 1500 },
            },
        });
        let started = send_as(&up, admin_auth, "post", "/api/v1/plans?time_zone=Europe/Paris", Some(plan)).await;
        let id = started.body.as_ref().unwrap()["id"].as_str().unwrap().to_owned();
        all.push(started);
        let base = json!({
            "name": "Invented base", "sport": "run", "goal_type": "habit", "start_date": "2030-01-07",
            "goal": { "sessions_per_week": 3, "weekly_distance_km": 30 },
        });
        all.push(send_as(&up, admin_auth, "post", "/api/v1/plans", Some(base.clone())).await);
        let mut merged = base.clone();
        merged["merge"] = json!(true);
        all.push(send_as(&up, admin_auth, "post", "/api/v1/plans", Some(merged)).await);
        let mut bad = base;
        bad["goal"] = json!({ "metric": "ftp" });
        all.push(send_as(&up, admin_auth, "post", "/api/v1/plans", Some(bad.clone())).await);
        all.push(send(&up, "post", "/api/v1/plans", Some(bad)).await);
        all.push(send_as(&up, admin_auth, "get", "/api/v1/plans", None).await);
        all.push(send_as(&up, admin_auth, "get", "/api/v1/plans?time_zone=Nowhere/Invented", None).await);
        all.push(send(&up, "get", "/api/v1/plans", None).await);
        let one = format!("/api/v1/plans/{id}");
        all.push(send_as(&up, admin_auth, "get", &one, None).await);
        all.push(send_as(&up, admin_auth, "get", &format!("{one}?time_zone=Nowhere/Invented"), None).await);

        // A preview: a triathlon taking the running plans in (built and solved), a cycling plan (not built), a
        // running plan refused (409), a bad one (400), the planner failing (503); no token.
        let tri = json!({
            "name": "Invented Olympic", "sport": "triathlon", "goal_type": "event", "start_date": "2030-02-04",
            "end_date": "2030-06-23", "merge": true,
            "goal": { "event_name": "Invented Olympic", "race_type": "olympic", "target_seconds": 9400 },
        });
        let preview = "/api/v1/plans/preview?time_zone=Europe/Paris";
        let built = send_as(&up, admin_auth, "post", preview, Some(tri.clone())).await;
        assert!(built.body.as_ref().unwrap()["first_week"]["sessions"].as_array().is_some_and(|s| !s.is_empty()));
        all.push(built);
        let ride = json!({
            "name": "Invented rides", "sport": "bike", "goal_type": "habit", "start_date": "2030-01-07",
            "goal": { "weekly_hours": 4 },
        });
        all.push(send_as(&up, admin_auth, "post", preview, Some(ride)).await);
        let mut run = tri.clone();
        run["sport"] = json!("run");
        run["merge"] = json!(false);
        run["goal"] = json!({ "event_name": "Invented 10K", "distance_km": 10 });
        all.push(send_as(&up, admin_auth, "post", preview, Some(run)).await);
        let mut short = tri.clone();
        short["end_date"] = json!("2030-02-20");
        all.push(send_as(&up, admin_auth, "post", preview, Some(short)).await);
        let mut failing = tri.clone();
        failing["goal"]["event_name"] = json!("Invented failure");
        all.push(send_as(&up, admin_auth, "post", preview, Some(failing)).await);
        all.push(send(&up, "post", preview, Some(tri)).await);
        all.push(send_as(&up, admin_auth, "get", "/api/v1/plans/no-such-plan", None).await);
        all.push(send(&up, "get", &one, None).await);
        let pause = json!({ "status": "paused", "name": "Invented 10K, paused" });
        all.push(send_as(&up, admin_auth, "patch", &format!("{one}?time_zone=Europe/Paris"), Some(pause)).await);
        let primary = json!({ "priority": "primary" });
        all.push(send_as(&up, admin_auth, "patch", &one, Some(primary.clone())).await);
        all.push(send_as(&up, admin_auth, "patch", &one, Some(json!({ "name": "   " }))).await);
        all.push(send_as(&up, admin_auth, "patch", "/api/v1/plans/no-such-plan", Some(primary.clone())).await);
        all.push(send(&up, "patch", &one, Some(primary)).await);

        let settings = json!({ "settings": { "rest_days": [0], "activities": [] } });
        all.push(send_as(&up, admin_auth, "put", "/api/v1/planning-settings", Some(settings.clone())).await);
        let owned = json!({ "settings": { "ftp_w": 250 } });
        all.push(send_as(&up, admin_auth, "put", "/api/v1/planning-settings", Some(owned)).await);
        all.push(send(&up, "put", "/api/v1/planning-settings", Some(settings)).await);
        all.push(send_as(&up, admin_auth, "get", "/api/v1/planning-settings", None).await);
        all.push(send(&up, "get", "/api/v1/planning-settings", None).await);

        // A solved week (two plans' sessions, one dropped), read; a day that isn't a Monday, a week never solved, no
        // token.
        let case = common::fixtures::cases("planner", "solve-week")
            .into_iter()
            .find(|c| c.name == "solve-week/two_plans.json")
            .unwrap();
        let mut plans = case.input["plans"].clone();
        plans[0]["plan_id"] = json!(id);
        let solution = serde_json::to_string(&case.output).unwrap().replace("\"plan-1\"", &format!("\"{id}\""));
        let week = pulse_api::solved_weeks::SolvedWeek {
            week_start: case.input["week_start"].as_str().unwrap().to_owned(),
            plans: plans.as_array().unwrap().clone(),
            edits: None,
            pins: vec![],
            solution: serde_json::from_str(&solution).unwrap(),
            solved_today: case.input["today"].as_str().unwrap().to_owned(),
            solved_now: case.input["now"].as_str().unwrap().to_owned(),
            solved_at: pulse_api::db::now_ms(),
        };
        let scope = pulse_api::scope::UserScope::system(admin_id.clone());
        pulse_api::solved_weeks::save(&up_db, &scope, &week).await.unwrap();
        let solved = format!("/api/v1/plan-weeks/{}", week.week_start);
        all.push(send_as(&up, admin_auth, "get", &solved, None).await);
        all.push(send_as(&up, admin_auth, "get", "/api/v1/plan-weeks/2027-02-16", None).await);
        all.push(send_as(&up, admin_auth, "get", "/api/v1/plan-weeks/2030-01-07", None).await);
        all.push(send(&up, "get", &solved, None).await);

        // A session of a week ahead: its moves; moved (and refused days), skipped; a session not in the week, a week
        // over, not a Monday, no token; the moves with the planner down.
        let ahead = pulse_api::solved_weeks::SolvedWeek { week_start: "2031-03-03".into(), ..week.clone() };
        pulse_api::solved_weeks::save(&up_db, &scope, &ahead).await.unwrap();
        let over = pulse_api::solved_weeks::SolvedWeek { week_start: "2020-01-06".into(), ..week.clone() };
        pulse_api::solved_weeks::save(&up_db, &scope, &over).await.unwrap();
        let placed = &week.solution.placements[0];
        let (sid, day) = (placed["session"]["id"].as_str().unwrap(), placed["day"].as_u64().unwrap());
        let to = json!({ "weekday": (day + 1) % 7 });
        let session = format!("/api/v1/plan-weeks/2031-03-03/sessions/{sid}");
        let over_session = format!("/api/v1/plan-weeks/2020-01-06/sessions/{sid}");
        all.push(send_as(&up, admin_auth, "get", &format!("{session}/moves"), None).await);
        all.push(send_as(&up, admin_auth, "get", "/api/v1/plan-weeks/2031-03-04/sessions/x/moves", None).await);
        all.push(send_as(&up, admin_auth, "get", "/api/v1/plan-weeks/2031-03-03/sessions/x/moves", None).await);
        all.push(send_as(&up, admin_auth, "get", &format!("{over_session}/moves"), None).await);
        all.push(send(&up, "get", &format!("{session}/moves"), None).await);
        all.push(send_as(&up, admin_auth, "post", &format!("{session}/move"), Some(to.clone())).await);
        all.push(send_as(&up, admin_auth, "post", &format!("{session}/move"), Some(json!({ "weekday": day }))).await);
        all.push(
            send_as(&up, admin_auth, "post", "/api/v1/plan-weeks/2031-03-03/sessions/x/move", Some(to.clone())).await,
        );
        all.push(send_as(&up, admin_auth, "post", &format!("{over_session}/move"), Some(to.clone())).await);
        all.push(send(&up, "post", &format!("{session}/move"), Some(to)).await);
        all.push(send_as(&up, admin_auth, "post", &format!("{session}/skip"), None).await);
        all.push(send_as(&up, admin_auth, "post", "/api/v1/plan-weeks/2031-03-04/sessions/x/skip", None).await);
        all.push(send_as(&up, admin_auth, "post", "/api/v1/plan-weeks/2031-03-03/sessions/x/skip", None).await);
        all.push(send_as(&up, admin_auth, "post", &format!("{over_session}/skip"), None).await);
        all.push(send(&up, "post", &format!("{session}/skip"), None).await);

        let (down, down_db, _down_db_dir) = app_with_db(&closed_port().await).await;
        let down_signup =
            json!({ "email": "down@example.com", "password": "invented-pass-3", "device_name": "Phone C" });
        let down_account = send(&down, "post", "/api/v1/auth/register", Some(down_signup)).await;
        let down_token = field(&down_account, "/access_token");
        let down_scope = pulse_api::scope::UserScope::system(field(&down_account, "/account/id"));
        pulse_api::solved_weeks::save(&down_db, &down_scope, &ahead).await.unwrap();
        all.push(send_as(&down, Some(&down_token), "get", &format!("{session}/moves"), None).await);
        // One session to the watch: a ride (intervals.icu can't be reached, so the answer says why, and the week then
        // shows it), strength (nothing for the watch), one the week doesn't place, a day that isn't a Monday, no
        // token; then the server without a server key. Its FIT file, and the same refusals.
        let session = |id: &str, what: &str| format!("/api/v1/plan-weeks/{}/sessions/{id}/{what}", week.week_start);
        {
            let files = tempfile::tempdir().unwrap();
            let i = common::fake_garmin::app(&up_db, files.path(), "http://127.0.0.1:9");
            let key = json!({ "key": "inventedIntervalsKey42" });
            all.push(send_as(&i, admin_auth, "put", "/api/v1/intervals/key", Some(key)).await);
            all.push(send_as(&i, admin_auth, "post", &session("bike-2", "send"), None).await);
            all.push(send_as(&i, admin_auth, "get", &solved, None).await);
            all.push(send_as(&i, admin_auth, "post", &session("strength-1", "send"), None).await);
            all.push(send_as(&i, admin_auth, "post", &session("invented-missing", "send"), None).await);
            let tuesday = "/api/v1/plan-weeks/2027-02-16/sessions/bike-2/send";
            all.push(send_as(&i, admin_auth, "post", tuesday, None).await);
            all.push(send(&i, "post", &session("bike-2", "send"), None).await);
        }
        all.push(send_as(&up, admin_auth, "post", &session("bike-2", "send"), None).await);
        all.push(send_as(&up, admin_auth, "get", &session("bike-2", "fit"), None).await);
        all.push(send_as(&up, admin_auth, "get", &session("strength-1", "fit"), None).await);
        all.push(send_as(&up, admin_auth, "get", &session("invented-missing", "fit"), None).await);
        all.push(send_as(&up, admin_auth, "get", "/api/v1/plan-weeks/2027-02-16/sessions/bike-2/fit", None).await);
        all.push(send(&up, "get", &session("bike-2", "fit"), None).await);
    }

    // Notifications: the settings (quiet hours off, then refused, then read), one raised, pending (and a refused
    // offset), delivered (and too many ids), opened (and an unknown one), the inbox (and a refused limit); no token.
    {
        use pulse_api::notifications::{self, Kind, Raise};
        let settings = json!({
            "which_routine": true, "morning_recovery": true, "check_in_reminder": false, "check_in_time": "07:30",
            "garmin": true, "quiet_hours": false, "quiet_from": "22:00", "quiet_to": "06:30",
        });
        all.push(send_as(&up, admin_auth, "put", "/api/v1/notification-settings", Some(settings.clone())).await);
        let mut bad = settings.clone();
        bad["quiet_from"] = json!("25:00");
        all.push(send_as(&up, admin_auth, "put", "/api/v1/notification-settings", Some(bad)).await);
        all.push(send(&up, "put", "/api/v1/notification-settings", Some(settings)).await);
        all.push(send_as(&up, admin_auth, "get", "/api/v1/notification-settings", None).await);
        all.push(send(&up, "get", "/api/v1/notification-settings", None).await);

        let scope = pulse_api::scope::UserScope::system(admin_id.clone());
        let raise = Raise {
            kind: Kind::Garmin,
            event_key: "garmin_key_expiring:1",
            title: "Your Garmin key expires soon",
            body: "It stops working in 5 days. Add a new key in Connect data to keep syncing.",
            target: Some("/connect"),
        };
        let id = notifications::raise(&up_db, &scope, &raise, pulse_api::db::now_ms()).await.unwrap().unwrap();
        all.push(send_as(&up, admin_auth, "get", "/api/v1/notifications/pending?utc_offset_min=60", None).await);
        all.push(send_as(&up, admin_auth, "get", "/api/v1/notifications/pending?utc_offset_min=1000", None).await);
        all.push(send(&up, "get", "/api/v1/notifications/pending", None).await);
        let delivered = json!({ "ids": [id] });
        all.push(send_as(&up, admin_auth, "post", "/api/v1/notifications/delivered", Some(delivered.clone())).await);
        let too_many = json!({ "ids": (0..101).map(|i| format!("invented-{i}")).collect::<Vec<_>>() });
        all.push(send_as(&up, admin_auth, "post", "/api/v1/notifications/delivered", Some(too_many)).await);
        all.push(send(&up, "post", "/api/v1/notifications/delivered", Some(delivered)).await);
        let opened = format!("/api/v1/notifications/{id}/opened");
        all.push(send_as(&up, admin_auth, "post", &opened, None).await);
        all.push(send_as(&up, admin_auth, "post", "/api/v1/notifications/invented-missing/opened", None).await);
        all.push(send(&up, "post", &opened, None).await);
        all.push(send_as(&up, admin_auth, "get", "/api/v1/notifications?limit=10", None).await);
        all.push(send_as(&up, admin_auth, "get", "/api/v1/notifications?limit=0", None).await);
        all.push(send(&up, "get", "/api/v1/notifications", None).await);
    }

    // The account export and delete, last: the admin exports (with everything above), the member deletes their account,
    // after a refused password and an empty one; the admin can't delete theirs while the member is there.
    all.push(send_as(&up, admin_auth, "get", "/api/v1/me/export", None).await);
    all.push(send(&up, "get", "/api/v1/me/export", None).await);
    let member_auth = Some(member_token.as_str());
    let wrong = json!({ "password": "not-the-password" });
    all.push(send_as(&up, member_auth, "post", "/api/v1/me/delete", Some(wrong)).await);
    all.push(send_as(&up, member_auth, "post", "/api/v1/me/delete", Some(json!({ "password": "" }))).await);
    let admin_password = json!({ "password": "invented-pass-1" });
    all.push(send_as(&up, admin_auth, "post", "/api/v1/me/delete", Some(admin_password.clone())).await);
    let member_password = json!({ "password": "invented-pass-2" });
    all.push(send_as(&up, member_auth, "post", "/api/v1/me/delete", Some(member_password.clone())).await);
    all.push(send(&up, "post", "/api/v1/me/delete", Some(member_password)).await);
    all
}

#[test]
fn the_router_serves_exactly_the_contracts_operations() {
    let contract = Contract::load();
    let routes = routes();
    let served: BTreeSet<(String, String)> =
        routes.operations().iter().map(|op| (op.method.to_owned(), op.path.to_owned())).collect();
    let documented = contract.operations();

    let undocumented: Vec<_> = served.difference(&documented).collect();
    let unserved: Vec<_> = documented.difference(&served).collect();
    assert!(undocumented.is_empty(), "routes missing from contracts/openapi.yaml: {undocumented:?}");
    assert!(unserved.is_empty(), "operations in contracts/openapi.yaml with no route: {unserved:?}");
}

#[tokio::test]
async fn every_documented_response_is_served_and_matches_the_contract() {
    let contract = Contract::load();
    let mut errors = Vec::new();
    let mut covered = BTreeSet::new();
    for ex in exchanges().await {
        match contract.check(&ex) {
            Ok(hit) => {
                covered.insert(hit);
            }
            Err(e) => errors.push(e),
        }
    }
    assert!(errors.is_empty(), "responses that don't match contracts/openapi.yaml:\n{}", errors.join("\n"));
    let missing: Vec<_> = contract.responses().difference(&covered).cloned().collect();
    assert!(missing.is_empty(), "documented responses no exchange in tests/contract.rs serves: {missing:?}");
}

#[tokio::test]
async fn the_exports_json_is_the_contracts_account_export() {
    let contract = Contract::load();
    let (app, pool, _dir) = app_with_db(&closed_port().await).await;
    let signup = json!({ "email": "export@example.com", "password": "invented-pass-1", "device_name": "Phone" });
    let session = send(&app, "post", "/api/v1/auth/register", Some(signup)).await;
    let token = field(&session, "/access_token");
    // A Garmin activity with every field and a day with every metric, and their sparse counterparts.
    {
        use pulse_api::garmin::store::{self, GarminActivity};
        let scope = pulse_api::scope::UserScope::system(field(&session, "/account/id"));
        let full = GarminActivity {
            garmin_id: 1,
            type_key: "running".into(),
            sport: "run".into(),
            name: Some("Invented run".into()),
            start_at: 1_772_416_800_000,
            utc_offset_min: Some(60),
            local_date: "2026-03-02".into(),
            duration_s: 1800.0,
            distance_m: Some(5000.0),
            avg_hr: Some(140.0),
            max_hr: Some(170.0),
            avg_power: Some(250.0),
            max_power: Some(400.0),
            calories: Some(400.0),
            fit_file: "stored".into(),
        };
        let sparse = GarminActivity {
            garmin_id: 2,
            name: None,
            utc_offset_min: None,
            distance_m: None,
            avg_hr: None,
            max_hr: None,
            avg_power: None,
            max_power: None,
            calories: None,
            fit_file: "none".into(),
            ..full.clone()
        };
        store::save_activity(&pool, &scope, &full, 1).await.unwrap();
        store::save_activity(&pool, &scope, &sparse, 1).await.unwrap();
        let mut day = pulse_api::garmin::DailyMetrics::empty("2026-03-02".parse().unwrap());
        day.hrv_ms = Some(60.0);
        day.sleep_seconds = Some(27_000);
        day.sleep_score = Some(80);
        day.sleep_deep_seconds = Some(5_000);
        day.sleep_light_seconds = Some(15_000);
        day.sleep_rem_seconds = Some(6_000);
        day.sleep_awake_seconds = Some(1_000);
        day.sleep_start_at = Some(1_772_400_000_000);
        day.sleep_end_at = Some(1_772_429_000_000);
        day.sleep_utc_offset_min = Some(60);
        day.nap_seconds = Some(1_200);
        day.resting_hr = Some(50);
        day.body_battery_high = Some(90);
        day.body_battery_low = Some(20);
        day.stress_avg = Some(30);
        day.steps = Some(9_000);
        day.spo2_avg = Some(96.0);
        day.vo2max_run = Some(50.0);
        day.vo2max_bike = Some(48.0);
        store::save_day(&pool, &scope, &day, 1).await.unwrap();
        let mut sparse_day = pulse_api::garmin::DailyMetrics::empty("2026-03-03".parse().unwrap());
        sparse_day.steps = Some(100);
        store::save_day(&pool, &scope, &sparse_day, 1).await.unwrap();
    }
    let invite = send_as(&app, Some(&token), "post", "/api/v1/admin/invites", None).await;
    assert_eq!(invite.status, StatusCode::CREATED);
    // A sample of each shape: an instant, a span with values, and a kind without values.
    let batch = json!({
        "source": "healthkit",
        "samples": [
            {
                "record_id": "invented-1", "kind": "weight", "start": "2026-03-02T06:15:00Z", "utc_offset_min": -300,
                "origin": "com.example.scale", "weight": { "kg": 70.5 },
            },
            {
                "record_id": "invented-2", "kind": "steps", "start": "2026-03-02T06:00:00Z",
                "end": "2026-03-02T07:00:00Z", "utc_offset_min": -300, "steps": { "count": 1200 },
            },
            {
                "record_id": "invented-3", "kind": "menstruation_period", "start": "2026-03-01T00:00:00Z",
                "end": "2026-03-02T00:00:00Z", "utc_offset_min": -300,
            },
        ],
    });
    let uploaded = send_as(&app, Some(&token), "post", "/api/v1/health/samples", Some(batch)).await;
    assert_eq!(uploaded.body.as_ref().map(|b| b["stored"].clone()), Some(json!(3)), "{:?}", uploaded.body);

    // Zones with a threshold of each shape, and preferences, so every zone field is exported.
    let zones = json!({
        "effective_from": "2026-03-01", "method": "custom", "bounds": [130, 145, 160, 175],
        "thresholds": { "lthr_bpm": { "value": 170, "source": "garmin", "measured_on": "2026-02-20" } },
    });
    let saved = send_as(&app, Some(&token), "put", "/api/v1/zones/heart_rate_other", Some(zones)).await;
    assert_eq!(saved.status, StatusCode::OK, "{:?}", saved.body);
    let off = json!({ "update_from_garmin": false });
    let saved = send_as(&app, Some(&token), "put", "/api/v1/zone-preferences", Some(off)).await;
    assert_eq!(saved.status, StatusCode::OK, "{:?}", saved.body);
    let settings = json!({
        "which_routine": false, "morning_recovery": true, "check_in_reminder": true, "check_in_time": "06:45",
        "garmin": true, "quiet_hours": true, "quiet_from": "23:00", "quiet_to": "07:00",
    });
    let saved = send_as(&app, Some(&token), "put", "/api/v1/notification-settings", Some(settings)).await;
    assert_eq!(saved.status, StatusCode::OK, "{:?}", saved.body);
    let units = json!({
        "distance": "km", "weight": "lb", "temperature": "c", "pool": "m", "week_start": "monday", "clock": "12h",
    });
    let saved = send_as(&app, Some(&token), "put", "/api/v1/settings/units", Some(units)).await;
    assert_eq!(saved.status, StatusCode::OK, "{:?}", saved.body);
    let calculations = json!({ "sex": "female" });
    let saved = send_as(&app, Some(&token), "put", "/api/v1/settings/calculations", Some(calculations)).await;
    assert_eq!(saved.status, StatusCode::OK, "{:?}", saved.body);

    let ex = send_as(&app, Some(&token), "get", "/api/v1/me/export", None).await;
    assert_eq!(ex.status, StatusCode::OK);
    let bytes = ex.binary.expect("a zip archive");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let json: Value = serde_json::from_reader(archive.by_name("pulse-export.json").unwrap()).unwrap();
    assert_eq!(json["health_samples"].as_array().unwrap().len(), 3, "{json}");
    assert_eq!(json["invites"].as_array().unwrap().len(), 1, "{json}");
    assert_eq!(json["zone_versions"][0]["bounds"], json!([130, 145, 160, 175]), "{json}");
    assert_eq!(json["zone_preferences"]["update_from_garmin"], json!(false), "{json}");
    assert_eq!(json["notification_settings"]["check_in_time"], json!("06:45"), "{json}");
    assert_eq!(json["unit_settings"]["weight"], json!("lb"), "{json}");
    assert_eq!(json["unit_settings"]["sex_for_calculations"], json!("female"), "{json}");
    assert_eq!(json["garmin_activities"].as_array().unwrap().len(), 2, "{json}");
    assert_eq!(json["garmin_days"].as_array().unwrap().len(), 2, "{json}");
    contract.validate("/components/schemas/AccountExport", &json).unwrap_or_else(|e| panic!("{e}\n{json}"));
}

#[tokio::test]
async fn the_fallbacks_answer_with_the_contracts_error() {
    let contract = Contract::load();
    let (app, _dir) = app(&closed_port().await).await;
    for (method, uri, status) in
        [("get", "/api/v1/nothing", StatusCode::NOT_FOUND), ("post", "/healthz", StatusCode::METHOD_NOT_ALLOWED)]
    {
        let ex = send(&app, method, uri, None).await;
        assert_eq!(ex.status, status, "{method} {uri}");
        let body = ex.body.expect("an error body");
        contract.validate("/components/schemas/Error", &body).unwrap_or_else(|e| panic!("{method} {uri}: {e}"));
    }
}

// ---- The checker itself, on a small contract ----

const SAMPLE: &str = r##"
openapi: 3.1.0
info: { title: Sample, version: 0.0.0 }
paths:
  /things/{id}:
    get:
      responses:
        "200":
          description: A thing.
          headers:
            X-Request-Id: { schema: { type: string } }
          content:
            application/json:
              schema: { $ref: "#/components/schemas/Thing" }
        "404": { $ref: "#/components/responses/NotFound" }
  /things/mine:
    put:
      requestBody:
        required: true
        content:
          application/json:
            schema: { $ref: "#/components/schemas/Thing" }
      responses:
        "204": { description: Saved. }
components:
  schemas:
    Thing:
      type: object
      required: [name]
      properties:
        name: { type: string }
        kind: { type: string, enum: [a, b] }
  responses:
    NotFound:
      description: Not found.
      content:
        application/json:
          schema: { type: object, required: [code], properties: { code: { type: string } } }
"##;

fn exchange(method: &str, uri: &str, request: Option<Value>, status: u16, body: Option<Value>) -> Exchange {
    let mut headers = HeaderMap::new();
    headers.insert("x-request-id", "id".parse().unwrap());
    if body.is_some() {
        headers.insert(header::CONTENT_TYPE, "application/json".parse().unwrap());
    }
    Exchange {
        method: method.to_owned(),
        uri: uri.to_owned(),
        request_body: request,
        status: StatusCode::from_u16(status).unwrap(),
        headers,
        body,
        binary: None,
    }
}

const DOWNLOAD: &str = r##"
openapi: 3.1.0
info: { title: Sample, version: 0.0.0 }
paths:
  /archive:
    get:
      responses:
        "200":
          description: An archive.
          content:
            application/zip:
              schema: { type: string, format: binary }
"##;

#[test]
fn the_checker_takes_a_documented_download_and_refuses_another_type() {
    let c = Contract::parse(DOWNLOAD);
    let download = |content_type: &str| {
        let mut ex = exchange("get", "/archive", None, 200, None);
        ex.headers.insert(header::CONTENT_TYPE, content_type.parse().unwrap());
        ex.binary = Some(b"PK".to_vec());
        ex
    };
    assert!(c.check(&download("application/zip")).is_ok());
    assert!(c.check(&download("text/plain")).unwrap_err().contains("content type"));
    assert!(c.check(&exchange("get", "/archive", None, 200, None)).unwrap_err().contains("isn't JSON"));
}

#[test]
fn the_checker_lists_operations_and_responses() {
    let c = Contract::parse(SAMPLE);
    let ops: Vec<_> = c.operations().into_iter().collect();
    assert_eq!(ops, [("get".into(), "/things/{id}".into()), ("put".into(), "/things/mine".into())]);
    assert_eq!(c.responses().len(), 3);
}

#[test]
fn the_checker_prefers_a_literal_segment_to_a_parameter() {
    let c = Contract::parse(SAMPLE);
    assert_eq!(c.template("/things/mine").as_deref(), Some("/things/mine"));
    assert_eq!(c.template("/things/42?x=1").as_deref(), Some("/things/{id}"));
    assert_eq!(c.template("/things"), None);
}

#[test]
fn the_checker_accepts_matching_exchanges() {
    let c = Contract::parse(SAMPLE);
    let ok = exchange("get", "/things/1", None, 200, Some(json!({ "name": "x", "kind": "a" })));
    assert_eq!(c.check(&ok).unwrap(), ("get".into(), "/things/{id}".into(), "200".into()));
    let not_found = exchange("get", "/things/1", None, 404, Some(json!({ "code": "not_found" })));
    assert!(c.check(&not_found).is_ok());
    let saved = exchange("put", "/things/mine", Some(json!({ "name": "x" })), 204, None);
    assert!(c.check(&saved).is_ok());
}

#[test]
fn the_checker_refuses_drift() {
    let c = Contract::parse(SAMPLE);
    // Each case, and a part of the reason it must be refused for.
    let cases = [
        ("required", exchange("get", "/things/1", None, 200, Some(json!({ "kind": "a" })))),
        ("is not one of", exchange("get", "/things/1", None, 200, Some(json!({ "name": "x", "kind": "c" })))),
        ("isn't documented", exchange("get", "/things/1", None, 500, Some(json!({ "code": "x" })))),
        ("is not of type", exchange("get", "/things/1", None, 404, Some(json!({ "code": 1 })))),
        ("no path in the contract", exchange("get", "/other", None, 200, None)),
        ("has no delete", exchange("delete", "/things/1", None, 200, None)),
        ("no body", exchange("get", "/things/1", None, 200, None)),
        ("doesn't document", exchange("put", "/things/mine", Some(json!({ "name": "x" })), 204, Some(json!({})))),
        ("request body:", exchange("put", "/things/mine", Some(json!({ "name": 3 })), 204, None)),
        ("requires a request body", exchange("put", "/things/mine", None, 204, None)),
        ("doesn't take", exchange("get", "/things/1", Some(json!({})), 404, Some(json!({ "code": "x" })))),
    ];
    for (reason, ex) in cases {
        match c.check(&ex) {
            Ok(_) => panic!("accepted, expected refused for {reason:?}"),
            Err(e) => assert!(e.contains(reason), "refused for {e:?}, expected {reason:?}"),
        }
    }

    let mut no_header = exchange("get", "/things/1", None, 200, Some(json!({ "name": "x" })));
    no_header.headers.remove("x-request-id");
    assert!(c.check(&no_header).unwrap_err().contains("no X-Request-Id header"));

    let mut not_json = exchange("get", "/things/1", None, 200, Some(json!({ "name": "x" })));
    not_json.headers.insert(header::CONTENT_TYPE, "text/plain".parse().unwrap());
    assert!(c.check(&not_json).unwrap_err().contains("content type"));
}
