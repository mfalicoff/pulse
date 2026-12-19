//! The golden cases in `contracts/fixtures/<module>/` (see `contracts/fixtures/README.md`): loading them, and comparing
//! a port's result with the Python's output.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// One case: its file, its input and the output the Python gave.
pub struct Case {
    /// `<function>/<case>.json`, for failure messages.
    pub name: String,
    pub input: Value,
    pub output: Value,
}

/// The folder of a module's fixtures.
pub fn module_dir(module: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/fixtures").join(module)
}

/// The function folders of a module, sorted.
pub fn functions(module: &str) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(module_dir(module))
        .expect("the module's fixtures")
        .map(|e| e.expect("an entry"))
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Every case of one function, sorted by file name.
pub fn cases(module: &str, function: &str) -> Vec<Case> {
    let dir = module_dir(module).join(function);
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("the function's fixtures")
        .map(|e| e.expect("an entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(&path).expect("a readable case");
            let mut case: Value = serde_json::from_str(&text).expect("a JSON case");
            let file = path.file_name().expect("a file name").to_string_lossy();
            Case {
                name: format!("{function}/{file}"),
                input: case["input"].take(),
                output: case.get_mut("output").map(Value::take).expect("an output"),
            }
        })
        .collect()
}

/// The JSON path of the first difference between `actual` and `expected`, or `None` when they match: objects by key,
/// arrays in order, strings, booleans and `null` exactly, two integers exactly, and any other two numbers within
/// `tolerance` (absolute).
pub fn difference(actual: &Value, expected: &Value, tolerance: f64) -> Option<String> {
    diff_at("$", actual, expected, tolerance)
}

fn diff_at(path: &str, actual: &Value, expected: &Value, tolerance: f64) -> Option<String> {
    match (actual, expected) {
        (Value::Object(a), Value::Object(e)) => {
            for key in e.keys().chain(a.keys().filter(|k| !e.contains_key(*k))) {
                let here = format!("{path}.{key}");
                match (a.get(key), e.get(key)) {
                    (Some(av), Some(ev)) => {
                        if let Some(found) = diff_at(&here, av, ev, tolerance) {
                            return Some(found);
                        }
                    }
                    (None, _) => return Some(format!("{here}: missing from the result")),
                    (_, None) => return Some(format!("{here}: not in the fixture")),
                }
            }
            None
        }
        (Value::Array(a), Value::Array(e)) => {
            if a.len() != e.len() {
                return Some(format!("{path}: {} items, expected {}", a.len(), e.len()));
            }
            a.iter().zip(e).enumerate().find_map(|(i, (av, ev))| diff_at(&format!("{path}[{i}]"), av, ev, tolerance))
        }
        (Value::Number(a), Value::Number(e)) => {
            let same = match (a.as_i64(), e.as_i64()) {
                (Some(ai), Some(ei)) => ai == ei,
                _ => match (a.as_f64(), e.as_f64()) {
                    (Some(af), Some(ef)) => (af - ef).abs() <= tolerance,
                    _ => false,
                },
            };
            (!same).then(|| format!("{path}: {a}, expected {e}"))
        }
        _ => (actual != expected).then(|| format!("{path}: {actual}, expected {expected}")),
    }
}
