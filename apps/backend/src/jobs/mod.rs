//! The shared job scheduler (`docs/pulse/architecture.md`, "Multi-user"): the Garmin sync, the score refresh, the sends
//! and the notifications run per user, each on its own schedule.
//!
//! - **A [`Job`]** is one kind of work (`garmin_sync`) done for one user at a time, every [`Job::every`].
//! - **Schedules** live in `user_jobs`, one row per user and job ([`repo`]). Every user gets every job; a job with
//!   nothing to do for a user (no Garmin connected) returns [`Outcome::NothingToDo`].
//! - **Staggering.** Each user's runs of a job fall at a fixed offset within its interval, from a hash of the user and
//!   the job ([`offset_ms`]), so many users don't sync at the same minute, and a restart doesn't move anyone.
//! - **The per-user lock** (`user_job_locks`) lets one job run for a user at a time, whatever its kind. It is a lease
//!   a little longer than [`Scheduler::lease`], and the run is cut off at the lease's end, so a run that dies (or a server that stops
//!   mid-run) frees its user when the lease ends, and the run is retried then.
//! - **Status.** Each run's start, end, outcome and error code are recorded; `GET /api/v1/jobs` shows a user theirs and
//!   `GET /api/v1/admin/jobs` the admin everyone's ([`handlers`]). A failure is recorded as a stable code
//!   ([`JobError`]), never an error's text, so no value from a user's data is stored or logged.

pub mod handlers;
pub mod repo;

use std::collections::BTreeSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;

use crate::app::AppState;
use crate::db;
use crate::scope::UserScope;
use repo::RunStatus;

/// How often the scheduler looks for due runs.
pub const TICK: Duration = Duration::from_secs(15);
/// How long a run holds its user's lock, and so the longest a run may take.
pub const LEASE: Duration = Duration::from_secs(15 * 60);
/// How much longer than its run's cut-off a user's lock lasts.
const LOCK_GRACE: Duration = Duration::from_secs(30);
/// How many runs go at once, across users.
pub const CONCURRENCY: usize = 4;

/// The jobs `pulse-api` runs. Each feature adds its job here (the Garmin sync, the score refresh, …).
pub fn registered() -> Vec<Arc<dyn Job>> {
    vec![
        Arc::new(crate::garmin::sync::GarminSync),
        Arc::new(crate::plans::job::WeekSolve),
        Arc::new(crate::plans::adapt::PlanAdapt),
        Arc::new(crate::muscle_calibration::MuscleCalibration),
        Arc::new(crate::send_workouts::job::WorkoutSend),
        Arc::new(crate::zones::derive::ZoneDerive),
    ]
}

/// What a run returns.
pub type JobFuture<'a> = Pin<Box<dyn Future<Output = Result<Outcome, JobError>> + Send + 'a>>;

/// One kind of work, done for one user at a time.
pub trait Job: Send + Sync + 'static {
    /// A stable snake_case name, stored with each schedule and shown on the status endpoints: `garmin_sync`.
    fn kind(&self) -> &'static str;

    /// How often it runs for each user.
    fn every(&self) -> Duration;

    /// Does the work for `user`. It holds the user's lock while it runs, and is cut off at the end of the lease.
    fn run<'a>(&'a self, state: &'a AppState, user: &'a UserScope) -> JobFuture<'a>;
}

/// How a run that didn't fail went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// It did its work.
    Done,
    /// There was nothing to do for this user, such as no Garmin connected.
    NothingToDo,
}

/// Why a run failed: a stable snake_case code (`key_expired`), stored and shown on the status endpoints. Never an
/// error's text, which can carry a value from the user's data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobError {
    pub code: &'static str,
}

impl JobError {
    pub const fn new(code: &'static str) -> Self {
        JobError { code }
    }

    /// The database refused a query or couldn't be reached.
    pub const DATABASE: JobError = JobError::new("database");
    /// The run took longer than the lease.
    pub const TIMED_OUT: JobError = JobError::new("timed_out");
    /// The run panicked.
    pub const CRASHED: JobError = JobError::new("crashed");
}

impl From<sqlx::Error> for JobError {
    fn from(_: sqlx::Error) -> Self {
        JobError::DATABASE
    }
}

/// Where in each interval of `every_ms` the user's runs of `kind` fall: a fixed offset from 0 to `every_ms - 1`, from
/// a hash of the two, so users spread over the interval and keep their place across restarts.
pub fn offset_ms(user: &UserScope, kind: &str, every_ms: i64) -> i64 {
    let digest = Sha256::new().chain_update(kind.as_bytes()).chain_update([0]).chain_update(user.user_id()).finalize();
    let mut first = [0u8; 8];
    first.copy_from_slice(&digest[..8]);
    let hash = u64::from_be_bytes(first);
    // `every_ms` is positive, so the remainder fits an i64.
    i64::try_from(hash % every_ms.max(1).unsigned_abs()).unwrap_or(0)
}

/// The first instant after `after` that falls at `offset` within an interval of `every_ms`.
pub fn next_slot(after: i64, offset: i64, every_ms: i64) -> i64 {
    let every_ms = every_ms.max(1);
    let slot = after - after.rem_euclid(every_ms) + offset.rem_euclid(every_ms);
    if slot > after { slot } else { slot + every_ms }
}

fn millis(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

/// How one run went, for the tests and the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunReport {
    pub user: UserScope,
    pub kind: &'static str,
    /// `None` when another run held the user's lock, so this one didn't start.
    pub status: Option<RunStatus>,
    pub error: Option<&'static str>,
}

/// Runs the registered jobs for every user, on their staggered schedules.
#[derive(Clone)]
pub struct Scheduler {
    state: AppState,
    jobs: Arc<Vec<Arc<dyn Job>>>,
    permits: Arc<Semaphore>,
    lease: Duration,
}

impl Scheduler {
    /// A scheduler for `jobs`. Two jobs with the same kind are a programming error, and panic.
    pub fn new(state: AppState, jobs: Vec<Arc<dyn Job>>) -> Self {
        let mut kinds = BTreeSet::new();
        for job in &jobs {
            assert!(kinds.insert(job.kind()), "two jobs share the kind {}", job.kind());
            assert!(!job.every().is_zero(), "the job {} runs every 0 seconds", job.kind());
        }
        Scheduler { state, jobs: Arc::new(jobs), permits: Arc::new(Semaphore::new(CONCURRENCY)), lease: LEASE }
    }

    /// The same scheduler with another lease (the tests use a short one).
    pub fn with_lease(mut self, lease: Duration) -> Self {
        self.lease = lease;
        self
    }

    /// How long a run holds its user's lock.
    pub fn lease(&self) -> Duration {
        self.lease
    }

    /// Schedules each job for the users it isn't scheduled for yet, at their staggered slot after `now`.
    pub async fn schedule_new_users(&self, now: i64) -> Result<usize, sqlx::Error> {
        let mut scheduled = 0;
        for job in self.jobs.iter() {
            let every_ms = millis(job.every());
            for user in repo::unscheduled_users(&self.state.db, job.kind()).await? {
                let first = next_slot(now, offset_ms(&user, job.kind(), every_ms), every_ms);
                // A user deleted since the lookup fails the insert; the others still get theirs.
                match repo::schedule(&self.state.db, &user, job.kind(), first).await {
                    Ok(()) => scheduled += 1,
                    Err(_) => tracing::warn!(job = job.kind(), "a job could not be scheduled for a user"),
                }
            }
        }
        Ok(scheduled)
    }

    /// Starts the runs due at `now`, as many as there are free slots ([`CONCURRENCY`]), the longest waiting first.
    /// Each run goes on its own task; the handles resolve when they finish.
    pub async fn start_due(&self, now: i64) -> Result<Vec<JoinHandle<RunReport>>, sqlx::Error> {
        let free = self.permits.available_permits();
        if free == 0 {
            return Ok(Vec::new());
        }
        let limit = i64::try_from(free).unwrap_or(i64::MAX);
        let mut due = Vec::new();
        for job in self.jobs.iter() {
            for run in repo::due(&self.state.db, job.kind(), now, limit).await? {
                due.push((run.next_run_at, run.user, job.clone()));
            }
        }
        due.sort_by(|a, b| (a.0, a.1.user_id()).cmp(&(b.0, b.1.user_id())));

        let mut handles = Vec::new();
        // Two due runs of one user: the first takes the user's lock, the second waits for a later tick.
        for (_, user, job) in due {
            let Ok(permit) = self.permits.clone().try_acquire_owned() else { break };
            let scheduler = self.clone();
            handles.push(tokio::spawn(async move {
                let report = scheduler.run_one(&job, user).await;
                drop(permit);
                report
            }));
        }
        Ok(handles)
    }

    /// Schedules new users, starts what is due at `now`, and waits for those runs to finish. What the tests drive.
    pub async fn run_due(&self, now: i64) -> Result<Vec<RunReport>, sqlx::Error> {
        self.schedule_new_users(now).await?;
        let mut reports = Vec::new();
        for handle in self.start_due(now).await? {
            if let Ok(report) = handle.await {
                reports.push(report);
            }
        }
        Ok(reports)
    }

    /// Runs `job` for `user` under the user's lock, and records how it went. A run whose lock another run holds doesn't
    /// start, and stays due.
    async fn run_one(&self, job: &Arc<dyn Job>, user: UserScope) -> RunReport {
        let kind = job.kind();
        let pool = &self.state.db;
        let holder = uuid::Uuid::new_v4().to_string();
        let lease_ms = millis(self.lease);
        let started_at = db::now_ms();
        let skipped = RunReport { user: user.clone(), kind, status: None, error: None };

        // The lock outlasts the run's cut-off a little, so the next run can't start before this one is stopped.
        let locked_until = started_at.saturating_add(lease_ms).saturating_add(millis(LOCK_GRACE));
        match repo::try_lock(pool, &user, &holder, kind, started_at, locked_until).await {
            Ok(true) => {}
            Ok(false) => return skipped,
            Err(_) => {
                tracing::error!(job = kind, "a job's user lock could not be taken");
                return skipped;
            }
        }
        if repo::started(pool, &user, kind, started_at).await.is_err() {
            tracing::error!(job = kind, "a job's start could not be recorded");
        }

        // The run goes on its own task, so a panic is caught and recorded like any failure.
        let mut run = {
            let (job, state, user) = (job.clone(), self.state.clone(), user.clone());
            tokio::spawn(async move { job.run(&state, &user).await })
        };
        let result = match tokio::time::timeout(self.lease, &mut run).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(JobError::CRASHED),
            Err(_) => {
                run.abort();
                Err(JobError::TIMED_OUT)
            }
        };
        let (status, error) = match result {
            Ok(Outcome::Done) => (RunStatus::Ok, None),
            Ok(Outcome::NothingToDo) => (RunStatus::Skipped, None),
            Err(e) => (RunStatus::Failed, Some(e.code)),
        };

        let finished_at = db::now_ms();
        let every_ms = millis(job.every());
        let next = next_slot(finished_at, offset_ms(&user, kind, every_ms), every_ms);
        if repo::finished(pool, &user, kind, status, error, finished_at, next).await.is_err() {
            tracing::error!(job = kind, "a job's result could not be recorded");
        }
        if repo::unlock(pool, &user, &holder).await.is_err() {
            tracing::warn!(job = kind, "a job's user lock could not be released; it frees itself when its lease ends");
        }
        let duration_ms = finished_at - started_at;
        match error {
            None => tracing::info!(job = kind, status = status.as_str(), duration_ms, "job finished"),
            Some(code) => tracing::warn!(job = kind, status = status.as_str(), error = code, duration_ms, "job failed"),
        }
        RunReport { user, kind, status: Some(status), error }
    }

    /// Runs the scheduler every [`TICK`] until the process stops. Runs in flight when it stops are cut off; their
    /// locks free themselves when their leases end, and they run again then.
    pub fn spawn(self) -> JoinHandle<()> {
        tokio::spawn(async move {
            let mut ticks = tokio::time::interval(TICK);
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                ticks.tick().await;
                let now = db::now_ms();
                if self.schedule_new_users(now).await.is_err() {
                    tracing::error!("the job scheduler could not schedule new users");
                }
                // The runs carry on alone; the next tick starts what is due then.
                if self.start_due(now).await.is_err() {
                    tracing::error!("the job scheduler could not read the due jobs");
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 60 * 60 * 1000;

    #[test]
    fn the_next_slot_is_after_the_instant_at_the_offset() {
        assert_eq!(next_slot(0, 10, 100), 10);
        assert_eq!(next_slot(10, 10, 100), 110);
        assert_eq!(next_slot(11, 10, 100), 110);
        assert_eq!(next_slot(250, 60, 100), 260);
        assert_eq!(next_slot(270, 60, 100), 360);
        assert_eq!(next_slot(-5, 10, 100), 10);
    }

    #[test]
    fn an_offset_is_stable_and_within_the_interval() {
        let user = UserScope::system("user-1");
        let offset = offset_ms(&user, "garmin_sync", HOUR);
        assert_eq!(offset, offset_ms(&user, "garmin_sync", HOUR));
        assert!((0..HOUR).contains(&offset));
        assert_ne!(offset, offset_ms(&user, "score_refresh", HOUR), "each job has its own offset");
    }

    #[test]
    fn users_spread_over_the_interval() {
        // 600 invented users over an hour, in minutes: no minute holds more than a handful.
        let mut per_minute = [0u32; 60];
        for i in 0..600 {
            let offset = offset_ms(&UserScope::system(format!("user-{i}")), "garmin_sync", HOUR);
            per_minute[usize::try_from(offset / 60_000).unwrap()] += 1;
        }
        let busiest = per_minute.iter().max().unwrap();
        let empty = per_minute.iter().filter(|&&n| n == 0).count();
        assert!(*busiest <= 25, "{per_minute:?}");
        assert_eq!(empty, 0, "{per_minute:?}");
    }
}
