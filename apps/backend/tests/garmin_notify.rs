//! What a finished Garmin sync raises (`src/garmin/notify.rs`): the morning recovery and "which routine?" for a
//! strength session the watch recorded, through the sync job against a fake Garmin (`common::fake_garmin`), on SQLite
//! and Postgres, for two users. Every key, night, session and routine is invented.

mod common;

use axum::Router;
use axum::http::StatusCode;
use chrono::{NaiveDate, NaiveDateTime, TimeDelta};
use common::fake_garmin::{self, Shared, jwt, server_key};
use common::{TestDb, TestUser, call};
use pulse_api::garmin::DailyMetrics;
use pulse_api::garmin::notify;
use pulse_api::garmin::store;
use pulse_api::garmin::sync;
use pulse_api::health_samples::{self, NewSample, Source, Values, Workout};
use pulse_api::jobs::Outcome;
use pulse_api::notifications::{self, Kind, Notification, Settings};
use pulse_api::scope::UserScope;
use pulse_api::secret_box::SecretKind;
use pulse_api::user_secrets;
use serde_json::{Value, json};
use sqlx::AnyPool;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const HOUR_MS: i64 = 60 * 60 * 1000;

fn instant(text: &str) -> i64 {
    NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").unwrap().and_utc().timestamp_millis()
}

/// 2027-03-10 12:00 UTC: "now" for the sync runs.
fn now() -> i64 {
    instant("2027-03-10 12:00:00")
}

const DATE: &str = "2027-03-10";

struct Setup {
    db: TestDb,
    app: Router,
    garmin: Shared,
    state: pulse_api::app::AppState,
    a: TestUser,
    b: TestUser,
    _files: tempfile::TempDir,
}

async fn setups() -> Vec<Setup> {
    let mut all = Vec::new();
    for db in common::databases().await {
        let files = tempfile::tempdir().unwrap();
        let (garmin, url) = fake_garmin::start().await;
        let app = fake_garmin::app(&db.pool, files.path(), &url);
        let state = fake_garmin::state(&db.pool, files.path(), &url);
        let users = common::two_users(&app).await;
        for user in [&users.a, &users.b] {
            let key = jwt((now() + 100 * DAY_MS) / 1000, &format!("invented-key-{}", user.user_id));
            user_secrets::put(&db.pool, Some(&server_key()), &user.scope(), SecretKind::Garmin, &key).await.unwrap();
        }
        all.push(Setup { db, app, garmin, state, a: users.a, b: users.b, _files: files });
    }
    all
}

/// `days` invented Garmin days up to `last`: nights of about 7.5 h from 23:00 local (UTC+1), HRV around 60 ms,
/// resting heart rate around 50, stress around 30.
async fn seed_nights(pool: &AnyPool, user: &UserScope, last: NaiveDate, days: i64) {
    for i in 0..days {
        let d = last - TimeDelta::days(i);
        let wobble = [0, 3, -2, 5, -4, 1, -1][i as usize % 7];
        let mut m = DailyMetrics::empty(d);
        let bed = d.and_hms_opt(22, 0, 0).unwrap().and_utc().timestamp_millis() - DAY_MS + i64::from(wobble) * 60_000;
        let asleep = 27_000 + i64::from(wobble) * 120;
        m.hrv_ms = Some(60.0 + f64::from(wobble));
        m.resting_hr = Some(50 + i64::from(wobble) / 2);
        m.stress_avg = Some(30 + i64::from(wobble));
        m.sleep_seconds = Some(asleep);
        m.sleep_start_at = Some(bed);
        m.sleep_end_at = Some(bed + (asleep + 1_200) * 1000);
        m.sleep_utc_offset_min = Some(60);
        m.steps = Some(8_000);
        store::save_day(pool, user, &m, 1).await.unwrap();
    }
}

async fn notifications_of(pool: &AnyPool, user: &UserScope, kind: Kind) -> Vec<Notification> {
    let mut all = notifications::inbox(pool, user, None, 100).await.unwrap().unwrap();
    all.retain(|n| n.kind == kind);
    all
}

async fn post(app: &Router, user: &TestUser, uri: &str, body: Value) -> Value {
    let (status, out) = call(app, "POST", uri, Some(&user.access_token), Some(body)).await;
    assert!(status == StatusCode::OK || status == StatusCode::CREATED, "{uri}: {status} {out}");
    out
}

#[tokio::test]
async fn a_sync_that_brings_the_night_raises_the_morning_recovery_once() {
    for s in setups().await {
        let (pool, kind) = (&s.db.pool, s.db.kind);
        let date: NaiveDate = DATE.parse().unwrap();
        seed_nights(pool, &s.a.scope(), date, 40).await;
        // Bob is still calibrating: a few nights only.
        seed_nights(pool, &s.b.scope(), date, 5).await;

        for user in [&s.a, &s.b] {
            assert_eq!(sync::run_at(&s.state, &user.scope(), now()).await, Ok(Outcome::Done), "{kind}");
        }
        let alice = notifications_of(pool, &s.a.scope(), Kind::MorningRecovery).await;
        assert_eq!(alice.len(), 1, "{kind}: {alice:?}");
        let n = &alice[0];
        assert_eq!(n.title, "Your recovery is ready", "{kind}");
        assert_eq!(n.target.as_deref(), Some("/recovery?date=2027-03-10"), "{kind}");
        let rest = n.body.strip_prefix("Recovery ").unwrap_or_else(|| panic!("{kind}: {}", n.body));
        let (score, target) = rest.split_once(". Today's strain target is ").expect("the strain target");
        assert!(score.parse::<u8>().is_ok_and(|v| v <= 100), "{kind}: {}", n.body);
        assert!(["14–18.", "10–14.", "0–10."].contains(&target), "{kind}: {}", n.body);
        assert!(notifications_of(pool, &s.b.scope(), Kind::MorningRecovery).await.is_empty(), "{kind}: calibrating");

        // The next hourly sync raises nothing new.
        let later = now() + HOUR_MS;
        assert_eq!(sync::run_at(&s.state, &s.a.scope(), later).await, Ok(Outcome::Done), "{kind}");
        assert_eq!(notifications_of(pool, &s.a.scope(), Kind::MorningRecovery).await.len(), 1, "{kind}");
        assert_eq!(notify::morning_recovery(pool, &s.a.scope(), later).await.unwrap(), None, "{kind}");
        s.db.close().await;
    }
}

#[tokio::test]
async fn an_old_night_or_the_setting_off_raises_no_morning_recovery() {
    for s in setups().await {
        let (pool, kind) = (&s.db.pool, s.db.kind);
        let date: NaiveDate = DATE.parse().unwrap();
        seed_nights(pool, &s.a.scope(), date, 40).await;
        seed_nights(pool, &s.b.scope(), date, 40).await;

        // The night ended almost a day ago: no longer this morning's news.
        let evening = instant("2027-03-11 02:00:00");
        assert_eq!(notify::morning_recovery(pool, &s.a.scope(), evening).await.unwrap(), None, "{kind}");
        // Two days later, the latest night is too old to look at.
        assert_eq!(notify::morning_recovery(pool, &s.a.scope(), now() + 3 * DAY_MS).await.unwrap(), None, "{kind}");

        let off = Settings { morning_recovery: false, ..Settings::default() };
        notifications::set_settings(pool, &s.b.scope(), &off, now()).await.unwrap();
        assert_eq!(notify::morning_recovery(pool, &s.b.scope(), now()).await.unwrap(), None, "{kind}");
        assert!(notifications_of(pool, &s.b.scope(), Kind::MorningRecovery).await.is_empty(), "{kind}");

        // Alice, in time: raised for her alone.
        assert_eq!(notify::morning_recovery(pool, &s.a.scope(), now()).await.unwrap(), Some(date), "{kind}");
        assert!(notifications_of(pool, &s.b.scope(), Kind::MorningRecovery).await.is_empty(), "{kind}");
        s.db.close().await;
    }
}

#[tokio::test]
async fn a_strength_session_from_the_watch_asks_which_routine_once() {
    for s in setups().await {
        let (pool, kind) = (&s.db.pool, s.db.kind);
        for user in [&s.a, &s.b] {
            let routine = json!({ "name": "Invented Push", "exercises": [
                { "name": "Bench Press", "sets": 4, "reps_min": 6, "reps_max": 8 } ] });
            post(&s.app, user, "/api/v1/routines", routine).await;
        }
        {
            let mut g = s.garmin.lock().unwrap();
            // At UTC+1: 08:00 local this morning, 30 minutes.
            g.activity(3, "strength_training", "2027-03-10 07:00:00", 60);
            // Last week's: too old to ask about.
            g.activity(4, "strength_training", "2027-03-08 07:00:00", 60);
            // A run is never asked about.
            g.activity(5, "running", "2027-03-10 09:00:00", 60);
        }
        assert_eq!(sync::run_at(&s.state, &s.a.scope(), now()).await, Ok(Outcome::Done), "{kind}");
        let asked = notifications_of(pool, &s.a.scope(), Kind::WhichRoutine).await;
        assert_eq!(asked.len(), 1, "{kind}: {asked:?}");
        assert_eq!(asked[0].title, "Strength session this morning", "{kind}");
        assert_eq!(asked[0].body, "Which routine? Tap to pick it.", "{kind}");
        assert_eq!(asked[0].target.as_deref(), Some("/train/log?session=garmin%3A3"), "{kind}");

        // Again an hour later: still once.
        assert_eq!(sync::run_at(&s.state, &s.a.scope(), now() + HOUR_MS).await, Ok(Outcome::Done), "{kind}");
        assert_eq!(notifications_of(pool, &s.a.scope(), Kind::WhichRoutine).await.len(), 1, "{kind}");

        // Bob's phone (Health Connect) recorded his session too: the phone asks, not the server. Nothing of Alice's
        // reaches him.
        let lift = NewSample {
            record_id: "lift-1".to_owned(),
            start_at: instant("2027-03-10 07:00:00"),
            end_at: Some(instant("2027-03-10 07:30:00")),
            utc_offset_min: 60,
            origin: Some("com.example.workouts".to_owned()),
            values: Values::Workout(Workout { activity_type: "strength_training".to_owned(), title: None }),
        };
        health_samples::apply(pool, &s.b.scope(), Source::HealthConnect, &[lift], &[], 1).await.unwrap();
        assert_eq!(sync::run_at(&s.state, &s.b.scope(), now()).await, Ok(Outcome::Done), "{kind}");
        assert!(notifications_of(pool, &s.b.scope(), Kind::WhichRoutine).await.is_empty(), "{kind}");
        s.db.close().await;
    }
}

#[tokio::test]
async fn a_session_with_its_routine_or_the_setting_off_is_not_asked_about() {
    for s in setups().await {
        let (pool, kind) = (&s.db.pool, s.db.kind);
        for user in [&s.a, &s.b] {
            let routine = json!({ "name": "Invented activity 3", "exercises": [
                { "name": "Back Squat", "sets": 4, "reps_min": 5, "reps_max": 6 } ] });
            post(&s.app, user, "/api/v1/routines", routine).await;
        }
        s.garmin.lock().unwrap().activity(3, "strength_training", "2027-03-10 07:00:00", 60);
        // Alice's session is titled with her routine's name: linked without asking.
        assert_eq!(sync::run_at(&s.state, &s.a.scope(), now()).await, Ok(Outcome::Done), "{kind}");
        assert!(notifications_of(pool, &s.a.scope(), Kind::WhichRoutine).await.is_empty(), "{kind}");

        // Bob's routine is renamed, so his session has none, but he turned the prompt off.
        let off = Settings { which_routine: false, ..Settings::default() };
        notifications::set_settings(pool, &s.b.scope(), &off, now()).await.unwrap();
        let routines = pulse_api::routines::list(pool, &s.b.scope()).await.unwrap();
        let (status, body) = call(
            &s.app,
            "PUT",
            &format!("/api/v1/routines/{}", routines[0].id),
            Some(&s.b.access_token),
            Some(json!({ "name": "Invented Legs", "exercises": [
                { "name": "Back Squat", "sets": 4, "reps_min": 5, "reps_max": 6 } ] })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{kind}: {body}");
        assert_eq!(sync::run_at(&s.state, &s.b.scope(), now()).await, Ok(Outcome::Done), "{kind}");
        assert_eq!(notify::which_routine(pool, &s.b.scope(), now()).await.unwrap(), 0, "{kind}");
        assert!(notifications_of(pool, &s.b.scope(), Kind::WhichRoutine).await.is_empty(), "{kind}");
        s.db.close().await;
    }
}
