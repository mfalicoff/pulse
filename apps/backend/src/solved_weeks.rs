//! Each user's solved weeks in `solved_weeks`: the planner's answer for a week (its placements and explanation), with
//! the plans, edits and pins it was solved with, one per user and week. `pulse-planner` stores nothing, so this is the
//! only copy; [`crate::planner::solve`] reads it back for the next solve.
//!
//! Every public function takes the [`UserScope`] whose weeks it reads or writes, and every query is scoped to it.

use serde_json::Value;
use sqlx::AnyPool;

use crate::planner::SolveWeekResponse;
use crate::scope::UserScope;

/// One solved week.
#[derive(Debug, Clone, PartialEq)]
pub struct SolvedWeek {
    /// The week's Monday, `YYYY-MM-DD`.
    pub week_start: String,
    /// The active plans' weeks it was solved with (`WeekPlan`s).
    pub plans: Vec<Value>,
    /// The week's edits (`WeekEdits`), if any.
    pub edits: Option<Value>,
    /// The user's pins (`Pin`s).
    pub pins: Vec<Value>,
    /// The planner's answer: the placements, and why the week is as it is.
    pub solution: SolveWeekResponse,
    /// The user's local date and `HH:MM` when it was solved.
    pub solved_today: String,
    pub solved_now: String,
    /// When it was solved, Unix milliseconds.
    pub solved_at: i64,
}

#[derive(Debug, thiserror::Error)]
pub enum SolvedWeekError {
    #[error("the database refused the query or could not be reached")]
    Database(#[from] sqlx::Error),
    #[error("a stored week could not be read")]
    Corrupt,
}

#[derive(sqlx::FromRow)]
struct Row {
    week_start: String,
    plans: String,
    edits: Option<String>,
    pins: String,
    solution: String,
    solved_today: String,
    solved_now: String,
    solved_at: i64,
}

impl Row {
    fn into_week(self) -> Result<SolvedWeek, SolvedWeekError> {
        fn parse<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, SolvedWeekError> {
            serde_json::from_str(text).map_err(|_| SolvedWeekError::Corrupt)
        }
        Ok(SolvedWeek {
            week_start: self.week_start,
            plans: parse(&self.plans)?,
            edits: self.edits.as_deref().map(parse).transpose()?,
            pins: parse(&self.pins)?,
            solution: parse(&self.solution)?,
            solved_today: self.solved_today,
            solved_now: self.solved_now,
            solved_at: self.solved_at,
        })
    }
}

/// JSON values always serialize.
fn to_json<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".to_owned())
}

/// Saves `user`'s solved week, replacing an earlier solve of the same week. A week already stored keeps its edits and
/// pins: the user and the adaptation rules change them ([`set_edits`], [`set_edits_and_pins`]) while a solve may be
/// running with the ones before, and asking for the week solve after each change brings the solve up to them.
pub async fn save(pool: &AnyPool, user: &UserScope, week: &SolvedWeek) -> Result<(), SolvedWeekError> {
    let plans = to_json(&week.plans);
    let edits = week.edits.as_ref().filter(|e| !e.is_null()).map(to_json);
    let pins = to_json(&week.pins);
    let solution = to_json(&week.solution);
    crate::query!(
        "INSERT INTO solved_weeks
            (user_id, week_start, plans, edits, pins, solution, solved_today, solved_now, solved_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (user_id, week_start) DO UPDATE SET
            plans = excluded.plans, solution = excluded.solution,
            solved_today = excluded.solved_today, solved_now = excluded.solved_now, solved_at = excluded.solved_at",
        user.user_id(),
        &week.week_start,
        plans,
        edits,
        pins,
        solution,
        &week.solved_today,
        &week.solved_now,
        week.solved_at
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// `user`'s solved week starting `week_start` (`YYYY-MM-DD`), if it was solved.
pub async fn get(pool: &AnyPool, user: &UserScope, week_start: &str) -> Result<Option<SolvedWeek>, SolvedWeekError> {
    let row = crate::query_as!(
        Row,
        "SELECT week_start, plans, edits, pins, solution, solved_today, solved_now, solved_at
         FROM solved_weeks WHERE user_id = $1 AND week_start = $2",
        user.user_id(),
        week_start
    )
    .fetch_optional(pool)
    .await?;
    row.map(Row::into_week).transpose()
}

/// `user`'s solved weeks starting `from` to `to` (`YYYY-MM-DD`, both included), oldest first.
pub async fn list(pool: &AnyPool, user: &UserScope, from: &str, to: &str) -> Result<Vec<SolvedWeek>, SolvedWeekError> {
    let rows = crate::query_as!(
        Row,
        "SELECT week_start, plans, edits, pins, solution, solved_today, solved_now, solved_at
         FROM solved_weeks WHERE user_id = $1 AND week_start >= $2 AND week_start <= $3
         ORDER BY week_start",
        user.user_id(),
        from,
        to
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(Row::into_week).collect()
}

/// Replaces the edits of `user`'s solved week starting `week_start` (`YYYY-MM-DD`), keeping its solve until the next
/// one; whether there was such a week. The next solve of the week reads them ([`crate::plans::job`]).
pub async fn set_edits(
    pool: &AnyPool,
    user: &UserScope,
    week_start: &str,
    edits: Option<&Value>,
) -> Result<bool, SolvedWeekError> {
    let edits = edits.filter(|e| !e.is_null()).map(to_json);
    let done = crate::query!(
        "UPDATE solved_weeks SET edits = $1 WHERE user_id = $2 AND week_start = $3",
        edits,
        user.user_id(),
        week_start
    )
    .execute(pool)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Replaces the edits and the pins of `user`'s solved week starting `week_start` (`YYYY-MM-DD`): a session the user
/// moved or skipped ([`crate::plans::moves`]). Whether there was such a week. The next solve of the week reads them.
pub async fn set_edits_and_pins(
    pool: &AnyPool,
    user: &UserScope,
    week_start: &str,
    edits: Option<&Value>,
    pins: &[Value],
) -> Result<bool, SolvedWeekError> {
    let edits = edits.filter(|e| !e.is_null()).map(to_json);
    let pins = to_json(&pins);
    let done = crate::query!(
        "UPDATE solved_weeks SET edits = $1, pins = $2 WHERE user_id = $3 AND week_start = $4",
        edits,
        pins,
        user.user_id(),
        week_start
    )
    .execute(pool)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Deletes `user`'s solved week starting `week_start`; whether there was one.
pub async fn delete(pool: &AnyPool, user: &UserScope, week_start: &str) -> Result<bool, SolvedWeekError> {
    let done =
        crate::query!("DELETE FROM solved_weeks WHERE user_id = $1 AND week_start = $2", user.user_id(), week_start)
            .execute(pool)
            .await?;
    Ok(done.rows_affected() > 0)
}
