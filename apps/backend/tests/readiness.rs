//! `src/readiness.rs` against the golden cases tri-planner's `readiness.py` gave (`contracts/fixtures/readiness`).
//! Every case of every function must match; a function folder without a runner here fails the test, so none is
//! skipped.

mod common;

use std::collections::BTreeMap;

use chrono::NaiveDate;
use common::fixtures::{self, Case};
use pulse_api::readiness::{self, HealthDay, Thresholds};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// The float tolerance `contracts/fixtures/readiness/README.md` states: absolute 1e-9.
const TOLERANCE: f64 = 1e-9;

fn arg<T: DeserializeOwned>(input: &Value, name: &str) -> T {
    serde_json::from_value(input[name].clone()).unwrap_or_else(|e| panic!("input `{name}`: {e}"))
}

fn date(text: &str) -> NaiveDate {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap_or_else(|e| panic!("date `{text}`: {e}"))
}

/// A health day as the fixtures write it: fields a source didn't send are missing or `null`.
#[derive(Deserialize)]
struct Row {
    source: String,
    day: String,
    hrv_ms: Option<f64>,
    sleep_seconds: Option<f64>,
    resting_hr: Option<f64>,
    body_battery_high: Option<f64>,
}

impl Row {
    fn health_day(self) -> HealthDay {
        HealthDay {
            hrv_ms: self.hrv_ms,
            sleep_seconds: self.sleep_seconds,
            resting_hr: self.resting_hr,
            body_battery_high: self.body_battery_high,
            ..HealthDay::new(self.source, date(&self.day))
        }
    }
}

fn assess(input: &Value) -> Value {
    let history: Vec<HealthDay> = arg::<Vec<Row>>(input, "history").into_iter().map(Row::health_day).collect();
    let thresholds = arg::<Option<Thresholds>>(input, "thresholds").unwrap_or_default();
    let r = readiness::assess(date(&arg::<String>(input, "day")), &history, &thresholds);
    let mut out = serde_json::to_value(&r).expect("readiness as JSON");
    for (signal, shown) in r.signals.iter().zip(out["signals"].as_array_mut().expect("signals")) {
        shown["label"] = json!(signal.label());
        shown["text"] = json!(signal.text());
    }
    out["title"] = json!(r.title());
    out["reason"] = json!(r.reason());
    out["ordered"] = json!(r.ordered().iter().map(|s| s.name).collect::<Vec<_>>());
    out
}

/// Runs one function of `readiness.py`'s fixtures on its input, as the Python's output would be written.
fn run(function: &str, input: &Value) -> Value {
    match function {
        "assess" => assess(input),
        "normal_range" => {
            json!(readiness::normal_range(&arg::<Vec<f64>>(input, "past"), &arg(input, "thresholds")))
        }
        "seven_day_baseline" => {
            let by_day: BTreeMap<NaiveDate, f64> =
                arg::<BTreeMap<String, f64>>(input, "by_day").into_iter().map(|(d, v)| (date(&d), v)).collect();
            json!(readiness::seven_day_baseline(&by_day, date(&arg::<String>(input, "day")), arg(input, "minimum")))
        }
        "usual_sleep" => json!(readiness::usual_sleep(&arg::<Vec<f64>>(input, "past"), &arg(input, "thresholds"))),
        other => panic!("no runner for the `{other}` fixtures: add one to `run` in tests/readiness.rs"),
    }
}

#[test]
fn every_readiness_fixture_matches() {
    let functions = fixtures::functions("readiness");
    assert!(functions.len() >= 4, "the readiness fixtures are missing");
    let mut failures = Vec::new();
    let mut count = 0;
    for function in &functions {
        let cases = fixtures::cases("readiness", function);
        assert!(!cases.is_empty(), "{function} has no cases");
        for Case { name, input, output } in cases {
            count += 1;
            let actual = run(function, &input);
            if let Some(difference) = fixtures::difference(&actual, &output, TOLERANCE) {
                failures.push(format!("{name}: {difference}"));
            }
        }
    }
    assert!(failures.is_empty(), "{} of {count} readiness fixtures differ:\n{}", failures.len(), failures.join("\n"));
}
