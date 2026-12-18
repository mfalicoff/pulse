"""Days away from home for one week: the day editor's Away section, the week after, and no commute while away
(synthetic data only)."""

from datetime import time

from rules import assert_hard_rules
from test_commute import MONDAY as MONDAY_DATE
from test_commute import design_settings

from tri_planner.plan import Intensity, Session, Sport, season
from tri_planner.planner import BODY_WEIGHT, Away, AwayThing, WeekEdits, away_swaps, plan_week, week_windows
from tri_planner.scheduler import ScheduleRequest, solve
from tri_planner.settings import Window

MONDAY = "2027-01-11"


def test_no_commute_on_a_day_away():
    settings = design_settings()
    week = season(settings)[3]
    home = plan_week(settings, week, WeekEdits())
    commuted = {p.day for p in home.placements if p.legs}
    assert commuted
    day = min(commuted)
    edits = WeekEdits(away=[Away(days=[day], there=[AwayThing.RUN_OUTDOORS])])
    away = plan_week(settings, week, edits)
    assert not [p for p in away.placements if p.legs and p.day == day]


HOTEL = [Window(name="Hotel", start=time(6), end=time(7))]


def away_week(*there: AwayThing, days=(2, 3, 4), **extra) -> WeekEdits:
    return WeekEdits(away=[Away(days=list(days), there=list(there))], windows={d: HOTEL for d in days}, **extra)


def test_days_away_take_only_what_is_there_and_keep_every_hard_rule():
    settings = design_settings()
    for week in season(settings)[2:20:3]:
        home = plan_week(settings, week, WeekEdits())
        edits = away_week(AwayThing.RUN_OUTDOORS, AwayThing.TREADMILL)
        schedule = plan_week(settings, week, edits, last_solve=home)
        assert_hard_rules(settings, schedule, windows=week_windows(settings, edits), away=edits.away_map())
        there = [p for p in schedule.placements if p.day in (2, 3, 4)]
        assert all(p.window == "Hotel" and p.away for p in there)
        assert not [p for p in there if p.session.sport in (Sport.SWIM, Sport.BIKE, Sport.BRICK)]
        assert all(p.session.swapped_from for p in there if p.session.sport is Sport.STRENGTH)


def test_a_pool_session_moves_home_and_gym_strength_becomes_body_weight():
    settings = design_settings()
    edits = away_week(AwayThing.RUN_OUTDOORS, AwayThing.TREADMILL)
    # A week with a swim on the days away (which weeks have one depends on how the planner arranges them).
    for week in season(settings)[12:]:
        home = plan_week(settings, week, WeekEdits())
        was_away = {p.session.id for p in home.placements if p.day in (2, 3, 4) and p.session.sport is Sport.SWIM}
        if was_away:
            break
    assert was_away
    schedule = plan_week(settings, week, edits, last_solve=home)
    for p in schedule.placements:
        if p.session.id in was_away:
            assert p.day not in (2, 3, 4) and p.mark == "Moved" and p.mark_from.startswith("was ")
    body = [p for p in schedule.placements if p.session.name == BODY_WEIGHT]
    assert body and all(p.mark == "Swapped" and p.mark_from.startswith("was gym, ") for p in body)
    assert all(p.minutes < s.minutes for p in body for s in home_sessions(home, p.session.id))


def home_sessions(schedule, sid):
    return [p.session for p in schedule.placements if p.session.id == sid]


def test_a_ride_becomes_a_run_where_there_is_no_bike():
    settings = design_settings()
    session = Session("bike-9", Sport.BIKE, "Cadence and recovery", 60, Intensity.EASY, priority=20)
    swaps = away_swaps([session], away_week(AwayThing.RUN_OUTDOORS))
    run = swaps["bike-9"]
    assert (run.sport, run.name, run.minutes, run.swapped_from) == (
        Sport.RUN,
        "Easy run",
        45,
        "cadence and recovery, 60 min",
    )
    hard = Session("bike-8", Sport.BIKE, "Sweet-spot intervals", 75, Intensity.HARD, key=True)
    assert "bike-8" not in away_swaps([hard], away_week(AwayThing.RUN_OUTDOORS))
    # Put back as it was (Undo): no swap.
    assert not away_swaps([session], away_week(AwayThing.RUN_OUTDOORS, unswapped=["bike-9"]))
    # The solver picks the run on a day away when no day at home has room for the ride.
    req = ScheduleRequest(
        MONDAY_DATE,
        [session],
        windows=[[] if d != 3 else HOTEL for d in range(7)],
        away={3: frozenset({"run_outdoors"})},
        swaps=swaps,
    )
    placed = solve(settings, req).placements
    assert [(p.day, p.session.name, p.minutes, p.indoor) for p in placed] == [(3, "Easy run", 45, False)]


def test_nothing_there_means_no_training():
    settings = design_settings()
    week = season(settings)[12]
    edits = away_week()
    schedule = plan_week(settings, week, edits)
    assert not [p for p in schedule.placements if p.day in (2, 3, 4)]
    assert_hard_rules(settings, schedule, windows=week_windows(settings, edits), away=edits.away_map())


def test_a_pool_where_you_are_takes_a_swim_at_any_time_of_the_window():
    settings = design_settings()
    session = Session("swim-9", Sport.SWIM, "Endurance swim", 45, Intensity.EASY)
    late = [Window(name="Hotel", start=time(21), end=time(22))]  # the home pool is closed then
    req = ScheduleRequest(
        MONDAY_DATE, [session], windows=[[] if d != 3 else late for d in range(7)], away={3: frozenset({"pool"})}
    )
    assert [(p.day, p.start) for p in solve(settings, req).placements] == [(3, time(21))]


# Other activities on days away (the usual ones happen at home)


def game_on(schedule, day: int) -> bool:
    return any(f.label == "Hockey game" and f.day == day for f in schedule.fixed)
