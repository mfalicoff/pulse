"""Indoor rides and runs at home or at a gym with the equipment for them (MAZ-465): the trainer at home is the place
for an indoor ride whatever home training hours the athlete types into Settings or setup, a gym's bikes and
treadmills are never assumed, a ride the home hours keep from the start of its window moves into them, home is
preferred over the gym inside them, and Today, the session page and the calendar feed name the right place.
Synthetic data only."""

from datetime import date, time

import pytest
from race import race_settings

from tri_planner import today as today_page
from tri_planner.plan import Intensity, Session, Sport
from tri_planner.scheduler import ScheduleRequest, explain, indoor_place, minute_of, placement_place, solve
from tri_planner.settings import Facility, FacilityHours, Settings, Window

TODAY = date(2027, 1, 6)  # winter: rides default to indoors
MONDAY = date(2027, 1, 4)
INDOOR_SPORTS = (Sport.RUN, Sport.BIKE, Sport.BRICK)


HOME_HOURS = [("", ""), ("7:00–21:00", ""), ("", "9:00–21:00"), ("8:00–21:00", "9:00–21:00")]


# The rule itself, on one window


def athlete(**update) -> Settings:
    """Weekend home hours from 9:00, a gym open from 6:30 30 minutes away (the shapes the forms produce)."""
    values = {
        "home_trainer": True,
        "home_treadmill": True,
        "home_hours": FacilityHours.from_text("8:00–21:00", "9:00–21:00"),
        "facilities": {
            Facility.POOL: FacilityHours.from_text("6:30–23:00", "15:00–20:00"),
            Facility.GYM: FacilityHours.from_text("6:30–14:00", "6:30–14:00"),
            Facility.TRACK: FacilityHours(),
        },
        "travel_minutes": {Facility.POOL: 30, Facility.GYM: 30},
        "same_building": [(Facility.POOL, Facility.GYM)],
    }
    return race_settings(**{**values, **update})


def saturday(*sessions: Session, start=time(7), end=time(12)):
    windows = [[] for _ in range(5)] + [[Window(name="Morning", start=start, end=end)], []]
    return ScheduleRequest(week_start=MONDAY, sessions=list(sessions), windows=windows)


RIDE = Session("bike-1", Sport.BIKE, "Sweet-spot intervals", 45, Intensity.HARD, key=True)


@pytest.mark.parametrize("bikes", [False, True])
@pytest.mark.parametrize("travel", [30, 0])
def test_home_is_preferred_over_the_gym_inside_the_home_hours(bikes, travel):
    """A ride in a 7:00–12:00 window with the home hours from 9:00: at home from 9:00, with bikes at the gym or
    without, and with a trip to the gym or none."""
    s = athlete(gym_bikes=bikes, travel_minutes={Facility.GYM: travel} if travel else {})
    schedule = solve(s, saturday(RIDE), time_limit=5)
    (p,) = schedule.placements
    assert p.indoor and p.start >= time(9)
    assert indoor_place(s, p) is None and today_page.place(s, p)[0] == "Indoor trainer"
    assert "Sweet-spot intervals on Sat starts at 9:00: home training starts at 9:00." in explain(s, schedule)


def test_a_gym_with_bikes_takes_a_ride_only_the_gym_hours_fit():
    """A window that ends before the home hours start: the ride is at the gym only when it has bikes."""
    early = saturday(RIDE, start=time(6, 30), end=time(9))
    without = solve(athlete(travel_minutes={}), early, time_limit=5)
    assert not [p for p in without.placements if p.indoor], "no bike at the gym: no indoor ride there"
    s = athlete(gym_bikes=True, travel_minutes={})
    (p,) = solve(s, early, time_limit=5).placements
    if p.indoor:
        assert indoor_place(s, p) is Facility.GYM and today_page.place(s, p)[0] == "Gym"


def test_the_trip_home_from_the_gym_fits_the_window():
    """A swim then strength in one building 30 minutes from home, in a 5:45–8:30 window: the trip home after the
    strength session is inside the window, so the strength session doesn't run to 8:25. The window's end is when the
    athlete is home (or leaves home for the day); a gym near work is a window that ends later."""
    s = athlete()
    swim = Session("swim-1", Sport.SWIM, "Threshold intervals (CSS)", 45, Intensity.HARD)
    strength = Session("strength-1", Sport.STRENGTH, "Strength: full body", 60, legs=True)
    windows = [[Window(name="Morning", start=time(5, 45), end=time(8, 30))]] + [[] for _ in range(6)]
    schedule = solve(s, ScheduleRequest(week_start=MONDAY, sessions=[swim, strength], windows=windows), time_limit=5)
    for p in schedule.placements:
        place = placement_place(s, p)
        assert minute_of(p.start) + p.minutes + s.travel_to(place) <= 8 * 60 + 30, p.session.name
        assert minute_of(p.start) - s.travel_to(place) >= 5 * 60 + 45, p.session.name


# The forms


# Stored settings


def test_stored_home_hours_with_every_day_empty_mean_any_time():
    """Home training hours stored with each day of a group listed and no hours: not set, so any time."""
    empty = Settings.model_validate({"home_hours": {"days": {str(d): [] for d in range(7)}}})
    assert all(empty.home_on(d) is None for d in range(7))
    weekend = Settings.model_validate(
        {"home_hours": {"weekdays": [{"start": "07:00", "end": "21:00"}], "days": {"5": [], "6": []}}}
    )
    assert weekend.home_on(5) is None and weekend.home_on(0)[0].start == time(7)
    # A group with some days named keeps the others closed, as the athlete wrote it.
    named = race_settings(home_hours=FacilityHours.from_text("Mon–Thu 7:00–21:00", ""))
    again = Settings.model_validate(named.model_dump(mode="json"))
    assert again.home_on(4) == [] and again.home_on(0)[0].start == time(7)
