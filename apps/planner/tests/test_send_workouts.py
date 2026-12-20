"""Sending workouts to the watch through intervals.icu, against a fake intervals.icu HTTP server. Never a real
account or key: the key here is made up. All data is synthetic."""

import base64
import json
import logging
import threading
from collections.abc import Callable
from dataclasses import replace
from datetime import UTC, date, datetime, time, timedelta
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import pytest
from race import race_settings

from tri_planner import health_import
from tri_planner import send_workouts as sw
from tri_planner.plan import Sport, monday_of, week_for
from tri_planner.planner import Keep
from tri_planner.scheduler import Leg
from tri_planner.secret_box import SecretBox
from tri_planner.service import after_week_edit, week_schedule
from tri_planner.settings import Direction
from tri_planner.store import Store

SERVER_SECRET = "a-made-up-server-secret-for-tests-only-0123456789"
KEY = "madeUpIntervalsKey1234"
TODAY = date(2027, 1, 6)  # a Wednesday in the default plan
NOW = datetime(2027, 1, 6, 6, 0, tzinfo=UTC)


class FakeIntervals:
    """intervals.icu's events endpoints, in memory, behind basic auth with the user API_KEY."""

    def __init__(self, key: str = KEY) -> None:
        self.key = key
        self.events: dict[str, dict] = {}
        self.calls: list[tuple[str, str]] = []
        self.status: int | None = None  # answer every call with this status instead
        # Answer some calls with an error status: (method, body) -> status, or None to handle the call.
        self.refuse: Callable[[str, dict | None], int | None] | None = None
        self._next = 1000
        fake = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args) -> None:  # keep test output quiet
                pass

            def _reply(self, status: int, body: object = None) -> None:
                data = json.dumps(body).encode() if body is not None else b""
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def _handle(self) -> None:
                fake.calls.append((self.command, self.path))
                expected = "Basic " + base64.b64encode(f"API_KEY:{fake.key}".encode()).decode()
                if self.headers.get("Authorization") != expected:
                    return self._reply(403, {"error": "Access denied"})
                if fake.status:
                    return self._reply(fake.status, {"error": "nope"})
                base = "/api/v1/athlete/0/events"
                path = self.path.split("?")[0]
                length = int(self.headers.get("Content-Length") or 0)
                body = json.loads(self.rfile.read(length)) if length else None
                if fake.refuse and (status := fake.refuse(self.command, body)):
                    return self._reply(status, {"error": "nope"})
                if self.command == "POST" and path == base:
                    fake._next += 1
                    event_id = str(fake._next)
                    fake.events[event_id] = body
                    return self._reply(200, {**body, "id": int(event_id)})
                event_id = path.removeprefix(base + "/")
                if event_id not in fake.events:
                    return self._reply(404, {"error": "Not found"})
                if self.command == "PUT":
                    fake.events[event_id] = body
                    return self._reply(200, {**body, "id": int(event_id)})
                if self.command == "DELETE":
                    del fake.events[event_id]
                    return self._reply(200, {})
                return self._reply(405)

            do_POST = do_PUT = do_DELETE = _handle

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def writes(self) -> list[tuple[str, str]]:
        return list(self.calls)

    def close(self) -> None:
        self.server.shutdown()
        self.server.server_close()


@pytest.fixture
def fake():
    server = FakeIntervals()
    yield server
    server.close()


def box() -> SecretBox:
    return SecretBox(SERVER_SECRET)


def new_store(tmp_path) -> Store:
    store = Store(tmp_path / "t.db")
    store.save_settings(race_settings())
    health_import.ensure_tables(store)  # body weight for fuelling
    sw.ensure_tables(store)
    return store


def connected_store(tmp_path, key: str = KEY) -> Store:
    store = new_store(tmp_path)
    sw.save(store, box(), sw.INTERVALS, key)
    return store


def send(store, fake, today=TODAY, now=NOW, only=None):
    return sw.send(store, box(), sw.connector(fake.url), today, now, only)


def window(store, today=TODAY) -> list[tuple[date, object]]:
    """Swim, bike and run placements in the next 7 days, with their day."""
    out = []
    settings = store.settings()
    for monday in {monday_of(today), monday_of(today + timedelta(days=6))}:
        week = week_for(settings, monday)
        for p in week_schedule(store, week, today).placements:
            day = week.start + timedelta(days=p.day)
            if today <= day <= today + timedelta(days=6) and p.session.sport is not Sport.STRENGTH:
                out.append((day, p))
    return out


def expected_events(store, today=TODAY) -> int:
    return sum(2 if p.session.sport is Sport.BRICK else 1 for _, p in window(store, today))


def test_without_a_key_nothing_is_sent(tmp_path, fake):
    store = new_store(tmp_path)
    assert send(store, fake) == sw.SendResult(connected=False)
    assert fake.calls == [] and sw.method(store) == sw.FIT_ONLY
    # FIT files only, with a key saved earlier, sends nothing either.
    sw.save(store, box(), sw.INTERVALS, KEY)
    sw.save(store, box(), sw.FIT_ONLY, "")
    assert send(store, fake) == sw.SendResult(connected=False) and fake.calls == []


def test_a_moved_session_is_updated_and_a_dropped_one_removed(tmp_path, fake, one_worker):
    one_worker()
    store = connected_store(tmp_path)
    send(store, fake)
    settings = store.settings()
    week = week_for(settings, monday_of(TODAY))
    schedule = week_schedule(store, week, TODAY)
    ahead = [p for p in schedule.placements if p.day > TODAY.weekday() and p.session.sport in (Sport.BIKE, Sport.RUN)]
    # Keep a session in another free window later in the week: the first the re-plan keeps it in, indoors or out as
    # it is (a window on a day that already has a run or a ride, for one, can't take it, whichever equally good week
    # the solver picked).
    usual = store.edits(week.start).model_copy(deep=True)
    moved = other = None
    for p in ahead:
        free = [
            (d, w)
            for d in range(6, TODAY.weekday(), -1)
            for w in settings.windows(d)
            if (d, w.name) != (p.day, p.window) and w.minutes >= p.minutes and not schedule.in_window(d, w)
        ]
        for d, w in free:
            edits = usual.model_copy(deep=True)
            edits.keep_session(Keep(session=p.session.id, weekday=d, window=w.name, start=w.start, indoor=p.indoor))
            store.save_edits(week.start, edits)
            after_week_edit(store, week, TODAY)
            if next(q for q in store.schedule(week.start).placements if q.session.id == p.session.id).day == d:
                moved, other = p, (d, w)
                break
        if other is not None:
            break
    assert other is not None, "some free window later in the week keeps one of them"
    event_id = sw.sent(store)[sw.key_of(week.start, moved.session.id)].event_id
    result = send(store, fake, now=NOW + timedelta(hours=2))
    assert result.updated >= 1
    assert fake.events[event_id]["start_date_local"].startswith((week.start + timedelta(days=other[0])).isoformat())
    row = sw.sent(store)[sw.key_of(week.start, moved.session.id)]
    assert row.event_id == event_id and row.updated_at == NOW + timedelta(hours=2) and row.sent_at == NOW

    # A session that leaves the plan (here: its row says it was sent, but the plan has no such session) is removed.
    ghost = sw.Sent(
        f"{week.start.isoformat()}/run-99", week.start, "run-99", "", TODAY, event_id, "x", NOW, None, None, None
    )
    sw.save_sent(store, ghost)
    result = send(store, fake, now=NOW + timedelta(hours=3))
    assert result.removed == 1 and event_id not in fake.events
    assert ghost.key not in sw.sent(store)


def test_a_workout_deleted_on_intervals_is_sent_again(tmp_path, fake):
    store = connected_store(tmp_path)
    send(store, fake)
    key, row = next(iter(sw.sent(store).items()))
    del fake.events[row.event_id]
    # Make it look changed, so it is sent again.
    sw.save_sent(store, sw._replace(row, fingerprint="old"))
    send(store, fake, now=NOW + timedelta(hours=1))
    assert sw.sent(store)[key].event_id != row.event_id and sw.sent(store)[key].event_id in fake.events


def test_a_refused_key_fails_the_send_and_marks_the_sessions(tmp_path, fake):
    store = connected_store(tmp_path, key="aWrongMadeUpKey9999")
    with pytest.raises(sw.StopSending, match="refused the API key"):
        send(store, fake)
    rows = sw.sent(store)
    assert rows and all(r.error and r.event_id is None for r in rows.values())
    assert len(fake.calls) == 1  # stops at the first refusal
    week = week_for(store.settings(), monday_of(TODAY))
    day, p = window(store)[0]
    card = sw.session_card(store, monday_of(day), p, TODAY, NOW + timedelta(hours=1), False)
    assert card.state == "failed" and card.title == "Couldn't send to your watch"
    assert card.text.startswith("intervals.icu refused the API key (today 6:00). Check the key in Settings")
    marker = sw.markers(store, TODAY)(day, p)
    assert (marker.css, marker.short, marker.long) == ("failed", "Failed", "Not sent: failed")
    assert week is not None


def test_a_brick_is_on_the_watch_only_once_both_parts_are(tmp_path, fake):
    store = connected_store(tmp_path)
    day, ride = a_ride(store)
    brick = replace(ride, session=replace(ride.session, sport=Sport.BRICK))
    monday, sid = monday_of(day), ride.session.id
    bike = sw.Sent(sw.key_of(monday, sid, "bike"), monday, sid, "bike", day, "1", "x", NOW, None, None, None)
    sw.save_sent(store, bike)
    assert sw.markers(store, TODAY)(day, brick).long == "Not sent yet"
    assert sw.session_card(store, monday, brick, TODAY, NOW, False).state == "pending"
    sw.save_sent(store, replace(bike, key=sw.key_of(monday, sid, "run"), part="run", event_id="2"))
    assert sw.markers(store, TODAY)(day, brick).long == "On watch"
    assert sw.session_card(store, monday, brick, TODAY, NOW, False).state == "sent"


@pytest.mark.parametrize(
    ("status", "words"),
    [(429, "asked to slow down"), (503, r"not answering properly \(503\)"), (400, r"turned the workout down \(400\)")],
)
def test_other_failures_are_worded_for_the_athlete(tmp_path, fake, status, words):
    store = connected_store(tmp_path)
    fake.status = status
    with pytest.raises(sw.SendError, match=words):
        send(store, fake)


def test_an_unreachable_server_is_worded_too(tmp_path, fake):
    store = connected_store(tmp_path)
    fake.close()
    with pytest.raises(sw.StopSending, match="Couldn't reach intervals.icu"):
        send(store, fake)


def test_send_now_sends_one_session_beyond_the_7_days(tmp_path, fake):
    store = connected_store(tmp_path)
    settings = store.settings()
    later = week_for(settings, monday_of(TODAY) + timedelta(days=14))
    p = next(p for p in week_schedule(store, later, TODAY).placements if p.session.sport is Sport.RUN)
    card = sw.session_card(store, later.start, p, TODAY, NOW, False)
    assert card.state == "pending" and card.title == "Not sent yet"
    goes = later.start + timedelta(days=p.day) - timedelta(days=6)
    assert f"This one goes on {sw.LONG_DAYS[goes.weekday()]}, {goes:%b} {goes.day}." in card.text
    result = send(store, fake, only={sw.key_of(later.start, p.session.id)})
    assert result.created == 1 and len(fake.events) == 1
    card = sw.session_card(store, later.start, p, TODAY, NOW + timedelta(hours=1), False)
    assert (card.state, card.title) == ("sent", "Sent to your watch")
    assert card.text == "Sent today 6:00. Syncs the next time the watch connects."
    # Sent sessions beyond the window stay up to date with the daily send; Send now sends again even unchanged.
    assert send(store, fake, only={sw.key_of(later.start, p.session.id)}).updated == 1


def test_the_key_is_stored_encrypted_and_never_logged_or_sent_elsewhere(tmp_path, fake, caplog):
    caplog.set_level(logging.DEBUG)
    store = connected_store(tmp_path)
    send(store, fake)
    dump = "\n".join(store.db.iterdump())
    assert KEY not in dump and store.saved_secret(sw.KEY_NAME).last4 == KEY[-4:]
    assert KEY not in caplog.text
    assert KEY not in repr(sw.IntervalsIcu(KEY))


def test_keys_that_cant_be_saved(tmp_path):
    store = Store(tmp_path / "t.db")
    with pytest.raises(sw.KeyRejected, match="Paste your intervals.icu API key first"):
        sw.save(store, box(), sw.INTERVALS, "")
    with pytest.raises(sw.KeyRejected, match="TRI_PLANNER_SECRET_KEY"):
        sw.save(store, None, sw.INTERVALS, KEY)
    with pytest.raises(sw.KeyRejected, match="doesn't look like"):
        sw.save(store, box(), sw.INTERVALS, "has spaces in it")
    with pytest.raises(sw.KeyRejected, match="Choose"):
        sw.save(store, box(), "carrier-pigeon", "")


def test_the_job_runs_after_a_replan(tmp_path, fake):
    store = connected_store(tmp_path)
    job = sw.send_job(store, box, sw.connector(fake.url), lambda: TODAY, lambda: NOW)
    assert job.at is not None and job.due is not None
    week = week_for(store.settings(), monday_of(TODAY))
    week_schedule(store, week, TODAY)
    assert job.due()
    from tri_planner.jobs import JobRunner

    runner = JobRunner(store, [job], tz=lambda: store.settings().zone())
    import asyncio

    asyncio.run(runner.run(sw.JOB))
    assert fake.events and not job.due()
    after_week_edit(store, week, TODAY)
    assert job.due()
    # Not connected: never due.
    sw.save(store, box(), sw.FIT_ONLY, "")
    assert not job.due()


# The pages


def a_ride(store, today=TODAY):
    return next((d, p) for d, p in window(store, today) if p.session.sport is Sport.BIKE)


# Switching to FIT files only, and disconnecting


def test_past_workouts_stay_and_a_refused_removal_is_said(tmp_path, fake):
    store = connected_store(tmp_path)
    send(store, fake)
    rows = sw.sent(store)
    past = sorted(rows.values(), key=lambda s: s.day)[0]
    # Seen from a day later, the first day's workout is in the past.
    later = past.day + timedelta(days=1)
    fake.key = "anotherMadeUpKey0000"  # the key was revoked on intervals.icu
    done = sw.withdraw(store, box(), sw.connector(fake.url), later)
    future = [s for s in rows.values() if s.day >= later]
    assert done.removed == 0 and done.left == len(future) and "refused the API key" in (done.error or "")
    text = sw.withdrawn_text(done)
    assert text and "couldn't be removed: intervals.icu refused the API key" in text
    assert len(sw.sent(store)) == len(rows)  # kept, so a later send can update them
    fake.key = KEY
    done = sw.withdraw(store, box(), sw.connector(fake.url), later)
    assert done == sw.Withdrawn(len(future), 0, None)
    assert set(sw.sent(store)) == {s.key for s in rows.values() if s.day < later}
    # The first day's workouts, already deleted on intervals.icu, count as removed.
    first_day = sum(1 for s in rows.values() if s.day == past.day)
    for event_id in list(fake.events):
        del fake.events[event_id]
    assert sw.withdraw(store, box(), sw.connector(fake.url), past.day) == sw.Withdrawn(first_day, 0, None)
    assert sw.sent(store) == {}


def test_a_session_on_the_commute_is_on_the_watch_once_each_part_is(tmp_path):
    store = Store(tmp_path / "commute.db")
    store.save_settings(race_settings())
    week = week_for(store.settings(), monday_of(TODAY))
    ride = next(p for p in week_schedule(store, week, TODAY).placements if p.session.sport is Sport.BIKE)
    p = replace(
        ride,
        minutes=25,
        start=time(6, 45),
        legs=(Leg(Direction.TO_WORK, time(7, 45), 25), Leg(Direction.HOME, time(17, 15), 25)),
    )

    def row(part: str) -> sw.Sent:
        return sw.Sent(f"x/{part}", week.start, p.session.id, part, TODAY, "1", "f", NOW, None, None, None)

    parts = [row("window"), row("to_work"), row("home")]
    assert sw._all_sent(parts, p)
    assert not sw._all_sent(parts[:2], p)
    store.close()
