"""The tests' invented athlete: Settings have no race and no other activities by default, and most tests plan a
season around a race and a week with something else in it."""

from datetime import date, time
from typing import Any

from tri_planner.settings import (
    LEGACY_HOCKEY,
    ActivityIntensity,
    ActivityTime,
    OtherActivity,
    Settings,
)

RACE: dict[str, Any] = {
    "race_name": "Test Half",
    "race_type": "70.3",
    "race_date": date(2027, 6, 20),
    "plan_start": date(2026, 12, 7),
}


def activities() -> list[OtherActivity]:
    """A hockey game on Thursday and a practice on Tuesday, both at 17:00 and loading the legs. Their ids are the ones
    settings saved before other activities read old hockey events as (`LEGACY_HOCKEY`)."""
    return [
        OtherActivity(
            id=LEGACY_HOCKEY["game"],
            name="Hockey game",
            intensity=ActivityIntensity.HARD,
            legs=True,
            minutes=75,
            times=[ActivityTime(weekday=3, start=time(17))],
        ),
        OtherActivity(
            id=LEGACY_HOCKEY["practice"],
            name="Hockey practice",
            intensity=ActivityIntensity.MODERATE,
            legs=True,
            minutes=75,
            times=[ActivityTime(weekday=1, start=time(17))],
        ),
    ]


def race_settings(**changes: Any) -> Settings:
    """Settings with the invented race and week, and any ``changes``."""
    return Settings(**{**RACE, "activities": activities(), **changes})
