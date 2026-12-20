//! `src/strength.rs`: linking a strength session to a routine (its title, then the user's pick), the likeliest
//! routines for the "which routine?" prompt, template sets scaled by the session's length, and real sets from an
//! imported Workout Log; then `/api/v1/strength-sessions` through the router, on SQLite and on Postgres when
//! `PULSE_TEST_POSTGRES_URL` is set. Every user, session and routine is invented.

mod common;

use axum::Router;
use axum::http::StatusCode;
use chrono::{DateTime, NaiveDate};
use common::{TestUser, call, call_with};
use pulse_api::activities::{Activity, Recording, merge};
use pulse_api::exercises::Resolver;
use pulse_api::macrofactor::{SetRow, Zone};
use pulse_api::routines::{Routine, RoutineExercise};
use pulse_api::strength::handlers::SessionView;
use pulse_api::strength::{
    Link, LinkedBy, MAX_SCALE, MIN_SCALE, due, last_done, likeliest, linked, next_routine, routine_of, scale, sessions,
    template,
};
use serde_json::{Value, json};

fn ms(rfc3339: &str) -> i64 {
    DateTime::parse_from_rfc3339(rfc3339).expect("an instant").timestamp_millis()
}

fn date(text: &str) -> NaiveDate {
    text.parse().expect("a date")
}

fn zone() -> Zone {
    Zone::get("Europe/Paris").expect("the zone")
}

/// An invented strength recording at `start` (UTC) for `minutes`, an hour ahead of UTC.
fn lift(source: &str, id: &str, name: Option<&str>, start: &str, minutes: f64) -> Recording {
    Recording {
        source: source.to_owned(),
        source_id: id.to_owned(),
        sport: "strength".to_owned(),
        type_key: "strength_training".to_owned(),
        name: name.map(str::to_owned),
        start_at: ms(start),
        utc_offset_min: Some(60),
        duration_s: minutes * 60.0,
        distance_m: None,
        avg_hr: None,
        max_hr: None,
        avg_power: None,
        max_power: None,
        calories: None,
        streams: false,
    }
}

fn routine(id: &str, name: &str, usual_minutes: Option<i64>) -> Routine {
    Routine {
        id: id.to_owned(),
        name: name.to_owned(),
        usual_minutes,
        rotation_position: None,
        exercises: vec![
            RoutineExercise {
                name: "Bench Press".to_owned(),
                exercise_id: None,
                sets: 3,
                reps_min: 6,
                reps_max: 8,
                rir: None,
            },
            RoutineExercise {
                name: "Invented Mystery Row".to_owned(),
                exercise_id: None,
                sets: 2,
                reps_min: 10,
                reps_max: 12,
                rir: None,
            },
        ],
        created_at: 0,
        updated_at: 0,
    }
}

fn one(recordings: &[Recording]) -> Activity {
    let mut merged = merge(recordings, &zone());
    assert_eq!(merged.len(), 1, "one session");
    merged.remove(0)
}

fn link(source: &str, id: &str, routine_id: &str, at: i64) -> Link {
    Link { source: source.to_owned(), source_id: id.to_owned(), routine_id: routine_id.to_owned(), linked_at: at }
}

#[test]
fn a_title_that_is_a_routines_name_links_it_ignoring_case_and_spaces() {
    let routines = [routine("r-upper", "Upper  Body A", None), routine("r-lower", "Lower", None)];
    let session = one(&[lift("health_connect", "hc-1", Some(" upper body a "), "2026-03-02T17:00:00Z", 50.0)]);
    let (found, by) = routine_of(&session, &[], &routines).expect("linked");
    assert_eq!((found.id.as_str(), by), ("r-upper", LinkedBy::Title));

    let untitled = one(&[lift("health_connect", "hc-2", Some("Morning lift"), "2026-03-02T17:00:00Z", 50.0)]);
    assert_eq!(routine_of(&untitled, &[], &routines), None, "no routine of that name: the user is asked");
}

#[test]
fn the_users_pick_overrides_the_title_and_the_latest_pick_wins() {
    let routines = [routine("r-upper", "Upper", None), routine("r-lower", "Lower", None)];
    // The watch's and the phone's recordings of one session: a pick on either counts.
    let session = one(&[
        lift("garmin", "11", None, "2026-03-02T17:00:00Z", 50.0),
        lift("health_connect", "hc-1", Some("Upper"), "2026-03-02T17:01:00Z", 49.0),
    ]);
    let picks = [link("garmin", "11", "r-lower", 1)];
    let (found, by) = routine_of(&session, &picks, &routines).expect("linked");
    assert_eq!((found.id.as_str(), by), ("r-lower", LinkedBy::User));

    let picks = [link("garmin", "11", "r-lower", 1), link("health_connect", "hc-1", "r-upper", 2)];
    assert_eq!(routine_of(&session, &picks, &routines).map(|(r, _)| r.id.as_str()), Some("r-upper"));

    // A pick of a routine since deleted doesn't count: the title links again.
    let picks = [link("garmin", "11", "r-gone", 3)];
    assert_eq!(
        routine_of(&session, &picks, &routines).map(|(r, by)| (r.id.as_str(), by)),
        Some(("r-upper", LinkedBy::Title))
    );
    // Another session's pick isn't this one's.
    let picks = [link("garmin", "12", "r-lower", 3)];
    assert_eq!(routine_of(&session, &picks, &routines).map(|(_, by)| by), Some(LinkedBy::Title));
}

#[test]
fn the_template_scales_by_the_sessions_length_within_bounds() {
    assert_eq!(scale(40.0 * 60.0, Some(50)), Some(0.8));
    assert_eq!(scale(50.0 * 60.0, Some(50)), Some(1.0));
    assert_eq!(scale(20.0 * 60.0, Some(50)), Some(MIN_SCALE), "a short session counts at least 70%");
    assert_eq!(scale(120.0 * 60.0, Some(50)), Some(MAX_SCALE), "a long one at most 130%");
    assert_eq!(scale(40.0 * 60.0, None), None, "no usual length: the template stands");
    assert_eq!(scale(40.0 * 60.0, Some(0)), None);
    assert_eq!(scale(0.0, Some(50)), None, "no length: the template stands");
}

#[test]
fn template_sets_are_hard_sets_at_two_reps_in_reserve() {
    let resolver = Resolver::new(Vec::new());
    let t = template(&routine("r", "Upper", Some(50)), 40.0 * 60.0, &resolver);
    assert!(t.scaled);
    assert!((t.scale - 0.8).abs() < 1e-12);
    let bench = &t.exercises[0];
    assert_eq!((bench.template_sets, bench.reps_min, bench.reps_max, bench.rir), (3, 6, 8, 2.0));
    assert!((bench.sets - 2.4).abs() < 1e-12);
    assert!(bench.exercise_id.is_some(), "the catalogue knows the bench press");
    assert_eq!(t.exercises[1].exercise_id, None, "an unknown exercise stays unmapped");

    let unscaled = template(&routine("r", "Upper", None), 40.0 * 60.0, &resolver);
    assert_eq!((unscaled.scale, unscaled.scaled, unscaled.exercises[0].sets), (1.0, false, 3.0));
}

#[test]
fn an_exercise_with_its_own_rir_keeps_it() {
    let resolver = Resolver::new(Vec::new());
    let mut r = routine("r", "Upper", Some(50));
    r.exercises[0].rir = Some(0);
    let t = template(&r, 50.0 * 60.0, &resolver);
    assert_eq!(t.exercises[0].rir, 0.0, "the routine's own");
    assert_eq!(t.exercises[1].rir, 2.0, "the default without one");
}

#[test]
fn a_session_carries_its_heart_rate_and_energy() {
    let resolver = Resolver::new(Vec::new());
    let mut watch = lift("garmin", "21", None, "2026-03-02T17:00:00Z", 52.0);
    watch.avg_hr = Some(118.0);
    watch.calories = Some(310.0);
    let activities = [one(&[watch]), one(&[lift("health_connect", "hc-9", None, "2026-03-03T17:00:00Z", 40.0)])];
    let found = sessions(&activities, date("2026-03-02"), date("2026-03-03"), &[], &[], &[], &resolver);
    let views: Vec<Value> =
        found.into_iter().map(|s| serde_json::to_value(SessionView::from(s)).expect("serialises")).collect();
    assert_eq!((&views[0]["avg_hr_bpm"], &views[0]["energy_kcal"]), (&json!(118.0), &json!(310.0)));
    assert!(views[1].get("avg_hr_bpm").is_none() && views[1].get("energy_kcal").is_none(), "{}", views[1]);
}

#[test]
fn the_likeliest_routines_follow_the_rotation_then_the_weekday() {
    let routines = [
        routine("a", "Push", None),
        routine("b", "Pull", None),
        routine("c", "Legs", None),
        routine("d", "Invented Extra", None),
    ];
    // Push, pull, legs, twice: after legs comes push.
    let history = [
        (date("2026-03-02"), "a"),
        (date("2026-03-03"), "b"),
        (date("2026-03-04"), "c"),
        (date("2026-03-06"), "a"),
        (date("2026-03-07"), "b"),
        (date("2026-03-08"), "c"),
    ];
    let ids = |found: Vec<&Routine>| found.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
    // Tuesday 2026-03-10: push by rotation, then pull, done on a Tuesday before.
    assert_eq!(ids(likeliest(date("2026-03-10"), &history, &routines)), ["a", "b"]);

    // No rotation yet (one session): the weekday, then the routines not done since, then the name.
    let history = [(date("2026-03-02"), "c")];
    assert_eq!(ids(likeliest(date("2026-03-09"), &history, &routines)), ["c", "d"], "Monday: legs were a Monday");
    assert_eq!(ids(likeliest(date("2026-03-10"), &history, &routines)), ["d", "b"], "not legs again");

    // No history: by name.
    assert_eq!(ids(likeliest(date("2026-03-10"), &[], &routines)), ["d", "c"]);
    assert!(likeliest(date("2026-03-10"), &[], &[]).is_empty(), "no routines, nothing to offer");
}

fn in_rotation(mut r: Routine, position: i64) -> Routine {
    r.rotation_position = Some(position);
    r
}

#[test]
fn the_routine_due_in_the_users_rotation_comes_first() {
    // The rotation is Push, Legs, Pull (in that order, whatever the names); the extra routine is outside it.
    let routines = [
        in_rotation(routine("a", "Push", None), 1),
        in_rotation(routine("b", "Pull", None), 3),
        in_rotation(routine("c", "Legs", None), 2),
        routine("d", "Invented Extra", None),
    ];
    let ids = |found: Vec<&Routine>| found.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
    let id = |found: Option<&Routine>| found.map(|r| r.id.clone());

    // Nothing done yet: the first.
    assert_eq!(id(due(&[], &routines)), Some("a".to_owned()));
    // After push comes legs, even though the sessions so far went push, pull.
    let history = [(date("2026-03-02"), "a"), (date("2026-03-03"), "b"), (date("2026-03-05"), "a")];
    assert_eq!(id(due(&history, &routines)), Some("c".to_owned()));
    assert_eq!(ids(likeliest(date("2026-03-06"), &history, &routines)), ["c", "b"], "due, then the order followed");
    // After the last, the first; a routine outside the rotation doesn't move it.
    let history = [(date("2026-03-02"), "b"), (date("2026-03-03"), "d")];
    assert_eq!(id(due(&history, &routines)), Some("a".to_owned()));
    assert_eq!(ids(likeliest(date("2026-03-04"), &history, &routines))[0], "a");

    // Next: for the date, or the day after once a session is done on it.
    assert_eq!(id(next_routine(&history, &routines, date("2026-03-04"))), Some("a".to_owned()));
    let history = [(date("2026-03-04"), "a")];
    assert_eq!(id(next_routine(&history, &routines, date("2026-03-04"))), Some("c".to_owned()));

    // Without a rotation, nothing is due and the ranking is as before.
    let plain = [routine("a", "Push", None), routine("b", "Pull", None)];
    assert!(due(&history, &plain).is_none());
}

#[test]
fn each_routine_was_last_done_on_its_latest_linked_session() {
    let routines = [routine("a", "Invented Upper", None), routine("b", "Invented Lower", None)];
    let sessions = merge(
        &[
            lift("health_connect", "1", Some("Invented Upper"), "2026-03-02T17:00:00Z", 50.0),
            lift("health_connect", "2", Some("Invented Lower"), "2026-03-04T17:00:00Z", 50.0),
            lift("health_connect", "3", None, "2026-03-05T17:00:00Z", 50.0),
            lift("health_connect", "4", Some("invented upper"), "2026-03-06T17:00:00Z", 50.0),
        ],
        &zone(),
    );
    let picked = [link("health_connect", "3", "b", 0)];
    let history = linked(&sessions, &picked, &routines);
    assert_eq!(
        history,
        [(date("2026-03-02"), "a"), (date("2026-03-04"), "b"), (date("2026-03-05"), "b"), (date("2026-03-06"), "a")]
    );
    let last = last_done(&history);
    assert_eq!((last["a"], last["b"]), (date("2026-03-06"), date("2026-03-05")));
    assert_eq!(last_done(&[]).len(), 0);
}

#[test]
fn sessions_carry_their_routine_or_suggestions_and_real_sets_replace_the_template() {
    let routines = [routine("r-upper", "Upper", Some(60)), routine("r-lower", "Lower", Some(60))];
    let recordings = [
        lift("health_connect", "hc-1", Some("Upper"), "2026-03-02T17:00:00Z", 45.0),
        lift("health_connect", "hc-2", Some("Lower"), "2026-03-03T17:00:00Z", 60.0),
        lift("health_connect", "hc-3", None, "2026-03-05T17:00:00Z", 60.0),
        // An imported workout joins the 6 March session: its sets are the session's.
        lift("health_connect", "hc-4", None, "2026-03-06T17:00:00Z", 60.0),
        lift("macrofactor", "2026-03-06#1", Some("Invented Day"), "2026-03-06T11:00:00Z", 30.0),
        Recording {
            sport: "run".to_owned(),
            type_key: "running".to_owned(),
            ..lift("garmin", "7", None, "2026-03-05T07:00:00Z", 30.0)
        },
    ];
    let activities = merge(&recordings, &zone());
    let sets = [SetRow {
        source: "macrofactor".to_owned(),
        workout_id: "2026-03-06#1".to_owned(),
        position: 0,
        exercise: "Bench Press".to_owned(),
        set_type: Some("Standard".to_owned()),
        warmup: 0,
        weight_kg: Some(60.0),
        reps: Some(8.0),
        rir: Some(1.0),
    }];
    let resolver = Resolver::new(Vec::new());
    let found = sessions(&activities, date("2026-03-03"), date("2026-03-31"), &[], &routines, &sets, &resolver);
    let ids: Vec<&str> = found.iter().map(|s| s.activity.id.as_str()).collect();
    assert_eq!(ids, ["health_connect:hc-2", "health_connect:hc-3", "health_connect:hc-4"], "strength only, in range");

    let lower = &found[0];
    assert_eq!(lower.routine.as_ref().map(|(r, by)| (r.id.as_str(), *by)), Some(("r-lower", LinkedBy::Title)));
    assert!(lower.suggestions.is_empty() && lower.estimated() && lower.logged.is_none());
    assert_eq!(lower.template.as_ref().map(|t| t.scale), Some(1.0));

    // Upper, then lower, before it (the session before the range counts): upper comes next.
    let unlinked = &found[1];
    assert!(unlinked.routine.is_none() && unlinked.template.is_none() && !unlinked.estimated());
    let offered: Vec<&str> = unlinked.suggestions.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(offered, ["r-upper", "r-lower"]);

    let imported = &found[2];
    let logged = imported.logged.as_ref().expect("the imported sets");
    assert_eq!((logged.source.as_str(), logged.sets.len()), ("macrofactor", 1));
    assert_eq!((logged.sets[0].weight_kg, logged.sets[0].reps, logged.sets[0].warmup), (Some(60.0), Some(8.0), false));
    assert!(imported.template.is_none() && !imported.estimated(), "real sets, not estimated");
    let picked = [link("macrofactor", "2026-03-06#1", "r-upper", 1)];
    let found = sessions(&activities, date("2026-03-06"), date("2026-03-06"), &picked, &routines, &sets, &resolver);
    assert_eq!(found[0].routine.as_ref().map(|(r, _)| r.id.as_str()), Some("r-upper"));
    assert!(found[0].template.is_none() && found[0].logged.is_some(), "a routine, and still the real sets");
}

// Through the router

fn token(user: &TestUser) -> Option<&str> {
    Some(&user.access_token)
}

async fn upload_lift(app: &Router, user: &TestUser, record_id: &str, title: Option<&str>, start: &str, minutes: i64) {
    let end = DateTime::from_timestamp_millis(ms(start) + minutes * 60_000).unwrap().to_rfc3339();
    let mut workout = json!({ "activity_type": "strength_training" });
    if let Some(title) = title {
        workout["title"] = json!(title);
    }
    let batch = json!({
        "source": "health_connect",
        "samples": [{
            "record_id": record_id, "kind": "workout", "start": start, "end": end, "utc_offset_min": 60,
            "workout": workout,
        }],
    });
    let (status, result) = call(app, "POST", "/api/v1/health/samples", token(user), Some(batch)).await;
    assert_eq!(status, StatusCode::OK, "{result}");
}

async fn create_routine(app: &Router, user: &TestUser, name: &str, usual_minutes: i64) -> String {
    let body = json!({
        "name": name, "usual_minutes": usual_minutes,
        "exercises": [{ "name": "Bench Press", "sets": 4, "reps_min": 6, "reps_max": 8 }],
    });
    let (status, created) = call(app, "POST", "/api/v1/routines", token(user), Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    created["id"].as_str().unwrap().to_owned()
}

async fn list(app: &Router, user: &TestUser, from: &str, to: &str) -> Vec<Value> {
    let uri = format!("/api/v1/strength-sessions?from={from}&to={to}&time_zone=Europe/Paris");
    let (status, list) = call(app, "GET", &uri, token(user), None).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    list["sessions"].as_array().unwrap().clone()
}

async fn pick(app: &Router, user: &TestUser, session: &str, routine: &str, key: &str) -> (StatusCode, Value) {
    let path = format!("/api/v1/strength-sessions/{session}/routine");
    let body = json!({ "routine_id": routine, "time_zone": "Europe/Paris" });
    call_with(app, "PUT", &path, token(user), &[("Idempotency-Key", key)], Some(body)).await
}

#[tokio::test]
async fn sessions_link_by_title_then_by_the_users_pick() {
    for db in common::databases().await {
        let kind = db.kind;
        let app = common::app(&db.pool);
        let common::TwoUsers { a, .. } = common::two_users(&app).await;
        let upper = create_routine(&app, &a, "Invented Upper", 50).await;
        let lower = create_routine(&app, &a, "Invented Lower", 60).await;
        upload_lift(&app, &a, "lift-1", Some("invented upper"), "2026-03-02T17:00:00Z", 40).await;
        upload_lift(&app, &a, "lift-2", None, "2026-03-04T17:00:00Z", 90).await;

        let sessions = list(&app, &a, "2026-03-01", "2026-03-31").await;
        assert_eq!(sessions.len(), 2, "{kind}");
        let titled = &sessions[0];
        assert_eq!(titled["routine"], json!({ "id": upper, "name": "Invented Upper", "linked_by": "title" }), "{kind}");
        assert_eq!((&titled["estimated"], &titled["suggestions"]), (&json!(true), &json!([])), "{kind}");
        assert_eq!(titled["template"]["scale"], json!(0.8), "{kind}: 40 of 50 minutes");
        assert_eq!(titled["template"]["exercises"][0]["template_sets"], json!(4), "{kind}");
        assert_eq!(titled["template"]["exercises"][0]["rir"], json!(2.0), "{kind}");
        assert_eq!(
            (&titled["local_date"], &titled["sources"]),
            (&json!("2026-03-02"), &json!(["health_connect"])),
            "{kind}"
        );

        let untitled = &sessions[1];
        assert!(untitled.get("routine").is_none() && untitled.get("template").is_none(), "{kind}: {untitled}");
        assert_eq!(untitled["estimated"], json!(false), "{kind}");
        let offered: Vec<&str> =
            untitled["suggestions"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap()).collect();
        assert_eq!(offered, [lower.as_str(), upper.as_str()], "{kind}: the routine done longest ago (never) is due");

        // The pick, then the same request again: applied once, answered with the session as it is.
        let (status, picked) = pick(&app, &a, "health_connect:lift-2", &lower, "pick-1").await;
        assert_eq!(status, StatusCode::OK, "{kind}: {picked}");
        assert_eq!(picked["routine"]["linked_by"], json!("user"), "{kind}");
        assert_eq!(picked["template"]["scale"], json!(1.3), "{kind}: 90 of 60 minutes, clamped");
        assert_eq!(picked["suggestions"], json!([]), "{kind}");
        let (status, again) = pick(&app, &a, "health_connect:lift-2", &lower, "pick-1").await;
        assert_eq!((status, &again), (StatusCode::OK, &picked), "{kind}");
        let (status, err) = pick(&app, &a, "health_connect:lift-1", &lower, "pick-1").await;
        assert_eq!(
            (status, err["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some("idempotency_key_reused")),
            "{kind}"
        );

        // A pick overrides the title.
        let (status, picked) = pick(&app, &a, "health_connect:lift-1", &lower, "pick-2").await;
        assert_eq!((status, &picked["routine"]["id"]), (StatusCode::OK, &json!(lower)), "{kind}");

        // Deleting the routine deletes its picks: the titled session falls back to its title, the other is asked.
        let (status, _) = call(&app, "DELETE", &format!("/api/v1/routines/{lower}"), token(&a), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{kind}");
        let sessions = list(&app, &a, "2026-03-01", "2026-03-31").await;
        assert_eq!(sessions[0]["routine"]["linked_by"], json!("title"), "{kind}");
        assert!(sessions[1].get("routine").is_none(), "{kind}");
        assert_eq!(sessions[1]["suggestions"], json!([{ "id": upper, "name": "Invented Upper" }]), "{kind}");
        db.close().await;
    }
}

#[tokio::test]
async fn an_imported_workout_gives_the_session_its_real_sets() {
    use base64::Engine;
    for db in common::databases().await {
        let kind = db.kind;
        let app = common::app(&db.pool);
        let common::TwoUsers { a, .. } = common::two_users(&app).await;
        let upper = create_routine(&app, &a, "Invented Upper", 50).await;
        upload_lift(&app, &a, "lift-1", Some("Invented Upper"), "2026-03-02T17:00:00Z", 50).await;
        let csv = "Date;Exercise name;Sets;Repetitions;Weight (kg);Workout name;Minutes\n\
                   2026-03-02;Bench Press;2;8;60;Invented Upper;50\n";
        let body = json!({
            "time_zone": "Europe/Paris",
            "file_base64": base64::engine::general_purpose::STANDARD.encode(csv),
        });
        let (status, imported) = call(&app, "POST", "/api/v1/imports/macrofactor", token(&a), Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {imported}");

        let sessions = list(&app, &a, "2026-03-02", "2026-03-02").await;
        assert_eq!(sessions.len(), 1, "{kind}: the import joined the phone's session");
        let session = &sessions[0];
        assert_eq!(session["sources"], json!(["health_connect", "workouts-csv"]), "{kind}");
        assert_eq!(session["routine"]["id"], json!(upper), "{kind}");
        assert!(session.get("template").is_none(), "{kind}: {session}");
        assert_eq!(session["estimated"], json!(false), "{kind}");
        assert_eq!(session["logged"]["source"], json!("workouts-csv"), "{kind}");
        let sets = session["logged"]["sets"].as_array().unwrap();
        assert_eq!(sets.len(), 2, "{kind}");
        assert_eq!((&sets[0]["weight_kg"], &sets[0]["reps"]), (&json!(60.0), &json!(8.0)), "{kind}");
        assert!(sets[0]["exercise_id"].is_string(), "{kind}");

        // Picking through the imported workout's id: the `#` percent-encoded.
        let (status, picked) = pick(&app, &a, "workouts-csv:2026-03-02%231", &upper, "pick-1").await;
        assert_eq!((status, &picked["routine"]["linked_by"]), (StatusCode::OK, &json!("user")), "{kind}: {picked}");
        db.close().await;
    }
}

#[tokio::test]
async fn refused_lists_and_picks() {
    for db in common::databases().await {
        let kind = db.kind;
        let app = common::app(&db.pool);
        let common::TwoUsers { a, .. } = common::two_users(&app).await;
        let upper = create_routine(&app, &a, "Invented Upper", 50).await;
        for uri in [
            "/api/v1/strength-sessions?from=2026-03-01",
            "/api/v1/strength-sessions?from=2026-03-31&to=2026-03-01",
            "/api/v1/strength-sessions?from=2026-01-01&to=2026-06-30",
            "/api/v1/strength-sessions?from=2026-03-01&to=2026-03-31&time_zone=Mars/Olympus",
        ] {
            let (status, err) = call(&app, "GET", uri, token(&a), None).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}: {uri}: {err}");
        }
        // A run isn't a strength session; a session that doesn't exist isn't found.
        let run = json!({
            "source": "health_connect",
            "samples": [{
                "record_id": "run-1", "kind": "workout", "start": "2026-03-02T07:00:00Z", "end": "2026-03-02T07:30:00Z",
                "utc_offset_min": 60, "workout": { "activity_type": "running" },
            }],
        });
        assert_eq!(call(&app, "POST", "/api/v1/health/samples", token(&a), Some(run)).await.0, StatusCode::OK);
        for (n, session) in
            ["health_connect:run-1", "health_connect:missing", "garmin:01", "nothing", "elsewhere:1"].iter().enumerate()
        {
            let (status, err) = pick(&app, &a, session, &upper, &format!("key-{n}")).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{kind}: {session}: {err}");
        }
        upload_lift(&app, &a, "lift-1", None, "2026-03-02T17:00:00Z", 50).await;
        let (status, err) = pick(&app, &a, "health_connect:lift-1", "missing-routine", "key-1").await;
        assert_eq!(
            (status, err["fields"][0]["field"].as_str()),
            (StatusCode::BAD_REQUEST, Some("routine_id")),
            "{kind}"
        );
        let body = json!({ "routine_id": upper, "time_zone": "Mars/Olympus" });
        let path = "/api/v1/strength-sessions/health_connect:lift-1/routine";
        let (status, err) = call(&app, "PUT", path, token(&a), Some(body)).await;
        assert_eq!(
            (status, err["fields"][0]["field"].as_str()),
            (StatusCode::BAD_REQUEST, Some("time_zone")),
            "{kind}"
        );
        assert!(list(&app, &a, "2026-03-02", "2026-03-02").await[0].get("routine").is_none(), "{kind}");
        db.close().await;
    }
}
