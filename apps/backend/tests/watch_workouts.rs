//! `src/watch_workouts.rs` (with the workout library it reads, `src/workout_library.rs`) against the golden cases
//! tri-planner's `watch_workouts.py` gave (`contracts/fixtures/watch_workouts`). Every case of every function must
//! match exactly; a function folder without a runner here fails the test, so none is skipped.

mod common;

use common::fixtures::{self, Case};
use pulse_api::nutrition;
use pulse_api::watch_workouts::{self, Goal, RaceEffort, Session, Settings, WatchWorkout};
use pulse_api::workout_library::{Sport, Target};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

const MODULE: &str = "watch_workouts";

fn arg<T: DeserializeOwned>(input: &Value, name: &str) -> T {
    serde_json::from_value(input[name].clone()).unwrap_or_else(|e| panic!("input `{name}`: {e}"))
}

fn settings(input: &Value) -> Settings {
    arg(input, "settings")
}

fn effort(input: &Value) -> RaceEffort {
    arg(input, "effort")
}

fn target(v: &Value) -> Option<Target> {
    if v.is_null() {
        return None;
    }
    let ftp = v["ftp"].as_array().map(|a| (a[0].as_f64().unwrap(), a[1].as_f64().unwrap()));
    Some(Target {
        low: u8::try_from(v["low"].as_u64().unwrap()).unwrap(),
        high: u8::try_from(v["high"].as_u64().unwrap()).unwrap(),
        ftp,
        race: v["race"].as_bool().unwrap_or(false),
    })
}

/// A workout as the fixtures write it: its fields and its total `seconds`.
pub fn workout_json(w: &WatchWorkout) -> Value {
    let mut out = serde_json::to_value(w).unwrap();
    out["seconds"] = json!(w.seconds());
    out
}

fn run(function: &str, case: &Case) -> Value {
    let input = &case.input;
    match function {
        "goal" => {
            let sport: Sport = arg(input, "sport");
            let g = watch_workouts::goal(sport, target(&input["target"]).as_ref(), &settings(input), &effort(input));
            serde_json::to_value(g).unwrap()
        }
        "for_session" => {
            let session: Session = arg(input, "session");
            let minutes: i64 = arg(input, "minutes");
            let fuel_settings: nutrition::Settings = arg(input, "settings");
            let fuelling = (!input["fuelling"].is_null()).then(|| {
                let f = &input["fuelling"];
                nutrition::session_fuelling(
                    f["minutes"].as_i64().unwrap(),
                    f["weight_kg"].as_f64(),
                    Some(&fuel_settings),
                    f["hot"].as_bool().unwrap_or(false),
                )
            });
            let out =
                watch_workouts::for_session(&session, minutes, &settings(input), &effort(input), fuelling.as_ref());
            Value::Array(out.iter().map(workout_json).collect())
        }
        "intervals_text" => {
            let w: WatchWorkout = arg(input, "workout");
            json!(watch_workouts::intervals_text(&w, &settings(input)))
        }
        "target_words" => {
            let sport: Sport = arg(input, "sport");
            let g: Goal = arg(input, "goal");
            json!(watch_workouts::target_words(sport, &g, &settings(input)))
        }
        other => panic!("no runner for `{other}`: add one to tests/watch_workouts.rs"),
    }
}

#[test]
fn every_case_matches_the_python() {
    let mut failures = Vec::new();
    let mut count = 0;
    for function in fixtures::functions(MODULE) {
        for case in fixtures::cases(MODULE, &function) {
            count += 1;
            let actual = run(&function, &case);
            if let Some(diff) = fixtures::difference(&actual, &case.output, 0.0) {
                failures.push(format!("{}: {diff}", case.name));
            }
        }
    }
    assert!(count > 0, "no cases found");
    assert!(failures.is_empty(), "{} of {count} cases differ:\n{}", failures.len(), failures.join("\n"));
}
