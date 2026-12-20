//! The account export and the account delete (`src/account_data.rs`), through the router on SQLite and Postgres, with
//! a temporary files folder. Two invented users with data in every table that holds user data, so each case also
//! checks the other user's data is untouched.

mod common;

use std::collections::BTreeSet;
use std::io::{Cursor, Read};
use std::path::Path;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use common::fit_writer::{Activity, Sample, SessionSpec, sport};
use common::{PASSWORD, TestUser, TwoUsers, call, call_with};
use http_body_util::BodyExt;
use pulse_api::account_data::{Exported, USER_TABLES};
use pulse_api::activity_files;
use pulse_api::app::{AppState, router};
use pulse_api::exercises::Muscle;
use pulse_api::garmin::store as garmin;
use pulse_api::jobs::repo as jobs;
use pulse_api::muscle_calibration;
use pulse_api::secret_box::{SecretKind, ServerKey};
use pulse_api::user_secrets;
use serde_json::{Value, json};
use sqlx::{AnyPool, AssertSqlSafe};
use tower::ServiceExt;

const GARMIN_KEY_A: &str = "invented-garmin-key-a-1111";
const GARMIN_KEY_B: &str = "invented-garmin-key-b-2222";

fn key() -> ServerKey {
    ServerKey::from_bytes([42; 32])
}

/// The router on `pool`, with `files` as the files folder and a server key.
fn app(pool: &AnyPool, files: &Path) -> Router {
    router(AppState {
        db: pool.clone(),
        http: reqwest::Client::new(),
        planner: pulse_api::planner::Planner::new("http://127.0.0.1:9").unwrap(),
        ready_timeout: Duration::from_millis(500),
        files_dir: files.to_path_buf(),
        secret_key: Some(key()),
        garmin: pulse_api::garmin::Garmin::new("http://127.0.0.1:9").unwrap(),
        intervals_url: "http://127.0.0.1:9".into(),
        auth_limiter: pulse_api::auth::limits::AuthLimiter::new(Default::default()),
    })
}

fn fit_file(heart_rate: u8) -> Vec<u8> {
    let samples = (0..20).map(|_| Sample { heart_rate: Some(heart_rate), ..Sample::default() }).collect();
    Activity::new(1_772_416_800, vec![SessionSpec { sport: sport::RUNNING, samples, laps: vec![] }]).encode()
}

/// What [`seed`] stored for a user, to find it again.
struct Seeded {
    fit: Vec<u8>,
    record_id: String,
}

/// Gives `user` a row in every table that holds user data: a health sample, a FIT file (and its raw file), a secret, a
/// job and the job lock, a Garmin activity, day and sync progress, an exercise of their own, a routine using it, a
/// check-in sent with an `Idempotency-Key`, a MacroFactor import and the routine picked for its workout,
/// besides the device and tokens of sign-up.
async fn seed(app: &Router, pool: &AnyPool, files: &Path, user: &TestUser, n: u8, secret: &str) -> Seeded {
    let record_id = format!("invented-weight-{n}");
    let batch = json!({
        "source": "health_connect",
        "samples": [{
            "record_id": record_id, "kind": "weight", "start": "2026-03-02T06:15:00Z", "utc_offset_min": 60,
            "weight": { "kg": 60.0 + f64::from(n) },
        }],
    });
    let (status, result) = call(app, "POST", "/api/v1/health/samples", Some(&user.access_token), Some(batch)).await;
    assert_eq!(status, StatusCode::OK, "{result}");

    let scope = user.scope();
    let fit = fit_file(120 + n);
    activity_files::save(pool, files, &scope, &format!("garmin:{n}"), &fit).await.unwrap();
    user_secrets::put(pool, Some(&key()), &scope, SecretKind::Garmin, secret).await.unwrap();
    jobs::schedule(pool, &scope, "garmin_sync", 4_000_000_000_000).await.unwrap();
    let activity = garmin::GarminActivity {
        garmin_id: i64::from(n),
        type_key: "running".into(),
        sport: "run".into(),
        name: Some(format!("Invented Garmin run {n}")),
        start_at: 1_772_416_800_000,
        utc_offset_min: Some(60),
        local_date: "2026-03-02".into(),
        duration_s: 1800.0,
        distance_m: None,
        avg_hr: Some(140.0),
        max_hr: None,
        avg_power: None,
        max_power: None,
        calories: None,
        fit_file: "stored".into(),
    };
    garmin::save_activity(pool, &scope, &activity, 1).await.unwrap();
    let mut day = pulse_api::garmin::DailyMetrics::empty("2026-03-02".parse().unwrap());
    day.steps = Some(9_000 + i64::from(n));
    day.sleep_seconds = Some(25_000);
    day.sleep_stages = Some(vec![pulse_api::garmin::parse::SleepSpan {
        stage: pulse_api::garmin::parse::SleepLevel::Rem,
        start_at: 1_772_400_000_000,
        end_at: 1_772_401_800_000,
    }]);
    day.sleep_lowest_hr = Some(45 + i64::from(n));
    day.sleep_lowest_hr_at = Some(1_772_401_000_000);
    day.sleep_respiration_avg = Some(14.5);
    day.sleep_awake_count = Some(3);
    garmin::save_day(pool, &scope, &day, 1).await.unwrap();
    garmin::finish_sync(pool, &scope, "2026-01-05", "2026-03-03", 1).await.unwrap();
    assert!(jobs::try_lock(pool, &scope, "test", "garmin_sync", 1_000, 2_000).await.unwrap());

    let token = Some(user.access_token.as_str());
    let exercise = json!({ "name": format!("Invented Sled Push {n}"), "same_as": "back_squat" });
    let (status, created) = call(app, "POST", "/api/v1/exercises", token, Some(exercise)).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let routine = json!({
        "name": format!("Invented Day {n}"), "usual_minutes": 50,
        "exercises": [
            { "name": format!("Invented Sled Push {n}"), "sets": 3, "reps_min": 8, "reps_max": 10 },
            { "name": "Bench Press", "sets": 2, "reps_min": 5, "rir": 1 },
        ],
    });
    let (status, created) = call(app, "POST", "/api/v1/routines", token, Some(routine)).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let check_in = json!({
        "utc_offset_min": 60, "soreness": { "quads": "sore" }, "energy": n, "ill": false,
        "cycle": { "period_flow": "light", "symptoms": ["cramps"] },
    });
    let key = format!("invented-key-{n}");
    let headers = [("Idempotency-Key", key.as_str())];
    let (status, saved) = call_with(app, "PUT", "/api/v1/check-ins/2026-03-02", token, &headers, Some(check_in)).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let routine_id = created["id"].as_str().unwrap().to_owned();
    let (status, imported) = import_export(app, user, n).await;
    assert_eq!(status, StatusCode::OK, "{imported}");
    // The imported workout picked as the routine.
    let pick = json!({ "routine_id": routine_id, "time_zone": "Europe/Paris" });
    let path = "/api/v1/strength-sessions/macrofactor:2026-03-02%231/routine";
    let (status, picked) = call(app, "PUT", path, token, Some(pick)).await;
    assert_eq!(status, StatusCode::OK, "{picked}");

    // Zones: a version, a suggestion and the preferences.
    let zones = json!({
        "effective_from": "2026-03-01", "method": "coggan",
        "thresholds": { "ftp_w": { "value": 200 + i64::from(n), "source": "manual" } },
    });
    let (status, saved) = call(app, "PUT", "/api/v1/zones/power", token, Some(zones)).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let suggestion = pulse_api::zones::repo::NewSuggestion {
        kind: pulse_api::zones::ZoneKind::Power,
        threshold: pulse_api::zones::ThresholdName::FtpW,
        value: 250,
        source: pulse_api::zones::ThresholdSource::Workout,
        detected_on: "2026-03-02".to_owned(),
        basis: [("best_20min_w".to_owned(), 263.0)].into(),
        derived: None,
    };
    pulse_api::zones::repo::suggest(pool, &scope, &suggestion, 2_000).await.unwrap();
    let (status, saved) =
        call(app, "PUT", "/api/v1/zone-preferences", token, Some(json!({ "update_from_garmin": false }))).await;
    assert_eq!(status, StatusCode::OK, "{saved}");

    // Notifications: the settings, one raised and shown on the sign-up device.
    let settings = json!({
        "which_routine": true, "morning_recovery": false, "check_in_reminder": true, "check_in_time": "07:30",
        "garmin": true, "quiet_hours": false, "quiet_from": "22:00", "quiet_to": "06:30",
    });
    let (status, saved) = call(app, "PUT", "/api/v1/notification-settings", token, Some(settings)).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let units = json!({
        "distance": "mi", "weight": "kg", "temperature": "f", "pool": "m", "week_start": "sunday", "clock": "24h",
    });
    let (status, saved) = call(app, "PUT", "/api/v1/settings/units", token, Some(units)).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let calculations = json!({ "sex": "female" });
    let (status, saved) = call(app, "PUT", "/api/v1/settings/calculations", token, Some(calculations)).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let raise = pulse_api::notifications::Raise {
        kind: pulse_api::notifications::Kind::Garmin,
        event_key: "invented-event",
        title: "Invented title",
        body: "Invented body",
        target: None,
    };
    let id = pulse_api::notifications::raise(pool, &scope, &raise, 3_000).await.unwrap().unwrap();
    pulse_api::notifications::delivered(pool, &scope, &user.device_id, &[id], 3_000).await.unwrap();

    // A solved week, as the planner answered it (an invented, empty week).
    let week = pulse_api::solved_weeks::SolvedWeek {
        week_start: "2026-03-02".into(),
        plans: vec![],
        edits: Some(json!({ "keeps": [format!("invented-session-{n}")] })),
        pins: vec![],
        solution: serde_json::from_value(json!({
            "week_start": "2026-03-02", "placements": [], "dropped": [], "fixed": [], "trade_offs": [],
            "decisions": [], "not_kept": {}, "cost": n, "optimal": true, "day_after": null,
        }))
        .unwrap(),
        solved_today: "2026-03-02".into(),
        solved_now: "07:00".into(),
        solved_at: 4_000,
    };
    pulse_api::solved_weeks::save(pool, &scope, &week).await.unwrap();

    // A workout sent to intervals.icu, and the last send's summary.
    {
        use pulse_api::send_workouts::{LastSend, Rows, Sent, repo};
        let day = chrono::NaiveDate::from_ymd_opt(2026, 3, 4).unwrap();
        let sent = Sent {
            key: "2026-03-02/run-1".into(),
            week_start: day - chrono::TimeDelta::days(2),
            session_id: "run-1".into(),
            part: String::new(),
            day,
            event_id: Some(format!("invented-event-{n}")),
            fingerprint: Some("0".repeat(32)),
            sent_at: chrono::DateTime::from_timestamp_millis(4_000),
            updated_at: None,
            error: None,
            failed_at: None,
        };
        repo::DbRows { pool, user: &scope }.save(&sent).await.unwrap();
        let last = LastSend {
            at: chrono::DateTime::from_timestamp_millis(4_000).unwrap(),
            workouts: 1,
            sent: 1,
            error: None,
            first: day,
            last: day + chrono::TimeDelta::days(6),
        };
        repo::set_last_send(pool, &scope, &last).await.unwrap();
    }

    // A training plan and the planning settings, through the endpoints.
    let plan = json!({
        "name": format!("Invented runs {n}"), "sport": "run", "goal_type": "habit", "start_date": "2026-03-02",
        "goal": { "sessions_per_week": 3 },
    });
    let (status, body) = call(app, "POST", "/api/v1/plans?time_zone=Europe/Paris", token, Some(plan)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let settings = json!({ "settings": { "rest_days": [n] } });
    let (status, body) = call(app, "PUT", "/api/v1/planning-settings", token, Some(settings)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // A half-life the muscle model learned from a soreness check-in.
    let learned = muscle_calibration::Adjustment {
        factor: 1.0 + f64::from(n) / 10.0,
        raised_on: chrono::NaiveDate::from_ymd_opt(2026, 3, 2).unwrap(),
    };
    muscle_calibration::save(pool, &scope, Muscle::Quads, &learned, 5_000).await.unwrap();
    Seeded { fit, record_id }
}

/// Imports an invented MacroFactor export for `user`: a day of nutrition, a workout of squats and the leg sets from
/// the Muscle Groups sheet, so every import table gets a row.
async fn import_export(app: &Router, user: &TestUser, n: u8) -> (StatusCode, Value) {
    use base64::Engine;
    let sheets: Vec<(&str, Vec<Vec<common::xlsx::Cell>>)> = {
        use common::xlsx::Cell::{Num, Text};
        vec![
            (
                "Quick Export",
                vec![
                    vec![Text("Date"), Text("Calories (kcal)"), Text("Weight (kg)")],
                    vec![Text("2026-03-02"), Num(2400.0 + f64::from(n)), Num(60.0 + f64::from(n))],
                ],
            ),
            (
                "Workout Log",
                vec![
                    vec![
                        Text("Date"),
                        Text("Workout"),
                        Text("Exercise"),
                        Text("Set Type"),
                        Text("Weight (kg)"),
                        Text("Reps"),
                    ],
                    vec![
                        Text("2026-03-02"),
                        Text("Invented Legs"),
                        Text("Back Squat"),
                        Text("Standard"),
                        Num(80.0),
                        Num(5.0),
                    ],
                ],
            ),
            ("Muscle Groups - Sets", vec![vec![Text("Date"), Text("Quads")], vec![Text("2026-03-02"), Num(3.0)]]),
        ]
    };
    let file = base64::engine::general_purpose::STANDARD.encode(common::xlsx::workbook(&sheets));
    let body = json!({ "time_zone": "Europe/Paris", "file_base64": file });
    call(app, "POST", "/api/v1/imports/macrofactor", Some(&user.access_token), Some(body)).await
}

/// The tables of the live schema with a `user_id` column.
async fn tables_with_user_id(pool: &AnyPool, kind: &str) -> BTreeSet<String> {
    let sql = if kind == "postgres" {
        "SELECT CAST(table_name AS TEXT) AS name FROM information_schema.columns
         WHERE table_schema = current_schema() AND column_name = 'user_id'"
    } else {
        "SELECT m.name AS name FROM sqlite_master m JOIN pragma_table_info(m.name) p
         WHERE m.type = 'table' AND p.name = 'user_id'"
    };
    sqlx::query_scalar::<_, String>(sql).fetch_all(pool).await.unwrap().into_iter().collect()
}

/// How many rows of `user_id` each table of [`USER_TABLES`] holds, and `users` too.
async fn row_counts(pool: &AnyPool, user_id: &str) -> Vec<(&'static str, i64)> {
    let mut counts = Vec::new();
    for (table, _) in USER_TABLES {
        // `table` is a constant of the crate, never input.
        let sql = format!("SELECT count(*) FROM {table} WHERE user_id = $1");
        let n: i64 = sqlx::query_scalar(AssertSqlSafe(sql)).bind(user_id).fetch_one(pool).await.unwrap();
        counts.push((*table, n));
    }
    let n: i64 =
        sqlx::query_scalar("SELECT count(*) FROM users WHERE id = $1").bind(user_id).fetch_one(pool).await.unwrap();
    counts.push(("users", n));
    counts
}

/// Every regular file under `dir`, relative to it.
fn files_under(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                out.push(path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// `GET /api/v1/me/export` as `user`: the status, the headers and the body's bytes.
async fn export(app: &Router, token: &str) -> (StatusCode, HeaderMap, Vec<u8>) {
    let req = Request::builder()
        .method("GET")
        .uri("/api/v1/me/export")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let (status, headers) = (res.status(), res.headers().clone());
    let bytes = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    (status, headers, bytes)
}

/// The archive's entries, by name.
fn unzip(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("a zip archive");
    let mut entries = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).unwrap();
        let mut content = Vec::new();
        entry.read_to_end(&mut content).unwrap();
        entries.push((entry.name().unwrap().to_string(), content));
    }
    entries.sort();
    entries
}

async fn delete(app: &Router, user: &TestUser, password: &str) -> (StatusCode, Value) {
    call(app, "POST", "/api/v1/me/delete", Some(&user.access_token), Some(json!({ "password": password }))).await
}

#[tokio::test]
async fn every_table_with_a_user_id_is_in_user_tables() {
    for test_db in common::databases().await {
        let live = tables_with_user_id(&test_db.pool, test_db.kind).await;
        let listed: BTreeSet<String> = USER_TABLES.iter().map(|(t, _)| (*t).to_owned()).collect();
        assert_eq!(
            live, listed,
            "{}: every table with user_id joins account_data::USER_TABLES, the delete and the export",
            test_db.kind
        );
        for (table, exported) in USER_TABLES {
            if let Exported::No(why) = exported {
                assert!(!why.trim().is_empty(), "{table}: say why the export leaves it out");
            }
        }
        test_db.close().await;
    }
}

#[tokio::test]
async fn the_export_holds_the_users_own_rows_and_files_and_no_secret() {
    for test_db in common::databases().await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let files = tempfile::tempdir().unwrap();
        let app = app(pool, files.path());
        let TwoUsers { a, b } = common::two_users(&app).await;
        let seeded_a = seed(&app, pool, files.path(), &a, 1, GARMIN_KEY_A).await;
        let seeded_b = seed(&app, pool, files.path(), &b, 2, GARMIN_KEY_B).await;

        let (status, headers, bytes) = export(&app, &b.access_token).await;
        assert_eq!(status, StatusCode::OK, "{kind}");
        assert_eq!(headers[header::CONTENT_TYPE], "application/zip", "{kind}");
        assert_eq!(headers[header::CONTENT_LENGTH].to_str().unwrap(), bytes.len().to_string(), "{kind}");
        let disposition = headers[header::CONTENT_DISPOSITION].to_str().unwrap();
        assert!(disposition.starts_with("attachment; filename=\"pulse-export-"), "{kind}: {disposition}");

        let entries = unzip(&bytes);
        let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names.len(), 2, "{kind}: {names:?}");
        assert_eq!(names[1], "pulse-export.json", "{kind}");
        assert!(names[0].starts_with("fit/") && names[0].ends_with(".fit"), "{kind}: {names:?}");
        assert_eq!(entries[0].1, seeded_b.fit, "{kind}: the raw FIT file, as stored");

        let json: Value = serde_json::from_slice(&entries[1].1).unwrap();
        assert_eq!((&json["format"], &json["version"]), (&json!("pulse-export"), &json!(1)), "{kind}");
        assert_eq!(json["account"], b.account, "{kind}");
        assert_eq!(json["devices"].as_array().unwrap().len(), 1, "{kind}");
        assert_eq!(json["devices"][0]["id"], json!(b.device_id), "{kind}");
        assert_eq!(json["invites"], json!([]), "{kind}: a member creates no invites");
        let activities = json["activity_files"].as_array().unwrap();
        assert_eq!(activities.len(), 1, "{kind}");
        assert_eq!(activities[0]["activity_id"], json!("garmin:2"), "{kind}");
        assert_eq!(activities[0]["file"], json!(names[0]), "{kind}");
        let samples = json["health_samples"].as_array().unwrap();
        assert_eq!(samples.len(), 1, "{kind}");
        assert_eq!(samples[0]["record_id"], json!(seeded_b.record_id), "{kind}");
        assert_eq!(samples[0]["data"], json!({ "kg": 62.0 }), "{kind}");
        assert_eq!(samples[0]["local_date"], json!("2026-03-02"), "{kind}");
        let exercises = json["custom_exercises"].as_array().unwrap();
        assert_eq!(exercises.len(), 1, "{kind}");
        assert_eq!(exercises[0]["name"], json!("Invented Sled Push 2"), "{kind}");
        assert_eq!(exercises[0]["same_as"], json!("back_squat"), "{kind}");
        let routines = json["routines"].as_array().unwrap();
        assert_eq!(routines.len(), 1, "{kind}");
        assert_eq!(routines[0]["name"], json!("Invented Day 2"), "{kind}");
        let names: Vec<&str> =
            routines[0]["exercises"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Invented Sled Push 2", "Bench Press"], "{kind}: the exercises in order");
        assert!(routines[0]["exercises"][0].get("rir").is_none(), "{kind}: the default left out");
        assert_eq!(routines[0]["exercises"][1]["rir"], json!(1), "{kind}: its own reps in reserve");
        let check_ins = json["check_ins"].as_array().unwrap();
        assert_eq!(check_ins.len(), 1, "{kind}");
        assert_eq!(check_ins[0]["local_date"], json!("2026-03-02"), "{kind}");
        assert_eq!(check_ins[0]["energy"], json!(2), "{kind}");
        assert_eq!(check_ins[0]["soreness"], json!({ "quads": "sore" }), "{kind}");
        assert_eq!(check_ins[0]["cycle"]["period_flow"], json!("light"), "{kind}");
        let garmin_activities = json["garmin_activities"].as_array().unwrap();
        assert_eq!(garmin_activities.len(), 1, "{kind}");
        assert_eq!(garmin_activities[0]["name"], json!("Invented Garmin run 2"), "{kind}");
        assert_eq!(
            json["garmin_days"],
            json!([{
                "local_date": "2026-03-02", "steps": 9_002, "sleep_seconds": 25_000,
                "sleep_stages": [{ "stage": "rem", "start": "2026-03-01T21:20:00Z", "end": "2026-03-01T21:50:00Z" }],
                "sleep_lowest_hr": 47, "sleep_lowest_hr_at": "2026-03-01T21:36:40Z", "sleep_respiration_avg": 14.5,
                "sleep_awake_count": 3,
            }]),
            "{kind}"
        );
        let imports = &json["macrofactor_imports"];
        assert_eq!(imports["last_import"]["workouts"], json!(1), "{kind}: {imports}");
        assert_eq!(imports["nutrition_days"][0]["values"]["weight_kg"], json!(62.0), "{kind}: {imports}");
        assert_eq!(imports["workouts"][0]["name"], json!("Invented Legs"), "{kind}");
        assert_eq!(imports["workouts"][0]["sets"][0]["exercise"], json!("Back Squat"), "{kind}");
        assert_eq!(imports["leg_days"][0]["leg_sets"], json!(3.0), "{kind}");
        let versions = json["zone_versions"].as_array().unwrap();
        assert_eq!(versions.len(), 1, "{kind}");
        assert_eq!(versions[0]["thresholds"]["ftp_w"]["value"], json!(202), "{kind}");
        let suggestions = json["zone_suggestions"].as_array().unwrap();
        assert_eq!(suggestions.len(), 1, "{kind}");
        assert_eq!(
            (&suggestions[0]["value"], &suggestions[0]["status"], &suggestions[0]["basis"]),
            (&json!(250), &json!("pending"), &json!({ "best_20min_w": 263.0 })),
            "{kind}"
        );
        assert_eq!(json["zone_preferences"]["update_from_garmin"], json!(false), "{kind}");
        assert_eq!(json["notification_settings"]["morning_recovery"], json!(false), "{kind}");
        assert_eq!(
            (
                &json["unit_settings"]["distance"],
                &json["unit_settings"]["week_start"],
                &json["unit_settings"]["sex_for_calculations"]
            ),
            (&json!("mi"), &json!("sunday"), &json!("female")),
            "{kind}"
        );
        let weeks = json["solved_weeks"].as_array().unwrap();
        assert_eq!(weeks.len(), 1, "{kind}");
        assert_eq!(
            (&weeks[0]["week_start"], &weeks[0]["edits"]["keeps"][0], &weeks[0]["solution"]["cost"]),
            (&json!("2026-03-02"), &json!("invented-session-2"), &json!(2)),
            "{kind}"
        );
        assert_eq!(weeks[0]["solved_at"], json!("1970-01-01T00:00:04Z"), "{kind}");
        let plans = json["plans"].as_array().unwrap();
        assert_eq!(plans.len(), 1, "{kind}");
        assert_eq!(
            (&plans[0]["name"], &plans[0]["goal"]["sessions_per_week"], &plans[0]["priority"]),
            (&json!("Invented runs 2"), &json!(3), &json!("primary")),
            "{kind}"
        );
        assert_eq!(
            (&json["planning_settings"]["settings"], &json["planning_settings"]["time_zone"]),
            (&json!({ "rest_days": [2] }), &json!("Europe/Paris")),
            "{kind}"
        );
        assert_eq!(
            json["muscle_half_lives"],
            json!([{ "muscle": "quads", "factor": 1.2, "raised_on": "2026-03-02", "updated_at": "1970-01-01T00:00:05Z" }]),
            "{kind}: only the user's own"
        );
        assert_eq!(json.get("notifications"), None, "{kind}");
        let links = json["strength_links"].as_array().unwrap();
        assert_eq!(links.len(), 1, "{kind}");
        assert_eq!(
            (&links[0]["source"], &links[0]["source_id"], &links[0]["routine_id"]),
            (&json!("macrofactor"), &json!("2026-03-02#1"), &routines[0]["id"]),
            "{kind}"
        );

        // Nothing of A's, and no secret: not the key nor its last 4, no password hash, no token.
        let text = String::from_utf8_lossy(&entries[1].1);
        for absent in [
            a.email.as_str(),
            a.user_id.as_str(),
            seeded_a.record_id.as_str(),
            GARMIN_KEY_B,
            "2222",
            "$argon2",
            b.access_token.as_str(),
            b.refresh_token.as_str(),
            "garmin_sync",
            "Invented Day 1",
            "Invented Garmin run 1",
            "history_from",
            "synced_through",
            "invented-key-2",
        ] {
            assert!(!text.contains(absent), "{kind}: the export holds {absent:?}");
        }

        // The admin's export lists the invite they created for B; B's export didn't.
        let (_, _, bytes) = export(&app, &a.access_token).await;
        let entries = unzip(&bytes);
        let json: Value = serde_json::from_slice(&entries.last().unwrap().1).unwrap();
        assert_eq!(json["account"], a.account, "{kind}");
        assert_eq!(json["invites"].as_array().unwrap().len(), 1, "{kind}");
        assert!(json["invites"][0]["used_at"].is_string(), "{kind}");
        assert_eq!(entries[0].1, seeded_a.fit, "{kind}");

        // A raw file gone from the disk is listed without its file rather than failing the export.
        std::fs::remove_dir_all(files.path().join(&b.user_id)).unwrap();
        let (status, _, bytes) = export(&app, &b.access_token).await;
        assert_eq!(status, StatusCode::OK, "{kind}");
        let entries = unzip(&bytes);
        assert_eq!(entries.len(), 1, "{kind}");
        let json: Value = serde_json::from_slice(&entries[0].1).unwrap();
        assert!(json["activity_files"][0].get("file").is_none(), "{kind}");

        let (status, _) = call(&app, "GET", "/api/v1/me/export", None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn deleting_an_account_removes_every_row_and_file_of_the_user_only() {
    for test_db in common::databases().await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let files = tempfile::tempdir().unwrap();
        let app = app(pool, files.path());
        let TwoUsers { a, b } = common::two_users(&app).await;
        seed(&app, pool, files.path(), &a, 1, GARMIN_KEY_A).await;
        seed(&app, pool, files.path(), &b, 2, GARMIN_KEY_B).await;
        let before_a = row_counts(pool, &a.user_id).await;
        assert!(before_a.iter().all(|(_, n)| *n > 0), "{kind}: the seed reaches every table: {before_a:?}");
        assert!(row_counts(pool, &b.user_id).await.iter().all(|(_, n)| *n > 0), "{kind}");

        let (status, body) = delete(&app, &b, PASSWORD).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{kind}: {body}");

        // Every row and file of B's is gone; A's are as they were.
        let after_b = row_counts(pool, &b.user_id).await;
        assert!(after_b.iter().all(|(_, n)| *n == 0), "{kind}: B's rows remain: {after_b:?}");
        assert_eq!(row_counts(pool, &a.user_id).await, before_a, "{kind}");
        let left = files_under(files.path());
        assert!(left.iter().all(|f| f.starts_with(&format!("{}/", a.user_id))), "{kind}: {left:?}");
        assert!(!left.is_empty(), "{kind}: A's files remain");
        let invite_user: Option<String> =
            sqlx::query_scalar("SELECT used_by FROM invites").fetch_one(pool).await.unwrap();
        assert_eq!(invite_user, None, "{kind}: the invite B used no longer names B");

        // B is signed out everywhere, and the email is free for a new account.
        let (status, _) = call(&app, "GET", "/api/v1/me", Some(&b.access_token), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{kind}");
        let refresh = json!({ "refresh_token": b.refresh_token });
        let (status, _) = call(&app, "POST", "/api/v1/auth/refresh", None, Some(refresh)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{kind}");
        let code = common::invite(&app, &a.access_token).await;
        common::sign_up(&app, &b.email, Some(&code)).await;
        test_db.close().await;
    }
}

#[tokio::test]
async fn the_admin_leaves_only_as_the_last_account() {
    for test_db in common::databases().await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let files = tempfile::tempdir().unwrap();
        let app = app(pool, files.path());
        let TwoUsers { a, b } = common::two_users(&app).await;
        seed(&app, pool, files.path(), &a, 1, GARMIN_KEY_A).await;
        let before = row_counts(pool, &a.user_id).await;

        let (status, err) = delete(&app, &a, PASSWORD).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::CONFLICT, Some("admin_has_members")), "{kind}");
        assert_eq!(row_counts(pool, &a.user_id).await, before, "{kind}: nothing was deleted");
        assert!(!files_under(files.path()).is_empty(), "{kind}: no file was deleted");

        let (status, _) = delete(&app, &b, PASSWORD).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{kind}");
        let (status, _) = delete(&app, &a, PASSWORD).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{kind}");

        // An empty server again: every table is empty, and the next account becomes the admin.
        for table in USER_TABLES.iter().map(|(t, _)| *t).chain(["users", "invites", "server_settings"]) {
            let sql = format!("SELECT count(*) FROM {table}");
            let n: i64 = sqlx::query_scalar(AssertSqlSafe(sql)).fetch_one(pool).await.unwrap();
            assert_eq!(n, 0, "{kind}: {table}");
        }
        assert!(files_under(files.path()).is_empty(), "{kind}");
        let (_, server) = call(&app, "GET", "/api/v1/server", None, None).await;
        assert_eq!(server["setup_required"], json!(true), "{kind}");
        let session = common::sign_up(&app, "new-admin@example.com", None).await;
        assert_eq!(session["account"]["is_admin"], json!(true), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn the_delete_needs_the_accounts_password() {
    for test_db in common::databases().await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let files = tempfile::tempdir().unwrap();
        let app = app(pool, files.path());
        let TwoUsers { a: _, b } = common::two_users(&app).await;
        seed(&app, pool, files.path(), &b, 2, GARMIN_KEY_B).await;
        let before = row_counts(pool, &b.user_id).await;

        let (status, err) = delete(&app, &b, "not-the-password").await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::FORBIDDEN, Some("invalid_credentials")), "{kind}");
        let (status, err) = delete(&app, &b, "").await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::BAD_REQUEST, Some("invalid_request")), "{kind}");
        let (status, err) = call(&app, "POST", "/api/v1/me/delete", None, Some(json!({ "password": PASSWORD }))).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::UNAUTHORIZED, Some("unauthorized")), "{kind}");

        assert_eq!(row_counts(pool, &b.user_id).await, before, "{kind}: nothing was deleted");
        let (status, _) = call(&app, "GET", "/api/v1/me", Some(&b.access_token), None).await;
        assert_eq!(status, StatusCode::OK, "{kind}");
        test_db.close().await;
    }
}
