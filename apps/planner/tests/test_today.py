"""The Today page and session details. All data here is synthetic."""

from datetime import UTC, date, datetime, time, timedelta

from forecasts import FREEZING_RAIN, forecast_json
from race import race_settings

from tri_planner import weather
from tri_planner.plan import monday_of, week_for
from tri_planner.service import week_schedule
from tri_planner.settings import (
    Location,
    TimeRange,
    Window,
    parse_clock,
)
from tri_planner.today import today_view

PLACE = Location(name="Testville", latitude=10.0, longitude=20.0)


def todays(store, today: date):
    week = week_for(store.settings(), monday_of(today))
    schedule = week_schedule(store, week, today)
    return week, [p for p in schedule.placements if p.day == today.weekday()]


def a_training_day(store, start: date) -> date:
    """The first day from ``start`` with at least one session."""
    day = start
    while not todays(store, day)[1]:
        day += timedelta(days=1)
    return day


def test_an_other_activity_shows_its_clock_time():
    from tri_planner.scheduler import FixedEvent, FixedKind
    from tri_planner.settings import ActivityIntensity, ActivityTime, OtherActivity
    from tri_planner.today import Result, event

    game = OtherActivity(
        id="game",
        name="Game",
        intensity=ActivityIntensity.HARD,
        minutes=90,
        times=[ActivityTime(weekday=1, start=time(19, 30)), ActivityTime(weekday=3, start=time(17))],
    )
    settings = race_settings(activities=[game])
    tuesday = FixedEvent(1, time(19, 30), 90, FixedKind.ACTIVITY, "Game", ActivityIntensity.HARD)
    thursday = FixedEvent(3, time(17), 90, FixedKind.ACTIVITY, "Game", ActivityIntensity.HARD)
    assert event(tuesday, Result(None), settings).times == "19:30–21:00"
    assert event(thursday, Result(None), settings).times == "17:00–18:30"
    assert event(thursday, Result(None)).start == "17:00"
    # Blocked time without a length shows no clock time.
    blocked = FixedEvent(2, time(7), 0, FixedKind.BLOCKED, "Blocked")
    assert event(blocked, Result(None)).times is None


def _window(name: str, start: str, end: str) -> Window:
    return Window(name=name, start=parse_clock(start), end=parse_clock(end))


def test_session_forecast_names_a_bad_condition():
    may = date(2027, 5, 10)
    settings = race_settings(location=PLACE)
    data = forecast_json(may, bad={(may, 6): FREEZING_RAIN})
    f = weather.parse_open_meteo(data, datetime.now(UTC), 10.0, 20.0)
    span = TimeRange(start=time(6, 15), end=time(7, 30))
    s = weather.session_forecast(settings, f, may, span, may)
    assert s.condition == "Freezing rain" and s.hours == "6:15–7:30" and s.days_out == 0
    # Named with its hours, as the week's day header does.
    assert s.warning == "Freezing rain forecast 6:00–7:00, 0 °C"
    assert s.line.startswith("Freezing rain forecast 6:00–7:00 · 0 °C, feels −4")
    assert ("Wind", "10 km/h") in s.rows
    assert s.icy and s.replan_note is None  # today: the evening re-plan has looked at it
    assert s.at(time(6, 15)) == "0 °C at 6:15, freezing rain forecast 6:00–7:00"
    # Only the session's own hours count: from 7:00 the freezing rain is over.
    later = weather.session_forecast(settings, f, may, TimeRange(start=time(7), end=time(8)), may)
    assert later.condition is None and later.warning is None and later.line.startswith("12 °C")
    assert not later.icy and later.at(time(7)) == "12 °C at 7:00, dry"
    assert weather.session_forecast(settings, None, may, span, may) is None


def test_a_bad_forecast_the_evening_replan_has_not_reached_says_when_it_will():
    monday = date(2027, 5, 10)
    friday = monday + timedelta(days=4)
    settings = race_settings(location=PLACE)
    data = forecast_json(monday, bad={(friday, 7): FREEZING_RAIN, (friday, 8): FREEZING_RAIN})
    f = weather.parse_open_meteo(data, datetime.now(UTC), 10.0, 20.0)
    span = TimeRange(start=time(8, 10), end=time(8, 50))
    s = weather.session_forecast(settings, f, friday, span, monday)
    assert s.warning == "Freezing rain forecast 8:00–9:00, 0 °C"
    # Friday is 4 days out: the evening re-plan first looks at it 3 days before, on Tuesday.
    assert s.replan_note == "Re-planned Tuesday evening if it holds."
    # Once the re-plan reaches the day, no note.
    assert weather.session_forecast(settings, f, friday, span, friday - timedelta(days=3)).replan_note is None
    # A fine day far out has nothing to re-plan.
    calm = weather.session_forecast(settings, f, friday, TimeRange(start=time(17), end=time(18)), monday)
    assert calm.replan_note is None and calm.warning is None


def test_snow_and_cold_rain_are_icy_but_cold_dry_air_and_rain_are_not():
    from forecasts import HEAVY_SNOW, RAIN

    may = date(2027, 5, 10)
    settings = race_settings(location=PLACE)
    data = forecast_json(
        may,
        bad={
            (may, 6): HEAVY_SNOW,
            (may, 7): {"temperature_2m": -1.0, "precipitation": 0.5, "weather_code": 61},
            (may, 8): {"temperature_2m": -5.0, "apparent_temperature": -9.0},
            (may, 9): RAIN,
        },
    )
    f = weather.parse_open_meteo(data, datetime.now(UTC), 10.0, 20.0)

    def at(hour: int):
        return weather.session_forecast(settings, f, may, TimeRange(start=time(hour), end=time(hour, 30)), may)

    assert at(6).icy and at(7).icy
    assert not at(8).icy and not at(9).icy
    assert at(9).at(time(9)) == "12 °C at 9:00, rain forecast 9:00–10:00"


def test_today_view_without_a_week(tmp_path):
    from tri_planner.store import Store

    store = Store(tmp_path / "v.db")
    view = today_view(store, date(2040, 1, 2))
    assert view["week"] is None and view["slots"] == []
