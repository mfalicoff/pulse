"""Fixtures for ``zones.py``: the five zones per sport from the thresholds, and paces as m:ss."""

from __future__ import annotations

from .. import zones
from ..settings import Settings
from . import Case, Expected, Function

README = """
# zones

Golden cases for `apps/planner/src/tri_planner/zones.py`: training zones from the thresholds in Settings (bike power
from FTP, else bike heart rate from the threshold heart rate; run pace from threshold pace, in the athlete's distance
unit; swim pace from CSS) and paces written as `m:ss`.

- `settings` in an input holds only the Settings fields the function reads; every other field is Settings' default.
- Rounding is Python's `round`, which rounds a tie to the even integer (`round(82.5) == 82`, `round(118.5) == 118`).
  The `*_tie_*` cases hit exact ties; a Rust port uses `f64::round_ties_even`, not `f64::round`.
- Errors: `parse_pace` on text that isn't `m:ss` is `{"error": "invalid_pace"}`.

Tolerance: none needed. Outputs are strings and integers, except `run_pace_shown`, absolute `1e-9`.
"""


def _settings(input: dict) -> Settings:
    return Settings(**input.get("settings", {}))


def _zones(input: dict) -> object:
    return zones.zones(_settings(input))


def _parse_pace(input: dict) -> object:
    try:
        return zones.parse_pace(input["text"])
    except ValueError as e:
        raise Expected("invalid_pace") from e


ATHLETE = {"ftp_w": 245, "run_threshold_s_per_km": 285, "swim_css_s_per_100m": 112}

FUNCTIONS = [
    Function(
        "zones",
        _zones,
        [
            Case("no_thresholds", "No threshold set: no zones at all.", {"settings": {}}),
            Case(
                "ftp_run_pace_and_css",
                "Power, run pace and swim pace zones from all three thresholds, in km.",
                {"settings": ATHLETE},
            ),
            Case(
                "ftp_run_pace_and_css_in_miles",
                "The same thresholds with miles: run paces per mile, the rest unchanged.",
                {"settings": {**ATHLETE, "distance_unit": "mi"}},
            ),
            Case(
                "threshold_hr_without_ftp",
                "Bike heart rate zones from the threshold heart rate when there is no FTP.",
                {"settings": {"threshold_hr": 170}},
            ),
            Case(
                "ftp_wins_over_threshold_hr",
                "With both an FTP and a threshold heart rate, the bike column is power.",
                {"settings": {"ftp_w": 300, "threshold_hr": 172}},
            ),
            Case(
                "ftp_tie_rounds_to_even",
                "FTP 150 W: 82.5 and 112.5 W boundaries round to the even 82 and 112.",
                {"settings": {"ftp_w": 150}},
            ),
            Case(
                "ftp_tie_rounds_to_even_158",
                "FTP 158 W: the 118.5 W boundary rounds to the even 118.",
                {"settings": {"ftp_w": 158}},
            ),
            Case(
                "run_pace_tie_rounds_to_even",
                "Threshold pace 225 s/km: 256.5 and 238.5 s boundaries round to the even 256 and 238.",
                {"settings": {"run_threshold_s_per_km": 225}},
            ),
            Case(
                "swim_only", "Only CSS: swim zones, a dash for bike and run.", {"settings": {"swim_css_s_per_100m": 95}}
            ),
            Case(
                "slow_run_only",
                "A slow threshold pace, over ten minutes a kilometre in zone 1.",
                {"settings": {"run_threshold_s_per_km": 480}},
            ),
        ],
    ),
    Function(
        "format_pace",
        lambda input: zones.format_pace(input["seconds"]),
        [
            Case("whole_seconds", "285 seconds is 4:45.", {"seconds": 285}),
            Case("under_a_minute", "Under a minute keeps a zero minute.", {"seconds": 59}),
            Case("pads_seconds", "Seconds under 10 get a leading zero.", {"seconds": 605}),
            Case("rounds_fraction_up", "A fraction over a half rounds up.", {"seconds": 299.6}),
            Case("tie_rounds_to_even_down", "A tie rounds to the even second: 284.5 is 4:44.", {"seconds": 284.5}),
            Case("tie_rounds_to_even_up", "A tie rounds to the even second: 285.5 is 4:46.", {"seconds": 285.5}),
            Case("rolls_over_the_minute", "59.7 seconds past the minute rolls over to the next.", {"seconds": 359.7}),
        ],
    ),
    Function(
        "parse_pace",
        _parse_pace,
        [
            Case("minutes_and_seconds", "4:45 is 285 seconds.", {"text": "4:45"}),
            Case("surrounding_spaces", "Spaces around the text are ignored.", {"text": "  1:52 "}),
            Case("empty_is_unknown", "Empty text is an unknown pace.", {"text": ""}),
            Case("blank_is_unknown", "Only spaces is an unknown pace.", {"text": "   "}),
            Case("no_colon", "A number without a colon is an error.", {"text": "445"}),
            Case("one_digit_seconds", "Seconds need two digits.", {"text": "4:5"}),
            Case("sixty_seconds", "Seconds of 60 or more are an error.", {"text": "4:60"}),
            Case("letters", "Letters are an error.", {"text": "four:45"}),
            Case("negative", "A sign is an error.", {"text": "-4:45"}),
        ],
    ),
    Function(
        "run_pace_shown",
        lambda input: zones.run_pace_shown(_settings(input), input["s_per_km"]),
        [
            Case("km_unchanged", "In km the pace is unchanged.", {"settings": {}, "s_per_km": 285}),
            Case("miles", "In miles the pace is per mile.", {"settings": {"distance_unit": "mi"}, "s_per_km": 285}),
        ],
    ),
    Function(
        "run_pace_stored",
        lambda input: zones.run_pace_stored(_settings(input), input["shown"]),
        [
            Case("km_unchanged", "In km the stored pace is the one shown.", {"settings": {}, "shown": 285}),
            Case(
                "miles_to_km",
                "A pace per mile is stored per km, rounded.",
                {"settings": {"distance_unit": "mi"}, "shown": 459},
            ),
        ],
    ),
]
