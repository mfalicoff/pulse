//! `src/zones.rs` against the golden cases tri-planner's `zones.py` gave (`contracts/fixtures/zones`). Every case of
//! every function must match; a function folder without a runner here fails the test, so none is skipped.

mod common;

use common::fixtures::{self, Case};
use pulse_api::zones::{self, DistanceUnit, Settings};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// The float tolerance `contracts/fixtures/zones/README.md` states: absolute 1e-9 (only `run_pace_shown` has floats).
const TOLERANCE: f64 = 1e-9;

fn arg<T: DeserializeOwned>(input: &Value, name: &str) -> T {
    serde_json::from_value(input[name].clone()).unwrap_or_else(|e| panic!("input `{name}`: {e}"))
}

/// The settings fields a unit conversion reads.
#[derive(Deserialize)]
struct UnitSettings {
    #[serde(default)]
    distance_unit: DistanceUnit,
}

/// Runs one function of `zones.py`'s fixtures on its input, as the Python's output would be written.
fn run(function: &str, input: &Value) -> Value {
    match function {
        "zones" => json!(zones::zones(&arg::<Settings>(input, "settings"))),
        "format_pace" => json!(zones::format_pace(arg(input, "seconds"))),
        "parse_pace" => match zones::parse_pace(&arg::<String>(input, "text")) {
            Ok(seconds) => json!(seconds),
            Err(e) => json!({ "error": e.code() }),
        },
        "run_pace_shown" => {
            let unit = arg::<UnitSettings>(input, "settings").distance_unit;
            json!(zones::run_pace_shown(unit, arg(input, "s_per_km")))
        }
        "run_pace_stored" => {
            let unit = arg::<UnitSettings>(input, "settings").distance_unit;
            json!(zones::run_pace_stored(unit, arg(input, "shown")))
        }
        other => panic!("no runner for the `{other}` fixtures: add one to `run` in tests/zones.rs"),
    }
}

#[test]
fn every_zones_fixture_matches() {
    let functions = fixtures::functions("zones");
    assert!(functions.len() >= 5, "the zones fixtures are missing");
    let mut failures = Vec::new();
    let mut count = 0;
    for function in &functions {
        let cases = fixtures::cases("zones", function);
        assert!(!cases.is_empty(), "{function} has no cases");
        for Case { name, input, output } in cases {
            count += 1;
            let actual = run(function, &input);
            if let Some(difference) = fixtures::difference(&actual, &output, TOLERANCE) {
                failures.push(format!("{name}: {difference}"));
            }
        }
    }
    assert!(failures.is_empty(), "{} of {count} zones fixtures differ:\n{}", failures.len(), failures.join("\n"));
}
