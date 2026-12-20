//! The workouts the detail screens read (`src/workouts.rs`), through the repositories on SQLite and Postgres with two
//! users: the list, a workout found by any recording's id, its metrics with splits in the user's unit, the usual
//! recovery drop over earlier workouts of the sport and the watch's values. Invented users and recordings only.

mod common;

use chrono::NaiveDate;
use common::workouts::Run;
use pulse_api::exercises::Muscle;
use pulse_api::health_samples::{self, NewSample, Source, Values, Weight, Workout};
use pulse_api::macrofactor::Zone;
use pulse_api::muscle_readiness::Missing as MuscleMissing;
use pulse_api::scope::UserScope;
use pulse_api::strain;
use pulse_api::user_settings::{self, Calculations, SexForCalculations};
use pulse_api::workout_effect::{FuelMissing, Settings, TrimpMissing};
use pulse_api::workout_metrics::Sport;
use pulse_api::workouts::{self, USUAL_RECOVERY_MAX};
use pulse_api::zones::repo as zones_repo;
use pulse_api::zones::{DistanceUnit, Setup, Threshold, ThresholdName, ThresholdSource, ZoneKind};

/// 2031-05-05T13:00:00Z.
const DAY_S: i64 = 1_935_752_400;
/// A week later: every workout's day is over.
const NOW_MS: i64 = (DAY_S + 7 * 86_400) * 1000;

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
        let detail = workouts::detail(pool, &a, found, DistanceUnit::Miles, &zone, NOW_MS).await.unwrap();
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

/// A weigh-in the phone recorded at `start_s`.
fn weigh_in(id: &str, start_s: i64, kg: f64) -> NewSample {
    NewSample {
        record_id: id.to_owned(),
        start_at: start_s * 1000,
        end_at: None,
        utc_offset_min: 0,
        origin: Some("com.example.scale".to_owned()),
        values: Values::Weight(Weight { kg }),
    }
}

/// Running heart rate zones with these thresholds, from long before the runs.
async fn hr_zones(pool: &sqlx::AnyPool, user: &UserScope, set: &[(ThresholdName, i64)]) {
    let mut setup = Setup::new(ZoneKind::HeartRateRunning);
    for (name, value) in set {
        setup
            .thresholds
            .set(*name, Some(Threshold { value: *value, source: ThresholdSource::Manual, measured_on: None }));
    }
    zones_repo::put(pool, user, ZoneKind::HeartRateRunning, "2030-01-01", &setup, 1).await.unwrap();
}

#[tokio::test]
async fn a_workout_says_what_it_did_from_its_users_data() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let (a, b) = (UserScope::system("user-a"), UserScope::system("user-b"));
        let zone = Zone::utc();
        let s = Settings::default();
        Run { performance_condition: Some(2), ..Run::new(101, DAY_S) }.save(pool, &a).await;
        hr_zones(
            pool,
            &a,
            &[(ThresholdName::LthrBpm, 170), (ThresholdName::RestingHrBpm, 50), (ThresholdName::MaxHrBpm, 190)],
        )
        .await;
        health_samples::apply(pool, &a, Source::HealthConnect, &[weigh_in("w", DAY_S - 3600, 70.0)], &[], 1)
            .await
            .unwrap();
        // B weighs more, with other zones and a run the same day: none of it is A's.
        hr_zones(
            pool,
            &b,
            &[(ThresholdName::LthrBpm, 150), (ThresholdName::RestingHrBpm, 70), (ThresholdName::MaxHrBpm, 170)],
        )
        .await;
        health_samples::apply(pool, &b, Source::HealthConnect, &[weigh_in("w", DAY_S - 3600, 100.0)], &[], 1)
            .await
            .unwrap();
        Run { heart_rate: 150, ..Run::new(202, DAY_S + 3600) }.save(pool, &b).await;

        let found = workouts::find(pool, &a, "garmin:101", &zone).await.unwrap().unwrap();
        let d = workouts::detail(pool, &a, found, DistanceUnit::Km, &zone, NOW_MS).await.unwrap();

        // Performance condition: the first reading 6 minutes in, the last one less.
        let pc = d.recorded.unwrap().performance_condition.expect("a performance condition");
        assert_eq!((pc.first.value, pc.first.at_s, pc.last.value, pc.last.at_s), (2.0, 360, 1.0, 599), "{kind}");

        // Strain: the run alone on its day, so it added all of it.
        let e = d.effect;
        let st = e.strain.expect("the run's strain");
        assert!(st.tss > 0.0, "{kind}");
        assert!((st.strain - strain::from_tss(st.tss, &strain::Settings::default())).abs() < 1e-9, "{kind}");
        assert!((st.added - st.strain).abs() < 1e-9 && (st.day_strain - st.strain).abs() < 1e-9, "{kind}");

        // TRIMP: 10 minutes at a heart rate reserve share of 110/140, A's sex for calculations not set: the average
        // of the men's and women's weightings.
        let r: f64 = 110.0 / 140.0;
        let trimp = |a: f64, b: f64| 10.0 * r * a * (b * r).exp();
        let expected = trimp((0.64 + 0.86) / 2.0, (1.92 + 1.67) / 2.0);
        assert!((e.trimp.value.unwrap() - expected).abs() < 1e-6, "{kind}: {:?}", e.trimp);
        assert!(e.trimp.missing.is_empty(), "{kind}");
        // B's sex is B's own; A's weights A's TRIMP.
        let at = NOW_MS;
        user_settings::set_calculations(pool, &b, &Calculations { sex: SexForCalculations::Female }, at).await.unwrap();
        for (sex, a_coef, b_coef) in [(SexForCalculations::Male, 0.64, 1.92), (SexForCalculations::Female, 0.86, 1.67)]
        {
            user_settings::set_calculations(pool, &a, &Calculations { sex }, at).await.unwrap();
            let found = workouts::find(pool, &a, "garmin:101", &zone).await.unwrap().unwrap();
            let t = workouts::detail(pool, &a, found, DistanceUnit::Km, &zone, NOW_MS).await.unwrap().effect.trimp;
            assert!((t.value.unwrap() - trimp(a_coef, b_coef)).abs() < 1e-6, "{kind}: {sex:?} {t:?}");
        }

        // Muscles: a run loads the calves and quads most, then the hamstrings and glutes.
        let hit: Vec<Muscle> = e.muscle_load.hits.iter().map(|h| h.muscle).collect();
        assert_eq!(hit.len(), 4, "{kind}: {hit:?}");
        assert_eq!(&hit[..2], &[Muscle::Calves, Muscle::Quads], "{kind}");
        assert!(e.muscle_load.hits.iter().all(|h| h.drop() > 0.0 && h.before > h.after), "{kind}");
        assert!(e.muscle_load.missing.is_empty(), "{kind}");

        // Fuel from A's weight and zones, at the default temperature (no temperature in the recording).
        let f = e.fuel;
        let share = 0.50 + (0.72 - 0.50) * (r - 0.65) / 0.20;
        let carbs = 420.0 * share / 4.0;
        assert!((f.carbohydrate_g.unwrap() - carbs).abs() < 1e-6, "{kind}");
        assert!((f.fat_g.unwrap() - 420.0 * (1.0 - share) / 9.0).abs() < 1e-6, "{kind}");
        assert!((f.glycogen_after_pct.unwrap() - (560.0 - carbs) / 560.0 * 100.0).abs() < 1e-6, "{kind}");
        let evaporative = 0.5 + 0.5 * (s.default_temperature_c - 10.0) / 25.0;
        assert!((f.fluid_l.unwrap() - 420.0 * 4.184 * 0.8 * evaporative / 2.43 / 1000.0).abs() < 1e-9, "{kind}");
        assert_eq!(f.missing, vec![FuelMissing::Temperature], "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn a_workout_without_zones_or_weight_says_what_is_missing() {
    for test_db in common::databases_with_users(&["user-a"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let a = UserScope::system("user-a");
        let zone = Zone::utc();
        Run::new(101, DAY_S).save(pool, &a).await;
        let found = workouts::find(pool, &a, "garmin:101", &zone).await.unwrap().unwrap();
        let e = workouts::detail(pool, &a, found, DistanceUnit::Km, &zone, NOW_MS).await.unwrap().effect;
        assert_eq!(e.trimp.value, None, "{kind}");
        assert_eq!(e.trimp.missing, vec![TrimpMissing::RestingHrBpm, TrimpMissing::MaxHrBpm], "{kind}");
        assert_eq!(
            e.fuel.missing,
            vec![FuelMissing::Intensity, FuelMissing::Weight, FuelMissing::Temperature],
            "{kind}"
        );
        assert!(e.fuel.carbohydrate_g.is_none() && e.fuel.glycogen_after_pct.is_none(), "{kind}");
        assert!(e.fuel.fluid_l.is_some(), "{kind}: fluid needs only the energy");
        // Scored by effort without zones, the run still has a strain and loads the legs by its distance.
        assert!(e.strain.is_some_and(|st| st.strain > 0.0), "{kind}");
        assert!(!e.muscle_load.hits.is_empty(), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn a_phone_workout_has_no_trimp_and_a_run_without_distance_loads_no_muscle() {
    for test_db in common::databases_with_users(&["user-a"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let a = UserScope::system("user-a");
        let zone = Zone::utc();
        let phone = phone_workout("hc-run", "running", DAY_S, 1800);
        health_samples::apply(pool, &a, Source::HealthConnect, &[phone], &[], 1).await.unwrap();
        let found = workouts::find(pool, &a, "health_connect:hc-run", &zone).await.unwrap().unwrap();
        let e = workouts::detail(pool, &a, found, DistanceUnit::Km, &zone, NOW_MS).await.unwrap().effect;
        assert!(e.trimp.missing.contains(&TrimpMissing::HeartRate), "{kind}");
        assert!(e.muscle_load.hits.is_empty(), "{kind}");
        assert_eq!(e.muscle_load.missing, vec![MuscleMissing::RunDistance], "{kind}");
        assert_eq!(e.fuel.missing, vec![FuelMissing::Energy], "{kind}");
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
        let detail = workouts::detail(pool, &a, found, DistanceUnit::Km, &zone, NOW_MS).await.unwrap();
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
        let usual =
            workouts::detail(pool, &a, found, DistanceUnit::Km, &zone, NOW_MS).await.unwrap().usual_recovery.unwrap();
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
        let usual =
            workouts::detail(pool, &a, found, DistanceUnit::Km, &zone, NOW_MS).await.unwrap().usual_recovery.unwrap();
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
