//! The two-user isolation tests: two invented users on one server, and every endpoint that serves user data, checked
//! so neither sees nor changes the other's. Another user's data answers `404`, never `403`. A new endpoint adds its
//! case here.

mod common;

use axum::http::StatusCode;
use common::{call, invite, sign_up, text};
use serde_json::Value;

/// Two users: an admin and a member, each signed in on one device.
async fn two_users(app: &axum::Router) -> (Value, Value) {
    let a = sign_up(app, "user-a@example.com", None).await;
    let code = invite(app, &text(&a, "access_token")).await;
    let b = sign_up(app, "user-b@example.com", Some(&code)).await;
    (a, b)
}

#[tokio::test]
async fn me_is_each_users_own_account() {
    for test_db in common::databases().await {
        let (app, kind) = (common::app(&test_db.pool), test_db.kind);
        let (a, b) = two_users(&app).await;
        for user in [&a, &b] {
            let (status, me) = call(&app, "GET", "/api/v1/me", Some(&text(user, "access_token")), None).await;
            assert_eq!(status, StatusCode::OK, "{kind}");
            assert_eq!(me, user["account"], "{kind}");
        }
        test_db.close().await;
    }
}

#[tokio::test]
async fn devices_list_only_the_users_own() {
    for test_db in common::databases().await {
        let (app, kind) = (common::app(&test_db.pool), test_db.kind);
        let (a, b) = two_users(&app).await;
        for user in [&a, &b] {
            let (_, list) = call(&app, "GET", "/api/v1/devices", Some(&text(user, "access_token")), None).await;
            let ids: Vec<&str> =
                list["devices"].as_array().unwrap().iter().map(|d| d["id"].as_str().unwrap()).collect();
            assert_eq!(ids, [user["device_id"].as_str().unwrap()], "{kind}");
        }
        test_db.close().await;
    }
}

#[tokio::test]
async fn a_user_cannot_revoke_another_users_device() {
    for test_db in common::databases().await {
        let (app, kind) = (common::app(&test_db.pool), test_db.kind);
        let (a, b) = two_users(&app).await;
        let uri = format!("/api/v1/devices/{}", text(&a, "device_id"));
        let (status, err) = call(&app, "DELETE", &uri, Some(&text(&b, "access_token")), None).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")), "{kind}");

        // A's device and tokens still work.
        let (status, _) = call(&app, "GET", "/api/v1/me", Some(&text(&a, "access_token")), None).await;
        assert_eq!(status, StatusCode::OK, "{kind}");
        let refresh = serde_json::json!({ "refresh_token": text(&a, "refresh_token") });
        let (status, _) = call(&app, "POST", "/api/v1/auth/refresh", None, Some(refresh)).await;
        assert_eq!(status, StatusCode::OK, "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn only_the_admin_creates_invites() {
    for test_db in common::databases().await {
        let (app, kind) = (common::app(&test_db.pool), test_db.kind);
        let (_, b) = two_users(&app).await;
        let (status, _) = call(&app, "POST", "/api/v1/admin/invites", Some(&text(&b, "access_token")), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{kind}");
        test_db.close().await;
    }
}
