//! `src/fit_workout.rs` against the golden cases tri-planner's `fit_workout.py` gave (`contracts/fixtures/fit_workout`):
//! every FIT workout file byte for byte, and every file name. A function folder without a runner here fails the test,
//! so none is skipped. The files are also read back with `fitparser`, as a watch would read them.

mod common;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, NaiveDate, Utc};
use common::fixtures::{self, Case};
use pulse_api::fit_workout;
use pulse_api::watch_workouts::{Settings, WatchWorkout};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

const MODULE: &str = "fit_workout";

fn arg<T: DeserializeOwned>(input: &Value, name: &str) -> T {
    serde_json::from_value(input[name].clone()).unwrap_or_else(|e| panic!("input `{name}`: {e}"))
}

fn file(input: &Value) -> Vec<u8> {
    let w: WatchWorkout = arg(input, "workout");
    let settings: Settings = arg(input, "settings");
    let created: DateTime<Utc> = arg(input, "created");
    fit_workout::fit_file(&w, &settings, created)
}

fn run(function: &str, case: &Case) -> Value {
    let input = &case.input;
    match function {
        "fit_file" => json!(STANDARD.encode(file(input))),
        "file_name" => {
            let w: WatchWorkout = arg(input, "workout");
            let day: NaiveDate = arg(input, "day");
            json!(fit_workout::file_name(&w, day))
        }
        other => panic!("no runner for `{other}`: add one to tests/fit_workout.rs"),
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

#[test]
fn every_file_reads_back_as_a_workout() {
    for case in fixtures::cases(MODULE, "fit_file") {
        let bytes = file(&case.input);
        let records = fitparser::from_bytes(&bytes).unwrap_or_else(|e| panic!("{}: {e}", case.name));
        let kinds: Vec<String> = records.iter().map(|r| r.kind().to_string()).collect();
        assert_eq!(kinds[..2], ["file_id".to_owned(), "workout".to_owned()], "{}", case.name);
        assert!(kinds[2..].iter().all(|k| k == "workout_step"), "{}: {kinds:?}", case.name);
    }
}
