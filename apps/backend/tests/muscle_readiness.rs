//! `src/muscle_readiness.rs` from merged activities: a routine's template sets (estimated, with a range), a Workout
//! Log import's real sets (warm-ups left out, unknown exercises named), runs and rides, and the overall. Every user,
//! session and routine is invented.

use chrono::{DateTime, NaiveDate};
use pulse_api::activities::{Recording, merge};
use pulse_api::exercises::{Muscle, Resolver};
use pulse_api::macrofactor::{SetRow, Zone};
use pulse_api::muscle_readiness::{
    Cardio, DayContext, Missing, MuscleReadiness, MuscleState, Settings, WorkSet, readiness, work_sets,
};
use pulse_api::routines::{Routine, RoutineExercise};
use pulse_api::strength::sessions;

const H: i64 = 3_600_000;

fn ms(rfc3339: &str) -> i64 {
    DateTime::parse_from_rfc3339(rfc3339).expect("an instant").timestamp_millis()
}

fn date(text: &str) -> NaiveDate {
    text.parse().expect("a date")
}

fn zone() -> Zone {
    Zone::get("Europe/Paris").expect("the zone")
}

fn recording(source: &str, id: &str, sport: &str, name: Option<&str>, start: &str, minutes: f64) -> Recording {
    Recording {
        source: source.to_owned(),
        source_id: id.to_owned(),
        sport: sport.to_owned(),
        type_key: format!("{sport}_type"),
        name: name.map(str::to_owned),
        start_at: ms(start),
        utc_offset_min: Some(60),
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

fn upper() -> Routine {
    Routine {
        id: "r-upper".to_owned(),
        name: "Upper".to_owned(),
        usual_minutes: Some(60),
        rotation_position: None,
        exercises: vec![
            RoutineExercise {
                name: "Bench Press".to_owned(),
                exercise_id: None,
                sets: 4,
                reps_min: 6,
                reps_max: 8,
                rir: None,
            },
            RoutineExercise {
                name: "Invented Mystery Row".to_owned(),
                exercise_id: None,
                sets: 3,
                reps_min: 10,
                reps_max: 12,
                rir: None,
            },
        ],
        created_at: 0,
        updated_at: 0,
    }
}

fn set(position: i64, exercise: &str, warmup: bool, kg: f64, reps: f64, rir: Option<f64>) -> SetRow {
    SetRow {
        source: "macrofactor".to_owned(),
        workout_id: "2026-03-04#1".to_owned(),
        position,
        exercise: exercise.to_owned(),
        set_type: Some(if warmup { "Warm-up" } else { "Standard" }.to_owned()),
        warmup: i64::from(warmup),
        weight_kg: Some(kg),
        reps: Some(reps),
        rir,
    }
}

fn state(r: &MuscleReadiness, m: Muscle) -> &MuscleState {
    r.muscles.iter().find(|x| x.muscle == m).expect("every muscle")
}

#[test]
fn template_and_logged_sessions_and_cardio_make_muscle_readiness() {
    let recordings = [
        // A routine tap: the Upper template, 60 minutes, estimated.
        recording("health_connect", "hc-1", "strength", Some("Upper"), "2026-03-02T17:00:00Z", 60.0),
        // An imported workout with real sets.
        recording("health_connect", "hc-2", "strength", None, "2026-03-04T17:00:00Z", 50.0),
        recording("macrofactor", "2026-03-04#1", "strength", Some("Invented Day"), "2026-03-04T11:00:00Z", 30.0),
        Recording { distance_m: Some(12_000.0), ..recording("garmin", "7", "run", None, "2026-03-05T07:00:00Z", 60.0) },
        recording("garmin", "8", "bike", None, "2026-03-05T12:00:00Z", 90.0),
    ];
    let activities = merge(&recordings, &zone());
    let sets = [
        set(0, "Barbell Squat", true, 40.0, 10.0, None),
        set(1, "Barbell Squat", false, 100.0, 5.0, Some(2.0)),
        set(2, "Barbell Squat", false, 100.0, 5.0, Some(1.0)),
        set(3, "Invented Sled Thing", false, 50.0, 10.0, Some(2.0)),
    ];
    let resolver = Resolver::new(Vec::new());
    let found = sessions(&activities, date("2026-03-01"), date("2026-03-31"), &[], &[upper()], &sets, &resolver);
    let work = work_sets(&found, &resolver);

    // The template: bench 4 sets and the unknown row; the import: 3 hard sets (the warm-up left out).
    let estimated: Vec<_> = work.iter().filter(|w| w.estimated).collect();
    assert_eq!(estimated.len(), 2);
    assert_eq!(estimated[0].exercise_id.as_deref(), Some("barbell_bench_press"));
    assert!((estimated[0].sets - 4.0).abs() < 1e-12);
    assert!(estimated[1].mapping.is_none());
    let real: Vec<_> = work.iter().filter(|w| !w.estimated).collect();
    assert_eq!(real.len(), 3, "the warm-up isn't a hard set");
    assert!(real.iter().all(|w| w.at == ms("2026-03-04T17:50:00Z")), "the fatigue lands at the session's end");

    let cardio: Vec<Cardio> = activities.iter().filter_map(|a| Cardio::from_activity(a, Some(100.0), None)).collect();
    assert_eq!(cardio.len(), 2);

    let now = ms("2026-03-06T07:00:00Z");
    let today = DayContext {
        start: ms("2026-03-05T23:00:00Z"),
        recovery: Some(72.0),
        sleep_h: Some(7.5),
        energy_balance_pct: None,
        protein_g_per_kg: Some(1.8),
    };
    let s = Settings::default();
    let r = readiness(now, &work, &cardio, &[today], &s);

    // The chest's only load is the template: estimated, with a range around it.
    let chest = state(&r, Muscle::Chest);
    assert!(chest.estimated && chest.fatigue > 0.0);
    let range = chest.range.expect("a range");
    assert!(range.low < chest.readiness && chest.readiness < range.high);
    // The same template closer to failure: more fatigue, and the range moves with its RIR.
    let near_failure: Vec<_> =
        work.iter().cloned().map(|w| if w.estimated { WorkSet { rir: Some(0.0), ..w } } else { w }).collect();
    let closer = readiness(now, &near_failure, &cardio, &[today], &s);
    let hard = state(&closer, Muscle::Chest);
    let hard_range = hard.range.expect("a range");
    assert!(hard.readiness < chest.readiness);
    assert!(hard_range.low <= hard.readiness && hard.readiness < hard_range.high, "{hard_range:?} {}", hard.readiness);
    assert!(hard_range.high < range.high);
    // Quads: the squats, the run and the ride, real data only.
    let quads = state(&r, Muscle::Quads);
    assert!(!quads.estimated && quads.range.is_none());
    assert!(quads.readiness < state(&r, Muscle::Hamstrings).readiness);
    assert_eq!(state(&r, Muscle::Biceps).fatigue, 0.0);

    assert_eq!(r.unmapped, ["Invented Mystery Row", "Invented Sled Thing"]);
    assert!(r.missing.contains(&Missing::ExerciseMapping));
    assert!(r.missing.contains(&Missing::RideIntensity), "the ride has no time in zone");
    assert!(r.missing.contains(&Missing::EnergyBalance));
    assert!(!r.missing.contains(&Missing::Sets));
    assert_eq!(r.rate, 1.0, "no energy balance: not a fast day");

    let overall = r.overall.as_ref().expect("trained muscles");
    assert_eq!(overall.muscles.len(), 6);
    assert!(overall.muscles.contains(&Muscle::Quads));
    assert!(overall.estimated == overall.muscles.iter().any(|m| state(&r, *m).estimated));

    // A day later with nothing new, every muscle is more ready.
    let later = readiness(now + 24 * H, &work, &cardio, &[today], &s);
    for (a, b) in r.muscles.iter().zip(&later.muscles) {
        assert!(b.readiness >= a.readiness, "{:?}", a.muscle);
    }
}
