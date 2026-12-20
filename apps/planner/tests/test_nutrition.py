"""Nutrition targets, fuelling, energy balance, weight trend and the Nutrition page. All data here is synthetic."""

from datetime import UTC, date, datetime, timedelta

import pytest
from race import race_settings

from tri_planner import adaptation
from tri_planner import health_import as hi
from tri_planner import nutrition as n
from tri_planner.plan import Intensity, season
from tri_planner.planner import ChangeKind, Rule, WeekEdits, plan_week
from tri_planner.settings import SweatTest
from tri_planner.store import Activity, Store

TODAY = date(2027, 2, 16)  # a Tuesday


def easy(minutes: int, name: str = "Easy run") -> n.Training:
    return n.Training(name, "run", minutes, Intensity.EASY)


def hard(minutes: int, name: str = "Intervals") -> n.Training:
    return n.Training(name, "bike", minutes, Intensity.HARD)


def long(minutes: int, name: str = "Long ride") -> n.Training:
    return n.Training(name, "bike", minutes, Intensity.EASY, long=True)


def add_days(store: Store, source: str, rows: dict[date, dict]) -> None:
    hi.ensure_tables(store)
    with store.db:
        for day, values in rows.items():
            store.db.execute(
                f"insert into nutrition_days (source, day, {', '.join(hi.ALL_FIELDS)}, updated_at) "
                f"values (?, ?, {', '.join('?' for _ in hi.ALL_FIELDS)}, ?)",
                (source, day.isoformat(), *(values.get(f) for f in hi.ALL_FIELDS), "2027-02-16T07:10:00+00:00"),
            )


# Daily carbohydrate and protein


@pytest.mark.parametrize(
    ("today", "band"),
    [
        # The IOC and ACSM bands by the day's minutes of training, whatever its intensity, at each edge.
        ([], n.REST),
        ([easy(45)], n.REST),
        ([hard(45)], n.REST),
        ([hard(59)], n.REST),
        ([easy(60)], n.MODERATE),
        ([hard(60), easy(30)], n.MODERATE),
        ([easy(90)], n.MODERATE),
        ([easy(91)], n.HIGH),
        ([hard(75), easy(45)], n.HIGH),
        ([long(180)], n.HIGH),
        ([easy(150), easy(90)], n.HIGH),
        ([easy(150), easy(91)], n.VERY_HIGH),
        ([long(300)], n.VERY_HIGH),
    ],
)
def test_carbohydrate_follows_the_days_training(today, band):
    assert n.carb_band(today) is band


@pytest.mark.parametrize(
    ("minutes", "per_kg", "grams"),
    [
        (59, "3–5 g per kg", (220, 370)),
        (60, "5–7 g per kg", (370, 520)),
        (90, "5–7 g per kg", (370, 520)),
        (91, "6–10 g per kg", (440, 740)),
        (240, "6–10 g per kg", (440, 740)),
        (241, "8–12 g per kg", (590, 890)),
    ],
)
def test_each_bands_edges_in_grams(minutes, per_kg, grams):
    day = TODAY
    t = n.day_targets({day: [hard(minutes)]}, day, 74)
    assert (t.carbs_per_kg, t.carbs_g) == (per_kg, grams)


def test_targets_in_grams_at_the_athletes_weight():
    day = TODAY
    training = {day: [hard(60)], day + timedelta(days=4): [long(180)]}
    t = n.day_targets(training, day, 74)
    assert t.carbs_g == (370, 520) and t.carbs_per_kg == "5–7 g per kg"
    assert t.protein_g == (120, 150) and t.protein_per_kg == "1.6–2.0 g per kg"
    assert not t.long_day and t.reason == "" and t.during_g == (30, 60)
    assert n.next_long_note(training, day) == "Saturday's long ride raises carbohydrate to 6–10 g per kg."


def test_a_long_session_counts_on_its_own_day_only():
    """No raise the day before: loading up ahead is for races over 90 minutes, not training sessions."""
    saturday = date(2027, 2, 20)
    training = {saturday: [long(180)]}
    before = n.day_targets(training, saturday - timedelta(days=1), 74)
    assert not before.long_day and before.band is n.REST and before.reason == ""
    assert n.next_long_note(training, saturday - timedelta(days=1)) == (
        "Tomorrow's long ride raises carbohydrate to 6–10 g per kg."
    )
    on = n.day_targets(training, saturday, 74)
    assert on.long_day and on.band is n.HIGH and on.carbs_g == (440, 740) and on.during_g == (180, 270)
    assert on.reason == "Today's long ride raises carbohydrate to 6–10 g per kg."
    after = n.day_targets(training, saturday + timedelta(days=1), 74)
    assert not after.long_day and after.band is n.REST


def test_no_note_when_the_long_days_band_is_todays():
    monday = date(2027, 2, 15)
    training = {monday: [hard(120)], monday + timedelta(days=5): [long(180)]}
    assert n.next_long_note(training, monday) == ""


def test_a_short_long_session_isnt_a_long_day():
    """The persona QA case: 74 kg, early in the season, a 60-minute long run on Saturday and a 90-minute zone-2
    ride on a red day (its hard sessions made easy). Neither is a long-session day; each counts by its minutes."""
    monday = date(2027, 2, 15)
    saturday, ride_day = monday + timedelta(days=5), monday + timedelta(days=12)
    training = {
        saturday: [long(60, "Long run")],
        ride_day: [long(90), easy(30, "Easy swim")],  # the red day: the ride, and a swim made easy
    }
    assert n.next_long_note(training, monday) == ""
    friday = n.day_targets(training, saturday - timedelta(days=1), 74)
    assert friday.band is n.REST and not friday.long_day and friday.reason == ""
    run = n.day_targets(training, saturday, 74)
    assert run.band is n.MODERATE and run.carbs_g == (370, 520) and not run.long_day and run.reason == ""
    ride = n.day_targets(training, ride_day, 74)
    assert ride.band is n.HIGH and ride.carbs_g == (440, 740) and not ride.long_day
    assert ride.during_g == (40, 90)
    alone = n.day_targets({ride_day: [long(90)]}, ride_day, 74)
    assert alone.band is n.MODERATE and alone.carbs_g == (370, 520)


def test_a_red_day_fuels_for_the_eased_sessions():
    """Readiness red: the day's hard sessions are made easy and re-planned; its targets follow what's planned now."""
    settings = race_settings()
    week = season(settings)[0]
    before = plan_week(settings, week)
    day = next(
        d for d in range(7) if any(p.day == d and p.session.endurance and p.session.hard for p in before.placements)
    )
    edits = WeekEdits()
    edits.changes += [
        adaptation._session_change(Rule.READINESS, ChangeKind.EASIER, p, "Readiness is red.")
        for p in before.placements
        if p.day == day and p.session.endurance and p.session.hard
    ]
    after = plan_week(settings, week, edits)
    on = week.start + timedelta(days=day)
    training = n.training_by_day([after])
    assert not any(t.intensity is Intensity.HARD and t.sport != "strength" for t in training[on])
    targets = n.day_targets(training, on, 74)
    assert targets.band is n.carb_band(training[on])
    assert targets.long_day == any(n.raises_carbs(t) for t in training[on])


def test_the_long_session_threshold():
    saturday = date(2027, 2, 20)
    for minutes, raises in ((n.LONG_DAY_MIN_MINUTES - 1, False), (n.LONG_DAY_MIN_MINUTES, True)):
        training = {saturday: [long(minutes)]}
        assert not n.day_targets(training, saturday - timedelta(days=1), 74).long_day
        assert n.day_targets(training, saturday, 74).long_day is raises
    brick = n.Training("Brick", "brick", 75, Intensity.MODERATE, long=True)
    assert not n.day_targets({saturday: [brick]}, saturday, 74).long_day


# During sessions


def test_fuelling_by_session_length():
    short = n.session_fuelling(45)
    assert short.carbs_per_hour_g is None and short.summary == "Under 1 h: water is enough" and not short.card
    mid = n.session_fuelling(100)
    assert mid.carbs_per_hour_g == (30, 60) and mid.carbs_total_g == (50, 100) and mid.card
    assert mid.fluid_ml_per_hour == (400, 800) and not mid.personal_fluid
    assert mid.detail == (
        "30–60 g carbohydrate an hour, 50–100 g in all. Start in the first 20 minutes and drink about 400–800 ml "
        "an hour."
    )
    ride = n.session_fuelling(180)
    assert ride.carbs_per_hour_g == (60, 90) and ride.carbs_total_g == (180, 270)
    assert "glucose and fructose" in ride.detail


def test_a_sweat_test_sets_a_personal_fluid_range():
    settings = race_settings(sweat_test=SweatTest(before_kg=74.0, after_kg=73.0, drunk_ml=500, minutes=60))
    assert settings.sweat_test.litres_per_hour == pytest.approx(1.5)
    f = n.session_fuelling(120, 74, settings)
    # Up to the sweat rate; at least enough to keep the 2 h loss under 2% of 74 kg (1.48 L).
    assert f.fluid_ml_per_hour == (750, 1500) and f.personal_fluid
    assert "from your sweat test" in f.detail
    # A light sweater in a short session needs no minimum.
    light = race_settings(sweat_test=SweatTest(before_kg=74.0, after_kg=73.8, minutes=60))
    assert n.session_fuelling(60, 74, light).fluid_ml_per_hour == (0, 200)


def test_the_workout_note_sent_with_the_workout():
    assert n.workout_note(45) == "Fuel: water is enough. Drink about 400-800 ml an hour."
    assert n.workout_note(180) == (
        "Fuel: 60-90 g carbs an hour (180-270 g in all), from 20 min in. Drink about 400-800 ml an hour."
        " Sodium about 300-600 mg an hour."
    )


def test_sessions_over_2_hours_add_sodium():
    assert n.session_fuelling(100).sodium_mg_per_hour is None
    assert n.session_fuelling(120).sodium == ""
    brick = n.session_fuelling(340)
    assert brick.sodium_mg_per_hour == (300, 600)
    salt = "Take about 300–600 mg of sodium an hour, from drinks or salt tabs; more if you're a salty sweater."
    assert brick.detail.endswith(f"glucose and fructose mix. {salt}")
    # Today's fuel box keeps its designed two lines; the session page's card has the sodium.
    assert "sodium" not in brick.advice


# Weight


def test_the_weight_trend_is_a_7_day_average_unless_macrofactor_sends_one():
    d0 = date(2027, 2, 1)
    rows = [
        hi.NutritionDay("health-auto-export", d0, weight_kg=74.0),
        hi.NutritionDay("health-auto-export", d0 + timedelta(days=2), weight_kg=75.0),
        hi.NutritionDay("macrofactor", d0 + timedelta(days=3), trend_weight_kg=74.2),
    ]
    trend = n.weight_trend(rows)
    assert trend[d0] == 74.0 and trend[d0 + timedelta(days=1)] == 74.0
    assert trend[d0 + timedelta(days=2)] == 74.5
    assert trend[d0 + timedelta(days=3)] == 74.2
    assert d0 + timedelta(days=4) not in trend  # nothing after the last reading


def test_the_weight_for_targets_falls_back_to_settings():
    settings = race_settings(body_weight_kg=70)
    assert n.current_weight({}, settings, TODAY) == 70
    assert n.current_weight({TODAY - timedelta(days=20): 72.0}, settings, TODAY) == 70
    assert n.current_weight({TODAY - timedelta(days=3): 72.04}, settings, TODAY) == 72.0
    assert n.current_weight({}, race_settings(), TODAY) is None


def test_fast_weight_loss_needs_two_weeks_over_1_percent():
    end = TODAY
    steady = {end - timedelta(days=14): 75.0, end - timedelta(days=7): 74.5, end: 74.2}
    assert n.fast_loss(steady, end) is None
    fast = {end - timedelta(days=14): 76.0, end - timedelta(days=7): 75.0, end: 74.0}
    assert n.fast_loss(fast, end) == (76.0, 74.0)
    one_week = {end - timedelta(days=14): 76.0, end - timedelta(days=7): 75.9, end: 74.0}
    assert n.fast_loss(one_week, end) is None


# Energy


def test_resting_estimate():
    assert n.resting_estimate(74, None) == pytest.approx(24 * 74 * 1.3)
    assert n.resting_estimate(74, 15) == pytest.approx((500 + 22 * 74 * 0.85) * 1.3)


def test_energy_balance_prefers_macrofactors_expenditure():
    settings = race_settings(body_weight_kg=74)
    day = TODAY - timedelta(days=1)
    rows = [
        hi.NutritionDay("macrofactor", day, calories_kcal=2500, expenditure_kcal=3000),
        hi.NutritionDay("health-auto-export", day - timedelta(days=1), calories_kcal=2300),
        hi.NutritionDay("health-auto-export", day - timedelta(days=2), carbohydrate_g=300),  # no calories
    ]
    energy = n.energy_days(rows, {day - timedelta(days=1): 600}, {}, settings)
    assert energy[day].expenditure == 3000 and energy[day].from_source and energy[day].low is False
    estimated = energy[day - timedelta(days=1)]
    assert not estimated.from_source and estimated.expenditure == pytest.approx(24 * 74 * 1.3 + 600)
    assert estimated.balance < -500 and estimated.low
    assert day - timedelta(days=2) not in energy


def test_energy_availability_needs_body_fat():
    day = TODAY - timedelta(days=1)
    energy = {day: n.EnergyDay(day, 2400, 3200, False, 900)}
    assert n.energy_availability(energy, 74, race_settings(), day) is None
    ea = n.energy_availability(energy, 74, race_settings(body_fat_percent=15), day)
    assert ea == pytest.approx(1500 / (74 * 0.85))


def test_training_calories_count_on_the_athletes_local_day():
    settings = race_settings(timezone="America/Toronto")
    late = Activity("garmin", "1", "run", "running", None, datetime(2027, 2, 16, 2, 0, tzinfo=UTC), 3600, calories=700)
    assert n.training_kcal_by_day([late], settings) == {date(2027, 2, 15): 700}


# The page


def four_weeks(low_days: set[int]) -> dict[date, dict]:
    """28 synthetic days before TODAY; ``low_days`` are days ago that are well under."""
    rows = {}
    for ago in range(1, 29):
        day = TODAY - timedelta(days=ago)
        rows[day] = {
            "calories_kcal": 2200 if ago in low_days else 3000,
            "expenditure_kcal": 3000,
            "carbohydrate_g": 300 + 10 * (ago % 5),
            "protein_g": 135,
            "fat_g": 90,
            "weight_kg": 74.6 - 0.02 * (28 - ago) if ago % 2 else None,
        }
    return rows


# Under-fuelling on the days logged, and stale intake


def _export_ending(last: date, under_days: int) -> dict[date, dict]:
    """A MacroFactor export of 8 weeks ending ``last``, its last ``under_days`` days about 1,000 kcal under."""
    rows = {}
    for ago in range(56):
        day = last - timedelta(days=ago)
        rows[day] = {
            "calories_kcal": 2000 if ago < under_days else 3000,
            "expenditure_kcal": 3000,
            "carbohydrate_g": 270,
            "protein_g": 130,
            "fat_g": 80,
            "weight_kg": 74.0,
        }
    return rows


def test_a_range_with_both_ends_the_same_prints_one_number():
    assert n.span((700, 740)) == "700–740"
    assert n.span((740, 740)) == "740"
    assert n.span((5.0, 5.0), "%g") == "5"
    assert n.span((400, 400), sep="-") == "400"
    flat = n.SessionFuelling(120, (60, 60), (120, 120), (500, 500), True)
    assert flat.headline == "60 g carbohydrate an hour, 120 g in all."
    assert "drink about 500 ml an hour" in flat.detail and "–" not in flat.detail
    assert flat.advice.endswith("about 500 ml an hour, from your sweat test.")


def test_a_weigh_in_far_from_the_others_is_left_out_of_the_average():
    d0 = date(2027, 2, 1)
    # Pounds entered as kilograms on one day, among real readings.
    weights = [70.0, 70.4, 154.0, 70.2]
    rows = [hi.NutritionDay("health-auto-export", d0 + timedelta(days=i), weight_kg=w) for i, w in enumerate(weights)]
    trend = n.weight_trend(rows)
    assert trend[d0 + timedelta(days=3)] == pytest.approx(70.2)
    # Two readings alone have no median to judge by: both count.
    assert trend[d0 + timedelta(days=1)] == pytest.approx(70.2)


def test_the_weight_for_targets_is_never_outside_settings_range():
    settings = race_settings(body_weight_kg=70)
    assert n.current_weight({TODAY - timedelta(days=1): 4999.5}, settings, TODAY) == 70
    assert n.current_weight({TODAY - timedelta(days=2): 61.0, TODAY - timedelta(days=1): 0.0}, settings, TODAY) == 61


def test_a_future_day_doesnt_hide_stale_intake():
    rows = [
        hi.NutritionDay("health-auto-export", TODAY - timedelta(days=20), calories_kcal=2400),
        hi.NutritionDay("health-auto-export", TODAY + timedelta(days=365), calories_kcal=2400),
    ]
    assert n.stale_since(rows, TODAY) == TODAY - timedelta(days=20)
