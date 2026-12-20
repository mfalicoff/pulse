//! Accounts, sign-in and tokens through the router, on SQLite and on Postgres (`tests/common`). Every account and
//! password here is invented.

mod common;

use axum::http::StatusCode;
use common::{PASSWORD, call, invite, sign_up, text};
use pulse_api::accounts::{self, ACCESS_TOKEN_TTL_MS};
use pulse_api::auth::limits::AuthLimits;
use pulse_api::auth::tokens;
use pulse_api::db;
use pulse_api::scope::UserScope;
use serde_json::json;

#[tokio::test]
async fn the_first_account_is_the_admin_and_later_ones_need_an_invite() {
    for test_db in common::databases().await {
        let (app, kind) = (common::app(&test_db.pool), test_db.kind);
        let (_, status) = call(&app, "GET", "/api/v1/server", None, None).await;
        assert_eq!(status, json!({ "setup_required": true }), "{kind}");

        let admin = sign_up(&app, "admin@example.com", None).await;
        assert_eq!(admin["account"]["is_admin"], true, "{kind}");
        assert_eq!(admin["token_type"], "Bearer", "{kind}");
        let (_, status) = call(&app, "GET", "/api/v1/server", None, None).await;
        assert_eq!(status, json!({ "setup_required": false }), "{kind}");

        // No invite, then a wrong one.
        let mut body = json!({ "email": "member@example.com", "password": PASSWORD, "device_name": "Phone" });
        let (status, err) = call(&app, "POST", "/api/v1/auth/register", None, Some(body.clone())).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::BAD_REQUEST, Some("invalid_invite")), "{kind}");
        body["invite_code"] = json!("AAAA-BBBB-CCCC-DDDD");
        let (status, err) = call(&app, "POST", "/api/v1/auth/register", None, Some(body.clone())).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::BAD_REQUEST, Some("invalid_invite")), "{kind}");

        // A real one, typed in lower case without dashes, works once.
        let code = invite(&app, &text(&admin, "access_token")).await;
        body["invite_code"] = json!(code.to_lowercase().replace('-', ""));
        let (status, member) = call(&app, "POST", "/api/v1/auth/register", None, Some(body.clone())).await;
        assert_eq!(status, StatusCode::CREATED, "{kind}: {member}");
        assert_eq!(member["account"]["is_admin"], false, "{kind}");

        body["email"] = json!("another@example.com");
        let (status, err) = call(&app, "POST", "/api/v1/auth/register", None, Some(body)).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::BAD_REQUEST, Some("invalid_invite")), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn an_expired_invite_is_refused() {
    for test_db in common::databases().await {
        let (app, kind) = (common::app(&test_db.pool), test_db.kind);
        let admin = sign_up(&app, "admin@example.com", None).await;
        let admin_id = admin["account"]["id"].as_str().unwrap();
        let now = db::now_ms();
        let code = "EXPD-EXPD-EXPD-EXPD";
        let hash = tokens::hash(&tokens::normalize_invite_code(code));
        accounts::create_invite(&test_db.pool, &UserScope::system(admin_id), &hash, now - 10_000, now - 1)
            .await
            .unwrap();

        let body =
            json!({ "email": "late@example.com", "password": PASSWORD, "device_name": "Phone", "invite_code": code });
        let (status, err) = call(&app, "POST", "/api/v1/auth/register", None, Some(body)).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::BAD_REQUEST, Some("invalid_invite")), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn emails_are_unique_whatever_their_case_and_fields_are_checked() {
    for test_db in common::databases().await {
        let (app, kind) = (common::app(&test_db.pool), test_db.kind);
        let admin = sign_up(&app, " Admin@Example.com ", None).await;
        assert_eq!(admin["account"]["email"], "admin@example.com", "{kind}");

        let again = json!({ "email": "ADMIN@example.com", "password": PASSWORD, "device_name": "Phone" });
        let (status, err) = call(&app, "POST", "/api/v1/auth/register", None, Some(again)).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::CONFLICT, Some("email_taken")), "{kind}");

        let bad = json!({ "email": "nope", "password": "short", "device_name": " " });
        let (status, err) = call(&app, "POST", "/api/v1/auth/register", None, Some(bad)).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::BAD_REQUEST, Some("invalid_request")), "{kind}");
        let fields: Vec<&str> =
            err["fields"].as_array().unwrap().iter().map(|f| f["field"].as_str().unwrap()).collect();
        assert_eq!(fields, ["email", "password", "device_name"], "{kind}");
        assert!(!err.to_string().contains("short"), "{kind}: the message never echoes a value");

        let (status, err) = call(&app, "POST", "/api/v1/auth/register", None, Some(json!({ "email": 3 }))).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::BAD_REQUEST, Some("invalid_request")), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn passwords_are_stored_as_argon2id_and_tokens_as_hashes() {
    for test_db in common::databases().await {
        let (app, kind) = (common::app(&test_db.pool), test_db.kind);
        let session = sign_up(&app, "admin@example.com", None).await;
        let code = invite(&app, &text(&session, "access_token")).await;

        let stored: String =
            sqlx::query_scalar("SELECT password_hash FROM users").fetch_one(&test_db.pool).await.unwrap();
        assert!(stored.starts_with("$argon2id$"), "{kind}: {stored}");
        assert!(!stored.contains(PASSWORD), "{kind}");

        let hashes: Vec<String> = sqlx::query_scalar(
            "SELECT token_hash FROM access_tokens UNION ALL SELECT token_hash FROM refresh_tokens \
             UNION ALL SELECT code_hash FROM invites",
        )
        .fetch_all(&test_db.pool)
        .await
        .unwrap();
        assert_eq!(hashes.len(), 3, "{kind}");
        for value in [text(&session, "access_token"), text(&session, "refresh_token"), code] {
            assert!(!hashes.iter().any(|h| h.contains(&value)), "{kind}: a token is stored as is");
        }
        test_db.close().await;
    }
}

#[tokio::test]
async fn sign_in_refuses_a_wrong_password_and_an_unknown_email_alike() {
    for test_db in common::databases().await {
        let (app, kind) = (common::app(&test_db.pool), test_db.kind);
        sign_up(&app, "admin@example.com", None).await;

        let ok = json!({ "email": "ADMIN@example.com ", "password": PASSWORD, "device_name": "Tablet" });
        let (status, session) = call(&app, "POST", "/api/v1/auth/sign-in", None, Some(ok)).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {session}");
        let (status, me) = call(&app, "GET", "/api/v1/me", Some(&text(&session, "access_token")), None).await;
        assert_eq!((status, me["email"].as_str()), (StatusCode::OK, Some("admin@example.com")), "{kind}");

        let wrong = json!({ "email": "admin@example.com", "password": "invented-wrong", "device_name": "Tablet" });
        let unknown = json!({ "email": "nobody@example.com", "password": PASSWORD, "device_name": "Tablet" });
        let (s1, e1) = call(&app, "POST", "/api/v1/auth/sign-in", None, Some(wrong)).await;
        let (s2, e2) = call(&app, "POST", "/api/v1/auth/sign-in", None, Some(unknown)).await;
        assert_eq!((s1, s2), (StatusCode::UNAUTHORIZED, StatusCode::UNAUTHORIZED), "{kind}");
        assert_eq!((&e1["code"], &e1["message"]), (&e2["code"], &e2["message"]), "{kind}");
        assert_eq!(e1["code"], "invalid_credentials", "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn access_tokens_are_needed_and_last_fifteen_minutes() {
    for test_db in common::databases().await {
        let (app, kind) = (common::app(&test_db.pool), test_db.kind);
        let session = sign_up(&app, "admin@example.com", None).await;
        let token = text(&session, "access_token");

        for auth in [None, Some("invented"), Some("")] {
            let (status, err) = call(&app, "GET", "/api/v1/me", auth, None).await;
            assert_eq!((status, err["code"].as_str()), (StatusCode::UNAUTHORIZED, Some("unauthorized")), "{kind}");
        }

        let hash = tokens::hash(&token);
        let now = db::now_ms();
        assert!(accounts::session(&test_db.pool, &hash, now).await.unwrap().is_some(), "{kind}");
        let later = now + ACCESS_TOKEN_TTL_MS + 1000;
        assert!(accounts::session(&test_db.pool, &hash, later).await.unwrap().is_none(), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn refresh_rotates_both_tokens_and_a_reused_one_revokes_the_device() {
    for test_db in common::databases().await {
        let (app, kind) = (common::app(&test_db.pool), test_db.kind);
        let first = sign_up(&app, "admin@example.com", None).await;
        let refresh = |token: String| json!({ "refresh_token": token });

        let (status, second) =
            call(&app, "POST", "/api/v1/auth/refresh", None, Some(refresh(text(&first, "refresh_token")))).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {second}");
        assert_eq!(second["device_id"], first["device_id"], "{kind}: the same device");
        assert_ne!(second["refresh_token"], first["refresh_token"], "{kind}");
        assert_ne!(second["access_token"], first["access_token"], "{kind}");

        // The old access token stopped, the new one works.
        let (status, _) = call(&app, "GET", "/api/v1/me", Some(&text(&first, "access_token")), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{kind}");
        let (status, _) = call(&app, "GET", "/api/v1/me", Some(&text(&second, "access_token")), None).await;
        assert_eq!(status, StatusCode::OK, "{kind}");

        // The new refresh token rotates again.
        let (status, third) =
            call(&app, "POST", "/api/v1/auth/refresh", None, Some(refresh(text(&second, "refresh_token")))).await;
        assert_eq!(status, StatusCode::OK, "{kind}");

        // Reusing the first one revokes the device: the latest tokens stop too.
        let (status, err) =
            call(&app, "POST", "/api/v1/auth/refresh", None, Some(refresh(text(&first, "refresh_token")))).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::UNAUTHORIZED, Some("unauthorized")), "{kind}");
        let (status, _) = call(&app, "GET", "/api/v1/me", Some(&text(&third, "access_token")), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{kind}");
        let (status, _) =
            call(&app, "POST", "/api/v1/auth/refresh", None, Some(refresh(text(&third, "refresh_token")))).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{kind}");

        // Signing in again makes a new device; the revoked one is gone from the list.
        let body = json!({ "email": "admin@example.com", "password": PASSWORD, "device_name": "Phone" });
        let (_, fresh) = call(&app, "POST", "/api/v1/auth/sign-in", None, Some(body)).await;
        let (_, list) = call(&app, "GET", "/api/v1/devices", Some(&text(&fresh, "access_token")), None).await;
        let ids: Vec<&str> = list["devices"].as_array().unwrap().iter().map(|d| d["id"].as_str().unwrap()).collect();
        assert_eq!(ids, [fresh["device_id"].as_str().unwrap()], "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn an_expired_refresh_token_is_refused_without_revoking() {
    for test_db in common::databases().await {
        let (app, kind) = (common::app(&test_db.pool), test_db.kind);
        let session = sign_up(&app, "admin@example.com", None).await;
        let hash = tokens::hash(&text(&session, "refresh_token"));
        let far = db::now_ms() + accounts::REFRESH_TOKEN_TTL_MS + 1000;
        let refreshed = accounts::refresh(&test_db.pool, &hash, far).await.unwrap();
        assert!(matches!(refreshed, accounts::Refreshed::Invalid), "{kind}: {refreshed:?}");
        let devices =
            accounts::devices(&test_db.pool, &UserScope::system(text(&session["account"], "id"))).await.unwrap();
        assert_eq!(devices.len(), 1, "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn devices_are_listed_and_revoked_one_by_one() {
    for test_db in common::databases().await {
        let (app, kind) = (common::app(&test_db.pool), test_db.kind);
        let phone = sign_up(&app, "admin@example.com", None).await;
        let body = json!({ "email": "admin@example.com", "password": PASSWORD, "device_name": "  Tablet  " });
        let (_, tablet) = call(&app, "POST", "/api/v1/auth/sign-in", None, Some(body)).await;
        let phone_token = text(&phone, "access_token");

        let (status, list) = call(&app, "GET", "/api/v1/devices", Some(&phone_token), None).await;
        assert_eq!(status, StatusCode::OK, "{kind}");
        let devices = list["devices"].as_array().unwrap();
        assert_eq!(devices.len(), 2, "{kind}");
        assert_eq!((&devices[0]["name"], &devices[0]["current"]), (&json!("Test phone"), &json!(true)), "{kind}");
        assert_eq!((&devices[1]["name"], &devices[1]["current"]), (&json!("Tablet"), &json!(false)), "{kind}");

        // Revoking the tablet stops its tokens at once.
        let uri = format!("/api/v1/devices/{}", text(&tablet, "device_id"));
        let (status, _) = call(&app, "DELETE", &uri, Some(&phone_token), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{kind}");
        let (status, _) = call(&app, "GET", "/api/v1/me", Some(&text(&tablet, "access_token")), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{kind}");
        let refresh = json!({ "refresh_token": text(&tablet, "refresh_token") });
        let (status, _) = call(&app, "POST", "/api/v1/auth/refresh", None, Some(refresh)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{kind}");
        let (status, _) = call(&app, "DELETE", &uri, Some(&phone_token), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{kind}");

        // Revoking the current device signs it out.
        let uri = format!("/api/v1/devices/{}", text(&phone, "device_id"));
        let (status, _) = call(&app, "DELETE", &uri, Some(&phone_token), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{kind}");
        let (status, _) = call(&app, "GET", "/api/v1/me", Some(&phone_token), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn only_the_admin_creates_invites_and_their_length_is_bounded() {
    for test_db in common::databases().await {
        let (app, kind) = (common::app(&test_db.pool), test_db.kind);
        let admin = sign_up(&app, "admin@example.com", None).await;
        let admin_token = text(&admin, "access_token");
        let member = sign_up(&app, "member@example.com", Some(&invite(&app, &admin_token).await)).await;

        let (status, err) =
            call(&app, "POST", "/api/v1/admin/invites", Some(&text(&member, "access_token")), None).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::FORBIDDEN, Some("forbidden")), "{kind}");

        for days in [0, 31] {
            let body = json!({ "expires_in_days": days });
            let (status, err) = call(&app, "POST", "/api/v1/admin/invites", Some(&admin_token), Some(body)).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}: {days}");
            assert_eq!(err["fields"][0]["field"], "expires_in_days", "{kind}");
        }

        let body = json!({ "expires_in_days": 1 });
        let (status, invite) = call(&app, "POST", "/api/v1/admin/invites", Some(&admin_token), Some(body)).await;
        assert_eq!(status, StatusCode::CREATED, "{kind}");
        let code = text(&invite, "code");
        assert!(regex_like_invite(&code), "{kind}: {code}");
        assert_ne!(text(&invite, "created_at"), text(&invite, "expires_at"), "{kind}");
        test_db.close().await;
    }
}

fn regex_like_invite(code: &str) -> bool {
    let groups: Vec<&str> = code.split('-').collect();
    groups.len() == 4
        && groups.iter().all(|g| g.len() == 4 && g.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))
}

/// Sends one request from the client at `peer`, with extra headers. Returns the status, the `Retry-After` header and
/// the JSON body.
async fn call_from(
    app: &axum::Router,
    peer: &str,
    uri: &str,
    headers: &[(&str, &str)],
    body: serde_json::Value,
) -> (StatusCode, Option<String>, serde_json::Value) {
    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use axum::http::{Request, header};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    let mut req = Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .extension(ConnectInfo(std::net::SocketAddr::new(peer.parse().unwrap(), 40_000)));
    for (name, value) in headers {
        req = req.header(*name, *value);
    }
    let res = app.clone().oneshot(req.body(Body::from(serde_json::to_vec(&body).unwrap())).unwrap()).await.unwrap();
    let status = res.status();
    let retry_after = res.headers().get(header::RETRY_AFTER).map(|v| v.to_str().unwrap().to_owned());
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() { serde_json::Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    (status, retry_after, body)
}

fn limits(burst: u32, failures: u32, trusted: &[&str]) -> AuthLimits {
    AuthLimits {
        address_burst: burst,
        address_per_minute: 1,
        account_failures: failures,
        account_lockout: std::time::Duration::from_secs(15 * 60),
        trusted_proxies: trusted.iter().map(|t| t.parse().unwrap()).collect(),
    }
}

#[tokio::test]
async fn each_client_address_gets_a_limited_number_of_attempts() {
    for test_db in common::databases().await {
        let kind = test_db.kind;
        let app = common::app_with_limits(&test_db.pool, limits(3, 100, &[]));
        let signup = json!({ "email": "admin@example.com", "password": PASSWORD, "device_name": "Phone" });
        let (status, _, admin) = call_from(&app, "100.64.0.2", "/api/v1/auth/register", &[], signup).await;
        assert_eq!(status, StatusCode::CREATED, "{kind}");
        let refresh = json!({ "refresh_token": text(&admin, "refresh_token") });

        // Sign-up, sign-in and refresh share the address's attempts.
        let wrong = json!({ "email": "admin@example.com", "password": "invented-wrong", "device_name": "Phone" });
        let (status, _, _) = call_from(&app, "100.64.0.2", "/api/v1/auth/sign-in", &[], wrong.clone()).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{kind}");
        let (status, _, _) =
            call_from(&app, "100.64.0.2", "/api/v1/auth/refresh", &[], json!({ "refresh_token": "invented" })).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{kind}");
        for uri in ["/api/v1/auth/sign-in", "/api/v1/auth/refresh", "/api/v1/auth/register"] {
            let body = if uri.ends_with("refresh") { refresh.clone() } else { wrong.clone() };
            let (status, retry_after, err) = call_from(&app, "100.64.0.2", uri, &[], body).await;
            assert_eq!((status, err["code"].as_str()), (StatusCode::TOO_MANY_REQUESTS, Some("too_many_attempts")));
            assert_eq!(retry_after.as_deref(), Some("60"), "{kind}: {uri}");
        }

        // Another address isn't limited, and the refused refresh didn't use the token up.
        let (status, _, _) = call_from(&app, "100.64.0.3", "/api/v1/auth/refresh", &[], refresh).await;
        assert_eq!(status, StatusCode::OK, "{kind}");

        // Without a trusted proxy, X-Forwarded-For changes nothing.
        let xff = [("x-forwarded-for", "100.64.0.9")];
        let (status, _, _) = call_from(&app, "100.64.0.2", "/api/v1/auth/sign-in", &xff, wrong).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn behind_a_trusted_proxy_each_forwarded_client_has_its_own_attempts() {
    for test_db in common::databases().await {
        let kind = test_db.kind;
        let app = common::app_with_limits(&test_db.pool, limits(1, 100, &["127.0.0.1/32"]));
        let body = json!({ "email": "nobody@example.com", "password": "invented-wrong", "device_name": "Phone" });
        let from = |client: &'static str| [("x-forwarded-for", client)];
        let (status, _, _) =
            call_from(&app, "127.0.0.1", "/api/v1/auth/sign-in", &from("100.64.0.2"), body.clone()).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{kind}");
        let (status, _, _) =
            call_from(&app, "127.0.0.1", "/api/v1/auth/sign-in", &from("100.64.0.2"), body.clone()).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{kind}");
        // A client that writes its own X-Forwarded-For still counts as the address the proxy saw.
        let (status, _, _) =
            call_from(&app, "127.0.0.1", "/api/v1/auth/sign-in", &from("100.64.0.7, 100.64.0.2"), body.clone()).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{kind}");
        let (status, _, _) = call_from(&app, "127.0.0.1", "/api/v1/auth/sign-in", &from("100.64.0.3"), body).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn too_many_wrong_passwords_lock_the_accounts_sign_in_but_not_its_devices() {
    for test_db in common::databases().await {
        let kind = test_db.kind;
        let app = common::app_with_limits(&test_db.pool, limits(1000, 3, &[]));
        let signup = json!({ "email": "admin@example.com", "password": PASSWORD, "device_name": "Phone" });
        let (_, _, admin) = call_from(&app, "100.64.0.2", "/api/v1/auth/register", &[], signup).await;
        let wrong = json!({ "email": "Admin@Example.com ", "password": "invented-wrong", "device_name": "Phone" });
        let right = json!({ "email": "admin@example.com", "password": PASSWORD, "device_name": "Phone" });

        // A right password clears the count.
        for _ in 0..2 {
            let (status, _, _) = call_from(&app, "100.64.0.3", "/api/v1/auth/sign-in", &[], wrong.clone()).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{kind}");
        }
        let (status, _, _) = call_from(&app, "100.64.0.3", "/api/v1/auth/sign-in", &[], right.clone()).await;
        assert_eq!(status, StatusCode::OK, "{kind}");

        // Three wrong ones, from any addresses, lock it: even the right password is refused, without being checked.
        for peer in ["100.64.0.3", "100.64.0.4", "100.64.0.5"] {
            let (status, _, _) = call_from(&app, peer, "/api/v1/auth/sign-in", &[], wrong.clone()).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{kind}");
        }
        let (status, retry_after, err) = call_from(&app, "100.64.0.6", "/api/v1/auth/sign-in", &[], right).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::TOO_MANY_REQUESTS, Some("too_many_attempts")));
        assert_eq!(retry_after.as_deref(), Some("900"), "{kind}");

        // The device already signed in keeps working.
        let refresh = json!({ "refresh_token": text(&admin, "refresh_token") });
        let (status, _, _) = call_from(&app, "100.64.0.2", "/api/v1/auth/refresh", &[], refresh).await;
        assert_eq!(status, StatusCode::OK, "{kind}");

        // An email with no account is locked the same way, so the answer says nothing about which emails exist.
        let nobody = json!({ "email": "nobody@example.com", "password": "invented-wrong", "device_name": "Phone" });
        for _ in 0..3 {
            let (status, _, _) = call_from(&app, "100.64.0.3", "/api/v1/auth/sign-in", &[], nobody.clone()).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{kind}");
        }
        let (status, _, _) = call_from(&app, "100.64.0.3", "/api/v1/auth/sign-in", &[], nobody).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn a_revoked_invite_signs_nobody_up_and_an_expired_one_is_still_listed() {
    for test_db in common::databases().await {
        let (app, kind) = (common::app(&test_db.pool), test_db.kind);
        let admin = sign_up(&app, "admin@example.com", None).await;
        let admin_token = text(&admin, "access_token");
        let admin_id = text(&admin["account"], "id");

        let (_, created) = call(&app, "POST", "/api/v1/admin/invites", Some(&admin_token), None).await;
        let path = format!("/api/v1/admin/invites/{}", text(&created, "id"));
        let (status, _) = call(&app, "DELETE", &path, Some(&admin_token), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{kind}");
        let body = json!({
            "email": "late@example.com", "password": PASSWORD, "device_name": "Phone", "invite_code": text(&created, "code"),
        });
        let (status, err) = call(&app, "POST", "/api/v1/auth/register", None, Some(body)).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::BAD_REQUEST, Some("invalid_invite")), "{kind}");
        let (status, _) = call(&app, "DELETE", &path, Some(&admin_token), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{kind}: revoked once");

        // An expired, unused invite stays listed (the app shows it as expired) and can still be revoked.
        let now = db::now_ms();
        let expired = accounts::create_invite(
            &test_db.pool,
            &UserScope::system(admin_id),
            "invented-hash",
            now - 10_000,
            now - 1,
        )
        .await
        .unwrap();
        let (status, list) = call(&app, "GET", "/api/v1/admin/invites", Some(&admin_token), None).await;
        assert_eq!(status, StatusCode::OK, "{kind}");
        assert_eq!(list["invites"].as_array().unwrap().len(), 1, "{kind}: {list}");
        assert_eq!(list["invites"][0]["id"], expired, "{kind}: {list}");
        let (status, _) =
            call(&app, "DELETE", &format!("/api/v1/admin/invites/{expired}"), Some(&admin_token), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn the_name_is_optional_trimmed_and_checked_at_sign_up() {
    for test_db in common::databases().await {
        let (app, kind) = (common::app(&test_db.pool), test_db.kind);
        let body =
            json!({ "email": "admin@example.com", "password": PASSWORD, "device_name": "Phone", "name": " Alex " });
        let (status, admin) = call(&app, "POST", "/api/v1/auth/register", None, Some(body)).await;
        assert_eq!(status, StatusCode::CREATED, "{kind}: {admin}");
        assert_eq!(admin["account"]["name"], "Alex", "{kind}");
        assert_eq!(admin["account"]["password_changed_at"], admin["account"]["created_at"], "{kind}");
        let token = text(&admin, "access_token");
        let (_, me) = call(&app, "GET", "/api/v1/me", Some(&token), None).await;
        assert_eq!(me, admin["account"], "{kind}");

        // A blank name is none; a long one is refused by field.
        let code = invite(&app, &token).await;
        let mut body = json!({
            "email": "member@example.com", "password": PASSWORD, "device_name": "Phone", "invite_code": code,
            "name": "a".repeat(101),
        });
        let (status, err) = call(&app, "POST", "/api/v1/auth/register", None, Some(body.clone())).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::BAD_REQUEST, Some("invalid_request")), "{kind}");
        assert_eq!(err["fields"][0]["field"], "name", "{kind}");
        body["name"] = json!("   ");
        let (status, member) = call(&app, "POST", "/api/v1/auth/register", None, Some(body)).await;
        assert_eq!(status, StatusCode::CREATED, "{kind}: {member}");
        assert!(member["account"].get("name").is_none(), "{kind}: {member}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn the_profile_changes_the_email_and_the_name() {
    for test_db in common::databases().await {
        let (app, kind) = (common::app(&test_db.pool), test_db.kind);
        let admin = sign_up(&app, "admin@example.com", None).await;
        let token = text(&admin, "access_token");
        let member = sign_up(&app, "member@example.com", Some(&invite(&app, &token).await)).await;
        let member_token = text(&member, "access_token");

        let body = json!({ "email": " New@Example.com ", "name": " Alex Example " });
        let (status, me) = call(&app, "PUT", "/api/v1/me", Some(&token), Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {me}");
        assert_eq!((me["email"].as_str(), me["name"].as_str()), (Some("new@example.com"), Some("Alex Example")));
        let (_, read) = call(&app, "GET", "/api/v1/me", Some(&token), None).await;
        assert_eq!(read, me, "{kind}");

        // The same email again is fine; no name removes it.
        let (status, me) =
            call(&app, "PUT", "/api/v1/me", Some(&token), Some(json!({ "email": "new@example.com" }))).await;
        assert_eq!(status, StatusCode::OK, "{kind}");
        assert!(me.get("name").is_none(), "{kind}: {me}");

        // Another account's email, whatever its case, and bad fields are refused.
        let taken = json!({ "email": "MEMBER@example.com", "name": "Alex" });
        let (status, err) = call(&app, "PUT", "/api/v1/me", Some(&token), Some(taken)).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::CONFLICT, Some("email_taken")), "{kind}");
        let bad = json!({ "email": "nope", "name": "a".repeat(101) });
        let (status, err) = call(&app, "PUT", "/api/v1/me", Some(&token), Some(bad)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}");
        let fields: Vec<&str> =
            err["fields"].as_array().unwrap().iter().map(|f| f["field"].as_str().unwrap()).collect();
        assert_eq!(fields, ["email", "name"], "{kind}");
        let (status, _) = call(&app, "PUT", "/api/v1/me", None, Some(json!({ "email": "x@example.com" }))).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{kind}");

        // The old email no longer signs in, the new one does; the member's account is untouched.
        for (email, expected) in [("admin@example.com", StatusCode::UNAUTHORIZED), ("new@example.com", StatusCode::OK)]
        {
            let body = json!({ "email": email, "password": PASSWORD, "device_name": "Tablet" });
            let (status, _) = call(&app, "POST", "/api/v1/auth/sign-in", None, Some(body)).await;
            assert_eq!(status, expected, "{kind}: {email}");
        }
        let (_, other) = call(&app, "GET", "/api/v1/me", Some(&member_token), None).await;
        assert_eq!(other, member["account"], "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn changing_the_password_needs_the_current_one_and_keeps_every_device_signed_in() {
    for test_db in common::databases().await {
        let (app, kind) = (common::app(&test_db.pool), test_db.kind);
        let admin = sign_up(&app, "admin@example.com", None).await;
        let token = text(&admin, "access_token");
        let sign_in = json!({ "email": "admin@example.com", "password": PASSWORD, "device_name": "Tablet" });
        let (_, tablet) = call(&app, "POST", "/api/v1/auth/sign-in", None, Some(sign_in)).await;

        // Refused: a wrong current password (not a sign-out), a short or missing new one.
        let wrong = json!({ "current_password": "invented-wrong", "new_password": "invented-password-2" });
        let (status, err) = call(&app, "POST", "/api/v1/me/password", Some(&token), Some(wrong)).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::FORBIDDEN, Some("invalid_credentials")), "{kind}");
        let short = json!({ "current_password": "", "new_password": "short" });
        let (status, err) = call(&app, "POST", "/api/v1/me/password", Some(&token), Some(short)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}");
        let fields: Vec<&str> =
            err["fields"].as_array().unwrap().iter().map(|f| f["field"].as_str().unwrap()).collect();
        assert_eq!(fields, ["current_password", "new_password"], "{kind}");
        let (status, _) = call(&app, "POST", "/api/v1/me/password", None, Some(json!({}))).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{kind}");

        let before = admin["account"]["password_changed_at"].clone();
        let change = json!({ "current_password": PASSWORD, "new_password": "invented-password-2" });
        let (status, _) = call(&app, "POST", "/api/v1/me/password", Some(&token), Some(change)).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{kind}");
        let (_, me) = call(&app, "GET", "/api/v1/me", Some(&token), None).await;
        assert!(me["password_changed_at"].as_str() >= before.as_str(), "{kind}: {me}");

        // The old password no longer signs in, the new one does.
        for (password, expected) in [(PASSWORD, StatusCode::UNAUTHORIZED), ("invented-password-2", StatusCode::OK)] {
            let body = json!({ "email": "admin@example.com", "password": password, "device_name": "Laptop" });
            let (status, _) = call(&app, "POST", "/api/v1/auth/sign-in", None, Some(body)).await;
            assert_eq!(status, expected, "{kind}");
        }
        // Both devices signed in before stay signed in and keep refreshing.
        for session in [&admin, &tablet] {
            let refresh = json!({ "refresh_token": text(session, "refresh_token") });
            let (status, _) = call(&app, "POST", "/api/v1/auth/refresh", None, Some(refresh)).await;
            assert_eq!(status, StatusCode::OK, "{kind}");
        }
        let stored = accounts::user_by_email(&test_db.pool, "admin@example.com").await.unwrap().unwrap();
        assert!(stored.password_hash.starts_with("$argon2id$") && !stored.password_hash.contains("invented"));
        test_db.close().await;
    }
}

#[tokio::test]
async fn wrong_current_passwords_lock_the_account_like_sign_in() {
    for test_db in common::databases().await {
        let kind = test_db.kind;
        let app = common::app_with_limits(&test_db.pool, limits(1000, 2, &[]));
        let admin = sign_up(&app, "admin@example.com", None).await;
        let token = text(&admin, "access_token");
        let wrong = json!({ "current_password": "invented-wrong", "new_password": "invented-password-2" });
        for _ in 0..2 {
            let (status, _) = call(&app, "POST", "/api/v1/me/password", Some(&token), Some(wrong.clone())).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{kind}");
        }
        // Locked: the right password is refused without being checked, here and at sign-in.
        let right = json!({ "current_password": PASSWORD, "new_password": "invented-password-2" });
        let (status, err) = call(&app, "POST", "/api/v1/me/password", Some(&token), Some(right)).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::TOO_MANY_REQUESTS, Some("too_many_attempts")));
        let body = json!({ "email": "admin@example.com", "password": PASSWORD, "device_name": "Tablet" });
        let (status, _) = call(&app, "POST", "/api/v1/auth/sign-in", None, Some(body)).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{kind}");
        // The device keeps working.
        let (status, _) = call(&app, "GET", "/api/v1/me", Some(&token), None).await;
        assert_eq!(status, StatusCode::OK, "{kind}");
        test_db.close().await;
    }
}
