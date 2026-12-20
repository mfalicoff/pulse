//! The job scheduler (`src/jobs/`): staggered schedules, the per-user lock, the recorded outcomes, the lease, on
//! SQLite and on Postgres. The jobs and users are invented.

mod common;

use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pulse_api::app::AppState;
use pulse_api::db;
use pulse_api::jobs::repo::{self, JobState, RunStatus};
use pulse_api::jobs::{Job, JobError, JobFuture, Outcome, Scheduler, next_slot, offset_ms};
use pulse_api::scope::UserScope;
use sqlx::AnyPool;
use tokio::sync::Notify;

const HOUR: Duration = Duration::from_secs(60 * 60);
const HOUR_MS: i64 = 60 * 60 * 1000;

/// What a [`TestJob`] does when it runs, set between runs.
const DONE: u8 = 0;
const NOTHING: u8 = 1;
const FAIL: u8 = 2;
const PANIC: u8 = 3;
const HANG: u8 = 4;

/// An invented job: records who it ran for and how many ran at once, then does what `mode` says. With a gate, it
/// signals `started` and waits for `release`.
struct TestJob {
    kind: &'static str,
    mode: AtomicU8,
    delay: Duration,
    ran_for: Mutex<Vec<String>>,
    active: Arc<AtomicUsize>,
    peak: Arc<AtomicUsize>,
    gate: Option<(Arc<Notify>, Arc<Notify>)>,
}

impl TestJob {
    fn new(kind: &'static str) -> Self {
        TestJob {
            kind,
            mode: AtomicU8::new(DONE),
            delay: Duration::ZERO,
            ran_for: Mutex::new(Vec::new()),
            active: Arc::new(AtomicUsize::new(0)),
            peak: Arc::new(AtomicUsize::new(0)),
            gate: None,
        }
    }

    fn set(&self, mode: u8) {
        self.mode.store(mode, Ordering::SeqCst);
    }

    fn runs(&self) -> usize {
        self.ran_for.lock().unwrap().len()
    }
}

impl Job for TestJob {
    fn kind(&self) -> &'static str {
        self.kind
    }

    fn every(&self) -> Duration {
        HOUR
    }

    fn run<'a>(&'a self, _state: &'a AppState, user: &'a UserScope) -> JobFuture<'a> {
        Box::pin(async move {
            self.ran_for.lock().unwrap().push(user.user_id().to_owned());
            let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak.fetch_max(now, Ordering::SeqCst);
            if let Some((started, release)) = &self.gate {
                started.notify_one();
                release.notified().await;
            }
            tokio::time::sleep(self.delay).await;
            self.active.fetch_sub(1, Ordering::SeqCst);
            match self.mode.load(Ordering::SeqCst) {
                NOTHING => Ok(Outcome::NothingToDo),
                FAIL => Err(JobError::new("key_expired")),
                PANIC => panic!("an invented job panicked"),
                HANG => {
                    tokio::time::sleep(Duration::from_secs(600)).await;
                    Ok(Outcome::Done)
                }
                _ => Ok(Outcome::Done),
            }
        })
    }
}

fn state(pool: &AnyPool) -> AppState {
    AppState {
        db: pool.clone(),
        http: reqwest::Client::new(),
        planner: pulse_api::planner::Planner::new("http://127.0.0.1:9").unwrap(),
        ready_timeout: Duration::from_millis(500),
        files_dir: std::env::temp_dir().join("pulse-test-files-unused"),
        secret_key: None,
        garmin: pulse_api::garmin::Garmin::new("http://127.0.0.1:9").unwrap(),
        intervals_url: "http://127.0.0.1:9".into(),
        auth_limiter: pulse_api::auth::limits::AuthLimiter::new(Default::default()),
    }
}

/// Adds invented users straight to the database (no endpoint is under test here), and returns their scopes.
async fn users(pool: &AnyPool, count: usize) -> Vec<UserScope> {
    let mut scopes = Vec::new();
    for i in 0..count {
        let id = uuid::Uuid::new_v4().to_string();
        sqlx::query("INSERT INTO users (id, email, password_hash, is_admin, created_at) VALUES ($1, $2, $3, 0, 0)")
            .bind(&id)
            .bind(format!("user-{i}-{id}@example.com"))
            .bind("not-a-hash")
            .execute(pool)
            .await
            .unwrap();
        scopes.push(UserScope::system(id));
    }
    scopes
}

fn scheduler(pool: &AnyPool, jobs: &[Arc<TestJob>]) -> Scheduler {
    Scheduler::new(state(pool), jobs.iter().map(|j| j.clone() as Arc<dyn Job>).collect())
}

async fn job_state(pool: &AnyPool, user: &UserScope, kind: &str) -> JobState {
    let states = repo::states(pool, user, db::now_ms()).await.unwrap();
    states.into_iter().find(|s| s.kind == kind).unwrap_or_else(|| panic!("{kind} isn't scheduled"))
}

/// Makes `kind` due now for `user`.
async fn due_now(pool: &AnyPool, user: &UserScope, kind: &str) {
    repo::request_run(pool, user, kind, 0).await.unwrap();
}

#[tokio::test]
async fn each_user_is_scheduled_once_at_their_own_staggered_slot() {
    for test_db in common::databases().await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let people = users(pool, 3).await;
        let job = Arc::new(TestJob::new("sync"));
        let scheduler = scheduler(pool, std::slice::from_ref(&job));
        let now = 1_800_000_000_000;

        assert_eq!(scheduler.schedule_new_users(now).await.unwrap(), 3, "{kind}");
        assert_eq!(scheduler.schedule_new_users(now + 1).await.unwrap(), 0, "{kind}: once each");

        let mut slots = Vec::new();
        for user in &people {
            let state = job_state(pool, user, "sync").await;
            assert_eq!(state.next_run_at, next_slot(now, offset_ms(user, "sync", HOUR_MS), HOUR_MS), "{kind}");
            assert!(state.next_run_at > now && state.next_run_at <= now + HOUR_MS, "{kind}");
            assert_eq!(state.last_status, None, "{kind}");
            slots.push(state.next_run_at);
        }
        slots.sort_unstable();
        slots.dedup();
        assert_eq!(slots.len(), 3, "{kind}: each user has their own minute");

        // A user who signs up later is scheduled at the next tick.
        let later = users(pool, 1).await;
        assert_eq!(scheduler.schedule_new_users(now).await.unwrap(), 1, "{kind}");
        job_state(pool, &later[0], "sync").await;
        test_db.close().await;
    }
}

#[tokio::test]
async fn due_runs_run_and_are_rescheduled_at_the_users_slot() {
    for test_db in common::databases().await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let people = users(pool, 2).await;
        let job = Arc::new(TestJob::new("sync"));
        let scheduler = scheduler(pool, std::slice::from_ref(&job));
        let now = db::now_ms();

        assert!(scheduler.run_due(now).await.unwrap().is_empty(), "{kind}: nothing is due yet");
        assert_eq!(job.runs(), 0, "{kind}");

        let reports = scheduler.run_due(now + HOUR_MS).await.unwrap();
        assert_eq!(reports.len(), 2, "{kind}");
        assert!(reports.iter().all(|r| r.status == Some(RunStatus::Ok)), "{kind}: {reports:?}");
        for user in &people {
            let state = job_state(pool, user, "sync").await;
            assert_eq!(state.last_status.as_deref(), Some("ok"), "{kind}");
            assert_eq!(state.last_success_at, state.last_finished_at, "{kind}");
            assert!(state.last_started_at.is_some() && state.running_until.is_none(), "{kind}");
            let finished = state.last_finished_at.unwrap();
            assert!(state.next_run_at > finished && state.next_run_at <= finished + HOUR_MS, "{kind}");
            assert_eq!(state.next_run_at.rem_euclid(HOUR_MS), offset_ms(user, "sync", HOUR_MS), "{kind}");
        }
        // Run, they aren't due again until their next slot.
        assert!(scheduler.run_due(db::now_ms()).await.unwrap().is_empty(), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn one_job_runs_at_a_time_per_user_and_users_run_side_by_side() {
    for test_db in common::databases().await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let people = users(pool, 2).await;
        let (active, peak) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let slow = |name| {
            Arc::new(TestJob {
                delay: Duration::from_millis(300),
                active: active.clone(),
                peak: peak.clone(),
                ..TestJob::new(name)
            })
        };
        let (sync, refresh) = (slow("sync"), slow("refresh"));
        let scheduler = scheduler(pool, &[sync.clone(), refresh.clone()]);
        scheduler.schedule_new_users(db::now_ms()).await.unwrap();

        // One user, two jobs due at once: one takes the user's lock, the other doesn't start and stays due.
        due_now(pool, &people[0], "sync").await;
        due_now(pool, &people[0], "refresh").await;
        let reports = scheduler.run_due(db::now_ms()).await.unwrap();
        let ran: Vec<_> = reports.iter().filter(|r| r.status.is_some()).collect();
        assert_eq!((reports.len(), ran.len()), (2, 1), "{kind}: {reports:?}");
        assert_eq!(peak.load(Ordering::SeqCst), 1, "{kind}");
        let reports = scheduler.run_due(db::now_ms()).await.unwrap();
        assert_eq!(reports.len(), 1, "{kind}: the other ran next: {reports:?}");
        assert_ne!(reports[0].kind, ran[0].kind, "{kind}");
        assert_eq!((sync.runs(), refresh.runs()), (1, 1), "{kind}");

        // Two users: their runs go side by side.
        peak.store(0, Ordering::SeqCst);
        for user in &people {
            due_now(pool, user, "sync").await;
        }
        let reports = scheduler.run_due(db::now_ms()).await.unwrap();
        assert!(reports.iter().all(|r| r.status == Some(RunStatus::Ok)), "{kind}: {reports:?}");
        assert_eq!(peak.load(Ordering::SeqCst), 2, "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn failures_keep_their_first_time_and_a_success_or_skip_clears_them() {
    for test_db in common::databases().await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let user = users(pool, 1).await.remove(0);
        let job = Arc::new(TestJob::new("sync"));
        let scheduler = scheduler(pool, std::slice::from_ref(&job));
        scheduler.schedule_new_users(db::now_ms()).await.unwrap();

        job.set(FAIL);
        due_now(pool, &user, "sync").await;
        let reports = scheduler.run_due(db::now_ms()).await.unwrap();
        assert_eq!(reports[0].error, Some("key_expired"), "{kind}");
        let first = job_state(pool, &user, "sync").await;
        assert_eq!(
            (first.last_status.as_deref(), first.last_error.as_deref()),
            (Some("failed"), Some("key_expired")),
            "{kind}"
        );
        assert_eq!(first.failing_since, first.last_finished_at, "{kind}");
        assert_eq!(first.last_success_at, None, "{kind}");

        tokio::time::sleep(Duration::from_millis(5)).await;
        due_now(pool, &user, "sync").await;
        scheduler.run_due(db::now_ms()).await.unwrap();
        let second = job_state(pool, &user, "sync").await;
        assert_eq!(second.failing_since, first.failing_since, "{kind}: still failing since the first");
        assert!(second.last_finished_at > first.last_finished_at, "{kind}");

        job.set(DONE);
        due_now(pool, &user, "sync").await;
        scheduler.run_due(db::now_ms()).await.unwrap();
        let ok = job_state(pool, &user, "sync").await;
        assert_eq!((ok.last_status.as_deref(), ok.last_error, ok.failing_since), (Some("ok"), None, None), "{kind}");

        job.set(FAIL);
        due_now(pool, &user, "sync").await;
        scheduler.run_due(db::now_ms()).await.unwrap();
        job.set(NOTHING);
        due_now(pool, &user, "sync").await;
        scheduler.run_due(db::now_ms()).await.unwrap();
        let skipped = job_state(pool, &user, "sync").await;
        assert_eq!(
            (skipped.last_status.as_deref(), skipped.last_error, skipped.failing_since),
            (Some("skipped"), None, None),
            "{kind}"
        );
        assert_eq!(skipped.last_success_at, ok.last_success_at, "{kind}: a skip isn't a success");
        test_db.close().await;
    }
}

#[tokio::test]
async fn a_run_past_its_lease_or_one_that_panics_fails_and_frees_its_user() {
    for test_db in common::databases().await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let user = users(pool, 1).await.remove(0);
        let job = Arc::new(TestJob::new("sync"));
        let scheduler = scheduler(pool, std::slice::from_ref(&job)).with_lease(Duration::from_millis(200));
        scheduler.schedule_new_users(db::now_ms()).await.unwrap();

        for (mode, code) in [(HANG, "timed_out"), (PANIC, "crashed")] {
            job.set(mode);
            due_now(pool, &user, "sync").await;
            let reports = tokio::time::timeout(Duration::from_secs(10), scheduler.run_due(db::now_ms()))
                .await
                .expect("the run is cut off")
                .unwrap();
            assert_eq!(reports[0].error, Some(code), "{kind}");
            let state = job_state(pool, &user, "sync").await;
            assert_eq!((state.last_error.as_deref(), state.running_until), (Some(code), None), "{kind}");
        }

        // The user is free again: the next run takes the lock.
        job.set(DONE);
        due_now(pool, &user, "sync").await;
        let reports = scheduler.run_due(db::now_ms()).await.unwrap();
        assert_eq!(reports[0].status, Some(RunStatus::Ok), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn a_lock_is_held_until_its_lease_ends_and_only_its_holder_releases_it() {
    for test_db in common::databases().await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let people = users(pool, 2).await;
        let (a, b) = (&people[0], &people[1]);

        assert!(repo::try_lock(pool, a, "run-1", "sync", 0, 100).await.unwrap(), "{kind}");
        assert!(!repo::try_lock(pool, a, "run-2", "refresh", 50, 150).await.unwrap(), "{kind}: held");
        assert!(repo::try_lock(pool, b, "run-3", "sync", 50, 150).await.unwrap(), "{kind}: another user's is free");
        // A run that died: its lease ends, and the next run takes over.
        assert!(repo::try_lock(pool, a, "run-2", "refresh", 100, 200).await.unwrap(), "{kind}: lease ended");
        // The dead run's release doesn't free the new holder's lock.
        repo::unlock(pool, a, "run-1").await.unwrap();
        assert!(!repo::try_lock(pool, a, "run-4", "sync", 150, 250).await.unwrap(), "{kind}");
        repo::unlock(pool, a, "run-2").await.unwrap();
        assert!(repo::try_lock(pool, a, "run-4", "sync", 150, 250).await.unwrap(), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn a_running_job_shows_as_running() {
    for test_db in common::databases().await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let user = users(pool, 1).await.remove(0);
        let (started, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        let job = Arc::new(TestJob { gate: Some((started.clone(), release.clone())), ..TestJob::new("sync") });
        let scheduler = scheduler(pool, std::slice::from_ref(&job));
        scheduler.schedule_new_users(db::now_ms()).await.unwrap();
        due_now(pool, &user, "sync").await;

        let handles = scheduler.start_due(db::now_ms()).await.unwrap();
        started.notified().await;
        let running = job_state(pool, &user, "sync").await;
        assert!(running.running_until.is_some(), "{kind}");
        assert!(running.last_started_at.is_some() && running.last_finished_at.is_none(), "{kind}");

        release.notify_one();
        for handle in handles {
            handle.await.unwrap();
        }
        assert!(job_state(pool, &user, "sync").await.running_until.is_none(), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn asking_for_a_run_brings_it_forward_but_never_back() {
    for test_db in common::databases().await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let user = users(pool, 1).await.remove(0);
        repo::schedule(pool, &user, "sync", 5_000).await.unwrap();
        repo::request_run(pool, &user, "sync", 9_000).await.unwrap();
        assert_eq!(job_state(pool, &user, "sync").await.next_run_at, 5_000, "{kind}");
        repo::request_run(pool, &user, "sync", 1_000).await.unwrap();
        assert_eq!(job_state(pool, &user, "sync").await.next_run_at, 1_000, "{kind}");
        // A job not scheduled yet is scheduled by the request.
        repo::request_run(pool, &user, "refresh", 2_000).await.unwrap();
        assert_eq!(job_state(pool, &user, "refresh").await.next_run_at, 2_000, "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn deleting_a_user_deletes_their_jobs_and_lock() {
    for test_db in common::databases().await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let people = users(pool, 2).await;
        for user in &people {
            repo::schedule(pool, user, "sync", 5_000).await.unwrap();
            assert!(repo::try_lock(pool, user, "run", "sync", 0, i64::MAX).await.unwrap(), "{kind}");
        }
        sqlx::query("DELETE FROM users WHERE id = $1").bind(people[0].user_id()).execute(pool).await.unwrap();

        for (table, left) in [("user_jobs", 1), ("user_job_locks", 1)] {
            let sql = format!("SELECT count(*) FROM {table}");
            let count: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(sql)).fetch_one(pool).await.unwrap();
            assert_eq!(count, left, "{kind}: {table}");
        }
        assert!(repo::states(pool, &people[0], 0).await.unwrap().is_empty(), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
#[should_panic(expected = "two jobs share the kind sync")]
async fn two_jobs_cannot_share_a_kind() {
    let pool = db::connect_lazy("sqlite::memory:", Duration::from_secs(1)).unwrap();
    let _ = scheduler(&pool, &[Arc::new(TestJob::new("sync")), Arc::new(TestJob::new("sync"))]);
}
