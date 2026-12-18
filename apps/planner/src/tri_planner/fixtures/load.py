"""Fixtures for ``load.py``: TSS by power, pace, heart rate and effort, FIT summaries, and fitness and fatigue."""

from __future__ import annotations

import base64
from datetime import UTC, date, datetime, timedelta

from .. import load
from ..settings import Settings
from ..store import Activity, SessionLog
from . import Case, Function
from .fit_file import fit_file

README = """
# load

Golden cases for `apps/planner/src/tri_planner/load.py`: training stress (TSS) from power, run pace (grade-adjusted
with altitude), swim pace, heart rate and perceived effort; normalised power; reading a FIT file into the summary load
needs; the thresholds an activity is scored against; and fitness, fatigue and form day by day.

- `read_fit` takes the FIT file as `fit_base64` (standard base64). The files are synthetic, written by
  `fixtures/fit_file.py`; its output is the `FitSummary`, or `null` for a file that can't be read.
- `activity_stress` takes the activity's fields the scoring reads (`sport`, `duration_s`, `distance_m`, `avg_hr`,
  `avg_power`), the `thresholds`, the FIT summary as `fit` (or `null`) and the fallback `effort`.
- `logged_tss` takes the logged session's `minutes` and `effort` (out of 10, or `null`).
- `load_series` takes `daily_tss` keyed by ISO date; its output lists every day from `start` to `end` with
  `form` (fitness minus fatigue).
- `settings` in an input holds only the Settings fields the function reads.
- Errors: `heart_rate_tss` with a threshold heart rate not above the resting one is
  `{"error": "threshold_not_above_resting"}`.

Tolerance: floats absolute `1e-9`.
"""


def _activity(a: dict) -> Activity:
    return Activity(
        source="fixture",
        source_id="1",
        sport=a["sport"],
        type_key=a.get("type_key", a["sport"]),
        name=a.get("name"),
        start=datetime(2026, 3, 2, 7, 0, tzinfo=UTC),
        duration_s=a.get("duration_s", 3600.0),
        distance_m=a.get("distance_m"),
        avg_hr=a.get("avg_hr"),
        avg_power=a.get("avg_power"),
    )


def _fit(f: dict | None) -> load.FitSummary | None:
    if f is None:
        return None
    return load.FitSummary(**{**f, "laps": tuple(tuple(lap) for lap in f.get("laps", []))})


def _settings(input: dict) -> Settings | None:
    s = input.get("settings")
    return None if s is None else Settings(**s)


def _activity_stress(input: dict) -> object:
    return load.activity_stress(
        _activity(input["activity"]),
        load.Thresholds(**input["thresholds"]),
        _fit(input["fit"]),
        input["effort"],
    )


def _logged_tss(input: dict) -> float:
    log = SessionLog(
        monday=date(2026, 3, 2),
        session_id="s1",
        sport="run",
        name="Easy run",
        start=datetime(2026, 3, 2, 7, 0, tzinfo=UTC),
        status="done",
        minutes=input["minutes"],
        effort=input["effort"],
        logged_at=datetime(2026, 3, 2, 8, 0, tzinfo=UTC),
    )
    return load.logged_tss(log)


def _thresholds_for(input: dict) -> object:
    zones = {k: load.HeartRateZones(**v) for k, v in input["zones"].items()}
    return load.thresholds_for(input["sport"], zones, input["resting_hr"], _settings(input))


def _read_fit(input: dict) -> object:
    return load.read_fit(base64.b64decode(input["fit_base64"]))


def _load_series(input: dict) -> object:
    days = load.load_series(
        {date.fromisoformat(k): v for k, v in input["daily_tss"].items()},
        date.fromisoformat(input["start"]),
        date.fromisoformat(input["end"]),
        date.fromisoformat(input["projected_after"]),
        input["seed"],
    )
    return [
        {
            "day": d.day.isoformat(),
            "tss": d.tss,
            "fitness": d.fitness,
            "fatigue": d.fatigue,
            "form": d.form,
            "projected": d.projected,
        }
        for d in days
    ]


# Synthetic FIT files


T0 = datetime(2026, 3, 2, 7, 0, tzinfo=UTC)


def _samples(seconds: int, step: int = 1, **fields) -> list[dict]:
    return [
        {"timestamp": T0 + timedelta(seconds=i), **{k: f(i) for k, f in fields.items()}}
        for i in range(0, seconds, step)
    ]


def _b64(data: bytes) -> str:
    return base64.b64encode(data).decode("ascii")


def _fit_cases() -> list[Case]:
    steady = _samples(600, power=lambda i: 210, speed=lambda i: 8.5, distance=lambda i: 8.5 * i)
    surging = _samples(
        600,
        power=lambda i: 380 if (i // 30) % 2 == 0 else 120,
        speed=lambda i: 9.0 if (i // 30) % 2 == 0 else 7.0,
        distance=lambda i: 8.0 * i,
    )
    stops = _samples(
        480, power=lambda i: 0 if 200 <= i < 300 else 200, speed=lambda i: 0.0 if 200 <= i < 300 else 8.0,
        distance=lambda i: 8.0 * min(i, 200) + 8.0 * max(i - 300, 0),
    )  # fmt: skip
    sparse = _samples(600, step=4, power=lambda i: 240, speed=lambda i: 8.0, distance=lambda i: 8.0 * i)
    paused = _samples(240, power=lambda i: 230, speed=lambda i: 8.0, distance=lambda i: 8.0 * i) + [
        {**s, "timestamp": s["timestamp"] + timedelta(seconds=600), "distance": 1920 + s["distance"]}
        for s in _samples(240, power=lambda i: 230, speed=lambda i: 8.0, distance=lambda i: 8.0 * i)
    ]
    hill = _samples(
        600, speed=lambda i: 3.0, distance=lambda i: 3.0 * i, enhanced_altitude=lambda i: 100 + 0.15 * min(i, 300)
    )
    rolling = _samples(
        600,
        speed=lambda i: 3.2,
        distance=lambda i: 3.2 * i,
        enhanced_altitude=lambda i: 120 + (i % 200 if i % 400 < 200 else 200 - i % 200) * 0.2,
    )
    laps = [{"total_timer_time": 300, "total_distance": 900}, {"total_timer_time": 240.5, "total_distance": 812.34}]
    run_laps = _samples(540, speed=lambda i: 3.2, distance=lambda i: 3.2 * i)
    session = {"timestamp": T0 + timedelta(hours=1), "total_distance": 30000, "normalized_power": 230}
    short = _samples(20, power=lambda i: 300, speed=lambda i: 8.0, distance=lambda i: 8.0 * i)
    return [
        Case(
            "steady_ride",
            "A steady ride: NP the steady power, all of it moving.",
            {"fit_base64": _b64(fit_file(steady))},
        ),
        Case(
            "surging_ride",
            "Alternating 30 s surges: NP above the average power.",
            {"fit_base64": _b64(fit_file(surging))},
        ),
        Case(
            "ride_with_a_stop",
            "Standing still for 100 s: moving time leaves it out, NP counts the zeros.",
            {"fit_base64": _b64(fit_file(stops))},
        ),
        Case(
            "sparse_records",
            "One record every 4 s (smart recording): each sample holds until the next.",
            {"fit_base64": _b64(fit_file(sparse))},
        ),
        Case(
            "paused_ride",
            "A 10 minute pause between records is left out of NP and moving time.",
            {"fit_base64": _b64(fit_file(paused))},
        ),
        Case(
            "uphill_run",
            "Half the run climbs at 5%: a graded distance longer than the distance.",
            {"fit_base64": _b64(fit_file(hill))},
        ),
        Case(
            "rolling_run",
            "Up and down at 6%: downhill gives back less than uphill takes.",
            {"fit_base64": _b64(fit_file(rolling))},
        ),
        Case(
            "run_with_laps",
            "Two laps, as a watch following a workout records them.",
            {"fit_base64": _b64(fit_file(run_laps, laps=laps))},
        ),
        Case(
            "session_summary_only",
            "No records: NP and distance from the session summary.",
            {"fit_base64": _b64(fit_file([], session))},
        ),
        Case(
            "under_30_seconds_of_power",
            "Under 30 s of power: no NP from the records.",
            {"fit_base64": _b64(fit_file(short))},
        ),
        Case("not_a_fit_file", "Text that isn't a FIT file can't be read.", {"fit_base64": _b64(b"not a fit file")}),
        Case("empty", "An empty file can't be read.", {"fit_base64": ""}),
    ]


# Cases


FTP = {"ftp_w": 250.0}
ALL = {
    "ftp_w": 250.0,
    "run_pace_s_per_km": 285.0,
    "swim_css_s_per_100m": 105.0,
    "threshold_hr": 168.0,
    "resting_hr": 52.0,
}
HR_ONLY = {"threshold_hr": 168.0, "resting_hr": 52.0}


def _stress(name: str, description: str, activity: dict, thresholds: dict, fit=None, effort="moderate") -> Case:
    return Case(name, description, {"activity": activity, "thresholds": thresholds, "fit": fit, "effort": effort})


ACTIVITY_STRESS = [
    _stress(
        "ride_power_from_fit",
        "A ride with an FTP scores from the FIT file's normalised power.",
        {"sport": "bike", "duration_s": 5400.0, "distance_m": 45000.0, "avg_power": 190.0, "avg_hr": 140.0},
        ALL,
        {"normalized_power": 215.0, "moving_s": 5300.0, "distance_m": 45200.0},
    ),
    _stress(
        "ride_power_from_average",
        "Without a FIT file, a ride scores from its average power.",
        {"sport": "bike", "duration_s": 3600.0, "distance_m": 30000.0, "avg_power": 180.0},
        FTP,
    ),
    _stress(
        "ride_without_ftp_uses_heart_rate",
        "No FTP: a ride with heart rate scores from the heart rate reserve.",
        {"sport": "bike", "duration_s": 3600.0, "avg_power": 180.0, "avg_hr": 145.0},
        HR_ONLY,
    ),
    _stress(
        "ride_without_power_uses_heart_rate",
        "An FTP but no power data: heart rate.",
        {"sport": "bike", "duration_s": 3600.0, "avg_hr": 150.0},
        ALL,
    ),
    _stress(
        "run_pace_from_activity",
        "A run with a threshold pace scores from distance over duration.",
        {"sport": "run", "duration_s": 2700.0, "distance_m": 8100.0, "avg_hr": 150.0},
        ALL,
    ),
    _stress(
        "run_pace_from_fit_moving_time",
        "Pace uses the FIT file's moving time and distance.",
        {"sport": "run", "duration_s": 3000.0, "distance_m": 9000.0},
        ALL,
        {"moving_s": 2700.0, "distance_m": 9050.0},
    ),
    _stress(
        "run_pace_graded",
        "A hilly run scores its graded distance over moving time.",
        {"sport": "run", "duration_s": 1800.0, "distance_m": 5400.0},
        ALL,
        {"moving_s": 1800.0, "distance_m": 5400.0, "graded_distance_m": 6183.0},
    ),
    _stress(
        "run_without_distance_uses_heart_rate",
        "A treadmill run without distance: heart rate.",
        {"sport": "run", "duration_s": 2400.0, "avg_hr": 155.0},
        ALL,
    ),
    _stress(
        "swim_pace",
        "A swim with a CSS scores with the intensity factor cubed.",
        {"sport": "swim", "duration_s": 2700.0, "distance_m": 2500.0},
        ALL,
    ),
    _stress(
        "heart_rate_capped",
        "Heart rate far over threshold caps the intensity factor at 1.5.",
        {"sport": "run", "duration_s": 1200.0, "avg_hr": 220.0},
        HR_ONLY,
    ),
    _stress(
        "heart_rate_floored",
        "Heart rate under resting floors the intensity factor at 0.",
        {"sport": "bike", "duration_s": 1200.0, "avg_hr": 45.0},
        HR_ONLY,
    ),
    _stress(
        "threshold_not_above_resting_falls_to_effort",
        "A threshold heart rate not above resting can't score: perceived effort instead.",
        {"sport": "run", "duration_s": 1800.0, "avg_hr": 140.0},
        {"threshold_hr": 60.0, "resting_hr": 60.0},
        effort="easy",
    ),
    _stress(
        "no_data_easy",
        "No thresholds or data: duration times the effort, easy.",
        {"sport": "run", "duration_s": 3600.0},
        {},
        effort="easy",
    ),
    _stress(
        "strength_uses_effort",
        "Strength always uses perceived effort, whatever data it has.",
        {"sport": "strength", "duration_s": 2700.0, "avg_hr": 120.0},
        ALL,
        effort="moderate",
    ),
    _stress(
        "other_hard",
        "Another activity, hard.",
        {"sport": "other", "duration_s": 4500.0},
        ALL,
        effort="hard",
    ),
]

ZONES_PAYLOAD = [
    {"sport": "DEFAULT", "lactateThresholdHeartRateUsed": 165, "maxHeartRateUsed": 188, "restingHeartRateUsed": 50},
    {"sport": "RUNNING", "zone5Floor": 171, "maxHeartRateUsed": 190},
    {"sport": "CYCLING", "maxHeartRateUsed": 182},
    {"sport": "SWIMMING", "lactateThresholdHeartRateUsed": None, "maxHeartRateUsed": 0},
    {"sport": "ROWING", "lactateThresholdHeartRateUsed": 160},
    "not a row",
]

FUNCTIONS = [
    Function(
        "tss",
        lambda i: load.tss(i["seconds"], i["intensity_factor"]),
        [
            Case("hour_at_threshold", "An hour at threshold is 100.", {"seconds": 3600, "intensity_factor": 1.0}),
            Case("ninety_minutes_easy", "90 minutes at IF 0.65.", {"seconds": 5400, "intensity_factor": 0.65}),
            Case("zero_seconds", "No time, no stress.", {"seconds": 0, "intensity_factor": 0.9}),
        ],
    ),
    Function(
        "power_tss",
        lambda i: load.power_tss(i["seconds"], i["normalized_power"], i["ftp_w"]),
        [
            Case("np_at_ftp", "An hour at FTP is 100.", {"seconds": 3600, "normalized_power": 250, "ftp_w": 250}),
            Case(
                "two_hours_endurance",
                "Two hours at 72% of FTP.",
                {"seconds": 7200, "normalized_power": 180, "ftp_w": 250},
            ),
            Case(
                "short_and_hard", "Twenty minutes over FTP.", {"seconds": 1200, "normalized_power": 287.5, "ftp_w": 250}
            ),
        ],
    ),
    Function(
        "run_pace_tss",
        lambda i: load.run_pace_tss(i["seconds"], i["speed_mps"], i["threshold_pace_s_per_km"]),
        [
            Case(
                "at_threshold_pace",
                "An hour at threshold pace is 100.",
                {"seconds": 3600, "speed_mps": 1000 / 285, "threshold_pace_s_per_km": 285},
            ),
            Case(
                "easy_run",
                "45 minutes at 3 m/s against 4:45 /km.",
                {"seconds": 2700, "speed_mps": 3.0, "threshold_pace_s_per_km": 285},
            ),
        ],
    ),
    Function(
        "swim_tss",
        lambda i: load.swim_tss(i["seconds"], i["speed_mps"], i["css_s_per_100m"]),
        [
            Case("at_css", "An hour at CSS is 100.", {"seconds": 3600, "speed_mps": 100 / 105, "css_s_per_100m": 105}),
            Case(
                "slower_than_css",
                "45 minutes at 0.9 m/s against a 1:45 CSS: the IF is cubed.",
                {"seconds": 2700, "speed_mps": 0.9, "css_s_per_100m": 105},
            ),
        ],
    ),
    Function(
        "heart_rate_tss",
        lambda i: load.heart_rate_tss(i["seconds"], i["avg_hr"], i["threshold_hr"], i["resting_hr"]),
        [
            Case(
                "at_threshold",
                "An hour at threshold heart rate is 100.",
                {"seconds": 3600, "avg_hr": 168, "threshold_hr": 168, "resting_hr": 52},
            ),
            Case(
                "easy",
                "An hour in the middle of the reserve.",
                {"seconds": 3600, "avg_hr": 130, "threshold_hr": 168, "resting_hr": 52},
            ),
            Case(
                "capped_at_1_5",
                "The intensity factor is capped at 1.5.",
                {"seconds": 600, "avg_hr": 240, "threshold_hr": 168, "resting_hr": 52},
            ),
            Case(
                "floored_at_0",
                "Under resting heart rate the intensity factor is 0.",
                {"seconds": 600, "avg_hr": 40, "threshold_hr": 168, "resting_hr": 52},
            ),
            Case(
                "threshold_equals_resting",
                "A threshold not above resting is an error.",
                {"seconds": 600, "avg_hr": 140, "threshold_hr": 60, "resting_hr": 60},
            ),
        ],
        errors={ValueError: "threshold_not_above_resting"},
    ),
    Function(
        "effort_tss",
        lambda i: load.effort_tss(i["seconds"], i["intensity"]),
        [
            Case("easy_hour", "An easy hour.", {"seconds": 3600, "intensity": "easy"}),
            Case("moderate_hour", "A moderate hour.", {"seconds": 3600, "intensity": "moderate"}),
            Case("hard_hour", "A hard hour.", {"seconds": 3600, "intensity": "hard"}),
        ],
    ),
    Function(
        "effort_factor",
        lambda i: load.effort_factor(i["effort"]),
        [Case(f"effort_{e}", f"A logged effort of {e} out of 10.", {"effort": e}) for e in (1, 3, 6, 8, 10)],
    ),
    Function(
        "logged_tss",
        _logged_tss,
        [
            Case("with_effort", "A logged hour at effort 7.", {"minutes": 60, "effort": 7}),
            Case(
                "without_effort_is_moderate", "No effort given counts as moderate (6).", {"minutes": 45, "effort": None}
            ),
            Case("long_and_easy", "Three hours at effort 3.", {"minutes": 180, "effort": 3}),
        ],
    ),
    Function(
        "race_tss",
        lambda i: load.race_tss(i["minutes"]),
        [
            Case("sprint", "A 70 minute race at IF 0.95.", {"minutes": 70}),
            Case("at_90", "Exactly 90 minutes is still 0.95.", {"minutes": 90}),
            Case("olympic", "A 150 minute race at 0.88.", {"minutes": 150}),
            Case("half", "A 330 minute race at 0.8.", {"minutes": 330}),
            Case("full", "A 720 minute race at 0.7.", {"minutes": 720}),
        ],
    ),
    Function(
        "running_cost",
        lambda i: load.running_cost(i["grade"]),
        [
            Case("flat", "Flat ground costs 3.6 J/kg/m.", {"grade": 0.0}),
            Case("uphill_5", "5% uphill.", {"grade": 0.05}),
            Case("downhill_10", "10% downhill.", {"grade": -0.1}),
            Case("steep_up_capped", "Steeper than 45% is held at 45%.", {"grade": 0.6}),
            Case("steep_down_capped", "Steeper than -45% is held at -45%.", {"grade": -0.8}),
        ],
    ),
    Function(
        "graded_distance",
        lambda i: load.graded_distance([tuple(p) for p in i["points"]]),
        [
            Case("flat", "A flat kilometre is a kilometre.", {"points": [[d, 100.0] for d in range(0, 1001, 50)]}),
            Case(
                "uphill",
                "A steady 5% climb.",
                {"points": [[d, 100 + d * 0.05] for d in range(0, 1001, 50)]},
            ),
            Case(
                "out_and_back",
                "Up and back down costs more than the flat.",
                {
                    "points": [[d, 100 + d * 0.05] for d in range(0, 501, 25)]
                    + [[500 + d, 125 - d * 0.05] for d in range(25, 501, 25)]
                },
            ),
            Case(
                "short_steps_join",
                "Points closer than 20 m are joined until the stretch is long enough.",
                {"points": [[d * 7.0, 100 + d * 0.7] for d in range(0, 30)]},
            ),
            Case(
                "short_last_stretch_flat",
                "A last stretch under 20 m counts as flat.",
                {"points": [[0, 10], [50, 15], [60, 30]]},
            ),
            Case("one_point", "One point has no distance.", {"points": [[0, 10]]}),
            Case("no_points", "No points has no distance.", {"points": []}),
        ],
    ),
    Function(
        "normalized_power",
        lambda i: load.normalized_power([tuple(s) for s in i["samples"]]),
        [
            Case("steady", "Steady power: NP is that power.", {"samples": [[t, 250.0] for t in range(120)]}),
            Case(
                "surging",
                "30 s at 400 W and 30 s off: NP well above the average.",
                {"samples": [[t, 400.0 if (t // 30) % 2 == 0 else 0.0] for t in range(240)]},
            ),
            Case(
                "every_4_seconds",
                "A record every 4 s holds its value until the next.",
                {"samples": [[t, 200.0 + (t % 40)] for t in range(0, 200, 4)]},
            ),
            Case(
                "pause_left_out",
                "A gap over 10 s is a pause, left out.",
                {"samples": [[t, 260.0] for t in range(60)] + [[t, 180.0] for t in range(300, 360)]},
            ),
            Case(
                "negative_watts_are_zero",
                "Negative watts count as zero.",
                {"samples": [[t, -50.0 if t % 10 == 0 else 220.0] for t in range(90)]},
            ),
            Case(
                "fractional_times",
                "Gaps are rounded to whole seconds.",
                {"samples": [[t * 1.4, 230.0 + t] for t in range(60)]},
            ),
            Case("under_30_seconds", "Under 30 s of samples has no NP.", {"samples": [[t, 300.0] for t in range(25)]}),
            Case("empty", "No samples has no NP.", {"samples": []}),
        ],
    ),
    Function("read_fit", _read_fit, _fit_cases()),
    Function("activity_stress", _activity_stress, ACTIVITY_STRESS),
    Function(
        "activity_effort",
        lambda i: load.activity_effort(_activity(i["activity"]), Settings(**i["settings"])),
        [
            Case(
                "endurance_is_easy",
                "A swim, ride or run scored without data is easy.",
                {"activity": {"sport": "bike", "name": "Morning ride"}, "settings": {"activities": []}},
            ),
            Case(
                "strength_is_moderate",
                "Strength with no matching activity is moderate.",
                {"activity": {"sport": "strength", "name": "Gym"}, "settings": {"activities": []}},
            ),
            Case(
                "matches_an_activity_by_name",
                "An other activity whose name shares a word with one in Settings takes its intensity.",
                {
                    "activity": {"sport": "other", "name": "Tuesday climbing session", "type_key": "indoor_climbing"},
                    "settings": {"activities": [{"name": "Climbing", "intensity": "hard"}]},
                },
            ),
            Case(
                "matches_by_type_key",
                "The type key counts too, underscores as spaces.",
                {
                    "activity": {"sport": "other", "name": None, "type_key": "ice_hockey"},
                    "settings": {"activities": [{"name": "Hockey game", "intensity": "hard"}]},
                },
            ),
            Case(
                "short_words_ignored",
                "Words of two letters or fewer don't match.",
                {
                    "activity": {"sport": "other", "name": "Go to it", "type_key": "other"},
                    "settings": {"activities": [{"name": "Go to", "intensity": "easy"}]},
                },
            ),
            Case(
                "first_match_wins",
                "The first activity in Settings that matches wins.",
                {
                    "activity": {"sport": "other", "name": "Yoga and pilates", "type_key": "other"},
                    "settings": {
                        "activities": [
                            {"name": "Pilates", "intensity": "easy"},
                            {"name": "Yoga", "intensity": "hard"},
                        ]
                    },
                },
            ),
        ],
    ),
    Function(
        "thresholds_for",
        _thresholds_for,
        [
            Case(
                "settings_first",
                "Thresholds from Settings, heart rate from Settings' threshold heart rate.",
                {
                    "sport": "run",
                    "zones": {"run": {"threshold_hr": 172.0, "resting_hr": 48.0}},
                    "resting_hr": 55.0,
                    "settings": {
                        "ftp_w": 260,
                        "run_threshold_s_per_km": 270,
                        "swim_css_s_per_100m": 100,
                        "threshold_hr": 170,
                    },
                },
            ),
            Case(
                "sport_zones",
                "No Settings: the sport's own Garmin threshold and resting heart rate.",
                {
                    "sport": "run",
                    "zones": {"run": {"threshold_hr": 172.0, "resting_hr": 48.0}, "default": {"threshold_hr": 165.0}},
                    "resting_hr": 55.0,
                    "settings": None,
                },
            ),
            Case(
                "zone5_floor",
                "No lactate threshold: the floor of zone 5.",
                {
                    "sport": "bike",
                    "zones": {"bike": {"zone5_floor": 168.0, "max_hr": 185.0}},
                    "resting_hr": 50.0,
                    "settings": None,
                },
            ),
            Case(
                "ninety_percent_of_max",
                "Only a maximum: 90% of it.",
                {"sport": "bike", "zones": {"bike": {"max_hr": 185.0}}, "resting_hr": None, "settings": None},
            ),
            Case(
                "default_zones",
                "No zones for the sport: the default ones.",
                {
                    "sport": "swim",
                    "zones": {"default": {"threshold_hr": 160.0, "resting_hr": 51.0}},
                    "resting_hr": 58.0,
                    "settings": {},
                },
            ),
            Case(
                "sport_without_threshold_uses_default",
                "The sport's zones have no threshold: the default zones' threshold, the sport's resting rate.",
                {
                    "sport": "run",
                    "zones": {"run": {"resting_hr": 47.0}, "default": {"threshold_hr": 162.0, "resting_hr": 51.0}},
                    "resting_hr": 58.0,
                    "settings": None,
                },
            ),
            Case(
                "recent_resting_hr",
                "No resting rate in any zones: the recent one.",
                {"sport": "run", "zones": {}, "resting_hr": 56.0, "settings": None},
            ),
            Case("nothing", "Nothing known.", {"sport": "run", "zones": {}, "resting_hr": None, "settings": None}),
        ],
    ),
    Function(
        "parse_heart_rate_zones",
        lambda i: load.parse_heart_rate_zones(i["payload"]),
        [
            Case(
                "by_sport",
                "Garmin's rows by sport; unknown sports, empty rows and non-objects left out.",
                {"payload": ZONES_PAYLOAD},
            ),
            Case("single_object", "One object is one row.", {"payload": {"lactateThresholdHeartRateUsed": 158}}),
            Case(
                "lower_case_sport",
                "The sport is matched in any case.",
                {"payload": [{"sport": "running", "maxHeartRateUsed": 191.5}]},
            ),
            Case("not_a_list", "Anything else is no zones.", {"payload": "nothing"}),
            Case(
                "strings_and_negatives",
                "Numbers sent as text count; zero and negatives don't.",
                {"payload": [{"sport": "CYCLING", "lactateThresholdHeartRateUsed": "161", "maxHeartRateUsed": -1}]},
            ),
        ],
    ),
    Function(
        "placement_tss",
        lambda i: load.placement_tss(i["minutes"], i["intensity"]),
        [
            Case("easy_45", "A 45 minute easy session.", {"minutes": 45, "intensity": "easy"}),
            Case("moderate_90", "A 90 minute moderate session.", {"minutes": 90, "intensity": "moderate"}),
            Case("hard_60", "A 60 minute hard session.", {"minutes": 60, "intensity": "hard"}),
        ],
    ),
    Function(
        "load_series",
        _load_series,
        [
            Case(
                "one_day_from_zero",
                "One day of 100: fitness moves 1/42 and fatigue 1/7 of the way.",
                {
                    "daily_tss": {"2026-03-02": 100.0},
                    "start": "2026-03-02",
                    "end": "2026-03-04",
                    "projected_after": "2026-03-04",
                    "seed": 0.0,
                },
            ),
            Case(
                "seeded_with_gaps_and_projection",
                "Starting from a seed, with rest days, and days after the cut-off projected.",
                {
                    "daily_tss": {
                        "2026-03-02": 60.0,
                        "2026-03-03": 85.5,
                        "2026-03-05": 120.0,
                        "2026-03-07": 210.0,
                        "2026-03-08": 45.0,
                        "2026-03-12": 70.0,
                    },
                    "start": "2026-03-02",
                    "end": "2026-03-15",
                    "projected_after": "2026-03-08",
                    "seed": 42.0,
                },
            ),
            Case(
                "eight_weeks_build_and_taper",
                "Eight weeks rising then a taper: form climbs in the last week.",
                {
                    "daily_tss": {
                        (date(2026, 1, 5) + timedelta(days=i)).isoformat(): float(
                            0
                            if i % 7 == 0
                            else (40 + 3 * (i // 7)) * (1.6 if i % 7 == 5 else 1) * (0.5 if i >= 49 else 1)
                        )
                        for i in range(56)
                    },
                    "start": "2026-01-05",
                    "end": "2026-03-01",
                    "projected_after": "2026-02-15",
                    "seed": 30.0,
                },
            ),
            Case(
                "end_before_start",
                "An end before the start is no days.",
                {
                    "daily_tss": {},
                    "start": "2026-03-02",
                    "end": "2026-03-01",
                    "projected_after": "2026-03-01",
                    "seed": 0.0,
                },
            ),
        ],
    ),
]
