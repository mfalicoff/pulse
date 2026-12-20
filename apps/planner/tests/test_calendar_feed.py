"""The calendar subscription: the feed, its token and who may fetch it. Synthetic athlete, made-up server secret, and
tokens the app generates in the test; never a real one."""

from datetime import UTC, date, datetime, time, timedelta
from zoneinfo import ZoneInfo

import icalendar
from race import race_settings

from tri_planner import calendar_feed as cf
from tri_planner.plan import season
from tri_planner.secret_box import SecretBox
from tri_planner.settings import (
    ActivityIntensity,
    ActivitySport,
    ActivityTime,
    OtherActivity,
    Settings,
)

SERVER_SECRET = "a-made-up-server-secret-for-tests-only-0123456789"
TODAY = date(2027, 5, 26)  # a Wednesday, three weeks before the default race
NOW = datetime(2027, 5, 26, 12, 0, tzinfo=UTC)
NEW_YORK = ZoneInfo("America/New_York")
LONDON = ZoneInfo("Europe/London")
HOME = ("192.168.1.20", 50123)
TAILSCALE = ("100.101.102.103", 50123)
PUBLIC = ("8.8.8.8", 50123)
SQUAD = OtherActivity(
    id="squad",
    name="Masters swim squad",
    intensity=ActivityIntensity.MODERATE,
    minutes=75,
    sport=ActivitySport.SWIM,
    times=[ActivityTime(weekday=1, start=time(5, 30))],
)
HOCKEY = OtherActivity(
    id="hockey",
    name="Hockey game",
    intensity=ActivityIntensity.HARD,
    legs=True,
    minutes=90,
    times=[ActivityTime(weekday=2, start=time(19, 30))],
)


def box() -> SecretBox:
    return SecretBox(SERVER_SECRET)


def athlete() -> Settings:
    return race_settings(timezone="America/New_York", activities=[SQUAD, HOCKEY])


def parsed(body: str) -> list[icalendar.Event]:
    return list(icalendar.Calendar.from_ical(body).walk("VEVENT"))


def expected_uids(store) -> dict[str, tuple[date, object]]:
    """Every planned session and part in the feed's range, by UID: its day and placement."""
    settings = store.settings()
    out = {}
    for week in season(settings):
        if week.start + timedelta(days=7) <= TODAY - timedelta(days=14):
            continue
        schedule = store.schedule(week.start)
        for p in schedule.placements if schedule else []:
            day = week.start + timedelta(days=p.day)
            for e in cf.placement_events(settings, week.start, p, NEW_YORK):
                out[e.uid] = (day, p)
    return out


# The feed


def test_commute_sessions_are_one_event_per_part():
    from test_commute import MONDAY, design_settings, easy_run, solve_one

    settings = design_settings()
    schedule = solve_one(settings, easy_run(40))
    p = next(p for p in schedule.placements if p.legs)
    found = cf.placement_events(settings, MONDAY, p, ZoneInfo("UTC"))
    assert len(found) == len(p.parts) > 1
    assert len({e.uid for e in found}) == len(found)
    assert all(e.title.startswith(p.session.name + " · ") for e in found)
    assert sum(e.minutes for e in found) == p.total_minutes
    assert all(e.description.startswith("Part ") for e in found)


# RFC 5545


def test_text_is_escaped_and_long_lines_folded_without_splitting_characters():
    title = "Brick; bike, then run \\ off the bike"
    note = "Ride 90 min at 180–200 W, then run 20 min easy.\nFuel: 60–90 g of carbohydrate per hour — ça va " * 3
    e = cf.Event("x@tri-planner", datetime(2027, 1, 6, 6, tzinfo=UTC), 110, title, note)
    text = cf.ics([e], NOW)
    assert all(len(line.encode()) <= 75 for line in text.split("\r\n"))
    assert "SUMMARY:Brick\\; bike\\, then run \\\\ off the bike" in text.replace("\r\n ", "")
    back = parsed(text)[0]
    assert str(back["SUMMARY"]) == title and str(back["DESCRIPTION"]) == note


# The token


# Who may fetch it


def test_private_addresses():
    for a in ("192.168.0.1", "10.1.2.3", "172.20.0.1", "127.0.0.1", "100.64.0.1", "fd00::1", "::1", "fe80::1"):
        assert cf.is_private(cf._address(a)), a
    for a in ("8.8.8.8", "1.1.1.1", "2001:4860:4860::8888"):
        assert not cf.is_private(cf._address(a)), a
    assert not cf.is_private(None)


# Settings, Calendar
