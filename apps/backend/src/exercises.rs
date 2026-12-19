//! Exercises and the muscles they train (`docs/pulse/scoring.md`, "Muscle readiness"; `docs/pulse/data-sources.md`,
//! "Strength workouts").
//!
//! Every exercise maps to muscles, each with a weight by its role: primary 1.0, secondary 0.5, stabiliser 0.25. The
//! built-in catalogue ([`catalogue`]) is shared by every user. An exercise it doesn't know is mapped once by the user as
//! a custom exercise, in `custom_exercises`: either the same as a catalogue exercise, or with its own muscles. A routine
//! exercise is found by the exercise the user picked for it or, without one, by its name ([`Resolver`]), so a mapping
//! made once serves every routine that names the exercise.
//!
//! Names match ignoring case, punctuation and word order ([`exercise_key`]): "Bench Press (Barbell)" is "Barbell Bench
//! Press". A user's own exercise wins over the catalogue's of the same name.
//!
//! Every repository function takes the [`UserScope`] the custom exercises belong to, and every query is scoped to it.

pub mod catalogue;
pub mod handlers;

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use sqlx::AnyPool;

use crate::db;
use crate::scope::UserScope;
use catalogue::CatalogueExercise;

/// The muscle groups of the fatigue model (16), in the model doc's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Muscle {
    Chest,
    FrontDelts,
    SideDelts,
    RearDelts,
    Biceps,
    Triceps,
    Forearms,
    Lats,
    UpperBack,
    LowerBack,
    Abs,
    Glutes,
    Quads,
    Hamstrings,
    Adductors,
    Calves,
}

impl Muscle {
    pub const ALL: [Muscle; 16] = [
        Muscle::Chest,
        Muscle::FrontDelts,
        Muscle::SideDelts,
        Muscle::RearDelts,
        Muscle::Biceps,
        Muscle::Triceps,
        Muscle::Forearms,
        Muscle::Lats,
        Muscle::UpperBack,
        Muscle::LowerBack,
        Muscle::Abs,
        Muscle::Glutes,
        Muscle::Quads,
        Muscle::Hamstrings,
        Muscle::Adductors,
        Muscle::Calves,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Muscle::Chest => "chest",
            Muscle::FrontDelts => "front_delts",
            Muscle::SideDelts => "side_delts",
            Muscle::RearDelts => "rear_delts",
            Muscle::Biceps => "biceps",
            Muscle::Triceps => "triceps",
            Muscle::Forearms => "forearms",
            Muscle::Lats => "lats",
            Muscle::UpperBack => "upper_back",
            Muscle::LowerBack => "lower_back",
            Muscle::Abs => "abs",
            Muscle::Glutes => "glutes",
            Muscle::Quads => "quads",
            Muscle::Hamstrings => "hamstrings",
            Muscle::Adductors => "adductors",
            Muscle::Calves => "calves",
        }
    }

    pub fn from_name(name: &str) -> Option<Muscle> {
        Muscle::ALL.into_iter().find(|m| m.as_str() == name)
    }
}

/// How much a muscle works in an exercise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Primary,
    Secondary,
    Stabiliser,
}

impl Role {
    pub const ALL: [Role; 3] = [Role::Primary, Role::Secondary, Role::Stabiliser];

    /// The muscle's weight `w_m` in the fatigue model.
    pub fn weight(self) -> f64 {
        match self {
            Role::Primary => 1.0,
            Role::Secondary => 0.5,
            Role::Stabiliser => 0.25,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Role::Primary => "primary",
            Role::Secondary => "secondary",
            Role::Stabiliser => "stabiliser",
        }
    }

    pub fn from_name(name: &str) -> Option<Role> {
        Role::ALL.into_iter().find(|r| r.as_str() == name)
    }
}

/// The exercise modifier `X` of the fatigue model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Modifier {
    /// Long-length, eccentric-heavy lifts (Romanian deadlifts, lunges, split squats, flyes): 1.2.
    Eccentric,
    /// Free weights and body weight: 1.0.
    Standard,
    /// Machines and cables: 0.8.
    Machine,
}

impl Modifier {
    pub const ALL: [Modifier; 3] = [Modifier::Eccentric, Modifier::Standard, Modifier::Machine];

    pub fn factor(self) -> f64 {
        match self {
            Modifier::Eccentric => 1.2,
            Modifier::Standard => 1.0,
            Modifier::Machine => 0.8,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Modifier::Eccentric => "eccentric",
            Modifier::Standard => "standard",
            Modifier::Machine => "machine",
        }
    }

    pub fn from_name(name: &str) -> Option<Modifier> {
        Modifier::ALL.into_iter().find(|m| m.as_str() == name)
    }
}

/// One muscle an exercise trains, and how much.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MuscleRole {
    pub muscle: Muscle,
    pub role: Role,
}

/// What an exercise trains: its muscles (primary first) and its modifier.
#[derive(Debug, Clone, PartialEq)]
pub struct Mapping {
    pub muscles: Vec<MuscleRole>,
    pub modifier: Modifier,
}

impl Mapping {
    fn of(exercise: &CatalogueExercise) -> Mapping {
        let roles = [
            (Role::Primary, exercise.primary),
            (Role::Secondary, exercise.secondary),
            (Role::Stabiliser, exercise.stabiliser),
        ];
        let muscles = roles
            .into_iter()
            .flat_map(|(role, muscles)| muscles.iter().map(move |&muscle| MuscleRole { muscle, role }))
            .collect();
        Mapping { muscles, modifier: exercise.modifier }
    }
}

/// The longest exercise name accepted, in characters.
pub const MAX_NAME_CHARS: usize = 100;

/// The name of an exercise as it is matched: lower case, apostrophes dropped, any other punctuation a space, the words
/// in alphabetical order. "Bench Press (Barbell)", "barbell bench-press" and "Barbell Bench Press" all match.
pub fn exercise_key(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .filter(|c| !matches!(c, '\'' | '\u{2019}'))
        .map(|c| if c.is_alphanumeric() { c.to_lowercase().next().unwrap_or(c) } else { ' ' })
        .collect();
    let mut words: Vec<&str> = cleaned.split_whitespace().collect();
    words.sort_unstable();
    words.join(" ")
}

/// A user's own exercise: one the catalogue doesn't know, mapped by the user.
#[derive(Debug, Clone, PartialEq)]
pub struct CustomExercise {
    pub id: String,
    pub name: String,
    /// The catalogue exercise it is the same as; its muscles and modifier are that exercise's.
    pub same_as: Option<String>,
    /// Its own muscles and modifier; `None` when it is the same as a catalogue exercise.
    pub own: Option<Mapping>,
    /// Unix milliseconds, UTC.
    pub created_at: i64,
    pub updated_at: i64,
}

impl CustomExercise {
    /// What it trains: the catalogue exercise's mapping when it is the same as one, else its own.
    pub fn mapping(&self) -> Option<Mapping> {
        match &self.same_as {
            Some(id) => catalogue::by_id(id).map(Mapping::of),
            None => self.own.clone(),
        }
    }
}

/// A custom exercise to store, already checked ([`handlers`]): a trimmed name, and either a catalogue id or muscles.
#[derive(Debug, Clone, PartialEq)]
pub enum NewMapping {
    SameAs(String),
    Own(Mapping),
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewCustomExercise {
    pub name: String,
    pub mapping: NewMapping,
}

#[derive(Debug, thiserror::Error)]
pub enum ExerciseError {
    #[error("the user already has an exercise of that name")]
    NameTaken,
    #[error("a stored exercise could not be read")]
    Unreadable,
    #[error("the database refused the query or could not be reached")]
    Database(#[from] sqlx::Error),
}

#[derive(sqlx::FromRow)]
struct CustomRow {
    id: String,
    name: String,
    same_as: Option<String>,
    modifier: String,
    muscles: String,
    created_at: i64,
    updated_at: i64,
}

impl CustomRow {
    fn into_exercise(self) -> Result<CustomExercise, ExerciseError> {
        let own = match self.same_as {
            Some(_) => None,
            None => {
                let muscles: Vec<MuscleRole> =
                    serde_json::from_str(&self.muscles).map_err(|_| ExerciseError::Unreadable)?;
                let modifier = Modifier::from_name(&self.modifier).ok_or(ExerciseError::Unreadable)?;
                Some(Mapping { muscles, modifier })
            }
        };
        Ok(CustomExercise {
            id: self.id,
            name: self.name,
            same_as: self.same_as,
            own,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

/// The columns a mapping is stored in: `same_as`, `modifier` and `muscles`.
fn mapping_columns(mapping: &NewMapping) -> (Option<String>, &'static str, String) {
    match mapping {
        NewMapping::SameAs(id) => (Some(id.clone()), Modifier::Standard.as_str(), "[]".to_owned()),
        NewMapping::Own(m) => {
            let muscles = serde_json::to_string(&m.muscles).unwrap_or_else(|_| "[]".to_owned());
            (None, m.modifier.as_str(), muscles)
        }
    }
}

fn name_taken(err: sqlx::Error) -> ExerciseError {
    match err {
        sqlx::Error::Database(e) if e.is_unique_violation() => ExerciseError::NameTaken,
        other => ExerciseError::Database(other),
    }
}

/// The user's custom exercises, by name.
pub async fn list_custom(pool: &AnyPool, user: &UserScope) -> Result<Vec<CustomExercise>, ExerciseError> {
    let rows = crate::query_as!(
        CustomRow,
        "SELECT id, name, same_as, modifier, muscles, created_at, updated_at FROM custom_exercises
         WHERE user_id = $1 ORDER BY name_key, id",
        user.user_id()
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(CustomRow::into_exercise).collect()
}

/// The user's custom exercise `id`.
pub async fn get_custom(pool: &AnyPool, user: &UserScope, id: &str) -> Result<Option<CustomExercise>, ExerciseError> {
    crate::query_as!(
        CustomRow,
        "SELECT id, name, same_as, modifier, muscles, created_at, updated_at FROM custom_exercises
         WHERE user_id = $1 AND id = $2",
        user.user_id(),
        id
    )
    .fetch_optional(pool)
    .await?
    .map(CustomRow::into_exercise)
    .transpose()
}

/// Stores a new custom exercise. Its name must not match another of the user's custom exercises.
pub async fn create_custom(
    pool: &AnyPool,
    user: &UserScope,
    new: &NewCustomExercise,
) -> Result<CustomExercise, ExerciseError> {
    let id = uuid::Uuid::new_v4().to_string();
    let (same_as, modifier, muscles) = mapping_columns(&new.mapping);
    crate::query!(
        "INSERT INTO custom_exercises (id, user_id, name, name_key, same_as, modifier, muscles, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8)",
        &id,
        user.user_id(),
        &new.name,
        exercise_key(&new.name),
        same_as,
        modifier,
        muscles,
        db::now_ms()
    )
    .execute(pool)
    .await
    .map_err(name_taken)?;
    get_custom(pool, user, &id).await?.ok_or(ExerciseError::Unreadable)
}

/// Replaces the user's custom exercise `id`. `None` when the user has no such exercise.
pub async fn update_custom(
    pool: &AnyPool,
    user: &UserScope,
    id: &str,
    new: &NewCustomExercise,
) -> Result<Option<CustomExercise>, ExerciseError> {
    let (same_as, modifier, muscles) = mapping_columns(&new.mapping);
    let done = crate::query!(
        "UPDATE custom_exercises SET name = $1, name_key = $2, same_as = $3, modifier = $4, muscles = $5,
            updated_at = $6
         WHERE user_id = $7 AND id = $8",
        &new.name,
        exercise_key(&new.name),
        same_as,
        modifier,
        muscles,
        db::now_ms(),
        user.user_id(),
        id
    )
    .execute(pool)
    .await
    .map_err(name_taken)?;
    if done.rows_affected() == 0 {
        return Ok(None);
    }
    get_custom(pool, user, id).await
}

/// Removes the user's custom exercise `id`. Routine exercises the user pointed at it go back to matching by name.
/// Returns whether there was one.
pub async fn delete_custom(pool: &AnyPool, user: &UserScope, id: &str) -> Result<bool, ExerciseError> {
    let mut tx = pool.begin().await?;
    crate::query!(
        "UPDATE routine_exercises SET exercise_id = NULL WHERE user_id = $1 AND exercise_id = $2",
        user.user_id(),
        id
    )
    .execute(&mut *tx)
    .await?;
    let done = crate::query!("DELETE FROM custom_exercises WHERE user_id = $1 AND id = $2", user.user_id(), id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(done.rows_affected() > 0)
}

/// Removes every custom exercise of the user, for the account delete. Returns how many it removed.
pub async fn delete_all(pool: &AnyPool, user: &UserScope) -> Result<u64, ExerciseError> {
    let done = crate::query!("DELETE FROM custom_exercises WHERE user_id = $1", user.user_id()).execute(pool).await?;
    Ok(done.rows_affected())
}

/// An exercise found for a routine exercise: its id (a catalogue id or a custom exercise's) and what it trains.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub exercise_id: String,
    pub mapping: Mapping,
}

/// Finds the exercise a routine exercise means, for one user: the catalogue and the user's custom exercises.
pub struct Resolver {
    custom_by_id: HashMap<String, CustomExercise>,
    custom_by_key: HashMap<String, String>,
    catalogue_by_key: HashMap<String, &'static CatalogueExercise>,
}

impl Resolver {
    /// The resolver over the catalogue and `custom`, the user's custom exercises.
    pub fn new(custom: Vec<CustomExercise>) -> Self {
        let mut catalogue_by_key = HashMap::new();
        for exercise in catalogue::CATALOGUE {
            for name in std::iter::once(&exercise.name).chain(exercise.aliases) {
                catalogue_by_key.insert(exercise_key(name), exercise);
            }
        }
        let custom_by_key = custom.iter().map(|e| (exercise_key(&e.name), e.id.clone())).collect();
        let custom_by_id = custom.into_iter().map(|e| (e.id.clone(), e)).collect();
        Resolver { custom_by_id, custom_by_key, catalogue_by_key }
    }

    /// The resolver for `user`.
    pub async fn load(pool: &AnyPool, user: &UserScope) -> Result<Self, ExerciseError> {
        Ok(Self::new(list_custom(pool, user).await?))
    }

    /// Whether `id` names an exercise this user can pick: a catalogue exercise or one of their own.
    pub fn knows_id(&self, id: &str) -> bool {
        self.custom_by_id.contains_key(id) || catalogue::by_id(id).is_some()
    }

    /// The exercise a routine exercise means: the one picked for it (`exercise_id`) if it still exists, else the
    /// user's custom exercise of that name, else the catalogue's. `None` when nothing matches: an unmapped exercise.
    pub fn resolve(&self, exercise_id: Option<&str>, name: &str) -> Option<Resolved> {
        if let Some(found) = exercise_id.and_then(|id| self.by_id(id)) {
            return Some(found);
        }
        let key = exercise_key(name);
        if let Some(found) = self.custom_by_key.get(&key).and_then(|id| self.by_id(id)) {
            return Some(found);
        }
        self.catalogue_by_key
            .get(&key)
            .map(|exercise| Resolved { exercise_id: exercise.id.to_owned(), mapping: Mapping::of(exercise) })
    }

    fn by_id(&self, id: &str) -> Option<Resolved> {
        if let Some(custom) = self.custom_by_id.get(id) {
            return custom.mapping().map(|mapping| Resolved { exercise_id: custom.id.clone(), mapping });
        }
        catalogue::by_id(id)
            .map(|exercise| Resolved { exercise_id: exercise.id.to_owned(), mapping: Mapping::of(exercise) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_ignoring_case_punctuation_and_word_order() {
        let key = exercise_key("Barbell Bench Press");
        for name in ["bench press (barbell)", "  BARBELL   bench-press ", "Bench Press, Barbell"] {
            assert_eq!(exercise_key(name), key, "{name}");
        }
        assert_eq!(exercise_key("Farmer's Walk"), exercise_key("farmers walk"));
        assert_eq!(exercise_key("Farmer\u{2019}s Walk"), exercise_key("farmers walk"));
        assert_ne!(exercise_key("Pull-Up"), exercise_key("Push-Up"));
        assert_eq!(exercise_key("—"), "");
    }

    #[test]
    fn names_round_trip() {
        for m in Muscle::ALL {
            assert_eq!(Muscle::from_name(m.as_str()), Some(m));
            assert_eq!(serde_json::to_value(m).unwrap(), m.as_str());
        }
        for r in Role::ALL {
            assert_eq!(Role::from_name(r.as_str()), Some(r));
            assert_eq!(serde_json::to_value(r).unwrap(), r.as_str());
        }
        for m in Modifier::ALL {
            assert_eq!(Modifier::from_name(m.as_str()), Some(m));
            assert_eq!(serde_json::to_value(m).unwrap(), m.as_str());
        }
    }

    #[test]
    fn the_weights_are_the_models() {
        assert_eq!(Role::ALL.map(Role::weight), [1.0, 0.5, 0.25]);
        assert_eq!(Modifier::ALL.map(Modifier::factor), [1.2, 1.0, 0.8]);
    }

    fn custom(id: &str, name: &str, same_as: Option<&str>, own: Option<Mapping>) -> CustomExercise {
        CustomExercise {
            id: id.to_owned(),
            name: name.to_owned(),
            same_as: same_as.map(str::to_owned),
            own,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn a_routine_exercise_resolves_by_pick_then_own_name_then_catalogue() {
        let calves = Mapping {
            muscles: vec![MuscleRole { muscle: Muscle::Calves, role: Role::Primary }],
            modifier: Modifier::Machine,
        };
        let resolver = Resolver::new(vec![
            custom("c1", "Donkey Calf Raise", None, Some(calves.clone())),
            custom("c2", "Bench Press", Some("dumbbell_bench_press"), None),
            custom("c3", "Gone Lift", Some("no_such_catalogue_id"), None),
        ]);

        // The catalogue by name and alias, any case and order.
        let squat = resolver.resolve(None, "squat (barbell)").unwrap();
        assert_eq!(squat.exercise_id, "back_squat");
        assert_eq!(squat.mapping.muscles[0], MuscleRole { muscle: Muscle::Quads, role: Role::Primary });
        // The user's own name wins over the catalogue's ("Bench Press" is a catalogue alias).
        let bench = resolver.resolve(None, "bench press").unwrap();
        assert_eq!(bench.exercise_id, "c2");
        assert_eq!(bench.mapping, Mapping::of(catalogue::by_id("dumbbell_bench_press").unwrap()));
        // Its own muscles.
        assert_eq!(resolver.resolve(None, "donkey calf raise").unwrap().mapping, calves);
        // A pick wins over the name; a pick that no longer exists falls back to the name.
        assert_eq!(resolver.resolve(Some("deadlift"), "Bench Press").unwrap().exercise_id, "deadlift");
        assert_eq!(resolver.resolve(Some("deleted-custom"), "Deadlift").unwrap().exercise_id, "deadlift");
        // Unknown names, and a custom exercise whose catalogue exercise is gone, are unmapped.
        assert_eq!(resolver.resolve(None, "Zercher Carry Into Something"), None);
        assert_eq!(resolver.resolve(None, "Gone Lift"), None);
        assert!(resolver.knows_id("c1") && resolver.knows_id("deadlift") && !resolver.knows_id("nope"));
    }
}
