//! Accounts, sign-in and tokens through the router, on SQLite and on Postgres (`tests/common`). Every account and
//! password here is invented.

mod common;

use axum::http::StatusCode;
use common::{PASSWORD, call, invite, sign_up, text};
use pulse_api::accounts::{self, ACCESS_TOKEN_TTL_MS};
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
