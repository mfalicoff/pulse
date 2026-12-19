//! `src/load.rs` against the golden cases tri-planner's `load.py` gave (`contracts/fixtures/load`). Every case of
//! every function must match; a function folder without a runner here fails the test, so none is skipped.

mod common;

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::NaiveDate;
use common::fixtures::{self, Case};
use pulse_api::load::{self, ActivityLoad, FitSummary, HeartRateZones, Intensity, OtherActivity, Thresholds};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// The float tolerance `contracts/fixtures/load/README.md` states: absolute 1e-9.
const TOLERANCE: f64 = 1e-9;

fn arg<T: DeserializeOwned>(input: &Value, name: &str) -> T {
    serde_json::from_value(input[name].clone()).unwrap_or_else(|e| panic!("input `{name}`: {e}"))
}

fn date(input: &Value, name: &str) -> NaiveDate {
    arg::<String>(input, name).parse().expect("an ISO date")
}

#[derive(Deserialize)]
struct OtherActivities {
    activities: Vec<OtherActivity>,
}

/// Runs one function of `load.py`'s fixtures on its input, as the Python's output would be written.
fn run(function: &str, input: &Value) -> Value {
    let f = |name: &str| arg::<f64>(input, name);
    match function {
        "tss" => json!(load::tss(f("seconds"), f("intensity_factor"))),
        "power_tss" => json!(load::power_tss(f("seconds"), f("normalized_power"), f("ftp_w"))),
        "run_pace_tss" => json!(load::run_pace_tss(f("seconds"), f("speed_mps"), f("threshold_pace_s_per_km"))),
        "swim_tss" => json!(load::swim_tss(f("seconds"), f("speed_mps"), f("css_s_per_100m"))),
        "heart_rate_tss" => match load::heart_rate_tss(f("seconds"), f("avg_hr"), f("threshold_hr"), f("resting_hr")) {
            Ok(tss) => json!(tss),
            Err(e) => json!({ "error": e.code() }),
        },
        "effort_tss" => json!(load::effort_tss(f("seconds"), arg::<Intensity>(input, "intensity"))),
        "effort_factor" => json!(load::effort_factor(arg(input, "effort"))),
        "logged_tss" => json!(load::logged_tss(f("minutes"), arg(input, "effort"))),
        "race_tss" => json!(load::race_tss(f("minutes"))),
        "placement_tss" => json!(load::placement_tss(f("minutes"), arg(input, "intensity"))),
        "running_cost" => json!(load::running_cost(f("grade"))),
        "graded_distance" => json!(load::graded_distance(&arg::<Vec<(f64, f64)>>(input, "points"))),
        "normalized_power" => json!(load::normalized_power(&arg::<Vec<(f64, f64)>>(input, "samples"))),
        "read_fit" => {
            let bytes = STANDARD.decode(arg::<String>(input, "fit_base64")).expect("standard base64");
            json!(load::read_fit(&bytes))
        }
        "activity_stress" => {
            let activity: ActivityLoad = activity(input);
            let thresholds: Thresholds = arg(input, "thresholds");
            let fit: Option<FitSummary> = arg(input, "fit");
            json!(load::activity_stress(&activity, &thresholds, fit.as_ref(), arg(input, "effort")))
        }
        "activity_effort" => {
            let settings: OtherActivities = arg(input, "settings");
            json!(load::activity_effort(&activity(input), &settings.activities))
        }
        "thresholds_for" => {
            let zones: BTreeMap<String, HeartRateZones> = arg(input, "zones");
            let settings: Option<load::ThresholdSettings> = arg(input, "settings");
            let sport: String = arg(input, "sport");
            json!(load::thresholds_for(&sport, &zones, arg(input, "resting_hr"), settings.as_ref()))
        }
        "parse_heart_rate_zones" => json!(load::parse_heart_rate_zones(&input["payload"])),
        "load_series" => {
            let daily: BTreeMap<NaiveDate, f64> = arg(input, "daily_tss");
            let series = load::load_series(
                &daily,
                date(input, "start"),
                date(input, "end"),
                date(input, "projected_after"),
                f("seed"),
            );
            Value::Array(
                series
                    .iter()
                    .map(|d| {
                        json!({
                            "day": d.day.to_string(),
                            "tss": d.tss,
                            "fitness": d.fitness,
                            "fatigue": d.fatigue,
                            "form": d.form(),
                            "projected": d.projected,
                        })
                    })
                    .collect(),
            )
        }
        other => panic!("no runner for the `{other}` fixtures: add one to `run` in tests/load.rs"),
    }
}

/// The fixture's activity, with the defaults the generator gives (`fixtures/load.py`, `_activity`): an hour long, its
/// type key its sport.
fn activity(input: &Value) -> ActivityLoad {
    let mut a = input["activity"].clone();
    let fields = a.as_object_mut().expect("an activity object");
    let sport = fields.get("sport").cloned().expect("a sport");
    fields.entry("type_key").or_insert(sport);
    fields.entry("duration_s").or_insert(json!(3600.0));
    serde_json::from_value(a).expect("an activity")
}

#[test]
fn every_load_fixture_matches() {
    let functions = fixtures::functions("load");
    assert!(functions.len() >= 19, "the load fixtures are missing");
    let mut failures = Vec::new();
    let mut count = 0;
    for function in &functions {
        let cases = fixtures::cases("load", function);
        assert!(!cases.is_empty(), "{function} has no cases");
        for Case { name, input, output } in cases {
            count += 1;
            let actual = run(function, &input);
            if let Some(difference) = fixtures::difference(&actual, &output, TOLERANCE) {
                failures.push(format!("{name}: {difference}"));
            }
        }
    }
    assert!(failures.is_empty(), "{} of {count} load fixtures differ:\n{}", failures.len(), failures.join("\n"));
}

#[test]
fn the_comparison_finds_differences() {
    let tolerance = TOLERANCE;
    assert_eq!(fixtures::difference(&json!(1.0), &json!(1.0 + 1e-12), tolerance), None);
    assert_eq!(fixtures::difference(&json!(260.0), &json!(260), tolerance), None);
    assert!(fixtures::difference(&json!(1.0), &json!(1.0 + 1e-6), tolerance).is_some());
    assert!(fixtures::difference(&json!({"a": 1}), &json!({"a": 1, "b": 2}), tolerance).is_some());
    assert!(fixtures::difference(&json!({"a": 1, "b": 2}), &json!({"a": 1}), tolerance).is_some());
    assert!(fixtures::difference(&json!([1, 2]), &json!([2, 1]), tolerance).is_some());
    assert!(fixtures::difference(&json!(null), &json!(0), tolerance).is_some());
    assert_eq!(
        fixtures::difference(&json!({"x": [0, {"y": "a"}]}), &json!({"x": [0, {"y": "b"}]}), tolerance).as_deref(),
        Some("$.x[1].y: \"a\", expected \"b\"")
    );
}
