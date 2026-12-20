"""Fixtures for ``fit_workout.py``: watch workouts as FIT workout files, byte for byte, and their file names."""

from __future__ import annotations

import base64
from datetime import datetime

from .. import fit_workout
from .. import watch_workouts as ww
from ..plan import Sport
from ..settings import Settings
from . import Case, Function
from .watch_workouts import SESSIONS, for_session, workout_json, workout_of

README = """
# fit_workout

Golden cases for `apps/planner/src/tri_planner/fit_workout.py`: one watch workout (as `watch_workouts/for_session`
gives it) as a FIT workout file, to copy to a Garmin watch over USB, and the file's name. The file is a `file_id`
message (type workout, manufacturer development, the time it was created), one `workout` message (name, sport, sub
sport, number of steps) and a `workout_step` message per step, each with its own definition (local message type 0,
little-endian). A repeat is a step of its own after the steps it repeats. Targets are custom ranges: power in watts +
1000, heart rate in bpm + 100, run speed in mm/s; a swim keeps its pace in the step's notes, an open target its
perceived effort. Strings are UTF-8, cut to 254 bytes without splitting a character, then a terminating zero.

Every athlete, session and threshold here is invented.

- `fit_file` takes `workout` (a watch workout as `watch_workouts/for_session` writes it), `settings` (only the
  Settings fields the function reads) and `created` (an ISO date-time in UTC). Its output is the file, in base64.
- `file_name` takes `workout` and `day` (an ISO date).

Speeds round with Python's `round`, ties to even (`f64::round_ties_even` in Rust).

Tolerance: none needed. Every output is a string, compared byte for byte.
"""

# An invented moment the files are created at.
CREATED = "2027-02-15T06:30:00+00:00"


def _fit_file(input: dict) -> str:
    settings = Settings(**input.get("settings", {}))
    data = fit_workout.fit_file(workout_of(input["workout"]), settings, datetime.fromisoformat(input["created"]))
    return base64.b64encode(data).decode("ascii")


def _file_name(input: dict) -> str:
    return fit_workout.file_name(workout_of(input["workout"]), input["day"])


FILES = [
    ("sweet_spot_intervals", "Power targets in watts + 1000, a repeat step after the steps it repeats."),
    ("easy_ride_heart_rate", "Heart rate targets in bpm + 100."),
    ("easy_ride_no_thresholds", "Open targets with the perceived effort in the notes."),
    ("easy_run_pace", "Run pace as a speed range in mm/s, the slower pace the lower speed."),
    ("easy_run_pace_in_miles", "Miles change nothing in the file: speeds stay mm/s."),
    ("run_with_strides", "Strides: repeats with a walk or jog, and step notes."),
    ("tempo_or_hills", "Every part of a key run session."),
    ("threshold_swim_in_metres", "A lap swim: steps in metres, the pace per 100 m in the notes."),
    ("threshold_swim_without_css", "A swim without a CSS: open targets with the perceived effort."),
    ("swim_test", "The swim test's fixed distances with their notes."),
    ("long_ride_with_fuelling", "A long ride: the workout's notes (fuelling) aren't in the file."),
    ("brick", "A brick's ride and run, each its own file."),
]


def _workout_cases() -> list[tuple[str, str, dict, dict]]:
    out = []
    for name, description in FILES:
        _, input = SESSIONS[name]
        for w in for_session(input):
            part = f"_{w['part']}" if w["part"] else ""
            out.append((f"{name}{part}", description, input["settings"], w))
    return out


def _long_names() -> dict:
    """A workout whose name, label and note are longer than a FIT string holds, in two-byte characters."""
    step = ww.WatchStep(ww.StepKind.ACTIVE, 60, ww.Goal(ww.Kind.OPEN), "é" * 200, note="ü" * 200)
    return workout_json(ww.WatchWorkout(Sport.BIKE, "ñ" * 300, (step,), ""))


def _three_bytes() -> dict:
    """A name whose cut at 254 bytes falls inside a three-byte character, and a lower-case label."""
    step = ww.WatchStep(ww.StepKind.WARM_UP, 600, ww.Goal(ww.Kind.POWER, 120, 150), "easy spin", note="Relax.")
    return workout_json(ww.WatchWorkout(Sport.BIKE, "a" + "€" * 100, (step,), ""))


FUNCTIONS = [
    Function(
        "fit_file",
        _fit_file,
        [
            Case(name, description, {"workout": w, "settings": settings, "created": CREATED})
            for name, description, settings, w in _workout_cases()
        ]
        + [
            Case(
                "long_names_cut_whole_characters",
                "Strings longer than 254 bytes are cut without splitting a two-byte character.",
                {"workout": _long_names(), "settings": {}, "created": CREATED},
            ),
            Case(
                "three_byte_characters_and_a_capital",
                "A cut inside a three-byte character drops it whole; a label starts with a capital.",
                {"workout": _three_bytes(), "settings": {}, "created": "2026-01-01T00:00:00+00:00"},
            ),
        ],
    ),
    Function(
        "file_name",
        _file_name,
        [
            Case(
                "simple",
                "The day, then the name in lower case with dashes.",
                {"workout": _workout_cases()[0][3], "day": "2027-02-17"},
            ),
            Case(
                "punctuation_collapses",
                "Runs of anything but letters and digits become one dash, none at the ends.",
                {
                    "workout": workout_json(ww.WatchWorkout(Sport.RUN, "  Run-walk: 4 min run, 1 min walk!", (), "")),
                    "day": "2027-03-01",
                },
            ),
            Case(
                "brick_part",
                "A brick's part keeps its own name.",
                {"workout": [c for c in _workout_cases() if c[0] == "brick_run"][0][3], "day": "2027-02-20"},
            ),
            Case(
                "long_name_cut_at_48",
                "The slug is cut at 48 characters.",
                {
                    "workout": workout_json(
                        ww.WatchWorkout(
                            Sport.BIKE, "Endurance ride with five short sprints and a long steady finish", (), ""
                        )
                    ),
                    "day": "2027-04-04",
                },
            ),
            Case(
                "letters_beyond_ascii",
                "Letters and digits beyond ASCII stay, in lower case.",
                {"workout": workout_json(ww.WatchWorkout(Sport.SWIM, "Natación Ü 2×", (), "")), "day": "2027-05-05"},
            ),
        ],
    ),
]
