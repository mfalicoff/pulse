//! Routines and exercises through the router, on SQLite and Postgres: the CRUD, unique names, the program's rotation
//! with when each routine was last done and which is next, exercises resolved from the catalogue, mapping an unknown
//! exercise once for every routine, picks that outlive their exercise, and the account delete's repository calls. Every user, routine and exercise is invented.

mod common;

use axum::Router;
use axum::http::StatusCode;
use chrono::{TimeDelta, Utc};
use common::{TestUser, call};
use pulse_api::{exercises, routines};
use serde_json::{Value, json};

fn token(user: &TestUser) -> Option<&str> {
    Some(&user.access_token)
}

async fn post(app: &Router, user: &TestUser, uri: &str, body: Value) -> (StatusCode, Value) {
    call(app, "POST", uri, token(user), Some(body)).await
}

async fn get(app: &Router, user: &TestUser, uri: &str) -> Value {
    let (status, body) = call(app, "GET", uri, token(user), None).await;
    assert_eq!(status, StatusCode::OK, "{uri}: {body}");
    body
}

fn upper() -> Value {
    json!({
        "name": "Upper A",
        "usual_minutes": 60,
        "exercises": [
            { "name": "Bench Press (Barbell)", "sets": 3, "reps_min": 6, "reps_max": 8, "rir": 1 },
            { "name": "Invented Cable Thing", "sets": 3, "reps_min": 12 },
            { "name": "Pull-Up", "sets": 3, "reps_min": 5, "reps_max": 10 },
        ],
    })
}

#[tokio::test]
async fn a_routine_is_created_read_listed_replaced_and_deleted() {
    for db in common::databases().await {
        let kind = db.kind;
        let app = common::app(&db.pool);
        let user = common::two_users(&app).await.b;

        let (status, created) = post(&app, &user, "/api/v1/routines", upper()).await;
        assert_eq!(status, StatusCode::CREATED, "{kind}: {created}");
        let id = common::text(&created, "id");
        assert_eq!(created["usual_minutes"], 60, "{kind}");
        let exercises = created["exercises"].as_array().unwrap();
        // In order, each resolved by name, or unmapped.
        assert_eq!(exercises[0]["exercise_id"], "barbell_bench_press", "{kind}");
        assert_eq!(exercises[0]["mapped"], true, "{kind}");
        assert_eq!(exercises[0]["name"], "Bench Press (Barbell)", "{kind}");
        assert_eq!((&exercises[0]["reps_min"], &exercises[0]["reps_max"]), (&json!(6), &json!(8)), "{kind}");
        assert_eq!(exercises[0]["rir"], json!(1), "{kind}: its own reps in reserve");
        assert!(exercises[1].get("rir").is_none(), "{kind}: left out for the default");
        assert_eq!(
            exercises[0]["muscles"],
            json!([
                { "muscle": "chest", "role": "primary", "weight": 1.0 },
                { "muscle": "front_delts", "role": "secondary", "weight": 0.5 },
                { "muscle": "triceps", "role": "secondary", "weight": 0.5 },
            ]),
            "{kind}"
        );
        assert_eq!(exercises[1]["mapped"], false, "{kind}");
        assert!(exercises[1].get("exercise_id").is_none(), "{kind}");
        assert_eq!(exercises[1]["muscles"], json!([]), "{kind}");
        assert_eq!((&exercises[1]["reps_min"], &exercises[1]["reps_max"]), (&json!(12), &json!(12)), "{kind}");
        assert_eq!(exercises[2]["exercise_id"], "pull_up", "{kind}");

        assert_eq!(get(&app, &user, &format!("/api/v1/routines/{id}")).await, created, "{kind}");

        // Listed by name.
        let lower = json!({ "name": "Lower", "exercises": [{ "name": "Squat", "sets": 4, "reps_min": 5 }] });
        let (status, _) = post(&app, &user, "/api/v1/routines", lower).await;
        assert_eq!(status, StatusCode::CREATED, "{kind}");
        let list = get(&app, &user, "/api/v1/routines").await;
        let names: Vec<_> = list["routines"].as_array().unwrap().iter().map(|r| r["name"].clone()).collect();
        assert_eq!(names, [json!("Lower"), json!("Upper A")], "{kind}");

        // Replaced as a whole: the usual length left out is gone, the exercises are the new ones.
        let replacement = json!({ "name": "Upper  B", "exercises": [{ "name": "Dip", "sets": 2, "reps_min": 10 }] });
        let (status, replaced) =
            call(&app, "PUT", &format!("/api/v1/routines/{id}"), token(&user), Some(replacement)).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {replaced}");
        assert_eq!((&replaced["id"], &replaced["name"]), (&json!(id), &json!("Upper B")), "{kind}");
        assert!(replaced.get("usual_minutes").is_none(), "{kind}");
        assert_eq!(replaced["exercises"].as_array().unwrap().len(), 1, "{kind}");
        assert_eq!(replaced["exercises"][0]["exercise_id"], "dip", "{kind}");
        assert_eq!(replaced["created_at"], created["created_at"], "{kind}");

        let (status, _) = call(&app, "DELETE", &format!("/api/v1/routines/{id}"), token(&user), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{kind}");
        let (status, _) = call(&app, "GET", &format!("/api/v1/routines/{id}"), token(&user), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{kind}");
        let (status, _) = call(&app, "DELETE", &format!("/api/v1/routines/{id}"), token(&user), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{kind}");
        db.close().await;
    }
}

fn simple(name: &str, in_rotation: Option<bool>) -> Value {
    let mut body = json!({ "name": name, "exercises": [{ "name": "Dip", "sets": 2, "reps_min": 10 }] });
    if let Some(on) = in_rotation {
        body["in_rotation"] = json!(on);
    }
    body
}

/// Each routine's place in the rotation, by name, from the list.
async fn places(app: &Router, user: &TestUser) -> Vec<(String, Option<i64>)> {
    let list = get(app, user, "/api/v1/routines").await;
    list["routines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["name"].as_str().unwrap().to_owned(), r["rotation_position"].as_i64()))
        .collect()
}

fn place(name: &str, position: Option<i64>) -> (String, Option<i64>) {
    (name.to_owned(), position)
}

#[tokio::test]
async fn the_rotation_keeps_its_order_without_gaps() {
    for db in common::databases().await {
        let kind = db.kind;
        let app = common::app(&db.pool);
        let user = common::two_users(&app).await.a;
        let mut ids = Vec::new();
        for (name, on) in [("Push", Some(true)), ("Pull", Some(true)), ("Legs", Some(true)), ("Extra", None)] {
            let (status, created) = post(&app, &user, "/api/v1/routines", simple(name, on)).await;
            assert_eq!(status, StatusCode::CREATED, "{kind}: {created}");
            ids.push(common::text(&created, "id"));
        }
        let (push, pull, legs, extra) = (&ids[0], &ids[1], &ids[2], &ids[3]);
        // Each put in goes last; one created without saying is outside.
        assert_eq!(
            places(&app, &user).await,
            [place("Extra", None), place("Legs", Some(3)), place("Pull", Some(2)), place("Push", Some(1))],
            "{kind}"
        );

        let put = |id: &String, body: Value| {
            let uri = format!("/api/v1/routines/{id}");
            let app = app.clone();
            let token = user.access_token.clone();
            async move {
                let (status, body) = call(&app, "PUT", &uri, Some(&token), Some(body)).await;
                assert_eq!(status, StatusCode::OK, "{body}");
                body
            }
        };
        // Taking one out closes the gap; putting it back puts it last.
        let out = put(pull, simple("Pull", Some(false))).await;
        assert!(out.get("rotation_position").is_none(), "{kind}: {out}");
        assert_eq!(places(&app, &user).await[1], place("Legs", Some(2)), "{kind}");
        let back = put(pull, simple("Pull", Some(true))).await;
        assert_eq!(back["rotation_position"], 3, "{kind}");
        // A routine already in keeps its place, and a replace that doesn't say leaves it where it is.
        assert_eq!(put(push, simple("Push", Some(true))).await["rotation_position"], 1, "{kind}");
        assert_eq!(put(legs, simple("Legs", None)).await["rotation_position"], 2, "{kind}");
        assert!(put(extra, simple("Extra", Some(false))).await.get("rotation_position").is_none(), "{kind}");

        // Deleting one closes the gap too.
        let (status, _) = call(&app, "DELETE", &format!("/api/v1/routines/{push}"), token(&user), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{kind}");
        assert_eq!(
            places(&app, &user).await,
            [place("Extra", None), place("Legs", Some(1)), place("Pull", Some(2))],
            "{kind}"
        );
        db.close().await;
    }
}

/// Uploads a strength session titled `title` from the phone, at noon UTC `days_ago` days before today.
async fn upload_lift(app: &Router, user: &TestUser, record_id: &str, title: &str, days_ago: i64) {
    let day = (Utc::now() - TimeDelta::days(days_ago)).date_naive();
    let start = format!("{day}T12:00:00Z");
    let end = format!("{day}T12:50:00Z");
    let batch = json!({
        "source": "health_connect",
        "samples": [{
            "record_id": record_id, "kind": "workout", "start": start, "end": end, "utc_offset_min": 0,
            "workout": { "activity_type": "strength_training", "title": title },
        }],
    });
    let (status, result) = call(app, "POST", "/api/v1/health/samples", token(user), Some(batch)).await;
    assert_eq!(status, StatusCode::OK, "{result}");
}

#[tokio::test]
async fn the_list_says_when_each_routine_was_last_done_and_which_is_next() {
    for db in common::databases().await {
        let kind = db.kind;
        let app = common::app(&db.pool);
        let user = common::two_users(&app).await.a;

        // No routines: nothing next.
        let list = get(&app, &user, "/api/v1/routines").await;
        assert!(list.get("next_routine_id").is_none(), "{kind}: {list}");

        let mut ids = Vec::new();
        for (name, on) in [("Invented Push", true), ("Invented Pull", true), ("Invented Legs", true), ("Extra", false)]
        {
            let (_, created) = post(&app, &user, "/api/v1/routines", simple(name, Some(on))).await;
            ids.push(common::text(&created, "id"));
        }
        let (push, pull, legs, extra) = (&ids[0], &ids[1], &ids[2], &ids[3]);
        // Nothing done yet: the rotation's first is next.
        let list = get(&app, &user, "/api/v1/routines").await;
        assert_eq!(list["next_routine_id"], json!(push), "{kind}");
        assert!(list["routines"].as_array().unwrap().iter().all(|r| r.get("last_done_on").is_none()), "{kind}");

        // Push 10 days ago, then the extra routine 3 days ago: pull is due, the extra one doesn't move the rotation.
        upload_lift(&app, &user, "lift-1", "invented push", 10).await;
        upload_lift(&app, &user, "lift-2", "Extra", 3).await;
        // One done more than a year ago isn't counted.
        upload_lift(&app, &user, "lift-3", "Invented Legs", 400).await;
        let list = get(&app, &user, "/api/v1/routines?time_zone=Europe/Paris").await;
        assert_eq!(list["next_routine_id"], json!(pull), "{kind}");
        let last = |id: &String| {
            list["routines"].as_array().unwrap().iter().find(|r| r["id"] == json!(id)).unwrap()["last_done_on"].clone()
        };
        let day = |ago: i64| json!((Utc::now() - TimeDelta::days(ago)).date_naive().to_string());
        assert_eq!(last(push), day(10), "{kind}");
        assert_eq!(last(extra), day(3), "{kind}");
        assert_eq!((last(pull), last(legs)), (Value::Null, Value::Null), "{kind}");

        // A time zone that doesn't exist is refused.
        let (status, err) = call(&app, "GET", "/api/v1/routines?time_zone=Mars/Olympus", token(&user), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}: {err}");
        assert_eq!(err["fields"][0]["field"], "time_zone", "{kind}");
        db.close().await;
    }
}

#[tokio::test]
async fn routine_names_are_unique_ignoring_case_and_spaces() {
    for db in common::databases().await {
        let kind = db.kind;
        let app = common::app(&db.pool);
        let user = common::two_users(&app).await.a;
        let (_, first) = post(&app, &user, "/api/v1/routines", upper()).await;
        let mut again = upper();
        again["name"] = json!("  upper   a ");
        let (status, err) = post(&app, &user, "/api/v1/routines", again.clone()).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::CONFLICT, Some("routine_name_taken")), "{kind}");

        // Renaming another routine to it is refused too; keeping a routine's own name (in other case) isn't.
        let other = json!({ "name": "Other", "exercises": [{ "name": "Dip", "sets": 1, "reps_min": 1 }] });
        let (_, other) = post(&app, &user, "/api/v1/routines", other).await;
        let uri = format!("/api/v1/routines/{}", common::text(&other, "id"));
        let (status, err) = call(&app, "PUT", &uri, token(&user), Some(again.clone())).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::CONFLICT, Some("routine_name_taken")), "{kind}");
        let uri = format!("/api/v1/routines/{}", common::text(&first, "id"));
        let (status, renamed) = call(&app, "PUT", &uri, token(&user), Some(again)).await;
        assert_eq!((status, &renamed["name"]), (StatusCode::OK, &json!("upper a")), "{kind}: {renamed}");
        db.close().await;
    }
}

#[tokio::test]
async fn an_unknown_exercise_is_mapped_once_for_every_routine() {
    for db in common::databases().await {
        let kind = db.kind;
        let app = common::app(&db.pool);
        let user = common::two_users(&app).await.a;
        let (_, a) = post(&app, &user, "/api/v1/routines", upper()).await;
        let mut second = upper();
        second["name"] = json!("Upper B");
        second["exercises"][1]["name"] = json!("invented cable-thing");
        let (_, b) = post(&app, &user, "/api/v1/routines", second).await;
        let (a, b) = (common::text(&a, "id"), common::text(&b, "id"));

        // Listed once, under the first routine's spelling, with both routines.
        let unmapped = get(&app, &user, "/api/v1/exercises/unmapped").await;
        let mut ids = [a.clone(), b.clone()];
        ids.sort();
        let listed = &unmapped["exercises"];
        assert_eq!(listed.as_array().unwrap().len(), 1, "{kind}: {unmapped}");
        let mut listed_ids: Vec<String> =
            listed[0]["routine_ids"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect();
        listed_ids.sort();
        assert_eq!(listed_ids, ids, "{kind}");

        // Mapped once, with its own muscles: both routines now have them.
        let mapping = json!({
            "name": "Invented Cable Thing",
            "modifier": "machine",
            "muscles": [{ "muscle": "rear_delts", "role": "secondary" }, { "muscle": "upper_back", "role": "primary" }],
        });
        let (status, exercise) = post(&app, &user, "/api/v1/exercises", mapping).await;
        assert_eq!(status, StatusCode::CREATED, "{kind}: {exercise}");
        let custom_id = common::text(&exercise, "id");
        assert_eq!(exercise["source"], "custom", "{kind}");
        assert_eq!(exercise["modifier"], "machine", "{kind}");
        let muscles = json!([
            { "muscle": "upper_back", "role": "primary", "weight": 1.0 },
            { "muscle": "rear_delts", "role": "secondary", "weight": 0.5 },
        ]);
        assert_eq!(exercise["muscles"], muscles, "{kind}");
        for id in [&a, &b] {
            let routine = get(&app, &user, &format!("/api/v1/routines/{id}")).await;
            assert_eq!(routine["exercises"][1]["exercise_id"], json!(custom_id), "{kind}");
            assert_eq!(routine["exercises"][1]["muscles"], muscles, "{kind}");
        }
        assert_eq!(get(&app, &user, "/api/v1/exercises/unmapped").await, json!({ "exercises": [] }), "{kind}");

        // Remapped as the same as a catalogue exercise: its muscles follow.
        let remap = json!({ "name": "Invented Cable Thing", "same_as": "face_pull" });
        let (status, exercise) =
            call(&app, "PUT", &format!("/api/v1/exercises/{custom_id}"), token(&user), Some(remap)).await;
        assert_eq!((status, &exercise["same_as"]), (StatusCode::OK, &json!("face_pull")), "{kind}: {exercise}");
        let routine = get(&app, &user, &format!("/api/v1/routines/{a}")).await;
        assert_eq!(routine["exercises"][1]["muscles"][0]["muscle"], "rear_delts", "{kind}");

        // Deleted: unmapped again.
        let (status, _) = call(&app, "DELETE", &format!("/api/v1/exercises/{custom_id}"), token(&user), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{kind}");
        let unmapped = get(&app, &user, "/api/v1/exercises/unmapped").await;
        assert_eq!(unmapped["exercises"].as_array().unwrap().len(), 1, "{kind}");
        db.close().await;
    }
}

#[tokio::test]
async fn a_picked_exercise_wins_over_the_name_until_it_is_deleted() {
    for db in common::databases().await {
        let kind = db.kind;
        let app = common::app(&db.pool);
        let user = common::two_users(&app).await.b;
        let (_, custom) =
            post(&app, &user, "/api/v1/exercises", json!({ "name": "My Press", "same_as": "dumbbell_bench_press" }))
                .await;
        let custom_id = common::text(&custom, "id");
        let body = json!({
            "name": "Push",
            "exercises": [
                { "name": "Deadlift", "exercise_id": "overhead_press", "sets": 3, "reps_min": 5 },
                { "name": "Deadlift", "exercise_id": custom_id, "sets": 3, "reps_min": 5 },
            ],
        });
        let (status, routine) = post(&app, &user, "/api/v1/routines", body).await;
        assert_eq!(status, StatusCode::CREATED, "{kind}: {routine}");
        assert_eq!(routine["exercises"][0]["exercise_id"], "overhead_press", "{kind}");
        assert_eq!(routine["exercises"][1]["exercise_id"], json!(custom_id), "{kind}");

        // The picked exercise deleted, the routine exercise goes back to its name.
        let (status, _) = call(&app, "DELETE", &format!("/api/v1/exercises/{custom_id}"), token(&user), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{kind}");
        let routine = get(&app, &user, &format!("/api/v1/routines/{}", common::text(&routine, "id"))).await;
        assert_eq!(routine["exercises"][1]["exercise_id"], "deadlift", "{kind}");
        db.close().await;
    }
}

#[tokio::test]
async fn the_catalogue_is_listed_with_the_users_own_and_cannot_be_changed() {
    for db in common::databases().await {
        let kind = db.kind;
        let app = common::app(&db.pool);
        let user = common::two_users(&app).await.a;
        let (_, _) = post(&app, &user, "/api/v1/exercises", json!({ "name": "Zz Mine", "same_as": "deadlift" })).await;
        let list = get(&app, &user, "/api/v1/exercises").await;
        let all = list["exercises"].as_array().unwrap();
        assert_eq!(all.len(), exercises::catalogue::CATALOGUE.len() + 1, "{kind}");
        let squat = all.iter().find(|e| e["id"] == "back_squat").unwrap();
        assert_eq!(squat["source"], "catalogue", "{kind}");
        assert!(squat["aliases"].as_array().unwrap().contains(&json!("Squat")), "{kind}");
        assert!(squat.get("created_at").is_none(), "{kind}");
        let mine = all.last().unwrap();
        assert_eq!((&mine["name"], &mine["same_as"]), (&json!("Zz Mine"), &json!("deadlift")), "{kind}");
        assert_eq!(mine["muscles"], all.iter().find(|e| e["id"] == "deadlift").unwrap()["muscles"], "{kind}");

        let change = json!({ "name": "Back Squat", "same_as": "front_squat" });
        let (status, _) = call(&app, "PUT", "/api/v1/exercises/back_squat", token(&user), Some(change)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{kind}");
        let (status, _) = call(&app, "DELETE", "/api/v1/exercises/back_squat", token(&user), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{kind}");
        db.close().await;
    }
}

#[tokio::test]
async fn the_account_delete_removes_only_the_users_routines_and_exercises() {
    for db in common::databases().await {
        let kind = db.kind;
        let app = common::app(&db.pool);
        let users = common::two_users(&app).await;
        for user in [&users.a, &users.b] {
            post(&app, user, "/api/v1/routines", upper()).await;
            post(&app, user, "/api/v1/exercises", json!({ "name": "Invented Cable Thing", "same_as": "face_pull" }))
                .await;
        }
        let scope = users.a.scope();
        assert_eq!(routines::delete_all(&db.pool, &scope).await.unwrap(), 1, "{kind}");
        assert_eq!(exercises::delete_all(&db.pool, &scope).await.unwrap(), 1, "{kind}");
        assert!(routines::list(&db.pool, &scope).await.unwrap().is_empty(), "{kind}");
        assert!(exercises::list_custom(&db.pool, &scope).await.unwrap().is_empty(), "{kind}");

        let other = users.b.scope();
        let left = routines::list(&db.pool, &other).await.unwrap();
        assert_eq!((left.len(), left[0].exercises.len()), (1, 3), "{kind}");
        assert_eq!(exercises::list_custom(&db.pool, &other).await.unwrap().len(), 1, "{kind}");
        db.close().await;
    }
}
