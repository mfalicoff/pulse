//! Each user's routines (`docs/pulse/data-sources.md`, "Strength workouts"): a name and its exercises with template
//! sets and reps, copied once from the user's MacroFactor program, in `routines` and `routine_exercises`. Routines are
//! how a strength session gets its muscles and sets without the user typing sets in Pulse.
//!
//! A routine's name is unique per user, ignoring case and repeated spaces ([`routine_key`]), so a session titled with
//! it links to exactly one routine. What each exercise trains is found at read time by
//! [`Resolver`](crate::exercises::Resolver), so mapping an unknown exercise later maps it in every routine.
//!
//! The program's rotation is the routines the user does in turn, in order: each routine in it has a
//! `rotation_position`, 1 for the first, numbered without gaps. A routine put in it goes last, and one taken out (or
//! deleted) closes the gap. [`crate::strength::likeliest`] reads it for the next routine and the "which routine?"
//! suggestions.
//!
//! Every function takes the [`UserScope`] the routines belong to, and every query is scoped to it.

pub mod handlers;

use std::collections::HashMap;

use sqlx::AnyPool;

use crate::db;
use crate::scope::UserScope;

/// A stored routine.
#[derive(Debug, Clone, PartialEq)]
pub struct Routine {
    pub id: String,
    pub name: String,
    pub usual_minutes: Option<i64>,
    /// Its place in the program's rotation, 1 for the first; `None` outside it.
    pub rotation_position: Option<i64>,
    pub exercises: Vec<RoutineExercise>,
    /// Unix milliseconds, UTC.
    pub created_at: i64,
    pub updated_at: i64,
}

/// One exercise of a routine, in order, as stored: the name the program gives it, the exercise the user picked for
/// it (if any), and the template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutineExercise {
    pub name: String,
    pub exercise_id: Option<String>,
    pub sets: i64,
    pub reps_min: i64,
    pub reps_max: i64,
    /// The reps in reserve each template set is assumed to end with, 0 to 10; `None` for the model's default
    /// ([`crate::strength::ASSUMED_RIR`]).
    pub rir: Option<i64>,
}

/// A routine to store, already checked ([`handlers`]).
#[derive(Debug, Clone, PartialEq)]
pub struct NewRoutine {
    pub name: String,
    pub usual_minutes: Option<i64>,
    /// Puts it in the rotation (last, unless it is already in) or takes it out; `None` leaves it as it is, and a new
    /// routine outside.
    pub in_rotation: Option<bool>,
    pub exercises: Vec<RoutineExercise>,
}

#[derive(Debug, thiserror::Error)]
pub enum RoutineError {
    #[error("the user already has a routine of that name")]
    NameTaken,
    #[error("the database refused the query or could not be reached")]
    Database(#[from] sqlx::Error),
}

/// The name of a routine as it is compared: lower case, surrounding spaces removed, inner runs of spaces one space.
pub fn routine_key(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

#[derive(sqlx::FromRow)]
struct RoutineRow {
    id: String,
    name: String,
    usual_minutes: Option<i64>,
    rotation_position: Option<i64>,
    created_at: i64,
    updated_at: i64,
}

#[derive(sqlx::FromRow)]
struct ExerciseRow {
    routine_id: String,
    name: String,
    exercise_id: Option<String>,
    sets: i64,
    reps_min: i64,
    reps_max: i64,
    rir: Option<i64>,
}

impl RoutineRow {
    fn into_routine(self, exercises: Vec<RoutineExercise>) -> Routine {
        Routine {
            id: self.id,
            name: self.name,
            usual_minutes: self.usual_minutes,
            rotation_position: self.rotation_position,
            exercises,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

fn name_taken(err: sqlx::Error) -> RoutineError {
    match err {
        sqlx::Error::Database(e) if e.is_unique_violation() => RoutineError::NameTaken,
        other => RoutineError::Database(other),
    }
}

/// Every routine of the user, by name, with its exercises in order. [`rotation`] puts them in the rotation's order.
pub async fn list(pool: &AnyPool, user: &UserScope) -> Result<Vec<Routine>, RoutineError> {
    let routines = crate::query_as!(
        RoutineRow,
        "SELECT id, name, usual_minutes, rotation_position, created_at, updated_at FROM routines
         WHERE user_id = $1 ORDER BY name_key, id",
        user.user_id()
    )
    .fetch_all(pool)
    .await?;
    let rows = crate::query_as!(
        ExerciseRow,
        "SELECT routine_id, name, exercise_id, sets, reps_min, reps_max, rir FROM routine_exercises
         WHERE user_id = $1 ORDER BY routine_id, position",
        user.user_id()
    )
    .fetch_all(pool)
    .await?;
    let mut exercises: HashMap<String, Vec<RoutineExercise>> = HashMap::new();
    for row in rows {
        exercises.entry(row.routine_id.clone()).or_default().push(row.into());
    }
    Ok(routines
        .into_iter()
        .map(|r| {
            let own = exercises.remove(&r.id).unwrap_or_default();
            r.into_routine(own)
        })
        .collect())
}

/// The routines in the program's rotation, in its order.
pub fn rotation(routines: &[Routine]) -> Vec<&Routine> {
    let mut rotation: Vec<&Routine> = routines.iter().filter(|r| r.rotation_position.is_some()).collect();
    rotation.sort_by(|a, b| a.rotation_position.cmp(&b.rotation_position).then_with(|| a.id.cmp(&b.id)));
    rotation
}

/// The user's routine `id`, with its exercises in order.
pub async fn get(pool: &AnyPool, user: &UserScope, id: &str) -> Result<Option<Routine>, RoutineError> {
    let Some(routine) = crate::query_as!(
        RoutineRow,
        "SELECT id, name, usual_minutes, rotation_position, created_at, updated_at FROM routines
         WHERE user_id = $1 AND id = $2",
        user.user_id(),
        id
    )
    .fetch_optional(pool)
    .await?
    else {
        return Ok(None);
    };
    let rows = crate::query_as!(
        ExerciseRow,
        "SELECT routine_id, name, exercise_id, sets, reps_min, reps_max, rir FROM routine_exercises
         WHERE user_id = $1 AND routine_id = $2 ORDER BY position",
        user.user_id(),
        id
    )
    .fetch_all(pool)
    .await?;
    Ok(Some(routine.into_routine(rows.into_iter().map(RoutineExercise::from).collect())))
}

impl From<ExerciseRow> for RoutineExercise {
    fn from(row: ExerciseRow) -> Self {
        RoutineExercise {
            name: row.name,
            exercise_id: row.exercise_id,
            sets: row.sets,
            reps_min: row.reps_min,
            reps_max: row.reps_max,
            rir: row.rir,
        }
    }
}

/// Stores a new routine. Its name must not match another of the user's routines.
pub async fn create(pool: &AnyPool, user: &UserScope, new: &NewRoutine) -> Result<Routine, RoutineError> {
    let id = uuid::Uuid::new_v4().to_string();
    let now = db::now_ms();
    let mut tx = pool.begin().await?;
    crate::query!(
        "INSERT INTO routines (id, user_id, name, name_key, usual_minutes, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $6)",
        &id,
        user.user_id(),
        &new.name,
        routine_key(&new.name),
        new.usual_minutes,
        now
    )
    .execute(&mut *tx)
    .await
    .map_err(name_taken)?;
    insert_exercises(&mut tx, user, &id, &new.exercises).await?;
    if new.in_rotation == Some(true) {
        set_in_rotation(&mut tx, user, &id, true).await?;
    }
    tx.commit().await?;
    get(pool, user, &id).await?.ok_or(RoutineError::Database(sqlx::Error::RowNotFound))
}

/// Replaces the user's routine `id`: its name, usual length and exercises. `None` when the user has no such routine.
pub async fn replace(
    pool: &AnyPool,
    user: &UserScope,
    id: &str,
    new: &NewRoutine,
) -> Result<Option<Routine>, RoutineError> {
    let mut tx = pool.begin().await?;
    let done = crate::query!(
        "UPDATE routines SET name = $1, name_key = $2, usual_minutes = $3, updated_at = $4
         WHERE user_id = $5 AND id = $6",
        &new.name,
        routine_key(&new.name),
        new.usual_minutes,
        db::now_ms(),
        user.user_id(),
        id
    )
    .execute(&mut *tx)
    .await
    .map_err(name_taken)?;
    if done.rows_affected() == 0 {
        return Ok(None);
    }
    crate::query!("DELETE FROM routine_exercises WHERE user_id = $1 AND routine_id = $2", user.user_id(), id)
        .execute(&mut *tx)
        .await?;
    insert_exercises(&mut tx, user, id, &new.exercises).await?;
    if let Some(on) = new.in_rotation {
        set_in_rotation(&mut tx, user, id, on).await?;
    }
    tx.commit().await?;
    get(pool, user, id).await
}

/// Puts the user's routine `id` last in the rotation, unless it is already in (`on`), or takes it out and closes the
/// gap.
async fn set_in_rotation(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    user: &UserScope,
    id: &str,
    on: bool,
) -> Result<(), RoutineError> {
    let current = crate::query_scalar!(
        Option<i64>,
        "SELECT rotation_position FROM routines WHERE user_id = $1 AND id = $2",
        user.user_id(),
        id
    )
    .fetch_optional(&mut **tx)
    .await?
    .flatten();
    match (on, current) {
        (true, None) => {
            let taken = crate::query_scalar!(
                Option<i64>,
                "SELECT rotation_position FROM routines WHERE user_id = $1 AND rotation_position IS NOT NULL",
                user.user_id()
            )
            .fetch_all(&mut **tx)
            .await?;
            let last = taken.into_iter().flatten().max().unwrap_or(0);
            crate::query!(
                "UPDATE routines SET rotation_position = $1 WHERE user_id = $2 AND id = $3",
                last + 1,
                user.user_id(),
                id
            )
            .execute(&mut **tx)
            .await?;
        }
        (false, Some(position)) => {
            crate::query!(
                "UPDATE routines SET rotation_position = NULL WHERE user_id = $1 AND id = $2",
                user.user_id(),
                id
            )
            .execute(&mut **tx)
            .await?;
            close_gap(tx, user, position).await?;
        }
        _ => {}
    }
    Ok(())
}

/// Moves the rotation's routines after `position` up one place, once the routine there has left it.
async fn close_gap(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    user: &UserScope,
    position: i64,
) -> Result<(), RoutineError> {
    crate::query!(
        "UPDATE routines SET rotation_position = rotation_position - 1 WHERE user_id = $1 AND rotation_position > $2",
        user.user_id(),
        position
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn insert_exercises(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    user: &UserScope,
    routine_id: &str,
    exercises: &[RoutineExercise],
) -> Result<(), RoutineError> {
    for (position, e) in exercises.iter().enumerate() {
        crate::query!(
            "INSERT INTO routine_exercises (user_id, routine_id, position, name, exercise_id, sets, reps_min, reps_max, rir)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
            user.user_id(),
            routine_id,
            i64::try_from(position).unwrap_or(i64::MAX),
            &e.name,
            e.exercise_id.as_deref(),
            e.sets,
            e.reps_min,
            e.reps_max,
            e.rir
        )
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

/// Removes the user's routine `id`, its exercises and the sessions' picks of it. Returns whether there was one.
pub async fn delete(pool: &AnyPool, user: &UserScope, id: &str) -> Result<bool, RoutineError> {
    let mut tx = pool.begin().await?;
    crate::query!("DELETE FROM strength_links WHERE user_id = $1 AND routine_id = $2", user.user_id(), id)
        .execute(&mut *tx)
        .await?;
    crate::query!("DELETE FROM routine_exercises WHERE user_id = $1 AND routine_id = $2", user.user_id(), id)
        .execute(&mut *tx)
        .await?;
    set_in_rotation(&mut tx, user, id, false).await?;
    let done = crate::query!("DELETE FROM routines WHERE user_id = $1 AND id = $2", user.user_id(), id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(done.rows_affected() > 0)
}

/// Removes every routine of the user, their exercises and the sessions' picks of them, for the account delete. Returns how many routines it
/// removed.
pub async fn delete_all(pool: &AnyPool, user: &UserScope) -> Result<u64, RoutineError> {
    let mut tx = pool.begin().await?;
    crate::query!("DELETE FROM strength_links WHERE user_id = $1", user.user_id()).execute(&mut *tx).await?;
    crate::query!("DELETE FROM routine_exercises WHERE user_id = $1", user.user_id()).execute(&mut *tx).await?;
    let done = crate::query!("DELETE FROM routines WHERE user_id = $1", user.user_id()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(done.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routine_names_compare_ignoring_case_and_spaces() {
        assert_eq!(routine_key("  Upper   Body A "), "upper body a");
        assert_eq!(routine_key("UPPER BODY A"), routine_key("upper body a"));
        assert_ne!(routine_key("Upper A"), routine_key("A Upper"));
    }
}
