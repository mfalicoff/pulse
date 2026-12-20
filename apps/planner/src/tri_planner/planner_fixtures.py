"""The planner contract's fixtures: `contracts/fixtures/planner/<endpoint>/<case>.json`, made by calling the headless
planner API (`planner_api.handle`) with invented requests.

Run from `apps/planner`: ``uv run python -m tri_planner.planner_fixtures`` writes every case;
``--check`` writes nothing and exits 1 when a file differs from what the planner answers now (the tests run it).

Every input is invented: a made-up race, default settings and made-up readiness, activities and forecasts. No clock,
no randomness, no network: "today" and "now" are in each request, and the solver runs deterministically.
"""

from __future__ import annotations

import json
import sys
from collections.abc import Callable
from pathlib import Path
from typing import Any

from .planner_api import handle
from .settings import Settings

ROOT = Path(__file__).resolve().parents[4]
FIXTURES = ROOT / "contracts" / "fixtures" / "planner"

GOAL = {
    "kind": "race",
    "race_type": "olympic",
    "race_name": "Lakeside Olympic",
    "race_date": "2027-06-20",
    "plan_start": "2027-02-01",
}
TODAY = "2027-02-01"
# Invented thresholds, for the goal time's realism check.
THRESHOLDS = {"ftp_w": 230, "run_threshold_s_per_km": 290, "swim_css_s_per_100m": 115}
# A running plan's goal: an invented half marathon with a goal time, a long-run day and a recent 10 km.
RUN_GOAL = {
    "kind": "run",
    "template": "half-marathon",
    "race_name": "Riverside Half",
    "race_date": "2027-05-02",
    "plan_start": "2027-02-01",
    "goal_seconds": 6300,
    "days_per_week": 4,
    "long_run_day": 5,
    "recent_race": {"distance_km": 10.0, "seconds": 2880},
}
# A secondary plan's goal, for the solve over several plans.
SECOND_GOAL = {
    "kind": "race",
    "race_type": "sprint",
    "race_name": "Harbour Sprint",
    "race_date": "2027-05-09",
    "plan_start": "2027-02-01",
}


def settings(**changes: Any) -> dict:
    """Default settings, with an invented time zone and any ``changes``."""
    return Settings.model_validate({**Settings().model_dump(), "timezone": "Europe/Lisbon", **changes}).model_dump(
        mode="json"
    )


def call(endpoint: str, body: dict) -> dict:
    """The planner's answer: the response body, or ``{"error": code}`` for a 422."""
    status, out = handle("POST", f"/{endpoint}", json.dumps(body).encode())
    if status == 422:
        return {"error": out["code"]}
    if status != 200:
        raise RuntimeError(f"{endpoint}: {status}")
    return out


def _plan(goal: dict | None = None, **changes: Any) -> dict:
    return call("build-plan", {"today": TODAY, "settings": settings(**changes), "goal": goal or GOAL})


def _week(plan: dict, index: int) -> dict:
    """A plan's week as `/solve-week` and `/adapt` take it: its targets without the sessions."""
    week = plan["weeks"][index]
    return {k: v for k, v in week.items() if k not in ("sessions", "past")}


def _week_plan(plan: dict, index: int) -> dict:
    return {"plan_id": "plan-1", "goal": GOAL, "week": _week(plan, index)}


def _solve(week: dict, **fields: Any) -> dict:
    return {
        "week_start": week["week"]["start"],
        "today": TODAY,
        "now": "00:00",
        "settings": settings(),
        "plans": [week],
        **fields,
    }


# --- Cases -------------------------------------------------------------------------------------------------------


def build_plan_cases() -> dict[str, tuple[str, dict]]:
    return {
        "olympic_from_february": (
            "An Olympic-distance race in June, planned from February with no history.",
            {"today": TODAY, "settings": settings(), "goal": GOAL},
        ),
        "late_start_from_measured_volume": (
            "A half-distance race ten weeks out, starting from measured recent training and a finished week.",
            {
                "today": "2027-04-12",
                "settings": settings(),
                "goal": {**GOAL, "race_type": "70.3", "race_name": "Coastal Half", "plan_start": "2027-04-05"},
                "finished_weeks": [{"start": "2027-04-05", "phase": "Base", "hours": 8.0}],
                "starting_volume": {"hours": 7.5, "weeks": 6, "run_hours": 2.0, "before": "2027-04-05"},
            },
        ),
        "goal_time_realistic": (
            "A goal time the invented thresholds can reach by race day: the realism check says realistic.",
            {"today": TODAY, "settings": settings(**THRESHOLDS), "goal": {**GOAL, "goal_seconds": 9400}},
        ),
        "goal_time_out_of_reach": (
            "A goal time faster than the weeks left can bring the invented thresholds: out of reach, with a "
            "realistic time.",
            {"today": TODAY, "settings": settings(**THRESHOLDS), "goal": {**GOAL, "goal_seconds": 8400}},
        ),
        "goal_time_without_thresholds": (
            "A goal time with no thresholds to judge it by: the check can't tell (unknown), every sport missing.",
            {"today": TODAY, "settings": settings(), "goal": {**GOAL, "goal_seconds": 9400}},
        ),
        "half_marathon_running_plan": (
            "A running plan from the catalogue: a half marathon in May with a goal time, four runs a week, the long "
            "run on Saturdays and paces from a recent 10 km.",
            {"today": TODAY, "settings": settings(), "goal": RUN_GOAL},
        ),
        "start_running_without_a_date": (
            "Start running, from a minute without stopping, three runs a week: run-walk weeks, then easy running, "
            "then 5 km without stopping.",
            {
                "today": TODAY,
                "settings": settings(),
                "goal": {"kind": "run", "template": "start-running", "plan_start": "2027-02-01", "run_minutes": 1},
            },
        ),
        "marathon_too_soon": (
            "A marathon eight weeks after the plan starts is under the template's 14 weeks: 422 invalid_goal.",
            {
                "today": TODAY,
                "settings": settings(),
                "goal": {"kind": "run", "template": "marathon", "race_date": "2027-03-28", "plan_start": "2027-02-01"},
            },
        ),
        "race_too_soon": (
            "A race two weeks after the plan starts is too soon for a plan: 422 invalid_goal.",
            {"today": TODAY, "settings": settings(), "goal": {**GOAL, "race_date": "2027-02-14"}},
        ),
    }


def solve_week_cases() -> dict[str, tuple[str, dict]]:
    plan = _plan()
    base = _week_plan(plan, 2)
    start = base["week"]["start"]
    first = call("solve-week", _solve(base))
    monday_sessions = [p for p in first["placements"] if p["day"] == 0]
    done = [
        {
            "id": f"activity-{i}",
            "sport": p["session"]["sport"],
            "date": start,
            "start": p["start"],
            "minutes": p["minutes"],
            "session_id": p["session"]["id"],
        }
        for i, p in enumerate(monday_sessions)
    ]
    wednesday = _day(start, 2)
    secondary = {
        "plan_id": "plan-2",
        "priority": "secondary",
        "name": "Harbour Sprint",
        "goal": SECOND_GOAL,
        "week": _week(_plan(SECOND_GOAL), 2),
    }
    moved = next(p for p in first["placements"] if p["session"]["sport"] == "swim")
    ride = next(p for p in first["placements"] if p["session"]["sport"] == "bike" and p["day"] >= 2)
    swim = next(p for p in first["placements"] if p["session"]["sport"] == "swim" and p["day"] not in (0, 1, 3))
    run_plan = _plan(RUN_GOAL)
    run_week = {"plan_id": "plan-run", "name": "Riverside Half", "goal": RUN_GOAL, "week": _week(run_plan, 5)}
    return {
        "running_plan_week": (
            "A Build week of the half marathon running plan: four runs, the long run on its Saturday, strength "
            "around them.",
            _solve(run_week, today=_day(run_week["week"]["start"], -1), now="20:00"),
        ),
        "week_not_started": (
            "A Base week solved the Monday before it starts, with no edits, forecast or history.",
            _solve(base, today=_day(start, -1), now="20:00"),
        ),
        "midweek_after_done_monday": (
            "Tuesday at noon: Monday's sessions done and kept where they were, the rest re-placed after now.",
            _solve(base, today=_day(start, 1), now="12:00", previous=first["placements"], done=done),
        ),
        "rain_wednesday": (
            "Heavy rain all Wednesday keeps outdoor rides and runs off it or indoors.",
            _solve(
                base,
                today=_day(start, -1),
                now="20:00",
                previous=first["placements"],
                forecast=[
                    {"date": wednesday, "hour": h, "rain_probability": 95, "precipitation_mm": 4.0, "wind_kmh": 20}
                    for h in range(0, 24)
                ],
            ),
        ),
        "red_readiness_today": (
            "Red readiness on Wednesday morning: no new training goes there, and a missed hard session isn't made up "
            "on it or the day after.",
            _solve(
                base,
                today=wednesday,
                now="07:00",
                previous=first["placements"],
                readiness=[{"date": wednesday, "level": "red"}],
            ),
        ),
        "draft_pin_kept": (
            "A swim the user dragged to Saturday at 9:00 in a draft stays there unless a hard rule stops it.",
            _solve(
                base,
                today=_day(start, -1),
                now="20:00",
                previous=first["placements"],
                pins=[
                    {
                        "session_id": moved["session"]["id"],
                        "day": 5,
                        "window": "Morning",
                        "start": "09:00",
                        "exact": True,
                    }
                ],
            ),
        ),
        "day_pin_kept": (
            "A swim the user moved to Thursday with no window or time: the solve puts it in Thursday's first window "
            "that keeps it, and a ride moved to a Sunday with no window this week isn't kept, saying why.",
            _solve(
                base,
                today=_day(start, 1),
                now="12:00",
                previous=first["placements"],
                edits={"windows": {"6": []}},
                pins=[
                    {"session_id": swim["session"]["id"], "day": 3},
                    {"session_id": ride["session"]["id"], "day": 6},
                ],
            ),
        ),
        "skipped_session": (
            "A session the user skipped this week (a skip in the edits' choices) isn't placed or dropped; the rest "
            "stay near where they were.",
            _solve(
                base,
                today=_day(start, 1),
                now="12:00",
                previous=first["placements"],
                edits={
                    "choices": [{"session": ride["session"]["id"], "action": "skip", "name": ride["session"]["name"]}]
                },
            ),
        ),
        "day_before_hard": (
            "The Sunday before held a hard, long session and leg strength: Monday takes no long session.",
            _solve(
                base,
                today=_day(start, -1),
                now="20:00",
                day_before={"hard": True, "strength": True, "legs": True, "long": True},
            ),
        ),
        "two_plans": (
            "Two active plans in one solve: the last six weeks' load sets the week's budget, the primary plan's "
            "sessions go first, and the secondary plan gives up what doesn't fit, each drop naming its plan.",
            _solve(
                base,
                today=_day(start, -1),
                now="20:00",
                plans=[base, secondary],
                recent_load=[{"date": _day(start, -d), "tss": 45.0} for d in range(42, 0, -1)],
            ),
        ),
        "one_plan_load_budget": (
            "One plan with the last six weeks' load: the week's load budget is reported, for the week's load against "
            "it, and the solve is the same as without it.",
            _solve(
                base,
                today=_day(start, -1),
                now="20:00",
                recent_load=[{"date": _day(start, -d), "tss": 45.0} for d in range(42, 0, -1)],
            ),
        ),
        "two_primary_plans": (
            "Two plans both primary: 422 invalid_request.",
            _solve(base, plans=[base, {**secondary, "priority": "primary"}]),
        ),
        "no_active_plan": (
            "No active plan: nothing to place.",
            _solve(base, plans=[]),
        ),
        "week_start_not_monday": (
            "A week_start that isn't a Monday: 422 invalid_request.",
            _solve(base, week_start=_day(start, 1)),
        ),
    }


def adapt_cases() -> dict[str, tuple[str, dict]]:
    plan = _plan()
    # Week 3 is a recovery week below week 2; week 5 is above week 4.
    this, nxt, rising = _week_plan(plan, 2), _week_plan(plan, 3), _week_plan(plan, 4)
    start = this["week"]["start"]
    solved = call("solve-week", _solve(this, today=_day(start, -1), now="20:00"))
    placements = solved["placements"]
    key_early = next(p for p in placements if p["session"]["key"] and p["day"] <= 2)
    missed_day = key_early["day"]
    today_hard = next(
        p for p in placements if p["session"]["intensity"] == "hard" and p["session"]["sport"] != "strength"
    )

    def week(**fields: Any) -> dict:
        return {"plan": this, "placements": placements, **fields}

    return {
        "missed_key_session": (
            "A key session missed (nothing synced, not logged) goes back into the open days of its week.",
            {
                "today": _day(start, missed_day + 1),
                "settings": settings(),
                "signals": {"readiness": []},
                "weeks": [
                    week(results=[{"session_id": key_early["session"]["id"], "status": "missed"}]),
                    {"plan": nxt},
                ],
            },
        ),
        "skipped_key_session": (
            "A key session the user logged as skipped goes back into the week, saying they skipped it.",
            {
                "today": _day(start, missed_day + 1),
                "settings": settings(),
                "signals": {"readiness": []},
                "weeks": [
                    week(results=[{"session_id": key_early["session"]["id"], "status": "missed", "logged": True}]),
                    {"plan": nxt},
                ],
            },
        ),
        "red_readiness_eases_today": (
            "Red readiness today makes today's hard sessions easy (a test is postponed instead).",
            {
                "today": _day(start, today_hard["day"]),
                "settings": settings(),
                "signals": {"readiness": [{"date": _day(start, today_hard["day"]), "level": "red"}]},
                "weeks": [week(), {"plan": nxt}],
            },
        ),
        "deep_fatigue_cuts_next_week": (
            "Form well under the floor cuts next week's hours.",
            {
                "today": _day(start, 3),
                "settings": settings(),
                "signals": {"readiness": [], "form": -42.5, "ramp": 2.0},
                "weeks": [week(), {"plan": nxt}],
            },
        ),
        "under_fuelling_raises_carbs": (
            "Well under expenditure on 4 of the last 7 days: next week (a recovery week, already lower) keeps its "
            "hours and raises its carbohydrate.",
            {
                "today": _day(start, 4),
                "settings": settings(),
                "signals": {
                    "readiness": [],
                    "form": -5.0,
                    "ramp": 3.0,
                    "fuelling": {
                        "last": _day(start, 3),
                        "logged": [_day(start, i) for i in range(-3, 4)],
                        "low": [_day(start, i) for i in (-2, 0, 1, 3)],
                    },
                },
                "weeks": [week(), {"plan": nxt}],
            },
        ),
        "fast_ramp_holds_next_week": (
            "Fitness up 9 in 7 days: next week, planned higher, holds at this week's hours.",
            {
                "today": _day(rising["week"]["start"], 4),
                "settings": settings(),
                "signals": {"readiness": [], "form": -12.0, "ramp": 9.0},
                "weeks": [{"plan": rising}, {"plan": _week_plan(plan, 5)}],
            },
        ),
        "nothing_to_change": (
            "Green readiness, normal form and nothing missed: no changes.",
            {
                "today": _day(start, 2),
                "settings": settings(),
                "signals": {"readiness": [{"date": _day(start, 2), "level": "green"}], "form": -8.0, "ramp": 3.0},
                "weeks": [week(), {"plan": nxt}],
            },
        ),
    }


def _day(monday: str, offset: int) -> str:
    from datetime import date, timedelta

    return (date.fromisoformat(monday) + timedelta(days=offset)).isoformat()


CASES: dict[str, Callable[[], dict[str, tuple[str, dict]]]] = {
    "build-plan": build_plan_cases,
    "solve-week": solve_week_cases,
    "adapt": adapt_cases,
}


def render(description: str, body: dict, output: dict) -> str:
    case = {"description": description, "input": body, "output": output}
    return json.dumps(case, indent=2, sort_keys=True, ensure_ascii=False) + "\n"


def files() -> dict[Path, str]:
    """Every fixture file and its content, as the planner answers now."""
    out: dict[Path, str] = {}
    for endpoint, cases in CASES.items():
        for name, (description, body) in cases().items():
            out[FIXTURES / endpoint / f"{name}.json"] = render(description, body, call(endpoint, body))
    return out


def stale(expected: dict[Path, str]) -> list[Path]:
    """The files that differ from ``expected``, or are missing, or are cases no longer made."""
    found = {p for p in FIXTURES.glob("*/*.json")}
    differ = [p for p, text in expected.items() if not p.is_file() or p.read_text(encoding="utf-8") != text]
    return sorted(differ + [p for p in found if p not in expected])


def main(argv: list[str]) -> int:
    expected = files()
    if "--check" in argv:
        for p in stale(expected):
            print(f"{p.relative_to(ROOT)} differs from what the planner answers now", file=sys.stderr)
        return 1 if stale(expected) else 0
    for p in FIXTURES.glob("*/*.json"):
        if p not in expected:
            p.unlink()
    for p, text in expected.items():
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(text, encoding="utf-8")
    print(f"Wrote {len(expected)} cases to {FIXTURES.relative_to(ROOT)}.")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
