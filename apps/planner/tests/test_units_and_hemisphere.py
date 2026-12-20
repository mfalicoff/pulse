"""The outdoor riding months follow the hemisphere, and race distances and body weight follow the unit choice (made-up
places and figures only)."""

from race import race_settings

from tri_planner.races import HALF, OLYMPIC, format_km
from tri_planner.settings import (
    NORTH_RIDE_MONTHS,
    SOUTH_RIDE_MONTHS,
    Location,
    outdoor_months_for,
)

# The outdoor riding months


def test_the_default_months_follow_the_hemisphere():
    assert outdoor_months_for(None) == NORTH_RIDE_MONTHS == (5, 10)
    assert outdoor_months_for(Location(name="Southtown", latitude=-33.9, longitude=151.2)) == SOUTH_RIDE_MONTHS
    south = race_settings(outdoor_ride_months=SOUTH_RIDE_MONTHS)
    assert [m for m in range(1, 13) if south.ride_outdoors(m)] == [1, 2, 3, 4, 10, 11, 12]


# Race distances and body weight in the athlete's units


def test_race_distances_follow_miles():
    assert format_km(HALF.km) == "113 km" and format_km(HALF.km, miles=True) == "70 mi"
    assert HALF.summary_in(True) == "1.2 mi swim, 56 mi bike, 13.1 mi run."
    assert OLYMPIC.summary_in(False) == OLYMPIC.summary == "1.5 km swim, 40 km bike, 10 km run."
