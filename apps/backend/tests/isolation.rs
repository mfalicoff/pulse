//! The two-user isolation tests (`docs/pulse/architecture.md`, "Multi-user"): two invented users on one server, the
//! admin `a` and the member `b` (`common::TwoUsers`), and every operation of `pulse-api` checked so neither sees nor
//! changes the other's data. Another user's data answers `404`, never `403`.
//!
//! [`cases`] holds one entry per operation of `app::routes()`, and
//! [`every_operation_has_an_isolation_case`] fails when an operation has none, so a new endpoint can't ship without
//! its case. An endpoint that serves no user's data says why instead. Each case runs on a fresh server, on SQLite and
//! on Postgres.

mod common;

use std::collections::BTreeSet;
use std::future::Future;
use std::pin::Pin;

use axum::Router;
use axum::http::StatusCode;
use common::workouts::Run;
use common::{PASSWORD, TestUser, TwoUsers, call, call_with};
use pulse_api::app::{Operation, routes};
use pulse_api::garmin::store as garmin;
use pulse_api::jobs::repo::{self as jobs, RunStatus};
use pulse_api::secret_box::SecretKind;
use pulse_api::user_secrets;
use serde_json::{Value, json};
use sqlx::AnyPool;

type CaseFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

/// A check: given the router and the two users of a fresh server, and the database kind for assertion messages.
type Check = fn(Router, TwoUsers, &'static str) -> CaseFuture;

/// A check that also seeds data straight through the repositories, on the server's database.
type DbCheck = fn(Router, TwoUsers, AnyPool, &'static str) -> CaseFuture;

enum Coverage {
    /// The operation reaches user data: this check shows each user only their own.
    Isolated(Check),
    /// The same, for data no endpoint writes (the scheduler's, for example): the check seeds it through the pool.
    IsolatedWithDb(DbCheck),
    /// The operation serves no user's data, for this reason.
    NoUserData(&'static str),
}

struct Case {
    method: &'static str,
    path: &'static str,
    coverage: Coverage,
}

macro_rules! isolated {
    ($method:literal, $path:literal, $check:ident) => {
        Case {
            method: $method,
            path: $path,
            coverage: Coverage::Isolated(|app, users, kind| Box::pin($check(app, users, kind))),
        }
    };
}

macro_rules! isolated_with_db {
    ($method:literal, $path:literal, $check:ident) => {
        Case {
            method: $method,
            path: $path,
            coverage: Coverage::IsolatedWithDb(|app, users, pool, kind| Box::pin($check(app, users, pool, kind))),
        }
    };
}

fn no_user_data(method: &'static str, path: &'static str, why: &'static str) -> Case {
    Case { method, path, coverage: Coverage::NoUserData(why) }
}

/// One case per operation. A new endpoint adds its case here.
fn cases() -> Vec<Case> {
    vec![
        no_user_data("get", "/healthz", "liveness: answers whether the process serves requests"),
        no_user_data("get", "/readyz", "readiness: names the failing dependency, never a user's data"),
        no_user_data("get", "/api/v1/server", "whether the server waits for its first account"),
        isolated!("post", "/api/v1/auth/register", sign_up_cannot_take_another_users_email),
        isolated!("post", "/api/v1/auth/sign-in", sign_in_opens_only_the_users_own_account),
        isolated!("post", "/api/v1/auth/refresh", refresh_renews_only_the_tokens_own_device),
        isolated!("get", "/api/v1/me", me_is_each_users_own_account),
        isolated!("put", "/api/v1/me", a_profile_change_reaches_only_the_users_own_account),
        isolated!("post", "/api/v1/me/password", a_password_change_reaches_only_the_users_own_account),
        isolated!("get", "/api/v1/me/export", the_export_holds_only_the_users_own_data),
        isolated!("post", "/api/v1/me/delete", deleting_an_account_leaves_the_other_users_data),
        isolated!("get", "/api/v1/devices", devices_list_only_the_users_own),
        isolated!("delete", "/api/v1/devices/{id}", a_user_cannot_revoke_another_users_device),
        isolated!("post", "/api/v1/admin/invites", only_the_admin_creates_invites),
        isolated!("get", "/api/v1/admin/invites", only_the_admin_lists_invites_without_their_codes),
        isolated_with_db!("delete", "/api/v1/admin/invites/{id}", only_the_admin_revokes_and_only_their_own_invites),
        isolated_with_db!("get", "/api/v1/admin/users", only_the_admin_lists_users_and_no_health_data),
        isolated!("get", "/api/v1/admin/planner", only_the_admin_sees_the_planner_status),
        isolated_with_db!("get", "/api/v1/jobs", jobs_list_only_the_users_own),
        isolated_with_db!("get", "/api/v1/admin/jobs", only_the_admin_sees_job_health_and_no_health_data),
        isolated!("post", "/api/v1/health/samples", health_samples_reach_only_the_users_own),
        isolated!("get", "/api/v1/exercises", exercises_list_only_the_users_own),
        isolated!("post", "/api/v1/exercises", exercise_names_are_each_users_own),
        isolated!("get", "/api/v1/exercises/unmapped", unmapped_exercises_come_only_from_the_users_routines),
        isolated!("put", "/api/v1/exercises/{id}", a_user_cannot_change_another_users_exercise),
        isolated!("delete", "/api/v1/exercises/{id}", a_user_cannot_delete_another_users_exercise),
        isolated!("get", "/api/v1/routines", routines_list_only_the_users_own),
        isolated!("post", "/api/v1/routines", a_routine_cannot_pick_another_users_exercise),
        isolated!("get", "/api/v1/routines/{id}", a_user_cannot_read_another_users_routine),
        isolated!("put", "/api/v1/routines/{id}", a_user_cannot_replace_another_users_routine),
        isolated!("delete", "/api/v1/routines/{id}", a_user_cannot_delete_another_users_routine),
        isolated!("get", "/api/v1/strength-sessions", strength_sessions_list_only_the_users_own),
        isolated!("put", "/api/v1/strength-sessions/{id}/routine", a_user_cannot_pick_for_another_users_session),
        isolated!("get", "/api/v1/days/{date}", today_shows_only_the_users_own_day),
        isolated!("get", "/api/v1/days/{date}/recovery", recovery_reads_only_the_users_own_nights),
        isolated!("get", "/api/v1/days/{date}/strain", strain_counts_only_the_users_own_activities),
        isolated!("get", "/api/v1/days/{date}/sleep", sleep_reads_only_the_users_own_nights),
        isolated!("get", "/api/v1/days/{date}/train", train_loads_only_the_users_own_sessions),
        isolated!("get", "/api/v1/days/{date}/recovery/range", recovery_ranges_read_only_the_users_own_nights),
        isolated!("get", "/api/v1/days/{date}/strain/range", strain_ranges_count_only_the_users_own_activities),
        isolated!("get", "/api/v1/days/{date}/sleep/range", sleep_ranges_read_only_the_users_own_nights),
        isolated_with_db!("get", "/api/v1/workouts", workout_lists_show_only_the_users_own),
        isolated_with_db!("get", "/api/v1/workouts/{id}", a_workout_is_read_only_by_its_user),
        isolated_with_db!("get", "/api/v1/workouts/{id}/streams", a_workouts_streams_are_read_only_by_its_user),
        isolated!("get", "/api/v1/check-ins", check_in_lists_show_only_the_users_own),
        isolated!("get", "/api/v1/check-ins/{date}", a_check_in_is_read_only_by_its_user),
        isolated!("put", "/api/v1/check-ins/{date}", check_ins_and_their_keys_are_each_users_own),
        isolated_with_db!("get", "/api/v1/garmin", the_garmin_connection_shown_is_the_users_own),
        isolated_with_db!("put", "/api/v1/garmin/key", a_garmin_key_replaces_only_the_users_own),
        isolated_with_db!("delete", "/api/v1/garmin/key", disconnecting_garmin_leaves_the_other_users_key),
        isolated_with_db!("post", "/api/v1/garmin/sync", a_garmin_sync_request_runs_only_the_users_own),
        isolated_with_db!("get", "/api/v1/intervals", the_intervals_connection_shown_is_the_users_own),
        isolated_with_db!("put", "/api/v1/intervals/key", an_intervals_key_replaces_only_the_users_own),
        isolated_with_db!("delete", "/api/v1/intervals/key", disconnecting_intervals_leaves_the_other_users_workouts),
        isolated_with_db!("post", "/api/v1/intervals/send", an_intervals_send_request_runs_only_the_users_own),
        isolated!("get", "/api/v1/imports/macrofactor", the_last_import_is_each_users_own),
        isolated_with_db!("post", "/api/v1/imports/macrofactor", an_import_replaces_only_the_users_own_days),
        isolated_with_db!("get", "/api/v1/zones", zones_show_only_the_users_own),
        isolated!("put", "/api/v1/zones/{kind}", zones_saved_are_each_users_own),
        isolated_with_db!(
            "post",
            "/api/v1/zone-suggestions/{id}/accept",
            a_user_cannot_accept_another_users_suggestion
        ),
        isolated_with_db!(
            "post",
            "/api/v1/zone-suggestions/{id}/dismiss",
            a_user_cannot_dismiss_another_users_suggestion
        ),
        isolated!("put", "/api/v1/zone-preferences", zone_preferences_are_each_users_own),
        isolated_with_db!("get", "/api/v1/notifications", the_inbox_lists_only_the_users_own),
        isolated_with_db!("get", "/api/v1/notifications/pending", pending_notifications_are_only_the_users_own),
        isolated_with_db!(
            "post",
            "/api/v1/notifications/delivered",
            a_user_cannot_mark_another_users_notification_delivered
        ),
        isolated_with_db!("post", "/api/v1/notifications/{id}/opened", a_user_cannot_open_another_users_notification),
        isolated!("get", "/api/v1/notification-settings", notification_settings_read_are_each_users_own),
        isolated!("put", "/api/v1/notification-settings", notification_settings_saved_are_each_users_own),
        isolated!("get", "/api/v1/settings", settings_read_are_each_users_own),
        isolated!("put", "/api/v1/settings/units", units_saved_are_each_users_own),
        isolated!("put", "/api/v1/settings/calculations", the_sex_for_calculations_saved_is_each_users_own),
        isolated!("get", "/api/v1/plans", plan_lists_show_only_the_users_own),
        isolated!("post", "/api/v1/plans", plans_of_one_sport_are_counted_per_user),
        isolated!("post", "/api/v1/plans/preview", a_preview_reads_only_the_users_own_plans),
        isolated!("get", "/api/v1/plans/{id}", a_plan_is_read_only_by_its_user),
        isolated!("patch", "/api/v1/plans/{id}", a_user_cannot_change_another_users_plan),
        isolated_with_db!("get", "/api/v1/plan-weeks/{week_start}", a_solved_week_is_read_only_by_its_user),
        isolated_with_db!(
            "get",
            "/api/v1/plan-weeks/{week_start}/sessions/{session_id}/moves",
            a_sessions_moves_are_read_only_by_its_user
        ),
        isolated_with_db!(
            "post",
            "/api/v1/plan-weeks/{week_start}/sessions/{session_id}/move",
            a_user_cannot_move_another_users_session
        ),
        isolated_with_db!(
            "post",
            "/api/v1/plan-weeks/{week_start}/sessions/{session_id}/skip",
            a_user_cannot_skip_another_users_session
        ),
        isolated_with_db!(
            "post",
            "/api/v1/plan-weeks/{week_start}/sessions/{session_id}/send",
            a_user_cannot_send_another_users_session
        ),
        isolated_with_db!(
            "get",
            "/api/v1/plan-weeks/{week_start}/sessions/{session_id}/fit",
            a_user_cannot_download_another_users_session
        ),
        isolated!("get", "/api/v1/planning-settings", planning_settings_read_are_each_users_own),
        isolated!("put", "/api/v1/planning-settings", planning_settings_saved_are_each_users_own),
    ]
}

#[test]
fn every_operation_has_an_isolation_case() {
    let operations: BTreeSet<Operation> = routes().operations().iter().copied().collect();
    let mut covered = BTreeSet::new();
    for case in cases() {
        let op = Operation { method: case.method, path: case.path };
        assert!(covered.insert(op), "{} {} has two isolation cases", case.method, case.path);
        if let Coverage::NoUserData(why) = case.coverage {
            assert!(!why.trim().is_empty(), "{} {}: say why it serves no user data", case.method, case.path);
        }
    }
    let missing: Vec<_> = operations.difference(&covered).map(|op| format!("{} {}", op.method, op.path)).collect();
    let stale: Vec<_> = covered.difference(&operations).map(|op| format!("{} {}", op.method, op.path)).collect();
    assert!(missing.is_empty(), "operations without an isolation case in tests/isolation.rs: {missing:?}");
    assert!(stale.is_empty(), "isolation cases for operations app::routes() doesn't serve: {stale:?}");
}

#[tokio::test]
async fn every_isolated_operation_keeps_each_users_data_to_them() {
    for case in cases() {
        if let Coverage::NoUserData(_) = case.coverage {
            continue;
        }
        for test_db in common::databases().await {
            let app = common::app(&test_db.pool);
            let users = common::two_users(&app).await;
            match case.coverage {
                Coverage::Isolated(check) => check(app, users, test_db.kind).await,
                Coverage::IsolatedWithDb(check) => check(app, users, test_db.pool.clone(), test_db.kind).await,
                Coverage::NoUserData(_) => unreachable!(),
            }
            test_db.close().await;
        }
    }
}

fn token(user: &TestUser) -> Option<&str> {
    Some(&user.access_token)
}

/// The ids of the devices `user` lists.
async fn device_ids(app: &Router, user: &TestUser) -> Vec<String> {
    let (status, list) = call(app, "GET", "/api/v1/devices", token(user), None).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    list["devices"].as_array().unwrap().iter().map(|d| d["id"].as_str().unwrap().to_owned()).collect()
}

async fn sign_up_cannot_take_another_users_email(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    // An invite in hand doesn't let anyone register an email that is already an account.
    let code = common::invite(&app, &a.access_token).await;
    let body =
        json!({ "email": b.email, "password": "another-password-2", "device_name": "Phone", "invite_code": code });
    let (status, err) = call(&app, "POST", "/api/v1/auth/register", None, Some(body)).await;
    assert_eq!((status, err["code"].as_str()), (StatusCode::CONFLICT, Some("email_taken")), "{kind}");

    // B's account and devices are untouched.
    assert_eq!(device_ids(&app, &b).await, std::slice::from_ref(&b.device_id), "{kind}");
    let (_, me) = call(&app, "GET", "/api/v1/me", token(&b), None).await;
    assert_eq!(me, b.account, "{kind}");
}

async fn sign_in_opens_only_the_users_own_account(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    // A wrong password for A's email opens nothing and adds no device to A.
    let wrong = json!({ "email": a.email, "password": "not-the-password", "device_name": "Phone" });
    let (status, err) = call(&app, "POST", "/api/v1/auth/sign-in", None, Some(wrong)).await;
    assert_eq!((status, err["code"].as_str()), (StatusCode::UNAUTHORIZED, Some("invalid_credentials")), "{kind}");
    assert_eq!(device_ids(&app, &a).await, std::slice::from_ref(&a.device_id), "{kind}");

    // B signing in gets B's account, and the new device is B's alone.
    let body = json!({ "email": b.email, "password": PASSWORD, "device_name": "Tablet" });
    let (status, session) = call(&app, "POST", "/api/v1/auth/sign-in", None, Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{kind}: {session}");
    assert_eq!(session["account"], b.account, "{kind}");
    let new_device = common::text(&session, "device_id");
    assert_eq!(device_ids(&app, &b).await, [b.device_id.clone(), new_device], "{kind}");
    assert_eq!(device_ids(&app, &a).await, std::slice::from_ref(&a.device_id), "{kind}");
}

async fn refresh_renews_only_the_tokens_own_device(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let mut renewed = Vec::new();
    for user in [&a, &b] {
        let body = json!({ "refresh_token": user.refresh_token });
        let (status, session) = call(&app, "POST", "/api/v1/auth/refresh", None, Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {session}");
        assert_eq!(session["account"], user.account, "{kind}");
        assert_eq!(session["device_id"], json!(user.device_id), "{kind}");
        renewed.push(TestUser { access_token: common::text(&session, "access_token"), ..user.clone() });
    }
    // A's used refresh token presented again revokes A's device, and only A's.
    let again = json!({ "refresh_token": a.refresh_token });
    let (status, _) = call(&app, "POST", "/api/v1/auth/refresh", None, Some(again)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{kind}");
    let (status, _) = call(&app, "GET", "/api/v1/me", token(&renewed[0]), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{kind}: A's device is revoked");
    assert_eq!(
        device_ids(&app, &renewed[1]).await,
        std::slice::from_ref(&b.device_id),
        "{kind}: B's device is untouched"
    );
}

async fn me_is_each_users_own_account(app: Router, users: TwoUsers, kind: &'static str) {
    for user in [&users.a, &users.b] {
        let (status, me) = call(&app, "GET", "/api/v1/me", token(user), None).await;
        assert_eq!(status, StatusCode::OK, "{kind}");
        assert_eq!(me, user.account, "{kind}");
    }
}

async fn a_profile_change_reaches_only_the_users_own_account(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    // B can't take A's email, and the admin is no exception the other way.
    for (actor, other) in [(&b, &a), (&a, &b)] {
        let body = json!({ "email": other.email, "name": "Invented" });
        let (status, err) = call(&app, "PUT", "/api/v1/me", token(actor), Some(body)).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::CONFLICT, Some("email_taken")), "{kind}");
    }
    // B's change is B's alone: the request names no account.
    let body = json!({ "email": "renamed-b@example.com", "name": "Invented B" });
    let (status, me) = call(&app, "PUT", "/api/v1/me", token(&b), Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{kind}");
    assert_eq!((me["id"].as_str(), me["name"].as_str()), (Some(b.user_id.as_str()), Some("Invented B")), "{kind}");
    let (status, me) = call(&app, "GET", "/api/v1/me", token(&a), None).await;
    assert_eq!((status, me), (StatusCode::OK, a.account.clone()), "{kind}: A's account is untouched");
    // B now signs in with the new email only; A's still works.
    for (email, expected) in [
        ("renamed-b@example.com", StatusCode::OK),
        (b.email.as_str(), StatusCode::UNAUTHORIZED),
        (a.email.as_str(), StatusCode::OK),
    ] {
        let body = json!({ "email": email, "password": PASSWORD, "device_name": "Tablet" });
        let (status, _) = call(&app, "POST", "/api/v1/auth/sign-in", None, Some(body)).await;
        assert_eq!(status, expected, "{kind}: {email}");
    }
}

async fn a_password_change_reaches_only_the_users_own_account(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let new_password = "invented-password-2";
    // B changes B's password; the request names no account, so A's is untouched.
    let body = json!({ "current_password": PASSWORD, "new_password": new_password });
    let (status, _) = call(&app, "POST", "/api/v1/me/password", token(&b), Some(body)).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{kind}");
    for (email, password, expected) in [
        (&b.email, new_password, StatusCode::OK),
        (&b.email, PASSWORD, StatusCode::UNAUTHORIZED),
        (&a.email, PASSWORD, StatusCode::OK),
        (&a.email, new_password, StatusCode::UNAUTHORIZED),
    ] {
        let body = json!({ "email": email, "password": password, "device_name": "Tablet" });
        let (status, _) = call(&app, "POST", "/api/v1/auth/sign-in", None, Some(body)).await;
        assert_eq!(status, expected, "{kind}: {email}");
    }
    // B's new password doesn't confirm the admin's change, and A's devices stay signed in.
    let body = json!({ "current_password": new_password, "new_password": "invented-password-3" });
    let (status, _) = call(&app, "POST", "/api/v1/me/password", token(&a), Some(body)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{kind}");
    let (status, me) = call(&app, "GET", "/api/v1/me", token(&a), None).await;
    assert_eq!((status, me), (StatusCode::OK, a.account.clone()), "{kind}");
}

async fn devices_list_only_the_users_own(app: Router, users: TwoUsers, kind: &'static str) {
    // The admin is no exception: A sees only A's devices.
    for user in [&users.a, &users.b] {
        assert_eq!(device_ids(&app, user).await, std::slice::from_ref(&user.device_id), "{kind}");
    }
}

async fn a_user_cannot_revoke_another_users_device(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    // Neither the member nor the admin can revoke the other's device: it is not found.
    for (actor, owner) in [(&b, &a), (&a, &b)] {
        let uri = format!("/api/v1/devices/{}", owner.device_id);
        let (status, err) = call(&app, "DELETE", &uri, token(actor), None).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")), "{kind}");
    }
    // Both devices and their tokens still work.
    for user in [&a, &b] {
        let (status, _) = call(&app, "GET", "/api/v1/me", token(user), None).await;
        assert_eq!(status, StatusCode::OK, "{kind}");
        let refresh = json!({ "refresh_token": user.refresh_token });
        let (status, _) = call(&app, "POST", "/api/v1/auth/refresh", None, Some(refresh)).await;
        assert_eq!(status, StatusCode::OK, "{kind}");
    }
}

async fn only_the_admin_creates_invites(app: Router, users: TwoUsers, kind: &'static str) {
    let (status, err) = call(&app, "POST", "/api/v1/admin/invites", token(&users.b), None).await;
    assert_eq!((status, err["code"].as_str()), (StatusCode::FORBIDDEN, Some("forbidden")), "{kind}");
    let (status, invite): (_, Value) = call(&app, "POST", "/api/v1/admin/invites", token(&users.a), None).await;
    assert_eq!(status, StatusCode::CREATED, "{kind}");
    // The invite names no account: it carries only its own id, code and times.
    let mut keys: Vec<&str> = invite.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["code", "created_at", "expires_at", "id"], "{kind}");
}

async fn only_the_admin_lists_invites_without_their_codes(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let (status, err) = call(&app, "GET", "/api/v1/admin/invites", token(&b), None).await;
    assert_eq!((status, err["code"].as_str()), (StatusCode::FORBIDDEN, Some("forbidden")), "{kind}");

    let code = common::invite(&app, &a.access_token).await;
    let (status, list) = call(&app, "GET", "/api/v1/admin/invites", token(&a), None).await;
    assert_eq!(status, StatusCode::OK, "{kind}: {list}");
    let invites = list["invites"].as_array().unwrap();
    assert_eq!(invites.len(), 2, "{kind}: {list}");
    // Newest first: the open one, then the one B signed up with, which names B by email and nothing more.
    assert!(invites[0].get("used_by").is_none() && invites[0].get("used_at").is_none(), "{kind}: {list}");
    assert_eq!(invites[1]["used_by"], json!({ "id": b.user_id, "email": b.email }), "{kind}: {list}");
    // No code: the server never kept one.
    assert!(!list.to_string().contains(&code), "{kind}: {list}");
    let mut keys: Vec<&str> = invites[1].as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["created_at", "expires_at", "id", "used_at", "used_by"], "{kind}");
}

async fn only_the_admin_revokes_and_only_their_own_invites(
    app: Router,
    users: TwoUsers,
    pool: AnyPool,
    kind: &'static str,
) {
    let TwoUsers { a, b } = users;
    common::invite(&app, &a.access_token).await;
    let (_, list) = call(&app, "GET", "/api/v1/admin/invites", token(&a), None).await;
    let open = list["invites"][0]["id"].as_str().unwrap().to_owned();
    let used = list["invites"][1]["id"].as_str().unwrap().to_owned();
    // An invite B made (the repository allows it; no endpoint does), which the admin can't reach either.
    let now = pulse_api::db::now_ms();
    let theirs =
        pulse_api::accounts::create_invite(&pool, &b.scope(), "invented-hash-b", now, now + 60_000).await.unwrap();

    let path = |id: &str| format!("/api/v1/admin/invites/{id}");
    let (status, err) = call(&app, "DELETE", &path(&open), token(&b), None).await;
    assert_eq!((status, err["code"].as_str()), (StatusCode::FORBIDDEN, Some("forbidden")), "{kind}");
    let (status, err) = call(&app, "DELETE", &path(&theirs), token(&a), None).await;
    assert_eq!((status, err["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")), "{kind}");
    let (status, err) = call(&app, "DELETE", &path(&used), token(&a), None).await;
    assert_eq!((status, err["code"].as_str()), (StatusCode::CONFLICT, Some("invite_used")), "{kind}");
    let (status, _) = call(&app, "DELETE", &path(&open), token(&a), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{kind}");

    // B's invite is still there; the admin's revoked one is gone, the used one stays.
    let count = |id: String| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM invites WHERE id = $1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    assert_eq!((count(theirs).await, count(open).await, count(used).await), (1, 0, 1), "{kind}");
}

async fn only_the_admin_lists_users_and_no_health_data(
    app: Router,
    users: TwoUsers,
    pool: AnyPool,
    kind: &'static str,
) {
    let TwoUsers { a, b } = users;
    seed_job(&pool, &b, "garmin_sync", true).await;
    let (status, _) = call(&app, "POST", "/api/v1/health/samples", token(&b), Some(weight_batch(81.25))).await;
    assert_eq!(status, StatusCode::OK, "{kind}");

    let (status, err) = call(&app, "GET", "/api/v1/admin/users", token(&b), None).await;
    assert_eq!((status, err["code"].as_str()), (StatusCode::FORBIDDEN, Some("forbidden")), "{kind}");

    let (status, list) = call(&app, "GET", "/api/v1/admin/users", token(&a), None).await;
    assert_eq!(status, StatusCode::OK, "{kind}: {list}");
    let listed = list["users"].as_array().unwrap();
    // Oldest first: the admin, then B with B's failing sync and its error code.
    assert_eq!(listed.len(), 2, "{kind}: {list}");
    assert_eq!((&listed[0]["id"], &listed[0]["is_admin"]), (&json!(a.user_id), &json!(true)), "{kind}");
    assert_eq!((&listed[1]["email"], &listed[1]["is_admin"]), (&json!(b.email), &json!(false)), "{kind}");
    assert_eq!(listed[0]["jobs"], json!([]), "{kind}: {list}");
    assert_eq!(listed[1]["jobs"][0]["last_error"], "key_expired", "{kind}: {list}");
    // Nothing else of theirs: no password hash, no health data.
    for user in listed {
        let mut keys: Vec<&str> = user.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["created_at", "email", "id", "is_admin", "jobs"], "{kind}");
    }
    let text = list.to_string();
    assert!(!text.contains("81.25") && !text.contains("argon2"), "{kind}: {list}");
}

async fn only_the_admin_sees_the_planner_status(app: Router, users: TwoUsers, kind: &'static str) {
    let (status, err) = call(&app, "GET", "/api/v1/admin/planner", token(&users.b), None).await;
    assert_eq!((status, err["code"].as_str()), (StatusCode::FORBIDDEN, Some("forbidden")), "{kind}");
    // The tests' planner address answers nothing.
    let (status, planner) = call(&app, "GET", "/api/v1/admin/planner", token(&users.a), None).await;
    assert_eq!((status, &planner["reachable"]), (StatusCode::OK, &json!(false)), "{kind}: {planner}");
    let mut keys: Vec<&str> = planner.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["checked_at", "reachable"], "{kind}");
}

/// Seeds a schedule of `kind` for `user`, and a failed last run when `failed`.
async fn seed_job(pool: &AnyPool, user: &TestUser, kind: &str, failed: bool) {
    let scope = user.scope();
    jobs::schedule(pool, &scope, kind, 4_000_000_000_000).await.unwrap();
    if failed {
        jobs::started(pool, &scope, kind, 3_000_000_000_000).await.unwrap();
        let at = 3_000_000_060_000;
        jobs::finished(pool, &scope, kind, RunStatus::Failed, Some("key_expired"), at, 4_000_000_000_000)
            .await
            .unwrap();
    }
}

/// The kinds of the jobs `user` lists.
async fn job_kinds(app: &Router, user: &TestUser) -> Vec<String> {
    let (status, list) = call(app, "GET", "/api/v1/jobs", token(user), None).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    list["jobs"].as_array().unwrap().iter().map(|j| j["kind"].as_str().unwrap().to_owned()).collect()
}

async fn jobs_list_only_the_users_own(app: Router, users: TwoUsers, pool: AnyPool, kind: &'static str) {
    let TwoUsers { a, b } = users;
    seed_job(&pool, &a, "a_only_job", false).await;
    seed_job(&pool, &b, "b_only_job", true).await;
    seed_job(&pool, &b, "shared_job", false).await;
    seed_job(&pool, &a, "shared_job", false).await;

    // The admin is no exception: A sees only A's jobs, and none of B's failures.
    assert_eq!(job_kinds(&app, &a).await, ["a_only_job", "shared_job"], "{kind}");
    assert_eq!(job_kinds(&app, &b).await, ["b_only_job", "shared_job"], "{kind}");
    let (_, list) = call(&app, "GET", "/api/v1/jobs", token(&a), None).await;
    assert!(list["jobs"].as_array().unwrap().iter().all(|j| j.get("last_error").is_none()), "{kind}: {list}");
}

async fn only_the_admin_sees_job_health_and_no_health_data(
    app: Router,
    users: TwoUsers,
    pool: AnyPool,
    kind: &'static str,
) {
    let TwoUsers { a, b } = users;
    seed_job(&pool, &a, "garmin_sync", false).await;
    seed_job(&pool, &b, "garmin_sync", true).await;

    let (status, err) = call(&app, "GET", "/api/v1/admin/jobs", token(&b), None).await;
    assert_eq!((status, err["code"].as_str()), (StatusCode::FORBIDDEN, Some("forbidden")), "{kind}");

    let (status, health) = call(&app, "GET", "/api/v1/admin/jobs", token(&a), None).await;
    assert_eq!(status, StatusCode::OK, "{kind}: {health}");
    assert_eq!(health["kinds"][0]["users"], json!(2), "{kind}: {health}");
    assert_eq!(health["kinds"][0]["failing"], json!(1), "{kind}: {health}");
    // Users by id with their job times and codes: no email, nothing else of theirs.
    let text = health.to_string();
    assert!(!text.contains(&a.email) && !text.contains(&b.email), "{kind}: {health}");
    for user in health["users"].as_array().unwrap() {
        let mut keys: Vec<&str> = user.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["jobs", "user_id"], "{kind}");
    }
}

/// One invented weight sample, `kg` heavy, with the record id every user shares here.
fn weight_batch(kg: f64) -> Value {
    json!({
        "source": "health_connect",
        "samples": [{
            "record_id": "shared-record-id", "kind": "weight", "start": "2026-03-02T06:15:00Z", "utc_offset_min": 0,
            "weight": { "kg": kg },
        }],
    })
}

/// Uploads `user`'s weight sample again and returns what the server did with it: `stored` if the user didn't have it,
/// `unchanged` if the user had it as it is, `updated` if the user had it with another value.
async fn resend_weight(app: &Router, user: &TestUser, kg: f64) -> &'static str {
    let (status, result) = call(app, "POST", "/api/v1/health/samples", token(user), Some(weight_batch(kg))).await;
    assert_eq!(status, StatusCode::OK, "{result}");
    let counts = ["stored", "updated", "unchanged"].map(|k| result[k].as_i64().unwrap());
    match counts {
        [1, 0, 0] => "stored",
        [0, 1, 0] => "updated",
        [0, 0, 1] => "unchanged",
        _ => panic!("unexpected result {result}"),
    }
}

async fn health_samples_reach_only_the_users_own(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    // The same platform record id from two users is two records: B's upload is new to B and leaves A's as it was.
    assert_eq!(resend_weight(&app, &a, 61.0).await, "stored", "{kind}");
    assert_eq!(resend_weight(&app, &b, 72.0).await, "stored", "{kind}");
    assert_eq!(resend_weight(&app, &a, 61.0).await, "unchanged", "{kind}: B's upload didn't touch A's record");
    assert_eq!(resend_weight(&app, &b, 72.0).await, "unchanged", "{kind}");

    // Neither the member nor the admin can delete the other's record by its id: only their own goes.
    for (actor, owner, actor_kg, owner_kg) in [(&b, &a, 72.0, 61.0), (&a, &b, 61.0, 72.0)] {
        let body = json!({ "source": "health_connect", "samples": [], "deleted_record_ids": ["shared-record-id"] });
        let (status, result) = call(&app, "POST", "/api/v1/health/samples", token(actor), Some(body)).await;
        assert_eq!((status, &result["deleted"]), (StatusCode::OK, &json!(1)), "{kind}: {result}");
        assert_eq!(resend_weight(&app, owner, owner_kg).await, "unchanged", "{kind}: the other's record is untouched");
        assert_eq!(resend_weight(&app, actor, actor_kg).await, "stored", "{kind}: the actor's own was deleted");
    }
}

/// `user`'s export: the `pulse-export.json` of the archive.
async fn exported(app: &Router, user: &TestUser) -> Value {
    use axum::body::Body;
    use axum::http::{Request, header};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    let req = Request::builder()
        .uri("/api/v1/me/export")
        .header(header::AUTHORIZATION, format!("Bearer {}", user.access_token))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    serde_json::from_reader(archive.by_name("pulse-export.json").unwrap()).unwrap()
}

async fn the_export_holds_only_the_users_own_data(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    assert_eq!(resend_weight(&app, &a, 61.0).await, "stored", "{kind}");
    assert_eq!(resend_weight(&app, &b, 72.0).await, "stored", "{kind}");

    // The admin is no exception: each export holds the user's own account, device and sample, and nothing of the
    // other's.
    for (user, other, kg) in [(&a, &b, 61.0), (&b, &a, 72.0)] {
        let export = exported(&app, user).await;
        assert_eq!(export["account"], user.account, "{kind}");
        let devices: Vec<&Value> = export["devices"].as_array().unwrap().iter().map(|d| &d["id"]).collect();
        assert_eq!(devices, [&json!(user.device_id)], "{kind}");
        let samples = export["health_samples"].as_array().unwrap();
        assert_eq!(samples.len(), 1, "{kind}");
        assert_eq!(samples[0]["data"], json!({ "kg": kg }), "{kind}");
        let text = export.to_string();
        assert!(!text.contains(&other.email) && !text.contains(&other.user_id), "{kind}: {export}");
    }
}

async fn deleting_an_account_leaves_the_other_users_data(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    assert_eq!(resend_weight(&app, &a, 61.0).await, "stored", "{kind}");
    assert_eq!(resend_weight(&app, &b, 72.0).await, "stored", "{kind}");

    // The request names no account: B's password deletes B, and A's password can't be used by B.
    let with_a_password = json!({ "password": "not-b-password" });
    let (status, _) = call(&app, "POST", "/api/v1/me/delete", token(&b), Some(with_a_password)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{kind}");
    // The admin can't delete their account while B's is there, and never B's.
    let (status, err) = call(&app, "POST", "/api/v1/me/delete", token(&a), Some(json!({ "password": PASSWORD }))).await;
    assert_eq!((status, err["code"].as_str()), (StatusCode::CONFLICT, Some("admin_has_members")), "{kind}");
    assert_eq!(resend_weight(&app, &b, 72.0).await, "unchanged", "{kind}: B's data is untouched");

    let (status, _) = call(&app, "POST", "/api/v1/me/delete", token(&b), Some(json!({ "password": PASSWORD }))).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{kind}");
    // A's account, device and sample are as they were.
    let (status, me) = call(&app, "GET", "/api/v1/me", token(&a), None).await;
    assert_eq!((status, me), (StatusCode::OK, a.account.clone()), "{kind}");
    assert_eq!(device_ids(&app, &a).await, std::slice::from_ref(&a.device_id), "{kind}");
    assert_eq!(resend_weight(&app, &a, 61.0).await, "unchanged", "{kind}: A's data is untouched");
}

/// Creates `user`'s own exercise `name`, the same as the catalogue's back squat, and returns its id.
async fn create_exercise(app: &Router, user: &TestUser, name: &str) -> String {
    let body = json!({ "name": name, "same_as": "back_squat" });
    let (status, exercise) = call(app, "POST", "/api/v1/exercises", token(user), Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{exercise}");
    common::text(&exercise, "id")
}

/// The names of `user`'s own exercises, as `GET /api/v1/exercises` lists them.
async fn custom_exercise_names(app: &Router, user: &TestUser) -> Vec<String> {
    let (status, list) = call(app, "GET", "/api/v1/exercises", token(user), None).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    list["exercises"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["source"] == "custom")
        .map(|e| e["name"].as_str().unwrap().to_owned())
        .collect()
}

/// A routine named `name` with one exercise, `exercise`.
fn routine_body(name: &str, exercise: &str) -> Value {
    json!({ "name": name, "exercises": [{ "name": exercise, "sets": 3, "reps_min": 8, "reps_max": 10 }] })
}

/// Creates `user`'s routine `name` with one exercise and returns its id.
async fn create_routine(app: &Router, user: &TestUser, name: &str, exercise: &str) -> String {
    let (status, routine) =
        call(app, "POST", "/api/v1/routines", token(user), Some(routine_body(name, exercise))).await;
    assert_eq!(status, StatusCode::CREATED, "{routine}");
    common::text(&routine, "id")
}

/// The names of `user`'s routines.
async fn routine_names(app: &Router, user: &TestUser) -> Vec<String> {
    let (status, list) = call(app, "GET", "/api/v1/routines", token(user), None).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    list["routines"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap().to_owned()).collect()
}

async fn exercises_list_only_the_users_own(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    create_exercise(&app, &a, "A's Squat").await;
    create_exercise(&app, &b, "B's Squat").await;
    // The admin is no exception: each sees the catalogue and only their own exercises.
    assert_eq!(custom_exercise_names(&app, &a).await, ["A's Squat"], "{kind}");
    assert_eq!(custom_exercise_names(&app, &b).await, ["B's Squat"], "{kind}");
}

async fn exercise_names_are_each_users_own(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    // The same name for two users is two exercises: B's isn't refused because A has one.
    let a_id = create_exercise(&app, &a, "Zercher Squat").await;
    let b_id = create_exercise(&app, &b, "Zercher Squat").await;
    assert_ne!(a_id, b_id, "{kind}");
    // A second one of the same name is refused for its own user only.
    let again = json!({ "name": "zercher squat", "same_as": "front_squat" });
    let (status, err) = call(&app, "POST", "/api/v1/exercises", token(&b), Some(again)).await;
    assert_eq!((status, err["code"].as_str()), (StatusCode::CONFLICT, Some("exercise_name_taken")), "{kind}");
    assert_eq!(custom_exercise_names(&app, &a).await, ["Zercher Squat"], "{kind}");
}

async fn unmapped_exercises_come_only_from_the_users_routines(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let a_routine = create_routine(&app, &a, "Day A", "A Mystery Lift").await;
    let b_routine = create_routine(&app, &b, "Day B", "B Mystery Lift").await;
    // A's own exercise of B's name maps nothing of B's.
    create_exercise(&app, &a, "B Mystery Lift").await;
    for (user, name, routine) in [(&a, "A Mystery Lift", &a_routine), (&b, "B Mystery Lift", &b_routine)] {
        let (status, list) = call(&app, "GET", "/api/v1/exercises/unmapped", token(user), None).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {list}");
        assert_eq!(list, json!({ "exercises": [{ "name": name, "routine_ids": [routine] }] }), "{kind}");
    }
}

async fn a_user_cannot_change_another_users_exercise(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let a_id = create_exercise(&app, &a, "A's Lift").await;
    let b_id = create_exercise(&app, &b, "B's Lift").await;
    // Neither the member nor the admin can change the other's exercise: it is not found.
    for (actor, owner_id) in [(&b, &a_id), (&a, &b_id)] {
        let body = json!({ "name": "Taken Over", "same_as": "deadlift" });
        let (status, err) = call(&app, "PUT", &format!("/api/v1/exercises/{owner_id}"), token(actor), Some(body)).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")), "{kind}");
    }
    assert_eq!(custom_exercise_names(&app, &a).await, ["A's Lift"], "{kind}");
    assert_eq!(custom_exercise_names(&app, &b).await, ["B's Lift"], "{kind}");
}

async fn a_user_cannot_delete_another_users_exercise(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let a_id = create_exercise(&app, &a, "A's Lift").await;
    let b_id = create_exercise(&app, &b, "B's Lift").await;
    for (actor, owner_id) in [(&b, &a_id), (&a, &b_id)] {
        let (status, err) = call(&app, "DELETE", &format!("/api/v1/exercises/{owner_id}"), token(actor), None).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")), "{kind}");
    }
    assert_eq!(custom_exercise_names(&app, &a).await, ["A's Lift"], "{kind}");
    assert_eq!(custom_exercise_names(&app, &b).await, ["B's Lift"], "{kind}");
}

async fn routines_list_only_the_users_own(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let a_upper = create_routine(&app, &a, "Upper A", "Bench Press").await;
    let b_upper = create_routine(&app, &b, "Upper B", "Bench Press").await;
    // The same name for two users is two routines.
    let b_same = create_routine(&app, &b, "Upper A", "Bench Press").await;
    assert_eq!(routine_names(&app, &a).await, ["Upper A"], "{kind}");
    assert_eq!(routine_names(&app, &b).await, ["Upper A", "Upper B"], "{kind}");

    // Each user's rotation is their own: B's routines in it don't move A's place, and taking one out closes only B's
    // gap.
    for (user, id, name) in [(&b, &b_upper, "Upper B"), (&b, &b_same, "Upper A"), (&a, &a_upper, "Upper A")] {
        let mut body = routine_body(name, "Bench Press");
        body["in_rotation"] = json!(true);
        let (status, routine) = call(&app, "PUT", &format!("/api/v1/routines/{id}"), token(user), Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {routine}");
    }
    let mut out = routine_body("Upper B", "Bench Press");
    out["in_rotation"] = json!(false);
    let (status, _) = call(&app, "PUT", &format!("/api/v1/routines/{b_upper}"), token(&b), Some(out)).await;
    assert_eq!(status, StatusCode::OK, "{kind}");
    let list_of = |user: &TestUser| {
        let (app, token) = (app.clone(), user.access_token.clone());
        async move {
            let (status, list) = call(&app, "GET", "/api/v1/routines", Some(&token), None).await;
            assert_eq!(status, StatusCode::OK, "{list}");
            list
        }
    };
    assert_eq!(list_of(&a).await["routines"][0]["rotation_position"], json!(1), "{kind}");
    assert_eq!(list_of(&b).await["routines"][0]["rotation_position"], json!(1), "{kind}: B's Upper A");

    // B's session titled "Upper A" was done with B's routine: A's list neither dates it nor moves A's next.
    let yesterday = (chrono::Utc::now() - chrono::TimeDelta::days(1)).date_naive();
    let batch = json!({
        "source": "health_connect",
        "samples": [{
            "record_id": "b-upper", "kind": "workout", "start": format!("{yesterday}T12:00:00Z"),
            "end": format!("{yesterday}T12:50:00Z"), "utc_offset_min": 0,
            "workout": { "activity_type": "strength_training", "title": "Upper A" },
        }],
    });
    let (status, result) = call(&app, "POST", "/api/v1/health/samples", token(&b), Some(batch)).await;
    assert_eq!(status, StatusCode::OK, "{kind}: {result}");
    let a_list = list_of(&a).await;
    assert!(a_list["routines"][0].get("last_done_on").is_none(), "{kind}: {a_list}");
    assert_eq!(a_list["next_routine_id"], json!(a_upper), "{kind}");
    let b_list = list_of(&b).await;
    assert_eq!(b_list["routines"][0]["last_done_on"], json!(yesterday.to_string()), "{kind}");
}

async fn a_routine_cannot_pick_another_users_exercise(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let a_exercise = create_exercise(&app, &a, "A's Lift").await;
    // Neither user can name the other's exercise, the admin included: it isn't one they can pick.
    for (actor, owner) in [(&b, &a), (&a, &b)] {
        let owner_exercise =
            if owner.user_id == a.user_id { a_exercise.clone() } else { create_exercise(&app, &b, "B's Lift").await };
        let body = json!({
            "name": "Picked", "exercises": [{ "name": "Lift", "exercise_id": owner_exercise, "sets": 3, "reps_min": 5 }],
        });
        let (status, err) = call(&app, "POST", "/api/v1/routines", token(actor), Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}: {err}");
        assert_eq!(err["fields"][0]["field"], "exercises[0].exercise_id", "{kind}");
    }
    // A picking A's own works.
    let body = json!({
        "name": "Picked", "exercises": [{ "name": "Lift", "exercise_id": a_exercise, "sets": 3, "reps_min": 5 }],
    });
    let (status, routine) = call(&app, "POST", "/api/v1/routines", token(&a), Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{kind}: {routine}");
    assert_eq!(routine["exercises"][0]["exercise_id"], json!(a_exercise), "{kind}");
    assert!(routine_names(&app, &b).await.is_empty(), "{kind}");
}

async fn a_user_cannot_read_another_users_routine(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let a_id = create_routine(&app, &a, "Day A", "Deadlift").await;
    let b_id = create_routine(&app, &b, "Day B", "Deadlift").await;
    for (actor, own, other) in [(&a, &a_id, &b_id), (&b, &b_id, &a_id)] {
        let (status, err) = call(&app, "GET", &format!("/api/v1/routines/{other}"), token(actor), None).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")), "{kind}");
        let (status, routine) = call(&app, "GET", &format!("/api/v1/routines/{own}"), token(actor), None).await;
        assert_eq!((status, &routine["id"]), (StatusCode::OK, &json!(own)), "{kind}");
    }
}

async fn a_user_cannot_replace_another_users_routine(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let a_id = create_routine(&app, &a, "Day A", "Deadlift").await;
    let b_id = create_routine(&app, &b, "Day B", "Deadlift").await;
    for (actor, other) in [(&b, &a_id), (&a, &b_id)] {
        let body = routine_body("Taken Over", "Dip");
        let (status, err) = call(&app, "PUT", &format!("/api/v1/routines/{other}"), token(actor), Some(body)).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")), "{kind}");
    }
    assert_eq!(routine_names(&app, &a).await, ["Day A"], "{kind}");
    assert_eq!(routine_names(&app, &b).await, ["Day B"], "{kind}");
}

async fn a_user_cannot_delete_another_users_routine(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let a_id = create_routine(&app, &a, "Day A", "Deadlift").await;
    let b_id = create_routine(&app, &b, "Day B", "Deadlift").await;
    for (actor, other) in [(&b, &a_id), (&a, &b_id)] {
        let (status, err) = call(&app, "DELETE", &format!("/api/v1/routines/{other}"), token(actor), None).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")), "{kind}");
    }
    assert_eq!(routine_names(&app, &a).await, ["Day A"], "{kind}");
    assert_eq!(routine_names(&app, &b).await, ["Day B"], "{kind}");
}
/// Saves `user`'s check-in for `date` with `energy`, sending `key` as its `Idempotency-Key`; returns the answer.
async fn put_check_in(app: &Router, user: &TestUser, date: &str, key: &str, energy: i64) -> (StatusCode, Value) {
    let body = json!({ "utc_offset_min": 0, "energy": energy, "cycle": { "symptoms": ["cramps"] } });
    let uri = format!("/api/v1/check-ins/{date}");
    call_with(app, "PUT", &uri, token(user), &[("Idempotency-Key", key)], Some(body)).await
}

/// The energy of `user`'s check-in for `date`, or `None` when they have none.
async fn energy_on(app: &Router, user: &TestUser, date: &str) -> Option<i64> {
    let (status, check_in) = call(app, "GET", &format!("/api/v1/check-ins/{date}"), token(user), None).await;
    match status {
        StatusCode::OK => check_in["energy"].as_i64(),
        StatusCode::NOT_FOUND => None,
        _ => panic!("unexpected answer {status} {check_in}"),
    }
}

async fn check_ins_and_their_keys_are_each_users_own(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    // The same day and the same key from two users are two writes: B's is applied, not taken for a repeat of A's.
    assert_eq!(put_check_in(&app, &a, "2026-03-02", "shared-key", 2).await.0, StatusCode::OK, "{kind}");
    let (status, saved) = put_check_in(&app, &b, "2026-03-02", "shared-key", 5).await;
    assert_eq!((status, &saved["energy"]), (StatusCode::OK, &json!(5)), "{kind}: {saved}");
    assert_eq!(energy_on(&app, &a, "2026-03-02").await, Some(2), "{kind}: B's write left A's day alone");
    assert_eq!(energy_on(&app, &b, "2026-03-02").await, Some(5), "{kind}");

    // A key one user used on another day is still new to the other.
    assert_eq!(put_check_in(&app, &a, "2026-03-03", "a-only-key", 3).await.0, StatusCode::OK, "{kind}");
    assert_eq!(put_check_in(&app, &b, "2026-03-04", "a-only-key", 4).await.0, StatusCode::OK, "{kind}");
    assert_eq!(energy_on(&app, &b, "2026-03-03").await, None, "{kind}");
    assert_eq!(energy_on(&app, &a, "2026-03-04").await, None, "{kind}");
}

async fn a_check_in_is_read_only_by_its_user(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    put_check_in(&app, &b, "2026-03-02", "b-key", 4).await;
    // The admin is no exception: B's day is not found for A.
    assert_eq!(energy_on(&app, &a, "2026-03-02").await, None, "{kind}");
    put_check_in(&app, &a, "2026-03-05", "a-key", 1).await;
    assert_eq!(energy_on(&app, &b, "2026-03-05").await, None, "{kind}");
    assert_eq!(energy_on(&app, &b, "2026-03-02").await, Some(4), "{kind}");
}

async fn check_in_lists_show_only_the_users_own(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    put_check_in(&app, &a, "2026-03-01", "a-key", 1).await;
    put_check_in(&app, &b, "2026-03-02", "b-key", 4).await;
    for (user, date) in [(&a, "2026-03-01"), (&b, "2026-03-02")] {
        let uri = "/api/v1/check-ins?from=2026-01-01&to=2026-12-31";
        let (status, list) = call(&app, "GET", uri, token(user), None).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {list}");
        let dates: Vec<&str> =
            list["check_ins"].as_array().unwrap().iter().map(|c| c["date"].as_str().unwrap()).collect();
        assert_eq!(dates, [date], "{kind}");
    }
}

/// Saves `key` as `user`'s Garmin key, straight through the repository.
async fn seed_garmin_key(pool: &AnyPool, user: &TestUser, key: &str) {
    let server_key = common::fake_garmin::server_key();
    user_secrets::put(pool, Some(&server_key), &user.scope(), SecretKind::Garmin, key).await.unwrap();
}

/// The last 4 characters of the Garmin key `user` sees, `None` when not connected.
async fn garmin_last4(app: &Router, user: &TestUser) -> Option<String> {
    let (status, body) = call(app, "GET", "/api/v1/garmin", token(user), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["key"]["last4"].as_str().map(str::to_owned)
}

async fn the_garmin_connection_shown_is_the_users_own(
    _app: Router,
    users: TwoUsers,
    pool: AnyPool,
    kind: &'static str,
) {
    let TwoUsers { a, b } = users;
    let files = tempfile::tempdir().unwrap();
    let app = common::fake_garmin::app(&pool, files.path(), "http://127.0.0.1:9");
    seed_garmin_key(&pool, &b, "invented-garmin-key-b-2222").await;
    garmin::finish_sync(&pool, &b.scope(), "2027-01-01", "2027-03-01", 1_800_000_000_000).await.unwrap();
    // The admin is no exception: A sees no key and no sync of B's.
    let (_, body) = call(&app, "GET", "/api/v1/garmin", token(&a), None).await;
    assert_eq!(body, json!({ "connected": false }), "{kind}");
    let (_, body) = call(&app, "GET", "/api/v1/garmin", token(&b), None).await;
    assert_eq!((&body["key"]["last4"], &body["history_from"]), (&json!("2222"), &json!("2027-01-01")), "{kind}");
}

async fn a_garmin_key_replaces_only_the_users_own(_app: Router, users: TwoUsers, pool: AnyPool, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let files = tempfile::tempdir().unwrap();
    let (_garmin, url) = common::fake_garmin::start().await;
    let app = common::fake_garmin::app(&pool, files.path(), &url);
    for (user, key) in [(&a, "invented-garmin-key-a-1111"), (&b, "invented-garmin-key-b-2222")] {
        let (status, body) = call(&app, "PUT", "/api/v1/garmin/key", token(user), Some(json!({ "key": key }))).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {body}");
    }
    assert_eq!(garmin_last4(&app, &a).await.as_deref(), Some("1111"), "{kind}: B's key didn't replace A's");
    assert_eq!(garmin_last4(&app, &b).await.as_deref(), Some("2222"), "{kind}");
}

async fn disconnecting_garmin_leaves_the_other_users_key(
    _app: Router,
    users: TwoUsers,
    pool: AnyPool,
    kind: &'static str,
) {
    let TwoUsers { a, b } = users;
    let files = tempfile::tempdir().unwrap();
    let app = common::fake_garmin::app(&pool, files.path(), "http://127.0.0.1:9");
    seed_garmin_key(&pool, &a, "invented-garmin-key-a-1111").await;
    // B has no key: B's delete is not found, and A's key stays.
    let (status, _) = call(&app, "DELETE", "/api/v1/garmin/key", token(&b), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{kind}");
    assert_eq!(garmin_last4(&app, &a).await.as_deref(), Some("1111"), "{kind}");
    seed_garmin_key(&pool, &b, "invented-garmin-key-b-2222").await;
    let (status, _) = call(&app, "DELETE", "/api/v1/garmin/key", token(&a), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{kind}");
    assert_eq!(garmin_last4(&app, &b).await.as_deref(), Some("2222"), "{kind}");
}

async fn a_garmin_sync_request_runs_only_the_users_own(
    _app: Router,
    users: TwoUsers,
    pool: AnyPool,
    kind: &'static str,
) {
    let TwoUsers { a, b } = users;
    let files = tempfile::tempdir().unwrap();
    let app = common::fake_garmin::app(&pool, files.path(), "http://127.0.0.1:9");
    seed_garmin_key(&pool, &a, "invented-garmin-key-a-1111").await;
    for user in [&a, &b] {
        jobs::schedule(&pool, &user.scope(), "garmin_sync", 4_000_000_000_000).await.unwrap();
    }
    // A's key doesn't let B ask for a sync, and A's request makes only A's sync due.
    let (status, _) = call(&app, "POST", "/api/v1/garmin/sync", token(&b), None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{kind}");
    let (status, _) = call(&app, "POST", "/api/v1/garmin/sync", token(&a), None).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{kind}");
    let due = jobs::due(&pool, "garmin_sync", pulse_api::db::now_ms(), 10).await.unwrap();
    let users: Vec<&str> = due.iter().map(|d| d.user.user_id()).collect();
    assert_eq!(users, [a.user_id.as_str()], "{kind}");
}

/// Imports a CSV of invented workouts for `user`: one row per day of `days`, `exercise` as its exercise.
async fn import_csv(app: &Router, user: &TestUser, days: &[&str], exercise: &str) -> (StatusCode, Value) {
    use base64::Engine;
    let mut csv = String::from("date,exercise,sets,reps,weight (kg)\n");
    for day in days {
        csv.push_str(&format!("{day},{exercise},3,5,100\n"));
    }
    let file = base64::engine::general_purpose::STANDARD.encode(csv);
    let body = json!({ "time_zone": "Europe/Paris", "file_base64": file });
    call(app, "POST", "/api/v1/imports/macrofactor", token(user), Some(body)).await
}

async fn the_last_import_is_each_users_own(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let (status, imported) = import_csv(&app, &b, &["2026-03-02"], "Back Squat").await;
    assert_eq!(status, StatusCode::OK, "{kind}: {imported}");
    // The admin is no exception: A has no import.
    let (status, last) = call(&app, "GET", "/api/v1/imports/macrofactor", token(&a), None).await;
    assert_eq!((status, last.get("last_import")), (StatusCode::OK, None), "{kind}: {last}");
    let (_, last) = call(&app, "GET", "/api/v1/imports/macrofactor", token(&b), None).await;
    assert_eq!(last["last_import"]["first"], json!("2026-03-02"), "{kind}: {last}");
}

async fn an_import_replaces_only_the_users_own_days(app: Router, users: TwoUsers, pool: AnyPool, kind: &'static str) {
    let TwoUsers { a, b } = users;
    assert_eq!(import_csv(&app, &a, &["2026-03-02", "2026-03-03"], "Back Squat").await.0, StatusCode::OK, "{kind}");
    // B's import of the same days replaces nothing of A's.
    assert_eq!(import_csv(&app, &b, &["2026-03-02"], "Bench Press").await.0, StatusCode::OK, "{kind}");
    let mut conn = pool.acquire().await.unwrap();
    let stored_a = pulse_api::macrofactor::stored(&mut conn, &a.scope()).await.unwrap();
    let stored_b = pulse_api::macrofactor::stored(&mut conn, &b.scope()).await.unwrap();
    let ids = |s: &pulse_api::macrofactor::Stored| s.workouts.iter().map(|w| w.workout_id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&stored_a), ["2026-03-02#1", "2026-03-03#1"], "{kind}");
    assert_eq!(ids(&stored_b), ["2026-03-02#1"], "{kind}");
    assert!(stored_a.sets.iter().all(|s| s.exercise == "Back Squat"), "{kind}");
    assert!(stored_b.sets.iter().all(|s| s.exercise == "Bench Press"), "{kind}");
    assert_eq!(stored_a.leg_days.len(), 2, "{kind}: the bench day has no leg sets, A's squat days keep theirs");
    assert!(stored_b.leg_days.is_empty(), "{kind}");
}

/// Sets `user`'s FTP to `ftp` from 2026-03-01.
async fn put_ftp(app: &Router, user: &TestUser, ftp: i64) {
    let body = json!({
        "effective_from": "2026-03-01", "method": "coggan",
        "thresholds": { "ftp_w": { "value": ftp, "source": "manual" } },
    });
    let (status, saved) = call(app, "PUT", "/api/v1/zones/power", token(user), Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
}

/// `user`'s zones now.
async fn zones_of(app: &Router, user: &TestUser) -> Value {
    let (status, zones) = call(app, "GET", "/api/v1/zones", token(user), None).await;
    assert_eq!(status, StatusCode::OK, "{zones}");
    zones
}

/// The FTP in `user`'s latest power zones.
async fn ftp_of(app: &Router, user: &TestUser) -> Option<i64> {
    let zones = zones_of(app, user).await;
    let power = zones["kinds"].as_array().unwrap().iter().find(|k| k["kind"] == "power").unwrap().clone();
    power["thresholds"]["ftp_w"]["value"].as_i64()
}

/// Suggests an FTP of `value` from a workout to `user`, through the repository; returns its id.
async fn suggest_ftp(pool: &AnyPool, user: &TestUser, value: i64) -> String {
    use pulse_api::zones::repo::{self as zones, NewSuggestion, Suggested};
    use pulse_api::zones::{ThresholdName, ThresholdSource, ZoneKind};
    let new = NewSuggestion {
        kind: ZoneKind::Power,
        threshold: ThresholdName::FtpW,
        value,
        source: ThresholdSource::Workout,
        detected_on: "2026-03-03".to_owned(),
        basis: Default::default(),
        derived: None,
    };
    match zones::suggest(pool, &user.scope(), &new, 1_772_600_000_000).await.unwrap() {
        Suggested::Stored(id) => id,
        other => panic!("not stored: {other:?}"),
    }
}

fn suggestion_ids(zones: &Value) -> Vec<String> {
    zones["suggestions"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap().to_owned()).collect()
}

async fn zones_show_only_the_users_own(app: Router, users: TwoUsers, pool: AnyPool, kind: &'static str) {
    let TwoUsers { a, b } = users;
    put_ftp(&app, &b, 250).await;
    let suggested = suggest_ftp(&pool, &b, 262).await;
    // The admin is no exception: none of B's zones or suggestions show for A.
    let zones = zones_of(&app, &a).await;
    assert_eq!(ftp_of(&app, &a).await, None, "{kind}");
    assert_eq!(suggestion_ids(&zones), Vec::<String>::new(), "{kind}");
    assert_eq!(ftp_of(&app, &b).await, Some(250), "{kind}");
    assert_eq!(suggestion_ids(&zones_of(&app, &b).await), [suggested], "{kind}");
}

async fn zones_saved_are_each_users_own(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    // The same kind and date from two users are two versions.
    put_ftp(&app, &a, 300).await;
    put_ftp(&app, &b, 200).await;
    assert_eq!(ftp_of(&app, &a).await, Some(300), "{kind}: B's save left A's zones alone");
    assert_eq!(ftp_of(&app, &b).await, Some(200), "{kind}");
}

async fn a_user_cannot_accept_another_users_suggestion(
    app: Router,
    users: TwoUsers,
    pool: AnyPool,
    kind: &'static str,
) {
    let TwoUsers { a, b } = users;
    let of_b = suggest_ftp(&pool, &b, 262).await;
    let of_a = suggest_ftp(&pool, &a, 280).await;
    let body = json!({ "effective_from": "2026-03-04" });
    for (actor, other) in [(&a, &of_b), (&b, &of_a)] {
        let uri = format!("/api/v1/zone-suggestions/{other}/accept");
        let (status, err) = call(&app, "POST", &uri, token(actor), Some(body.clone())).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")), "{kind}");
    }
    assert_eq!(ftp_of(&app, &a).await, None, "{kind}");
    assert_eq!(ftp_of(&app, &b).await, None, "{kind}");
    // Each still pending for its own user, who can accept it.
    let (status, _) =
        call(&app, "POST", &format!("/api/v1/zone-suggestions/{of_b}/accept"), token(&b), Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{kind}");
    assert_eq!(ftp_of(&app, &b).await, Some(262), "{kind}");
    assert_eq!(suggestion_ids(&zones_of(&app, &a).await), [of_a], "{kind}");
}

async fn a_user_cannot_dismiss_another_users_suggestion(
    app: Router,
    users: TwoUsers,
    pool: AnyPool,
    kind: &'static str,
) {
    let TwoUsers { a, b } = users;
    let of_b = suggest_ftp(&pool, &b, 262).await;
    let of_a = suggest_ftp(&pool, &a, 280).await;
    for (actor, other) in [(&a, &of_b), (&b, &of_a)] {
        let uri = format!("/api/v1/zone-suggestions/{other}/dismiss");
        let (status, err) = call(&app, "POST", &uri, token(actor), None).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")), "{kind}");
    }
    assert_eq!(suggestion_ids(&zones_of(&app, &a).await), [of_a], "{kind}");
    assert_eq!(suggestion_ids(&zones_of(&app, &b).await), [of_b], "{kind}");
}

async fn zone_preferences_are_each_users_own(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let off = json!({ "update_from_garmin": false });
    let (status, _) = call(&app, "PUT", "/api/v1/zone-preferences", token(&b), Some(off)).await;
    assert_eq!(status, StatusCode::OK, "{kind}");
    assert_eq!(zones_of(&app, &a).await["update_from_garmin"], json!(true), "{kind}: B's choice left A's alone");
    assert_eq!(zones_of(&app, &b).await["update_from_garmin"], json!(false), "{kind}");
}

/// Uploads a strength session for `user` from the phone, titled `title`, on 2026-03-02.
async fn upload_strength_session(app: &Router, user: &TestUser, record_id: &str, title: &str) {
    let batch = json!({
        "source": "health_connect",
        "samples": [{
            "record_id": record_id, "kind": "workout", "start": "2026-03-02T17:00:00Z", "end": "2026-03-02T17:50:00Z",
            "utc_offset_min": 60, "workout": { "activity_type": "strength_training", "title": title },
        }],
    });
    let (status, result) = call(app, "POST", "/api/v1/health/samples", token(user), Some(batch)).await;
    assert_eq!(status, StatusCode::OK, "{result}");
}

async fn strength_sessions(app: &Router, user: &TestUser) -> Value {
    let uri = "/api/v1/strength-sessions?from=2026-03-01&to=2026-03-31&time_zone=Europe/Paris";
    let (status, list) = call(app, "GET", uri, token(user), None).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    list
}

async fn strength_sessions_list_only_the_users_own(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    // Both users have a routine of the same name and a session titled with it: each session links to its own user's.
    let a_routine = create_routine(&app, &a, "Invented Push", "Bench Press").await;
    let b_routine = create_routine(&app, &b, "Invented Push", "Bench Press").await;
    upload_strength_session(&app, &a, "invented-a", "Invented Push").await;
    upload_strength_session(&app, &b, "invented-b", "Invented Push").await;
    for (user, record, routine) in [(&a, "invented-a", &a_routine), (&b, "invented-b", &b_routine)] {
        let list = strength_sessions(&app, user).await;
        let sessions = list["sessions"].as_array().unwrap();
        assert_eq!(sessions.len(), 1, "{kind}: {list}");
        assert_eq!(sessions[0]["id"], json!(format!("health_connect:{record}")), "{kind}");
        assert_eq!(&sessions[0]["routine"]["id"], &json!(routine), "{kind}");
    }
}

async fn a_user_cannot_pick_for_another_users_session(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let a_routine = create_routine(&app, &a, "Invented Upper", "Bench Press").await;
    let b_routine = create_routine(&app, &b, "Invented Lower", "Bench Press").await;
    upload_strength_session(&app, &b, "invented-b", "Untitled").await;
    let path = "/api/v1/strength-sessions/health_connect:invented-b/routine";

    // A can't pick for B's session, with A's routine or B's: B's session is not found for A, the admin included.
    for routine in [&a_routine, &b_routine] {
        let (status, err) = call(&app, "PUT", path, token(&a), Some(json!({ "routine_id": routine }))).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{kind}: {err}");
    }
    // B can't pick A's routine for their own session.
    let (status, err) = call(&app, "PUT", path, token(&b), Some(json!({ "routine_id": a_routine }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}: {err}");
    let list = strength_sessions(&app, &b).await;
    assert!(list["sessions"][0].get("routine").is_none(), "{kind}: {list}");

    // The same Idempotency-Key from A on another request doesn't block B's pick.
    let headers = [("Idempotency-Key", "shared-key")];
    let (status, _) = call_with(
        &app,
        "PUT",
        "/api/v1/check-ins/2026-03-02",
        token(&a),
        &headers,
        Some(json!({ "utc_offset_min": 60 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{kind}");
    let (status, picked) =
        call_with(&app, "PUT", path, token(&b), &headers, Some(json!({ "routine_id": b_routine }))).await;
    assert_eq!(status, StatusCode::OK, "{kind}: {picked}");
    assert_eq!(picked["routine"]["id"], json!(b_routine), "{kind}");
    assert!(strength_sessions(&app, &a).await["sessions"].as_array().unwrap().is_empty(), "{kind}");
}

/// 2031-05-05T13:00:00Z, the invented workouts' start.
const WORKOUT_START_S: i64 = 1_935_752_400;

async fn workout_lists_show_only_the_users_own(app: Router, users: TwoUsers, pool: AnyPool, kind: &'static str) {
    let TwoUsers { a, b } = users;
    Run::new(101, WORKOUT_START_S).save(&pool, &a.scope()).await;
    Run::new(202, WORKOUT_START_S).save(&pool, &b.scope()).await;
    for (user, id) in [(&a, "garmin:101"), (&b, "garmin:202")] {
        let (status, list) =
            call(&app, "GET", "/api/v1/workouts?from=2031-05-01&to=2031-05-31", token(user), None).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {list}");
        let ids: Vec<&Value> = list["workouts"].as_array().unwrap().iter().map(|w| &w["id"]).collect();
        assert_eq!(ids, [&json!(id)], "{kind}: {list}");
    }
}

async fn a_workout_is_read_only_by_its_user(app: Router, users: TwoUsers, pool: AnyPool, kind: &'static str) {
    let TwoUsers { a, b } = users;
    // The same Garmin id for both, at different heart rates: each reads their own. B also has a run A doesn't.
    Run { heart_rate: 150, ..Run::new(101, WORKOUT_START_S) }.save(&pool, &a.scope()).await;
    Run { heart_rate: 170, ..Run::new(101, WORKOUT_START_S) }.save(&pool, &b.scope()).await;
    Run::new(202, WORKOUT_START_S + 7200).save(&pool, &b.scope()).await;
    for (user, hr) in [(&a, 150.0), (&b, 170.0)] {
        let (status, detail) = call(&app, "GET", "/api/v1/workouts/garmin:101", token(user), None).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {detail}");
        assert_eq!(detail["metrics"]["avg_hr_bpm"], json!(hr), "{kind}: {detail}");
    }
    // B's other run is not found for A, the admin included.
    let (status, err) = call(&app, "GET", "/api/v1/workouts/garmin:202", token(&a), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{kind}: {err}");
}

async fn a_workouts_streams_are_read_only_by_its_user(app: Router, users: TwoUsers, pool: AnyPool, kind: &'static str) {
    let TwoUsers { a, b } = users;
    // The same Garmin id for both, at different heart rates, A's with a route: each reads their own. B also has a run
    // A doesn't.
    Run { heart_rate: 150, gps: true, ..Run::new(101, WORKOUT_START_S) }.save(&pool, &a.scope()).await;
    Run { heart_rate: 170, ..Run::new(101, WORKOUT_START_S) }.save(&pool, &b.scope()).await;
    Run { gps: true, ..Run::new(202, WORKOUT_START_S + 7200) }.save(&pool, &b.scope()).await;
    for (user, hr, route) in [(&a, 150.0, true), (&b, 170.0, false)] {
        let (status, body) = call(&app, "GET", "/api/v1/workouts/garmin:101/streams", token(user), None).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {body}");
        assert_eq!(body["streams"]["heart_rate_bpm"]["values"][0], json!(hr), "{kind}: {body}");
        assert_eq!(body.get("route").is_some(), route, "{kind}: only A's run has a route");
    }
    // B's other run, and its route, are not found for A, the admin included.
    let (status, err) = call(&app, "GET", "/api/v1/workouts/garmin:202/streams", token(&a), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{kind}: {err}");
    assert!(err.get("route").is_none() && err.get("streams").is_none(), "{kind}");
}

/// Raises an invented `garmin` notification for `user`, named `event`, and returns its id.
async fn raise_notification(pool: &AnyPool, user: &TestUser, event: &str) -> String {
    use pulse_api::notifications::{self, Kind, Raise};
    let raise =
        Raise { kind: Kind::Garmin, event_key: event, title: "Invented title", body: "Invented body", target: None };
    notifications::raise(pool, &user.scope(), &raise, pulse_api::db::now_ms()).await.unwrap().unwrap()
}

/// Notification settings with the quiet hours off, so pending answers whatever the time.
fn notification_settings(garmin: bool) -> Value {
    json!({
        "which_routine": true, "morning_recovery": true, "check_in_reminder": true, "check_in_time": "07:30",
        "garmin": garmin, "quiet_hours": false, "quiet_from": "22:00", "quiet_to": "06:30",
    })
}

async fn put_notification_settings(app: &Router, user: &TestUser, garmin: bool) {
    let body = Some(notification_settings(garmin));
    let (status, saved) = call(app, "PUT", "/api/v1/notification-settings", token(user), body).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
}

async fn notification_ids(app: &Router, user: &TestUser, uri: &str) -> Vec<String> {
    let (status, list) = call(app, "GET", uri, token(user), None).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    list["notifications"].as_array().unwrap().iter().map(|n| n["id"].as_str().unwrap().to_owned()).collect()
}

async fn the_inbox_lists_only_the_users_own(app: Router, users: TwoUsers, pool: AnyPool, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let of_a = raise_notification(&pool, &a, "same-event").await;
    let of_b = raise_notification(&pool, &b, "same-event").await;
    assert_eq!(notification_ids(&app, &a, "/api/v1/notifications").await, std::slice::from_ref(&of_a), "{kind}");
    assert_eq!(notification_ids(&app, &b, "/api/v1/notifications").await, std::slice::from_ref(&of_b), "{kind}");
    // Another user's id as the cursor is refused, as an unknown one is.
    let (status, _) = call(&app, "GET", &format!("/api/v1/notifications?before={of_b}"), token(&a), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}");
}

async fn pending_notifications_are_only_the_users_own(app: Router, users: TwoUsers, pool: AnyPool, kind: &'static str) {
    let TwoUsers { a, b } = users;
    put_notification_settings(&app, &a, true).await;
    // B turned Garmin notifications off: A's settings still let A's through, and B's hold B's back.
    put_notification_settings(&app, &b, false).await;
    let of_a = raise_notification(&pool, &a, "event").await;
    let pending = "/api/v1/notifications/pending";
    assert_eq!(notification_ids(&app, &a, pending).await, [of_a], "{kind}");
    assert_eq!(notification_ids(&app, &b, pending).await, Vec::<String>::new(), "{kind}");
}

async fn a_user_cannot_mark_another_users_notification_delivered(
    app: Router,
    users: TwoUsers,
    pool: AnyPool,
    kind: &'static str,
) {
    let TwoUsers { a, b } = users;
    put_notification_settings(&app, &b, true).await;
    let of_b = raise_notification(&pool, &b, "event").await;
    let body = json!({ "ids": [of_b] });
    let (status, _) = call(&app, "POST", "/api/v1/notifications/delivered", token(&a), Some(body)).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{kind}: skipped, as an unknown id is");
    assert_eq!(notification_ids(&app, &b, "/api/v1/notifications/pending").await, [of_b], "{kind}");
}

async fn a_user_cannot_open_another_users_notification(
    app: Router,
    users: TwoUsers,
    pool: AnyPool,
    kind: &'static str,
) {
    let TwoUsers { a, b } = users;
    let of_a = raise_notification(&pool, &a, "event").await;
    let of_b = raise_notification(&pool, &b, "event").await;
    for (actor, other) in [(&a, &of_b), (&b, &of_a)] {
        let uri = format!("/api/v1/notifications/{other}/opened");
        let (status, err) = call(&app, "POST", &uri, token(actor), None).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")), "{kind}");
    }
    let (_, inbox) = call(&app, "GET", "/api/v1/notifications", token(&b), None).await;
    assert_eq!(inbox["notifications"][0].get("opened_at"), None, "{kind}: still unopened");
}

async fn notification_settings_read_are_each_users_own(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    put_notification_settings(&app, &b, false).await;
    for (user, garmin) in [(&a, true), (&b, false)] {
        let (status, settings) = call(&app, "GET", "/api/v1/notification-settings", token(user), None).await;
        assert_eq!((status, &settings["garmin"]), (StatusCode::OK, &json!(garmin)), "{kind}");
    }
}

async fn notification_settings_saved_are_each_users_own(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    put_notification_settings(&app, &a, false).await;
    put_notification_settings(&app, &b, true).await;
    let (_, settings) = call(&app, "GET", "/api/v1/notification-settings", token(&a), None).await;
    assert_eq!(settings["garmin"], json!(false), "{kind}: B's save left A's alone");
}

async fn put_units(app: &Router, user: &TestUser, distance: &str) {
    let units = json!({
        "distance": distance, "weight": "kg", "temperature": "c", "pool": "m", "week_start": "monday", "clock": "24h",
    });
    let (status, saved) = call(app, "PUT", "/api/v1/settings/units", token(user), Some(units)).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
}

async fn settings_read_are_each_users_own(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    put_units(&app, &b, "mi").await;
    for (user, distance) in [(&a, "km"), (&b, "mi")] {
        let (status, settings) = call(&app, "GET", "/api/v1/settings", token(user), None).await;
        assert_eq!((status, &settings["units"]["distance"]), (StatusCode::OK, &json!(distance)), "{kind}");
    }
}

async fn units_saved_are_each_users_own(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    put_units(&app, &a, "mi").await;
    put_units(&app, &b, "km").await;
    let (_, settings) = call(&app, "GET", "/api/v1/settings", token(&a), None).await;
    assert_eq!(settings["units"]["distance"], json!("mi"), "{kind}: B's save left A's alone");
}

async fn put_sex(app: &Router, user: &TestUser, sex: &str) {
    let body = json!({ "sex": sex });
    let (status, saved) = call(app, "PUT", "/api/v1/settings/calculations", token(user), Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
}

async fn the_sex_for_calculations_saved_is_each_users_own(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    put_sex(&app, &a, "female").await;
    put_sex(&app, &b, "male").await;
    for (user, sex) in [(&a, "female"), (&b, "male")] {
        let (_, settings) = call(&app, "GET", "/api/v1/settings", token(user), None).await;
        assert_eq!(settings["calculations"]["sex"], json!(sex), "{kind}: each user's own");
    }
}

/// Uploads `user`'s invented day on 2026-03-02: a night, a run and a strength session titled with their routine.
async fn upload_day(app: &Router, user: &TestUser, title: &str) {
    let batch = json!({
        "source": "health_connect",
        "samples": [
            { "record_id": "invented-night", "kind": "sleep", "start": "2026-03-01T22:00:00Z",
              "end": "2026-03-02T06:00:00Z", "utc_offset_min": 60 },
            { "record_id": "invented-run", "kind": "workout", "start": "2026-03-02T08:00:00Z",
              "end": "2026-03-02T09:00:00Z", "utc_offset_min": 60,
              "workout": { "activity_type": "running", "title": title } },
            { "record_id": "invented-lift", "kind": "workout", "start": "2026-03-02T17:00:00Z",
              "end": "2026-03-02T17:50:00Z", "utc_offset_min": 60,
              "workout": { "activity_type": "strength_training", "title": "Invented Push" } },
        ],
    });
    let (status, result) = call(app, "POST", "/api/v1/health/samples", token(user), Some(batch)).await;
    assert_eq!(status, StatusCode::OK, "{result}");
}

async fn day_part(app: &Router, user: &TestUser, part: &str) -> Value {
    // A part with its own query ends with `&`, and the time zone joins it.
    let joiner = if part.ends_with('&') { "" } else { "?" };
    let uri = format!("/api/v1/days/2026-03-02{part}{joiner}time_zone=Europe/Paris");
    let (status, body) = call(app, "GET", &uri, token(user), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

async fn today_shows_only_the_users_own_day(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    upload_day(&app, &a, "A's run").await;
    let mine = day_part(&app, &a, "").await;
    let names: Vec<&str> =
        mine["timeline"].as_array().unwrap().iter().filter_map(|i| i["activity"]["name"].as_str()).collect();
    assert_eq!(names, ["A's run", "Invented Push"], "{kind}: {mine}");
    // B, with nothing uploaded, sees an empty day; A, the admin, is no exception the other way round.
    let theirs = day_part(&app, &b, "").await;
    assert_eq!(theirs["timeline"], json!([]), "{kind}: {theirs}");
    assert_eq!(theirs["sleep"]["status"], json!("no_sleep"), "{kind}");
    upload_day(&app, &b, "B's run").await;
    let names = |day: &Value| -> Vec<String> {
        day["timeline"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|i| i["activity"]["name"].as_str().map(str::to_owned))
            .collect()
    };
    assert_eq!(names(&day_part(&app, &a, "").await), ["A's run", "Invented Push"], "{kind}");
    assert_eq!(names(&day_part(&app, &b, "").await), ["B's run", "Invented Push"], "{kind}");
}

async fn recovery_reads_only_the_users_own_nights(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    upload_day(&app, &a, "A's run").await;
    let mine = day_part(&app, &a, "/recovery").await;
    assert!(
        !mine["missing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["input"] == json!("sleep") && m["reason"] == json!("no_data")),
        "{kind}: {mine}"
    );
    let theirs = day_part(&app, &b, "/recovery").await;
    assert!(
        theirs["missing"].as_array().unwrap().contains(&json!({ "input": "sleep", "reason": "no_data" })),
        "{kind}: {theirs}"
    );
}

async fn strain_counts_only_the_users_own_activities(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    upload_day(&app, &b, "B's run").await;
    let theirs = day_part(&app, &b, "/strain").await;
    assert_eq!(theirs["activities"].as_array().unwrap().len(), 2, "{kind}: {theirs}");
    let mine = day_part(&app, &a, "/strain").await;
    assert_eq!(mine["activities"], json!([]), "{kind}: the admin sees none of B's: {mine}");
    assert_eq!(mine["strain"], json!(0.0), "{kind}");
}

async fn sleep_reads_only_the_users_own_nights(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    upload_day(&app, &b, "B's run").await;
    assert_eq!(day_part(&app, &b, "/sleep").await["night"]["asleep_s"], json!(28_800.0), "{kind}");
    let mine = day_part(&app, &a, "/sleep").await;
    assert_eq!(mine["status"], json!("no_sleep"), "{kind}: {mine}");
    assert!(mine.get("night").is_none(), "{kind}");
}

async fn recovery_ranges_read_only_the_users_own_nights(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    upload_day(&app, &a, "A's run").await;
    for range in ["week", "month", "six_months"] {
        let part = format!("/recovery/range?range={range}&");
        let mine = day_part(&app, &a, &part).await;
        let sleep = |r: &Value| r["components"].as_array().unwrap().iter().any(|c| c["input"] == json!("sleep"));
        // A single night is too few to score, but it is A's night either way: B's range has none of it.
        let theirs = day_part(&app, &b, &part).await;
        assert!(!sleep(&theirs), "{kind}: {theirs}");
        assert_eq!(theirs["scored"], json!(0), "{kind}");
        assert_eq!(mine["range"], json!(range), "{kind}");
    }
}

async fn strain_ranges_count_only_the_users_own_activities(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    upload_day(&app, &b, "B's run").await;
    for range in ["week", "month", "six_months"] {
        let part = format!("/strain/range?range={range}&");
        let theirs = day_part(&app, &b, &part).await;
        let count: i64 = theirs["activities"].as_array().unwrap().iter().map(|t| t["count"].as_i64().unwrap()).sum();
        assert_eq!(count, 2, "{kind}: {theirs}");
        let mine = day_part(&app, &a, &part).await;
        assert_eq!(mine["activities"], json!([]), "{kind}: the admin sees none of B's: {mine}");
        assert_eq!(mine["tss"], json!(0.0), "{kind}");
    }
}

async fn sleep_ranges_read_only_the_users_own_nights(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    upload_day(&app, &b, "B's run").await;
    for range in ["week", "month", "six_months"] {
        let part = format!("/sleep/range?range={range}&");
        let theirs = day_part(&app, &b, &part).await;
        assert_eq!((&theirs["nights"], &theirs["asleep_s"]), (&json!(1), &json!(28_800.0)), "{kind}: {theirs}");
        let mine = day_part(&app, &a, &part).await;
        assert_eq!(mine["nights"], json!(0), "{kind}: {mine}");
        assert!(mine.get("asleep_s").is_none(), "{kind}");
    }
}

async fn train_loads_only_the_users_own_sessions(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let a_routine = create_routine(&app, &a, "Invented Push", "Bench Press").await;
    create_routine(&app, &b, "Invented Push", "Bench Press").await;
    upload_day(&app, &a, "A's run").await;
    let mine = day_part(&app, &a, "/train").await;
    let chest =
        |t: &Value| t["muscles"].as_array().unwrap().iter().find(|m| m["muscle"] == json!("chest")).cloned().unwrap();
    assert_eq!(chest(&mine)["last_trained"], json!("2026-03-02"), "{kind}: {mine}");
    assert_eq!(mine["routines"][0]["routine_id"], json!(a_routine), "{kind}");
    let theirs = day_part(&app, &b, "/train").await;
    assert_eq!(chest(&theirs)["readiness"], json!(100.0), "{kind}: A's session leaves B's muscles: {theirs}");
    assert_ne!(theirs["routines"][0]["routine_id"], json!(a_routine), "{kind}");
    assert_eq!(theirs["routines"].as_array().unwrap().len(), 1, "{kind}");
    // A's session previews for A, and is no session of B's.
    let session = "/train?session_id=health_connect:invented-lift&";
    let mine = day_part(&app, &a, session).await;
    assert_eq!(mine["routines"][0]["routine_id"], json!(a_routine), "{kind}");
    let uri = "/api/v1/days/2026-03-02/train?session_id=health_connect:invented-lift&time_zone=Europe/Paris";
    let (status, body) = call(&app, "GET", uri, token(&b), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{kind}: {body}");
}

/// Starts an invented running habit plan for `user`, merged into their running plan when `merge` is set.
async fn start_run_plan(app: &Router, user: &TestUser, name: &str, merge: bool) -> (StatusCode, Value) {
    let plan = json!({
        "name": name, "sport": "run", "goal_type": "habit", "start_date": "2030-01-07",
        "goal": { "sessions_per_week": 3 }, "merge": merge,
    });
    call(app, "POST", "/api/v1/plans?time_zone=Europe/Paris", token(user), Some(plan)).await
}

async fn plan_names(app: &Router, user: &TestUser) -> Vec<String> {
    let (status, list) = call(app, "GET", "/api/v1/plans", token(user), None).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    list["plans"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_owned()).collect()
}

async fn plan_lists_show_only_the_users_own(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    start_run_plan(&app, &a, "Invented A runs", false).await;
    start_run_plan(&app, &b, "Invented B runs", false).await;
    assert_eq!(plan_names(&app, &a).await, ["Invented A runs"], "{kind}");
    assert_eq!(plan_names(&app, &b).await, ["Invented B runs"], "{kind}");
}

async fn plans_of_one_sport_are_counted_per_user(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let (status, first) = start_run_plan(&app, &a, "Invented A runs", false).await;
    assert_eq!(status, StatusCode::CREATED, "{kind}: {first}");
    // B's running plan doesn't clash with A's, and is B's primary.
    let (status, other) = start_run_plan(&app, &b, "Invented B runs", false).await;
    assert_eq!((status, &other["priority"]), (StatusCode::CREATED, &json!("primary")), "{kind}: {other}");
    // B's merge goes into B's plan, never A's.
    let (status, merged) = start_run_plan(&app, &b, "Invented B base", true).await;
    assert_eq!((status, &merged["id"]), (StatusCode::OK, &other["id"]), "{kind}: {merged}");
    let (_, a_plan) =
        call(&app, "GET", &format!("/api/v1/plans/{}", first["id"].as_str().unwrap()), token(&a), None).await;
    assert_eq!(a_plan["targets"], json!([]), "{kind}");
}

async fn a_preview_reads_only_the_users_own_plans(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let (_, a_plan) = start_run_plan(&app, &a, "Invented A runs", false).await;
    let preview = |merge: bool| {
        json!({
            "name": "Invented runs", "sport": "run", "goal_type": "habit", "start_date": "2030-01-07",
            "goal": { "sessions_per_week": 3 }, "merge": merge,
        })
    };
    let uri = "/api/v1/plans/preview?time_zone=Europe/Paris";
    // A's running plan doesn't clash with B's preview, nor take its merge; B's preview is B's primary.
    let (status, body) = call(&app, "POST", uri, token(&b), Some(preview(false))).await;
    assert_eq!((status, &body["priority"]), (StatusCode::OK, &json!("primary")), "{kind}: {body}");
    let (status, body) = call(&app, "POST", uri, token(&b), Some(preview(true))).await;
    assert_eq!((status, body.get("merged_into")), (StatusCode::OK, None), "{kind}: {body}");
    // A's own merges into A's plan.
    let (status, body) = call(&app, "POST", uri, token(&a), Some(preview(true))).await;
    assert_eq!((status, &body["merged_into"]), (StatusCode::OK, &a_plan["id"]), "{kind}: {body}");
    // Nothing stored for B.
    assert!(plan_names(&app, &b).await.is_empty(), "{kind}");
}

async fn a_plan_is_read_only_by_its_user(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let (_, plan) = start_run_plan(&app, &a, "Invented A runs", false).await;
    let uri = format!("/api/v1/plans/{}", plan["id"].as_str().unwrap());
    let (status, _) = call(&app, "GET", &uri, token(&a), None).await;
    assert_eq!(status, StatusCode::OK, "{kind}");
    let (status, err) = call(&app, "GET", &uri, token(&b), None).await;
    assert_eq!((status, err["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")), "{kind}");
}

async fn a_user_cannot_change_another_users_plan(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let (_, plan) = start_run_plan(&app, &a, "Invented A runs", false).await;
    let uri = format!("/api/v1/plans/{}", plan["id"].as_str().unwrap());
    let end = Some(json!({ "status": "ended", "name": "Taken" }));
    let (status, _) = call(&app, "PATCH", &uri, token(&b), end).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{kind}");
    let (_, kept) = call(&app, "GET", &uri, token(&a), None).await;
    assert_eq!((&kept["status"], &kept["name"]), (&json!("active"), &json!("Invented A runs")), "{kind}");
}

/// Saves an invented solved week for `user`: one easy run of `plan_id`, solved with that plan.
async fn seed_solved_week(pool: &AnyPool, user: &TestUser, week_start: &str, plan_id: &str, session: &str) {
    let week = pulse_api::solved_weeks::SolvedWeek {
        week_start: week_start.into(),
        plans: vec![json!({ "plan_id": plan_id, "week": { "index": 0, "start": week_start, "phase": "Base" } })],
        edits: None,
        pins: vec![],
        solution: serde_json::from_value(json!({
            "week_start": week_start, "fixed": [], "decisions": [], "not_kept": {}, "cost": 0, "optimal": true,
            "trade_offs": [], "dropped": [],
            "placements": [{
                "session": { "id": session, "sport": "run", "name": "Invented easy run", "minutes": 40 },
                "day": 1, "window": "Morning", "start": "07:00", "minutes": 40, "indoor": false, "shortened": false,
                "plan_id": plan_id,
            }],
        }))
        .unwrap(),
        solved_today: week_start.into(),
        solved_now: "06:00".into(),
        solved_at: 1_000,
    };
    pulse_api::solved_weeks::save(pool, &user.scope(), &week).await.unwrap();
}

async fn a_solved_week_is_read_only_by_its_user(app: Router, users: TwoUsers, pool: AnyPool, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let (_, a_plan) = start_run_plan(&app, &a, "Invented A runs", false).await;
    let (_, b_plan) = start_run_plan(&app, &b, "Invented B runs", false).await;
    let a_plan = a_plan["id"].as_str().unwrap();
    let b_plan = b_plan["id"].as_str().unwrap();
    seed_solved_week(&pool, &a, "2031-03-03", a_plan, "a-run").await;
    seed_solved_week(&pool, &a, "2031-03-10", a_plan, "a-run").await;
    // B's week names A's plan: B still doesn't learn its name.
    seed_solved_week(&pool, &b, "2031-03-03", a_plan, "b-run").await;
    let week = |user: &TestUser, monday: &str| {
        let (app, token) = (app.clone(), token(user).map(str::to_owned));
        let uri = format!("/api/v1/plan-weeks/{monday}");
        async move { call(&app, "GET", &uri, token.as_deref(), None).await }
    };

    let (status, mine) = week(&a, "2031-03-03").await;
    assert_eq!(status, StatusCode::OK, "{kind}: {mine}");
    assert_eq!(mine["sessions"][0]["id"], json!("a-run"), "{kind}: {mine}");
    assert_eq!(mine["plans"][0]["name"], json!("Invented A runs"), "{kind}: {mine}");
    let (status, theirs) = week(&b, "2031-03-03").await;
    assert_eq!(status, StatusCode::OK, "{kind}: {theirs}");
    assert_eq!(theirs["sessions"][0]["id"], json!("b-run"), "{kind}: {theirs}");
    assert_eq!(theirs["plans"][0].get("name"), None, "{kind}: A's plan isn't B's: {theirs}");
    assert_ne!(theirs["plans"][0]["plan_id"], json!(b_plan), "{kind}");
    // A week only A solved is not found for B; the admin is no exception the other way.
    let (status, err) = week(&b, "2031-03-10").await;
    assert_eq!((status, err["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")), "{kind}");
    pulse_api::solved_weeks::delete(&pool, &b.scope(), "2031-03-03").await.unwrap();
    let (status, _) = week(&a, "2031-03-03").await;
    assert_eq!(status, StatusCode::OK, "{kind}: deleting B's week left A's");
    let (status, _) = week(&b, "2031-03-03").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{kind}");
}

/// A and B each have a solved week starting 2031-03-03 with their own session; B also has a week only B solved.
async fn seed_two_weeks(pool: &AnyPool, a: &TestUser, b: &TestUser) {
    seed_solved_week(pool, a, "2031-03-03", "a-plan", "a-run").await;
    seed_solved_week(pool, b, "2031-03-03", "b-plan", "b-run").await;
    seed_solved_week(pool, b, "2031-03-10", "b-plan", "b-run").await;
}

async fn a_sessions_moves_are_read_only_by_its_user(app: Router, users: TwoUsers, pool: AnyPool, kind: &'static str) {
    let TwoUsers { a, b } = users;
    seed_two_weeks(&pool, &a, &b).await;
    // A's own session gets as far as the planner (which this harness never reaches); B's names nothing of A's.
    let (status, err) = call(&app, "GET", "/api/v1/plan-weeks/2031-03-03/sessions/a-run/moves", token(&a), None).await;
    assert_eq!(err["code"], json!("planner_unavailable"), "{kind}: {status} {err}");
    for uri in
        ["/api/v1/plan-weeks/2031-03-03/sessions/b-run/moves", "/api/v1/plan-weeks/2031-03-10/sessions/b-run/moves"]
    {
        let (status, err) = call(&app, "GET", uri, token(&a), None).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")), "{kind} {uri}");
    }
}

/// Neither A's move or skip of B's session (B's week, or B's session id in A's own week) changes anything of B's.
async fn a_user_cannot_change_another_users_session(
    app: Router,
    users: TwoUsers,
    pool: AnyPool,
    kind: &'static str,
    action: &str,
) {
    let TwoUsers { a, b } = users;
    seed_two_weeks(&pool, &a, &b).await;
    let body = (action == "move").then(|| json!({ "weekday": 4 }));
    for uri in [
        format!("/api/v1/plan-weeks/2031-03-03/sessions/b-run/{action}"),
        format!("/api/v1/plan-weeks/2031-03-10/sessions/b-run/{action}"),
    ] {
        let (status, err) = call(&app, "POST", &uri, token(&a), body.clone()).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")), "{kind} {uri}");
    }
    for week in ["2031-03-03", "2031-03-10"] {
        let theirs = pulse_api::solved_weeks::get(&pool, &b.scope(), week).await.unwrap().unwrap();
        assert_eq!((theirs.edits, theirs.pins.len()), (None, 0), "{kind}");
    }
    assert!(!common::week_solve_due(&pool, &b.scope()).await, "{kind}");
    // A's own works on A's week only.
    let uri = format!("/api/v1/plan-weeks/2031-03-03/sessions/a-run/{action}");
    let (status, _) = call(&app, "POST", &uri, token(&a), body).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{kind}");
    let theirs = pulse_api::solved_weeks::get(&pool, &b.scope(), "2031-03-03").await.unwrap().unwrap();
    assert_eq!((theirs.edits, theirs.pins.len()), (None, 0), "{kind}");
    assert!(!common::week_solve_due(&pool, &b.scope()).await, "{kind}");
}

async fn a_user_cannot_move_another_users_session(app: Router, users: TwoUsers, pool: AnyPool, kind: &'static str) {
    a_user_cannot_change_another_users_session(app, users, pool, kind, "move").await;
}

async fn a_user_cannot_skip_another_users_session(app: Router, users: TwoUsers, pool: AnyPool, kind: &'static str) {
    a_user_cannot_change_another_users_session(app, users, pool, kind, "skip").await;
}

async fn a_user_cannot_send_another_users_session(_app: Router, users: TwoUsers, pool: AnyPool, kind: &'static str) {
    let TwoUsers { a, b } = users;
    let files = tempfile::tempdir().unwrap();
    // intervals.icu can't be reached: a send answers with why, and keeps a failed row.
    let app = common::fake_garmin::app(&pool, files.path(), "http://127.0.0.1:9");
    seed_solved_week(&pool, &a, "2031-03-03", "plan-a", "a-run").await;
    seed_solved_week(&pool, &a, "2031-03-10", "plan-a", "a-run").await;
    seed_solved_week(&pool, &b, "2031-03-03", "plan-b", "b-run").await;
    seed_intervals_key(&pool, &a, "invented-intervals-key-a-1111").await;
    seed_intervals_key(&pool, &b, "invented-intervals-key-b-2222").await;
    let send = |user: &TestUser, uri: &str| {
        let (app, token, uri) = (app.clone(), token(user).map(str::to_owned), uri.to_owned());
        async move { call(&app, "POST", &uri, token.as_deref(), None).await }
    };

    // B, with a key of its own, can't send A's session: neither A's week nor A's session in B's week.
    for uri in
        ["/api/v1/plan-weeks/2031-03-10/sessions/a-run/send", "/api/v1/plan-weeks/2031-03-03/sessions/a-run/send"]
    {
        let (status, _) = send(&b, uri).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{kind}: {uri}");
    }
    let (status, body) = send(&a, "/api/v1/plan-weeks/2031-03-03/sessions/a-run/send").await;
    assert_eq!(status, StatusCode::OK, "{kind}: {body}");
    assert_eq!((&body["workouts"], &body["sent"]), (&json!(1), &json!(0)), "{kind}: {body}");
    assert!(body["error"].is_string(), "{kind}: {body}");
    let a_rows = pulse_api::send_workouts::repo::sent(&pool, &a.scope()).await.unwrap();
    assert_eq!(a_rows.iter().map(|r| r.session_id.as_str()).collect::<Vec<_>>(), ["a-run"], "{kind}");
    assert!(pulse_api::send_workouts::repo::sent(&pool, &b.scope()).await.unwrap().is_empty(), "{kind}");
    // The week shows the failed send on A's session only.
    let (_, week) = call(&app, "GET", "/api/v1/plan-weeks/2031-03-03", token(&a), None).await;
    assert_eq!(week["sessions"][0]["watch"]["sent"], json!(0), "{kind}: {week}");
    let (_, week) = call(&app, "GET", "/api/v1/plan-weeks/2031-03-03", token(&b), None).await;
    assert_eq!(week["sessions"][0].get("watch"), None, "{kind}: {week}");
}

async fn a_user_cannot_download_another_users_session(app: Router, users: TwoUsers, pool: AnyPool, kind: &'static str) {
    let TwoUsers { a, b } = users;
    seed_solved_week(&pool, &a, "2031-03-03", "plan-a", "a-run").await;
    seed_solved_week(&pool, &a, "2031-03-10", "plan-a", "a-run").await;
    seed_solved_week(&pool, &b, "2031-03-03", "plan-b", "b-run").await;
    for uri in ["/api/v1/plan-weeks/2031-03-10/sessions/a-run/fit", "/api/v1/plan-weeks/2031-03-03/sessions/a-run/fit"]
    {
        let (status, _) = call(&app, "GET", uri, token(&b), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{kind}: {uri}");
    }
    let (status, _) = call(&app, "GET", "/api/v1/plan-weeks/2031-03-03/sessions/a-run/fit", token(&a), None).await;
    assert_eq!(status, StatusCode::OK, "{kind}");
    let (status, _) = call(&app, "GET", "/api/v1/plan-weeks/2031-03-03/sessions/b-run/fit", token(&b), None).await;
    assert_eq!(status, StatusCode::OK, "{kind}");
}

async fn put_planning_settings(app: &Router, user: &TestUser, rest_days: Value) {
    let body = json!({ "settings": { "rest_days": rest_days } });
    let (status, saved) = call(app, "PUT", "/api/v1/planning-settings", token(user), Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
}

async fn planning_settings_read_are_each_users_own(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    put_planning_settings(&app, &b, json!([6])).await;
    let (status, settings) = call(&app, "GET", "/api/v1/planning-settings", token(&a), None).await;
    assert_eq!((status, &settings["settings"]), (StatusCode::OK, &json!({})), "{kind}");
    let (_, settings) = call(&app, "GET", "/api/v1/planning-settings", token(&b), None).await;
    assert_eq!(settings["settings"], json!({ "rest_days": [6] }), "{kind}");
}

async fn planning_settings_saved_are_each_users_own(app: Router, users: TwoUsers, kind: &'static str) {
    let TwoUsers { a, b } = users;
    put_planning_settings(&app, &a, json!([0])).await;
    put_planning_settings(&app, &b, json!([4])).await;
    let (_, settings) = call(&app, "GET", "/api/v1/planning-settings", token(&a), None).await;
    assert_eq!(settings["settings"], json!({ "rest_days": [0] }), "{kind}: B's save left A's alone");
}

/// Saves `key` as `user`'s intervals.icu key, straight through the repository.
async fn seed_intervals_key(pool: &AnyPool, user: &TestUser, key: &str) {
    let server_key = common::fake_garmin::server_key();
    user_secrets::put(pool, Some(&server_key), &user.scope(), SecretKind::IntervalsIcu, key).await.unwrap();
}

/// A workout sent to intervals.icu for `user` on 2999-01-07 (always from today on), as event `event_id`. Invented.
async fn seed_sent_workout(pool: &AnyPool, user: &TestUser, event_id: &str) {
    use pulse_api::send_workouts::{Rows, Sent, repo::DbRows};
    let day = chrono::NaiveDate::from_ymd_opt(2999, 1, 7).unwrap();
    let row = Sent {
        key: "2999-01-07/run-1".into(),
        week_start: day,
        session_id: "run-1".into(),
        part: String::new(),
        day,
        event_id: Some(event_id.into()),
        fingerprint: Some("0".repeat(32)),
        sent_at: Some(chrono::DateTime::from_timestamp_millis(1_800_000_000_000).unwrap()),
        updated_at: None,
        error: None,
        failed_at: None,
    };
    let scope = user.scope();
    DbRows { pool, user: &scope }.save(&row).await.unwrap();
}

async fn intervals_last4(app: &Router, user: &TestUser) -> Option<String> {
    let (status, body) = call(app, "GET", "/api/v1/intervals", token(user), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["key"]["last4"].as_str().map(str::to_owned)
}

async fn the_intervals_connection_shown_is_the_users_own(
    _app: Router,
    users: TwoUsers,
    pool: AnyPool,
    kind: &'static str,
) {
    use pulse_api::send_workouts::{LastSend, repo};
    let TwoUsers { a, b } = users;
    let files = tempfile::tempdir().unwrap();
    let app = common::fake_garmin::app(&pool, files.path(), "http://127.0.0.1:9");
    seed_intervals_key(&pool, &b, "invented-intervals-key-b-2222").await;
    let day = chrono::NaiveDate::from_ymd_opt(2027, 3, 3).unwrap();
    let last = LastSend {
        at: chrono::DateTime::from_timestamp_millis(1_800_000_000_000).unwrap(),
        workouts: 3,
        sent: 3,
        error: None,
        first: day,
        last: day + chrono::TimeDelta::days(6),
    };
    repo::set_last_send(&pool, &b.scope(), &last).await.unwrap();
    // The admin is no exception: A sees no key and no send of B's.
    let (_, body) = call(&app, "GET", "/api/v1/intervals", token(&a), None).await;
    assert_eq!(body, json!({ "connected": false }), "{kind}");
    let (_, body) = call(&app, "GET", "/api/v1/intervals", token(&b), None).await;
    assert_eq!((&body["key"]["last4"], &body["last_send"]["sent"]), (&json!("2222"), &json!(3)), "{kind}");
}

async fn an_intervals_key_replaces_only_the_users_own(
    _app: Router,
    users: TwoUsers,
    pool: AnyPool,
    kind: &'static str,
) {
    let TwoUsers { a, b } = users;
    let files = tempfile::tempdir().unwrap();
    let app = common::fake_garmin::app(&pool, files.path(), "http://127.0.0.1:9");
    for (user, key) in [(&a, "invented-intervals-key-a-1111"), (&b, "invented-intervals-key-b-2222")] {
        let (status, body) = call(&app, "PUT", "/api/v1/intervals/key", token(user), Some(json!({ "key": key }))).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {body}");
    }
    assert_eq!(intervals_last4(&app, &a).await.as_deref(), Some("1111"), "{kind}: B's key didn't replace A's");
    assert_eq!(intervals_last4(&app, &b).await.as_deref(), Some("2222"), "{kind}");
}

async fn disconnecting_intervals_leaves_the_other_users_workouts(
    _app: Router,
    users: TwoUsers,
    pool: AnyPool,
    kind: &'static str,
) {
    let TwoUsers { a, b } = users;
    let files = tempfile::tempdir().unwrap();
    // intervals.icu can't be reached: a removal would fail, so none may be tried for the other user's workouts.
    let app = common::fake_garmin::app(&pool, files.path(), "http://127.0.0.1:9");
    seed_intervals_key(&pool, &a, "invented-intervals-key-a-1111").await;
    seed_sent_workout(&pool, &a, "501").await;
    // B has no key: B's delete is not found, and A's key and workout stay.
    let (status, _) = call(&app, "DELETE", "/api/v1/intervals/key", token(&b), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{kind}");
    assert_eq!(intervals_last4(&app, &a).await.as_deref(), Some("1111"), "{kind}");
    // B disconnects with nothing sent: nothing removed, nothing left, and A's workout is still A's.
    seed_intervals_key(&pool, &b, "invented-intervals-key-b-2222").await;
    let (status, body) = call(&app, "DELETE", "/api/v1/intervals/key", token(&b), None).await;
    assert_eq!((status, &body), (StatusCode::OK, &json!({ "removed": 0, "left": 0 })), "{kind}");
    let sent = pulse_api::send_workouts::repo::sent(&pool, &a.scope()).await.unwrap();
    assert_eq!(sent.len(), 1, "{kind}");
    assert_eq!(intervals_last4(&app, &a).await.as_deref(), Some("1111"), "{kind}");
}

async fn an_intervals_send_request_runs_only_the_users_own(
    _app: Router,
    users: TwoUsers,
    pool: AnyPool,
    kind: &'static str,
) {
    let TwoUsers { a, b } = users;
    let files = tempfile::tempdir().unwrap();
    let app = common::fake_garmin::app(&pool, files.path(), "http://127.0.0.1:9");
    seed_intervals_key(&pool, &a, "invented-intervals-key-a-1111").await;
    for user in [&a, &b] {
        jobs::schedule(&pool, &user.scope(), "workout_send", 4_000_000_000_000).await.unwrap();
    }
    // A's key doesn't let B ask for a send, and A's request makes only A's send due.
    let (status, _) = call(&app, "POST", "/api/v1/intervals/send", token(&b), None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{kind}");
    let (status, _) = call(&app, "POST", "/api/v1/intervals/send", token(&a), None).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{kind}");
    let due = jobs::due(&pool, "workout_send", pulse_api::db::now_ms(), 10).await.unwrap();
    let users: Vec<&str> = due.iter().map(|d| d.user.user_id()).collect();
    assert_eq!(users, [a.user_id.as_str()], "{kind}");
}
