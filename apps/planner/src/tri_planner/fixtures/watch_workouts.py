"""Fixtures for ``watch_workouts.py``: planned sessions as watch workouts (steps with a duration or a distance and a
numeric target), a brick as a ride and a run, and the intervals.icu workout text."""

from __future__ import annotations

from .. import watch_workouts as ww
from ..nutrition import session_fuelling
from ..plan import Intensity, Session, Sport
from ..races import RaceEffort
from ..settings import Settings
from ..workouts import Target
from . import Case, Function, to_json

README = """
# watch_workouts

Golden cases for `apps/planner/src/tri_planner/watch_workouts.py`: a planned swim, bike or run session as the
workouts a watch follows. Each step has a duration (`seconds`) or, for a swim with a CSS, a distance (`metres`, with
`seconds` its expected length), and a numeric target (`goal`) from the thresholds: watts from FTP, heart rate from the
threshold heart rate, run pace from threshold pace (seconds per km) and swim pace from CSS (seconds per 100 m). A
sport with no threshold gets an `open` target with the perceived effort (`rpe`) as its cue. A brick is a ride and a
run; strength is not sent. The workout text is intervals.icu's workout builder format, which the intervals.icu port
sends as each event's `description`.

Every athlete, session and threshold here is invented.

- `settings` in an input holds only the Settings fields the function reads; every other field is Settings' default.
- `effort` is the race effort race-pace steps are held to (`races.RaceEffort`: `swim_css_plus_s`, `bike_ftp`,
  `run_threshold`); missing fields take its defaults (`9.0`, `0.77`, `0.90`).
- `target` is a `workouts.Target`: zones `low` to `high` (1 to 5), `ftp` (a share of FTP, low and high, or `null`)
  and `race` (the race's own pace instead of zones), or `null` for no target.
- `session` is a `plan.Session`: `id`, `sport`, `name`, `minutes`, `intensity` and, when they matter, `variant`
  (the workout library's version) and `work` (the minutes a key session's hard set is sized for).
- `for_session` takes `fuelling` as the arguments of `nutrition.session_fuelling` (`minutes`, `weight_kg`, `hot`;
  the case's `settings`), or `null` for none. Its notes carry the fuelling sentence only when Session details shows
  the Fuelling card, and only on a brick's first part.
- A workout is `sport`, `name`, `part` (`bike` or `run` for a brick's parts, else empty), `notes`, `seconds` (its
  total, repeats counted) and `steps`. A step is `kind` (`warmup`, `active`, `rest`, `cooldown`), `seconds`, `metres`
  (or `null`), `label`, `note` and `goal` (`kind`: `power`, `heart_rate`, `pace` or `open`; `easier` and `harder`, its
  easier and harder edges, `0` when open; `rpe`). A repeat is `count` and its `steps` (the work, then the rest).
- A watch repeats the rest after the last repeat too, so the step after a repeat is shortened by that rest, and a
  step no longer than the rest goes (`ending_rest_folded`); a step in metres is never shortened.
- `intervals_text` and `target_words` take a workout or goal as `for_session` gives them.

Rounding is Python's `round`, ties to even (`f64::round_ties_even` in Rust). Paces are written as `m:ss` with
`zones.format_pace`.

Tolerance: none needed. Every output is a string or an integer.
"""


def _settings(input: dict) -> Settings:
    return Settings(**input.get("settings", {}))


def _effort(input: dict) -> RaceEffort:
    return RaceEffort(**input.get("effort", {}))


def _target(d: dict | None) -> Target | None:
    if d is None:
        return None
    ftp = d.get("ftp")
    return Target(d["low"], d["high"], tuple(ftp) if ftp is not None else None, d.get("race", False))


def _session(d: dict) -> Session:
    return Session(**{**d, "sport": Sport(d["sport"]), "intensity": Intensity(d.get("intensity", "easy"))})


def _goal_of(d: dict) -> ww.Goal:
    return ww.Goal(ww.Kind(d["kind"]), d["easier"], d["harder"], d["rpe"])


def _step_of(d: dict) -> ww.WatchStep | ww.Repeat:
    if "count" in d:
        return ww.Repeat(d["count"], tuple(_step_of(s) for s in d["steps"]))  # type: ignore[misc]
    return ww.WatchStep(ww.StepKind(d["kind"]), d["seconds"], _goal_of(d["goal"]), d["label"], d["metres"], d["note"])


def workout_of(d: dict) -> ww.WatchWorkout:
    """A watch workout from its JSON, as `workout_json` writes it."""
    return ww.WatchWorkout(Sport(d["sport"]), d["name"], tuple(_step_of(s) for s in d["steps"]), d["notes"], d["part"])


def workout_json(w: ww.WatchWorkout) -> dict:
    """A watch workout as JSON: its fields and its total `seconds`."""
    return {**to_json(w), "seconds": w.seconds}  # type: ignore[dict-item]


def for_session(input: dict) -> list[dict]:
    settings = _settings(input)
    f = input.get("fuelling")
    fuel = session_fuelling(f["minutes"], f["weight_kg"], settings, f["hot"]) if f is not None else None
    built = ww.for_session(_session(input["session"]), input["minutes"], settings, _effort(input), fuel)
    return [workout_json(w) for w in built]


def _goal(input: dict) -> object:
    return ww.goal(Sport(input["sport"]), _target(input["target"]), _settings(input), _effort(input))


def _intervals_text(input: dict) -> object:
    return ww.intervals_text(workout_of(input["workout"]), _settings(input))


def _target_words(input: dict) -> object:
    return ww.target_words(Sport(input["sport"]), _goal_of(input["goal"]), _settings(input))


# Invented thresholds.
ALL = {"ftp_w": 240, "threshold_hr": 168, "run_threshold_s_per_km": 290, "swim_css_s_per_100m": 105}
FTP = {"ftp_w": 240}
HR = {"threshold_hr": 168}
PACE = {"run_threshold_s_per_km": 290}
CSS = {"swim_css_s_per_100m": 105}
# A goal's race effort, harder than the race type's usual one.
EFFORT = {"swim_css_plus_s": 6.5, "bike_ftp": 0.81, "run_threshold": 0.93}


def _s(sport: str, name: str, minutes: int, intensity: str = "easy", **kw: object) -> dict:
    return {"id": f"{sport}-1", "sport": sport, "name": name, "minutes": minutes, "intensity": intensity, **kw}


def _fs(description: str, session: dict, settings: dict, **kw: object) -> tuple[str, dict]:
    return description, {
        "session": session,
        "minutes": kw.pop("minutes", session["minutes"]),
        "settings": settings,
        "effort": kw.pop("effort", {}),
        "fuelling": kw.pop("fuelling", None),
    }


SESSIONS: dict[str, tuple[str, dict]] = {
    "easy_ride_power": _fs("An easy ride with an FTP: one step in watts.", _s("bike", "Easy ride", 60), FTP),
    "easy_ride_heart_rate": _fs(
        "An easy ride without an FTP: heart rate from the threshold heart rate.", _s("bike", "Easy ride", 60), HR
    ),
    "easy_ride_no_thresholds": _fs(
        "An easy ride without thresholds: open targets with the perceived effort.", _s("bike", "Easy ride", 60), {}
    ),
    "sweet_spot_intervals": _fs(
        "Sweet-spot intervals: a share of FTP, repeats with easy rest, the last rest folded into the cool-down.",
        _s("bike", "Sweet-spot intervals", 75, "hard", key=True),
        FTP,
    ),
    "sweet_spot_intervals_heart_rate": _fs(
        "Sweet-spot intervals without an FTP: the zones in heart rate.",
        _s("bike", "Sweet-spot intervals", 75, "hard", key=True),
        HR,
    ),
    "race_pace_intervals_ride": _fs(
        "Race-pace intervals on the bike at a goal's race effort.",
        _s("bike", "Race-pace intervals", 90, "hard", key=True),
        FTP,
        effort=EFFORT,
    ),
    "bike_test": _fs(
        "The 20-minute bike test with an FTP.", _s("bike", "Bike test: 20-minute time trial (FTP)", 60, "hard"), FTP
    ),
    "long_ride_with_fuelling": _fs(
        "A long ride with the fuelling sentence in its notes.",
        _s("bike", "Long ride", 180, long=True),
        ALL,
        fuelling={"minutes": 180, "weight_kg": 70.0, "hot": False},
    ),
    "short_ride_without_fuelling_card": _fs(
        "An hour's ride: fuelling given, but no Fuelling card, so nothing in the notes.",
        _s("bike", "Endurance ride", 60),
        ALL,
        fuelling={"minutes": 60, "weight_kg": 70.0, "hot": False},
    ),
    "easy_run_pace": _fs("An easy run with a threshold pace, in km.", _s("run", "Easy run", 45), PACE),
    "easy_run_pace_in_miles": _fs(
        "The same easy run with miles: the paces stay seconds per km.",
        _s("run", "Easy run", 45),
        {**PACE, "distance_unit": "mi"},
    ),
    "easy_run_heart_rate": _fs("An easy run without a threshold pace: heart rate.", _s("run", "Easy run", 45), HR),
    "run_with_strides": _fs(
        "Strides: short fast repeats with a walk or jog between them.", _s("run", "Run with strides", 50), PACE
    ),
    "tempo_or_hills": _fs(
        "Tempo or hills with every threshold.", _s("run", "Tempo or hills", 60, "hard", key=True), ALL
    ),
    "tempo_or_hills_second_version": _fs(
        "The second version of tempo or hills.",
        _s("run", "Tempo or hills", 60, "hard", key=True, variant=1),
        PACE,
    ),
    "race_pace_run": _fs(
        "A race-pace run at a goal's effort: a pace band either side of it.",
        _s("run", "Race-pace run", 60, "hard", key=True),
        PACE,
        effort=EFFORT,
    ),
    "run_test": _fs(
        "The 30-minute run test.", _s("run", "Run test: 30-minute time trial (threshold pace)", 60, "hard"), PACE
    ),
    "run_walk": _fs(
        "Run-walk while running is limited: run and walk repeats.",
        _s("run", "Run-walk: 4 min run, 1 min walk", 30),
        PACE,
    ),
    "long_run_key_session_with_folded_minutes": _fs(
        "A key session sized for 50 minutes with 20 easy minutes folded into its warm-up and cool-down.",
        _s("run", "Tempo or hills", 70, "hard", key=True, work=50),
        PACE,
    ),
    "hard_session_made_easy": _fs(
        "A hard session in a recovery week, made steady.", _s("run", "Tempo or hills", 45, "easy"), PACE
    ),
    "unknown_name": _fs(
        "A name the library doesn't know: held at its intensity between a warm-up and a cool-down.",
        _s("bike", "Hill climb with friends", 60, "moderate"),
        FTP,
    ),
    "threshold_swim_in_metres": _fs(
        "A threshold swim with a CSS: steps in metres, paces per 100 m, rest at the wall.",
        _s("swim", "Threshold swim (CSS)", 60, "hard", key=True),
        CSS,
    ),
    "threshold_swim_without_css": _fs(
        "The same swim without a CSS: the library's metres at its reference CSS, open targets.",
        _s("swim", "Threshold swim (CSS)", 60, "hard", key=True),
        {},
    ),
    "endurance_swim_third_version": _fs(
        "The third version of an endurance swim.", _s("swim", "Endurance swim", 45, variant=2), CSS
    ),
    "swim_test": _fs(
        "The swim test: 400 m and 200 m time trials at fixed distances.",
        _s("swim", "Swim test: 400 m and 200 m time trials (CSS)", 50, "hard"),
        CSS,
    ),
    "race_pace_swim": _fs(
        "Easy swim with race-pace efforts at a goal's effort.",
        _s("swim", "Easy swim with race-pace efforts", 45),
        CSS,
        effort=EFFORT,
    ),
    "swim_with_heart_rate_only": _fs(
        "A swim with only a threshold heart rate: swims never use heart rate, so the targets are open.",
        _s("swim", "Endurance swim", 45),
        HR,
    ),
    "brick": _fs(
        "A brick: a ride and a run, each its own workout, fuelling with the ride.",
        _s("brick", "Brick: long ride then run", 150, long=True),
        ALL,
        fuelling={"minutes": 150, "weight_kg": 64.5, "hot": True},
    ),
    "race_rehearsal_brick": _fs(
        "The race rehearsal brick at a goal's race effort.",
        _s("brick", "Race rehearsal brick", 120, "hard", key=True, rehearsal=True),
        ALL,
        effort=EFFORT,
    ),
    "placed_shorter_than_planned": _fs(
        "A session placed shorter than planned: the workout is built for the placed minutes.",
        _s("bike", "Endurance ride", 90),
        FTP,
        minutes=50,
    ),
    "strength_not_sent": _fs("Strength isn't sent: no workouts.", _s("strength", "Strength: full body", 45), ALL),
}


def _cases_for_session() -> list[Case]:
    return [Case(name, description, input) for name, (description, input) in SESSIONS.items()]


TEXTS = [
    ("easy_ride_power", 'Watts: "150-180w".'),
    ("easy_ride_heart_rate", 'Heart rate as a share of threshold heart rate: "% LTHR".'),
    ("easy_ride_no_thresholds", "Open targets: the label carries the perceived effort."),
    ("sweet_spot_intervals", 'Repeats as "3x" over the work and the rest.'),
    ("easy_run_pace", "Run pace per km, the faster edge first."),
    ("easy_run_pace_in_miles", "Run pace per mile."),
    ("run_with_strides", "Strides with their walk or jog."),
    ("tempo_or_hills", "Every part: warm-up, main set and cool-down."),
    ("threshold_swim_in_metres", 'Swim steps in metres ("mtr"), paces per 100 m.'),
    ("threshold_swim_without_css", "A swim without a CSS: open targets with the perceived effort."),
    ("swim_test", "The swim test's fixed distances, with their notes."),
    ("long_ride_with_fuelling", "The notes, fuelling included, come first."),
    ("brick", "A brick's ride and run, each its own text."),
]


def _cases_intervals_text() -> list[Case]:
    out = []
    for name, description in TEXTS:
        _, input = SESSIONS[name]
        for w in for_session(input):
            part = f"_{w['part']}" if w["part"] else ""
            out.append(Case(f"{name}{part}", description, {"settings": input["settings"], "workout": w}))
    return out


def _g(sport: str, target: dict | None, settings: dict, effort: dict | None = None) -> dict:
    return {"sport": sport, "target": target, "settings": settings, "effort": effort or {}}


def _t(low: int, high: int, ftp: list[float] | None = None, race: bool = False) -> dict:
    return {"low": low, "high": high, "ftp": ftp, "race": race}


FUNCTIONS = [
    Function(
        "goal",
        _goal,
        [
            Case("no_target", "No target: open, RPE 1–2.", _g("bike", None, ALL)),
            Case("bike_power_zones_2_to_3", "Zones 2 to 3 in watts.", _g("bike", _t(2, 3), FTP)),
            Case("bike_power_zone_1", "Zone 1's easier edge is open: 40% of FTP.", _g("bike", _t(1, 1), FTP)),
            Case("bike_power_zone_4", "Zone 4 ends at its own top edge.", _g("bike", _t(4, 4), FTP)),
            Case("bike_power_zone_5", "Zone 5's harder edge is open: 150% of FTP.", _g("bike", _t(5, 5), FTP)),
            Case("bike_power_ftp_share", "A share of FTP (sweet spot).", _g("bike", _t(3, 4, [0.88, 0.94]), FTP)),
            Case(
                "bike_power_race",
                "Race pace: the goal's share of FTP, 2% either side.",
                _g("bike", _t(3, 3, race=True), FTP, EFFORT),
            ),
            Case(
                "bike_power_tie_rounds_to_even",
                "FTP 250: 137.5 W rounds to the even 138, and 187.5 W to 188, so zone 2 ends at 187.",
                _g("bike", _t(2, 2), {"ftp_w": 250}),
            ),
            Case("bike_heart_rate", "Without an FTP, heart rate zones.", _g("bike", _t(2, 3), HR)),
            Case("bike_heart_rate_zone_1", "Heart rate zone 1: 55% of threshold.", _g("bike", _t(1, 2), HR)),
            Case("bike_heart_rate_zone_5", "Heart rate zone 5: up to 110% of threshold.", _g("bike", _t(4, 5), HR)),
            Case(
                "bike_race_with_heart_rate",
                "Race pace without an FTP: the race's zone in heart rate.",
                _g("bike", _t(3, 3, race=True), HR, EFFORT),
            ),
            Case("bike_nothing", "No bike threshold: open, with the zones' RPE.", _g("bike", _t(3, 4), {})),
            Case("run_pace_zones", "Run pace zones 2 to 3, slow edge first.", _g("run", _t(2, 3), PACE)),
            Case("run_pace_zone_1", "Zone 1's slow edge is open: 145% of threshold pace.", _g("run", _t(1, 2), PACE)),
            Case("run_pace_zone_5", "Zone 5's fast edge is open: 90% of threshold pace.", _g("run", _t(5, 5), PACE)),
            Case(
                "run_pace_race",
                "Race pace: threshold pace over the goal's share, 2% either side.",
                _g("run", _t(3, 3, race=True), PACE, EFFORT),
            ),
            Case("run_heart_rate", "Without a threshold pace, heart rate.", _g("run", _t(2, 2), HR)),
            Case("run_pace_wins", "With a pace and a heart rate, pace.", _g("run", _t(2, 2), ALL)),
            Case("swim_css_zones", "Swim zones 2 to 3 from CSS.", _g("swim", _t(2, 3), CSS)),
            Case("swim_css_zone_1", "Swim zone 1's slow edge: CSS + 30 s.", _g("swim", _t(1, 1), CSS)),
            Case("swim_css_zone_5", "Swim zone 5's fast edge: CSS − 8 s.", _g("swim", _t(5, 5), CSS)),
            Case(
                "swim_race",
                "Race pace: CSS plus the goal's seconds, 2 s either side; 113.5 and 109.5 round to the even 114, 110.",
                _g("swim", _t(3, 3, race=True), CSS, EFFORT),
            ),
            Case("swim_heart_rate_ignored", "A swim never uses heart rate: open.", _g("swim", _t(2, 3), HR)),
        ],
    ),
    Function("for_session", for_session, _cases_for_session()),
    Function("intervals_text", _intervals_text, _cases_intervals_text()),
    Function(
        "target_words",
        _target_words,
        [
            Case(
                "power",
                "Watts.",
                {"sport": "bike", "goal": {"kind": "power", "easier": 168, "harder": 216, "rpe": ""}, "settings": FTP},
            ),
            Case(
                "heart_rate",
                "Heart rate as a share of threshold, rounded.",
                {
                    "sport": "run",
                    "goal": {"kind": "heart_rate", "easier": 114, "harder": 139, "rpe": ""},
                    "settings": HR,
                },
            ),
            Case(
                "run_pace_km",
                "Run pace per km, faster edge first.",
                {"sport": "run", "goal": {"kind": "pace", "easier": 380, "harder": 331, "rpe": ""}, "settings": PACE},
            ),
            Case(
                "run_pace_miles",
                "Run pace per mile: seconds per km times 1.609344.",
                {
                    "sport": "run",
                    "goal": {"kind": "pace", "easier": 380, "harder": 331, "rpe": ""},
                    "settings": {**PACE, "distance_unit": "mi"},
                },
            ),
            Case(
                "swim_pace",
                "Swim pace per 100 m.",
                {"sport": "swim", "goal": {"kind": "pace", "easier": 116, "harder": 109, "rpe": ""}, "settings": CSS},
            ),
            Case(
                "open",
                "An open target has no words.",
                {"sport": "bike", "goal": {"kind": "open", "easier": 0, "harder": 0, "rpe": "RPE 3–4"}, "settings": {}},
            ),
        ],
    ),
]
