"""Apple Health import through Health Auto Export. Every payload here is synthetic."""

import json
from datetime import UTC, date, datetime, timedelta

import pytest

from tri_planner import health_import as hi
from tri_planner.store import Store

TODAY = date(2027, 2, 16)


def metric(name: str, units: str, *points: tuple[str, float]) -> dict:
    return {"name": name, "units": units, "data": [{"date": d, "qty": q, "source": "Synthetic"} for d, q in points]}


def payload(*metrics: dict) -> dict:
    return {"data": {"metrics": list(metrics), "workouts": []}}


DAY = "2027-02-15 00:00:00 -0500"
FULL_DAY = payload(
    metric("dietary_energy", "kcal", (DAY, 2400)),
    metric("carbohydrates", "g", (DAY, 300)),
    metric("protein", "g", (DAY, 140)),
    metric("total_fat", "g", (DAY, 70)),
    metric("weight_body_mass", "kg", ("2027-02-15 07:10:00 -0500", 74.2)),
    metric("step_count", "count", (DAY, 9000)),
)


@pytest.fixture
def store() -> Store:
    s = Store(":memory:")
    hi.ensure_tables(s)
    return s


def parsed_days(body) -> list[hi.NutritionDay]:
    return hi.parse(body).days


def save(store: Store, body) -> None:
    parsed = hi.parse(body)
    hi.save_days(store, parsed.days, parsed.fields)


# Parsing


def test_parses_a_daily_summary_and_ignores_unknown_metrics():
    days, fields = hi.parse(FULL_DAY).days, hi.parse(FULL_DAY).fields
    assert days == [hi.NutritionDay(hi.SOURCE, date(2027, 2, 15), 2400, 300, 140, 70, 74.2)]
    assert fields[date(2027, 2, 15)] == set(hi.FIELDS)


def test_sums_food_samples_and_averages_weight_per_day():
    days = parsed_days(
        payload(
            metric("dietary_energy", "kcal", ("2027-02-15 08:00:00 -0500", 500), ("2027-02-15 19:30:00 -0500", 900)),
            metric("weight_body_mass", "kg", ("2027-02-15 07:00:00 -0500", 74.0), ("2027-02-15 21:00:00 -0500", 75.0)),
            metric("protein", "g", ("2027-02-16 08:00:00 -0500", 30)),
        )
    )
    assert [(d.day, d.calories_kcal, d.weight_kg, d.protein_g) for d in days] == [
        (date(2027, 2, 15), 1400, 74.5, None),
        (date(2027, 2, 16), None, None, 30),
    ]


def test_uses_the_calendar_day_written_not_utc():
    # 23:30 in UTC-5 is the next day in UTC; the athlete ate it on the 15th.
    days = parsed_days(payload(metric("dietary_energy", "kcal", ("2027-02-15 23:30:00 -0500", 300))))
    assert days[0].day == date(2027, 2, 15)


def test_converts_units():
    days = parsed_days(
        payload(
            metric("dietary_energy", "kJ", (DAY, 4184)),
            metric("weight_body_mass", "lb", (DAY, 165)),
            metric("protein", "mg", (DAY, 120000)),
        )
    )
    d = days[0]
    assert d.calories_kcal == pytest.approx(1000)
    assert d.weight_kg == pytest.approx(74.84, abs=0.01)
    assert d.protein_g == pytest.approx(120)


def test_is_tolerant_of_other_shapes():
    days = parsed_days(
        {
            "metrics": [
                {"name": "Dietary Energy", "units": "kcal", "data": [{"date": "2027-02-15T00:00:00Z", "qty": "2100"}]},
                {"name": "Total Fat", "data": [{"start": "2027-02-15", "value": 60}]},
                {"name": "protein", "units": "furlongs", "data": [{"date": DAY, "qty": 50}]},  # unknown unit
                {"name": "carbohydrates", "units": "g", "data": [{"date": "yesterday", "qty": 10}, {"qty": 5}]},
                {"name": "weight_body_mass", "units": "kg", "data": [{"date": DAY, "qty": None}, "junk"]},
                {"name": "body_mass", "units": "kg", "data": [{"date": DAY, "qty": -3}, {"date": DAY, "qty": True}]},
                "not a metric",
                {"name": "dietary_energy", "data": "not a list"},
            ]
        }
    )
    assert days == [hi.NutritionDay(hi.SOURCE, date(2027, 2, 15), calories_kcal=2100, fat_g=60)]
    for junk in (None, 3, "text", [], {"data": None}, {"data": {"metrics": "x"}}):
        assert hi.parse(junk) == hi.Parsed([], {})


# Storage


def test_posting_a_day_again_replaces_only_the_metrics_it_sends(store):
    save(store, FULL_DAY)
    save(store, payload(metric("dietary_energy", "kcal", (DAY, 2600))))
    save(store, payload(metric("weight_body_mass", "kg", (DAY, 73.9))))
    [day] = hi.nutrition_days(store)
    assert (day.calories_kcal, day.carbohydrate_g, day.protein_g, day.fat_g, day.weight_kg) == (
        2600,
        300,
        140,
        70,
        73.9,
    )
    assert hi.last_received(store) is not None


def test_only_the_token_hash_is_stored(store):
    assert not hi.check_token(store, "anything")
    token = hi.new_token(store)
    assert len(token) >= 40
    assert hi.check_token(store, token)
    assert not hi.check_token(store, token[:-1] + ("a" if token[-1] != "a" else "b"))
    assert not hi.check_token(store, "")
    assert not hi.check_token(store, None)
    stored = store.db.execute("select token_hash, last4 from import_tokens").fetchall()
    assert stored == [(hi._hash(token), token[-4:])]
    assert token not in json.dumps(stored).replace(token[-4:], "")
    # A new token stops the old one.
    second = hi.new_token(store)
    assert hi.check_token(store, second) and not hi.check_token(store, token)


def test_status_says_receiving_for_two_days(store):
    now = datetime(2027, 2, 16, 12, tzinfo=UTC)
    assert not hi.status(store, now).receiving
    hi.new_token(store)
    save(store, FULL_DAY)
    last = hi.last_received(store)
    assert hi.status(store, last + timedelta(hours=1)).receiving
    assert not hi.status(store, last + timedelta(days=3)).receiving


def test_last_data_text():
    now = datetime(2027, 2, 16, 12, tzinfo=UTC)
    assert hi.last_data_text(None, now, UTC) is None
    assert hi.last_data_text(datetime(2027, 2, 16, 7, 10, tzinfo=UTC), now, UTC) == "today 7:10"
    assert hi.last_data_text(datetime(2027, 2, 15, 21, 0, tzinfo=UTC), now, UTC) == "yesterday 21:00"


# The endpoint


# Settings


# Values no person can have


def test_skips_impossible_values_and_future_days_and_counts_them():
    parsed = hi.parse(
        payload(
            metric(
                "weight_body_mass",
                "kg",
                ("2027-02-13 07:00:00 -0500", 0),
                ("2027-02-14 07:00:00 -0500", 9999),
                ("2027-02-15 07:00:00 -0500", 61),
                ("2027-02-15 21:00:00 -0500", 610),  # a typo next to a real reading: the real one stays
            ),
            metric(
                "dietary_energy",
                "kcal",
                ("2027-02-13 00:00:00 -0500", -500),
                ("2027-02-14 00:00:00 -0500", 1e308),
                ("2027-02-15 00:00:00 -0500", 2300),
                ("2027-12-08 00:00:00 -0500", 2000),  # after today
            ),
            metric("protein", "g", ("2027-02-15 08:00:00 -0500", 900), ("2027-02-15 19:00:00 -0500", 900)),
            metric("carbohydrates", "g", ("2027-02-16 08:00:00 -0500", 250)),  # today counts
        ),
        today=TODAY,
    )
    assert parsed.days == [
        hi.NutritionDay(hi.SOURCE, date(2027, 2, 15), calories_kcal=2300, weight_kg=61),
        hi.NutritionDay(hi.SOURCE, date(2027, 2, 16), carbohydrate_g=250),
    ]
    # 0, 9999 and 610 kg; -500 and 1e308 kcal; the future day; both protein samples (1800 g in a day).
    assert parsed.skipped == 8


def test_the_limits_follow_settings_body_weight_range():
    assert hi.LIMITS["weight_kg"] == (20.0, 300.0)
    assert hi.plausible("weight_kg", 20) and hi.plausible("weight_kg", 300)
    assert not hi.plausible("weight_kg", 19.9) and not hi.plausible("weight_kg", 0)
    assert not hi.plausible("calories_kcal", -1) and not hi.plausible("calories_kcal", float("nan"))
    assert not hi.plausible("weight_kg", None)


def test_daily_ignores_impossible_values_stored_before(store):
    # Stored by an earlier version that didn't check.
    hi.save_days(
        store,
        [
            hi.NutritionDay(hi.SOURCE, date(2027, 2, 13), weight_kg=0, calories_kcal=1e308),
            hi.NutritionDay(hi.SOURCE, date(2027, 2, 14), weight_kg=9999, calories_kcal=2200),
        ],
        {date(2027, 2, 13): {"weight_kg", "calories_kcal"}, date(2027, 2, 14): {"weight_kg", "calories_kcal"}},
    )
    hi.save_days(
        store, [hi.NutritionDay("macrofactor", date(2027, 2, 14), weight_kg=61.0)], {date(2027, 2, 14): {"weight_kg"}}
    )
    days = hi.daily(store)
    assert [(d.day, d.calories_kcal, d.weight_kg) for d in days] == [(date(2027, 2, 14), 2200, 61.0)]


# Creating a token


def token_on(page: str) -> str | None:
    return page.split('id="health-token">')[1].split("<")[0] if 'id="health-token">' in page else None


def form_id(page: str) -> str:
    return page.split('name="request" value="')[1].split('"')[0]
