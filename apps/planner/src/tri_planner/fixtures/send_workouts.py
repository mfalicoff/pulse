"""Fixtures for ``send_workouts.py``: each placed session's intervals.icu events, their fingerprints, and what a send
creates, updates and removes after a re-plan (and what switching to FIT files only removes)."""

from __future__ import annotations

import json
from datetime import date, datetime, timedelta
from types import SimpleNamespace
from unittest import mock

import requests

from .. import send_workouts as sw
from ..races import race_pace
from ..scheduler import Placement
from ..secret_box import SecretBox
from ..settings import Settings
from ..store import Store
from . import Case, Function, to_json
from .watch_workouts import _session

README = """
# send_workouts

Golden cases for `apps/planner/src/tri_planner/send_workouts.py`: sending planned swim, bike and run workouts to the
watch through intervals.icu. Each placed session becomes one intervals.icu event per watch workout (two for a brick,
one per part for a session on the commute), and a send brings intervals.icu's calendar in line with the plan: it
creates what is new, updates what moved or changed, removes what the re-plan dropped and leaves the rest alone.

Every athlete, session, key and event id here is invented.

- `planned` takes `settings` (only the fields it reads), `week_start` (the week's Monday), `placement` (a
  `scheduler.Placement`: `session`, `day` 0 to 6 from Monday, `window`, `start` as `HH:MM`, `minutes`, `indoor`,
  `shortened` and `legs`, each `direction`, `start` and `minutes`), `weight_kg` (or `null`), `hot` and `effort`, the
  race effort for the session's day (`races.race_pace`, as `pulse-planner`'s solve gives each placement in its
  `race_effort`: `swim_css_plus_s`, `bike_ftp`, `run_threshold`). It gives each
  workout's `key` (`<week_start>/<session_id>`, then `/<part>` for a brick's `bike` and `run` or a commute's
  `to_work`, `home` and `window`), `week_start`, `session_id`, `part`, `day` and `event`, the intervals.icu event:
  `category`, `start_date_local` (the day at the start of the session or its part), `type` (`Swim`, `Ride`, `Run`),
  `name`, `description` (the workout text, as in `watch_workouts/intervals_text`), `moving_time` (seconds), `indoor`
  (a swim always is), `target` (`POWER`, then `PACE`, then `HR` by the first the steps use, else `AUTO`) and
  `external_id` (the key). Race-pace steps are held to the race effort for the session's day (`races.race_pace`): the
  race type's usual effort without a goal time, the goal's with one. Long sessions carry the fuelling sentence
  (`nutrition.session_fuelling` with `weight_kg` and `hot`).
- `fingerprint` is the first 32 hex digits of the SHA-256 of the event as Python's `json.dumps(event,
  sort_keys=True)` writes it: keys sorted, `", "` and `": "` between items, non-ASCII characters as `\\uXXXX`
  escapes (the en dash in "RPE 1–2" is `\\u2013`), `true`, `false` and `null`, integers without a decimal point.
- `send` and `withdraw` run on a store holding the rows in `sent` (what was sent before: `key`, `week_start`,
  `session_id`, `part`, `day`, `event_id`, `fingerprint`, `sent_at`, `updated_at`, `error`, `failed_at`) and an
  intervals.icu calendar holding the event ids in `calendar.events`. A created event gets the id `calendar.next_id`,
  then the ones after it. `calendar.answers` makes some calls fail: each matches a `verb` (`POST`, `PUT`, `DELETE`)
  and, when given, the `event_id` (or for `POST` the event's `external_id`), and answers its `status`, or a reply
  without an id (`"no_id": true`). `calendar.unreachable` makes every call fail to connect. An event id not on the
  calendar answers 404.
- `send` takes `today`, `now` (UTC) and `only` (the session keys of "Send now", without a part, or `null` for the
  daily send), and `plan`: every watch workout of the solved weeks, as `planned` gives them. The send reads the ones
  in the weeks it asks for from `today` on: the 7 days from `today`, and every later week holding a workout already
  sent. `connected` is `false` when no intervals.icu key is saved. Its output is the `result` (`connected` and the
  `created`, `updated`, `removed` and `unchanged` counts, or `null` when the send failed), `raised` (the failure's
  message, the first of the send, or `null`), the `calls` made in order (`verb`, `event_id` for `PUT` and `DELETE`,
  `external_id` for `POST` and `PUT`), the `sent` rows afterwards by key, and `last_send`, the summary Settings shows
  (`null` after a "Send now" or when nothing was sent).
- `withdraw` takes `today` and `key_saved`; its output is the `result` (`removed`, `left`, `error`), the `calls` and
  the `sent` rows afterwards. `withdrawn_text` is the Settings sentence for a `withdraw` result.

Failures are worded for the athlete; a refused key (401, 403) or an unreachable server stops the send, and every
workout still to send is marked failed with that message without a call. Any other failure marks only its workout
and the send goes on. A refused removal keeps the row, so the next send removes it.

Tolerance: none needed. Every output is a string, an integer, a boolean or `null`.
"""

SERVER_SECRET = "an-invented-server-secret-for-fixtures-0123456789"
KEY = "inventedIntervalsKey42"
BASE_URL = "https://intervals.icu"


def _settings(input: dict) -> Settings:
    return Settings(**input.get("settings", {}))


def _placement(d: dict) -> Placement:
    rest = {k: v for k, v in d.items() if k != "session"}
    return Placement.from_dict(rest, _session(d["session"]))


def _planned(input: dict) -> object:
    settings = _settings(input)
    week = SimpleNamespace(start=date.fromisoformat(input["week_start"]))
    p = _placement(input["placement"])
    return sw.planned(settings, week, None, p, input["weight_kg"], input["hot"])  # type: ignore[arg-type]


def _fingerprint(input: dict) -> object:
    return sw.fingerprint(input["event"])


# The store and the calendar


class _Response:
    def __init__(self, status: int, body: object = None) -> None:
        self.status_code = status
        self._body = body

    def json(self) -> object:
        if self._body is None:
            raise ValueError("no body")
        return self._body


class _Calendar:
    """intervals.icu's events endpoints in memory, as a `requests.Session` stand-in for `sw.IntervalsIcu`."""

    def __init__(self, spec: dict) -> None:
        self.events = set(spec.get("events", []))
        self.next_id = spec.get("next_id", 9001)
        self.answers = spec.get("answers", [])
        self.unreachable = spec.get("unreachable", False)
        self.calls: list[dict] = []
        self.headers: dict[str, str] = {}
        self.auth: object = None

    def request(self, verb: str, url: str, timeout: float, params: dict | None = None, json: dict | None = None):
        event_id = url.rsplit("/events", 1)[1].lstrip("/") or None
        call: dict = {"verb": verb}
        if event_id is not None:
            call["event_id"] = event_id
        if json is not None:
            call["external_id"] = json["external_id"]
        self.calls.append(call)
        if self.unreachable:
            raise requests.ConnectionError("unreachable")
        for a in self.answers:
            which = a.get("event_id")
            if a["verb"] == verb and (which is None or which in (event_id, (json or {}).get("external_id"))):
                if a.get("no_id"):
                    return _Response(200, {"name": "no id here"})
                return _Response(a["status"], {"error": "no"})
        if verb == "POST":
            new = str(self.next_id)
            self.next_id += 1
            self.events.add(new)
            return _Response(200, {"id": int(new)})
        if event_id not in self.events:
            return _Response(404, {"error": "Not found"})
        if verb == "DELETE":
            self.events.discard(event_id)
        return _Response(200, {"id": int(event_id)})

    def close(self) -> None:
        pass


def _dt(value: str | None) -> datetime | None:
    return datetime.fromisoformat(value) if value else None


def _store(input: dict, connected: bool) -> Store:
    store = Store(":memory:")
    sw.ensure_tables(store)
    if connected:
        sw.save(store, SecretBox(SERVER_SECRET), sw.INTERVALS, KEY)
    for r in input["sent"]:
        sw.save_sent(
            store,
            sw.Sent(
                r["key"],
                date.fromisoformat(r["week_start"]),
                r["session_id"],
                r["part"],
                date.fromisoformat(r["day"]),
                r["event_id"],
                r["fingerprint"],
                _dt(r["sent_at"]),
                _dt(r["updated_at"]),
                r["error"],
                _dt(r["failed_at"]),
            ),
        )
    return store


def _rows(store: Store) -> list[object]:
    return [to_json(row) for _, row in sorted(sw.sent(store).items())]


def _send(input: dict) -> object:
    store = _store(input, input.get("connected", True))
    calendar = _Calendar(input["calendar"])
    plan = [
        sw.Planned(
            p["key"],
            date.fromisoformat(p["week_start"]),
            p["session_id"],
            p["part"],
            date.fromisoformat(p["day"]),
            p["event"],
        )
        for p in input["plan"]
    ]

    def _plan(store: Store, today: date, mondays: set[date], now: datetime | None = None) -> dict[str, sw.Planned]:
        return {p.key: p for p in plan if p.week_start in mondays and p.day >= today}

    today, now = date.fromisoformat(input["today"]), datetime.fromisoformat(input["now"])
    only = set(input["only"]) if input["only"] is not None else None
    result, raised = None, None
    with mock.patch.object(sw, "_plan", _plan):
        try:
            result = sw.send(
                store, SecretBox(SERVER_SECRET), lambda key: sw.IntervalsIcu(key, BASE_URL, calendar), today, now, only
            )  # type: ignore[arg-type]
        except sw.SendError as e:
            raised = str(e)
    last = store.state(sw.LAST_SEND_STATE)
    return {
        "result": to_json(result) if result is not None else None,
        "raised": raised,
        "calls": calendar.calls,
        "sent": _rows(store),
        "last_send": json.loads(last) if last else None,
    }


def _withdraw(input: dict) -> object:
    store = _store(input, input["key_saved"])
    calendar = _Calendar(input["calendar"])
    done = sw.withdraw(
        store,
        SecretBox(SERVER_SECRET),
        lambda key: sw.IntervalsIcu(key, BASE_URL, calendar),  # type: ignore[arg-type]
        date.fromisoformat(input["today"]),
    )
    return {"result": to_json(done), "calls": calendar.calls, "sent": _rows(store)}


def _withdrawn_text(input: dict) -> object:
    return sw.withdrawn_text(sw.Withdrawn(input["removed"], input["left"], input["error"]))


# Invented athletes and placements

ALL = {"ftp_w": 240, "threshold_hr": 168, "run_threshold_s_per_km": 290, "swim_css_s_per_100m": 105}
MONDAY = "2027-03-01"
# An invented race: a goal time is held to it (`races.race_pace`). Settings have no race by default.
RACE = {"race_name": "Harbour Half", "race_type": "70.3", "race_date": "2027-06-20", "plan_start": "2026-12-07"}


def _p(sport: str, name: str, minutes: int, day: int, start: str, indoor: bool, **kw: object) -> dict:
    session = {"id": kw.pop("id", f"{sport}-1"), "sport": sport, "name": name, "minutes": minutes}
    session.update(kw.pop("session", {}))
    return {
        "session": session,
        "day": day,
        "window": kw.pop("window", "Morning"),
        "start": start,
        "minutes": kw.pop("placed", minutes),
        "indoor": indoor,
        "shortened": False,
        "legs": kw.pop("legs", []),
    }


def _pl(description: str, placement: dict, settings: dict = ALL, **kw: object) -> Case:
    week_start = str(kw.pop("week_start", MONDAY))
    day = date.fromisoformat(week_start) + timedelta(days=int(placement["day"]))
    return description, {  # type: ignore[return-value]
        "settings": settings,
        "week_start": week_start,
        "placement": placement,
        "weight_kg": kw.pop("weight_kg", None),
        "hot": kw.pop("hot", False),
        # What the planner's solve gives the placement as its `race_effort`: `planned` works it out the same way.
        "effort": to_json(race_pace(Settings(**settings), day)),
    }


PLANNED = {
    "easy_run_outdoors": _pl(
        "An easy run outdoors: one event, pace target.", _p("run", "Easy run", 45, 2, "06:30", False)
    ),
    "ride_indoors_power": _pl(
        "Sweet-spot intervals indoors: power target, indoor.",
        _p("bike", "Sweet-spot intervals", 75, 3, "18:15", True, session={"intensity": "hard", "key": True}),
    ),
    "swim_always_indoors": _pl(
        "A swim is indoors whatever the placement says, its steps in metres.",
        _p("swim", "Threshold swim (CSS)", 60, 0, "07:00", False, session={"intensity": "hard"}),
    ),
    "long_ride_with_fuelling": _pl(
        "A long ride with a body weight: the fuelling sentence in its description.",
        _p("bike", "Long ride", 180, 5, "08:00", False, session={"long": True}),
        weight_kg=71.5,
    ),
    "long_run_hot": _pl(
        "A long run in the heat: more to drink, and sodium.",
        _p("run", "Long run", 100, 6, "07:15", False, session={"long": True}),
        weight_kg=58.0,
        hot=True,
    ),
    "brick": _pl(
        "A brick: a ride and a run, two events at the same start, keyed by part.",
        _p("brick", "Brick: long ride then run", 120, 5, "08:00", False, session={"long": True}),
        weight_kg=66.0,
    ),
    "race_pace_run_with_a_goal": _pl(
        "A race-pace run with a goal time for a half-distance race in June: the goal's race effort for that day.",
        _p("run", "Race-pace run", 60, 3, "06:00", False, session={"intensity": "hard", "key": True}),
        {**ALL, **RACE, "goal_seconds": 5 * 3600},
    ),
    "race_pace_run_without_a_goal": _pl(
        "The same race-pace run without a goal time: the race type's usual effort.",
        _p("run", "Race-pace run", 60, 3, "06:00", False, session={"intensity": "hard", "key": True}),
    ),
    "no_thresholds": _pl(
        "No thresholds: open targets, so the event's target is AUTO.", _p("bike", "Easy ride", 60, 1, "12:00", True), {}
    ),
    "heart_rate_only": _pl(
        "Only a threshold heart rate: the event's target is HR.",
        _p("run", "Easy run", 40, 1, "12:00", False),
        {"threshold_hr": 168},
    ),
    "miles": _pl(
        "With miles: the run text's paces per mile.",
        _p("run", "Easy run", 40, 1, "12:00", False),
        {**ALL, "distance_unit": "mi"},
    ),
    "commute_legs_and_window": _pl(
        "An easy run on the commute: one event per part, each at its own start, legs outdoors and easy.",
        _p(
            "run",
            "Run with strides",
            50,
            2,
            "17:30",
            True,
            window="Evening",
            placed=20,
            session={"commute": True},
            legs=[{"direction": "to_work", "start": "07:45", "minutes": 30}],
        ),
    ),
    "commute_both_legs": _pl(
        "A ride wholly on the commute: to work and home, nothing in a window.",
        _p(
            "bike",
            "Endurance ride",
            70,
            4,
            "07:30",
            False,
            window="Commute",
            placed=0,
            session={"commute": True},
            legs=[
                {"direction": "to_work", "start": "07:30", "minutes": 35},
                {"direction": "home", "start": "17:15", "minutes": 35},
            ],
        ),
    ),
    "strength_not_sent": _pl(
        "Strength isn't sent: no events.", _p("strength", "Strength: full body", 45, 2, "18:00", True)
    ),
}


def _cases_planned() -> list[Case]:
    return [Case(name, description, input) for name, (description, input) in PLANNED.items()]


def _events() -> list[tuple[str, dict]]:
    out = []
    for name in ("easy_run_outdoors", "brick", "commute_both_legs", "no_thresholds"):
        for p in to_json(_planned(PLANNED[name][1])):  # type: ignore[union-attr]
            out.append((p["key"], p["event"]))
    return out


def _cases_fingerprint() -> list[Case]:
    cases = [
        Case("minimal", "A small event: keys sorted, spaces after separators.", {"event": {"name": "Run", "b": 1}}),
        Case(
            "non_ascii_escaped",
            "Non-ASCII characters are hashed as \\u escapes.",
            {"event": {"description": "- 5m RPE 1–2 easy", "name": "Café ride"}},
        ),
        Case(
            "booleans_nulls_and_nesting",
            "true, false, null, floats and nested objects as Python writes them.",
            {"event": {"indoor": True, "x": None, "y": False, "z": {"b": [1, 2.5], "a": "q"}, "moving_time": 2700}},
        ),
    ]
    for key, event in _events():
        name = key.split("/", 1)[1].replace("-", "_").replace("/", "_")
        cases.append(Case(f"event_{name}", "A planned event's fingerprint.", {"event": event}))
    return cases


# Sends

TODAY = "2027-03-03"  # a Wednesday
NOW = "2027-03-03T06:00:00+00:00"
EARLIER = "2027-03-02T06:00:00+00:00"
NEXT_MONDAY = "2027-03-08"


def _event(key: str, day: str, name: str, version: int = 1) -> dict:
    """A short, invented intervals.icu event: ``version`` stands for a change the re-plan made."""
    return {
        "category": "WORKOUT",
        "start_date_local": f"{day}T{6 + version:02d}:00:00",
        "type": "Run",
        "name": name,
        "description": "Main set\n- 40m 5:32/km-7:00/km Pace easy\n",
        "moving_time": 2400,
        "indoor": False,
        "target": "PACE",
        "external_id": key,
    }


def _plan_item(session_id: str, day: str, name: str = "Easy run", version: int = 1, part: str = "") -> dict:
    monday = MONDAY if day < NEXT_MONDAY else NEXT_MONDAY if day < "2027-03-15" else "2027-03-15"
    key = f"{monday}/{session_id}" + (f"/{part}" if part else "")
    return {
        "key": key,
        "week_start": monday,
        "session_id": session_id,
        "part": part,
        "day": day,
        "event": _event(key, day, name, version),
    }


def _row(item: dict, event_id: str | None, version: int | None = 1, **kw: object) -> dict:
    """What was sent for ``item``: its event at ``version`` (None: no fingerprint, a send that failed)."""
    fp = sw.fingerprint(_event(item["key"], item["day"], item["event"]["name"], version)) if version else None
    return {
        "key": item["key"],
        "week_start": item["week_start"],
        "session_id": item["session_id"],
        "part": item["part"],
        "day": item["day"],
        "event_id": event_id,
        "fingerprint": fp,
        "sent_at": kw.get("sent_at", EARLIER if event_id else None),
        "updated_at": kw.get("updated_at"),
        "error": kw.get("error"),
        "failed_at": kw.get("failed_at"),
    }


RUN_WED = _plan_item("run-1", "2027-03-03")
RUN_THU = _plan_item("run-2", "2027-03-04", "Tempo or hills")
RIDE_SAT = _plan_item("bike-1", "2027-03-06", "Long ride")
RUN_TUE = _plan_item("run-3", "2027-03-09")  # the last day of the 7
RUN_WED_NEXT = _plan_item("run-4", "2027-03-10")  # the day after the 7
RUN_LATER = _plan_item("run-5", "2027-03-17")  # a week later still
PAST = _plan_item("run-0", "2027-03-02")
BRICK_BIKE = _plan_item("brick-1", "2027-03-07", "Brick (ride)", part="bike")
BRICK_RUN = _plan_item("brick-1", "2027-03-07", "Brick (run)", part="run")
WEEK = [RUN_WED, RUN_THU, RIDE_SAT, RUN_TUE, RUN_WED_NEXT]


def _moved(item: dict, version: int = 2) -> dict:
    return {**item, "event": _event(item["key"], item["day"], item["event"]["name"], version)}


def _sc(description: str, plan: list[dict], sent: list[dict], calendar: dict | None = None, **kw: object) -> tuple:
    return description, {
        "today": kw.pop("today", TODAY),
        "now": kw.pop("now", NOW),
        "only": kw.pop("only", None),
        "connected": kw.pop("connected", True),
        "plan": plan,
        "sent": sent,
        "calendar": calendar or {"events": [], "next_id": 9001},
    }


ALL_SENT = [_row(RUN_WED, "501"), _row(RUN_THU, "502"), _row(RIDE_SAT, "503"), _row(RUN_TUE, "504")]
ON_CALENDAR = {"events": ["501", "502", "503", "504"], "next_id": 9001}

SENDS = {
    "not_connected": _sc("Without a saved key nothing is sent.", WEEK, [], connected=False),
    "first_send": _sc(
        "The first send creates the 7 days from today, in day order; the day after waits.",
        WEEK + [PAST, BRICK_BIKE, BRICK_RUN],
        [],
    ),
    "nothing_changed": _sc("Everything already sent as planned: no call.", WEEK, ALL_SENT, ON_CALENDAR),
    "moved_session_updated": _sc(
        "A session the re-plan moved is updated in place; its first send time stays.",
        [RUN_WED, _moved(RUN_THU), RIDE_SAT, RUN_TUE, RUN_WED_NEXT],
        ALL_SENT,
        ON_CALENDAR,
    ),
    "dropped_session_removed": _sc(
        "A session the re-plan dropped is removed; a past one never is.",
        [RUN_WED, RIDE_SAT, RUN_TUE, RUN_WED_NEXT],
        ALL_SENT + [_row(PAST, "500")],
        {"events": ["500", "501", "502", "503", "504"], "next_id": 9001},
    ),
    "deleted_on_intervals_sent_again": _sc(
        "An update intervals.icu doesn't know (the athlete deleted it there) is created again.",
        [RUN_WED, _moved(RUN_THU), RIDE_SAT, RUN_TUE],
        ALL_SENT,
        {"events": ["501", "503", "504"], "next_id": 9001},
    ),
    "removal_already_gone": _sc(
        "A dropped session already gone from intervals.icu counts as removed.",
        [RUN_WED, RIDE_SAT, RUN_TUE],
        ALL_SENT,
        {"events": ["501", "503", "504"], "next_id": 9001},
    ),
    "later_session_kept_up_to_date": _sc(
        "A session sent earlier beyond the 7 days (Send now) is updated when the re-plan changes it.",
        WEEK + [_moved(RUN_LATER)],
        ALL_SENT + [_row(RUN_LATER, "505")],
        {"events": ["501", "502", "503", "504", "505"], "next_id": 9001},
    ),
    "later_session_dropped": _sc(
        "A session sent earlier beyond the 7 days that the re-plan dropped is removed.",
        WEEK,
        ALL_SENT + [_row(RUN_LATER, "505")],
        {"events": ["501", "502", "503", "504", "505"], "next_id": 9001},
    ),
    "earlier_failure_cleared": _sc(
        "A workout whose last update failed but that is as planned clears its error without a call.",
        WEEK,
        [*ALL_SENT[:3], _row(RUN_TUE, "504", error="intervals.icu turned the workout down (400).", failed_at=EARLIER)],
        ON_CALENDAR,
    ),
    "failed_send_tried_again": _sc(
        "A workout whose send failed (no event id) is created on the next send.",
        [RUN_WED],
        [
            _row(
                RUN_WED, None, None, error="Couldn't reach intervals.icu. The next send tries again.", failed_at=EARLIER
            )
        ],
    ),
    "key_refused": _sc(
        "A refused key stops the send: the rest are marked failed without a call.",
        WEEK,
        [],
        {"events": [], "next_id": 9001, "answers": [{"verb": "POST", "status": 401}]},
    ),
    "key_refused_on_removal": _sc(
        "A refused key while removing stops the send before anything else is sent.",
        [RUN_WED, _moved(RUN_THU), RUN_TUE],
        ALL_SENT,
        {"events": ["501", "502", "503", "504"], "next_id": 9001, "answers": [{"verb": "DELETE", "status": 403}]},
    ),
    "unreachable": _sc(
        "intervals.icu unreachable: the first call fails and the send stops.",
        WEEK,
        [],
        {"events": [], "next_id": 9001, "unreachable": True},
    ),
    "one_workout_turned_down": _sc(
        "One workout turned down (400): it is marked failed, the others are sent.",
        WEEK,
        [],
        {"events": [], "next_id": 9001, "answers": [{"verb": "POST", "event_id": RUN_THU["key"], "status": 400}]},
    ),
    "update_rate_limited": _sc(
        "An update asked to slow down (429): the row keeps its event and says why.",
        [RUN_WED, _moved(RUN_THU), RIDE_SAT, RUN_TUE],
        ALL_SENT,
        {"events": ["501", "502", "503", "504"], "next_id": 9001, "answers": [{"verb": "PUT", "status": 429}]},
    ),
    "server_error_on_removal": _sc(
        "A removal answered 503 keeps the row for the next send; the rest goes on.",
        [RUN_WED, _moved(RIDE_SAT), RUN_TUE],
        ALL_SENT,
        {"events": ["501", "502", "503", "504"], "next_id": 9001, "answers": [{"verb": "DELETE", "status": 503}]},
    ),
    "unexpected_reply": _sc(
        "A create answered without an event id is a failure worded for the athlete.",
        [RUN_WED],
        [],
        {"events": [], "next_id": 9001, "answers": [{"verb": "POST", "no_id": True}]},
    ),
    "send_now_beyond_the_7_days": _sc(
        "Send now sends one session beyond the 7 days, both parts of a brick, and nothing else.",
        WEEK + [BRICK_BIKE, BRICK_RUN, RUN_LATER],
        [],
        only=[RUN_LATER["key"], "2027-03-01/brick-1"],
    ),
    "send_now_resends_unchanged": _sc(
        "Send now sends its session again even when nothing changed.",
        WEEK,
        ALL_SENT,
        ON_CALENDAR,
        only=[RUN_WED["key"]],
    ),
    "brick_part_dropped": _sc(
        "A brick that became a ride: its run part is removed, its ride part updated.",
        [_moved(BRICK_BIKE)],
        [_row(BRICK_BIKE, "601"), _row(BRICK_RUN, "602")],
        {"events": ["601", "602"], "next_id": 9001},
    ),
}

WITHDRAWS = {
    "nothing_sent": ("Nothing sent: nothing to remove.", {"sent": [], "calendar": {"events": []}, "key_saved": True}),
    "removes_today_on": (
        "Removes what was sent for today on; past days stay, as the record of what was planned.",
        {
            "sent": [_row(PAST, "500"), _row(RUN_WED, "501"), _row(RIDE_SAT, "503")],
            "calendar": {"events": ["500", "501", "503"]},
            "key_saved": True,
        },
    ),
    "failed_sends_forgotten": (
        "A send that failed left nothing on the calendar: its row goes without a call.",
        {
            "sent": [_row(RUN_WED, None, None, error="intervals.icu refused the API key. Check it in Settings.")],
            "calendar": {"events": []},
            "key_saved": True,
        },
    ),
    "already_gone": (
        "An event already deleted on intervals.icu counts as removed.",
        {"sent": [_row(RUN_WED, "501"), _row(RIDE_SAT, "503")], "calendar": {"events": ["503"]}, "key_saved": True},
    ),
    "one_refused": (
        "A removal answered 500 is left, the others go.",
        {
            "sent": [_row(RUN_WED, "501"), _row(RIDE_SAT, "503"), _row(RUN_TUE, "504")],
            "calendar": {
                "events": ["501", "503", "504"],
                "answers": [{"verb": "DELETE", "event_id": "503", "status": 500}],
            },
            "key_saved": True,
        },
    ),
    "key_refused": (
        "A refused key stops at the first removal: everything is left.",
        {
            "sent": [_row(RUN_WED, "501"), _row(RIDE_SAT, "503")],
            "calendar": {"events": ["501", "503"], "answers": [{"verb": "DELETE", "status": 401}]},
            "key_saved": True,
        },
    ),
    "no_key_saved": (
        "Without a saved key nothing can be removed.",
        {"sent": [_row(RUN_WED, "501")], "calendar": {"events": ["501"]}, "key_saved": False},
    ),
}


FUNCTIONS = [
    Function("planned", _planned, _cases_planned()),
    Function("fingerprint", _fingerprint, _cases_fingerprint()),
    Function("send", _send, [Case(n, d, i) for n, (d, i) in SENDS.items()]),
    Function("withdraw", _withdraw, [Case(n, d, {"today": TODAY, **i}) for n, (d, i) in WITHDRAWS.items()]),
    Function(
        "withdrawn_text",
        _withdrawn_text,
        [
            Case("nothing", "Nothing removed or left: no sentence.", {"removed": 0, "left": 0, "error": None}),
            Case("one_removed", "One removed.", {"removed": 1, "left": 0, "error": None}),
            Case("several_removed", "Several removed.", {"removed": 4, "left": 0, "error": None}),
            Case(
                "one_left_with_reason",
                "One left, with the first sentence of why.",
                {"removed": 2, "left": 1, "error": "intervals.icu refused the API key. Check it in Settings."},
            ),
            Case(
                "several_left_without_reason",
                "Several left without a reason.",
                {"removed": 0, "left": 3, "error": None},
            ),
        ],
    ),
]
