"""Putting a session at a time, in 15-minute steps (MAZ-473): each window's quarter hours with why the others can't
work, from a drag and from Move…; the time kept as a pin across re-plans, moved only for safety and saying so; and
the calendar feed at that time. Synthetic data only."""

import os
from datetime import date, time

import pytest
from race import race_settings

from tri_planner import draft as drafts
from tri_planner.plan import Intensity, Session, Sport
from tri_planner.scheduler import GRID, FixedEvent, FixedKind, Placement, Schedule, minute_of
from tri_planner.settings import Facility, FacilityHours, Window, format_clock, parse_clock

TODAY = date(2027, 1, 6)  # a Wednesday
MONDAY = "/week/2027-01-04"
WEEK = date(2027, 1, 4)


@pytest.fixture(autouse=True)
def _one_week(one_worker):
    """One worker and a fixed seed: of the solver's equally good weeks, the same one every run."""
    one_worker(int(os.environ.get("TRI_PLANNER_TEST_SEED", "0")))


def starts(target: dict) -> list[tuple[int, bool, str]]:
    """A drop target's quarter hours: (minute, ok, why not or what it means)."""
    return [(m, ok, text) for first, last, ok, text in target["times"] for m in range(first, last + 1, GRID)]


def clock(m: int) -> str:
    return format_clock(time(m // 60, m % 60))


def placed(schedule, sid):
    return next(p for p in schedule.placements if p.session.id == sid)


# The quarter hours of a window


def lift(sid: str = "strength-1") -> Session:
    return Session(sid, Sport.STRENGTH, "Strength: upper", 45, Intensity.EASY)


def test_each_quarter_hour_says_whether_it_can_work_and_why_not():
    settings = race_settings(
        activities=[], facilities={Facility.GYM: FacilityHours.from_text("17:45–21:00", "17:45–21:00")}
    )
    window = Window(name="Evening", start=time(17, 30), end=time(21, 0))
    busy = FixedEvent(2, time(19, 30), 60, FixedKind.BLOCKED, "Busy")
    schedule = Schedule(WEEK, [], [busy], [], [], 0, True)
    s = lift()
    p = Placement(s, 0, "Evening", time(18), 45, True, False)
    thing = drafts.Movable("s:strength-1", s.name, 0, p.start, 45, placement=p)
    found = {format_clock(c.start): c for c in drafts.times(settings, schedule, thing, 2, window, 10)}
    assert all(minute_of(parse_clock(t)) % GRID == 0 for t in found)
    assert list(found)[0] == "17:30" and list(found)[-1] == "20:15"
    # Before the gym opens, too close to the busy time with the changeover, during it, and after it.
    assert not found["17:30"].ok and found["17:30"].reason == "the gym is open 17:45–21:00"
    assert found["17:45"].ok and found["18:30"].ok
    assert (
        not found["18:45"].ok
        and "too close to the busy time (19:30–20:30): the 10 min changeover" in found["18:45"].reason
    )
    assert not found["19:30"].ok and found["19:30"].reason == "busy 19:30–20:30"
    assert not found["20:15"].ok and found["20:15"].reason == "busy 19:30–20:30"
    # A session the re-plan can move makes room, and says so.
    other = Placement(
        Session("swim-1", Sport.SWIM, "Endurance swim", 45, Intensity.EASY), 2, "Evening", time(18), 45, True, False
    )
    with_swim = Schedule(WEEK, [other], [busy], [], [], 0, True)
    found = {format_clock(c.start): c for c in drafts.times(settings, with_swim, thing, 2, window, 10)}
    assert found["18:00"].ok and found["18:00"].note == "the swim moves"
    # Unless it stays where it is (done, kept, or placed by the athlete): then it's refused.
    found = {format_clock(c.start): c for c in drafts.times(settings, with_swim, thing, 2, window, 10, held={"swim-1"})}
    assert not found["18:00"].ok and found["18:00"].reason == "the swim is 18:00–18:45"


def test_the_trip_to_the_gym_has_to_fit_the_window_too():
    settings = race_settings(activities=[], travel_minutes={Facility.GYM: 30})
    window = Window(name="Evening", start=time(17, 30), end=time(19, 30))
    s = lift()
    p = Placement(s, 0, "Evening", time(18), 45, True, False)
    thing = drafts.Movable("s:strength-1", s.name, 0, p.start, 45, placement=p)
    found = {
        format_clock(c.start): c
        for c in drafts.times(settings, Schedule(WEEK, [], [], [], [], 0, True), thing, 2, window, 10)
    }
    assert not found["17:45"].ok and found["17:45"].reason == "no room for the 30 min trip each way to the gym"
    assert found["18:00"].ok and found["18:15"].ok
    assert not found["18:30"].ok


# Placing at a time, from a drag and from Move…


# Kept as the athlete's choice, moved only for safety
