//! MacroFactor's export and the generic workout CSV, ported from tri-planner's `macrofactor.py`
//! (`docs/pulse/data-sources.md`, "Strength workouts" and "MacroFactor exports"). Served by [`handlers`]
//! (`/api/v1/imports/macrofactor`), and matched against `contracts/fixtures/macrofactor` by `tests/macrofactor.rs`.
//!
//! MacroFactor's data export is an `.xlsx` workbook ([`xlsx`]). The sheets read here:
//!
//! - **Quick Export**: one row per day: `Date`, `Expenditure`, `Trend Weight (lb)`, `Weight (lb)`, `Calories (kcal)`,
//!   `Protein (g)`, `Fat (g)`, `Carbs (g)`, `Steps`, then micronutrients (ignored). Stored per day in
//!   `imported_nutrition_days`.
//! - **Workout Log**: one row per set: `Date`, `Workout Duration` (seconds, on every row of the workout), `Workout`,
//!   `Exercise`, `Set Type`, `Weight (lb)`, `Reps`, `RIR`. Each workout is stored in `imported_workouts` (a strength
//!   session at local noon: the export has no time of day) with its sets in `imported_strength_sets`.
//! - **Muscle Groups - Sets** and **Muscle Groups - Volume**: one row per day, a column per muscle. The leg muscles'
//!   sets and volume are stored per day in `imported_leg_days`. Without these sheets (and for the CSV), leg sets are
//!   counted from exercise names.
//!
//! Warm-up sets are stored but don't count toward working sets, volume or leg sets counted from exercise names. Units
//! come from the column headers (`(lb)` or `(kg)`, `(kcal)` or `(kJ)`); everything is stored in metric. A weight column
//! without a unit is ignored in the export and taken as kilograms in the CSV.
//!
//! Importing replaces, for the days the file covers (its first to last date), everything earlier imports from the same
//! source stored for those days, so an overlapping export adds nothing twice. Nutrition values no person can have and
//! days after today are skipped and counted.
//!
//! The CSV ([`csv`]) has a header row with `date` and `exercise`, and optionally `sets` (each row is that many sets),
//! `reps`, `weight (kg)` or `weight (lb)`, `workout` (its name) and `duration` (minutes). Without a duration, a workout
//! counts 3 minutes a set, rest included.
//!
//! When another source (a watch) also recorded a strength session on a day, [`without_duplicates`] drops as many
//! imported workouts that day, so a workout is matched and counted once.
//!
//! Every repository function takes the [`UserScope`] the data belongs to, and every query is scoped to it.

pub mod csv;
pub mod handlers;
pub mod xlsx;

use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, NaiveTime, Timelike, Utc};
use sqlx::AnyPool;
use xlsx::Value;

use crate::scope::UserScope;

/// The source of MacroFactor's export.
pub const SOURCE: &str = "macrofactor";
/// The source of the generic workout CSV.
pub const CSV_SOURCE: &str = "workouts-csv";
/// The sources an import writes, MacroFactor's own figures first.
pub const IMPORTED: [&str; 2] = [SOURCE, CSV_SOURCE];
/// The sport and activity type of an imported workout.
pub const SPORT: &str = "strength";
pub const TYPE_KEY: &str = "strength_training";
/// The largest file an import takes.
pub const MAX_UPLOAD_BYTES: usize = 50 * 1024 * 1024;
/// A workout without a duration: about 3 minutes a working set, rest included.
pub const SECONDS_PER_SET: f64 = 180.0;
/// Kilograms in a pound.
pub const LB: f64 = 0.45359237;

/// The muscles whose sets and volume count as leg training.
const LEG_MUSCLES: [&str; 7] = ["quads", "glutes", "hamstrings", "calves", "abductors", "adductors", "tibialis"];
/// Words in an exercise's name that make it train the legs, for leg sets without MacroFactor's muscle-group sheets.
const LEG_WORDS: [&str; 25] = [
    "squat",
    "lunge",
    "leg press",
    "leg extension",
    "leg curl",
    "hamstring",
    "deadlift",
    "rdl",
    "romanian",
    "step up",
    "step-up",
    "split squat",
    "hip thrust",
    "glute",
    "calf",
    "calves",
    "hack",
    "good morning",
    "nordic",
    "abductor",
    "adductor",
    "tibialis",
    "sled",
    "box jump",
    "pistol",
];

/// The daily nutrition fields, in the order they are stored.
pub const NUTRITION_FIELDS: [&str; 8] = [
    "calories_kcal",
    "carbohydrate_g",
    "protein_g",
    "fat_g",
    "weight_kg",
    "expenditure_kcal",
    "trend_weight_kg",
    "steps",
];

/// The values a person can have in one day for a field, inclusive (tri-planner's `health_import.LIMITS`). A value
/// outside is a glitch (a scale reading 0, a unit mix-up, a typo) and is skipped.
pub fn plausible(field: &str, value: f64) -> bool {
    let (low, high) = match field {
        "calories_kcal" | "expenditure_kcal" => (0.0, 20_000.0),
        "carbohydrate_g" => (0.0, 3_000.0),
        "protein_g" | "fat_g" => (0.0, 1_000.0),
        "weight_kg" | "trend_weight_kg" => (20.0, 300.0),
        "steps" => (0.0, 200_000.0),
        _ => (0.0, f64::INFINITY),
    };
    !value.is_nan() && low <= value && value <= high
}

const ENERGY_UNITS: &[(&str, f64)] = &[("", 1.0), ("kcal", 1.0), ("cal", 1.0), ("kj", 1.0 / 4.184)];
const WEIGHT_UNITS: &[(&str, f64)] = &[("kg", 1.0), ("kgs", 1.0), ("lb", LB), ("lbs", LB)];
const PLAIN_UNITS: &[(&str, f64)] = &[("", 1.0), ("g", 1.0), ("steps", 1.0)];

/// A Quick Export column (lower case, without its unit): the field and the units it may come in.
fn daily_column(name: &str) -> Option<(&'static str, &'static [(&'static str, f64)])> {
    Some(match name {
        "expenditure" => ("expenditure_kcal", ENERGY_UNITS),
        "trend weight" => ("trend_weight_kg", WEIGHT_UNITS),
        "weight" | "scale weight" => ("weight_kg", WEIGHT_UNITS),
        "calories" | "energy" => ("calories_kcal", ENERGY_UNITS),
        "protein" => ("protein_g", PLAIN_UNITS),
        "fat" => ("fat_g", PLAIN_UNITS),
        "carbs" | "carbohydrates" => ("carbohydrate_g", PLAIN_UNITS),
        "steps" => ("steps", PLAIN_UNITS),
        _ => return None,
    })
}

fn unit(units: &[(&str, f64)], name: &str) -> Option<f64> {
    units.iter().find(|(u, _)| *u == name).map(|(_, f)| *f)
}

/// Why a file couldn't be imported. Each has a stable [`code`](ImportRejected::code) and a message written for the
/// person importing (the messages of `macrofactor.py`'s `ImportRejected`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ImportRejected {
    #[error("The file is empty.")]
    EmptyFile,
    #[error("This file couldn't be opened as an .xlsx workbook.")]
    NotAWorkbook,
    #[error("This workbook couldn't be read.")]
    WorkbookUnreadable,
    #[error("This isn't a MacroFactor export: it has no Quick Export or Workout Log sheet.")]
    NotAMacroFactorExport,
    #[error("The Quick Export sheet has no Date column.")]
    QuickExportWithoutDate,
    #[error("The Workout Log sheet has no Date or Exercise column.")]
    WorkoutLogWithoutDateOrExercise,
    #[error("The export has no days in it.")]
    NoDays,
    #[error("Upload a MacroFactor .xlsx export or a CSV file saved as UTF-8.")]
    CsvNotUtf8,
    /// A carriage return inside an unquoted field: Python's reader fails on it too, but with an error of its own.
    #[error("This CSV couldn't be read: a line break is inside a field.")]
    CsvUnreadable,
    #[error("The CSV needs a header row with at least date and exercise columns.")]
    CsvWithoutDateOrExercise,
    #[error("Give the weight column a unit: weight (kg) or weight (lb).")]
    CsvWeightUnitUnknown,
    #[error("The CSV has no rows with a date (YYYY-MM-DD) and an exercise.")]
    CsvWithoutRows,
}

impl ImportRejected {
    /// The code the API answers with (`contracts/fixtures/macrofactor/README.md`).
    pub fn code(self) -> &'static str {
        match self {
            ImportRejected::EmptyFile => "empty_file",
            ImportRejected::NotAWorkbook => "not_a_workbook",
            ImportRejected::WorkbookUnreadable => "workbook_unreadable",
            ImportRejected::NotAMacroFactorExport => "not_a_macrofactor_export",
            ImportRejected::QuickExportWithoutDate => "quick_export_without_date",
            ImportRejected::WorkoutLogWithoutDateOrExercise => "workout_log_without_date_or_exercise",
            ImportRejected::NoDays => "no_days",
            ImportRejected::CsvNotUtf8 => "csv_not_utf8",
            ImportRejected::CsvUnreadable => "csv_unreadable",
            ImportRejected::CsvWithoutDateOrExercise => "csv_without_date_or_exercise",
            ImportRejected::CsvWeightUnitUnknown => "csv_weight_unit_unknown",
            ImportRejected::CsvWithoutRows => "csv_without_rows",
        }
    }
}

/// One set as the file has it, in kilograms.
#[derive(Debug, Clone, PartialEq)]
pub struct StrengthSet {
    pub exercise: String,
    pub set_type: Option<String>,
    pub weight_kg: Option<f64>,
    pub reps: Option<f64>,
    pub rir: Option<f64>,
}

impl StrengthSet {
    /// Any set type with "warm" in it.
    pub fn warmup(&self) -> bool {
        self.set_type.as_deref().is_some_and(|t| t.to_lowercase().contains("warm"))
    }

    /// The exercise trains the legs: its name has one of the leg words, underscores read as spaces.
    pub fn legs(&self) -> bool {
        let name = self.exercise.to_lowercase().replace('_', " ");
        LEG_WORDS.iter().any(|w| name.contains(w))
    }
}

/// One workout: its day, name, length and sets in order.
#[derive(Debug, Clone, PartialEq)]
pub struct Workout {
    pub day: NaiveDate,
    pub name: String,
    pub duration_s: f64,
    pub sets: Vec<StrengthSet>,
}

impl Workout {
    /// The sets that aren't warm-ups.
    pub fn working_sets(&self) -> impl Iterator<Item = &StrengthSet> {
        self.sets.iter().filter(|s| !s.warmup())
    }

    /// Weight × reps over the working sets, to 0.1 kg.
    pub fn volume_kg(&self) -> f64 {
        round(self.working_sets().map(|s| s.weight_kg.unwrap_or(0.0) * s.reps.unwrap_or(0.0)).sum(), 1)
    }
}

/// Leg training on one day: working sets (fractional when a muscle-group sheet splits a set) and volume.
#[derive(Debug, Clone, PartialEq)]
pub struct LegDay {
    pub day: NaiveDate,
    pub leg_sets: f64,
    pub leg_volume_kg: Option<f64>,
    pub source: String,
}

/// What one file holds. `first` and `last` are the days it covers; sheets it lacks are `None`.
#[derive(Debug, Clone, PartialEq)]
pub struct Export {
    pub source: &'static str,
    pub first: NaiveDate,
    pub last: NaiveDate,
    /// Per day, the fields the file sent.
    pub nutrition: Option<BTreeMap<NaiveDate, BTreeMap<&'static str, f64>>>,
    pub workouts: Option<Vec<Workout>>,
    pub legs: BTreeMap<NaiveDate, LegDay>,
}

/// Python's `round(x, digits)`: the nearest value with that many decimals, ties to even on the exact binary value.
pub fn round(x: f64, digits: usize) -> f64 {
    if !x.is_finite() {
        return x;
    }
    // Rust formats the exact binary value, rounding half to even as Python does.
    format!("{x:.digits$}").parse().unwrap_or(x)
}

// Reading cells

/// A header: its name in lower case with single spaces, and its unit (`"Trend Weight (lb)"` gives `trend weight` and
/// `lb`).
fn header(value: &Value) -> (String, String) {
    let text = match value {
        Value::Empty | Value::Bool(false) => String::new(),
        Value::Int(0) => String::new(),
        Value::Float(x) if *x == 0.0 => String::new(),
        Value::Text(s) if s.is_empty() => String::new(),
        v => v.python_str(),
    };
    let trimmed = text.trim();
    let (name, unit) = match trimmed.strip_suffix(')') {
        Some(inner) => match inner.rfind('(') {
            Some(open) if !inner[open + 1..].contains(['(', ')']) => (&inner[..open], &inner[open + 1..]),
            _ => (trimmed, ""),
        },
        None => (trimmed, ""),
    };
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    (name, unit.trim().to_lowercase())
}

/// A day: a date cell, or text starting `YYYY-MM-DD`.
fn date(value: &Value) -> Option<NaiveDate> {
    match value {
        Value::Date(d) => Some(*d),
        Value::DateTime(t) => Some(t.date()),
        Value::Text(s) => {
            let t = s.trim_start();
            let b = t.as_bytes();
            if b.len() < 10
                || b[4] != b'-'
                || b[7] != b'-'
                || ![0, 1, 2, 3, 5, 6, 8, 9].iter().all(|&i| b[i].is_ascii_digit())
            {
                return None;
            }
            NaiveDate::from_ymd_opt(t[0..4].parse().ok()?, t[5..7].parse().ok()?, t[8..10].parse().ok()?)
        }
        _ => None,
    }
}

/// A number that isn't negative: a number cell, or text (thousands commas allowed). Booleans, dates and NaN aren't.
fn number(value: &Value) -> Option<f64> {
    let n = match value {
        Value::Int(n) => *n as f64,
        Value::Float(x) => *x,
        Value::Text(s) => xlsx::python_float(&s.trim().replace(',', ""))?,
        _ => return None,
    };
    (n.is_finite() && n >= 0.0).then_some(n)
}

/// A cell's text, trimmed; empty for an empty cell.
fn text(value: &Value) -> String {
    match value {
        Value::Empty => String::new(),
        v => v.python_str().trim().to_owned(),
    }
}

static EMPTY: Value = Value::Empty;

fn at(row: &[Value], i: Option<usize>) -> &Value {
    i.and_then(|i| row.get(i)).unwrap_or(&EMPTY)
}

/// The headers and the rows below them that have something in them.
fn table(rows: &[Vec<Value>]) -> (Vec<(String, String)>, Vec<&Vec<Value>>) {
    let Some(first) = rows.first() else { return (Vec::new(), Vec::new()) };
    let headers = first.iter().map(header).collect();
    let body = rows[1..]
        .iter()
        .filter(|r| r.iter().any(|c| !matches!(c, Value::Empty) && !matches!(c, Value::Text(s) if s.is_empty())))
        .collect();
    (headers, body)
}

fn column(headers: &[(String, String)], names: &[&str]) -> Option<usize> {
    headers.iter().position(|(name, _)| names.contains(&name.as_str()))
}

// The MacroFactor workbook

const SHEETS: [&str; 4] = ["quick export", "workout log", "muscle groups - sets", "muscle groups - volume"];

/// The rows of the sheets read here, by normalised title (the food log, the largest, is never read).
fn sheets(data: &[u8]) -> Result<BTreeMap<&'static str, Vec<Vec<Value>>>, ImportRejected> {
    let mut book = xlsx::Workbook::open(data).map_err(|_| ImportRejected::NotAWorkbook)?;
    let mut sheets = BTreeMap::new();
    for (i, title) in book.titles().into_iter().enumerate() {
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        if let Some(name) = SHEETS.iter().find(|s| **s == title) {
            let rows = book.rows(i).map_err(|_| ImportRejected::WorkbookUnreadable)?;
            sheets.insert(*name, rows);
        }
    }
    Ok(sheets)
}

fn quick_export(rows: &[Vec<Value>]) -> Result<BTreeMap<NaiveDate, BTreeMap<&'static str, f64>>, ImportRejected> {
    let (headers, body) = table(rows);
    let day_col = column(&headers, &["date"]).ok_or(ImportRejected::QuickExportWithoutDate)?;
    let mut columns: Vec<(usize, &'static str, f64)> = Vec::new();
    for (i, (name, unit_name)) in headers.iter().enumerate() {
        if let Some((target, units)) = daily_column(name)
            && let Some(factor) = unit(units, unit_name)
            && !columns.iter().any(|(_, t, _)| *t == target)
        {
            columns.push((i, target, factor));
        }
    }
    let mut days = BTreeMap::new();
    for row in body {
        let Some(day) = date(at(row, Some(day_col))) else { continue };
        let mut values = BTreeMap::new();
        for &(i, target, factor) in &columns {
            if let Some(n) = number(at(row, Some(i))) {
                values.insert(target, round(n * factor, 2));
            }
        }
        days.insert(day, values);
    }
    Ok(days)
}

fn kilograms(row: &[Value], weight: Option<(usize, f64)>) -> Option<f64> {
    let (i, factor) = weight?;
    number(row.get(i)?).map(|lifted| round(lifted * factor, 2))
}

fn workout_log(rows: &[Vec<Value>]) -> Result<Vec<Workout>, ImportRejected> {
    let (headers, body) = table(rows);
    let day_col = column(&headers, &["date"]);
    let duration_col = column(&headers, &["workout duration"]);
    let workout_col = column(&headers, &["workout"]);
    let exercise_col = column(&headers, &["exercise"]);
    let type_col = column(&headers, &["set type"]);
    let reps_col = column(&headers, &["reps"]);
    let rir_col = column(&headers, &["rir"]);
    if day_col.is_none() || exercise_col.is_none() {
        return Err(ImportRejected::WorkoutLogWithoutDateOrExercise);
    }
    let weight = headers
        .iter()
        .enumerate()
        .find_map(|(i, (name, u))| if name == "weight" { unit(WEIGHT_UNITS, u).map(|f| (i, f)) } else { None });

    // Consecutive rows with the same day, name and duration are one workout.
    type Key = (NaiveDate, String, Option<f64>);
    let mut groups: Vec<(Key, Vec<StrengthSet>)> = Vec::new();
    for row in body {
        let Some(day) = date(at(row, day_col)) else { continue };
        let exercise = text(at(row, exercise_col));
        if exercise.is_empty() {
            continue;
        }
        let key = (day, text(at(row, workout_col)), number(at(row, duration_col)));
        let set_type = Some(text(at(row, type_col))).filter(|t| !t.is_empty());
        let set = StrengthSet {
            exercise,
            set_type,
            weight_kg: kilograms(row, weight),
            reps: number(at(row, reps_col)),
            rir: number(at(row, rir_col)),
        };
        match groups.last_mut() {
            Some((last, sets)) if *last == key => sets.push(set),
            _ => groups.push((key, vec![set])),
        }
    }
    Ok(groups.into_iter().map(|((day, name, seconds), sets)| workout(day, name, seconds, sets)).collect())
}

fn workout(day: NaiveDate, name: String, seconds: Option<f64>, sets: Vec<StrengthSet>) -> Workout {
    let seconds = match seconds {
        Some(s) if s != 0.0 => s,
        _ => SECONDS_PER_SET * (sets.iter().filter(|s| !s.warmup()).count().max(1) as f64),
    };
    let name = if name.is_empty() { "Strength".to_owned() } else { name };
    Workout { day, name, duration_s: seconds, sets }
}

/// Each day's total over the leg muscles' columns: sets, or volume in kilograms.
fn muscle_sheet(rows: &[Vec<Value>], volume: bool) -> BTreeMap<NaiveDate, f64> {
    let (headers, body) = table(rows);
    let Some(day_col) = column(&headers, &["date"]) else { return BTreeMap::new() };
    let mut legs = Vec::new();
    for (i, (name, u)) in headers.iter().enumerate() {
        if LEG_MUSCLES.contains(&name.as_str()) {
            if !volume {
                legs.push((i, 1.0));
            } else if let Some(f) = unit(WEIGHT_UNITS, u) {
                legs.push((i, f));
            }
        }
    }
    let mut totals = BTreeMap::new();
    if legs.is_empty() {
        return totals;
    }
    for row in body {
        if let Some(day) = date(at(row, Some(day_col))) {
            let sum: f64 =
                legs.iter().filter(|(i, _)| *i < row.len()).map(|(i, f)| number(&row[*i]).unwrap_or(0.0) * f).sum();
            totals.insert(day, round(sum, 2));
        }
    }
    totals
}

fn legs_from_names(workouts: &[Workout], source: &str) -> BTreeMap<NaiveDate, LegDay> {
    let mut days: BTreeMap<NaiveDate, (f64, f64)> = BTreeMap::new();
    for w in workouts {
        for s in w.working_sets() {
            if s.legs() {
                let day = days.entry(w.day).or_insert((0.0, 0.0));
                day.0 += 1.0;
                day.1 += s.weight_kg.unwrap_or(0.0) * s.reps.unwrap_or(0.0);
            }
        }
    }
    days.into_iter()
        .map(|(d, (sets, volume))| {
            (d, LegDay { day: d, leg_sets: sets, leg_volume_kg: Some(round(volume, 1)), source: source.to_owned() })
        })
        .collect()
}

/// Reads MacroFactor's `.xlsx` export.
pub fn read_export(data: &[u8]) -> Result<Export, ImportRejected> {
    let sheets = sheets(data)?;
    let quick = sheets.get("quick export");
    let log = sheets.get("workout log");
    let sets_sheet = sheets.get("muscle groups - sets");
    let volume_sheet = sheets.get("muscle groups - volume");
    if quick.is_none() && log.is_none() && sets_sheet.is_none() {
        return Err(ImportRejected::NotAMacroFactorExport);
    }
    let nutrition = quick.map(|rows| quick_export(rows)).transpose()?;
    let workouts = log.map(|rows| workout_log(rows)).transpose()?;
    let mut legs = BTreeMap::new();
    let mut muscle_days = BTreeMap::new();
    if let Some(rows) = sets_sheet {
        muscle_days = muscle_sheet(rows, false);
        let volume = volume_sheet.map(|rows| muscle_sheet(rows, true)).unwrap_or_default();
        for (&d, &n) in &muscle_days {
            let v = volume.get(&d).copied();
            if n > 0.0 || v.is_some_and(|v| v != 0.0) {
                legs.insert(d, LegDay { day: d, leg_sets: n, leg_volume_kg: v, source: SOURCE.to_owned() });
            }
        }
    }
    if let Some(workouts) = workouts.as_ref().filter(|w| !w.is_empty()) {
        // Days the muscle-group sheets don't cover are counted from exercise names.
        for (d, leg) in legs_from_names(workouts, SOURCE) {
            legs.entry(d).or_insert(leg);
        }
    }
    let days = nutrition
        .iter()
        .flat_map(|n| n.keys().copied())
        .chain(workouts.iter().flatten().map(|w| w.day))
        .chain(muscle_days.keys().copied())
        .chain(legs.keys().copied());
    let (first, last) = span(days).ok_or(ImportRejected::NoDays)?;
    Ok(Export { source: SOURCE, first, last, nutrition, workouts, legs })
}

fn span(days: impl Iterator<Item = NaiveDate>) -> Option<(NaiveDate, NaiveDate)> {
    days.fold(None, |acc, d| match acc {
        None => Some((d, d)),
        Some((a, b)) => Some((a.min(d), b.max(d))),
    })
}

// The CSV fallback

const CSV_DAY: &[&str] = &["date", "day"];
const CSV_EXERCISE: &[&str] = &["exercise", "exercise name"];
const CSV_SETS: &[&str] = &["sets"];
const CSV_REPS: &[&str] = &["reps", "repetitions"];
const CSV_WORKOUT: &[&str] = &["workout", "workout name"];
const CSV_DURATION: &[&str] = &["duration", "duration (min)", "minutes"];

/// Reads a CSV of workouts.
pub fn read_csv(data: &[u8]) -> Result<Export, ImportRejected> {
    let content = std::str::from_utf8(data).map_err(|_| ImportRejected::CsvNotUtf8)?;
    let content = content.strip_prefix('\u{feff}').unwrap_or(content);
    let sample: String = content.chars().take(4096).collect();
    let dialect = csv::sniff(&sample).unwrap_or(csv::EXCEL);
    let records = csv::read(content, dialect).map_err(|_| ImportRejected::CsvUnreadable)?;
    let rows: Vec<Vec<Value>> = records.into_iter().map(|r| r.into_iter().map(Value::Text).collect()).collect();
    let (headers, body) = table(&rows);
    let day_col = column(&headers, CSV_DAY);
    let exercise_col = column(&headers, CSV_EXERCISE);
    if day_col.is_none() || exercise_col.is_none() {
        return Err(ImportRejected::CsvWithoutDateOrExercise);
    }
    let (sets_col, reps_col) = (column(&headers, CSV_SETS), column(&headers, CSV_REPS));
    let (workout_col, duration_col) = (column(&headers, CSV_WORKOUT), column(&headers, CSV_DURATION));
    let weight = match headers.iter().position(|(name, _)| name == "weight") {
        Some(i) => {
            let u = if headers[i].1.is_empty() { "kg" } else { headers[i].1.as_str() };
            Some((i, unit(WEIGHT_UNITS, u).ok_or(ImportRejected::CsvWeightUnitUnknown)?))
        }
        None => None,
    };

    let mut grouped: BTreeMap<(NaiveDate, String), Vec<StrengthSet>> = BTreeMap::new();
    let mut minutes: BTreeMap<(NaiveDate, String), f64> = BTreeMap::new();
    for row in body {
        let Some(day) = date(at(row, day_col)) else { continue };
        let exercise = text(at(row, exercise_col));
        if exercise.is_empty() {
            continue;
        }
        let key = (day, text(at(row, workout_col)));
        let kg = kilograms(row, weight);
        let count = match number(at(row, sets_col)) {
            Some(n) if n != 0.0 => n.trunc() as i64,
            _ => 1,
        };
        let reps = number(at(row, reps_col));
        let set = StrengthSet { exercise, set_type: None, weight_kg: kg, reps, rir: None };
        let sets = grouped.entry(key.clone()).or_default();
        for _ in 0..count.clamp(1, 50) {
            sets.push(set.clone());
        }
        if let Some(m) = number(at(row, duration_col)) {
            let longest = minutes.entry(key).or_insert(0.0);
            *longest = longest.max(m);
        }
    }
    if grouped.is_empty() {
        return Err(ImportRejected::CsvWithoutRows);
    }
    let workouts: Vec<Workout> = grouped
        .into_iter()
        .map(|((day, name), sets)| {
            let seconds = minutes.get(&(day, name.clone())).filter(|m| **m != 0.0).map(|m| m * 60.0);
            workout(day, name, seconds, sets)
        })
        .collect();
    let (first, last) = span(workouts.iter().map(|w| w.day)).expect("a workout");
    let legs = legs_from_names(&workouts, CSV_SOURCE);
    Ok(Export { source: CSV_SOURCE, first, last, nutrition: None, workouts: Some(workouts), legs })
}

/// Reads an export or a CSV, told apart by content (an `.xlsx` file is a zip archive).
pub fn read_file(data: &[u8]) -> Result<Export, ImportRejected> {
    if data.iter().all(|b| b" \t\n\r\x0b\x0c".contains(b)) {
        return Err(ImportRejected::EmptyFile);
    }
    if data.starts_with(b"PK") { read_export(data) } else { read_csv(data) }
}

// Days, times and the summary

/// The id of the `n`th workout (from 1) of a day: `2031-05-05#1`.
pub fn workout_id(day: NaiveDate, n: usize) -> String {
    format!("{}#{n}", day.format("%Y-%m-%d"))
}

/// An IANA time zone, from the time zone database built into the server (`jiff-tzdb`), so a day's offset is the same
/// on every machine whatever its system has.
#[derive(Debug, Clone)]
pub struct Zone {
    name: String,
    tz: jiff::tz::TimeZone,
}

impl Zone {
    /// The zone named `name` (`Europe/Paris`, `UTC`), if the database has it.
    pub fn get(name: &str) -> Option<Zone> {
        jiff::tz::TimeZone::get(name).ok().map(|tz| Zone { name: name.to_owned(), tz })
    }

    pub fn utc() -> Zone {
        Zone { name: "UTC".to_owned(), tz: jiff::tz::TimeZone::UTC }
    }

    /// A fixed offset of `offset_min` minutes east of UTC (a check-in's), named as `UTC+01:00`; `None` past ±25 hours.
    pub fn fixed(offset_min: i64) -> Option<Zone> {
        let seconds = i32::try_from(offset_min.checked_mul(60)?).ok()?;
        let offset = jiff::tz::Offset::from_seconds(seconds).ok()?;
        let sign = if offset_min < 0 { '-' } else { '+' };
        let (h, m) = (offset_min.abs() / 60, offset_min.abs() % 60);
        Some(Zone { name: format!("UTC{sign}{h:02}:{m:02}"), tz: jiff::tz::TimeZone::fixed(offset) })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The instant a local time names, and the offset then in minutes. A time that doesn't exist (in a clock change's
    /// gap) is read with the offset from before the change, and one that happens twice is the first, as Python's
    /// `zoneinfo` does (`fold=0`).
    pub fn instant(&self, local: NaiveDateTime) -> Option<(DateTime<Utc>, i64)> {
        let dt = jiff::civil::DateTime::new(
            i16::try_from(local.year()).ok()?,
            local.month() as i8,
            local.day() as i8,
            local.hour() as i8,
            local.minute() as i8,
            local.second() as i8,
            0,
        )
        .ok()?;
        let ts = self.tz.to_ambiguous_timestamp(dt).compatible().ok()?;
        let offset = i64::from(self.tz.to_offset(ts).seconds()) / 60;
        Some((DateTime::from_timestamp_millis(ts.as_millisecond())?, offset))
    }

    /// The local date and time at `at`.
    pub fn local(&self, at: DateTime<Utc>) -> NaiveDateTime {
        let Ok(ts) = jiff::Timestamp::from_millisecond(at.timestamp_millis()) else { return at.naive_utc() };
        let dt = self.tz.to_datetime(ts);
        NaiveDate::from_ymd_opt(i32::from(dt.year()), dt.month() as u32, dt.day() as u32)
            .and_then(|d| d.and_hms_opt(dt.hour() as u32, dt.minute() as u32, dt.second() as u32))
            .unwrap_or_else(|| at.naive_utc())
    }
}

/// A workout's start: local noon on its day (the export has no time of day), and the offset then in minutes.
pub fn local_noon(day: NaiveDate, zone: &Zone) -> (DateTime<Utc>, i64) {
    let noon = day.and_time(NaiveTime::from_hms_opt(12, 0, 0).expect("noon"));
    zone.instant(noon).unwrap_or_else(|| (noon.and_utc(), 0))
}

fn short_date(d: NaiveDate, with_year: bool) -> String {
    let base = format!("{} {}", d.format("%b"), d.day());
    if with_year { format!("{base}, {}", d.year()) } else { base }
}

/// What an import did, as kept for the user.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct LastImport {
    /// When it ran, Unix milliseconds.
    pub imported_at: i64,
    /// The IANA time zone it ran in.
    pub time_zone: String,
    pub source: String,
    pub first_date: String,
    pub last_date: String,
    pub workouts: i64,
    /// The nutrition days stored.
    pub days: i64,
    /// Nutrition values skipped: no person can have them, or their day is after today.
    pub skipped: i64,
}

impl LastImport {
    /// "Last import Feb 14: Jan 1 – Feb 14, 31 workouts", as Settings shows it. `on` is the import's local date.
    pub fn text(&self, on: NaiveDate) -> String {
        let (Ok(first), Ok(last)) = (self.first_date.parse::<NaiveDate>(), self.last_date.parse::<NaiveDate>()) else {
            return String::new();
        };
        let first_text = short_date(first, first.year() != last.year());
        let span = if first == last { first_text } else { format!("{first_text} – {}", short_date(last, false)) };
        let plural = |n: i64| if n != 1 { "s" } else { "" };
        let count = if self.workouts != 0 || self.days == 0 {
            format!("{} workout{}", self.workouts, plural(self.workouts))
        } else {
            format!("{} day{} of nutrition", self.days, plural(self.days))
        };
        format!("Last import {}: {span}, {count}", short_date(on, false))
    }

    /// [`LastImport::text`] on the import's date in its own time zone.
    pub fn summary(&self) -> String {
        let zone = Zone::get(&self.time_zone).unwrap_or_else(Zone::utc);
        let at = DateTime::from_timestamp_millis(self.imported_at).unwrap_or_default();
        self.text(zone.local(at).date())
    }
}

// Merging with other sources

/// A strength session as [`without_duplicates`] and [`leg_days`] see them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub source: String,
    pub source_id: String,
    pub sport: String,
    pub start: DateTime<Utc>,
    /// Its own UTC offset, if known.
    pub utc_offset_min: Option<i64>,
}

impl Session {
    /// The local day it started on: by its own offset, else by `tz`.
    pub fn local_day(&self, zone: &Zone) -> NaiveDate {
        match self.utc_offset_min {
            Some(offset) => (self.start.naive_utc() + chrono::TimeDelta::minutes(offset)).date(),
            None => zone.local(self.start).date(),
        }
    }
}

/// Drops imported workouts on days where another source (a watch) recorded as many strength sessions. The watch's
/// record has the real start time and heart rate; the import's sets stay stored.
pub fn without_duplicates(sessions: &[Session], zone: &Zone) -> Vec<Session> {
    let imported = |s: &Session| IMPORTED.contains(&s.source.as_str());
    let mut timed: BTreeMap<NaiveDate, usize> = BTreeMap::new();
    for s in sessions.iter().filter(|s| s.sport == SPORT && !imported(s)) {
        *timed.entry(s.local_day(zone)).or_default() += 1;
    }
    if timed.is_empty() {
        return sessions.to_vec();
    }
    let mut kept = Vec::new();
    for s in sessions {
        if s.sport == SPORT && imported(s) {
            let day = s.local_day(zone);
            if let Some(n) = timed.get_mut(&day).filter(|n| **n > 0) {
                *n -= 1;
                continue;
            }
        }
        kept.push(s.clone());
    }
    kept
}

/// A stored leg day.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct LegDayRow {
    pub source: String,
    pub local_date: String,
    pub leg_sets: f64,
    pub leg_volume_kg: Option<f64>,
}

/// Leg sets and volume per day, one source per day: MacroFactor's own figures first, then the CSV's.
pub fn leg_days(rows: &[LegDayRow]) -> BTreeMap<NaiveDate, LegDay> {
    let rank = |s: &str| IMPORTED.iter().position(|x| *x == s).unwrap_or(IMPORTED.len());
    let mut sorted: Vec<&LegDayRow> = rows.iter().collect();
    // Python's stable sort by rank, reversed: the best source is written last and wins.
    sorted.sort_by_key(|r| std::cmp::Reverse(rank(&r.source)));
    let mut days = BTreeMap::new();
    for r in sorted {
        if let Ok(d) = r.local_date.parse::<NaiveDate>() {
            let leg = LegDay { day: d, leg_sets: r.leg_sets, leg_volume_kg: r.leg_volume_kg, source: r.source.clone() };
            days.insert(d, leg);
        }
    }
    days
}

// Storage

/// Why storing or reading an import failed. No variant carries a value, so each can be logged as it is.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("the database refused the query or could not be reached")]
    Database(#[from] sqlx::Error),
}

/// A stored nutrition day, its fields in [`NUTRITION_FIELDS`] order.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct NutritionDayRow {
    pub source: String,
    pub local_date: String,
    pub calories_kcal: Option<f64>,
    pub carbohydrate_g: Option<f64>,
    pub protein_g: Option<f64>,
    pub fat_g: Option<f64>,
    pub weight_kg: Option<f64>,
    pub expenditure_kcal: Option<f64>,
    pub trend_weight_kg: Option<f64>,
    pub steps: Option<f64>,
    pub updated_at: i64,
}

/// A stored workout.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct WorkoutRow {
    pub source: String,
    pub workout_id: String,
    pub local_date: String,
    pub name: String,
    pub start_at: i64,
    pub utc_offset_min: i64,
    pub duration_s: f64,
    pub imported_at: i64,
}

/// A stored set.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct SetRow {
    pub source: String,
    pub workout_id: String,
    pub position: i64,
    pub exercise: String,
    pub set_type: Option<String>,
    pub warmup: i64,
    pub weight_kg: Option<f64>,
    pub reps: Option<f64>,
    pub rir: Option<f64>,
}

/// Everything the user's imports stored.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Stored {
    pub nutrition_days: Vec<NutritionDayRow>,
    pub workouts: Vec<WorkoutRow>,
    pub sets: Vec<SetRow>,
    pub leg_days: Vec<LegDayRow>,
    pub last_import: Option<LastImport>,
}

fn day_text(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// Stores `export` for the user, replacing what earlier imports from the same source stored for the days it covers,
/// in one transaction. `today` is the user's local date (`None`: no day is in the future); `now` is Unix milliseconds;
/// `zone` places each workout's local noon and is kept with the summary.
pub async fn save(
    pool: &AnyPool,
    user: &UserScope,
    export: &Export,
    zone: &Zone,
    now: i64,
    today: Option<NaiveDate>,
) -> Result<LastImport, ImportError> {
    let user_id = user.user_id();
    let source = export.source;
    let (first, last) = (day_text(export.first), day_text(export.last));
    let mut nutrition_days = 0i64;
    let mut skipped = 0i64;
    let mut tx = pool.begin().await?;

    if let Some(nutrition) = &export.nutrition {
        crate::query!(
            "DELETE FROM imported_nutrition_days
             WHERE user_id = $1 AND source = $2 AND local_date >= $3 AND local_date <= $4",
            user_id,
            source,
            &first,
            &last
        )
        .execute(&mut *tx)
        .await?;
        for (day, sent) in nutrition {
            if today.is_some_and(|t| *day > t) {
                skipped += sent.len() as i64;
                continue;
            }
            let value = |field: &str| sent.get(field).copied().filter(|v| plausible(field, *v));
            let kept = NUTRITION_FIELDS.iter().filter(|f| value(f).is_some()).count();
            skipped += (sent.len() - kept) as i64;
            if kept == 0 {
                continue;
            }
            nutrition_days += 1;
            let day = day_text(*day);
            crate::query!(
                "INSERT INTO imported_nutrition_days (user_id, source, local_date, calories_kcal, carbohydrate_g,
                     protein_g, fat_g, weight_kg, expenditure_kcal, trend_weight_kg, steps, updated_at)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
                user_id,
                source,
                &day,
                value("calories_kcal"),
                value("carbohydrate_g"),
                value("protein_g"),
                value("fat_g"),
                value("weight_kg"),
                value("expenditure_kcal"),
                value("trend_weight_kg"),
                value("steps"),
                now
            )
            .execute(&mut *tx)
            .await?;
        }
        if let Some(today) = today {
            // Days after today that an earlier import stored.
            let today = day_text(today);
            crate::query!(
                "DELETE FROM imported_nutrition_days WHERE user_id = $1 AND source = $2 AND local_date > $3",
                user_id,
                source,
                &today
            )
            .execute(&mut *tx)
            .await?;
        }
    }
    if export.workouts.is_some() {
        crate::query!(
            "DELETE FROM imported_strength_sets
             WHERE user_id = $1 AND source = $2 AND local_date >= $3 AND local_date <= $4",
            user_id,
            source,
            &first,
            &last
        )
        .execute(&mut *tx)
        .await?;
        crate::query!(
            "DELETE FROM imported_workouts
             WHERE user_id = $1 AND source = $2 AND local_date >= $3 AND local_date <= $4",
            user_id,
            source,
            &first,
            &last
        )
        .execute(&mut *tx)
        .await?;
    }
    if export.workouts.is_some() || !export.legs.is_empty() {
        crate::query!(
            "DELETE FROM imported_leg_days
             WHERE user_id = $1 AND source = $2 AND local_date >= $3 AND local_date <= $4",
            user_id,
            source,
            &first,
            &last
        )
        .execute(&mut *tx)
        .await?;
        for leg in export.legs.values() {
            let day = day_text(leg.day);
            crate::query!(
                "INSERT INTO imported_leg_days (user_id, source, local_date, leg_sets, leg_volume_kg)
                 VALUES ($1, $2, $3, $4, $5)",
                user_id,
                source,
                &day,
                leg.leg_sets,
                leg.leg_volume_kg
            )
            .execute(&mut *tx)
            .await?;
        }
    }
    let mut per_day: BTreeMap<NaiveDate, usize> = BTreeMap::new();
    for w in export.workouts.iter().flatten() {
        let n = per_day.entry(w.day).or_default();
        *n += 1;
        let id = workout_id(w.day, *n);
        let day = day_text(w.day);
        let (start, offset) = local_noon(w.day, zone);
        let start_at = start.timestamp_millis();
        crate::query!(
            "INSERT INTO imported_workouts (user_id, source, workout_id, local_date, name, start_at, utc_offset_min,
                 duration_s, imported_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
             ON CONFLICT (user_id, source, workout_id) DO UPDATE SET local_date = excluded.local_date,
                 name = excluded.name, start_at = excluded.start_at, utc_offset_min = excluded.utc_offset_min,
                 duration_s = excluded.duration_s, imported_at = excluded.imported_at",
            user_id,
            source,
            &id,
            &day,
            &w.name,
            start_at,
            offset,
            w.duration_s,
            now
        )
        .execute(&mut *tx)
        .await?;
        for (position, s) in w.sets.iter().enumerate() {
            let (position, warmup) = (position as i64, i64::from(s.warmup()));
            crate::query!(
                "INSERT INTO imported_strength_sets (user_id, source, workout_id, position, local_date, exercise,
                     set_type, warmup, weight_kg, reps, rir)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
                user_id,
                source,
                &id,
                position,
                &day,
                &s.exercise,
                &s.set_type,
                warmup,
                s.weight_kg,
                s.reps,
                s.rir
            )
            .execute(&mut *tx)
            .await?;
        }
    }
    let last_import = LastImport {
        imported_at: now,
        time_zone: zone.name().to_owned(),
        source: source.to_owned(),
        first_date: first,
        last_date: last,
        workouts: export.workouts.as_ref().map_or(0, |w| w.len() as i64),
        days: nutrition_days,
        skipped,
    };
    crate::query!(
        "INSERT INTO import_summaries (user_id, imported_at, time_zone, source, first_date, last_date, workouts, days,
             skipped)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (user_id) DO UPDATE SET imported_at = excluded.imported_at, time_zone = excluded.time_zone,
             source = excluded.source, first_date = excluded.first_date, last_date = excluded.last_date,
             workouts = excluded.workouts, days = excluded.days, skipped = excluded.skipped",
        user_id,
        last_import.imported_at,
        &last_import.time_zone,
        &last_import.source,
        &last_import.first_date,
        &last_import.last_date,
        last_import.workouts,
        last_import.days,
        last_import.skipped
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(last_import)
}

/// The user's last import, if any.
pub async fn last_import(pool: &AnyPool, user: &UserScope) -> Result<Option<LastImport>, ImportError> {
    let user_id = user.user_id();
    Ok(crate::query_as!(
        LastImport,
        "SELECT imported_at, time_zone, source, first_date, last_date, workouts, days, skipped
         FROM import_summaries WHERE user_id = $1",
        user_id
    )
    .fetch_optional(pool)
    .await?)
}

/// The user's imported workouts on local dates `from` to `to` (inclusive, `YYYY-MM-DD`), from every source, oldest
/// first.
pub async fn workouts(pool: &AnyPool, user: &UserScope, from: &str, to: &str) -> Result<Vec<WorkoutRow>, sqlx::Error> {
    crate::query_as!(
        WorkoutRow,
        "SELECT source, workout_id, local_date, name, start_at, utc_offset_min, duration_s, imported_at
         FROM imported_workouts
         WHERE user_id = $1 AND local_date >= $2 AND local_date <= $3
         ORDER BY start_at, source, workout_id",
        user.user_id(),
        from,
        to
    )
    .fetch_all(pool)
    .await
}

/// The user's imported nutrition days on local dates `from` to `to` (inclusive, `YYYY-MM-DD`), from every source,
/// oldest first.
pub async fn nutrition_days(
    pool: &AnyPool,
    user: &UserScope,
    from: &str,
    to: &str,
) -> Result<Vec<NutritionDayRow>, sqlx::Error> {
    crate::query_as!(
        NutritionDayRow,
        "SELECT source, local_date, calories_kcal, carbohydrate_g, protein_g, fat_g, weight_kg, expenditure_kcal,
                trend_weight_kg, steps, updated_at
         FROM imported_nutrition_days
         WHERE user_id = $1 AND local_date >= $2 AND local_date <= $3
         ORDER BY local_date, source",
        user.user_id(),
        from,
        to
    )
    .fetch_all(pool)
    .await
}

/// The user's imported workout `workout_id` from `source` (`macrofactor`, `workouts-csv`), if they have it.
pub async fn imported_workout(
    pool: &AnyPool,
    user: &UserScope,
    source: &str,
    workout_id: &str,
) -> Result<Option<WorkoutRow>, sqlx::Error> {
    crate::query_as!(
        WorkoutRow,
        "SELECT source, workout_id, local_date, name, start_at, utc_offset_min, duration_s, imported_at
         FROM imported_workouts
         WHERE user_id = $1 AND source = $2 AND workout_id = $3",
        user.user_id(),
        source,
        workout_id
    )
    .fetch_optional(pool)
    .await
}

/// The sets of the user's imported workouts on local dates `from` to `to` (inclusive, `YYYY-MM-DD`), each workout's in
/// order.
pub async fn sets(pool: &AnyPool, user: &UserScope, from: &str, to: &str) -> Result<Vec<SetRow>, sqlx::Error> {
    crate::query_as!(
        SetRow,
        "SELECT source, workout_id, position, exercise, set_type, warmup, weight_kg, reps, rir
         FROM imported_strength_sets
         WHERE user_id = $1 AND local_date >= $2 AND local_date <= $3
         ORDER BY source, workout_id, position",
        user.user_id(),
        from,
        to
    )
    .fetch_all(pool)
    .await
}

/// Everything the user's imports stored, for the account export (inside its transaction) and the tests.
pub async fn stored(conn: &mut sqlx::AnyConnection, user: &UserScope) -> Result<Stored, sqlx::Error> {
    let user_id = user.user_id();
    let nutrition_days = crate::query_as!(
        NutritionDayRow,
        "SELECT source, local_date, calories_kcal, carbohydrate_g, protein_g, fat_g, weight_kg, expenditure_kcal,
                trend_weight_kg, steps, updated_at
         FROM imported_nutrition_days WHERE user_id = $1 ORDER BY source, local_date",
        user_id
    )
    .fetch_all(&mut *conn)
    .await?;
    let workouts = crate::query_as!(
        WorkoutRow,
        "SELECT source, workout_id, local_date, name, start_at, utc_offset_min, duration_s, imported_at
         FROM imported_workouts WHERE user_id = $1 ORDER BY source, workout_id",
        user_id
    )
    .fetch_all(&mut *conn)
    .await?;
    let sets = crate::query_as!(
        SetRow,
        "SELECT source, workout_id, position, exercise, set_type, warmup, weight_kg, reps, rir
         FROM imported_strength_sets WHERE user_id = $1 ORDER BY source, workout_id, position",
        user_id
    )
    .fetch_all(&mut *conn)
    .await?;
    let leg_days = crate::query_as!(
        LegDayRow,
        "SELECT source, local_date, leg_sets, leg_volume_kg
         FROM imported_leg_days WHERE user_id = $1 ORDER BY source, local_date",
        user_id
    )
    .fetch_all(&mut *conn)
    .await?;
    let last_import = crate::query_as!(
        LastImport,
        "SELECT imported_at, time_zone, source, first_date, last_date, workouts, days, skipped
         FROM import_summaries WHERE user_id = $1",
        user_id
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(Stored { nutrition_days, workouts, sets, leg_days, last_import })
}

/// Deletes everything the user's imports stored, inside the account delete's transaction.
pub async fn delete_all(tx: &mut sqlx::AnyConnection, user: &UserScope) -> Result<(), sqlx::Error> {
    let user_id = user.user_id();
    crate::query!("DELETE FROM imported_strength_sets WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM imported_workouts WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM imported_leg_days WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM imported_nutrition_days WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    crate::query!("DELETE FROM import_summaries WHERE user_id = $1", user_id).execute(&mut *tx).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_is_pythons() {
        assert_eq!(round(2.675, 2), 2.67);
        assert_eq!(round(0.125, 2), 0.12);
        assert_eq!(round(0.375, 2), 0.38);
        assert_eq!(round(77.6604, 2), 77.66);
        assert_eq!(round(2943.805, 1), 2943.8);
    }

    #[test]
    fn headers_split_name_and_unit() {
        let h = |s: &str| header(&Value::Text(s.to_owned()));
        assert_eq!(h("Trend Weight (lb)"), ("trend weight".to_owned(), "lb".to_owned()));
        assert_eq!(h("  Set   Type "), ("set type".to_owned(), String::new()));
        assert_eq!(h("Weight ( KG )"), ("weight".to_owned(), "kg".to_owned()));
        assert_eq!(h("a (b) (c)"), ("a (b)".to_owned(), "c".to_owned()));
        assert_eq!(header(&Value::Int(0)), (String::new(), String::new()));
    }
}
