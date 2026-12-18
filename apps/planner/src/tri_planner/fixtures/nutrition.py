"""Fixtures for ``nutrition.py``: daily targets, fuelling during sessions, weight trend and energy balance."""

from __future__ import annotations

from datetime import date, timedelta

from .. import nutrition
from ..health_import import NutritionDay
from ..plan import Intensity
from ..settings import Settings
from . import Case, Function

README = """
# nutrition

Golden cases for `apps/planner/src/tri_planner/nutrition.py`: the day's carbohydrate band and targets from its planned
training (loading before a race over 90 minutes, the under-fuelling raise), fuelling during a session (carbohydrate,
fluids, personal with a sweat test, sodium, heat), the weight trend, the resting estimate, energy balance and
availability, and the under-fuelling window.

- `training` maps an ISO date to that day's sessions (`name`, `sport`, `minutes`, `intensity`, `long`, `race`).
- `settings` holds only the Settings fields the function reads (`distance_unit`, `sweat_test`, `body_weight_kg`,
  `body_fat_percent`, `adaptation.low_balance_kcal`); every other field is Settings' default.
- Outputs keep the dataclass's fields and add what the screens read from it: for `day_targets`, `carbs_g_per_kg`,
  `carbs_per_kg`, `badge` and `protein_per_kg`; for `session_fuelling`, `summary`, `detail`, `headline`, `advice`,
  `sodium`, `heat` and `card`; for `energy_days`, `balance` and `low`; for `low_intake`, `share` and `dated`
  (`null` without a low day, when the Python never shows it).
- Maps keyed by day (`trend`, `training_kcal`, `energy`, `weight_trend`'s output) use ISO dates.
- Grams round to the nearest 10 and fluids to the nearest 50 with Python's `round`, a tie to the even multiple
  (`_round(125) == 120`). Weekday and month names are English (`%A`, `%b`).

Tolerance: floats absolute `1e-9`.
"""

WEIGHT = 72.0
MONDAY = date(2026, 6, 1)
SWEAT = {"before_kg": 72.0, "after_kg": 71.0, "drunk_ml": 500, "minutes": 60}


def _d(i: int) -> str:
    return (MONDAY + timedelta(days=i)).isoformat()


def _settings(input: dict) -> Settings | None:
    s = input.get("settings")
    return None if s is None else Settings(**s)


def _training(t: dict) -> dict[date, list[nutrition.Training]]:
    return {
        date.fromisoformat(k): [nutrition.Training(**{**s, "intensity": Intensity(s["intensity"])}) for s in v]
        for k, v in t.items()
    }


def _by_day(m: dict) -> dict[date, float]:
    return {date.fromisoformat(k): v for k, v in m.items()}


def _with(obj, *names: str) -> dict:
    from . import to_json

    out = to_json(obj)
    for name in names:
        out[name] = to_json(getattr(obj, name))
    return out


def _day_targets(i: dict) -> dict:
    t = nutrition.day_targets(
        _training(i["training"]), date.fromisoformat(i["day"]), i["weight_kg"], _settings(i), i["raised"]
    )
    return _with(t, "carbs_g_per_kg", "carbs_per_kg", "badge", "protein_per_kg")


def _session_fuelling(i: dict) -> dict:
    f = nutrition.session_fuelling(i["minutes"], i["weight_kg"], _settings(i), i["hot"])
    return _with(f, "summary", "detail", "headline", "advice", "sodium", "heat", "card")


def _nutrition_days(rows: list[dict]) -> list[NutritionDay]:
    return [NutritionDay(**{"source": "macrofactor", **r, "day": date.fromisoformat(r["day"])}) for r in rows]


def _energy_days(i: dict) -> dict:
    energy = nutrition.energy_days(
        _nutrition_days(i["days"]), _by_day(i["training_kcal"]), _by_day(i["trend"]), Settings(**i["settings"])
    )
    return {d.isoformat(): _with(e, "balance", "low") for d, e in sorted(energy.items())}


def _energy(m: dict) -> dict[date, nutrition.EnergyDay]:
    return {
        date.fromisoformat(k): nutrition.EnergyDay(date.fromisoformat(k), **{x: y for x, y in v.items() if x != "day"})
        for k, v in m.items()
    }


def _low_intake(i: dict) -> dict:
    low = nutrition.low_intake(_energy(i["energy"]), date.fromisoformat(i["last"]))
    out = _with(low)
    out["share"] = low.share()
    out["dated"] = low.dated() if low.low else None  # only shown with low days; the Python fails without
    return out


def _weight_trend(i: dict) -> dict:
    return {d.isoformat(): w for d, w in sorted(nutrition.weight_trend(_nutrition_days(i["days"])).items())}


def _s(name: str, minutes: int, intensity: str = "moderate", sport: str = "run", long: bool = False) -> dict:
    return {"name": name, "sport": sport, "minutes": minutes, "intensity": intensity, "long": long, "race": False}


def _race(minutes: int) -> dict:
    return {
        "name": "Lakeside Triathlon",
        "sport": "race",
        "minutes": minutes,
        "intensity": "hard",
        "long": True,
        "race": True,
    }


def _targets(name: str, description: str, training: dict, day: int = 0, raised: bool = False, settings=None) -> Case:
    return Case(
        name,
        description,
        {"training": training, "day": _d(day), "weight_kg": WEIGHT, "settings": settings, "raised": raised},
    )


WEEK = {
    _d(0): [_s("Swim technique", 45, "easy", "swim")],
    _d(1): [_s("Bike intervals", 75, "hard", "bike"), _s("Run off the bike", 20, "moderate")],
    _d(2): [],
    _d(3): [_s("Tempo run", 50, "hard"), {**_s("Club swim", 60, "moderate", "other")}],
    _d(5): [_s("Long ride", 210, "easy", "bike", long=True)],
    _d(6): [_s("Long run", 100, "easy", long=True)],
}

DAY_TARGETS = [
    _targets("rest_day", "Under an hour of training: the rest band.", WEEK, 0),
    _targets("no_training", "A day with nothing planned: the rest band, no fuelling during.", WEEK, 2),
    _targets("high_band", "95 minutes over two sessions: the 1–4 h band.", WEEK, 1),
    _targets(
        "other_activity_counts",
        "An other activity counts toward the band (110 min: 1–4 h) but has no fuelling during.",
        WEEK,
        3,
    ),
    _targets("long_session_day", "A 3.5 h long ride: a long-session day with fuelling during.", WEEK, 5),
    _targets("long_but_short", "A long run under 2.5 h isn't a long-session day.", WEEK, 6),
    _targets(
        "very_high_band",
        "Over 4 h of training: the top band.",
        {_d(5): [_s("Long ride", 200, "easy", "bike", long=True), _s("Brick run", 45, "moderate", "brick", long=True)]},
        5,
    ),
    _targets(
        "loading_tomorrow",
        "The day before a race over 90 minutes: carbohydrate loading.",
        {_d(6): [_race(330)]},
        5,
    ),
    _targets(
        "loading_two_days_before",
        "Two days before the race: loading, the race named by its weekday.",
        {_d(6): [_race(330)]},
        4,
    ),
    _targets("three_days_before", "Three days before: no loading yet.", {_d(6): [_race(330)]}, 3),
    _targets("race_day_long", "Race day for a long race: a long day, pre-race meal advice.", {_d(6): [_race(330)]}, 6),
    _targets(
        "race_day_short",
        "Race day for a sprint: no loading the day before, not a long day.",
        {_d(6): [_race(75)]},
        6,
    ),
    _targets("short_race_no_loading", "A race of 90 minutes or less has no loading.", {_d(6): [_race(90)]}, 5),
    _targets("raised", "The under-fuelling rule raises the bottom of the band.", WEEK, 1, raised=True),
    _targets("raised_on_long_day", "Raised on a long day: both notes.", WEEK, 5, raised=True),
    _targets(
        "raised_capped_at_top",
        "Raised loading stays within its band: 11–12.",
        {_d(6): [_race(330)]},
        5,
        raised=True,
    ),
    _targets(
        "in_pounds_with_sweat_test",
        "Weight in pounds with miles, fuelling from a sweat test.",
        WEEK,
        5,
        settings={"distance_unit": "mi", "sweat_test": SWEAT},
    ),
    _targets(
        "acronym_name_kept",
        "A session name starting with an acronym keeps its capitals in the note.",
        {_d(5): [_s("FTP long ride", 180, "moderate", "bike", long=True)]},
        5,
    ),
]


def _fuel(name: str, description: str, minutes: int, weight=WEIGHT, settings=None, hot=False) -> Case:
    return Case(name, description, {"minutes": minutes, "weight_kg": weight, "settings": settings, "hot": hot})


SESSION_FUELLING = [
    _fuel("under_an_hour", "Under an hour: water is enough.", 45),
    _fuel("one_hour", "An hour: 30–60 g an hour.", 60),
    _fuel("ninety_minutes", "90 minutes: no card yet.", 90),
    _fuel("two_hours", "Two hours: the card, no sodium yet.", 120),
    _fuel("two_and_a_half_hours", "150 minutes: still 30–60 g, sodium.", 150),
    _fuel("long", "Over 2.5 h: 60–90 g an hour, glucose and fructose.", 240),
    _fuel("sweat_test", "A sweat test: a personal fluid range.", 120, settings={"sweat_test": SWEAT}),
    _fuel(
        "sweat_test_short",
        "A short session with a sweat test: the bottom of the range drops to zero.",
        30,
        settings={"sweat_test": SWEAT},
    ),
    _fuel(
        "sweat_test_without_weight",
        "A sweat test without a weight: the general range.",
        120,
        weight=None,
        settings={"sweat_test": SWEAT},
    ),
    _fuel(
        "light_sweater",
        "A low sweat rate: the range never under 50 ml.",
        90,
        settings={"sweat_test": {"before_kg": 72.0, "after_kg": 72.0, "drunk_ml": 10, "minutes": 60}},
    ),
    _fuel("hot_hour", "An hour in heat: more fluid, sodium from an hour.", 60, hot=True),
    _fuel("hot_short", "Forty minutes in heat: more fluid, no sodium, no card.", 40, hot=True),
    _fuel(
        "hot_with_sweat_test",
        "Heat with a sweat test: the personal range stays the limit.",
        150,
        settings={"sweat_test": SWEAT},
        hot=True,
    ),
    _fuel("zero_minutes", "Zero minutes: water.", 0, settings={"sweat_test": SWEAT}),
]

TREND_DAYS = [
    {"day": _d(i), "weight_kg": w}
    for i, w in enumerate([72.4, None, 72.1, 71.9, None, 72.3, 71.8, 71.6, None, 71.5, 71.9, 71.4])
    if w is not None
]


def _energy_row(i: int, intake: float, expenditure: float, limit: float = -500.0) -> tuple[str, dict]:
    return _d(i), {"intake": intake, "expenditure": expenditure, "from_source": True, "training": 400.0, "limit": limit}


FUNCTIONS = [
    Function(
        "carb_band",
        lambda i: nutrition.carb_band(
            [nutrition.Training(**{**s, "intensity": Intensity(s["intensity"])}) for s in i["today"]]
        ),
        [
            Case("nothing", "No training: rest.", {"today": []}),
            Case("under_an_hour", "59 minutes: rest.", {"today": [_s("Easy run", 59)]}),
            Case("an_hour", "60 minutes: moderate.", {"today": [_s("Run", 60)]}),
            Case("ninety", "90 minutes: still moderate.", {"today": [_s("Ride", 90, sport="bike")]}),
            Case("ninety_one", "91 minutes: high.", {"today": [_s("Ride", 91, sport="bike")]}),
            Case("four_hours", "240 minutes: still high.", {"today": [_s("Ride", 180, sport="bike"), _s("Run", 60)]}),
            Case("over_four_hours", "241 minutes: very high.", {"today": [_s("Ride", 241, sport="bike")]}),
        ],
    ),
    Function("day_targets", _day_targets, DAY_TARGETS),
    Function(
        "next_long_note",
        lambda i: nutrition.next_long_note(_training(i["training"]), date.fromisoformat(i["day"]), i["days_ahead"]),
        [
            Case(
                "saturday",
                "Monday: Saturday's long ride raises carbohydrate.",
                {"training": WEEK, "day": _d(0), "days_ahead": 7},
            ),
            Case("tomorrow", "Friday: tomorrow's long ride.", {"training": WEEK, "day": _d(4), "days_ahead": 7}),
            Case(
                "same_band_no_note",
                "A long session whose band isn't above today's: no note.",
                {"training": {**WEEK, _d(4): [_s("Ride", 180, sport="bike")]}, "day": _d(4), "days_ahead": 7},
            ),
            Case(
                "too_far",
                "The long session is past the days looked ahead.",
                {"training": WEEK, "day": _d(0), "days_ahead": 3},
            ),
            Case(
                "none",
                "No long session: no note.",
                {"training": {_d(0): [_s("Run", 30)]}, "day": _d(0), "days_ahead": 7},
            ),
        ],
    ),
    Function("session_fuelling", _session_fuelling, SESSION_FUELLING),
    Function(
        "workout_note",
        lambda i: nutrition.workout_note(i["minutes"], i["weight_kg"], _settings(i)),
        [
            Case("short", "Under an hour: water.", {"minutes": 40, "weight_kg": WEIGHT, "settings": None}),
            Case(
                "ninety", "90 minutes: carbohydrate, no sodium.", {"minutes": 90, "weight_kg": WEIGHT, "settings": None}
            ),
            Case(
                "long", "Four hours: carbohydrate and sodium.", {"minutes": 240, "weight_kg": WEIGHT, "settings": None}
            ),
            Case(
                "sweat_test",
                "With a sweat test.",
                {"minutes": 150, "weight_kg": WEIGHT, "settings": {"sweat_test": SWEAT}},
            ),
        ],
    ),
    Function(
        "raised_carbs",
        lambda i: nutrition.raised_carbs(nutrition.CarbBand(**i["band"])),
        [
            Case("rest", "The rest band raised by 1 g/kg.", {"band": nutrition.REST.__dict__}),
            Case("loading", "Loading raised, capped at its top.", {"band": nutrition.LOADING.__dict__}),
            Case(
                "narrow",
                "A band narrower than the raise is capped at its top.",
                {"band": {"key": "x", "low": 6.5, "high": 7.0, "label": "x"}},
            ),
        ],
    ),
    Function(
        "grams",
        lambda i: nutrition.grams(tuple(i["per_kg"]), i["weight_kg"]),
        [
            Case("round_to_ten", "Grams round to the nearest 10.", {"per_kg": [6, 10], "weight_kg": 73.4}),
            Case(
                "tie_to_even_down", "A tie rounds to the even ten: 125 is 120.", {"per_kg": [2.5, 5], "weight_kg": 50.0}
            ),
            Case(
                "tie_to_even_up", "A tie rounds to the even ten: 135 is 140.", {"per_kg": [2.7, 5], "weight_kg": 50.0}
            ),
            Case("protein", "Protein for 64.5 kg.", {"per_kg": [1.6, 2.0], "weight_kg": 64.5}),
        ],
    ),
    Function(
        "span",
        lambda i: nutrition.span(tuple(i["range"]), i["fmt"], i["sep"]),
        [
            Case("range", "Two ends joined by an en dash.", {"range": [700, 740], "fmt": "%s", "sep": "–"}),
            Case("same", "One number when both ends are the same.", {"range": [740, 740], "fmt": "%s", "sep": "–"}),
            Case("general_format", "%g drops a trailing .0.", {"range": [6.0, 10.0], "fmt": "%g", "sep": "–"}),
            Case("hyphen", "A hyphen for the watch.", {"range": [30, 60], "fmt": "%s", "sep": "-"}),
        ],
    ),
    Function(
        "weight_trend",
        _weight_trend,
        [
            Case(
                "seven_day_average", "The average of the weigh-ins in the 7 days up to each day.", {"days": TREND_DAYS}
            ),
            Case(
                "macrofactor_trend_wins",
                "MacroFactor's trend weight where it sent one.",
                {"days": [*TREND_DAYS[:4], {"day": _d(4), "weight_kg": 72.0, "trend_weight_kg": 71.95}]},
            ),
            Case(
                "outlier_left_out",
                "A weigh-in more than 10% from the median of its days is left out.",
                {"days": [{"day": _d(i), "weight_kg": w} for i, w in enumerate([72.0, 72.2, 159.0, 71.9, 72.1])]},
            ),
            Case(
                "gap_longer_than_a_week",
                "Days with no weigh-in in the 7 before them have no trend.",
                {"days": [{"day": _d(0), "weight_kg": 70.0}, {"day": _d(10), "weight_kg": 70.6}]},
            ),
            Case("no_weights", "Intake only: no trend.", {"days": [{"day": _d(0), "calories_kcal": 2500.0}]}),
        ],
    ),
    Function(
        "current_weight",
        lambda i: nutrition.current_weight(
            _by_day(i["trend"]), Settings(**i["settings"]), date.fromisoformat(i["today"])
        ),
        [
            Case(
                "latest_recent_trend",
                "The latest trend weight from the last 2 weeks, to one decimal.",
                {"trend": {_d(0): 72.34, _d(5): 71.96}, "settings": {"body_weight_kg": 75.0}, "today": _d(10)},
            ),
            Case(
                "stale_trend_uses_settings",
                "A trend older than 2 weeks: the weight in Settings.",
                {"trend": {_d(0): 72.34}, "settings": {"body_weight_kg": 75.0}, "today": _d(15)},
            ),
            Case(
                "future_trend_ignored",
                "A trend after today doesn't count.",
                {"trend": {_d(3): 72.0, _d(9): 71.0}, "settings": {}, "today": _d(5)},
            ),
            Case("nothing", "No trend and no weight in Settings: none.", {"trend": {}, "settings": {}, "today": _d(5)}),
        ],
    ),
    Function(
        "fast_loss",
        lambda i: nutrition.fast_loss(_by_day(i["trend"]), date.fromisoformat(i["today"])),
        [
            Case(
                "two_weeks_fast",
                "Over 1% a week two weeks running.",
                {"trend": {_d(0): 75.0, _d(7): 74.0, _d(14): 73.0}, "today": _d(14)},
            ),
            Case(
                "one_slow_week",
                "One week under 1%: no warning.",
                {"trend": {_d(0): 75.0, _d(7): 74.0, _d(14): 73.8}, "today": _d(14)},
            ),
            Case(
                "missing_point",
                "A week's point missing: no warning.",
                {"trend": {_d(0): 75.0, _d(14): 73.0}, "today": _d(14)},
            ),
            Case("empty", "No trend.", {"trend": {}, "today": _d(14)}),
        ],
    ),
    Function(
        "resting_estimate",
        lambda i: nutrition.resting_estimate(i["weight_kg"], i["body_fat_percent"]),
        [
            Case(
                "per_kg",
                "Without body fat: 24 kcal per kg, times daily living.",
                {"weight_kg": 72.0, "body_fat_percent": None},
            ),
            Case("cunningham", "With body fat: Cunningham's equation.", {"weight_kg": 72.0, "body_fat_percent": 15.0}),
        ],
    ),
    Function(
        "energy_days",
        _energy_days,
        [
            Case(
                "source_and_estimate",
                "MacroFactor's expenditure when sent, else the resting estimate plus training.",
                {
                    "days": [
                        {"day": _d(0), "calories_kcal": 2400.0, "expenditure_kcal": 2900.0},
                        {"day": _d(1), "calories_kcal": 2100.0},
                        {"day": _d(2), "calories_kcal": None, "expenditure_kcal": 2800.0},
                        {"day": _d(3), "calories_kcal": 2000.0},
                    ],
                    "training_kcal": {_d(0): 600.0, _d(1): 750.5},
                    "trend": {_d(1): 71.5},
                    "settings": {"body_weight_kg": 73.0, "adaptation": {"low_balance_kcal": 400}},
                },
            ),
            Case(
                "with_body_fat",
                "With a body-fat percentage the estimate uses Cunningham.",
                {
                    "days": [{"day": _d(0), "calories_kcal": 2600.0}],
                    "training_kcal": {_d(0): 500.0},
                    "trend": {},
                    "settings": {"body_weight_kg": 68.0, "body_fat_percent": 18.0},
                },
            ),
            Case(
                "no_weight_no_estimate",
                "No weight anywhere: a day without expenditure is left out.",
                {"days": [{"day": _d(0), "calories_kcal": 2600.0}], "training_kcal": {}, "trend": {}, "settings": {}},
            ),
        ],
    ),
    Function(
        "low_intake",
        _low_intake,
        [
            Case(
                "full_week",
                "All 7 days logged, three well under.",
                {
                    "energy": dict(_energy_row(i, 2000.0 if i in (1, 3, 5) else 2600.0, 2700.0) for i in range(7)),
                    "last": _d(6),
                },
            ),
            Case(
                "days_missing_and_a_run",
                "Five days logged, three low days in a row.",
                {
                    "energy": dict(
                        _energy_row(i, 1900.0 if i in (2, 3, 4) else 2650.0, 2700.0) for i in (0, 2, 3, 4, 6)
                    ),
                    "last": _d(6),
                },
            ),
            Case(
                "across_months",
                "Low days across a month end are named with both months.",
                {
                    "energy": dict(_energy_row(i, 1800.0 if i in (-3, 0, 2) else 2600.0, 2700.0) for i in range(-4, 3)),
                    "last": _d(2),
                },
            ),
            Case(
                "at_the_limit_not_low",
                "A balance exactly at the limit isn't low.",
                {"energy": dict([_energy_row(0, 2200.0, 2700.0)]), "last": _d(0)},
            ),
        ],
    ),
    Function(
        "energy_availability",
        lambda i: nutrition.energy_availability(
            _energy(i["energy"]), i["weight_kg"], Settings(**i["settings"]), date.fromisoformat(i["last"])
        ),
        [
            Case(
                "with_body_fat",
                "(intake − training) per kg of fat-free mass, averaged over the days logged.",
                {
                    "energy": dict(_energy_row(i, 2400.0 + 50 * i, 2800.0) for i in range(5)),
                    "weight_kg": 70.0,
                    "settings": {"body_fat_percent": 16.0},
                    "last": _d(6),
                },
            ),
            Case(
                "without_body_fat",
                "No body-fat percentage: none.",
                {"energy": dict([_energy_row(0, 2400.0, 2800.0)]), "weight_kg": 70.0, "settings": {}, "last": _d(0)},
            ),
            Case(
                "no_days",
                "No days logged in the week: none.",
                {"energy": {}, "weight_kg": 70.0, "settings": {"body_fat_percent": 16.0}, "last": _d(0)},
            ),
        ],
    ),
    Function(
        "stale_since",
        lambda i: nutrition.stale_since(_nutrition_days(i["rows"]), date.fromisoformat(i["today"])),
        [
            Case(
                "fresh",
                "Intake three days ago is still fresh.",
                {
                    "rows": [{"day": _d(0), "calories_kcal": 2500.0}, {"day": _d(2), "calories_kcal": 2400.0}],
                    "today": _d(5),
                },
            ),
            Case(
                "stale",
                "Intake four days ago is stale: its day.",
                {
                    "rows": [{"day": _d(0), "calories_kcal": 2500.0}, {"day": _d(1), "calories_kcal": 2400.0}],
                    "today": _d(5),
                },
            ),
            Case(
                "weight_only_rows_ignored",
                "Rows without intake don't count.",
                {"rows": [{"day": _d(0), "calories_kcal": 2500.0}, {"day": _d(4), "weight_kg": 72.0}], "today": _d(5)},
            ),
            Case("none", "No intake at all: not stale.", {"rows": [], "today": _d(5)}),
        ],
    ),
]
