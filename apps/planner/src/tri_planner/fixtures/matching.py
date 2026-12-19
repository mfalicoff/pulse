"""Fixtures for ``matching.py``: each piece of training once (``distinct``), when several sources recorded it."""

from __future__ import annotations

from datetime import datetime

from .. import matching
from ..store import Activity
from . import Case, Function

README = """
# matching

Golden cases for `apps/planner/src/tri_planner/matching.py`: `distinct`, which keeps each piece of training once when
several sources recorded it (a watch and the phone, a head unit and a virtual-ride app). Pulse's activity merging
(`apps/backend/src/activities.rs`) starts from it.

- `distinct` takes `activities`, each with `source`, `source_id`, `sport` (swim, bike, run, strength or other),
  `type_key` (the source's own type), `start` (UTC), `duration_s`, and `avg_hr` and `avg_power` or `null`. Its output
  is the activities kept, in start order, by `source` and `source_id`.
- Two activities are one recording of the same training when they share a sport (for `other`, the source's type,
  ignoring case; every multisport activity shares one) and overlap by at least half of the shorter one. Of those, the
  one with power stays, then the one with heart rate, then the longer; on a tie, the one given first.
- A multisport activity (its type contains `multi_sport`, `triathlon` or `duathlon`) whose swim, ride or run legs
  start within it (a minute either side) is left out: its legs count.

Every activity is invented. Tolerance: none needed; the output has no floats.
"""


def _distinct(input: dict) -> object:
    activities = [
        Activity(
            source=a["source"],
            source_id=a["source_id"],
            sport=a["sport"],
            type_key=a["type_key"],
            name=None,
            start=datetime.fromisoformat(a["start"]),
            duration_s=a["duration_s"],
            avg_hr=a["avg_hr"],
            avg_power=a["avg_power"],
            utc_offset_min=0,
        )
        for a in input["activities"]
    ]
    return [{"source": a.source, "source_id": a.source_id} for a in matching.distinct(activities)]


def act(
    source: str,
    source_id: str,
    sport: str,
    type_key: str,
    start: str,
    minutes: float,
    hr: float | None = None,
    power: float | None = None,
) -> dict:
    return {
        "source": source,
        "source_id": source_id,
        "sport": sport,
        "type_key": type_key,
        "start": start,
        "duration_s": minutes * 60.0,
        "avg_hr": hr,
        "avg_power": power,
    }


def _distinct_cases() -> list[Case]:
    watch_run = act("garmin", "g1", "run", "running", "2031-05-05T13:00:00+00:00", 50, hr=148)
    phone_run = act("health_connect", "hc1", "run", "running", "2031-05-05T13:01:00+00:00", 49)
    return [
        Case("nothing", "No activities, nothing kept.", {"activities": []}),
        Case(
            "watch_and_phone_record_one_run",
            "The phone's copy of the watch's run is left out: the watch's has heart rate.",
            {"activities": [phone_run, watch_run]},
        ),
        Case(
            "power_before_heart_rate",
            "Of two recordings of one ride, the one with power stays, even without heart rate and shorter.",
            {
                "activities": [
                    act("garmin", "g1", "bike", "road_biking", "2031-05-05T13:00:00+00:00", 90, hr=135),
                    act("zwift", "z1", "bike", "virtual_ride", "2031-05-05T13:05:00+00:00", 80, power=190),
                ]
            },
        ),
        Case(
            "longer_when_otherwise_equal",
            "Two recordings without power or heart rate: the longer stays.",
            {
                "activities": [
                    act("health_connect", "hc1", "swim", "swimming_pool", "2031-05-05T06:00:00+00:00", 40),
                    act("healthkit", "hk1", "swim", "swimming", "2031-05-05T06:02:00+00:00", 45),
                ]
            },
        ),
        Case(
            "tie_keeps_the_first",
            "Two recordings equal in every way: the one given first stays.",
            {
                "activities": [
                    act("healthkit", "hk1", "run", "running", "2031-05-05T13:00:00+00:00", 30),
                    act("health_connect", "hc1", "run", "running", "2031-05-05T13:00:00+00:00", 30),
                ]
            },
        ),
        Case(
            "run_saved_in_two_parts",
            "Two runs one after the other, overlapping by less than half the shorter, both count.",
            {
                "activities": [
                    act("garmin", "g1", "run", "running", "2031-05-05T13:00:00+00:00", 30, hr=150),
                    act("garmin", "g2", "run", "running", "2031-05-05T13:28:00+00:00", 20, hr=152),
                ]
            },
        ),
        Case(
            "exactly_half_overlap",
            "Overlapping by exactly half of the shorter counts as one recording.",
            {
                "activities": [
                    act("garmin", "g1", "run", "running", "2031-05-05T13:00:00+00:00", 40, hr=150),
                    act("health_connect", "hc1", "run", "running", "2031-05-05T13:30:00+00:00", 20),
                ]
            },
        ),
        Case(
            "different_sports_both_count",
            "A ride and a run at the same time are two pieces of training.",
            {
                "activities": [
                    act("garmin", "g1", "bike", "cycling", "2031-05-05T13:00:00+00:00", 60, hr=130),
                    act("health_connect", "hc1", "run", "running", "2031-05-05T13:00:00+00:00", 60),
                ]
            },
        ),
        Case(
            "other_by_type",
            "Other activities are one recording only when their types match, ignoring case.",
            {
                "activities": [
                    act("garmin", "g1", "other", "ice_hockey", "2031-05-05T23:00:00+00:00", 60, hr=140),
                    act("health_connect", "hc1", "other", "ICE_HOCKEY", "2031-05-05T23:05:00+00:00", 55),
                    act("health_connect", "hc2", "other", "yoga", "2031-05-05T23:00:00+00:00", 60),
                ]
            },
        ),
        Case(
            "strength_on_watch_and_phone",
            "MacroFactor's strength session on the phone and the watch's are one: the watch's has heart rate.",
            {
                "activities": [
                    act("health_connect", "hc1", "strength", "strength_training", "2031-05-05T17:00:00+00:00", 65),
                    act("garmin", "g1", "strength", "strength_training", "2031-05-05T17:03:00+00:00", 58, hr=110),
                ]
            },
        ),
        Case(
            "imported_workout_at_noon_kept",
            "An imported workout at noon doesn't overlap the watch's evening session, so both stay here.",
            {
                "activities": [
                    act("macrofactor", "2031-05-05#1", "strength", "", "2031-05-05T19:00:00+00:00", 60),
                    act("garmin", "g1", "strength", "strength_training", "2031-05-06T01:30:00+00:00", 60, hr=112),
                ]
            },
        ),
        Case(
            "across_midnight_utc",
            "Recordings that start on either side of midnight UTC are still compared.",
            {
                "activities": [
                    act("garmin", "g1", "run", "running", "2031-05-05T23:55:00+00:00", 40, hr=150),
                    act("healthkit", "hk1", "run", "running", "2031-05-06T00:01:00+00:00", 34),
                ]
            },
        ),
        Case(
            "zero_length_never_one",
            "A recording that lasts no time is never the same training as another.",
            {
                "activities": [
                    act("garmin", "g1", "run", "running", "2031-05-05T13:00:00+00:00", 30, hr=150),
                    act("health_connect", "hc1", "run", "running", "2031-05-05T13:10:00+00:00", 0),
                ]
            },
        ),
        Case(
            "three_recordings_of_one_ride",
            "Three recordings of one ride: only the one with power stays.",
            {
                "activities": [
                    act("health_connect", "hc1", "bike", "biking", "2031-05-05T13:00:00+00:00", 120),
                    act("garmin", "g1", "bike", "road_biking", "2031-05-05T13:01:00+00:00", 118, hr=128, power=180),
                    act("healthkit", "hk1", "bike", "cycling", "2031-05-05T13:02:00+00:00", 117, hr=129),
                ]
            },
        ),
        Case(
            "multisport_with_its_legs",
            "A triathlon whose swim, ride and run were synced too counts as its legs only.",
            {
                "activities": [
                    act("garmin", "g0", "other", "triathlon", "2031-05-05T07:00:00+00:00", 150, hr=150),
                    act("garmin", "g1", "swim", "open_water_swimming", "2031-05-05T06:59:30+00:00", 30, hr=140),
                    act("garmin", "g2", "bike", "cycling", "2031-05-05T07:33:00+00:00", 75, hr=148, power=200),
                    act("garmin", "g3", "run", "running", "2031-05-05T08:50:00+00:00", 40, hr=160),
                ]
            },
        ),
        Case(
            "multisport_without_legs",
            "A multisport activity with no legs synced counts as itself; a leg after it ends doesn't count as one.",
            {
                "activities": [
                    act("garmin", "g0", "other", "multi_sport", "2031-05-05T07:00:00+00:00", 60, hr=150),
                    act("garmin", "g1", "run", "running", "2031-05-05T08:02:00+00:00", 20, hr=155),
                ]
            },
        ),
        Case(
            "two_multisport_recordings",
            "Two recordings of one duathlon without legs are one: the one with heart rate stays.",
            {
                "activities": [
                    act("health_connect", "hc1", "other", "duathlon", "2031-05-05T07:00:00+00:00", 90),
                    act("garmin", "g0", "other", "Duathlon", "2031-05-05T07:00:00+00:00", 88, hr=150),
                ]
            },
        ),
        Case(
            "start_order",
            "The kept activities come back in start order, whatever order they were given in.",
            {
                "activities": [
                    act("garmin", "g3", "run", "running", "2031-05-07T13:00:00+00:00", 30, hr=150),
                    act("garmin", "g1", "swim", "lap_swimming", "2031-05-05T06:00:00+00:00", 45, hr=130),
                    act("health_connect", "hc1", "strength", "strength_training", "2031-05-06T17:00:00+00:00", 50),
                ]
            },
        ),
    ]


FUNCTIONS = [Function("distinct", _distinct, _distinct_cases())]
