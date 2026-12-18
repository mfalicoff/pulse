"""Fixtures for ``readiness.py``: green, yellow or red from HRV, sleep, resting heart rate and body battery."""

from __future__ import annotations

from datetime import date, timedelta

from .. import readiness
from ..settings import ReadinessThresholds
from ..store import HealthDay
from . import Case, Function

README = """
# readiness

Golden cases for `apps/planner/src/tri_planner/readiness.py`: a day's readiness (green, yellow, red or none) from last
night's HRV, sleep and resting heart rate and this morning's body battery, each against the athlete's own baseline,
and the baselines themselves (`normal_range`, `seven_day_baseline`, `usual_sleep`).

- `history` is a list of health days (`source`, `day`, `hrv_ms`, `sleep_seconds`, `resting_hr`, `body_battery_high`),
  in any order. With two sources on one day, the first row that has a field wins. The histories are invented: smooth
  patterns, not anyone's nights.
- `thresholds` is `ReadinessThresholds` (every field), or `null` for the defaults.
- `assess`'s output is the readiness as stored (`day`, `level`, `signals`) with what the Today card shows from it:
  `title`, `reason`, `ordered` (signal names, those off first) and each signal's `label` and `text`.
- `by_day` is keyed by ISO date.
- Means use Python's `statistics.fmean` (an exactly rounded sum) and the standard deviation `statistics.stdev`
  (sample, n − 1). The median of an even count is the mean of the middle two.
- Text rounds with Python's `round`, a tie to the even integer.

Tolerance: floats absolute `1e-9`.
"""

DEFAULT = ReadinessThresholds().model_dump()
START = date(2026, 2, 1)
DAY = date(2026, 3, 1)


def _thresholds(input: dict) -> ReadinessThresholds | None:
    t = input.get("thresholds")
    return None if t is None else ReadinessThresholds(**t)


def _assess(input: dict) -> dict:
    history = [HealthDay(**{**h, "day": date.fromisoformat(h["day"])}) for h in input["history"]]
    r = readiness.assess(date.fromisoformat(input["day"]), history, _thresholds(input))
    out = r.as_dict()
    for s, d in zip(r.signals, out["signals"], strict=True):
        d["label"] = s.label
        d["text"] = s.text
    out["title"] = r.title
    out["reason"] = r.reason
    out["ordered"] = [s.name.value for s in r.ordered]
    return out


def _night(i: int, **override) -> dict:
    """An invented night ``i`` days after START: values that wander smoothly around a steady baseline."""
    wave = (i * 7 % 11) - 5  # -5..5, a fixed pattern
    row = {
        "source": "garmin",
        "day": (START + timedelta(days=i)).isoformat(),
        "hrv_ms": 62.0 + wave * 1.3,
        "sleep_seconds": 7 * 3600 + 30 * 60 + wave * 240,
        "resting_hr": 50 + (i * 5 % 7) - 3,
        "body_battery_high": 70 + wave * 2,
    }
    return {**row, **override}


def _history(days: int = 28, **last) -> list[dict]:
    """``days`` nights before DAY, then DAY's own with ``last`` overriding it."""
    first = (DAY - START).days - days
    return [_night(i) for i in range(first, first + days)] + [_night((DAY - START).days, **last)]


def _case(name: str, description: str, history: list[dict], thresholds: dict | None = None, day: date = DAY) -> Case:
    return Case(name, description, {"day": day.isoformat(), "history": history, "thresholds": thresholds})


ASSESS = [
    _case("green_all_normal", "Every signal within its baseline: green.", _history()),
    _case(
        "yellow_short_sleep",
        "Sleep over an hour under the usual night: yellow.",
        _history(sleep_seconds=5 * 3600 + 50 * 60),
    ),
    _case("yellow_low_hrv", "HRV under its normal range: yellow.", _history(hrv_ms=50.0)),
    _case(
        "red_hrv_and_resting_hr",
        "HRV low and resting heart rate up: red.",
        _history(hrv_ms=48.0, resting_hr=58),
    ),
    _case(
        "red_three_off",
        "Three signals off: red, the reason names them all.",
        _history(hrv_ms=45.0, sleep_seconds=4 * 3600, body_battery_high=20),
    ),
    _case(
        "resting_hr_exactly_up",
        "Resting heart rate exactly the threshold over its baseline counts as up.",
        [_night(i, resting_hr=50) for i in range(0, 28)] + [_night(28, resting_hr=55)],
    ),
    _case("body_battery_low", "Body battery under 25 in the morning: yellow.", _history(body_battery_high=24)),
    _case(
        "body_battery_at_limit",
        "Body battery of exactly 25 isn't low.",
        _history(body_battery_high=25),
    ),
    _case(
        "missing_signals_not_off",
        "Missing HRV and sleep are not off; the rest is judged.",
        _history(hrv_ms=None, sleep_seconds=None),
    ),
    _case(
        "only_body_battery",
        "Only body battery could be judged: the reason names it.",
        [_night(28, hrv_ms=None, sleep_seconds=None, resting_hr=None, body_battery_high=60)],
    ),
    _case(
        "building_baselines",
        "Too few nights for any baseline: values shown, nothing judged but body battery.",
        _history(days=5),
    ),
    _case(
        "nothing_at_all",
        "No data for the day: no readiness.",
        _history(hrv_ms=None, sleep_seconds=None, resting_hr=None, body_battery_high=None),
    ),
    _case("empty_history", "No history at all: no readiness.", []),
    _case(
        "gaps_in_history",
        "Every third night missing: the baselines use the nights there are.",
        [_night(i) for i in range(0, 28) if i % 3] + [_night(28, hrv_ms=55.0)],
    ),
    _case(
        "two_sources",
        "Two sources on a day: the first row with a field wins, the other fills the gaps.",
        _history(hrv_ms=None)
        + [
            {"source": "health", "day": DAY.isoformat(), "hrv_ms": 40.0, "sleep_seconds": 3 * 3600, "resting_hr": None},
        ],
    ),
    _case(
        "custom_thresholds",
        "A shorter window and looser limits judge the same night differently.",
        _history(sleep_seconds=6 * 3600 + 10 * 60, hrv_ms=55.0),
        {
            "baseline_days": 14,
            "min_nights": 7,
            "hrv_sd": 2.0,
            "sleep_short_minutes": 30,
            "resting_hr_up_bpm": 3,
            "body_battery_low": 40,
        },
    ),
    _case(
        "history_after_the_day_ignored",
        "Nights after the day don't count toward its baselines.",
        _history(hrv_ms=56.0) + [_night(29 + i, hrv_ms=90.0, resting_hr=40) for i in range(7)],
    ),
    _case(
        "unordered_history",
        "History in any order gives the same answer.",
        list(reversed(_history(resting_hr=57))),
    ),
]

FUNCTIONS = [
    Function("assess", _assess, ASSESS),
    Function(
        "normal_range",
        lambda i: readiness.normal_range(i["past"], ReadinessThresholds(**i["thresholds"])),
        [
            Case(
                "mean_give_or_take_one_sd",
                "The mean give or take one standard deviation.",
                {"past": [60.0 + (i * 7 % 11) - 5 for i in range(20)], "thresholds": DEFAULT},
            ),
            Case(
                "two_sd",
                "Two standard deviations.",
                {
                    "past": [55.5, 61.2, 58.9, 64.0, 59.3, 62.8, 57.1],
                    "thresholds": {**DEFAULT, "min_nights": 7, "hrv_sd": 2.0},
                },
            ),
            Case(
                "too_few_nights",
                "Fewer values than min_nights: no range.",
                {"past": [60.0] * 13, "thresholds": DEFAULT},
            ),
            Case(
                "all_the_same",
                "Identical values: a range of zero width.",
                {"past": [60.0] * 14, "thresholds": DEFAULT},
            ),
        ],
    ),
    Function(
        "seven_day_baseline",
        lambda i: readiness.seven_day_baseline(
            {date.fromisoformat(k): v for k, v in i["by_day"].items()}, date.fromisoformat(i["day"]), i["minimum"]
        ),
        [
            Case(
                "full_week",
                "The mean of the last 7 days, the day itself included.",
                {
                    "by_day": {(DAY - timedelta(days=i)).isoformat(): 60.0 + i for i in range(10)},
                    "day": DAY.isoformat(),
                    "minimum": 3,
                },
            ),
            Case(
                "gaps",
                "Only the days with a value count.",
                {
                    "by_day": {(DAY - timedelta(days=i)).isoformat(): 55.0 + i * 1.5 for i in (0, 2, 5, 8)},
                    "day": DAY.isoformat(),
                    "minimum": 3,
                },
            ),
            Case(
                "under_minimum",
                "Fewer than the minimum: none.",
                {
                    "by_day": {(DAY - timedelta(days=i)).isoformat(): 60.0 for i in (1, 6)},
                    "day": DAY.isoformat(),
                    "minimum": 3,
                },
            ),
            Case("empty", "No values: none.", {"by_day": {}, "day": DAY.isoformat(), "minimum": 3}),
        ],
    ),
    Function(
        "usual_sleep",
        lambda i: readiness.usual_sleep(i["past"], ReadinessThresholds(**i["thresholds"])),
        [
            Case(
                "odd_count_median",
                "The median of an odd count.",
                {"past": [25200.0 + (i * 7 % 11) * 300 for i in range(15)], "thresholds": DEFAULT},
            ),
            Case(
                "even_count_median",
                "The median of an even count: the mean of the middle two.",
                {"past": [25200.0 + (i * 5 % 13) * 210 for i in range(14)], "thresholds": DEFAULT},
            ),
            Case("too_few", "Fewer than min_nights: none.", {"past": [27000.0] * 13, "thresholds": DEFAULT}),
        ],
    ),
]
