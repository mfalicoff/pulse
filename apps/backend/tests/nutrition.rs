//! `src/nutrition.rs` against the golden cases tri-planner's `nutrition.py` gave (`contracts/fixtures/nutrition`).
//! Every case of every function must match; a function folder without a runner here fails the test, so none is
//! skipped.

mod common;

use std::collections::BTreeMap;

use chrono::NaiveDate;
use common::fixtures::{self, Case};
use pulse_api::nutrition::{
    self, ByDay, CarbBand, DayTargets, EnergyDay, NutritionDay, SessionFuelling, Settings, Training, TrainingByDay,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// The float tolerance `contracts/fixtures/nutrition/README.md` states: absolute 1e-9.
const TOLERANCE: f64 = 1e-9;

fn arg<T: DeserializeOwned>(input: &Value, name: &str) -> T {
    serde_json::from_value(input[name].clone()).unwrap_or_else(|e| panic!("input `{name}`: {e}"))
}

fn date(input: &Value, name: &str) -> NaiveDate {
    arg::<String>(input, name).parse().expect("an ISO date")
}

/// A fixture's energy rows, keyed by day and without the day in each row.
#[derive(Deserialize)]
struct EnergyRow {
    intake: f64,
    expenditure: f64,
    from_source: bool,
    training: f64,
    limit: f64,
}

fn energy(input: &Value) -> BTreeMap<NaiveDate, EnergyDay> {
    arg::<BTreeMap<NaiveDate, EnergyRow>>(input, "energy")
        .into_iter()
        .map(|(day, r)| {
            let e = EnergyDay {
                day,
                intake: r.intake,
                expenditure: r.expenditure,
                from_source: r.from_source,
                training: r.training,
                limit: r.limit,
            };
            (day, e)
        })
        .collect()
}

fn targets_json(t: &DayTargets) -> Value {
    let mut out = serde_json::to_value(t).expect("targets as JSON");
    let fields = out.as_object_mut().expect("an object");
    fields.insert("carbs_g_per_kg".into(), json!(t.carbs_g_per_kg()));
    fields.insert("carbs_per_kg".into(), json!(t.carbs_per_kg()));
    fields.insert("badge".into(), json!(t.badge()));
    fields.insert("protein_per_kg".into(), json!(t.protein_per_kg()));
    out
}

fn fuelling_json(f: &SessionFuelling) -> Value {
    let mut out = serde_json::to_value(f).expect("fuelling as JSON");
    let fields = out.as_object_mut().expect("an object");
    fields.insert("summary".into(), json!(f.summary()));
    fields.insert("detail".into(), json!(f.detail()));
    fields.insert("headline".into(), json!(f.headline()));
    fields.insert("advice".into(), json!(f.advice()));
    fields.insert("sodium".into(), json!(f.sodium()));
    fields.insert("heat".into(), json!(f.heat()));
    fields.insert("card".into(), json!(f.card()));
    out
}

/// A number as Python's `%s` or `%g` prints it.
fn printed(x: &Value, fmt: &str) -> String {
    match (fmt, x.as_i64()) {
        ("%s", Some(i)) => i.to_string(),
        ("%s", None) => format!("{:?}", x.as_f64().expect("a number")),
        ("%g", _) => nutrition::fmt_g(x.as_f64().expect("a number")),
        _ => panic!("no format {fmt}"),
    }
}

/// Runs one function of `nutrition.py`'s fixtures on its input, as the Python's output would be written.
fn run(function: &str, input: &Value) -> Value {
    let settings = || arg::<Option<Settings>>(input, "settings");
    let weight = || arg::<Option<f64>>(input, "weight_kg");
    match function {
        "carb_band" => json!(nutrition::carb_band(&arg::<Vec<Training>>(input, "today"))),
        "day_targets" => {
            let training: TrainingByDay = arg(input, "training");
            let s = settings();
            let t = nutrition::day_targets(
                &training,
                date(input, "day"),
                arg(input, "weight_kg"),
                s.as_ref(),
                arg(input, "raised"),
            );
            targets_json(&t)
        }
        "next_long_note" => {
            let training: TrainingByDay = arg(input, "training");
            json!(nutrition::next_long_note(&training, date(input, "day"), arg(input, "days_ahead")))
        }
        "session_fuelling" => {
            let s = settings();
            fuelling_json(&nutrition::session_fuelling(arg(input, "minutes"), weight(), s.as_ref(), arg(input, "hot")))
        }
        "workout_note" => {
            let s = settings();
            json!(nutrition::workout_note(arg(input, "minutes"), weight(), s.as_ref()))
        }
        "raised_carbs" => json!(nutrition::raised_carbs(&arg::<CarbBand>(input, "band"))),
        "grams" => json!(nutrition::grams(arg(input, "per_kg"), arg(input, "weight_kg"))),
        "span" => {
            let range: Vec<Value> = arg(input, "range");
            let fmt: String = arg(input, "fmt");
            json!(nutrition::span(&printed(&range[0], &fmt), &printed(&range[1], &fmt), &arg::<String>(input, "sep")))
        }
        "weight_trend" => json!(nutrition::weight_trend(&arg::<Vec<NutritionDay>>(input, "days"))),
        "current_weight" => {
            let trend: ByDay = arg(input, "trend");
            json!(nutrition::current_weight(&trend, &arg(input, "settings"), date(input, "today")))
        }
        "fast_loss" => {
            let trend: ByDay = arg(input, "trend");
            json!(nutrition::fast_loss(
                &trend,
                date(input, "today"),
                nutrition::FAST_LOSS_SHARE_PER_WEEK,
                nutrition::FAST_LOSS_WEEKS
            ))
        }
        "resting_estimate" => {
            json!(nutrition::resting_estimate(arg(input, "weight_kg"), arg(input, "body_fat_percent")))
        }
        "energy_days" => {
            let days: Vec<NutritionDay> = arg(input, "days");
            let training: ByDay = arg(input, "training_kcal");
            let trend: ByDay = arg(input, "trend");
            let out = nutrition::energy_days(&days, &training, &trend, &arg(input, "settings"));
            let rows = out.iter().map(|(day, e)| {
                let mut row = serde_json::to_value(e).expect("an energy day");
                row["balance"] = json!(e.balance());
                row["low"] = json!(e.low());
                (day.to_string(), row)
            });
            Value::Object(rows.collect())
        }
        "low_intake" => {
            let low = nutrition::low_intake(&energy(input), date(input, "last"));
            let mut out = serde_json::to_value(&low).expect("a low intake");
            out["share"] = json!(low.share());
            out["dated"] = json!(low.dated());
            out
        }
        "energy_availability" => json!(nutrition::energy_availability(
            &energy(input),
            weight(),
            &arg(input, "settings"),
            date(input, "last")
        )),
        "stale_since" => {
            let rows: Vec<NutritionDay> = arg(input, "rows");
            json!(nutrition::stale_since(&rows, date(input, "today")))
        }
        other => panic!("no runner for the `{other}` fixtures: add one to `run` in tests/nutrition.rs"),
    }
}

#[test]
fn every_nutrition_fixture_matches() {
    let functions = fixtures::functions("nutrition");
    assert!(functions.len() >= 16, "the nutrition fixtures are missing");
    let mut failures = Vec::new();
    let mut count = 0;
    for function in &functions {
        let cases = fixtures::cases("nutrition", function);
        assert!(!cases.is_empty(), "{function} has no cases");
        for Case { name, input, output } in cases {
            count += 1;
            let actual = run(function, &input);
            if let Some(difference) = fixtures::difference(&actual, &output, TOLERANCE) {
                failures.push(format!("{name}: {difference}"));
            }
        }
    }
    assert!(failures.is_empty(), "{} of {count} nutrition fixtures differ:\n{}", failures.len(), failures.join("\n"));
}
