"""A sync that brings history while the plan is new measures the starting fitness again and re-plans
(service.remeasure_after_sync, run by every sync through service.adapt_after_sync). Synthetic data only."""

from datetime import date, timedelta

import pytest
from test_garmin import KEY, FakeGarmin, activity, box

from tri_planner import garmin
from tri_planner.plan import season
from tri_planner.service import ensure_solved, remeasure_after_sync
from tri_planner.settings import Settings
from tri_planner.store import Store

SETUP_DAY = date(2026, 11, 25)  # a Wednesday: the plan starts next Monday
MONDAY = date(2026, 11, 30)  # the plan's first Monday


def history(first_sync: date) -> list[dict]:
    """Eight weeks before ``first_sync`` of about 4 h a week: a swim, two rides and a run."""
    out = []
    for w in range(1, 9):
        monday = first_sync - timedelta(weeks=w)
        for i, (key, day, minutes) in enumerate(
            (("lap_swimming", 1, 45), ("road_biking", 3, 75), ("running", 5, 60), ("road_biking", 6, 60))
        ):
            out.append(activity(w * 10 + i, key, monday + timedelta(days=day), duration=minutes * 60.0))
    return out


@pytest.fixture
def clock():
    return [SETUP_DAY]


def first_sync(store: Store, clock, fake: FakeGarmin) -> None:
    garmin.save_key(store, box(), KEY)
    garmin.sync_job(store, box, lambda key: fake, lambda: clock[0]).run()


def tri_minutes(store: Store, monday: date) -> int:
    schedule = store.schedule(monday)
    assert schedule is not None
    return sum(p.minutes for p in schedule.placements if p.session.sport.value in ("swim", "bike", "run"))


WEEK_2 = MONDAY + timedelta(days=7)


def test_nothing_happens_before_the_setup(tmp_path):
    store = Store(tmp_path / "t.db")
    assert not remeasure_after_sync(store, MONDAY)
    assert not store.has_settings()


def set_up(store: Store) -> None:
    """A late start, 12 weeks before the race, with a range well above the athlete's recent training, set up with
    no data source."""
    store.save_settings(
        Settings(race_type="70.3", race_date=date(2027, 2, 21), plan_start=MONDAY, min_hours=10, max_hours=14)
    )
    store.mark_set_up()


@pytest.mark.parametrize("day", [SETUP_DAY, MONDAY, MONDAY + timedelta(days=4)], ids=["before", "monday", "friday"])
def test_a_first_sync_with_history_measures_the_start_and_re_plans(tmp_path, clock, day):
    store = Store(tmp_path / "t.db")
    set_up(store)
    unmeasured = season(store.settings())
    assert unmeasured[0].hours == 10  # the low end of the range: nothing measured
    ensure_solved(store, SETUP_DAY, through=MONDAY)  # the first week is solved
    before = tri_minutes(store, MONDAY)

    clock[0] = day
    first_sync(store, clock, FakeGarmin(history(day)))

    settings = store.settings()
    volume = settings.starting_volume
    assert volume is not None and volume.before == MONDAY
    # About 4 h of swim, bike and run.
    assert 4 <= volume.hours <= 6 and volume.run_hours
    assert season(settings)[0].hours < unmeasured[0].hours
    # The stored first week was solved again from the measured start.
    assert tri_minutes(store, MONDAY) < before
