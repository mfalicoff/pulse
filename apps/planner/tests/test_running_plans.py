"""Running plans (`running.py`, docs/pulse/plans.md, "Running plans (catalogue)"): the seven templates, their weeks and
sessions, the progression rules (the week +10% at most, the long run +10% at most, every 4th week lighter, about
80/20), the run-walk plans, the long-run day, paces from a recent race, the goal time's realism check, the API's `run`
goal, and every hard rule on solved weeks. Synthetic data only."""

import json
from datetime import date, timedelta

import pytest
from race import race_settings
from rules import assert_hard_rules

from tri_planner.plan import Intensity, Phase, Sport, Week, season, sessions_for
from tri_planner.planner import plan_week
from tri_planner.planner_api import handle
from tri_planner.running import (
    BASE,
    BEST,
    FIRST,
    HALF,
    LONG_RAMP,
    MARATHON,
    RAMP,
    RETURN,
    START,
    TEMPLATES,
    effort_share,
    threshold_from,
)
from tri_planner.settings import Settings
from tri_planner.workouts import RUN_WALK, for_session

START_DAY = date(2027, 2, 1)


@pytest.fixture(autouse=True)
def _one_week(one_worker):
    one_worker(0)


def race_day(weeks: int) -> date:
    """The Sunday of a plan's ``weeks``-th week."""
    return START_DAY + timedelta(weeks=weeks - 1, days=6)


def run_settings(template: str, *, race: date | None = None, **plan) -> Settings:
    return race_settings(
        race_type=template,
        race_date=race,
        race_name="Invented Run" if race else "",
        plan_start=START_DAY,
        run_plan={"template": template, **plan},
        strength_sessions=0,
        activities=[],
    )


# One plan of each template, and a few of their inputs.
PLANS = {
    "start": lambda: run_settings(START.key, run_minutes=1),
    "first-5k-race": lambda: run_settings(FIRST.key, race=race_day(8), distance_km=5),
    "first-10k-open": lambda: run_settings(FIRST.key, distance_km=10),
    "pb-5k": lambda: run_settings(BEST.key, distance_km=5, end=race_day(10)),
    "pb-10k-race": lambda: run_settings(BEST.key, distance_km=10, race=race_day(12), days=5),
    "half": lambda: run_settings(HALF.key, race=race_day(14)),
    "half-3-runs": lambda: run_settings(HALF.key, race=race_day(12), days=3),
    "marathon": lambda: run_settings(MARATHON.key, race=race_day(18), weekly_km=60),
    "marathon-6-runs": lambda: run_settings(MARATHON.key, race=race_day(20), days=6),
    "base": lambda: run_settings(BASE.key, weekly_km=40, end=race_day(16)),
    "return-long-break": lambda: run_settings(RETURN.key, weeks_off=12),
    "return-short-break": lambda: run_settings(RETURN.key, weeks_off=1),
}


def runs(settings: Settings, week: Week):
    return [s for s in sessions_for(settings, week) if s.sport is Sport.RUN]


def test_the_catalogue_has_the_seven_templates():
    assert list(TEMPLATES) == [
        "start-running",
        "5k-10k",
        "personal-best",
        "half-marathon",
        "marathon",
        "base-building",
        "return-to-running",
    ]
    assert all(t.label and t.summary and t.goals for t in TEMPLATES.values())


@pytest.mark.parametrize("name", PLANS)
def test_every_run_has_a_workout_that_fills_it(name):
    settings = PLANS[name]()
    for week in season(settings):
        for s in runs(settings, week):
            w = for_session(s)
            assert w.total_seconds == s.minutes * 60, (week.index, s.name)


@pytest.mark.parametrize("name", PLANS)
def test_the_week_and_the_long_run_grow_10_percent_at_most(name):
    settings = PLANS[name]()
    weeks = season(settings)
    loading = [w for w in weeks if not (w.recovery or w.phase is Phase.TAPER or w.race_week)]
    for before, after in zip(loading, loading[1:], strict=False):
        # Each week's hours are rounded to 5 minutes.
        assert after.hours * 60 <= before.hours * 60 * (1 + RAMP) + 5, (before.index, after.index)
        if before.longest_run and after.longest_run:
            assert after.longest_run <= int(before.longest_run * (1 + LONG_RAMP)) or after.longest_run <= 30


@pytest.mark.parametrize("name", PLANS)
def test_the_long_run_is_the_weeks_and_the_taper_never_longer(name):
    settings = PLANS[name]()
    weeks = season(settings)
    longest = 0
    for week in weeks:
        long = [s for s in runs(settings, week) if s.long]
        assert len(long) <= 1
        if long and week.longest_run:
            assert long[0].minutes == week.longest_run
        if week.phase is Phase.TAPER and long:
            assert long[0].minutes <= longest
        elif long:
            longest = max(longest, long[0].minutes)


@pytest.mark.parametrize("name", ["first-5k-race", "pb-10k-race", "half", "marathon", "base"])
def test_every_4th_week_is_lighter(name):
    settings = PLANS[name]()
    weeks = [w for w in season(settings) if w.phase in (Phase.BASE, Phase.BUILD)]
    for w in weeks:
        if w.recovery:
            before = next(b for b in reversed(weeks[: weeks.index(w)]) if not b.recovery)
            assert w.hours < before.hours
    assert [w.index for w in weeks if w.recovery] == [i for i in range(3, len(weeks), 4)]


@pytest.mark.parametrize("name", PLANS)
def test_two_hard_sessions_at_most_and_none_in_a_lighter_week(name):
    settings = PLANS[name]()
    days = settings.run_plan.days or TEMPLATES[settings.run_plan.template].days
    for week in season(settings):
        hard = [s for s in runs(settings, week) if s.hard and not s.test]
        assert len(hard) <= (1 if days <= 3 else 2), week.index
        if week.recovery:
            assert hard == []


@pytest.mark.parametrize("name", PLANS)
def test_about_80_20_by_time(name):
    """Running at tempo or harder (zone 3 and up, race pace included) is at most a quarter of the plan's running."""
    settings = PLANS[name]()
    total = fast = 0
    for week in season(settings):
        for s in runs(settings, week):
            for step in for_session(s).steps:
                seconds = step.repeats * step.seconds
                total += step.total_seconds
                if step.target is not None and (step.target.low >= 3 or step.target.race):
                    fast += seconds
    assert fast / total <= 0.25, round(fast / total, 3)


def test_start_running_grows_from_run_walk_to_5_km_without_stopping():
    settings = PLANS["start"]()
    weeks = season(settings)
    assert len(weeks) == 10 and weeks[0].phase is Phase.PREP
    first = runs(settings, weeks[0])
    assert len(first) == 3 and {s.name for s in first} == {"Run-walk: 1 min run, 2 min walk"}
    ratios = [RUN_WALK.match(runs(settings, w)[0].name) for w in weeks]
    minutes = [int(m.group(1)) for m in ratios if m]
    assert minutes == sorted(minutes) and minutes[-1] < 15
    assert [s.name for s in runs(settings, weeks[-1])][0] == "Continuous 5 km run"
    assert not any(s.hard for w in weeks for s in runs(settings, w))


def test_return_to_running_by_the_weeks_off():
    long_break = PLANS["return-long-break"]()
    weeks = season(long_break)
    assert len(weeks) == 8
    assert runs(long_break, weeks[0])[0].name == "Run-walk: 2 min run, 2 min walk"
    assert runs(long_break, weeks[-1])[0].name == "Long run"
    short = PLANS["return-short-break"]()
    assert len(season(short)) == 4
    assert all(not RUN_WALK.match(s.name) for w in season(short) for s in runs(short, w))


def test_a_goal_without_a_race_ends_with_a_time_trial():
    settings = PLANS["pb-5k"]()
    last = season(settings)[-1]
    trial = [s for s in runs(settings, last) if s.test]
    assert not last.race_week and [s.name for s in trial] == ["5 km time trial"]
    first_10k = PLANS["first-10k-open"]()
    weeks = season(first_10k)
    assert len(weeks) == 10 and runs(first_10k, weeks[-1])[0].name == "10 km time trial"


def test_race_week_has_the_race_and_sharpening_before_it():
    settings = PLANS["half"]()
    weeks = season(settings)
    last = weeks[-1]
    assert last.race_week and last.phase is Phase.TAPER and weeks[-2].phase is Phase.TAPER
    names = [s.name for s in runs(settings, last)]
    assert names == ["Race-pace run", "Easy run with strides", "Short shakeout run"]
    marathon = season(PLANS["marathon"]())
    assert [w.phase for w in marathon[-3:]] == [Phase.TAPER] * 3


def test_test_weeks_measure_the_paces_every_4th_week():
    settings = PLANS["half"]()
    weeks = season(settings)
    tests = [w.index for w in weeks if w.test]
    assert tests[0] == 0  # no threshold pace yet
    assert all(weeks[i].recovery for i in tests[1:])
    assert all(any(s.test for s in runs(settings, weeks[i])) for i in tests)
    # With a threshold pace, the first week trains instead.
    known = PLANS["half"]().model_copy(update={"run_threshold_s_per_km": 290})
    assert not season(known)[0].test


def test_paces_from_a_recent_race():
    settings = run_settings(HALF.key, race=race_day(14), recent_race={"distance_km": 10, "seconds": 2880})
    assert threshold_from(settings) == 288
    assert effort_share(5) > effort_share(10) > effort_share(21.0975) > effort_share(42.195)
    # A threshold pace in Settings wins.
    assert threshold_from(settings.model_copy(update={"run_threshold_s_per_km": 300})) == 300


def test_more_runs_a_week_hold_more_running():
    three = season(run_settings(HALF.key, race=race_day(14), days=3))
    five = season(run_settings(HALF.key, race=race_day(14), days=5))
    assert max(w.hours for w in five) > max(w.hours for w in three)


def test_the_marathon_builds_to_the_peak_weekly_distance():
    settings = PLANS["marathon"]()  # 60 km a week at the default easy pace, 6:30 per km
    assert max(w.hours for w in season(settings)) == pytest.approx(60 * 390 / 3600, abs=0.1)


def test_a_running_template_needs_its_plan():
    with pytest.raises(ValueError):
        race_settings(race_type=HALF.key)
    with pytest.raises(ValueError):
        race_settings(race_type="70.3", run_plan={"template": HALF.key})


# --- Solved weeks --------------------------------------------------------------------------------------------------


@pytest.mark.parametrize("name", ["start", "pb-10k-race", "half", "marathon-6-runs"])
def test_hard_rules_on_solved_weeks(name):
    settings = PLANS[name]().model_copy(update={"strength_sessions": 2})
    weeks = season(settings)
    for week in weeks[:: max(len(weeks) // 4, 1)] + [weeks[-1]]:
        schedule = plan_week(settings, week)
        assert_hard_rules(settings, schedule)


def test_the_long_run_goes_on_its_day():
    for day in (2, 5, 6):
        settings = run_settings(HALF.key, race=race_day(14), long_run_day=day)
        week = season(settings)[5]
        schedule = plan_week(settings, week)
        long = [p for p in schedule.placements if p.session.long]
        assert [p.day for p in long] == [day], day


# --- The API -------------------------------------------------------------------------------------------------------


def post(path: str, body: dict) -> tuple[int, dict]:
    return handle("POST", path, json.dumps(body).encode())


def build(goal: dict, **settings) -> tuple[int, dict]:
    return post("/build-plan", {"today": "2027-02-01", "settings": settings, "goal": goal})


def goal(template: str, **fields) -> dict:
    return {"kind": "run", "template": template, "plan_start": "2027-02-01", **fields}


def test_build_plan_with_a_run_goal():
    status, out = build(goal(HALF.key, race_date="2027-05-02", goal_seconds=6300, long_run_day=5))
    assert status == 200
    assert len(out["weeks"]) == 13 and out["weeks"][-1]["race_week"]
    sessions = [s for w in out["weeks"] for s in w["sessions"]]
    assert {s["sport"] for s in sessions} <= {"run", "strength"}
    assert {s["day"] for s in sessions if s["long"]} == {5}
    assert out["goal_check"]["goal_seconds"] == 6300 and out["goal_check"]["verdict"] == "unknown"


def test_the_goal_time_is_checked_against_the_paces():
    fast = {"distance_km": 10, "seconds": 2400}  # 40:00 for 10 km
    status, out = build(goal(BEST.key, distance_km=10, end_date="2027-04-11", goal_seconds=2100, recent_race=fast))
    assert status == 200
    check = out["goal_check"]
    assert check["verdict"] == "out_of_reach"
    assert check["realistic_seconds"] > 2100
    status, out = build(goal(BEST.key, distance_km=10, end_date="2027-04-11", goal_seconds=2340, recent_race=fast))
    assert out["goal_check"]["verdict"] in ("realistic", "ahead")


@pytest.mark.parametrize(
    ("fields", "code"),
    [
        ({"template": MARATHON.key, "race_date": "2027-03-28"}, "invalid_goal"),  # 9 weeks
        ({"template": HALF.key}, "invalid_goal"),  # no race date
        ({"template": START.key, "race_date": "2027-04-04"}, "invalid_goal"),  # no races
        ({"template": BASE.key, "end_date": "2027-02-14"}, "invalid_goal"),  # 2 weeks
        ({"template": FIRST.key, "race_date": "2027-04-04", "end_date": "2027-04-04"}, "invalid_request"),
        ({"template": "ultra"}, "invalid_request"),
        ({"template": BASE.key, "days_per_week": 1}, "invalid_request"),
    ],
)
def test_goals_that_leave_no_plan_are_refused(fields, code):
    status, out = build(goal(**fields))
    assert status == 422 and out["code"] == code
    assert "2027" not in out["message"]


def test_finished_weeks_stay_and_the_weeks_after_ramp_on():
    g = goal(HALF.key, race_date="2027-05-02")
    _, first = build(g)
    done = [{"start": w["start"], "phase": w["phase"], "hours": w["hours"] + 0.5} for w in first["weeks"][:3]]
    status, again = post("/build-plan", {"today": "2027-02-22", "settings": {}, "goal": g, "finished_weeks": done})
    assert status == 200
    assert [w["hours"] for w in again["weeks"][:3]] == [d["hours"] for d in done]
    assert again["weeks"][0]["past"] and not again["weeks"][3]["past"]
    loading = again["weeks"][4]
    assert loading["hours"] * 60 <= done[2]["hours"] * 60 * (1 + RAMP) + 5
    assert all(w["longest_run"] for w in again["weeks"][:-1])


def test_an_open_ended_plan_is_planned_a_year_ahead():
    status, out = build(goal(BASE.key, weekly_km=35))
    assert status == 200 and len(out["weeks"]) == 52
    assert not any(w["race_week"] for w in out["weeks"])


def test_solve_week_with_a_running_plan():
    g = goal(MARATHON.key, race_date="2027-06-06", long_run_day=6, days_per_week=5)
    status, plan = build(g)
    assert status == 200
    week = {k: v for k, v in plan["weeks"][8].items() if k not in ("sessions", "past")}
    body = {
        "week_start": week["start"],
        "today": "2027-03-28",
        "now": "20:00",
        "settings": {},
        "plans": [{"plan_id": "run-plan", "name": "Invented Marathon", "goal": g, "week": week}],
    }
    status, out = post("/solve-week", body)
    assert status == 200, out
    placed = [p for p in out["placements"] if p["session"]["sport"] == "run"]
    assert len(placed) + len(out["dropped"]) == 5
    assert all(p["plan_id"] == "run-plan" for p in out["placements"])
    long = next(p for p in placed if p["session"]["long"])
    assert long["day"] == 6
    assert all(p["workout"]["steps"] for p in placed)


def test_adapt_with_a_running_plan():
    g = goal(HALF.key, race_date="2027-05-02")
    _, plan = build(g)
    week = {k: v for k, v in plan["weeks"][4].items() if k not in ("sessions", "past")}
    body = {
        "today": week["start"],
        "settings": {},
        "signals": {"readiness": [{"date": week["start"], "level": "red"}]},
        "weeks": [{"plan": {"plan_id": "p", "goal": g, "week": week}}],
    }
    status, out = post("/adapt", body)
    assert status == 200 and isinstance(out["changes"], list)


def test_an_easy_week_keeps_every_run_easy():
    settings = PLANS["half"]()
    for week in season(settings):
        if week.recovery:
            assert all(s.intensity is Intensity.EASY or s.test for s in runs(settings, week))
