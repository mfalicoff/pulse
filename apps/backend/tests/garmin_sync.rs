//! The Garmin sync job (`src/garmin/sync.rs`) and the Garmin connection endpoints (`src/garmin/handlers.rs`), against a
//! fake Garmin (`common::fake_garmin`), on SQLite and Postgres. Every key, activity and metric is invented.

mod common;

use axum::http::StatusCode;
use chrono::{NaiveDate, NaiveDateTime};
use common::fake_garmin::{self, FakeGarmin, Shared, jwt, server_key};
use common::fit_writer::{Activity, Sample, SessionSpec, sport};
use common::{TwoUsers, call};
use pulse_api::activity_files;
use pulse_api::garmin::store::{self, FitFile};
use pulse_api::garmin::sync::{self, GarminSync, KIND};
use pulse_api::jobs::repo::{self as jobs, RunStatus};
use pulse_api::jobs::{Job, JobError, Outcome, Scheduler};
use pulse_api::scope::UserScope;
use pulse_api::secret_box::SecretKind;
use pulse_api::user_secrets;
use serde_json::json;
use sqlx::AnyPool;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// 2027-03-10 12:00 UTC: "now" for the sync runs.
fn now() -> i64 {
    instant("2027-03-10 12:00:00")
}

fn instant(text: &str) -> i64 {
    NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").unwrap().and_utc().timestamp_millis()
}

fn date(text: &str) -> NaiveDate {
    text.parse().unwrap()
}

/// A key that is a JWT expiring `days` days after [`now`].
fn key_expiring_in(days: i64, who: &str) -> String {
    jwt((now() + days * DAY_MS) / 1000, &format!("invented-key-{who}"))
}

fn alice() -> UserScope {
    UserScope::system("user-a")
}

fn bob() -> UserScope {
    UserScope::system("user-b")
}

/// An invented run's FIT file, recorded at UTC+1.
fn fit_file(start_s: i64) -> Vec<u8> {
    let samples = (0..30).map(|_| Sample { heart_rate: Some(140), ..Sample::default() }).collect();
    let mut activity = Activity::new(start_s, vec![SessionSpec { sport: sport::RUNNING, samples, laps: vec![] }]);
    activity.utc_offset_s = Some(3600);
    activity.encode()
}

async fn save_key(pool: &AnyPool, user: &UserScope, key: &str) {
    user_secrets::put(pool, Some(&server_key()), user, SecretKind::Garmin, key).await.unwrap();
}

fn fake(shared: &Shared) -> std::sync::MutexGuard<'_, FakeGarmin> {
    shared.lock().unwrap()
}

#[tokio::test]
async fn the_first_sync_goes_back_eight_weeks_and_stores_activities_files_and_days() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let files = tempfile::tempdir().unwrap();
        let (garmin, url) = fake_garmin::start().await;
        {
            let mut g = fake(&garmin);
            g.activity(1, "running", "2027-01-05 07:00:00", 60); // before the 8 weeks
            g.activity(2, "road_biking", "2027-01-20 23:30:00", 60); // the next day on the watch
            g.activity(3, "strength_training", "2027-03-09 18:00:00", 60);
            g.fit(2, &fit_file(instant("2027-01-20 23:30:00") / 1000));
            g.downloads.insert(3, (200, b"not a FIT file".to_vec()));
            g.hrv.insert("2027-03-08".into(), 61.5);
            g.sleep.insert("2027-03-08".into(), 27_000);
            g.hrv.insert("2027-01-01".into(), 40.0); // before the 8 weeks
        }
        let state = fake_garmin::state(pool, files.path(), &url);
        save_key(pool, &alice(), &key_expiring_in(100, "a")).await;

        assert_eq!(sync::run_at(&state, &alice(), now()).await, Ok(Outcome::Done), "{kind}");

        let list = fake(&garmin).requests_to("/activitylist-service");
        assert!(list[0].contains("startDate=2027-01-13&endDate=2027-03-11"), "{kind}: {list:?}");
        let activities = store::activities(pool, &alice(), "2000-01-01", "2100-01-01").await.unwrap();
        let ids: Vec<i64> = activities.iter().map(|a| a.garmin_id).collect();
        assert_eq!(ids, [2, 3], "{kind}");
        let bike = &activities[0];
        assert_eq!((bike.sport.as_str(), bike.local_date.as_str()), ("bike", "2027-01-21"), "{kind}");
        assert_eq!((bike.utc_offset_min, bike.fit()), (Some(60), FitFile::Stored), "{kind}");
        assert_eq!(bike.start_at, instant("2027-01-20 23:30:00"), "{kind}");
        assert_eq!(activities[1].fit(), FitFile::Unreadable, "{kind}: a file that doesn't parse is noted");
        let stored = activity_files::get(pool, &alice(), "garmin:2").await.unwrap().expect("the FIT file");
        assert_eq!(stored.parsed.sessions.len(), 1, "{kind}");
        assert!(activity_files::get(pool, &alice(), "garmin:3").await.unwrap().is_none(), "{kind}");

        let days = store::days(pool, &alice(), "2000-01-01", "2100-01-01").await.unwrap();
        assert_eq!(days.len(), 1, "{kind}: {days:?}");
        assert_eq!((days[0].hrv_ms, days[0].sleep_seconds), (Some(61.5), Some(27_000)), "{kind}");
        // The night's detail, asked for once the summary showed a night.
        assert_eq!(days[0].sleep_spans().map(|s| s.len()), Some(4), "{kind}");
        assert_eq!((days[0].sleep_lowest_hr, days[0].sleep_respiration_avg), (Some(49), Some(15.0)), "{kind}");

        let progress = store::state(pool, &alice()).await.unwrap();
        assert_eq!(progress.history_from.as_deref(), Some("2027-01-13"), "{kind}");
        assert_eq!(progress.synced_through.as_deref(), Some("2027-03-11"), "{kind}");
        assert_eq!(progress.key_expires_at, Some(now() + 100 * DAY_MS), "{kind}");
        assert!(progress.last_synced_at.is_some(), "{kind}");

        // Nothing of it is Bob's.
        assert!(store::activities(pool, &bob(), "2000-01-01", "2100-01-01").await.unwrap().is_empty(), "{kind}");
        assert!(store::days(pool, &bob(), "2000-01-01", "2100-01-01").await.unwrap().is_empty(), "{kind}");
        assert_eq!(store::state(pool, &bob()).await.unwrap(), store::SyncState::default(), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn a_later_sync_overlaps_two_days_and_downloads_each_file_once() {
    for test_db in common::databases_with_users(&["user-a"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let files = tempfile::tempdir().unwrap();
        let (garmin, url) = fake_garmin::start().await;
        {
            let mut g = fake(&garmin);
            g.activity(10, "running", "2027-03-09 07:00:00", 60);
            g.fit(10, &fit_file(instant("2027-03-09 07:00:00") / 1000));
            g.hrv.insert("2027-03-09".into(), 55.0);
        }
        let state = fake_garmin::state(pool, files.path(), &url);
        save_key(pool, &alice(), &key_expiring_in(100, "a")).await;
        sync::run_at(&state, &alice(), now()).await.unwrap();

        // A day later: an activity uploaded late, the night's sleep scored late, and the first activity renamed.
        {
            let mut g = fake(&garmin);
            g.seen.clear();
            g.activity(11, "lap_swimming", "2027-03-09 19:00:00", 60);
            g.activities[0]["activityName"] = json!("Invented renamed run");
            g.sleep.insert("2027-03-09".into(), 25_200);
        }
        let report = sync::sync(
            &state,
            &alice(),
            &pulse_api::secret_box::Secret::new(key_expiring_in(100, "a")),
            now() + DAY_MS,
        )
        .await
        .unwrap();
        assert_eq!((report.from, report.through), (date("2027-03-09"), date("2027-03-12")), "{kind}");
        assert_eq!((report.activities, report.new_activities), (2, 1), "{kind}");

        let downloads = fake(&garmin).requests_to("/download-service");
        assert_eq!(
            downloads,
            ["/download-service/files/activity/11?"],
            "{kind}: the stored activity isn't downloaded again"
        );
        let activities = store::activities(pool, &alice(), "2027-03-01", "2027-03-31").await.unwrap();
        assert_eq!(activities.len(), 2, "{kind}: each activity once");
        assert_eq!(activities[0].name.as_deref(), Some("Invented renamed run"), "{kind}");
        assert_eq!(activities[0].fit(), FitFile::Stored, "{kind}: the file kept");
        assert_eq!(activities[1].fit(), FitFile::None, "{kind}: Garmin had no file");
        let days = store::days(pool, &alice(), "2027-03-09", "2027-03-09").await.unwrap();
        assert_eq!((days[0].hrv_ms, days[0].sleep_seconds), (Some(55.0), Some(25_200)), "{kind}: filled, kept");

        let progress = store::state(pool, &alice()).await.unwrap();
        assert_eq!(progress.history_from.as_deref(), Some("2027-01-13"), "{kind}: the history start stays");
        assert_eq!(progress.synced_through.as_deref(), Some("2027-03-12"), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn the_key_decides_whether_a_run_calls_garmin() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let files = tempfile::tempdir().unwrap();
        let (garmin, url) = fake_garmin::start().await;
        let state = fake_garmin::state(pool, files.path(), &url);

        // No key: nothing to do, and Garmin isn't called.
        assert_eq!(sync::run_at(&state, &alice(), now()).await, Ok(Outcome::NothingToDo), "{kind}");

        // An expired key fails with key_expired without calling Garmin; its expiry is recorded for the warning.
        save_key(pool, &alice(), &key_expiring_in(-1, "a")).await;
        assert_eq!(sync::run_at(&state, &alice(), now()).await, Err(JobError::new("key_expired")), "{kind}");
        assert!(fake(&garmin).seen.is_empty(), "{kind}");
        assert_eq!(store::state(pool, &alice()).await.unwrap().key_expires_at, Some(now() - DAY_MS), "{kind}");

        assert!(!adapt_requested(pool, &alice()).await, "{kind}: no sync, no adaptation rules");

        // An expiring key still syncs, and the adaptation rules are asked for after it.
        save_key(pool, &alice(), &key_expiring_in(10, "a")).await;
        assert_eq!(sync::run_at(&state, &alice(), now()).await, Ok(Outcome::Done), "{kind}");
        assert!(adapt_requested(pool, &alice()).await, "{kind}");

        // A key Garmin refuses fails with its code, and the sync doesn't move on.
        save_key(pool, &bob(), "invented-garmin-key-b-2222").await;
        fake(&garmin).refuse_key = Some(401);
        assert_eq!(sync::run_at(&state, &bob(), now()).await, Err(JobError::new("key_rejected")), "{kind}");
        let progress = store::state(pool, &bob()).await.unwrap();
        assert_eq!((progress.synced_through, progress.key_expires_at), (None, None), "{kind}");
        assert!(!adapt_requested(pool, &bob()).await, "{kind}: a failed sync asks for nothing");

        // Without the server key, a saved key can't be read.
        let mut keyless = state.clone();
        keyless.secret_key = None;
        assert_eq!(sync::run_at(&keyless, &bob(), now()).await, Err(JobError::new("server_key_missing")), "{kind}");
        test_db.close().await;
    }
}

/// Whether the adaptation rules are due for `user` at [`now`] (`plan_adapt`).
async fn adapt_requested(pool: &AnyPool, user: &UserScope) -> bool {
    let states = pulse_api::jobs::repo::states(pool, user, now()).await.unwrap();
    states.iter().any(|j| j.kind == pulse_api::plans::adapt::KIND && j.next_run_at <= now())
}

/// The `garmin` notifications `user` has, oldest first: (title, body).
async fn garmin_notifications(pool: &AnyPool, user: &UserScope) -> Vec<(String, String)> {
    let mut all = pulse_api::notifications::inbox(pool, user, None, 100).await.unwrap().unwrap();
    all.reverse();
    all.into_iter()
        .map(|n| {
            assert_eq!((n.kind, n.target.as_deref()), (pulse_api::notifications::Kind::Garmin, Some("/connect")));
            (n.title, n.body)
        })
        .collect()
}

#[tokio::test]
async fn the_key_and_a_failing_sync_raise_a_notification_once() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let files = tempfile::tempdir().unwrap();
        let (garmin, url) = fake_garmin::start().await;
        let state = fake_garmin::state(pool, files.path(), &url);

        // A key expiring in 10 days, synced twice: one notification.
        save_key(pool, &alice(), &key_expiring_in(10, "a")).await;
        for _ in 0..2 {
            assert_eq!(sync::run_at(&state, &alice(), now()).await, Ok(Outcome::Done), "{kind}");
        }
        let expiring = (
            "Your Garmin key expires soon".to_owned(),
            "It stops working in 10 days. Add a new key in Connect data to keep syncing.".to_owned(),
        );
        assert_eq!(garmin_notifications(pool, &alice()).await, std::slice::from_ref(&expiring), "{kind}");

        // Once it has expired: another, once, and no "keeps failing" for an expired key.
        let later = now() + 11 * DAY_MS;
        for _ in 0..2 {
            assert_eq!(sync::run_at(&state, &alice(), later).await, Err(JobError::new("key_expired")), "{kind}");
        }
        let expired = (
            "Your Garmin key has expired".to_owned(),
            "Garmin sync has stopped. Add a new key in Connect data to start it again.".to_owned(),
        );
        assert_eq!(garmin_notifications(pool, &alice()).await, [expiring, expired], "{kind}");

        // A key Garmin refuses: nothing while the failures are under a day old, then one notification per streak.
        save_key(pool, &bob(), "invented-garmin-key-b-2222").await;
        fake(&garmin).refuse_key = Some(401);
        jobs::schedule(pool, &bob(), KIND, now()).await.unwrap();
        jobs::finished(pool, &bob(), KIND, RunStatus::Failed, Some("key_rejected"), now() - DAY_MS + 60_000, now())
            .await
            .unwrap();
        assert!(sync::run_at(&state, &bob(), now()).await.is_err(), "{kind}");
        assert!(garmin_notifications(pool, &bob()).await.is_empty(), "{kind}: failing for under a day");
        for _ in 0..2 {
            assert!(sync::run_at(&state, &bob(), now() + 60_000).await.is_err(), "{kind}");
        }
        let failing = (
            "Garmin sync keeps failing".to_owned(),
            "It hasn't worked for a day. Check your key in Connect data.".to_owned(),
        );
        assert_eq!(garmin_notifications(pool, &bob()).await, [failing], "{kind}");

        // Turned off: nothing more.
        let off = pulse_api::notifications::Settings { garmin: false, ..Default::default() };
        pulse_api::notifications::set_settings(pool, &bob(), &off, now()).await.unwrap();
        jobs::finished(pool, &bob(), KIND, RunStatus::Ok, None, now(), now()).await.unwrap();
        jobs::finished(pool, &bob(), KIND, RunStatus::Failed, Some("key_rejected"), now(), now()).await.unwrap();
        assert!(sync::run_at(&state, &bob(), now() + 2 * DAY_MS).await.is_err(), "{kind}");
        assert_eq!(garmin_notifications(pool, &bob()).await.len(), 1, "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn the_scheduler_runs_the_sync_for_each_user() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let files = tempfile::tempdir().unwrap();
        let (_garmin, url) = fake_garmin::start().await;
        let state = fake_garmin::state(pool, files.path(), &url);
        // A key that is no JWT: its expiry is unknown, and it syncs.
        save_key(pool, &alice(), "invented-garmin-key-a-1111").await;

        // Only the sync is under test: the other jobs, first scheduled in 1970 too, would be due as well and race it
        // for the user's lock.
        let scheduler = Scheduler::new(state, vec![std::sync::Arc::new(GarminSync)]);
        assert!(scheduler.run_due(0).await.unwrap().is_empty(), "{kind}: scheduled, not due yet");
        let now = pulse_api::db::now_ms();
        jobs::request_run(pool, &alice(), KIND, now).await.unwrap();
        jobs::request_run(pool, &bob(), KIND, now).await.unwrap();
        let mut reports = scheduler.run_due(now).await.unwrap();
        reports.sort_by(|a, b| a.user.user_id().cmp(b.user.user_id()));
        let outcomes: Vec<_> = reports.iter().map(|r| (r.user.user_id().to_owned(), r.kind, r.status)).collect();
        assert_eq!(
            outcomes,
            [("user-a".to_owned(), KIND, Some(RunStatus::Ok)), ("user-b".to_owned(), KIND, Some(RunStatus::Skipped)),],
            "{kind}"
        );
        assert!(store::state(pool, &alice()).await.unwrap().synced_through.is_some(), "{kind}");
        assert_eq!(GarminSync.every(), std::time::Duration::from_secs(3600));
        let registered: Vec<&str> = pulse_api::jobs::registered().iter().map(|j| j.kind()).collect();
        let expected = [
            KIND,
            pulse_api::plans::job::KIND,
            pulse_api::plans::adapt::KIND,
            pulse_api::muscle_calibration::KIND,
            pulse_api::send_workouts::job::KIND,
        ];
        assert_eq!(registered, expected, "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn the_endpoints_save_check_and_show_the_key() {
    for test_db in common::databases().await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let files = tempfile::tempdir().unwrap();
        let (garmin, url) = fake_garmin::start().await;
        let app = fake_garmin::app(pool, files.path(), &url);
        let TwoUsers { a, b } = common::two_users(&app).await;
        let token = Some(a.access_token.as_str());

        let (status, body) = call(&app, "GET", "/api/v1/garmin", token, None).await;
        assert_eq!((status, body), (StatusCode::OK, json!({ "connected": false })), "{kind}");
        let (status, err) = call(&app, "POST", "/api/v1/garmin/sync", token, None).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::CONFLICT, Some("garmin_not_connected")), "{kind}");
        let (status, err) = call(&app, "DELETE", "/api/v1/garmin/key", token, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{kind}: {err}");

        // Refused before Garmin is asked: too short, or expired by its own date.
        let (status, err) = call(&app, "PUT", "/api/v1/garmin/key", token, Some(json!({ "key": "short" }))).await;
        assert_eq!((status, err["fields"][0]["field"].as_str()), (StatusCode::BAD_REQUEST, Some("key")), "{kind}");
        let expired = jwt(chrono::Utc::now().timestamp() - 60, "invented-old");
        let (status, err) = call(&app, "PUT", "/api/v1/garmin/key", token, Some(json!({ "key": expired }))).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("garmin_key_expired")));
        assert!(fake(&garmin).seen.is_empty(), "{kind}");

        // Garmin refuses the key: nothing saved.
        fake(&garmin).refuse_key = Some(401);
        let wrong = json!({ "key": "invented-wrong-key-0000" });
        let (status, err) = call(&app, "PUT", "/api/v1/garmin/key", token, Some(wrong)).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("garmin_key_rejected")));
        assert!(!err.to_string().contains("invented-wrong-key"), "{kind}: the key is never echoed");
        fake(&garmin).refuse_key = Some(503);
        let (status, err) =
            call(&app, "PUT", "/api/v1/garmin/key", token, Some(json!({ "key": "invented-key-1234" }))).await;
        assert_eq!((status, err["code"].as_str()), (StatusCode::BAD_GATEWAY, Some("garmin_unavailable")), "{kind}");
        fake(&garmin).refuse_key = None;
        let (_, body) = call(&app, "GET", "/api/v1/garmin", token, None).await;
        assert_eq!(body["connected"], json!(false), "{kind}");

        // A key expiring in 12 days: saved, shown by its last 4 with the warning, and a sync is due now.
        let expiring = jwt(chrono::Utc::now().timestamp() + 12 * 86_400 + 600, "invented-a");
        let (status, body) = call(&app, "PUT", "/api/v1/garmin/key", token, Some(json!({ "key": expiring }))).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {body}");
        assert_eq!(body["connected"], json!(true), "{kind}");
        assert_eq!(body["key"]["last4"], json!(&expiring[expiring.len() - 4..]), "{kind}");
        assert_eq!((&body["key"]["expiry"], &body["key"]["days_left"]), (&json!("expiring"), &json!(12)), "{kind}");
        assert!(!body.to_string().contains(&expiring[..20]), "{kind}: the key is never returned");
        let (_, list) = call(&app, "GET", "/api/v1/jobs", token, None).await;
        let job = list["jobs"].as_array().unwrap().iter().find(|j| j["kind"] == json!(KIND)).cloned();
        assert!(job.is_some(), "{kind}: the sync is scheduled: {list}");
        let due = jobs::due(pool, KIND, pulse_api::db::now_ms(), 10).await.unwrap();
        assert!(due.iter().any(|d| d.user.user_id() == a.user_id), "{kind}");

        // B sees nothing of A's, and can't ask for a sync without a key.
        let b_token = Some(b.access_token.as_str());
        let (_, body) = call(&app, "GET", "/api/v1/garmin", b_token, None).await;
        assert_eq!(body, json!({ "connected": false }), "{kind}");
        let (status, _) = call(&app, "POST", "/api/v1/garmin/sync", b_token, None).await;
        assert_eq!(status, StatusCode::CONFLICT, "{kind}");

        let (status, body) = call(&app, "POST", "/api/v1/garmin/sync", token, None).await;
        assert_eq!((status, body), (StatusCode::ACCEPTED, serde_json::Value::Null), "{kind}");

        // Disconnecting deletes the key; the synced data stays.
        let row = store::GarminActivity {
            garmin_id: 1,
            type_key: "running".into(),
            sport: "run".into(),
            name: None,
            start_at: 0,
            utc_offset_min: None,
            local_date: "1970-01-01".into(),
            duration_s: 60.0,
            distance_m: None,
            avg_hr: None,
            max_hr: None,
            avg_power: None,
            max_power: None,
            calories: None,
            fit_file: "none".into(),
        };
        store::save_activity(pool, &a.scope(), &row, 0).await.unwrap();
        let (status, _) = call(&app, "DELETE", "/api/v1/garmin/key", token, None).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{kind}");
        let (_, body) = call(&app, "GET", "/api/v1/garmin", token, None).await;
        assert_eq!(body["connected"], json!(false), "{kind}");
        assert_eq!(store::activities(pool, &a.scope(), "1970-01-01", "1970-01-01").await.unwrap().len(), 1, "{kind}");
        test_db.close().await;
    }
}

/// Invented heart rate zones, as Garmin sends them: the default ones and the running ones.
fn watch_zones(default_lthr: i64, run_floors: [i64; 4]) -> serde_json::Value {
    json!([
        {
            "sport": "DEFAULT", "lactateThresholdHeartRateUsed": default_lthr, "maxHeartRateUsed": 188,
            "restingHeartRateUsed": 52, "zone1Floor": 100, "zone2Floor": 118, "zone3Floor": 140, "zone4Floor": 152,
            "zone5Floor": 165,
        },
        {
            "sport": "RUNNING", "lactateThresholdHeartRateUsed": 168, "maxHeartRateUsed": 190,
            "zone2Floor": run_floors[0], "zone3Floor": run_floors[1], "zone4Floor": run_floors[2],
            "zone5Floor": run_floors[3],
        },
    ])
}

#[tokio::test]
async fn the_watch_zones_fill_kinds_never_set_up_and_suggest_new_thresholds_for_the_rest() {
    use pulse_api::zones::repo::{self as zones, Suggested};
    use pulse_api::zones::{Method, Setup, Threshold, ThresholdName, ThresholdSource, Thresholds, ZoneKind};

    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let files = tempfile::tempdir().unwrap();
        let (garmin, url) = fake_garmin::start().await;
        fake(&garmin).heart_rate_zones = Some(watch_zones(160, [120, 142, 155, 168]));
        let state = fake_garmin::state(pool, files.path(), &url);
        save_key(pool, &alice(), &key_expiring_in(100, "a")).await;

        // The first sync: every heart rate kind is new, so each gets Garmin's zones from the first date synced.
        sync::run_at(&state, &alice(), now()).await.unwrap();
        let versions = zones::list(pool, &alice()).await.unwrap();
        let summary: Vec<(ZoneKind, &str, Method, Option<Vec<i64>>)> = versions
            .iter()
            .map(|v| (v.kind, v.effective_from.as_str(), v.setup.method, v.setup.bounds.clone()))
            .collect();
        assert_eq!(
            summary,
            [
                (ZoneKind::HeartRateCycling, "2027-01-13", Method::Garmin, Some(vec![118, 140, 152, 165])),
                (ZoneKind::HeartRateOther, "2027-01-13", Method::Garmin, Some(vec![118, 140, 152, 165])),
                (ZoneKind::HeartRateRunning, "2027-01-13", Method::Garmin, Some(vec![120, 142, 155, 168])),
            ],
            "{kind}"
        );
        let garmin_on =
            |value| Threshold { value, source: ThresholdSource::Garmin, measured_on: Some("2027-03-10".to_owned()) };
        let run = &versions[2].setup.thresholds;
        assert_eq!(
            (&run.lthr_bpm, &run.max_hr_bpm, &run.resting_hr_bpm),
            (&Some(garmin_on(168)), &Some(garmin_on(190)), &None),
            "{kind}: the running zones' own values, which have no resting heart rate"
        );
        assert_eq!(versions[1].setup.thresholds.resting_hr_bpm, Some(garmin_on(52)), "{kind}");
        assert!(zones::pending(pool, &alice()).await.unwrap().is_empty(), "{kind}: nothing to suggest");
        assert!(zones::list(pool, &bob()).await.unwrap().is_empty(), "{kind}: nothing of it is Bob's");

        // Alice sets cycling up herself; then the watch's default LTHR and running floors change.
        let mut own = Thresholds::default();
        own.set(
            ThresholdName::LthrBpm,
            Some(Threshold { value: 150, source: ThresholdSource::Manual, measured_on: None }),
        );
        let own = Setup { method: Method::Lthr, thresholds: own, bounds: None };
        zones::put(pool, &alice(), ZoneKind::HeartRateCycling, "2027-03-10", &own, now()).await.unwrap();
        fake(&garmin).heart_rate_zones = Some(watch_zones(162, [121, 143, 156, 169]));
        let tomorrow = now() + DAY_MS;
        sync::run_at(&state, &alice(), tomorrow).await.unwrap();

        let latest = zones::in_effect(pool, &alice(), None).await.unwrap();
        let running = &latest[&ZoneKind::HeartRateRunning];
        assert_eq!(running.effective_from, "2027-03-11", "{kind}: Garmin's zones follow the watch from the day");
        assert_eq!(running.setup.bounds, Some(vec![121, 143, 156, 169]), "{kind}");
        assert_eq!(running.setup.thresholds.lthr_bpm, Some(garmin_on(168)), "{kind}: its thresholds kept");
        let before = zones::in_effect(pool, &alice(), Some("2027-03-10")).await.unwrap();
        assert_eq!(before[&ZoneKind::HeartRateRunning].setup.bounds, Some(vec![120, 142, 155, 168]), "{kind}");
        assert_eq!(latest[&ZoneKind::HeartRateCycling].setup, own, "{kind}: her own set-up wins");
        assert_eq!(latest[&ZoneKind::HeartRateOther].effective_from, "2027-01-13", "{kind}: thresholds wait for her");

        let pending = zones::pending(pool, &alice()).await.unwrap();
        let mut suggested: Vec<(ZoneKind, ThresholdName, i64, &str)> =
            pending.iter().map(|s| (s.kind, s.threshold, s.value, s.detected_on.as_str())).collect();
        suggested.sort();
        assert_eq!(
            suggested,
            [
                (ZoneKind::HeartRateCycling, ThresholdName::LthrBpm, 162, "2027-03-11"),
                (ZoneKind::HeartRateCycling, ThresholdName::MaxHrBpm, 188, "2027-03-11"),
                (ZoneKind::HeartRateOther, ThresholdName::LthrBpm, 162, "2027-03-11"),
            ],
            "{kind}"
        );
        assert!(pending.iter().all(|s| s.source == ThresholdSource::Garmin), "{kind}");

        // The next runs see the same values: each is suggested once, and a dismissed one stays dismissed.
        let other = pending.iter().find(|s| s.kind == ZoneKind::HeartRateOther).unwrap();
        assert!(zones::dismiss(pool, &alice(), &other.id, tomorrow).await.unwrap(), "{kind}");
        sync::run_at(&state, &alice(), tomorrow + 3_600_000).await.unwrap();
        let again: Vec<String> = zones::pending(pool, &alice()).await.unwrap().into_iter().map(|s| s.id).collect();
        let kept: Vec<String> =
            pending.iter().filter(|s| s.kind == ZoneKind::HeartRateCycling).map(|s| s.id.clone()).collect();
        assert_eq!(again, kept, "{kind}");
        let same = zones::NewSuggestion {
            kind: ZoneKind::HeartRateOther,
            threshold: ThresholdName::LthrBpm,
            value: 162,
            source: ThresholdSource::Garmin,
            detected_on: "2027-03-12".to_owned(),
            basis: Default::default(),
        };
        assert_eq!(zones::suggest(pool, &alice(), &same, tomorrow).await.unwrap(), Suggested::AlreadySuggested);
        test_db.close().await;
    }
}

#[tokio::test]
async fn without_zones_from_the_watch_nothing_is_set_up() {
    for test_db in common::databases_with_users(&["user-a"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let files = tempfile::tempdir().unwrap();
        let (garmin, url) = fake_garmin::start().await;
        fake(&garmin).heart_rate_zones = Some(json!([{ "sport": "SWIMMING", "maxHeartRateUsed": 180 }]));
        let state = fake_garmin::state(pool, files.path(), &url);
        save_key(pool, &alice(), &key_expiring_in(100, "a")).await;
        assert_eq!(sync::run_at(&state, &alice(), now()).await, Ok(Outcome::Done), "{kind}");
        assert!(pulse_api::zones::repo::list(pool, &alice()).await.unwrap().is_empty(), "{kind}: swimming has no kind");
        test_db.close().await;
    }
}
