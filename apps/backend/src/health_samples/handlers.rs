//! `POST /api/v1/health/samples`: the app's batched uploads from Health Connect and HealthKit
//! (`contracts/openapi.yaml`, `HealthSampleBatch`).
//!
//! The envelope (the source, the number of samples and deletions, the deletion ids) is checked first, and a wrong one
//! refuses the whole batch. Each sample is then read and checked on its own: one that is malformed or out of range is
//! skipped and listed in the answer's `rejected`, so a single odd record written by another app can't block a user's
//! uploads. Messages name the field, never its value.

use axum::Json;
use axum::extract::{Extension, State};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    BodyFat, Kind, MenstruationFlow, NewSample, Nutrition, Sleep, SleepStage, SleepStageKind, Source, Steps, Values,
    Weight, Workout,
};
use crate::app::AppState;
use crate::auth::AuthUser;
use crate::db;
use crate::error::{ApiError, FieldError};
use crate::instant;
use crate::json::ApiJson;
use crate::request_id::RequestId;

/// The most samples one batch takes.
pub const MAX_SAMPLES: usize = 1000;
/// The most deletions one batch takes.
pub const MAX_DELETIONS: usize = 1000;
/// The longest record id accepted, in characters.
pub const MAX_RECORD_ID_CHARS: usize = 256;
/// The longest origin (package name, bundle id) accepted, in characters.
pub const MAX_ORIGIN_CHARS: usize = 256;
/// The longest workout activity type accepted, in characters.
pub const MAX_ACTIVITY_TYPE_CHARS: usize = 100;
/// The longest workout title accepted, in characters.
pub const MAX_TITLE_CHARS: usize = 200;
/// The most sleep stages one sleep sample takes.
pub const MAX_SLEEP_STAGES: usize = 500;
/// The largest UTC offset, in minutes either way (UTC+14 and UTC-12 are the extremes in use).
pub const MAX_UTC_OFFSET_MIN: i64 = 14 * 60;
/// The longest a sample may span.
pub const MAX_SPAN_MS: i64 = 31 * DAY_MS;
/// How far in the future a sample may start (clocks and time zones disagree a little).
pub const MAX_FUTURE_MS: i64 = DAY_MS;
/// The largest food amount accepted, in kcal or grams.
pub const MAX_NUTRIENT: f64 = 100_000.0;
/// The heaviest weight accepted, in kilograms.
pub const MAX_WEIGHT_KG: f64 = 1000.0;
/// The most steps one sample may count.
pub const MAX_STEPS: i64 = 1_000_000;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Deserialize)]
pub struct BatchRequest {
    pub source: String,
    /// Read one by one, so a malformed sample rejects only itself.
    pub samples: Vec<Value>,
    #[serde(default)]
    pub deleted_record_ids: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct UploadResult {
    pub stored: i64,
    pub updated: i64,
    pub unchanged: i64,
    pub deleted: i64,
    pub rejected: Vec<RejectedSample>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RejectedSample {
    pub index: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record_id: Option<String>,
    pub field: String,
    pub message: String,
}

/// A sample as the API writes it, before it is checked.
#[derive(Debug, Deserialize)]
struct RawSample {
    record_id: String,
    kind: String,
    start: String,
    #[serde(default)]
    end: Option<String>,
    utc_offset_min: i64,
    #[serde(default)]
    origin: Option<String>,
    #[serde(default)]
    nutrition: Option<Nutrition>,
    #[serde(default)]
    weight: Option<Weight>,
    #[serde(default)]
    body_fat: Option<BodyFat>,
    #[serde(default)]
    workout: Option<Workout>,
    #[serde(default)]
    menstruation_flow: Option<MenstruationFlow>,
    #[serde(default)]
    steps: Option<Steps>,
    #[serde(default)]
    sleep: Option<RawSleep>,
}

#[derive(Debug, Deserialize)]
struct RawSleep {
    #[serde(default)]
    stages: Vec<RawStage>,
}

#[derive(Debug, Deserialize)]
struct RawStage {
    stage: SleepStageKind,
    start: String,
    end: String,
}

/// Why a sample was skipped: the field's path within the sample and a message that never holds its value.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Refusal {
    field: String,
    message: &'static str,
}

fn refuse(field: impl Into<String>, message: &'static str) -> Refusal {
    Refusal { field: field.into(), message }
}

/// `POST /api/v1/health/samples`: stores, updates and deletes the user's samples from one health store.
pub async fn upload(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    ApiJson(req): ApiJson<BatchRequest>,
) -> Result<Json<UploadResult>, ApiError> {
    let source = check_envelope(&req).map_err(|fields| ApiError::invalid_request(fields, &id))?;

    let now = db::now_ms();
    let mut samples = Vec::with_capacity(req.samples.len());
    let mut rejected = Vec::new();
    for (index, raw) in req.samples.into_iter().enumerate() {
        let record_id = usable_record_id(&raw);
        match parse_sample(raw, now) {
            Ok(sample) => samples.push(sample),
            Err(refusal) => rejected.push(RejectedSample {
                index,
                record_id,
                field: refusal.field,
                message: refusal.message.to_owned(),
            }),
        }
    }

    let applied =
        super::apply(&state.db, &auth.scope, source, &samples, &req.deleted_record_ids, now).await.map_err(|_| {
            tracing::error!("storing health samples failed");
            ApiError::internal(&id)
        })?;
    tracing::info!(
        source = source.as_str(),
        stored = applied.stored,
        updated = applied.updated,
        unchanged = applied.unchanged,
        deleted = applied.deleted,
        rejected = rejected.len(),
        "health samples uploaded"
    );
    // A workout stored, changed or deleted may change the plan: the adaptation rules run next.
    let brings_workout =
        samples.iter().any(|s| matches!(s.values, Values::Workout(_))) && applied.stored + applied.updated > 0;
    if brings_workout || applied.deleted > 0 {
        crate::plans::adapt::request(&state.db, &auth.scope, now).await;
    }
    Ok(Json(UploadResult {
        stored: applied.stored,
        updated: applied.updated,
        unchanged: applied.unchanged,
        deleted: applied.deleted,
        rejected,
    }))
}

/// The batch's source, or every refused envelope field.
fn check_envelope(req: &BatchRequest) -> Result<Source, Vec<FieldError>> {
    let mut fields = Vec::new();
    let source = match req.source.as_str() {
        "health_connect" => Some(Source::HealthConnect),
        "healthkit" => Some(Source::Healthkit),
        _ => {
            fields.push(FieldError::new("source", "Use health_connect or healthkit."));
            None
        }
    };
    if req.samples.len() > MAX_SAMPLES {
        fields.push(FieldError::new("samples", "Send at most 1000 samples per batch."));
    }
    if req.deleted_record_ids.len() > MAX_DELETIONS {
        fields.push(FieldError::new("deleted_record_ids", "Send at most 1000 deletions per batch."));
    } else {
        for (i, record_id) in req.deleted_record_ids.iter().enumerate() {
            if !record_id_ok(record_id) {
                fields.push(FieldError::new(&format!("deleted_record_ids[{i}]"), "Use 1 to 256 characters."));
            }
        }
    }
    match source {
        Some(source) if fields.is_empty() => Ok(source),
        _ => Err(fields),
    }
}

fn record_id_ok(record_id: &str) -> bool {
    !record_id.trim().is_empty() && record_id.chars().count() <= MAX_RECORD_ID_CHARS
}

/// The sample's record id, when it has one worth echoing back.
fn usable_record_id(raw: &Value) -> Option<String> {
    raw.get("record_id").and_then(Value::as_str).filter(|r| record_id_ok(r)).map(str::to_owned)
}

/// Reads and checks one sample. `now` is Unix milliseconds, UTC.
fn parse_sample(raw: Value, now: i64) -> Result<NewSample, Refusal> {
    let raw: RawSample = serde_path_to_error::deserialize(raw).map_err(|err| {
        let path = err.path().to_string();
        let inner = err.inner().to_string();
        // serde's "missing field `name`" names the field only; every other message can quote the value.
        match inner.strip_prefix("missing field `").and_then(|rest| rest.split_once('`')) {
            Some((name, _)) => refuse(join(&path, name), "This field is required."),
            None => refuse(path, "This field has the wrong type or value."),
        }
    })?;

    if !record_id_ok(&raw.record_id) {
        return Err(refuse("record_id", "Use 1 to 256 characters."));
    }
    let kind = Kind::parse(&raw.kind).ok_or_else(|| refuse("kind", "This kind of sample isn't supported."))?;
    let start_at = instant::parse_rfc3339(&raw.start).ok_or_else(|| refuse("start", "Use an RFC 3339 instant."))?;
    if start_at < 0 {
        return Err(refuse("start", "Use an instant after 1970."));
    }
    if start_at > now + MAX_FUTURE_MS {
        return Err(refuse("start", "This instant is more than a day in the future."));
    }
    let end_at = match &raw.end {
        None => None,
        Some(end) => Some(instant::parse_rfc3339(end).ok_or_else(|| refuse("end", "Use an RFC 3339 instant."))?),
    };
    if let Some(end_at) = end_at {
        check_span(start_at, end_at, "end")?;
    }
    if raw.utc_offset_min.abs() > MAX_UTC_OFFSET_MIN {
        return Err(refuse("utc_offset_min", "Use -840 to 840 minutes."));
    }
    if raw.origin.as_ref().is_some_and(|o| o.chars().count() > MAX_ORIGIN_CHARS) {
        return Err(refuse("origin", "Use at most 256 characters."));
    }

    let values = match kind {
        Kind::Nutrition => Values::Nutrition(check_nutrition(raw.nutrition.ok_or_else(|| missing("nutrition"))?)?),
        Kind::Weight => {
            let weight = raw.weight.ok_or_else(|| missing("weight"))?;
            if !(weight.kg > 0.0 && weight.kg <= MAX_WEIGHT_KG) {
                return Err(refuse("weight.kg", "Use more than 0 and at most 1000."));
            }
            Values::Weight(weight)
        }
        Kind::BodyFat => {
            let body_fat = raw.body_fat.ok_or_else(|| missing("body_fat"))?;
            if !(0.0..=100.0).contains(&body_fat.percent) {
                return Err(refuse("body_fat.percent", "Use 0 to 100."));
            }
            Values::BodyFat(body_fat)
        }
        Kind::Workout => {
            let workout = raw.workout.ok_or_else(|| missing("workout"))?;
            let chars = workout.activity_type.chars().count();
            if workout.activity_type.trim().is_empty() || chars > MAX_ACTIVITY_TYPE_CHARS {
                return Err(refuse("workout.activity_type", "Use 1 to 100 characters."));
            }
            if workout.title.as_ref().is_some_and(|t| t.chars().count() > MAX_TITLE_CHARS) {
                return Err(refuse("workout.title", "Use at most 200 characters."));
            }
            Values::Workout(workout)
        }
        Kind::MenstruationPeriod => Values::MenstruationPeriod,
        Kind::MenstruationFlow => {
            Values::MenstruationFlow(raw.menstruation_flow.ok_or_else(|| missing("menstruation_flow"))?)
        }
        Kind::Steps => {
            let steps = raw.steps.ok_or_else(|| missing("steps"))?;
            if !(0..=MAX_STEPS).contains(&steps.count) {
                return Err(refuse("steps.count", "Use 0 to 1000000."));
            }
            Values::Steps(steps)
        }
        Kind::Sleep => Values::Sleep(check_sleep(raw.sleep)?),
    };

    Ok(NewSample {
        record_id: raw.record_id,
        start_at,
        end_at,
        utc_offset_min: raw.utc_offset_min,
        origin: raw.origin,
        values,
    })
}

fn missing(field: &str) -> Refusal {
    refuse(field, "This kind of sample needs this field.")
}

fn join(path: &str, name: &str) -> String {
    if path == "." || path.is_empty() { name.to_owned() } else { format!("{path}.{name}") }
}

/// `end_at` is not before `start_at`, and at most [`MAX_SPAN_MS`] after it.
fn check_span(start_at: i64, end_at: i64, field: &str) -> Result<(), Refusal> {
    if end_at < start_at {
        return Err(refuse(field, "The end is before the start."));
    }
    if end_at - start_at > MAX_SPAN_MS {
        return Err(refuse(field, "A sample spans at most 31 days."));
    }
    Ok(())
}

fn check_nutrition(nutrition: Nutrition) -> Result<Nutrition, Refusal> {
    let amounts = [
        ("energy_kcal", nutrition.energy_kcal),
        ("protein_g", nutrition.protein_g),
        ("carbohydrate_g", nutrition.carbohydrate_g),
        ("fat_g", nutrition.fat_g),
        ("fibre_g", nutrition.fibre_g),
        ("alcohol_g", nutrition.alcohol_g),
    ];
    for (name, amount) in amounts {
        if amount.is_some_and(|a| !(0.0..=MAX_NUTRIENT).contains(&a)) {
            return Err(refuse(format!("nutrition.{name}"), "Use 0 to 100000."));
        }
    }
    if amounts.iter().all(|(_, amount)| amount.is_none()) {
        return Err(refuse("nutrition", "Give at least one amount."));
    }
    Ok(nutrition)
}

fn check_sleep(sleep: Option<RawSleep>) -> Result<Sleep, Refusal> {
    let Some(sleep) = sleep else { return Ok(Sleep::default()) };
    if sleep.stages.len() > MAX_SLEEP_STAGES {
        return Err(refuse("sleep.stages", "Send at most 500 stages."));
    }
    let mut stages = Vec::with_capacity(sleep.stages.len());
    for (i, stage) in sleep.stages.into_iter().enumerate() {
        let field = |name: &str| format!("sleep.stages[{i}].{name}");
        let start_at =
            instant::parse_rfc3339(&stage.start).ok_or_else(|| refuse(field("start"), "Use an RFC 3339 instant."))?;
        let end_at =
            instant::parse_rfc3339(&stage.end).ok_or_else(|| refuse(field("end"), "Use an RFC 3339 instant."))?;
        check_span(start_at, end_at, &field("end"))?;
        stages.push(SleepStage { stage: stage.stage, start_at, end_at });
    }
    Ok(Sleep { stages })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::health_samples::{Flow, MealType};

    /// 2026-03-02T06:15:00Z.
    const NOW: i64 = 1_772_432_100_000;

    fn sample(kind: &str, values: Value) -> Value {
        let mut s = json!({
            "record_id": "rec-1", "kind": kind, "start": "2026-03-02T06:00:00Z", "utc_offset_min": 60,
        });
        if let Value::Object(values) = values {
            s.as_object_mut().unwrap().extend(values);
        }
        s
    }

    fn refusal(raw: Value) -> (String, &'static str) {
        let r = parse_sample(raw, NOW).unwrap_err();
        (r.field, r.message)
    }

    #[test]
    fn reads_each_kind() {
        let food = sample("nutrition", json!({ "nutrition": { "meal_type": "lunch", "energy_kcal": 420.5 } }));
        let food = parse_sample(food, NOW).unwrap();
        assert_eq!(food.start_at, NOW - 15 * 60_000);
        assert_eq!(food.utc_offset_min, 60);
        assert_eq!(
            food.values,
            Values::Nutrition(Nutrition {
                meal_type: Some(MealType::Lunch),
                energy_kcal: Some(420.5),
                ..Nutrition::default()
            })
        );

        let flow = parse_sample(sample("menstruation_flow", json!({ "menstruation_flow": { "flow": "light" } })), NOW);
        assert_eq!(flow.unwrap().values, Values::MenstruationFlow(MenstruationFlow { flow: Flow::Light }));

        let period = sample("menstruation_period", json!({ "end": "2026-03-06T06:00:00Z" }));
        let period = parse_sample(period, NOW).unwrap();
        assert_eq!(period.values, Values::MenstruationPeriod);
        assert_eq!(period.end_at, Some(NOW - 15 * 60_000 + 4 * DAY_MS));

        let sleep = sample(
            "sleep",
            json!({
                "end": "2026-03-02T07:00:00Z",
                "sleep": { "stages": [{ "stage": "rem", "start": "2026-03-02T06:00:00Z", "end": "2026-03-02T06:30:00Z" }] },
            }),
        );
        let Values::Sleep(sleep) = parse_sample(sleep, NOW).unwrap().values else { panic!("not sleep") };
        assert_eq!(sleep.stages[0].stage, SleepStageKind::Rem);
        assert_eq!(sleep.stages[0].end_at - sleep.stages[0].start_at, 30 * 60_000);

        // A sleep session without stages, and fields a newer app sends, are fine.
        let bare = sample("sleep", json!({ "end": "2026-03-02T07:00:00Z", "heart_rate": 1 }));
        assert_eq!(parse_sample(bare, NOW).unwrap().values, Values::Sleep(Sleep::default()));
    }

    #[test]
    fn refuses_malformed_samples_by_field_without_their_values() {
        let cases = [
            (json!({ "kind": "weight" }), "record_id", "This field is required."),
            (
                sample("weight", json!({ "weight": { "kg": "seventy" } })),
                "weight.kg",
                "This field has the wrong type or value.",
            ),
            (
                sample("weight", json!({ "record_id": "" , "weight": { "kg": 70 } })),
                "record_id",
                "Use 1 to 256 characters.",
            ),
            (sample("blood_pressure", json!({})), "kind", "This kind of sample isn't supported."),
            (sample("weight", json!({})), "weight", "This kind of sample needs this field."),
            (sample("weight", json!({ "weight": { "kg": 0 } })), "weight.kg", "Use more than 0 and at most 1000."),
            (sample("body_fat", json!({ "body_fat": { "percent": 101 } })), "body_fat.percent", "Use 0 to 100."),
            (sample("steps", json!({ "steps": { "count": -1 } })), "steps.count", "Use 0 to 1000000."),
            (
                sample("nutrition", json!({ "nutrition": { "meal_type": "lunch" } })),
                "nutrition",
                "Give at least one amount.",
            ),
            (sample("nutrition", json!({ "nutrition": { "fat_g": -2 } })), "nutrition.fat_g", "Use 0 to 100000."),
            (
                sample("nutrition", json!({ "nutrition": { "energy_kcal": 1, "meal_type": "brunch" } })),
                "nutrition.meal_type",
                "This field has the wrong type or value.",
            ),
            (
                sample("workout", json!({ "workout": { "activity_type": " " } })),
                "workout.activity_type",
                "Use 1 to 100 characters.",
            ),
            (
                sample("weight", json!({ "start": "02/03/2026", "weight": { "kg": 70 } })),
                "start",
                "Use an RFC 3339 instant.",
            ),
            (
                sample("weight", json!({ "start": "2026-03-04T06:00:00Z", "weight": { "kg": 70 } })),
                "start",
                "This instant is more than a day in the future.",
            ),
            (
                sample("steps", json!({ "end": "2026-03-02T05:00:00Z", "steps": { "count": 1 } })),
                "end",
                "The end is before the start.",
            ),
            (
                sample("menstruation_period", json!({ "end": "2026-05-02T05:00:00Z" })),
                "end",
                "A sample spans at most 31 days.",
            ),
            (
                sample("weight", json!({ "utc_offset_min": 900, "weight": { "kg": 70 } })),
                "utc_offset_min",
                "Use -840 to 840 minutes.",
            ),
            (
                sample(
                    "sleep",
                    json!({ "sleep": { "stages": [{ "stage": "deep", "start": "2026-03-02T06:00:00Z", "end": "2026-03-02T05:00:00Z" }] } }),
                ),
                "sleep.stages[0].end",
                "The end is before the start.",
            ),
        ];
        for (raw, field, message) in cases {
            let shown = raw.to_string();
            assert_eq!(refusal(raw), (field.to_owned(), message), "{shown}");
        }
    }

    #[test]
    fn the_envelope_is_checked_whole() {
        let ok = BatchRequest { source: "healthkit".to_owned(), samples: vec![], deleted_record_ids: vec!["a".into()] };
        assert_eq!(check_envelope(&ok), Ok(Source::Healthkit));
        let bad = BatchRequest {
            source: "fitbit".to_owned(),
            samples: vec![Value::Null; MAX_SAMPLES + 1],
            deleted_record_ids: vec!["ok".to_owned(), String::new()],
        };
        let fields: Vec<String> = check_envelope(&bad).unwrap_err().into_iter().map(|f| f.field).collect();
        assert_eq!(fields, ["source", "samples", "deleted_record_ids[1]"]);
    }

    #[test]
    fn a_rejected_sample_echoes_only_a_usable_record_id() {
        assert_eq!(usable_record_id(&json!({ "record_id": "abc" })), Some("abc".to_owned()));
        assert_eq!(usable_record_id(&json!({ "record_id": "" })), None);
        assert_eq!(usable_record_id(&json!({ "record_id": 5 })), None);
        assert_eq!(usable_record_id(&json!("not an object")), None);
    }
}
