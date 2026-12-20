//! The workouts the detail screens read (`src/workouts.rs`), through the repositories on SQLite and Postgres with two
//! users: the list, a workout found by any recording's id, its metrics with splits in the user's unit, the usual
//! recovery drop over earlier workouts of the sport and the watch's values. Invented users and recordings only.

mod common;

use chrono::NaiveDate;
use common::workouts::Run;
use pulse_api::health_samples::{self, NewSample, Source, Values, Workout};
use pulse_api::macrofactor::Zone;
use pulse_api::scope::UserScope;
use pulse_api::workout_metrics::Sport;
use pulse_api::workouts::{self, USUAL_RECOVERY_MAX};
use pulse_api::zones::DistanceUnit;

/// 2031-05-05T13:00:00Z.
const DAY_S: i64 = 1_935_752_400;

fn date(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

/// A workout the phone recorded, starting at `start_s` (Unix seconds) for `seconds`, without heart rate.
fn phone_workout(id: &str, activity_type: &str, start_s: i64, seconds: i64) -> NewSample {
    NewSample {
        record_id: id.to_owned(),
        start_at: start_s * 1000,
        end_at: Some((start_s + seconds) * 1000),
        utc_offset_min: 0,
        origin: Some("com.example.workouts".to_owned()),
        values: Values::Workout(Workout { activity_type: activity_type.to_owned(), title: None }),
    }
}

#[tokio::test]
async fn a_workout_is_found_by_any_recording_with_its_metrics() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let (a, b) = (UserScope::system("user-a"), UserScope::system("user-b"));
        let zone = Zone::utc();
        Run { after: Some((130, 110)), ..Run::new(101, DAY_S) }.save(pool, &a).await;
        // The phone recorded the same run.
        let phone = phone_workout("hc-run", "running", DAY_S + 30, 540);
        health_samples::apply(pool, &a, Source::HealthConnect, &[phone], &[], 1).await.unwrap();

        let list = workouts::list(pool, &a, date("2031-05-05"), date("2031-05-05"), &zone).await.unwrap();
        assert_eq!(list.len(), 1, "{kind}: one session, two recordings");
        assert_eq!(list[0].id, "garmin:101", "{kind}");

        for id in ["garmin:101", "health_connect:hc-run"] {
            let found = workouts::find(pool, &a, id, &zone).await.unwrap().unwrap();
            assert_eq!(found.id, "garmin:101", "{kind}: {id}");
        }
        let found = workouts::find(pool, &a, "health_connect:hc-run", &zone).await.unwrap().unwrap();
        let detail = workouts::detail(pool, &a, found, DistanceUnit::Miles, &zone).await.unwrap();
        let m = detail.metrics.expect("metrics from the FIT file");
        assert_eq!(m.sport, Sport::Run, "{kind}");
        assert_eq!(m.duration_s, 600, "{kind}");
        assert!((m.split_m - 1609.344).abs() < 1e-9, "{kind}: splits by the mile");
        let r = m.recovery_hr.expect("recovery heart rate");
        assert_eq!((r.end_bpm, r.drop_60_bpm, r.drop_120_bpm), (160.0, Some(30.0), Some(50.0)), "{kind}");
        // No earlier runs: no usual drop yet.
        let usual = detail.usual_recovery.unwrap();
        assert_eq!((usual.drop_60_bpm, usual.workouts), (None, 0), "{kind}");
        let recorded = detail.recorded.unwrap();
        assert_eq!(recorded.training_effect_aerobic, Some(3.1), "{kind}");
        assert_eq!(recorded.training_effect_anaerobic, Some(1.2), "{kind}");
        assert!(recorded.running_dynamics.vertical_oscillation_mm.is_some(), "{kind}");

        // B has none of it.
        assert!(workouts::find(pool, &b, "garmin:101", &zone).await.unwrap().is_none(), "{kind}");
        assert!(workouts::find(pool, &b, "health_connect:hc-run", &zone).await.unwrap().is_none(), "{kind}");
        assert!(workouts::list(pool, &b, date("2031-05-05"), date("2031-05-05"), &zone).await.unwrap().is_empty());
        assert!(workouts::find(pool, &a, "no-colon", &zone).await.unwrap().is_none(), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn a_workout_without_streams_has_no_metrics() {
    for test_db in common::databases_with_users(&["user-a"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let a = UserScope::system("user-a");
        let zone = Zone::utc();
        let phone = phone_workout("hc-walk", "walking", DAY_S, 1800);
        health_samples::apply(pool, &a, Source::HealthConnect, &[phone], &[], 1).await.unwrap();
        let found = workouts::find(pool, &a, "health_connect:hc-walk", &zone).await.unwrap().unwrap();
        let detail = workouts::detail(pool, &a, found, DistanceUnit::Km, &zone).await.unwrap();
        assert!(detail.metrics.is_none() && detail.usual_recovery.is_none() && detail.recorded.is_none(), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn the_usual_recovery_is_the_median_of_the_users_earlier_runs() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let (a, b) = (UserScope::system("user-a"), UserScope::system("user-b"));
        let zone = Zone::utc();
        const DAY: i64 = 86_400;
        // A's earlier runs dropped 20, 30 and 40 bpm in the first minute; one older than 90 days doesn't count, nor
        // one without heart rate after it, nor a later one.
        for (id, days_before, after) in [
            (1, 1, Some((140, 120))),
            (2, 2, Some((130, 110))),
            (3, 3, Some((120, 100))),
            (4, 4, None),
            (5, 120, Some((60, 50))),
            (6, -1, Some((60, 50))),
        ] {
            Run { after, ..Run::new(id, DAY_S - days_before * DAY) }.save(pool, &a).await;
        }
        // B's runs drop far more; they are B's alone.
        for id in 11..=13 {
            Run { after: Some((60, 50)), ..Run::new(id, DAY_S - DAY) }.save(pool, &b).await;
        }
        Run { after: Some((125, 105)), ..Run::new(100, DAY_S) }.save(pool, &a).await;

        let found = workouts::find(pool, &a, "garmin:100", &zone).await.unwrap().unwrap();
        let usual = workouts::detail(pool, &a, found, DistanceUnit::Km, &zone).await.unwrap().usual_recovery.unwrap();
        assert_eq!(usual.workouts, 3, "{kind}");
        assert_eq!(usual.drop_60_bpm, Some(30.0), "{kind}");
        assert_eq!(usual.drop_120_bpm, Some(50.0), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn the_usual_recovery_reads_only_the_latest_earlier_runs() {
    for test_db in common::databases_with_users(&["user-a"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let a = UserScope::system("user-a");
        let zone = Zone::utc();
        // The latest runs dropped 30 bpm in the first minute; the two oldest, past the cap, dropped 100.
        let n = USUAL_RECOVERY_MAX as i64 + 2;
        for days_before in 1..=n {
            let at_60 = if days_before > USUAL_RECOVERY_MAX as i64 { 60 } else { 130 };
            Run { after: Some((at_60, 50)), ..Run::new(days_before, DAY_S - days_before * 86_400) }
                .save(pool, &a)
                .await;
        }
        Run { after: Some((130, 110)), ..Run::new(100, DAY_S) }.save(pool, &a).await;
        let found = workouts::find(pool, &a, "garmin:100", &zone).await.unwrap().unwrap();
        let usual = workouts::detail(pool, &a, found, DistanceUnit::Km, &zone).await.unwrap().usual_recovery.unwrap();
        assert_eq!(usual.workouts, USUAL_RECOVERY_MAX, "{kind}");
        assert_eq!(usual.drop_60_bpm, Some(30.0), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn a_workouts_streams_and_route_are_read_only_by_its_user() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let (a, b) = (UserScope::system("user-a"), UserScope::system("user-b"));
        let zone = Zone::utc();
        Run { gps: true, ..Run::new(101, DAY_S) }.save(pool, &a).await;
        // B's run has the same Garmin id, without a route.
        Run { heart_rate: 140, ..Run::new(101, DAY_S) }.save(pool, &b).await;

        let found = workouts::find(pool, &a, "garmin:101", &zone).await.unwrap().unwrap();
        let out = workouts::streams(pool, &a, &found).await.unwrap();
        let s = out.streams.expect("streams");
        assert_eq!((s.sport, s.duration_s, s.interval_s), (Sport::Run, 600, 2), "{kind}");
        let hr = s.heart_rate_bpm.unwrap();
        assert_eq!(hr.values.len(), 300, "{kind}");
        assert!(hr.values.iter().all(|v| *v == 160.0), "{kind}: A's heart rate");
        let route = out.route.expect("a route");
        assert!(route.points.len() >= 2 && route.points.len() <= 500, "{kind}");
        assert!(route.points.iter().all(|p| p.altitude_m.is_some()), "{kind}");

        let found = workouts::find(pool, &b, "garmin:101", &zone).await.unwrap().unwrap();
        let out = workouts::streams(pool, &b, &found).await.unwrap();
        assert!(out.streams.unwrap().heart_rate_bpm.unwrap().values.iter().all(|v| *v == 140.0), "{kind}");
        assert!(out.route.is_none(), "{kind}: B's run has no positions");

        // A phone workout has no FIT file: neither.
        let phone = phone_workout("hc-walk", "walking", DAY_S + 86_400, 1800);
        health_samples::apply(pool, &a, Source::HealthConnect, &[phone], &[], 1).await.unwrap();
        let found = workouts::find(pool, &a, "health_connect:hc-walk", &zone).await.unwrap().unwrap();
        let out = workouts::streams(pool, &a, &found).await.unwrap();
        assert!(out.streams.is_none() && out.route.is_none(), "{kind}");
        test_db.close().await;
    }
}
