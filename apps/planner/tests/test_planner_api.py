"""The headless planner API (`planner_api.py`): the contract's endpoints, their errors, determinism, the fixtures and
the HTTP server."""

import json
import threading
import urllib.error
import urllib.request
from pathlib import Path

import pytest
import yaml
from jsonschema import Draft202012Validator

from tri_planner import planner_fixtures
from tri_planner.plan import season
from tri_planner.planner_api import handle, server
from tri_planner.planner_fixtures import FIXTURES, GOAL, ROOT, settings
from tri_planner.settings import Settings

SPEC = yaml.safe_load((ROOT / "contracts" / "planner.yaml").read_text(encoding="utf-8"))
SCHEMAS = {
    "solve-week": ("SolveWeekRequest", "SolveWeekResponse"),
    "build-plan": ("BuildPlanRequest", "BuildPlanResponse"),
    "adapt": ("AdaptRequest", "AdaptResponse"),
}


def validator(name: str) -> Draft202012Validator:
    return Draft202012Validator({"$ref": f"#/components/schemas/{name}", "components": SPEC["components"]})


def post(path: str, body) -> tuple[int, dict]:
    return handle("POST", path, json.dumps(body).encode())


@pytest.fixture(scope="module")
def plan() -> dict:
    status, out = post("/build-plan", {"today": "2027-02-01", "settings": settings(), "goal": GOAL})
    assert status == 200
    return out


def week_plan(plan: dict, index: int) -> dict:
    week = {k: v for k, v in plan["weeks"][index].items() if k not in ("sessions", "past")}
    return {"plan_id": "p", "goal": GOAL, "week": week}


def solve(plan: dict, index: int = 2, **fields) -> dict:
    wp = week_plan(plan, index)
    body = {
        "week_start": wp["week"]["start"],
        "today": "2027-02-01",
        "now": "00:00",
        "settings": settings(),
        "plans": [wp],
        **fields,
    }
    status, out = post("/solve-week", body)
    assert status == 200, out
    return out


# --- Endpoints ---------------------------------------------------------------------------------------------------


def test_healthz():
    assert handle("GET", "/healthz", b"") == (200, {"status": "ok"})


def test_unknown_path_and_method():
    assert handle("GET", "/nope", b"")[0] == 404
    assert handle("GET", "/solve-week", b"")[0] == 405
    assert handle("POST", "/healthz", b"")[0] == 405


def test_body_not_json():
    status, out = handle("POST", "/adapt", b"{not json")
    assert status == 422 and out["code"] == "invalid_request"


def test_invalid_fields_named_never_their_values():
    body = {"today": "2027-02-01", "settings": {"min_hours": 987.5}, "goal": GOAL}
    status, out = post("/build-plan", body)
    assert status == 422 and out["code"] == "invalid_request"
    assert "settings.min_hours" in out["message"]
    assert "987" not in out["message"]


def test_build_plan_weeks_from_the_goal(plan):
    weeks = plan["weeks"]
    assert weeks[0]["start"] == "2027-02-01"
    assert weeks[-1]["race_week"] and weeks[-1]["start"] == "2027-06-14"
    assert all(w["sessions"] for w in weeks)
    assert not weeks[0]["past"]


def test_build_plan_without_a_goal_time_has_no_goal_check(plan):
    assert plan["goal_check"] is None


@pytest.mark.parametrize(
    ("goal_seconds", "thresholds", "verdict"),
    [
        (9600, True, "ahead"),
        (9400, True, "realistic"),
        (8400, True, "out_of_reach"),
        (9400, False, "unknown"),
    ],
)
def test_build_plan_checks_the_goal_time(goal_seconds, thresholds, verdict):
    """The realism check of `races.goal_check`, in one word, with the whole race's estimates and each leg's."""
    extra = {"ftp_w": 230, "run_threshold_s_per_km": 290, "swim_css_s_per_100m": 115} if thresholds else {}
    status, out = post(
        "/build-plan",
        {"today": "2027-02-01", "settings": settings(**extra), "goal": {**GOAL, "goal_seconds": goal_seconds}},
    )
    assert status == 200
    check = out["goal_check"]
    assert check["verdict"] == verdict
    assert check["goal_seconds"] == goal_seconds == sum(leg["goal_seconds"] for leg in check["legs"])
    assert check["estimate_seconds"] == sum(leg["estimate_seconds"] for leg in check["legs"])
    assert check["reachable_seconds"] <= check["estimate_seconds"]
    assert check["weeks_left"] == sum(1 for w in out["weeks"] if w["start"] > "2027-02-01" and not w["race_week"])
    assert check["missing"] == ([] if thresholds else ["bike", "run", "swim"])
    assert (verdict == "out_of_reach") == any(leg["out_of_reach"] for leg in check["legs"])


def test_build_plan_goal_too_soon():
    status, out = post(
        "/build-plan", {"today": "2027-02-01", "settings": settings(), "goal": {**GOAL, "race_date": "2027-02-14"}}
    )
    assert status == 422 and out["code"] == "invalid_goal"


def test_settings_have_no_race_and_no_other_activities_by_default():
    """Nothing about one person's race or week is a default: a request that leaves them out plans around nothing."""
    s = Settings()
    assert (s.race_name, s.race_date, s.plan_start, s.activities) == ("", None, None, [])
    assert season(s) == []


def test_a_week_with_no_goal_and_no_race_in_settings_is_refused(plan):
    """Without the plan's goal, the race fields in settings stand; settings have none by default."""
    no_goal = {**week_plan(plan, 2), "goal": None}
    body = {"week_start": no_goal["week"]["start"], "today": "2027-02-01", "now": "00:00", "settings": settings()}
    status, out = post("/solve-week", {**body, "plans": [no_goal]})
    assert status == 422 and out["code"] == "invalid_goal"
    adapt = {"today": "2027-02-17", "settings": settings(), "signals": {"readiness": []}, "weeks": [{"plan": no_goal}]}
    status, out = post("/adapt", adapt)
    assert status == 422 and out["code"] == "invalid_goal"
    # The race in settings still stands without a goal.
    race = {k: GOAL[k] for k in ("race_type", "race_name", "race_date", "plan_start")}
    status, _ = post("/solve-week", {**body, "settings": settings(**race), "plans": [no_goal]})
    assert status == 200
    # No plan at all needs no race: an empty week.
    status, out = post("/solve-week", {**body, "plans": []})
    assert status == 200 and out["placements"] == []


def test_solve_week_places_the_weeks_sessions(plan):
    out = solve(plan)
    placed = {p["session"]["id"] for p in out["placements"]} | {d["session"]["id"] for d in out["dropped"]}
    assert placed == {s["id"] for s in plan["weeks"][2]["sessions"]}
    first = out["placements"][0]
    assert first["workout"]["steps"] and first["start"].count(":") == 1
    assert out["day_after"] is not None


def test_solve_week_is_deterministic(plan):
    assert solve(plan) == solve(plan)


def test_solve_week_keeps_what_is_done(plan):
    first = solve(plan)
    monday = [p for p in first["placements"] if p["day"] == 0]
    assert monday
    done = [
        {"id": f"a{i}", "sport": "run", "date": "2027-02-15", "start": p["start"], "minutes": 30, "session_id": sid}
        for i, p in enumerate(monday)
        for sid in [p["session"]["id"]]
    ]
    again = solve(plan, today="2027-02-16", now="12:00", previous=first["placements"], done=done)
    kept = {p["session"]["id"]: (p["day"], p["start"]) for p in again["placements"]}
    assert all(kept[p["session"]["id"]] == (0, p["start"]) for p in monday)
    # Nothing new before now on Tuesday: what is there before noon was there in the last solve.
    before = {(p["session"]["id"], p["day"], p["start"]) for p in first["placements"]}
    for p in again["placements"]:
        if p["day"] == 1 and p["start"] < "12:00":
            assert (p["session"]["id"], p["day"], p["start"]) in before


def test_solve_week_red_today_takes_no_new_training(plan):
    out = solve(plan, today="2027-02-17", now="05:00", readiness=[{"date": "2027-02-17", "level": "red"}])
    assert not [p for p in out["placements"] if p["day"] == 2]


def test_solve_week_without_a_plan_places_nothing(plan):
    out = solve(plan, plans=[])
    assert out["placements"] == [] and out["cost"] == 0


def test_solve_week_refuses_plans_it_cant_solve_together(plan):
    wp = week_plan(plan, 2)
    body = {"week_start": wp["week"]["start"], "today": "2027-02-01", "now": "00:00", "settings": {}}
    # The same plan twice, two primary plans, more than the most, or a plan id with the separator in it.
    for plans in (
        [wp, {**wp, "priority": "secondary"}],
        [wp, {**wp, "plan_id": "q"}],
        [{**wp, "plan_id": f"p{i}", "priority": "secondary"} for i in range(5)],
        [{**wp, "plan_id": "a/b"}],
    ):
        status, out = post("/solve-week", {**body, "plans": plans})
        assert status == 422 and "plans" in out["message"], plans


def test_solve_week_takes_the_plans_priority(plan):
    # A single plan's week is placed the same whatever its priority.
    wp = week_plan(plan, 2)
    secondary = {**wp, "priority": "secondary"}
    assert solve(plan, plans=[secondary]) == solve(plan)
    body = {"week_start": wp["week"]["start"], "today": "2027-02-01", "now": "00:00", "settings": {}}
    status, out = post("/solve-week", {**body, "plans": [{**wp, "priority": "first"}]})
    assert status == 422 and "priority" in out["message"]


def test_solve_week_plan_of_another_week(plan):
    wp = week_plan(plan, 2)
    body = {"week_start": "2027-02-08", "today": "2027-02-01", "now": "00:00", "settings": {}, "plans": [wp]}
    assert post("/solve-week", body)[0] == 422


def test_adapt_missed_key_session(plan):
    out = solve(plan)
    key = next(p for p in out["placements"] if p["session"]["key"])
    body = {
        "today": "2027-02-21",
        "settings": settings(),
        "signals": {"readiness": []},
        "weeks": [
            {
                "plan": week_plan(plan, 2),
                "placements": out["placements"],
                "results": [{"session_id": key["session"]["id"], "status": "missed"}],
            }
        ],
    }
    status, res = post("/adapt", body)
    assert status == 200
    assert [(c["rule"], c["kind"], c["session_id"]) for c in res["changes"]] == [
        ("missed", "retry", key["session"]["id"])
    ]
    assert res["changes"][0]["change"]["weekday"] == key["day"]


def test_adapt_weeks_in_order(plan):
    body = {
        "today": "2027-02-17",
        "settings": settings(),
        "signals": {"readiness": []},
        "weeks": [{"plan": week_plan(plan, 2)}, {"plan": week_plan(plan, 4)}],
    }
    assert post("/adapt", body)[0] == 422


# --- Contract and fixtures ---------------------------------------------------------------------------------------


def cases() -> list[Path]:
    return sorted(FIXTURES.glob("*/*.json"))


def test_every_endpoint_has_cases():
    assert {p.parent.name for p in cases()} == set(SCHEMAS)


@pytest.mark.parametrize("path", cases(), ids=lambda p: f"{p.parent.name}/{p.stem}")
def test_fixture_matches_the_contract(path: Path):
    case = json.loads(path.read_text(encoding="utf-8"))
    request, response = SCHEMAS[path.parent.name]
    if "error" in case["output"]:
        return
    validator(request).validate(case["input"])
    validator(response).validate(case["output"])


def test_fixtures_are_what_the_planner_answers_now():
    """A change to the planner's rules regenerates the fixtures (`python -m tri_planner.planner_fixtures`)."""
    expected = planner_fixtures.files()
    assert [str(p.relative_to(ROOT)) for p in planner_fixtures.stale(expected)] == []


# --- The server --------------------------------------------------------------------------------------------------


def test_server_answers_over_http():
    httpd = server("127.0.0.1", 0)
    port = httpd.server_address[1]
    thread = threading.Thread(target=httpd.serve_forever, daemon=True)
    thread.start()
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{port}/healthz", timeout=10) as r:
            assert json.load(r) == {"status": "ok"}
        req = urllib.request.Request(
            f"http://127.0.0.1:{port}/build-plan",
            data=json.dumps({"today": "2027-02-01", "settings": {}, "goal": GOAL}).encode(),
            headers={"Content-Type": "application/json"},
        )
        with urllib.request.urlopen(req, timeout=30) as r:
            assert r.headers["Content-Type"] == "application/json"
            assert len(json.load(r)["weeks"]) == 20
        bad = urllib.request.Request(f"http://127.0.0.1:{port}/adapt", data=b"[]")
        with pytest.raises(urllib.error.HTTPError) as e:
            urllib.request.urlopen(bad, timeout=10)
        assert e.value.code == 422
    finally:
        httpd.shutdown()
        httpd.server_close()


def test_solve_week_pin_to_a_day_takes_a_window_that_keeps_it(plan):
    first = solve(plan, today="2027-02-15", now="05:00")
    p = next(p for p in first["placements"] if p["session"]["sport"] == "swim" and p["day"] >= 2)
    target = 1 if p["day"] != 1 else 3
    out = solve(
        plan,
        today="2027-02-15",
        now="05:00",
        previous=first["placements"],
        pins=[{"session_id": p["session"]["id"], "day": target}],
    )
    placed = {q["session"]["id"]: q for q in out["placements"]}
    assert placed[p["session"]["id"]]["day"] == target
    assert p["session"]["id"] not in out["not_kept"]


def test_solve_week_pin_to_a_day_without_a_window_is_not_kept(plan):
    first = solve(plan, today="2027-02-15", now="05:00")
    p = next(p for p in first["placements"] if p["day"] < 6)
    out = solve(
        plan,
        today="2027-02-15",
        now="05:00",
        previous=first["placements"],
        edits={"windows": {"6": []}},
        pins=[{"session_id": p["session"]["id"], "day": 6}],
    )
    assert out["not_kept"][p["session"]["id"]] == "Sunday has no training window this week"
    assert all(q["day"] != 6 for q in out["placements"])


@pytest.mark.parametrize(
    "pin",
    [
        {"session_id": "s", "day": 2, "window": "Morning"},
        {"session_id": "s", "day": 2, "start": "06:00"},
        {"session_id": "s", "day": 2, "exact": True},
    ],
)
def test_solve_week_refuses_a_pin_half_to_a_day(plan, pin):
    wp = week_plan(plan, 2)
    body = {"week_start": wp["week"]["start"], "today": "2027-02-01", "now": "00:00", "settings": settings()}
    status, out = post("/solve-week", {**body, "plans": [wp], "pins": [pin]})
    assert status == 422 and out["code"] == "invalid_request" and "pins" in out["message"]


def test_solve_week_skipped_session_is_left_out(plan):
    first = solve(plan, today="2027-02-15", now="05:00")
    p = first["placements"][-1]
    sid = p["session"]["id"]
    edits = {"choices": [{"session": sid, "action": "skip", "name": p["session"]["name"]}]}
    out = solve(plan, today="2027-02-15", now="05:00", previous=first["placements"], edits=edits)
    assert sid not in {q["session"]["id"] for q in out["placements"]} | {d["session"]["id"] for d in out["dropped"]}
