//! Spike: solve, through the `cp_sat` crate, the CP-SAT models the Python scheduler built for invented weeks
//! (`capture.py` writes them to `models/`), and compare each answer with Python's.
//!
//! For each captured solve it checks that:
//! 1. the crate's prost types read the model and parameters without losing anything (decode, encode, same bytes);
//! 2. solved with Python's own parameters (`scheduler.DETERMINISTIC`: one worker, seed 0, a deterministic time
//!    limit), the status, the objective and the whole assignment are Python's;
//! 3. solved as the app solves (8 workers, a 10 s limit), the status and the objective are Python's;
//! 4. Python's assignment is feasible for the model as Rust holds it.
//!
//! It then builds a small week natively (`native::week`), to show what a Rust port writes without the Python model.
//! Not production code: the findings are in README.md.

mod native;

use cp_sat::ffi;
use cp_sat::prost::Message;
use cp_sat::proto::{CpModelProto, CpSolverResponse, CpSolverStatus, SatParameters};
use serde::Deserialize;
use std::path::Path;
use std::time::Instant;

#[derive(Deserialize)]
struct Captured {
    name: String,
    python_seconds: f64,
}

fn read<M: Message + Default>(dir: &Path, name: &str, kind: &str) -> (M, Vec<u8>) {
    let bytes = std::fs::read(dir.join(format!("{name}.{kind}.pb"))).expect("captured file");
    (M::decode(bytes.as_slice()).expect("decodes"), bytes)
}

fn timed(model: &CpModelProto, params: &SatParameters) -> (CpSolverResponse, f64) {
    let began = Instant::now();
    let response = ffi::solve_with_parameters(model, params);
    (response, began.elapsed().as_secs_f64())
}

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("models");
    let index: Vec<Captured> = serde_json::from_slice(
        &std::fs::read(dir.join("index.json")).expect("run capture.py first"),
    )
    .unwrap();
    let mut failures = 0;
    println!(
        "{:<52} {:>5} {:>6} {:>9} {:>6} {:>5} {:>8} {:>8} {:>8}",
        "solve", "vars", "cons", "objective", "same", "8w", "py s", "rust s", "rust 8w"
    );
    for c in &index {
        let (model, model_bytes): (CpModelProto, _) = read(&dir, &c.name, "model");
        let (params, params_bytes): (SatParameters, _) = read(&dir, &c.name, "params");
        let (python, _): (CpSolverResponse, _) = read(&dir, &c.name, "response");

        let lossless =
            model.encode_to_vec() == model_bytes && params.encode_to_vec() == params_bytes;
        let valid = ffi::validate_cp_model(&model);

        let (rust, rust_seconds) = timed(&model, &params);
        let same = rust.status() == python.status()
            && rust.objective_value == python.objective_value
            && rust.solution == python.solution;

        let app = SatParameters {
            num_workers: Some(8),
            max_time_in_seconds: Some(10.0),
            ..Default::default()
        };
        let (parallel, parallel_seconds) = timed(&model, &app);
        let parallel_same = parallel.status() == CpSolverStatus::Optimal
            && parallel.objective_value == python.objective_value;

        let python_feasible = ffi::solution_is_feasible(&model, &python.solution);

        println!(
            "{:<52} {:>5} {:>6} {:>9} {:>6} {:>5} {:>8.4} {:>8.4} {:>8.4}",
            c.name,
            model.variables.len(),
            model.constraints.len(),
            rust.objective_value,
            same,
            parallel_same,
            c.python_seconds,
            rust_seconds,
            parallel_seconds
        );
        for (ok, what) in [
            (
                lossless,
                "the model or parameters changed going through prost".to_string(),
            ),
            (valid.is_empty(), format!("the model is invalid: {valid}")),
            (
                same,
                format!(
                    "deterministic answer differs: {:?} {}",
                    rust.status(),
                    rust.objective_value
                ),
            ),
            (
                parallel_same,
                format!(
                    "8-worker answer differs: {:?} {}",
                    parallel.status(),
                    parallel.objective_value
                ),
            ),
            (
                python_feasible,
                "Python's assignment isn't feasible".to_string(),
            ),
        ] {
            if !ok {
                failures += 1;
                println!("  FAIL {}: {what}", c.name);
            }
        }
    }

    let week = native::week();
    println!("\nnative week: {}", week.summary);
    if !week.ok {
        failures += 1;
        println!("  FAIL native week");
    }

    println!("\n{} solves compared, {failures} failures", index.len());
    std::process::exit(if failures == 0 { 0 } else { 1 });
}
