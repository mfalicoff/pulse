//! Samples from the phone's health store (Health Connect, HealthKit), per user: food, weight, body fat, workouts, the
//! menstrual cycle, steps and sleep, uploaded in batches by the app (`POST /api/v1/health/samples`,
//! [`handlers`]). See `docs/pulse/data-sources.md`, "Health Connect and HealthKit".
//!
//! One row per platform record, keyed by the user, the [`Source`] and the platform's record id, so uploads are
//! idempotent: a record sent again with the same content changes nothing, an edited one replaces its row, and a deleted
//! one deletes it. Every public function takes the [`UserScope`] the data belongs to, and every query is scoped to it.
//!
//! Food entries stamped with one bulk sync time are marked `time_unknown` ([`bulk_stamped`]): the meal timing rules
//! leave them out.

pub mod handlers;

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use sqlx::AnyPool;

use crate::instant;
use crate::scope::UserScope;

/// How many food entries at one instant mean the instant is a bulk sync time, whatever their meal types.
pub const BULK_STAMP_ENTRIES: usize = 6;

/// The health store a sample comes from. Record ids are unique within a source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    HealthConnect,
    Healthkit,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::HealthConnect => "health_connect",
            Source::Healthkit => "healthkit",
        }
    }
}

/// What a sample measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Nutrition,
    Weight,
    BodyFat,
    Workout,
    MenstruationPeriod,
    MenstruationFlow,
    Steps,
    Sleep,
}

impl Kind {
    pub const ALL: [Kind; 8] = [
        Kind::Nutrition,
        Kind::Weight,
        Kind::BodyFat,
        Kind::Workout,
        Kind::MenstruationPeriod,
        Kind::MenstruationFlow,
        Kind::Steps,
        Kind::Sleep,
    ];

    /// The name in the API and in the `kind` column.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Nutrition => "nutrition",
            Kind::Weight => "weight",
            Kind::BodyFat => "body_fat",
            Kind::Workout => "workout",
            Kind::MenstruationPeriod => "menstruation_period",
            Kind::MenstruationFlow => "menstruation_flow",
            Kind::Steps => "steps",
            Kind::Sleep => "sleep",
        }
    }

    pub fn parse(name: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MealType {
    Unknown,
    Breakfast,
    Lunch,
    Dinner,
    Snack,
}

/// One food entry's amounts. At least one is set.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Nutrition {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meal_type: Option<MealType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub energy_kcal: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protein_g: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carbohydrate_g: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fat_g: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fibre_g: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alcohol_g: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Weight {
    pub kg: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BodyFat {
    pub percent: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Workout {
    pub activity_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Flow {
    Unknown,
    Light,
    Medium,
    Heavy,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MenstruationFlow {
    pub flow: Flow,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Steps {
    pub count: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SleepStageKind {
    Unknown,
    Awake,
    InBed,
    OutOfBed,
    Asleep,
    Light,
    Deep,
    Rem,
}

/// A sleep stage, its instants as Unix milliseconds (UTC).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SleepStage {
    pub stage: SleepStageKind,
    pub start_at: i64,
    pub end_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Sleep {
    #[serde(default)]
    pub stages: Vec<SleepStage>,
}

/// A sample's values, by kind: what the `data` column holds, as JSON.
#[derive(Debug, Clone, PartialEq)]
pub enum Values {
    Nutrition(Nutrition),
    Weight(Weight),
    BodyFat(BodyFat),
    Workout(Workout),
    MenstruationPeriod,
    MenstruationFlow(MenstruationFlow),
    Steps(Steps),
    Sleep(Sleep),
}

impl Values {
    pub fn kind(&self) -> Kind {
        match self {
            Values::Nutrition(_) => Kind::Nutrition,
            Values::Weight(_) => Kind::Weight,
            Values::BodyFat(_) => Kind::BodyFat,
            Values::Workout(_) => Kind::Workout,
            Values::MenstruationPeriod => Kind::MenstruationPeriod,
            Values::MenstruationFlow(_) => Kind::MenstruationFlow,
            Values::Steps(_) => Kind::Steps,
            Values::Sleep(_) => Kind::Sleep,
        }
    }

    /// The `data` column: the values as compact JSON, in a fixed field order, so equal values store equal text.
    fn to_json(&self) -> String {
        let json = match self {
            Values::Nutrition(v) => serde_json::to_string(v),
            Values::Weight(v) => serde_json::to_string(v),
            Values::BodyFat(v) => serde_json::to_string(v),
            Values::Workout(v) => serde_json::to_string(v),
            Values::MenstruationPeriod => Ok("{}".to_owned()),
            Values::MenstruationFlow(v) => serde_json::to_string(v),
            Values::Steps(v) => serde_json::to_string(v),
            Values::Sleep(v) => serde_json::to_string(v),
        };
        // Plain structs of numbers, strings and enums always serialize.
        json.unwrap_or_else(|_| "{}".to_owned())
    }

    fn from_json(kind: Kind, json: &str) -> Result<Values, serde_json::Error> {
        Ok(match kind {
            Kind::Nutrition => Values::Nutrition(serde_json::from_str(json)?),
            Kind::Weight => Values::Weight(serde_json::from_str(json)?),
            Kind::BodyFat => Values::BodyFat(serde_json::from_str(json)?),
            Kind::Workout => Values::Workout(serde_json::from_str(json)?),
            Kind::MenstruationPeriod => Values::MenstruationPeriod,
            Kind::MenstruationFlow => Values::MenstruationFlow(serde_json::from_str(json)?),
            Kind::Steps => Values::Steps(serde_json::from_str(json)?),
            Kind::Sleep => Values::Sleep(serde_json::from_str(json)?),
        })
    }
}

/// A sample as uploaded, checked.
#[derive(Debug, Clone, PartialEq)]
pub struct NewSample {
    pub record_id: String,
    /// Unix milliseconds, UTC.
    pub start_at: i64,
    pub end_at: Option<i64>,
    pub utc_offset_min: i64,
    /// The app that wrote the record (an Android package name, an iOS bundle id).
    pub origin: Option<String>,
    pub values: Values,
}

/// A stored sample.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredSample {
    pub source: Source,
    pub record_id: String,
    pub start_at: i64,
    pub end_at: Option<i64>,
    pub utc_offset_min: i64,
    /// `YYYY-MM-DD`: `start_at` at `utc_offset_min`.
    pub local_date: String,
    pub origin: Option<String>,
    pub values: Values,
    /// A food entry stamped with a bulk sync time rather than when it was logged.
    pub time_unknown: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

/// What a batch did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Applied {
    /// Samples the user didn't have.
    pub stored: i64,
    /// Samples that replaced a changed record.
    pub updated: i64,
    /// Samples the user already had as they are.
    pub unchanged: i64,
    /// Records deleted.
    pub deleted: i64,
}

/// Why reading or writing samples failed. No variant carries a value, so each can be logged as it is.
#[derive(Debug, thiserror::Error)]
pub enum SampleError {
    #[error("the database refused the query or could not be reached")]
    Database(#[from] sqlx::Error),
    #[error("a stored sample could not be read")]
    Corrupt,
}

#[derive(sqlx::FromRow)]
struct Existing {
    kind: String,
    start_at: i64,
    end_at: Option<i64>,
    utc_offset_min: i64,
    origin: Option<String>,
    data: String,
}

#[derive(sqlx::FromRow)]
struct Removed {
    kind: String,
    start_at: i64,
}

#[derive(sqlx::FromRow)]
struct Row {
    source: String,
    record_id: String,
    kind: String,
    start_at: i64,
    end_at: Option<i64>,
    utc_offset_min: i64,
    local_date: String,
    origin: Option<String>,
    data: String,
    time_unknown: i64,
    created_at: i64,
    updated_at: i64,
}

impl Row {
    fn into_stored(self) -> Result<StoredSample, SampleError> {
        let source = match self.source.as_str() {
            "health_connect" => Source::HealthConnect,
            "healthkit" => Source::Healthkit,
            _ => return Err(SampleError::Corrupt),
        };
        let kind = Kind::parse(&self.kind).ok_or(SampleError::Corrupt)?;
        let values = Values::from_json(kind, &self.data).map_err(|_| SampleError::Corrupt)?;
        Ok(StoredSample {
            source,
            record_id: self.record_id,
            start_at: self.start_at,
            end_at: self.end_at,
            utc_offset_min: self.utc_offset_min,
            local_date: self.local_date,
            origin: self.origin,
            values,
            time_unknown: self.time_unknown != 0,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

/// Applies one upload for `user` from `source`, in one transaction: each sample is stored, replaces its changed
/// record, or is left as it is; then each id in `deleted` deletes its record (an id the user doesn't have is ignored).
/// Last, the food entries at every instant the batch touched are marked `time_unknown` or not ([`bulk_stamped`]).
pub async fn apply(
    pool: &AnyPool,
    user: &UserScope,
    source: Source,
    samples: &[NewSample],
    deleted: &[String],
    at: i64,
) -> Result<Applied, SampleError> {
    let user_id = user.user_id();
    let source_name = source.as_str();
    let nutrition = Kind::Nutrition.as_str();
    let mut applied = Applied::default();
    // The instants whose food entries changed, to decide again whether each is a bulk sync time.
    let mut food_instants = BTreeSet::new();
    let mut tx = pool.begin().await?;

    for sample in samples {
        let kind = sample.values.kind().as_str();
        let data = sample.values.to_json();
        let existing = crate::query_as!(
            Existing,
            "SELECT kind, start_at, end_at, utc_offset_min, origin, data FROM health_samples
             WHERE user_id = $1 AND source = $2 AND record_id = $3",
            user_id,
            source_name,
            &sample.record_id
        )
        .fetch_optional(&mut *tx)
        .await?;
        match &existing {
            Some(old)
                if old.kind == kind
                    && old.start_at == sample.start_at
                    && old.end_at == sample.end_at
                    && old.utc_offset_min == sample.utc_offset_min
                    && old.origin == sample.origin
                    && old.data == data =>
            {
                applied.unchanged += 1;
                continue;
            }
            Some(old) => {
                applied.updated += 1;
                if old.kind == nutrition {
                    food_instants.insert(old.start_at);
                }
            }
            None => applied.stored += 1,
        }
        if kind == nutrition {
            food_instants.insert(sample.start_at);
        }
        let local_date = instant::local_date(sample.start_at, sample.utc_offset_min);
        crate::query!(
            "INSERT INTO health_samples
                (user_id, source, record_id, kind, start_at, end_at, utc_offset_min, local_date, origin, data,
                 time_unknown, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, 0, $11, $11)
             ON CONFLICT (user_id, source, record_id) DO UPDATE SET
                kind = excluded.kind, start_at = excluded.start_at, end_at = excluded.end_at,
                utc_offset_min = excluded.utc_offset_min, local_date = excluded.local_date, origin = excluded.origin,
                data = excluded.data, time_unknown = 0, updated_at = excluded.updated_at",
            user_id,
            source_name,
            &sample.record_id,
            kind,
            sample.start_at,
            sample.end_at,
            sample.utc_offset_min,
            local_date,
            sample.origin.as_deref(),
            data,
            at
        )
        .execute(&mut *tx)
        .await?;
    }

    for record_id in deleted {
        let removed = crate::query_as!(
            Removed,
            "DELETE FROM health_samples WHERE user_id = $1 AND source = $2 AND record_id = $3
             RETURNING kind, start_at",
            user_id,
            source_name,
            record_id
        )
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(removed) = removed {
            applied.deleted += 1;
            if removed.kind == nutrition {
                food_instants.insert(removed.start_at);
            }
        }
    }

    for start_at in food_instants {
        let entries = crate::query_scalar!(
            String,
            "SELECT data FROM health_samples WHERE user_id = $1 AND source = $2 AND kind = $3 AND start_at = $4",
            user_id,
            source_name,
            nutrition,
            start_at
        )
        .fetch_all(&mut *tx)
        .await?;
        let meal_types: Vec<Option<MealType>> =
            entries.iter().map(|data| serde_json::from_str::<Nutrition>(data).ok().and_then(|n| n.meal_type)).collect();
        let time_unknown = i64::from(bulk_stamped(&meal_types));
        crate::query!(
            "UPDATE health_samples SET time_unknown = $1
             WHERE user_id = $2 AND source = $3 AND kind = $4 AND start_at = $5",
            time_unknown,
            user_id,
            source_name,
            nutrition,
            start_at
        )
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;
    Ok(applied)
}

/// Whether food entries sharing one exact instant were stamped with a bulk sync time rather than logged then
/// (`docs/pulse/data-sources.md`): [`BULK_STAMP_ENTRIES`] or more of them, or two or more across different meals.
/// `meal_types` holds each entry's meal type, if it has one.
pub fn bulk_stamped(meal_types: &[Option<MealType>]) -> bool {
    let meals: BTreeSet<MealType> = meal_types.iter().flatten().copied().filter(|m| *m != MealType::Unknown).collect();
    meal_types.len() >= BULK_STAMP_ENTRIES || (meal_types.len() >= 2 && meals.len() >= 2)
}

/// The user's samples of `kind` that start in `[from, to)` (Unix milliseconds, UTC), oldest first, from every source.
pub async fn list(
    pool: &AnyPool,
    user: &UserScope,
    kind: Kind,
    from: i64,
    to: i64,
) -> Result<Vec<StoredSample>, SampleError> {
    let rows = crate::query_as!(
        Row,
        "SELECT source, record_id, kind, start_at, end_at, utc_offset_min, local_date, origin, data, time_unknown,
                created_at, updated_at
         FROM health_samples
         WHERE user_id = $1 AND kind = $2 AND start_at >= $3 AND start_at < $4
         ORDER BY start_at, source, record_id",
        user.user_id(),
        kind.as_str(),
        from,
        to
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(Row::into_stored).collect()
}

/// The user's sample with this record id from `source` (`health_connect`, `healthkit`), if they have it.
pub async fn get(
    pool: &AnyPool,
    user: &UserScope,
    source: &str,
    record_id: &str,
) -> Result<Option<StoredSample>, SampleError> {
    let row = crate::query_as!(
        Row,
        "SELECT source, record_id, kind, start_at, end_at, utc_offset_min, local_date, origin, data, time_unknown,
                created_at, updated_at
         FROM health_samples
         WHERE user_id = $1 AND source = $2 AND record_id = $3",
        user.user_id(),
        source,
        record_id
    )
    .fetch_optional(pool)
    .await?;
    row.map(Row::into_stored).transpose()
}

/// How many samples the user has, of every kind and source.
pub async fn count(pool: &AnyPool, user: &UserScope) -> Result<i64, SampleError> {
    let n = crate::query_scalar!(
        i64,
        r#"SELECT count(*) AS "count!" FROM health_samples WHERE user_id = $1"#,
        user.user_id()
    )
    .fetch_one(pool)
    .await?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_round_trip_their_names() {
        for kind in Kind::ALL {
            assert_eq!(Kind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(Kind::parse("blood_pressure"), None);
    }

    #[test]
    fn values_store_as_compact_json_and_read_back() {
        let values = [
            Values::Nutrition(Nutrition {
                meal_type: Some(MealType::Lunch),
                energy_kcal: Some(512.5),
                protein_g: Some(31.0),
                ..Nutrition::default()
            }),
            Values::Weight(Weight { kg: 70.25 }),
            Values::BodyFat(BodyFat { percent: 18.5 }),
            Values::Workout(Workout { activity_type: "strength_training".to_owned(), title: Some("Day A".to_owned()) }),
            Values::MenstruationPeriod,
            Values::MenstruationFlow(MenstruationFlow { flow: Flow::Medium }),
            Values::Steps(Steps { count: 1234 }),
            Values::Sleep(Sleep {
                stages: vec![SleepStage { stage: SleepStageKind::Deep, start_at: 1_000, end_at: 61_000 }],
            }),
        ];
        for v in values {
            let json = v.to_json();
            assert_eq!(Values::from_json(v.kind(), &json).unwrap(), v);
        }
        let food = Values::Nutrition(Nutrition { energy_kcal: Some(100.0), ..Nutrition::default() });
        assert_eq!(food.to_json(), r#"{"energy_kcal":100.0}"#);
    }

    #[test]
    fn many_entries_or_several_meals_at_one_instant_are_a_bulk_stamp() {
        use MealType::*;
        // One meal of several foods logged together keeps its time.
        assert!(!bulk_stamped(&[Some(Lunch); 5]));
        assert!(!bulk_stamped(&[None, None, None]));
        assert!(!bulk_stamped(&[Some(Lunch), Some(Unknown), None]));
        assert!(!bulk_stamped(&[Some(Dinner)]));
        // A day's meals at one instant, or many entries, were stamped in bulk.
        assert!(bulk_stamped(&[Some(Breakfast), Some(Lunch)]));
        assert!(bulk_stamped(&[Some(Lunch); BULK_STAMP_ENTRIES]));
        assert!(bulk_stamped(&[None; BULK_STAMP_ENTRIES]));
    }
}
