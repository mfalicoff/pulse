//! `src/macrofactor.rs` against the golden cases tri-planner's `macrofactor.py` gave (`contracts/fixtures/macrofactor`).
//! Every case of every function must match; a function folder without a runner here fails the test, so none is
//! skipped. `save` runs through the repository on SQLite, and on Postgres when `PULSE_TEST_POSTGRES_URL` is set, one
//! invented user per case. An import with workouts asks for the adaptation rules (`plan_adapt`).

mod common;

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, NaiveDate, Utc};
use common::fixtures::{self, Case};
use pulse_api::macrofactor::{self, Export, ImportRejected, LegDay, LegDayRow, Session, Stored, Zone};
use pulse_api::scope::UserScope;
use serde_json::{Value, json};
use sqlx::AnyPool;

/// The float tolerance `contracts/fixtures/macrofactor/README.md` states: absolute 1e-9.
const TOLERANCE: f64 = 1e-9;
const MODULE: &str = "macrofactor";

fn file(input: &Value) -> Vec<u8> {
    STANDARD.decode(input["file_base64"].as_str().expect("file_base64")).expect("standard base64")
}

fn day(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

fn instant(at: DateTime<Utc>) -> String {
    at.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn leg(l: &LegDay) -> Value {
    json!({ "leg_sets": l.leg_sets, "leg_volume_kg": l.leg_volume_kg, "source": l.source })
}

/// An export as the Python's fixture writes it.
fn export_json(e: &Export) -> Value {
    let nutrition = e
        .nutrition
        .as_ref()
        .map(|n| n.iter().map(|(d, values)| (day(*d), json!(values))).collect::<serde_json::Map<String, Value>>());
    let workouts = e.workouts.as_ref().map(|ws| {
        ws.iter()
            .map(|w| {
                let sets: Vec<Value> = w
                    .sets
                    .iter()
                    .map(|s| {
                        json!({
                            "exercise": s.exercise, "set_type": s.set_type, "weight_kg": s.weight_kg, "reps": s.reps,
                            "rir": s.rir, "warmup": s.warmup(), "legs": s.legs(),
                        })
                    })
                    .collect();
                json!({
                    "day": day(w.day), "name": w.name, "duration_s": w.duration_s,
                    "working_sets": w.working_sets().count(), "volume_kg": w.volume_kg(), "sets": sets,
                })
            })
            .collect::<Vec<_>>()
    });
    let legs: serde_json::Map<String, Value> = e.legs.iter().map(|(d, l)| (day(*d), leg(l))).collect();
    json!({
        "source": e.source, "first": day(e.first), "last": day(e.last),
        "nutrition": nutrition, "workouts": workouts, "legs": legs,
    })
}

fn read(result: Result<Export, ImportRejected>) -> Value {
    match result {
        Ok(export) => export_json(&export),
        Err(rejected) => json!({ "error": rejected.code() }),
    }
}

/// What the store holds after a `save` case, as the Python's fixture writes it.
fn stored_json(stored: &Stored, last: &macrofactor::LastImport, now: DateTime<Utc>) -> Value {
    let nutrition: Vec<Value> = stored
        .nutrition_days
        .iter()
        .map(|d| {
            json!({
                "source": d.source, "day": d.local_date, "calories_kcal": d.calories_kcal,
                "carbohydrate_g": d.carbohydrate_g, "protein_g": d.protein_g, "fat_g": d.fat_g,
                "weight_kg": d.weight_kg, "expenditure_kcal": d.expenditure_kcal,
                "trend_weight_kg": d.trend_weight_kg, "steps": d.steps,
            })
        })
        .collect();
    let activities: Vec<Value> = stored
        .workouts
        .iter()
        .map(|w| {
            json!({
                "source": w.source, "source_id": w.workout_id, "sport": macrofactor::SPORT,
                "type_key": macrofactor::TYPE_KEY, "name": w.name,
                "start": instant(DateTime::from_timestamp_millis(w.start_at).unwrap()),
                "duration_s": w.duration_s, "utc_offset_min": w.utc_offset_min,
            })
        })
        .collect();
    let sets: Vec<Value> = stored
        .sets
        .iter()
        .map(|s| {
            json!({
                "source": s.source, "workout_id": s.workout_id, "position": s.position, "exercise": s.exercise,
                "set_type": s.set_type, "warmup": s.warmup != 0, "weight_kg": s.weight_kg, "reps": s.reps,
                "rir": s.rir,
            })
        })
        .collect();
    let days: Vec<Value> = stored
        .leg_days
        .iter()
        .map(|l| {
            json!({ "source": l.source, "day": l.local_date, "leg_sets": l.leg_sets, "leg_volume_kg": l.leg_volume_kg })
        })
        .collect();
    json!({
        "last_import": {
            "at": instant(DateTime::from_timestamp_millis(last.imported_at).unwrap()),
            "source": last.source, "first": last.first_date, "last": last.last_date,
            "workouts": last.workouts, "days": last.days, "skipped": last.skipped,
            // `now` is in UTC in the fixtures, so the summary's date is the UTC one.
            "text": last.text(now.date_naive()),
        },
        "nutrition_days": nutrition,
        "activities": activities,
        "strength_sets": sets,
        "strength_days": days,
    })
}

async fn save(pool: &AnyPool, user: &UserScope, input: &Value) -> Value {
    let zone = Zone::get(input["time_zone"].as_str().unwrap()).expect("an IANA zone");
    let now: DateTime<Utc> = input["now"].as_str().unwrap().parse().expect("an instant");
    let today: Option<NaiveDate> = input["today"].as_str().map(|t| t.parse().expect("a date"));
    let ms = now.timestamp_millis();
    for earlier in input["earlier"].as_array().unwrap() {
        let data = STANDARD.decode(earlier.as_str().unwrap()).unwrap();
        let export = match macrofactor::read_file(&data) {
            Ok(export) => export,
            Err(rejected) => return json!({ "error": rejected.code() }),
        };
        macrofactor::save(pool, user, &export, &zone, ms, None).await.unwrap();
    }
    let export = match macrofactor::read_file(&file(input)) {
        Ok(export) => export,
        Err(rejected) => return json!({ "error": rejected.code() }),
    };
    let last = macrofactor::save(pool, user, &export, &zone, ms, today).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let stored = macrofactor::stored(&mut conn, user).await.unwrap();
    assert_eq!(stored.last_import.as_ref(), Some(&last), "the summary is stored");
    stored_json(&stored, &last, now)
}

fn leg_days(input: &Value) -> Value {
    let rows: Vec<LegDayRow> = input["strength_days"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| LegDayRow {
            source: r["source"].as_str().unwrap().to_owned(),
            local_date: r["day"].as_str().unwrap().to_owned(),
            leg_sets: r["leg_sets"].as_f64().unwrap(),
            leg_volume_kg: r["leg_volume_kg"].as_f64(),
        })
        .collect();
    let days: BTreeMap<NaiveDate, LegDay> = macrofactor::leg_days(&rows);
    Value::Object(days.iter().map(|(d, l)| (day(*d), leg(l))).collect())
}

fn without_duplicates(input: &Value) -> Value {
    let zone = Zone::get(input["time_zone"].as_str().unwrap()).unwrap();
    let sessions: Vec<Session> = input["activities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| Session {
            source: a["source"].as_str().unwrap().to_owned(),
            source_id: a["source_id"].as_str().unwrap().to_owned(),
            sport: a["sport"].as_str().unwrap().to_owned(),
            start: a["start"].as_str().unwrap().parse().unwrap(),
            utc_offset_min: a["utc_offset_min"].as_i64(),
        })
        .collect();
    let kept = macrofactor::without_duplicates(&sessions, &zone);
    Value::Array(kept.iter().map(|s| json!({ "source": s.source, "source_id": s.source_id })).collect())
}

fn check(case: &Case, actual: &Value, label: &str) -> Option<String> {
    fixtures::difference(actual, &case.output, TOLERANCE).map(|d| format!("{label}{}: {d}", case.name))
}

#[tokio::test]
async fn every_fixture_matches_the_python() {
    let functions = fixtures::functions(MODULE);
    let save_cases = fixtures::cases(MODULE, "save");
    let ids: Vec<String> = (0..save_cases.len()).map(|i| format!("invented-user-{i}")).collect();
    let id_refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    let dbs = common::databases_with_users(&id_refs).await;

    let mut failures = Vec::new();
    let mut ran = 0;
    for function in &functions {
        for case in fixtures::cases(MODULE, function) {
            let actual = match function.as_str() {
                "read_export" => read(macrofactor::read_export(&file(&case.input))),
                "read_csv" => read(macrofactor::read_csv(&file(&case.input))),
                "read_file" => read(macrofactor::read_file(&file(&case.input))),
                "leg_days" => leg_days(&case.input),
                "without_duplicates" => without_duplicates(&case.input),
                "save" => continue,
                other => panic!("no runner for the fixture function `{other}`"),
            };
            ran += 1;
            failures.extend(check(&case, &actual, ""));
        }
    }
    for db in &dbs {
        for (case, id) in save_cases.iter().zip(&ids) {
            let actual = save(&db.pool, &UserScope::system(id.clone()), &case.input).await;
            ran += 1;
            failures.extend(check(case, &actual, &format!("{}: ", db.kind)));
        }
    }
    for db in dbs {
        db.close().await;
    }
    assert!(ran > 0, "no fixtures ran");
    assert!(failures.is_empty(), "{} of {ran} cases differ:\n{}", failures.len(), failures.join("\n"));
}

#[tokio::test]
async fn an_import_with_workouts_asks_for_the_adaptation_rules() {
    for db in common::databases().await {
        let kind = db.kind;
        let app = common::app(&db.pool);
        let session = common::sign_up(&app, "imports@example.com", None).await;
        let token = common::text(&session, "access_token");
        let scope = UserScope::system(common::text(&session["account"], "id"));
        let requested = || async {
            let now = pulse_api::db::now_ms();
            let states = pulse_api::jobs::repo::states(&db.pool, &scope, now).await.unwrap();
            states.iter().any(|j| j.kind == pulse_api::plans::adapt::KIND && j.next_run_at <= now)
        };
        assert!(!requested().await, "{kind}");
        let csv = "Date;Exercise name;Sets;Repetitions;Weight (kg);Workout name;Minutes\n\
                   2026-03-06;Bench Press;2;8;60;Invented Bench Day;40\n";
        let import = json!({ "time_zone": "Europe/Paris", "file_base64": STANDARD.encode(csv) });
        let (status, body) =
            common::call(&app, "POST", "/api/v1/imports/macrofactor", Some(&token), Some(import)).await;
        assert_eq!(status, axum::http::StatusCode::OK, "{kind}: {body}");
        assert_eq!(body["workouts"], 1, "{kind}: {body}");
        assert!(requested().await, "{kind}");
        db.close().await;
    }
}
