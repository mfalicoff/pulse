//! `src/activities.rs`: [`distinct`] against the golden cases tri-planner's `matching.py` gave
//! (`contracts/fixtures/matching`), [`merge`] on invented recordings, and [`between`] through the repositories on
//! SQLite, and on Postgres when `PULSE_TEST_POSTGRES_URL` is set, with two invented users.

mod common;

use chrono::{DateTime, NaiveDate};
use common::fixtures::{self, Case};
use pulse_api::activities::{self, Activity, Recording, Sourced, distinct, merge};
use pulse_api::garmin::store::{self as garmin_store, GarminActivity};
use pulse_api::health_samples::{self, NewSample, Source, Values, Workout};
use pulse_api::macrofactor::{self, Zone};
use pulse_api::scope::UserScope;
use serde_json::{Value, json};

const MODULE: &str = "matching";

fn ms(rfc3339: &str) -> i64 {
    DateTime::parse_from_rfc3339(rfc3339).expect("an instant").timestamp_millis()
}

fn date(text: &str) -> NaiveDate {
    text.parse().expect("a date")
}

/// A recording with only what the fixtures give: no name, no offset, no streams.
fn from_fixture(a: &Value) -> Recording {
    Recording {
        source: a["source"].as_str().expect("source").to_owned(),
        source_id: a["source_id"].as_str().expect("source_id").to_owned(),
        sport: a["sport"].as_str().expect("sport").to_owned(),
        type_key: a["type_key"].as_str().expect("type_key").to_owned(),
        name: None,
        start_at: ms(a["start"].as_str().expect("start")),
        utc_offset_min: Some(0),
        duration_s: a["duration_s"].as_f64().expect("duration_s"),
        distance_m: None,
        avg_hr: a["avg_hr"].as_f64(),
        max_hr: None,
        avg_power: a["avg_power"].as_f64(),
        max_power: None,
        calories: None,
        streams: false,
    }
}

fn run(function: &str, input: &Value) -> Value {
    match function {
        "distinct" => {
            let recordings: Vec<Recording> =
                input["activities"].as_array().expect("activities").iter().map(from_fixture).collect();
            let kept: Vec<Value> =
                distinct(&recordings).iter().map(|r| json!({ "source": r.source, "source_id": r.source_id })).collect();
            json!(kept)
        }
        other => panic!("no runner for the `{other}` fixtures: add one to `run` in tests/activities.rs"),
    }
}

#[test]
fn every_matching_fixture_matches() {
    let functions = fixtures::functions(MODULE);
    assert!(!functions.is_empty(), "the matching fixtures are missing");
    let mut failures = Vec::new();
    let mut count = 0;
    for function in &functions {
        let cases = fixtures::cases(MODULE, function);
        assert!(!cases.is_empty(), "{function} has no cases");
        for Case { name, input, output } in cases {
            count += 1;
            if let Some(difference) = fixtures::difference(&run(function, &input), &output, 0.0) {
                failures.push(format!("{name}: {difference}"));
            }
        }
    }
    assert!(failures.is_empty(), "{} of {count} matching fixtures differ:\n{}", failures.len(), failures.join("\n"));
}

// Merging

/// An invented recording at `start` (UTC) for `minutes`, in a zone 7 hours behind UTC.
fn rec(source: &str, id: &str, sport: &str, type_key: &str, start: &str, minutes: f64) -> Recording {
    Recording {
        source: source.to_owned(),
        source_id: id.to_owned(),
        sport: sport.to_owned(),
        type_key: type_key.to_owned(),
        name: None,
        start_at: ms(start),
        utc_offset_min: Some(-420),
        duration_s: minutes * 60.0,
        distance_m: None,
        avg_hr: None,
        max_hr: None,
        avg_power: None,
        max_power: None,
        calories: None,
        streams: false,
    }
}

fn from(source: &str) -> String {
    source.to_owned()
}

fn sourced<T>(value: T, source: &str) -> Option<Sourced<T>> {
    Some(Sourced { value, source: from(source) })
}

fn ids(activity: &Activity) -> Vec<String> {
    activity.recordings.iter().map(|r| format!("{}:{}", r.source, r.source_id)).collect()
}

fn zone() -> Zone {
    Zone::get("America/Vancouver").expect("the zone")
}

#[test]
fn a_watch_run_and_the_phone_copy_are_one_activity() {
    let watch = Recording {
        name: Some("Morning run".to_owned()),
        distance_m: Some(10_000.0),
        avg_hr: Some(148.0),
        max_hr: Some(171.0),
        calories: Some(640.0),
        streams: true,
        ..rec("garmin", "101", "run", "running", "2031-05-05T13:00:00Z", 50.0)
    };
    let phone = Recording {
        name: Some("Run".to_owned()),
        ..rec("health_connect", "hc-1", "run", "running", "2031-05-05T13:01:00Z", 49.0)
    };
    let merged = merge(&[phone, watch], &zone());
    assert_eq!(merged.len(), 1);
    let a = &merged[0];
    assert_eq!(a.id, "garmin:101");
    assert_eq!(ids(a), ["garmin:101", "health_connect:hc-1"]);
    assert_eq!(a.name, sourced("Morning run".to_owned(), "garmin"));
    assert_eq!(a.start_at, Sourced { value: ms("2031-05-05T13:00:00Z"), source: from("garmin") });
    assert_eq!(a.avg_hr, sourced(148.0, "garmin"));
    assert_eq!(a.streams, Some((from("garmin"), from("101"))));
    assert_eq!(a.local_date, date("2031-05-05"));
}

#[test]
fn each_field_comes_from_the_richest_recording_that_has_it() {
    // The watch's FIT file has streams and heart rate; the virtual-ride app has power; the phone has a title.
    let watch = Recording {
        avg_hr: Some(131.0),
        max_hr: Some(162.0),
        distance_m: Some(40_000.0),
        streams: true,
        ..rec("garmin", "7", "bike", "road_biking", "2031-05-05T14:00:00Z", 88.0)
    };
    let app = Recording {
        avg_power: Some(195.0),
        max_power: Some(610.0),
        calories: Some(1_020.0),
        ..rec("zwift", "z-1", "bike", "virtual_ride", "2031-05-05T14:02:00Z", 90.0)
    };
    let phone = Recording {
        name: Some("Tempo ride".to_owned()),
        utc_offset_min: Some(-420),
        ..rec("healthkit", "hk-1", "bike", "cycling", "2031-05-05T14:01:00Z", 87.0)
    };
    let merged = merge(&[phone, app, watch], &zone());
    assert_eq!(merged.len(), 1);
    let a = &merged[0];
    // Streams first, then power, then heart rate, then length.
    assert_eq!(ids(a), ["garmin:7", "zwift:z-1", "healthkit:hk-1"]);
    assert_eq!(a.id, "garmin:7");
    assert_eq!(a.duration_s, Sourced { value: 88.0 * 60.0, source: from("garmin") });
    assert_eq!(a.type_key, Sourced { value: from("road_biking"), source: from("garmin") });
    assert_eq!(a.avg_hr, sourced(131.0, "garmin"));
    assert_eq!(a.distance_m, sourced(40_000.0, "garmin"));
    assert_eq!(a.avg_power, sourced(195.0, "zwift"));
    assert_eq!(a.max_power, sourced(610.0, "zwift"));
    assert_eq!(a.calories, sourced(1_020.0, "zwift"));
    assert_eq!(a.name, sourced(from("Tempo ride"), "healthkit"));
    assert_eq!(a.utc_offset_min, sourced(-420, "garmin"));
}

#[test]
fn macrofactor_and_the_watch_record_one_strength_session() {
    // MacroFactor Workouts writes the session to the phone; the watch recorded it too.
    let phone = Recording {
        name: Some("Day A".to_owned()),
        ..rec("health_connect", "hc-9", "strength", "strength_training", "2031-05-06T00:00:00Z", 65.0)
    };
    let watch = Recording {
        name: Some("Strength".to_owned()),
        avg_hr: Some(108.0),
        ..rec("garmin", "55", "strength", "strength_training", "2031-05-06T00:03:00Z", 60.0)
    };
    let merged = merge(&[phone, watch], &zone());
    assert_eq!(merged.len(), 1);
    assert_eq!(ids(&merged[0]), ["garmin:55", "health_connect:hc-9"]);
    // The evening session counts on its local day, 7 hours behind UTC.
    assert_eq!(merged[0].local_date, date("2031-05-05"));
}

#[test]
fn an_imported_workout_joins_the_days_strength_session() {
    // The import has no time of day (local noon); the phone's session is in the evening, the same local day.
    let imported = Recording {
        name: Some("Day A".to_owned()),
        ..rec("macrofactor", "2031-05-05#1", "strength", "strength_training", "2031-05-05T19:00:00Z", 70.0)
    };
    let phone = rec("health_connect", "hc-9", "strength", "strength_training", "2031-05-06T00:00:00Z", 65.0);
    let run = rec("health_connect", "hc-10", "run", "running", "2031-05-05T14:00:00Z", 30.0);
    let merged = merge(&[imported, run, phone], &zone());
    assert_eq!(merged.len(), 2);
    let strength = &merged[1];
    assert_eq!(ids(strength), ["health_connect:hc-9", "macrofactor:2031-05-05#1"]);
    // The session's real start and length stay; the import only fills what it lacks.
    assert_eq!(strength.start_at.source, "health_connect");
    assert_eq!(strength.duration_s, Sourced { value: 65.0 * 60.0, source: from("health_connect") });
    assert_eq!(strength.name, sourced(from("Day A"), "macrofactor"));
    assert!(strength.recorded_by("macrofactor"));
}

#[test]
fn imported_workouts_stay_without_a_strength_session_that_day() {
    let first = rec("macrofactor", "2031-05-05#1", "strength", "strength_training", "2031-05-05T19:00:00Z", 60.0);
    let second = rec("macrofactor", "2031-05-05#2", "strength", "strength_training", "2031-05-05T19:00:00Z", 40.0);
    let watch = Recording {
        avg_hr: Some(110.0),
        ..rec("garmin", "55", "strength", "strength_training", "2031-05-06T00:30:00Z", 60.0)
    };
    // The next local day's strength session takes nothing from this day.
    let next_day = rec("garmin", "56", "strength", "strength_training", "2031-05-06T16:00:00Z", 45.0);
    // Both imports sit at local noon, but they are two workouts.
    let merged = merge(&[first.clone(), second.clone(), next_day.clone()], &zone());
    assert_eq!(merged.len(), 3, "no session on 2031-05-05: both workouts stay");

    // One session that day takes one workout: the other is a second session.
    let merged = merge(&[first, second, watch, next_day], &zone());
    let all: Vec<Vec<String>> = merged.iter().map(ids).collect();
    assert_eq!(
        all,
        [
            vec!["macrofactor:2031-05-05#2".to_owned()],
            vec!["garmin:55".to_owned(), "macrofactor:2031-05-05#1".to_owned()],
            vec!["garmin:56".to_owned()],
        ]
    );
}

#[test]
fn a_triathlon_counts_as_its_legs() {
    let parent =
        Recording { avg_hr: Some(150.0), ..rec("garmin", "1", "other", "triathlon", "2031-05-05T14:00:00Z", 150.0) };
    let swim = rec("garmin", "2", "swim", "open_water_swimming", "2031-05-05T14:00:00Z", 30.0);
    let ride = rec("garmin", "3", "bike", "cycling", "2031-05-05T14:33:00Z", 75.0);
    let run = rec("garmin", "4", "run", "running", "2031-05-05T15:50:00Z", 40.0);
    let phone_ride = rec("healthkit", "hk-1", "bike", "cycling", "2031-05-05T14:34:00Z", 74.0);
    let merged = merge(&[parent, swim, ride, run, phone_ride], &zone());
    let all: Vec<Vec<String>> = merged.iter().map(ids).collect();
    assert_eq!(
        all,
        [
            vec!["garmin:2".to_owned()],
            vec!["garmin:3".to_owned(), "healthkit:hk-1".to_owned()],
            vec!["garmin:4".to_owned()],
        ]
    );
}

#[test]
fn the_local_day_falls_back_to_the_users_zone() {
    let watch =
        Recording { utc_offset_min: None, ..rec("garmin", "9", "run", "running", "2031-05-06T03:00:00Z", 30.0) };
    assert_eq!(merge(std::slice::from_ref(&watch), &zone())[0].local_date, date("2031-05-05"));
    assert_eq!(merge(&[watch], &Zone::utc())[0].local_date, date("2031-05-06"));
}

#[test]
fn phone_workout_types_map_to_sports() {
    for (activity_type, sport) in [
        ("strength_training", "strength"),
        ("traditional_strength_training", "strength"),
        ("weightlifting", "strength"),
        ("running", "run"),
        ("running_treadmill", "run"),
        ("biking_stationary", "bike"),
        ("cycling", "bike"),
        ("swimming_pool", "swim"),
        ("yoga", "other"),
    ] {
        assert_eq!(activities::workout_sport(activity_type), sport, "{activity_type}");
    }
}

// Reading through the repositories

fn garmin(id: i64, sport: &str, type_key: &str, start: &str, minutes: f64, hr: Option<f64>) -> GarminActivity {
    GarminActivity {
        garmin_id: id,
        type_key: type_key.to_owned(),
        sport: sport.to_owned(),
        name: None,
        start_at: ms(start),
        utc_offset_min: Some(-420),
        local_date: (DateTime::from_timestamp_millis(ms(start) - 7 * 3_600_000).unwrap().date_naive())
            .format("%Y-%m-%d")
            .to_string(),
        duration_s: minutes * 60.0,
        distance_m: None,
        avg_hr: hr,
        max_hr: None,
        avg_power: None,
        max_power: None,
        calories: None,
        fit_file: "none".to_owned(),
    }
}

fn workout(id: &str, activity_type: &str, title: Option<&str>, start: &str, minutes: i64) -> NewSample {
    NewSample {
        record_id: id.to_owned(),
        start_at: ms(start),
        end_at: Some(ms(start) + minutes * 60_000),
        utc_offset_min: -420,
        origin: Some("com.example.workouts".to_owned()),
        values: Values::Workout(Workout { activity_type: activity_type.to_owned(), title: title.map(str::to_owned) }),
    }
}

#[tokio::test]
async fn between_merges_every_source_for_one_user_only() {
    for db in common::databases_with_users(&["user-a", "user-b"]).await {
        let pool = &db.pool;
        let (a, b) = (UserScope::system("user-a"), UserScope::system("user-b"));

        // User A: a run on the watch and the phone, a strength session on the phone and in a workout CSV, a run the
        // evening before the range, and a ride the day after it.
        garmin_store::save_activity(
            pool,
            &a,
            &garmin(101, "run", "running", "2031-05-05T13:00:00Z", 50.0, Some(148.0)),
            1,
        )
        .await
        .unwrap();
        garmin_store::save_activity(pool, &a, &garmin(102, "run", "running", "2031-05-04T06:30:00Z", 30.0, None), 1)
            .await
            .unwrap();
        garmin_store::save_activity(pool, &a, &garmin(103, "bike", "cycling", "2031-05-07T15:00:00Z", 60.0, None), 1)
            .await
            .unwrap();
        let samples = [
            workout("hc-1", "running", None, "2031-05-05T13:01:00Z", 49),
            workout("hc-2", "strength_training", Some("Lower"), "2031-05-06T00:00:00Z", 55),
        ];
        health_samples::apply(pool, &a, Source::HealthConnect, &samples, &[], 1).await.unwrap();
        let csv = b"Date;Exercise name;Sets;Repetitions;Weight (kg);Workout name;Minutes\n\
                    2031-05-05;Leg Press;2;10;140;Lower;50\n";
        let export = macrofactor::read_file(csv).expect("a workout CSV");
        macrofactor::save(pool, &a, &export, &zone(), 1, None).await.unwrap();

        // User B: one run on the phone the same day.
        health_samples::apply(
            pool,
            &b,
            Source::Healthkit,
            &[workout("hk-1", "running", None, "2031-05-05T13:00:00Z", 30)],
            &[],
            1,
        )
        .await
        .unwrap();

        let found = activities::between(pool, &a, date("2031-05-05"), date("2031-05-06"), &zone()).await.unwrap();
        let all: Vec<Vec<String>> = found.iter().map(ids).collect();
        assert_eq!(
            all,
            [
                vec!["garmin:101".to_owned(), "health_connect:hc-1".to_owned()],
                vec!["health_connect:hc-2".to_owned(), "workouts-csv:2031-05-05#1".to_owned()],
            ],
            "{}",
            db.kind
        );
        assert_eq!(found[0].avg_hr, sourced(148.0, "garmin"), "{}", db.kind);
        assert_eq!(found[1].name, sourced(from("Lower"), "health_connect"), "{}", db.kind);
        assert_eq!(found[1].local_date, date("2031-05-05"), "{}", db.kind);

        let theirs = activities::between(pool, &b, date("2031-05-01"), date("2031-05-31"), &zone()).await.unwrap();
        assert_eq!(theirs.iter().map(ids).collect::<Vec<_>>(), [vec!["healthkit:hk-1".to_owned()]], "{}", db.kind);

        let nothing = activities::between(pool, &b, date("2031-06-01"), date("2031-06-30"), &zone()).await.unwrap();
        assert!(nothing.is_empty(), "{}", db.kind);
        db.close().await;
    }
}
