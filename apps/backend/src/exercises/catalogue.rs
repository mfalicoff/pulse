//! The built-in exercise catalogue: common lifts, each mapped to the muscles it trains (the model doc's exercise map,
//! `docs/pulse/scoring.md`, "Muscle readiness"). Shared by every user and never stored: an exercise it doesn't know is
//! mapped once by the user, as a custom exercise (`src/exercises.rs`).
//!
//! Each muscle is primary (1.0), secondary (0.5) or a stabiliser (0.25). The modifier is the model's X: eccentric for
//! long-length, eccentric-heavy lifts (Romanian deadlifts, lunges, split squats, flyes), machine for machines and
//! cables, standard otherwise. A catalogue id never changes once released: routines and custom exercises refer to it.

use super::{Modifier, Muscle};

/// One catalogue exercise.
#[derive(Debug)]
pub struct CatalogueExercise {
    /// Stable, lower snake_case.
    pub id: &'static str,
    pub name: &'static str,
    /// Other names it goes by, matched like the name.
    pub aliases: &'static [&'static str],
    pub primary: &'static [Muscle],
    pub secondary: &'static [Muscle],
    pub stabiliser: &'static [Muscle],
    pub modifier: Modifier,
}

use Modifier::{Eccentric, Machine, Standard};
use Muscle::*;

macro_rules! exercise {
    ($id:literal, $name:literal, [$($alias:literal),*], [$($p:ident),*], [$($s:ident),*], [$($t:ident),*], $modifier:ident) => {
        CatalogueExercise {
            id: $id,
            name: $name,
            aliases: &[$($alias),*],
            primary: &[$($p),*],
            secondary: &[$($s),*],
            stabiliser: &[$($t),*],
            modifier: $modifier,
        }
    };
}

/// Every catalogue exercise. Ids and names are unique, and no two names or aliases match the same way
/// (`tests` below).
pub static CATALOGUE: &[CatalogueExercise] = &[
    // Chest.
    exercise!(
        "barbell_bench_press",
        "Barbell Bench Press",
        ["Bench Press", "Flat Bench Press"],
        [Chest],
        [FrontDelts, Triceps],
        [],
        Standard
    ),
    exercise!(
        "incline_barbell_bench_press",
        "Incline Barbell Bench Press",
        ["Incline Bench Press"],
        [Chest, FrontDelts],
        [Triceps],
        [],
        Standard
    ),
    exercise!(
        "dumbbell_bench_press",
        "Dumbbell Bench Press",
        ["Dumbbell Chest Press"],
        [Chest],
        [FrontDelts, Triceps],
        [],
        Standard
    ),
    exercise!(
        "incline_dumbbell_bench_press",
        "Incline Dumbbell Bench Press",
        ["Incline Dumbbell Press"],
        [Chest, FrontDelts],
        [Triceps],
        [],
        Standard
    ),
    exercise!(
        "machine_chest_press",
        "Machine Chest Press",
        ["Chest Press"],
        [Chest],
        [FrontDelts, Triceps],
        [],
        Machine
    ),
    exercise!("dumbbell_fly", "Dumbbell Fly", ["Dumbbell Flye", "Chest Fly"], [Chest], [FrontDelts], [], Eccentric),
    exercise!("cable_fly", "Cable Fly", ["Cable Flye", "Cable Crossover"], [Chest], [FrontDelts], [], Machine),
    exercise!("pec_deck", "Pec Deck", ["Machine Fly"], [Chest], [FrontDelts], [], Machine),
    exercise!("push_up", "Push-Up", ["Pushup"], [Chest], [FrontDelts, Triceps], [Abs], Standard),
    exercise!("dip", "Dip", ["Chest Dip", "Parallel Bar Dip"], [Chest, Triceps], [FrontDelts], [], Standard),
    // Shoulders.
    exercise!(
        "overhead_press",
        "Overhead Press",
        ["Barbell Overhead Press", "Military Press", "Standing Overhead Press", "OHP"],
        [FrontDelts],
        [SideDelts, Triceps],
        [UpperBack, Abs],
        Standard
    ),
    exercise!(
        "dumbbell_shoulder_press",
        "Dumbbell Shoulder Press",
        ["Seated Dumbbell Shoulder Press", "Dumbbell Overhead Press"],
        [FrontDelts],
        [SideDelts, Triceps],
        [UpperBack],
        Standard
    ),
    exercise!("machine_shoulder_press", "Machine Shoulder Press", [], [FrontDelts], [SideDelts, Triceps], [], Machine),
    exercise!(
        "lateral_raise",
        "Dumbbell Lateral Raise",
        ["Lateral Raise", "Side Lateral Raise"],
        [SideDelts],
        [],
        [UpperBack],
        Standard
    ),
    exercise!("cable_lateral_raise", "Cable Lateral Raise", [], [SideDelts], [], [], Machine),
    exercise!(
        "rear_delt_fly",
        "Rear Delt Fly",
        ["Reverse Fly", "Dumbbell Rear Delt Fly"],
        [RearDelts],
        [UpperBack],
        [],
        Standard
    ),
    exercise!("reverse_pec_deck", "Reverse Pec Deck", ["Machine Rear Delt Fly"], [RearDelts], [UpperBack], [], Machine),
    exercise!("face_pull", "Face Pull", ["Cable Face Pull"], [RearDelts], [UpperBack], [], Machine),
    exercise!("upright_row", "Upright Row", [], [SideDelts], [UpperBack, Biceps], [], Standard),
    // Back.
    exercise!("pull_up", "Pull-Up", ["Pullup"], [Lats], [Biceps, UpperBack, RearDelts], [Forearms, Abs], Standard),
    exercise!("chin_up", "Chin-Up", ["Chinup"], [Lats], [Biceps, UpperBack], [Forearms, Abs], Standard),
    exercise!(
        "lat_pulldown",
        "Lat Pulldown",
        ["Cable Lat Pulldown", "Wide Grip Lat Pulldown", "Pulldown"],
        [Lats],
        [Biceps, UpperBack, RearDelts],
        [Forearms],
        Machine
    ),
    exercise!(
        "barbell_row",
        "Barbell Row",
        ["Bent Over Row", "Bent Over Barbell Row", "Pendlay Row"],
        [UpperBack, Lats],
        [RearDelts, Biceps, LowerBack],
        [Forearms, Hamstrings],
        Standard
    ),
    exercise!(
        "dumbbell_row",
        "Dumbbell Row",
        ["One Arm Dumbbell Row", "Single Arm Dumbbell Row"],
        [Lats, UpperBack],
        [RearDelts, Biceps],
        [Forearms],
        Standard
    ),
    exercise!(
        "seated_cable_row",
        "Seated Cable Row",
        ["Cable Row"],
        [UpperBack, Lats],
        [RearDelts, Biceps],
        [Forearms],
        Machine
    ),
    exercise!(
        "machine_row",
        "Machine Row",
        ["Chest Supported Row", "Seated Machine Row"],
        [UpperBack, Lats],
        [RearDelts, Biceps],
        [],
        Machine
    ),
    exercise!("t_bar_row", "T-Bar Row", [], [UpperBack, Lats], [RearDelts, Biceps, LowerBack], [Forearms], Standard),
    exercise!(
        "deadlift",
        "Deadlift",
        ["Conventional Deadlift", "Barbell Deadlift"],
        [Glutes, Hamstrings, LowerBack],
        [Quads, UpperBack, Adductors],
        [Forearms, Lats, Abs],
        Standard
    ),
    exercise!("shrug", "Barbell Shrug", ["Shrug", "Dumbbell Shrug"], [UpperBack], [], [Forearms], Standard),
    exercise!(
        "back_extension",
        "Back Extension",
        ["Hyperextension", "45 Degree Back Extension"],
        [LowerBack],
        [Glutes, Hamstrings],
        [],
        Standard
    ),
    // Arms.
    exercise!("barbell_curl", "Barbell Curl", ["EZ Bar Curl"], [Biceps], [], [Forearms], Standard),
    exercise!(
        "dumbbell_curl",
        "Dumbbell Curl",
        ["Dumbbell Bicep Curl", "Bicep Curl", "Biceps Curl"],
        [Biceps],
        [],
        [Forearms],
        Standard
    ),
    exercise!("hammer_curl", "Hammer Curl", ["Dumbbell Hammer Curl"], [Biceps, Forearms], [], [], Standard),
    exercise!("cable_curl", "Cable Curl", ["Cable Bicep Curl"], [Biceps], [], [Forearms], Machine),
    exercise!(
        "preacher_curl",
        "Preacher Curl",
        ["EZ Bar Preacher Curl", "Machine Preacher Curl"],
        [Biceps],
        [],
        [Forearms],
        Standard
    ),
    exercise!(
        "triceps_pushdown",
        "Triceps Pushdown",
        ["Tricep Pushdown", "Cable Pushdown", "Rope Pushdown"],
        [Triceps],
        [],
        [],
        Machine
    ),
    exercise!(
        "overhead_triceps_extension",
        "Overhead Triceps Extension",
        ["Overhead Tricep Extension", "Cable Overhead Triceps Extension"],
        [Triceps],
        [],
        [],
        Standard
    ),
    exercise!(
        "skull_crusher",
        "Skull Crusher",
        ["Lying Triceps Extension", "EZ Bar Skull Crusher"],
        [Triceps],
        [],
        [],
        Standard
    ),
    exercise!("close_grip_bench_press", "Close-Grip Bench Press", [], [Triceps, Chest], [FrontDelts], [], Standard),
    exercise!("wrist_curl", "Wrist Curl", ["Reverse Wrist Curl"], [Forearms], [], [], Standard),
    // Legs.
    exercise!(
        "back_squat",
        "Back Squat",
        ["Barbell Squat", "Barbell Back Squat", "Squat"],
        [Quads, Glutes],
        [Adductors],
        [LowerBack, Abs],
        Standard
    ),
    exercise!(
        "front_squat",
        "Front Squat",
        ["Barbell Front Squat"],
        [Quads],
        [Glutes, Adductors],
        [UpperBack, Abs],
        Standard
    ),
    exercise!("goblet_squat", "Goblet Squat", [], [Quads, Glutes], [Adductors], [Abs], Standard),
    exercise!("hack_squat", "Hack Squat", ["Machine Hack Squat"], [Quads], [Glutes, Adductors], [], Machine),
    exercise!("leg_press", "Leg Press", ["Machine Leg Press"], [Quads, Glutes], [Adductors], [], Machine),
    exercise!(
        "bulgarian_split_squat",
        "Bulgarian Split Squat",
        ["Rear Foot Elevated Split Squat", "Split Squat"],
        [Quads, Glutes],
        [Adductors, Hamstrings],
        [],
        Eccentric
    ),
    exercise!(
        "lunge",
        "Lunge",
        ["Walking Lunge", "Dumbbell Lunge", "Reverse Lunge"],
        [Quads, Glutes],
        [Adductors, Hamstrings],
        [],
        Eccentric
    ),
    exercise!("step_up", "Step-Up", ["Dumbbell Step-Up"], [Quads, Glutes], [Hamstrings], [], Standard),
    exercise!(
        "romanian_deadlift",
        "Romanian Deadlift",
        ["RDL", "Barbell Romanian Deadlift", "Dumbbell Romanian Deadlift"],
        [Hamstrings, Glutes],
        [LowerBack],
        [Forearms, UpperBack],
        Eccentric
    ),
    exercise!(
        "stiff_leg_deadlift",
        "Stiff-Leg Deadlift",
        ["Stiff Legged Deadlift"],
        [Hamstrings, Glutes],
        [LowerBack],
        [Forearms, UpperBack],
        Eccentric
    ),
    exercise!(
        "good_morning",
        "Good Morning",
        ["Barbell Good Morning"],
        [Hamstrings, LowerBack],
        [Glutes],
        [],
        Eccentric
    ),
    exercise!("hip_thrust", "Hip Thrust", ["Barbell Hip Thrust"], [Glutes], [Hamstrings], [Quads, Adductors], Standard),
    exercise!("glute_bridge", "Glute Bridge", [], [Glutes], [Hamstrings], [], Standard),
    exercise!("leg_extension", "Leg Extension", ["Machine Leg Extension"], [Quads], [], [], Machine),
    exercise!("lying_leg_curl", "Lying Leg Curl", [], [Hamstrings], [], [Calves], Machine),
    exercise!("seated_leg_curl", "Seated Leg Curl", ["Leg Curl"], [Hamstrings], [], [], Machine),
    exercise!("nordic_curl", "Nordic Hamstring Curl", ["Nordic Curl"], [Hamstrings], [], [Glutes], Eccentric),
    exercise!("hip_adduction", "Hip Adduction", ["Adductor Machine"], [Adductors], [], [], Machine),
    exercise!("hip_abduction", "Hip Abduction", ["Abductor Machine"], [Glutes], [], [], Machine),
    exercise!("standing_calf_raise", "Standing Calf Raise", ["Calf Raise"], [Calves], [], [], Standard),
    exercise!("seated_calf_raise", "Seated Calf Raise", [], [Calves], [], [], Machine),
    // Core and carries.
    exercise!("plank", "Plank", ["Front Plank"], [Abs], [], [Glutes], Standard),
    exercise!("hanging_leg_raise", "Hanging Leg Raise", ["Hanging Knee Raise"], [Abs], [], [Forearms, Lats], Standard),
    exercise!("cable_crunch", "Cable Crunch", ["Kneeling Cable Crunch"], [Abs], [], [], Machine),
    exercise!("crunch", "Crunch", ["Sit-Up"], [Abs], [], [], Standard),
    exercise!("ab_wheel_rollout", "Ab Wheel Rollout", ["Ab Rollout"], [Abs], [], [Lats, LowerBack], Standard),
    exercise!("pallof_press", "Pallof Press", [], [Abs], [], [], Machine),
    exercise!("kettlebell_swing", "Kettlebell Swing", [], [Glutes, Hamstrings], [LowerBack], [Abs, Forearms], Standard),
    exercise!(
        "farmers_walk",
        "Farmer's Walk",
        ["Farmers Carry", "Farmer Carry"],
        [Forearms, UpperBack],
        [Abs],
        [Glutes, Quads, Calves],
        Standard
    ),
];

/// The catalogue exercise with this id.
pub fn by_id(id: &str) -> Option<&'static CatalogueExercise> {
    CATALOGUE.iter().find(|e| e.id == id)
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;
    use crate::exercises::exercise_key;

    #[test]
    fn ids_are_unique_and_snake_case() {
        let mut ids = BTreeSet::new();
        for e in CATALOGUE {
            assert!(ids.insert(e.id), "{} twice", e.id);
            assert!(e.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'), "{}", e.id);
        }
    }

    #[test]
    fn no_two_names_match_the_same_way() {
        let mut keys: BTreeMap<String, &str> = BTreeMap::new();
        for e in CATALOGUE {
            for name in std::iter::once(&e.name).chain(e.aliases) {
                let key = exercise_key(name);
                assert!(!key.is_empty(), "{}: an empty name", e.id);
                if let Some(other) = keys.insert(key.clone(), e.id) {
                    panic!("{name:?} ({}) matches like a name of {other}: {key:?}", e.id);
                }
            }
        }
    }

    #[test]
    fn each_exercise_has_a_primary_muscle_and_names_each_muscle_once() {
        for e in CATALOGUE {
            assert!(!e.primary.is_empty(), "{}", e.id);
            let all: Vec<_> = e.primary.iter().chain(e.secondary).chain(e.stabiliser).collect();
            let unique: BTreeSet<_> = all.iter().collect();
            assert_eq!(all.len(), unique.len(), "{} names a muscle twice", e.id);
        }
    }

    #[test]
    fn every_muscle_is_a_primary_muscle_somewhere() {
        let trained: BTreeSet<Muscle> = CATALOGUE.iter().flat_map(|e| e.primary.iter().copied()).collect();
        assert_eq!(trained.len(), Muscle::ALL.len(), "{trained:?}");
    }

    #[test]
    fn the_model_docs_examples_hold() {
        // The exercise map's examples in the model doc.
        let bench = by_id("barbell_bench_press").unwrap();
        assert_eq!(
            (bench.primary, bench.secondary, bench.stabiliser),
            (&[Chest][..], &[FrontDelts, Triceps][..], &[][..])
        );
        let squat = by_id("back_squat").unwrap();
        assert_eq!(
            (squat.primary, squat.secondary, squat.stabiliser),
            (&[Quads, Glutes][..], &[Adductors][..], &[LowerBack, Abs][..])
        );
        let rdl = by_id("romanian_deadlift").unwrap();
        assert_eq!((rdl.primary, rdl.secondary), (&[Hamstrings, Glutes][..], &[LowerBack][..]));
        assert_eq!(rdl.modifier, Eccentric);
        let pull_up = by_id("pull_up").unwrap();
        assert_eq!((pull_up.primary, pull_up.secondary), (&[Lats][..], &[Biceps, UpperBack, RearDelts][..]));
        let ohp = by_id("overhead_press").unwrap();
        assert_eq!(
            (ohp.primary, ohp.secondary, ohp.stabiliser),
            (&[FrontDelts][..], &[SideDelts, Triceps][..], &[UpperBack, Abs][..])
        );
    }
}
