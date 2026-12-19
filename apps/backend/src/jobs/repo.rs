//! The jobs repository: each user's job schedules (`user_jobs`) and the per-user lock (`user_job_locks`).
//!
//! The scheduler works for every user in turn, so two lookups span users: the users a job isn't scheduled for yet, and
//! the runs that are due. The admin's job health spans users too; it reads only job times, statuses and error codes,
//! never anyone's health data. Those queries are marked `isolation: unscoped`. Everything else takes the user's
//! [`UserScope`].

use sqlx::AnyPool;

use crate::scope::UserScope;

/// How a run ended, as stored in `last_status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatus {
    /// It did its work.
    Ok,
    /// There was nothing to do for this user, such as no Garmin connected.
    Skipped,
    /// It failed, with a stable error code.
    Failed,
}

impl RunStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            RunStatus::Ok => "ok",
            RunStatus::Skipped => "skipped",
            RunStatus::Failed => "failed",
        }
    }
}

/// A due run: which user, which job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    pub user: UserScope,
    pub kind: String,
    pub next_run_at: i64,
}

#[derive(Debug, sqlx::FromRow)]
struct DueRow {
    user_id: String,
    kind: String,
    next_run_at: i64,
}

/// One user's schedule for one job, and how its last run went.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct JobState {
    pub user_id: String,
    pub kind: String,
    pub next_run_at: i64,
    pub last_started_at: Option<i64>,
    pub last_finished_at: Option<i64>,
    pub last_status: Option<String>,
    pub last_error: Option<String>,
    pub last_success_at: Option<i64>,
    pub failing_since: Option<i64>,
    /// Until when this job holds the user's lock, if it is running now.
    pub running_until: Option<i64>,
}

#[derive(Debug, sqlx::FromRow)]
struct UserRow {
    id: String,
}

/// The users `kind` isn't scheduled for yet: new accounts, or every account when a job is added.
pub async fn unscheduled_users(pool: &AnyPool, kind: &str) -> Result<Vec<UserScope>, sqlx::Error> {
    // isolation: unscoped, the scheduler schedules each job for every user, and reads only their ids
    let rows = crate::query_as!(
        UserRow,
        "SELECT u.id FROM users u
         WHERE NOT EXISTS (SELECT 1 FROM user_jobs j WHERE j.user_id = u.id AND j.kind = $1)
         ORDER BY u.id",
        kind
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|r| UserScope::system(r.id)).collect())
}

/// Schedules `kind` for the user, first at `next_run_at`. A schedule that exists already is kept.
pub async fn schedule(pool: &AnyPool, user: &UserScope, kind: &str, next_run_at: i64) -> Result<(), sqlx::Error> {
    crate::query!(
        "INSERT INTO user_jobs (user_id, kind, next_run_at) VALUES ($1, $2, $3)
         ON CONFLICT (user_id, kind) DO NOTHING",
        user.user_id(),
        kind,
        next_run_at
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Runs `kind` for the user at `at` or sooner: a run asked for now (after connecting Garmin, after a sync). An earlier
/// run already due stays.
pub async fn request_run(pool: &AnyPool, user: &UserScope, kind: &str, at: i64) -> Result<(), sqlx::Error> {
    crate::query!(
        "INSERT INTO user_jobs (user_id, kind, next_run_at) VALUES ($1, $2, $3)
         ON CONFLICT (user_id, kind) DO UPDATE SET next_run_at = excluded.next_run_at
         WHERE user_jobs.next_run_at > excluded.next_run_at",
        user.user_id(),
        kind,
        at
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// The runs of `kind` due at `now`, the longest waiting first, at most `limit`.
pub async fn due(pool: &AnyPool, kind: &str, now: i64, limit: i64) -> Result<Vec<Due>, sqlx::Error> {
    // isolation: unscoped, the scheduler finds every user's due runs, and reads only their ids and times
    let rows = crate::query_as!(
        DueRow,
        "SELECT user_id, kind, next_run_at FROM user_jobs
         WHERE kind = $1 AND next_run_at <= $2
         ORDER BY next_run_at, user_id
         LIMIT $3",
        kind,
        now,
        limit
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Due { user: UserScope::system(r.user_id), kind: r.kind, next_run_at: r.next_run_at })
        .collect())
}

/// Takes the user's lock for a run of `kind`, until `until`, unless another run holds it past `now`. Returns whether
/// it was taken.
pub async fn try_lock(
    pool: &AnyPool,
    user: &UserScope,
    holder: &str,
    kind: &str,
    now: i64,
    until: i64,
) -> Result<bool, sqlx::Error> {
    let taken = crate::query!(
        "INSERT INTO user_job_locks (user_id, holder, kind, locked_until) VALUES ($1, $2, $3, $4)
         ON CONFLICT (user_id) DO UPDATE
         SET holder = excluded.holder, kind = excluded.kind, locked_until = excluded.locked_until
         WHERE user_job_locks.locked_until <= $5",
        user.user_id(),
        holder,
        kind,
        until,
        now
    )
    .execute(pool)
    .await?
    .rows_affected();
    Ok(taken == 1)
}

/// Releases the user's lock if `holder` still holds it.
pub async fn unlock(pool: &AnyPool, user: &UserScope, holder: &str) -> Result<(), sqlx::Error> {
    crate::query!("DELETE FROM user_job_locks WHERE user_id = $1 AND holder = $2", user.user_id(), holder)
        .execute(pool)
        .await?;
    Ok(())
}

/// Records that a run of `kind` started at `at`.
pub async fn started(pool: &AnyPool, user: &UserScope, kind: &str, at: i64) -> Result<(), sqlx::Error> {
    crate::query!(
        "UPDATE user_jobs SET last_started_at = $1 WHERE user_id = $2 AND kind = $3",
        at,
        user.user_id(),
        kind
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Records how a run of `kind` ended at `at`, and when it runs next. `error` is the failure's code.
pub async fn finished(
    pool: &AnyPool,
    user: &UserScope,
    kind: &str,
    status: RunStatus,
    error: Option<&str>,
    at: i64,
    next_run_at: i64,
) -> Result<(), sqlx::Error> {
    let user_id = user.user_id();
    let status_text = status.as_str();
    match status {
        RunStatus::Ok => {
            crate::query!(
                "UPDATE user_jobs
                 SET last_finished_at = $1, last_status = $2, last_error = NULL, last_success_at = $3,
                     failing_since = NULL, next_run_at = $4
                 WHERE user_id = $5 AND kind = $6",
                at,
                status_text,
                at,
                next_run_at,
                user_id,
                kind
            )
            .execute(pool)
            .await?
        }
        RunStatus::Skipped => {
            crate::query!(
                "UPDATE user_jobs
                 SET last_finished_at = $1, last_status = $2, last_error = NULL, failing_since = NULL, next_run_at = $3
                 WHERE user_id = $4 AND kind = $5",
                at,
                status_text,
                next_run_at,
                user_id,
                kind
            )
            .execute(pool)
            .await?
        }
        RunStatus::Failed => {
            crate::query!(
                "UPDATE user_jobs
                 SET last_finished_at = $1, last_status = $2, last_error = $3,
                     failing_since = COALESCE(failing_since, $4), next_run_at = $5
                 WHERE user_id = $6 AND kind = $7",
                at,
                status_text,
                error,
                at,
                next_run_at,
                user_id,
                kind
            )
            .execute(pool)
            .await?
        }
    };
    Ok(())
}

/// The user's job schedules and last runs, by kind.
pub async fn states(pool: &AnyPool, user: &UserScope, now: i64) -> Result<Vec<JobState>, sqlx::Error> {
    crate::query_as!(
        JobState,
        r#"SELECT j.user_id, j.kind, j.next_run_at, j.last_started_at, j.last_finished_at, j.last_status, j.last_error,
                  j.last_success_at, j.failing_since, l.locked_until AS running_until
           FROM user_jobs j
           LEFT JOIN user_job_locks l ON l.user_id = j.user_id AND l.kind = j.kind AND l.locked_until > $1
           WHERE j.user_id = $2
           ORDER BY j.kind"#,
        now,
        user.user_id()
    )
    .fetch_all(pool)
    .await
}

/// Every user's job schedules and last runs, by user and kind: the admin's job health. Job times, statuses and error
/// codes only.
pub async fn all_states(pool: &AnyPool, now: i64) -> Result<Vec<JobState>, sqlx::Error> {
    // isolation: unscoped, the admin's job health spans users and holds no health data
    crate::query_as!(
        JobState,
        r#"SELECT j.user_id, j.kind, j.next_run_at, j.last_started_at, j.last_finished_at, j.last_status, j.last_error,
                  j.last_success_at, j.failing_since, l.locked_until AS running_until
           FROM user_jobs j
           LEFT JOIN user_job_locks l ON l.user_id = j.user_id AND l.kind = j.kind AND l.locked_until > $1
           ORDER BY j.user_id, j.kind"#,
        now
    )
    .fetch_all(pool)
    .await
}
