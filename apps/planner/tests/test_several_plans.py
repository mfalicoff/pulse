"""Several plans in one weekly solve (`multi_plan`, docs/pulse/plans.md, "Several plans at once"): one solve over
every active plan's week, the primary plan's sessions first, a shared load budget, phases lined up, legs shared
between plans and conflicts said by plan. Every hard rule keeps passing. Synthetic data only."""

import json
from dataclasses import replace
from datetime import date, timedelta

import pytest
from rules import assert_hard_rules

from tri_planner import planner_fixtures
from tri_planner.multi_plan import (
    HOLD_SHARE,
    PRIMARY_FIRST,
    Budget,
    Combined,
    PlanPart,
    budget,
    combine,
    fit_budget,
    hold,
    report,
)
from tri_planner.plan import Intensity, Phase, Session, Sport, Week
from tri_planner.planner import plan_week
from tri_planner.planner_api import _parts, handle
from tri_planner.planner_details import Explainer
from tri_planner.scheduler import Pin, ScheduleRequest, across_plans, solve
from tri_planner.settings import Settings, Window, parse_clock

PRIMARY = planner_fixtures.GOAL
SECONDARY = {
    "kind": "race",
    "race_type": "sprint",
    "race_name": "Harbour Sprint",
    "race_date": "2027-05-09",
    "plan_start": "2027-02-01",
}


@pytest.fixture(autouse=True)
def _one_week(one_worker):
    one_worker(0)


def week_plan(goal: dict, index: int, plan_id: str, priority: str = "primary") -> dict:
    plan = planner_fixtures._plan(goal)
    return {"plan_id": plan_id, "priority": priority, "goal": goal, "week": planner_fixtures._week(plan, index)}


def parts(index: int) -> list[PlanPart]:
    from tri_planner.planner_api import WeekPlan

    plans = [
        WeekPlan.model_validate(week_plan(SECONDARY, index, "plan-2", "secondary")),
        WeekPlan.model_validate(week_plan(PRIMARY, index, "plan-1")),
    ]
    return _parts(Settings.model_validate(planner_fixtures.settings()), plans)


def test_one_solve_over_both_plans_keeps_every_hard_rule():
    found = parts(1)
    primary = found[0]
    assert (primary.plan_id, found[1].plan_id) == ("plan-1", "plan-2")  # the primary first, whatever the order sent
    combined = combine(found, None)
    schedule = plan_week(primary.settings, primary.week, sessions=combined.sessions, extra_fixed=combined.fixed)
    report(schedule, combined)
    assert_hard_rules(primary.settings, schedule)
    plans = {p.session.plan for p in schedule.placements}
    assert plans == {"", "plan-2"}
    assert all(p.session.id.startswith("plan-2/") for p in schedule.placements if p.session.plan)
    # The primary plan's sessions go first: when the week can't hold everything, a secondary plan gives up.
    assert schedule.dropped and all(s.plan == "plan-2" for s in schedule.dropped)
    assert any(t.startswith("Harbour Sprint gave up") for t in schedule.tradeoffs)
    # Hard days count every sport and every plan: one hard session a day.
    for day in range(7):
        assert sum(p.session.endurance and p.session.hard for p in schedule.placements if p.day == day) <= 1
        assert sum(p.session.long for p in schedule.placements if p.day == day) <= 1
    # The primary plan's sessions cost more to drop than any secondary one's.
    primary_ids = {s.id for s in combined.sessions if not s.plan}
    assert min(s.priority for s in combined.sessions if s.id in primary_ids) >= PRIMARY_FIRST


def test_the_api_names_each_placement_and_drop_by_its_plan():
    body = {
        "week_start": week_plan(PRIMARY, 1, "plan-1")["week"]["start"],
        "today": planner_fixtures.TODAY,
        "now": "00:00",
        "settings": planner_fixtures.settings(),
        "plans": [week_plan(SECONDARY, 1, "plan-2", "secondary"), week_plan(PRIMARY, 1, "plan-1")],
    }
    status, out = handle("POST", "/solve-week", json.dumps(body).encode())
    assert status == 200, out
    assert {p["plan_id"] for p in out["placements"]} == {"plan-1", "plan-2"}
    for p in out["placements"]:
        assert p["session"]["id"].startswith("plan-2/") == (p["plan_id"] == "plan-2")
    for d in out["dropped"]:
        assert d["plan_id"] == "plan-2" and d["reason"].startswith("Harbour Sprint gave this up. ")


def test_the_budget_from_the_weeks_before():
    week = Week(0, date(2027, 3, 1), Phase.BASE, 8.0, False, False)
    steady = {week.start - timedelta(d): 50.0 for d in range(1, 43)}
    found = budget(steady, week)
    assert found is not None and found.fitness == pytest.approx(50.0)
    # Acute:chronic at most 1.3 binds before the ramp (50 + 42 a day): 65 a day.
    assert found.tss == pytest.approx(7 * 65.0)
    # Too little load says nothing: no budget. Nor does a first week, nor days in the week itself.
    assert budget({d: 2.0 for d in steady}, week) is None
    assert budget({}, week) is None
    assert budget({week.start: 80.0}, week) is None
    # A first week of three days in the plan has three days' budget.
    assert budget(steady, replace(week, days=3)).tss == pytest.approx(3 * 65.0)


def _part(plan_id: str, name: str) -> PlanPart:
    week = Week(0, date(2027, 3, 1), Phase.BASE, 8.0, False, False)
    return PlanPart(plan_id, name, Settings(), week)


def test_a_short_budget_cuts_a_secondary_plans_easy_sessions_first():
    primary = [
        Session("run-1", Sport.RUN, "Long run", 90, key=True, long=True, priority=100 + PRIMARY_FIRST),
        Session("run-2", Sport.RUN, "Easy run", 45, priority=15 + PRIMARY_FIRST),
    ]
    secondary = [
        Session("b/bike-1", Sport.BIKE, "Intervals", 60, Intensity.HARD, key=True, priority=50),
        Session("b/bike-2", Sport.BIKE, "Endurance ride", 90, priority=25),
        Session("b/bike-3", Sport.BIKE, "Recovery ride", 60, priority=15),
    ]

    def combined() -> Combined:
        return Combined(
            primary=_part("a", "The run plan"),
            parts={"": _part("a", "The run plan"), "b": _part("b", "The bike plan")},
            sessions=primary + secondary,
        )

    # Short by a little: the lowest-priority easy ride is shortened, nothing is left out.
    c = combined()
    fit_budget(c, Budget(40.0, 270.0), fixed=0.0)
    after = {s.id: s for s in c.sessions}
    assert after["b/bike-3"].minutes < 60 and after["b/bike-2"].minutes == 90 and not c.given_up
    assert c.notes and "The bike plan shortened recovery ride" in c.notes[0]
    # Short by a lot: easy rides shortened to their shortest, then left out; the key session and the primary plan stay.
    c = combined()
    fit_budget(c, Budget(20.0, 150.0), fixed=0.0)
    kept = {s.id for s in c.sessions}
    assert {"run-1", "run-2", "b/bike-1"} <= kept
    assert c.given_up and all(s.plan == "b" and not s.key for s in c.given_up)
    assert all("load budget" in c.reasons[s.id] for s in c.given_up)
    # Within budget: nothing changes.
    c = combined()
    fit_budget(c, Budget(80.0, 2000.0), fixed=0.0)
    assert c.sessions == primary + secondary and not c.notes


def test_a_secondary_plan_holds_while_the_primary_recovers_or_tapers():
    sessions = [
        Session("b/bike-1", Sport.BIKE, "Intervals", 60, Intensity.HARD, key=True, priority=50),
        Session("b/bike-2", Sport.BIKE, "Endurance ride", 100, priority=25),
        Session("b/bike-3", Sport.BIKE, "Long ride", 180, key=True, long=True, priority=100),
        Session("b/run-1", Sport.RUN, "Run test", 50, Intensity.HARD, key=True, test=True, priority=60),
    ]
    recovery = {s.id: s for s in hold(sessions, peak=False)}
    assert recovery["b/bike-2"].minutes == round(100 * HOLD_SHARE)
    assert recovery["b/bike-1"] == sessions[0] and recovery["b/bike-3"] == sessions[2]
    taper = {s.id: s for s in hold(sessions, peak=True)}
    # It never peaks against the primary's race: nothing hard, no test, long sessions cut too.
    assert not any(s.hard or s.test for s in taper.values())
    assert taper["b/bike-3"].minutes < 180


def test_the_primary_plans_taper_holds_the_secondary_plan_in_one_solve():
    found = parts(1)
    primary = replace(found[0], week=replace(found[0].week, phase=Phase.TAPER))
    combined = combine([primary, found[1]], None)
    assert not any(s.hard or s.test for s in combined.sessions if s.plan)
    assert any("holds its volume" in n for n in combined.notes)


def test_the_budget_applies_in_one_solve_from_recent_load():
    found = parts(1)
    start = found[0].week.start
    recent = {start - timedelta(d): 40.0 for d in range(1, 43)}
    combined = combine(found, None, recent)
    unlimited = combine(found, None)
    assert len(combined.sessions) < len(unlimited.sessions) or combined.notes
    assert all(s.plan for s in combined.given_up)
    assert {s.id for s in unlimited.sessions if not s.plan} <= {s.id for s in combined.sessions}


# --- Legs shared between plans ----------------------------------------------------------------------------------

WEEK = date(2027, 7, 5)


def _w(name: str, start: str, end: str) -> Window:
    return Window(name=name, start=parse_clock(start), end=parse_clock(end))


WINDOWS = [[_w("Morning", "6:00", "9:00"), _w("Evening", "17:00", "21:00")] for _ in range(7)]
RIDE = Session("b/bike-1", Sport.BIKE, "VO2max intervals", 60, Intensity.HARD, key=True, priority=50)
KEY_RUN = Session("run-1", Sport.RUN, "Threshold run", 50, Intensity.HARD, key=True, priority=50 + PRIMARY_FIRST)


def _pin(day: int, window: str, at: str) -> Pin:
    return Pin(day, window, parse_clock(at), None, False, ())


def _req(sessions, kept) -> ScheduleRequest:
    return ScheduleRequest(week_start=WEEK, sessions=list(sessions), windows=WINDOWS, kept=kept, fixed=[], changeover=0)


def _tired(settings, req, schedule):
    ex = Explainer.for_schedule(settings, req, schedule)
    assert ex.cost == schedule.cost  # Planner details' total is CP-SAT's objective
    return [t for t in ex.base.terms if t.rule == "tired_legs"]


def test_a_hard_ride_of_one_plan_the_day_before_a_key_run_of_another_is_tired_legs():
    from race import race_settings

    settings = race_settings(strength_sessions=0)
    assert across_plans(RIDE, KEY_RUN) and not across_plans(KEY_RUN, KEY_RUN)
    kept = {RIDE.id: _pin(2, "Evening", "17:00"), KEY_RUN.id: _pin(3, "Evening", "17:00")}
    req = _req([RIDE, KEY_RUN], kept)
    schedule = solve(settings, req)
    found = _tired(settings, req, schedule)
    assert [t.cost for t in found] == [settings.penalties.tired_legs]
    assert "VO2max intervals" in found[0].words and "Threshold run" in found[0].words
    # The same two sessions of one plan: the triathlon's own balance, no tired legs.
    own = replace(RIDE, id="bike-1")
    req = _req([own, KEY_RUN], {own.id: kept[RIDE.id], KEY_RUN.id: kept[KEY_RUN.id]})
    assert not _tired(settings, req, solve(settings, req))
    # Free to place them, the planner keeps the hard ride off the day before the key run.
    req = _req([RIDE, KEY_RUN], {})
    schedule = solve(settings, req)
    assert not _tired(settings, req, schedule)
    days = {p.session.id: p.day for p in schedule.placements}
    assert days[RIDE.id] != days[KEY_RUN.id] - 1
