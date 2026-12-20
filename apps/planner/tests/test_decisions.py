"""Your call (MAZ-470, `decisions.py`): the planner never drops a session while a place exists, every cost of a rule set
to ask is a decision for the athlete, and the athlete's answer (keep, move, skip, free, accept all) is a week edit a
re-plan keeps, with Undo. Synthetic data only."""

from dataclasses import replace
from datetime import date, time

import pytest
from race import race_settings
from rules import assert_asks_the_athlete, assert_hard_rules
from test_hard_activity_day import TODAY, WEEK, athlete

from tri_planner import decisions, planner
from tri_planner.plan import Intensity, Session, Sport, season
from tri_planner.planner import plan_week
from tri_planner.scheduler import DROP, UNSAID, Pin, ScheduleRequest, drop_cost, solve
from tri_planner.settings import AskRules, Settings, Window, parse_clock


@pytest.fixture(autouse=True)
def _one_week(one_worker):
    """One worker and a fixed seed: of the equally good weeks, the same one every run (the tests read its decisions)."""
    one_worker(0)


def _with_request(settings: Settings, week, **kw):
    """The week planned, with the request its solve had."""
    seen: list[ScheduleRequest] = []
    real = planner.solve

    def spy(s, req, *a, **k):
        seen.append(req)
        return real(s, req, *a, **k)

    planner.solve = spy
    try:
        schedule = plan_week(settings, week, **kw)
    finally:
        planner.solve = real
    return schedule, seen[-1]


def test_dropping_costs_more_than_any_place():
    s = Session("x", Sport.RUN, "Easy run", 40, priority=5)
    req = ScheduleRequest(week_start=date(2027, 1, 4), sessions=[s], windows=race_settings().routine.week())
    assert drop_cost(req, s) == DROP + 5 > 50 * 20  # above the most every soft rule Settings allows could add up to


def test_every_week_of_the_default_season_asks_instead_of_deciding():
    settings = race_settings()
    previous = None
    asked = 0
    for week in season(settings):
        schedule, req = _with_request(settings, week, previous_week=previous)
        assert_hard_rules(settings, schedule)
        assert_asks_the_athlete(settings, req, schedule)
        asked += len(schedule.decisions)
        previous = schedule
    assert asked  # the test athlete's week has hockey: some trade-offs are the athlete's


def test_a_rule_set_to_automatic_doesnt_ask():
    settings = race_settings(ask=AskRules(**{name: False for name in AskRules.model_fields}))
    week = season(settings)[10]
    schedule, req = _with_request(settings, week)
    assert not [d for d in schedule.decisions if not d["dropped"]]
    assert_asks_the_athlete(settings, req, schedule)


def test_the_owner_week_asks_about_the_hard_days_and_never_drops_strength_silently():
    # The owner's week shape (synthetic, from the hard-activity-day tests): five strength sessions, a commute and a hard
    # game on Wednesday night.
    settings = athlete()
    week = next(x for x in season(settings) if x.start == WEEK)
    schedule, req = _with_request(settings, week, today=TODAY)
    assert_hard_rules(settings, schedule)
    assert_asks_the_athlete(settings, req, schedule)
    asked = {d["session"]: d for d in schedule.decisions}
    # Every strength session is in the week, or a decision says there's no place for it.
    for s in req.sessions:
        if s.sport is Sport.STRENGTH and s.id not in {p.session.id for p in schedule.placements}:
            assert asked[s.id]["dropped"], s.name
    # A hard session the day after the game, or hard days running, is a decision, not a quiet trade-off.
    hard_rules = {"hard_back_to_back", "hard_activity"}
    costs = {t for d in schedule.decisions for t in d["rules"]}
    hard_days = sorted({p.day for p in schedule.placements if p.session.endurance and p.session.hard} | {2})
    if any(b - a == 1 for a, b in zip(hard_days, hard_days[1:], strict=False)):
        assert costs & hard_rules, costs


def test_a_decision_offers_keep_up_to_three_moves_and_skip_each_with_its_cost():
    settings = race_settings()
    week = season(settings)[10]
    schedule, _ = _with_request(settings, week)
    d = next(decisions.from_dict(x) for x in schedule.decisions if not x["dropped"])
    kinds = [o.kind for o in d.options]
    assert kinds[0] == "keep" and kinds[-1] == "skip"
    moves = [o for o in d.options if o.kind == "move"]
    assert len(moves) <= decisions.MOVES and len({(o.weekday, o.window) for o in moves}) == len(moves)
    assert all(o.cost for o in d.options)
    assert d.options[0].level == "ask" and d.cost == d.options[0].cost
    # A move that keeps a cost that asks says so: "No trade-off" only where the session carries no cost.
    for o in moves:
        assert (o.level == "none") == (o.cost == "No trade-off")


def test_a_session_with_no_place_offers_to_free_what_was_kept_in_its_way():
    """Kept sessions that leave a session no place: the decision offers to free them."""
    morning = Window(name="Morning", start=parse_clock("7:00"), end=parse_clock("8:00"))
    settings = race_settings(strength_sessions=0)
    ride = Session("bike-1", Sport.BIKE, "Easy ride", 60, Intensity.EASY, priority=20)
    run = Session("run-1", Sport.RUN, "Easy run", 60, Intensity.EASY, priority=10)
    windows = [[] for _ in range(7)]
    windows[0] = [morning]
    pin = Pin(0, "Morning", time(7), None, True, ())
    req = ScheduleRequest(
        week_start=date(2027, 7, 5), sessions=[ride, run], windows=windows, kept={"bike-1": pin}, changeover=0
    )
    schedule = solve(settings, req)
    assert [s.id for s in schedule.dropped] == ["run-1"]
    found = decisions.find(settings, req, schedule)
    d = next(x for x in found if x.session == "run-1")
    assert d.dropped and [o.kind for o in d.options] == ["skip"]  # the ride can't move: nowhere else to go
    windows[1] = [morning]
    req = replace(req, windows=windows)
    schedule = solve(settings, replace(req, kept={"bike-1": pin, "run-1": Pin(1, "Morning", time(7), None, False, ())}))
    assert not schedule.dropped
    # With both kept on Monday's one hour, one has to go: freeing the other's keep makes room on Tuesday.
    req = replace(req, kept={"bike-1": pin, "run-1": Pin(0, "Morning", time(7), None, False, ())})
    schedule = solve(settings, req)
    dropped = schedule.dropped[0].id
    d = next(x for x in decisions.find(settings, req, schedule) if x.session == dropped)
    free = next(o for o in d.options if o.kind == "free")
    assert free.free


MONDAY = "2027-01-04"


@pytest.mark.parametrize("day", range(7))
def test_a_session_the_athlete_moved_is_kept_there_or_says_which_rule_stops_it(day):
    """#171: a draft move must be kept, or the week must say why, naming the rule; never dropped while a place exists.
    Each easy run pinned to each morning of a Base week."""
    settings = race_settings()
    week = season(settings)[10]
    base = plan_week(settings, week)
    run = next(p for p in base.placements if p.session.sport is Sport.RUN and not p.session.hard)
    pin = Pin(day, "Morning", time(6), None, False, ())
    schedule = plan_week(settings, week, last_solve=base, pinned={run.session.id: pin})
    placed = {p.session.id: p for p in schedule.placements}
    assert run.session.id in placed, "the moved run was dropped"
    p = placed[run.session.id]
    if (p.day, p.window) != pin.place:
        why = schedule.not_kept.get(run.session.id)
        assert why and why != UNSAID, why
