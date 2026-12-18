"""Fixtures for ``macrofactor.py``: the MacroFactor ``.xlsx`` export and the workout CSV, read and saved."""

from __future__ import annotations

import base64
from datetime import UTC, date, datetime
from zoneinfo import ZoneInfo

from .. import macrofactor as mf
from ..settings import Settings
from ..store import Activity, Store
from . import Case, Expected, Function
from .xlsx_file import xlsx_file

README = """
# macrofactor

Golden cases for `apps/planner/src/tri_planner/macrofactor.py`: the MacroFactor `.xlsx` export (Quick Export,
Workout Log and the Muscle Groups sheets) and the generic workout CSV, read into daily nutrition values, workouts with
their sets and leg sets per day, then saved as `nutrition_days`, strength activities, `strength_sets` and
`strength_days`.

Every workbook and CSV is synthetic: invented days, foods, lifts and weights, with the export's sheet names and
headers, never values from a real export. The workbooks are written by `fixtures/xlsx_file.py` (dates as Excel serial
days with a date format, text as inline strings, numbers as numbers, the zip stored uncompressed).

- `read_export`, `read_csv` and `read_file` take the file as `file_base64` (standard base64). Their output is the
  `Export`: `source`, `first` and `last` (the days the file covers), `nutrition` (per day, the fields it sent, or
  `null` without a Quick Export sheet), `workouts` (or `null` without a Workout Log sheet) and `legs` (per day). Each
  workout adds the Python's derived `working_sets` (the count of sets that aren't warm-ups) and `volume_kg`; each
  set adds `warmup` and `legs` (its exercise name trains the legs).
- `read_csv` sniffs the delimiter among `,`, `;` and tab from the first 4096 characters (Python's `csv.Sniffer`),
  else reads it as commas.
- `save` imports the `earlier` files first (each base64, without a `today`, so their future days are stored), then
  `file_base64` with `today` (`null`: no day is in the future), into an empty store whose time zone is `time_zone`,
  all at `now`. Its output is what the store holds for
  the imported sources: `nutrition_days`, `activities` (`start` in UTC, with `utc_offset_min`), `strength_sets` and
  `strength_days`, each sorted by key, and `last_import`, the summary Settings shows (`text`).
- `leg_days` takes the stored `strength_days` rows and gives the leg sets per day, MacroFactor's own figures first.
- `without_duplicates` takes activities (`source`, `source_id`, `sport`, `start` in UTC, `utc_offset_min` or `null`)
  and `time_zone`, and gives the ones kept, by `source` and `source_id`.

Weights come in pounds (`0.45359237` kg each) or kilograms and energy in kcal or kJ (`1 / 4.184` kcal each);
values are rounded to 2 decimals with Python's `round` (ties to even on the binary value), volume to 1.

Errors: a file that can't be imported is `{"error": "<code>"}`, the code standing for the message the athlete sees:

| Code | Message |
| --- | --- |
| `empty_file` | The file is empty. |
| `not_a_workbook` | This file couldn't be opened as an .xlsx workbook. |
| `not_a_macrofactor_export` | This isn't a MacroFactor export: it has no Quick Export or Workout Log sheet. |
| `quick_export_without_date` | The Quick Export sheet has no Date column. |
| `workout_log_without_date_or_exercise` | The Workout Log sheet has no Date or Exercise column. |
| `no_days` | The export has no days in it. |
| `csv_not_utf8` | Upload a MacroFactor .xlsx export or a CSV file saved as UTF-8. |
| `csv_without_date_or_exercise` | The CSV needs a header row with at least date and exercise columns. |
| `csv_weight_unit_unknown` | Give the weight column a unit: weight (kg) or weight (lb). |
| `csv_without_rows` | The CSV has no rows with a date (YYYY-MM-DD) and an exercise. |

Tolerance: absolute `1e-9`. Every float is rounded by the Python, so the Rust rounds the same way.
"""

ERRORS = {
    "The file is empty.": "empty_file",
    "This file couldn't be opened as an .xlsx workbook.": "not_a_workbook",
    "This isn't a MacroFactor export: it has no Quick Export or Workout Log sheet.": "not_a_macrofactor_export",
    "The Quick Export sheet has no Date column.": "quick_export_without_date",
    "The Workout Log sheet has no Date or Exercise column.": "workout_log_without_date_or_exercise",
    "The export has no days in it.": "no_days",
    "Upload a MacroFactor .xlsx export or a CSV file saved as UTF-8.": "csv_not_utf8",
    "The CSV needs a header row with at least date and exercise columns.": "csv_without_date_or_exercise",
    "Give the weight column a unit: weight (kg) or weight (lb).": "csv_weight_unit_unknown",
    "The CSV has no rows with a date (YYYY-MM-DD) and an exercise.": "csv_without_rows",
}


# Running a case


def _b64(data: bytes) -> str:
    return base64.b64encode(data).decode("ascii")


def _file(value: str) -> bytes:
    return base64.b64decode(value)


def _instant(moment: datetime) -> str:
    return moment.astimezone(UTC).strftime("%Y-%m-%dT%H:%M:%SZ")


def _rejected(read):
    def run(input: dict) -> object:
        try:
            return _export(read(_file(input["file_base64"])))
        except mf.ImportRejected as e:
            raise Expected(ERRORS[str(e)]) from e

    return run


def _export(e: mf.Export) -> dict:
    return {
        "source": e.source,
        "first": e.first.isoformat(),
        "last": e.last.isoformat(),
        "nutrition": None
        if e.nutrition is None
        else {d.isoformat(): dict(sorted(v.items())) for d, v in sorted(e.nutrition.items())},
        "workouts": None if e.workouts is None else [_workout(w) for w in e.workouts],
        "legs": {
            d.isoformat(): {"leg_sets": leg.leg_sets, "leg_volume_kg": leg.leg_volume_kg, "source": leg.source}
            for d, leg in sorted(e.legs.items())
        },
    }


def _workout(w: mf.Workout) -> dict:
    return {
        "day": w.day.isoformat(),
        "name": w.name,
        "duration_s": w.duration_s,
        "working_sets": len(w.working_sets),
        "volume_kg": float(w.volume_kg),  # an int 0 when no working set has a weight
        "sets": [
            {
                "exercise": s.exercise,
                "set_type": s.set_type,
                "weight_kg": s.weight_kg,
                "reps": s.reps,
                "rir": s.rir,
                "warmup": s.warmup,
                "legs": s.legs,
            }
            for s in w.sets
        ],
    }


def _store(time_zone: str) -> Store:
    store = Store(":memory:")
    store.save_settings(Settings(timezone=time_zone))
    mf.ensure_tables(store)
    return store


def _rows(store: Store, sql: str, names: tuple[str, ...]) -> list[dict]:
    return [dict(zip(names, row, strict=True)) for row in store.db.execute(sql).fetchall()]


def _save(input: dict) -> object:
    tz = ZoneInfo(input["time_zone"])
    store = _store(input["time_zone"])
    now = datetime.fromisoformat(input["now"])
    today = date.fromisoformat(input["today"]) if input["today"] else None
    try:
        for earlier in input["earlier"]:
            mf.save(store, mf.read_file(_file(earlier)), tz, now=now)
        last = mf.save(store, mf.read_file(_file(input["file_base64"])), tz, now=now, today=today)
    except mf.ImportRejected as e:
        raise Expected(ERRORS[str(e)]) from e
    fields = ("source", "day", *mf.ALL_FIELDS)
    activities = _rows(
        store,
        "select source, source_id, sport, type_key, name, start, duration_s, utc_offset_min from activities "
        "order by source, source_id",
        ("source", "source_id", "sport", "type_key", "name", "start", "duration_s", "utc_offset_min"),
    )
    for a in activities:
        a["start"] = _instant(datetime.fromisoformat(a["start"]))
    sets = _rows(
        store,
        "select source, workout_id, position, exercise, set_type, warmup, weight_kg, reps, rir from strength_sets "
        "order by source, workout_id, position",
        ("source", "workout_id", "position", "exercise", "set_type", "warmup", "weight_kg", "reps", "rir"),
    )
    for s in sets:
        s["warmup"] = bool(s["warmup"])
    return {
        "last_import": {
            "at": _instant(last.at),
            "source": last.source,
            "first": last.first.isoformat(),
            "last": last.last.isoformat(),
            "workouts": last.workouts,
            "days": last.days,
            "skipped": last.skipped,
            "text": last.text(),
        },
        "nutrition_days": _rows(store, f"select {', '.join(fields)} from nutrition_days order by source, day", fields),
        "activities": activities,
        "strength_sets": sets,
        "strength_days": _rows(
            store,
            "select source, day, leg_sets, leg_volume_kg from strength_days order by source, day",
            ("source", "day", "leg_sets", "leg_volume_kg"),
        ),
    }


def _leg_days(input: dict) -> object:
    store = _store("UTC")
    with store.db:
        for row in input["strength_days"]:
            store.db.execute(
                "insert into strength_days (source, day, leg_sets, leg_volume_kg) values (?, ?, ?, ?)",
                (row["source"], row["day"], row["leg_sets"], row["leg_volume_kg"]),
            )
    return {
        d.isoformat(): {"leg_sets": leg.leg_sets, "leg_volume_kg": leg.leg_volume_kg, "source": leg.source}
        for d, leg in mf.leg_days(store).items()
    }


def _without_duplicates(input: dict) -> object:
    activities = [
        Activity(
            source=a["source"],
            source_id=a["source_id"],
            sport=a["sport"],
            type_key="",
            name=None,
            start=datetime.fromisoformat(a["start"]),
            duration_s=3600,
            utc_offset_min=a["utc_offset_min"],
        )
        for a in input["activities"]
    ]
    kept = mf.without_duplicates(activities, ZoneInfo(input["time_zone"]))
    return [{"source": a.source, "source_id": a.source_id} for a in kept]


# Synthetic exports: MacroFactor's sheet names and headers, invented values.

QUICK = [
    "Date",
    "Expenditure",
    "Trend Weight ({w})",
    "Weight ({w})",
    "Calories (kcal)",
    "Protein (g)",
    "Fat (g)",
    "Carbs (g)",
    "Steps",
    "Alcohol (g)",
    "Fiber (g)",
    "Sodium (mg)",
]
LOG = [
    "Date",
    "Workout Duration",
    "Workout",
    "Exercise",
    "Exercise Base Weight ({w})",
    "Set Type",
    "Weight ({w})",
    "Reps",
    "RIR",
    "Duration",
    "Distance short (m)",
    "Distance long (km)",
]
MUSCLES = [
    "Chest",
    "Quads",
    "Upper Back",
    "Glutes",
    "Lats",
    "Hamstrings",
    "Biceps",
    "Triceps",
    "Front Delts",
    "Side Delts",
    "Lower Back",
    "Abs",
    "Calves",
    "Upper Traps",
    "Rear Delts",
    "Forearms",
    "Obliques",
    "Abductors",
    "Adductors",
    "Neck",
    "Tibialis",
    "Serratus",
]

D1, D2, D3, D4, D5 = (date(2031, 5, d) for d in (5, 6, 7, 8, 9))

DAYS = [
    (D1, 2850, 171.2, 171.6, 2640, 155, 72, 310, 9400),
    (D2, 2790, 171.1, None, 2480, 142, None, 285, None),
    (D3, None, None, None, None, None, None, None, None),
]
LEG_DAY = [
    (D1, 3480, "Program (Lower A)", "Back Squat", "Warm-Up Set", 95, 8, None),
    (D1, 3480, "Program (Lower A)", "Back Squat", "Standard Set", 205, 5, 2),
    (D1, 3480, "Program (Lower A)", "Back Squat", "Standard Set", 205, 5, 1),
    (D1, 3480, "Program (Lower A)", "Romanian Deadlift", "Standard Set", 175, 8, 2),
    (D1, 3480, "Program (Lower A)", "Leg Curl", "Failure Set", 90, 11, 0),
    (D1, 3480, "Program (Lower A)", "Cable Crunch", "Standard Set", 60, 15, 2),
]
UPPER_DAY = [
    (D3, 2580, "Program (Upper A)", "Bench Press", "Warm-Up Set", 95, 8, None),
    (D3, 2580, "Program (Upper A)", "Bench Press", "Standard Set", 165, 6, 2),
    (D3, 2580, "Program (Upper A)", "Lat Pulldown", "Standard Set", 130, 10, 1),
]
MUSCLE_SETS = {
    D1: {"Quads": 2, "Glutes": 1.5, "Hamstrings": 2, "Calves": 0, "Abs": 1, "Adductors": 0.5},
    D3: {"Chest": 2, "Lats": 1, "Triceps": 1},
}
MUSCLE_VOLUME = {
    D1: {"Quads": 2050, "Glutes": 1537.5, "Hamstrings": 2390, "Abs": 900, "Adductors": 512.5},
    D3: {"Chest": 990, "Lats": 1300},
}


def workbook(
    days: list[tuple] | None = None,
    sets: list[tuple] | None = None,
    muscle_sets: dict[date, dict[str, float]] | None = None,
    muscle_volume: dict[date, dict[str, float]] | None = None,
    unit: str = "lb",
    log_dates_as_text: bool = True,
) -> bytes:
    """An export. ``days``: (date, expenditure, trend, weight, kcal, protein, fat, carbs, steps), None for an empty
    cell. ``sets``: (date, duration s, workout, exercise, set type, weight, reps, rir). A sheet given None is left
    out. MacroFactor's other sheets (the food log, the program) are there and never read."""
    sheets: list[tuple[str, list[list[object]]]] = []
    if days is not None:
        rows = [[h.format(w=unit) for h in QUICK]]
        rows += [[d, *values, None, 14.0, 2100.0] for d, *values in days]
        sheets.append(("Quick Export", rows))
    sheets.append(
        (
            "Food Log",
            [
                ["Date", "Time", "Food Name", "Serving Size", "Calories (kcal)", "Fat (g)", "Carbs (g)", "Protein (g)"],
                [D1, "08:00", "Invented porridge", "1 bowl", 320, 6, 55, 11],
            ],
        )
    )
    for title, values, suffix in (
        ("Muscle Groups - Sets", muscle_sets, "sets"),
        ("Muscle Groups - Volume", muscle_volume, unit),
    ):
        if values is not None:
            rows = [["Date", *(f"{m} ({suffix})" for m in MUSCLES)]]
            rows += [[d, *(row.get(m, 0) for m in MUSCLES)] for d, row in values.items()]
            sheets.append((title, rows))
    if sets is not None:
        rows = [[h.format(w=unit) for h in LOG]]
        for d, seconds, workout, exercise, set_type, weight, reps, rir in sets:
            day = d.isoformat() if log_dates_as_text else d
            rows.append([day, seconds, workout, exercise, 45, set_type, weight, reps, rir, None, None, None])
        sheets.append(("Workout Log", rows))
    sheets.append(("Active Program", [["Invented program", "4 weeks", "deload"]]))
    return xlsx_file(sheets)


def full_export(**kw) -> bytes:
    return workbook(DAYS, LEG_DAY + UPPER_DAY, MUSCLE_SETS, MUSCLE_VOLUME, **kw)


def csv(text: str, encoding: str = "utf-8") -> str:
    return _b64(text.encode(encoding))


def _export_cases() -> list[Case]:
    def case(name: str, description: str, data: bytes) -> Case:
        return Case(name, description, {"file_base64": _b64(data)})

    log_header = [h.format(w="lb") for h in LOG]
    return [
        case(
            "full_export_in_pounds",
            "Daily values, workouts and leg sets from the muscle-group sheets, all in pounds, stored in kilograms.",
            full_export(),
        ),
        case(
            "full_export_in_kilograms",
            "The same export in kilograms: weights kept as they are.",
            full_export(unit="kg"),
        ),
        case(
            "workout_log_dates_as_dates",
            "Workout Log dates as date cells rather than text read the same.",
            full_export(log_dates_as_text=False),
        ),
        case(
            "leg_sets_from_exercise_names",
            "Without the muscle-group sheets, leg sets and volume are counted from exercise names, warm-ups left out.",
            workbook(DAYS, LEG_DAY + UPPER_DAY),
        ),
        case(
            "muscle_sets_without_volume",
            "A sets sheet without a volume sheet: leg sets from the sheet, no leg volume.",
            workbook(DAYS, LEG_DAY + UPPER_DAY, MUSCLE_SETS),
        ),
        case(
            "muscle_sheets_miss_a_day",
            "A workout day the muscle-group sheets don't have, or have with no leg sets, is counted from names.",
            workbook(
                DAYS,
                [
                    *LEG_DAY,
                    (D2, 1800, "Extra legs", "Walking Lunge", "Standard Set", 50, 12, 2),
                    (D2, 1800, "Extra legs", "Calf Raise", "Standard Set", 140, 15, 1),
                    (D3, 2580, "Program (Upper A)", "Goblet Squat", "Standard Set", 60, 10, 2),
                ],
                {D1: MUSCLE_SETS[D1], D3: {"Chest": 1}},
                {D1: MUSCLE_VOLUME[D1], D3: {"Chest": 400}},
            ),
        ),
        case(
            "upper_day_volume_without_leg_sets",
            "A day whose leg columns have volume but no sets still has a leg day, with 0 sets.",
            workbook(DAYS, None, {D1: {"Quads": 0}}, {D1: {"Quads": 500}}),
        ),
        case(
            "muscle_sets_only",
            "An export with only the Muscle Groups - Sets sheet: no nutrition or workouts, leg sets per day.",
            workbook(None, None, MUSCLE_SETS),
        ),
        case("quick_export_only", "Only the Quick Export sheet: no workouts, no leg days.", workbook(DAYS)),
        case("workout_log_only", "Only the Workout Log: no nutrition.", workbook(None, LEG_DAY + UPPER_DAY)),
        case(
            "energy_in_kilojoules",
            "Expenditure and calories in kJ are stored in kcal.",
            xlsx_file(
                [
                    (
                        "Quick Export",
                        [
                            ["Date", "Expenditure (kJ)", "Calories (kJ)", "Protein (g)", "Steps (steps)"],
                            [D1, 11924.4, 10460, 150, 8000],
                            [D2, 4184, 1, 0, 0],
                        ],
                    )
                ]
            ),
        ),
        case(
            "column_aliases_first_wins",
            "Scale Weight, Energy and Carbohydrates are read as weight, calories and carbs; of two columns for one "
            "field, the first wins.",
            xlsx_file(
                [
                    (
                        "Quick Export",
                        [
                            [
                                "Date",
                                "Scale Weight (kg)",
                                "Weight (lb)",
                                "Energy (kcal)",
                                "Calories (kcal)",
                                "Carbohydrates (g)",
                                "Carbs (g)",
                                "Fat",
                            ],  # fmt: skip
                            [D1, 80.4, 999, 2400, 1, 280, 1, 66],
                        ],
                    )
                ]
            ),
        ),
        case(
            "unknown_units_ignored",
            "Columns in units the import doesn't know (stone, oz, a weight with no unit) are ignored.",
            xlsx_file(
                [
                    (
                        "Quick Export",
                        [
                            ["Date", "Weight (stone)", "Trend Weight", "Protein (oz)", "Fat (g)", "Calories (kcal)"],
                            [D1, 12.6, 80.1, 5, 70, 2500],
                        ],
                    )
                ]
            ),
        ),
        case(
            "messy_cells",
            "Numbers as text with thousands commas count; negative, text, boolean and empty cells, blank rows and "
            "rows without a valid date are skipped; a date with a time keeps its day.",
            xlsx_file(
                [
                    (
                        "Quick Export",
                        [
                            [*(h.format(w="kg") for h in QUICK[:9])],
                            [D1, "2,850", " 80.25 ", "80.5", "2,640.5", -5, "n/a", True, 9400.0],
                            [None, None, None, None, None, None, None, None, None],
                            ["2031-05-06 00:00:00", 2790, None, None, 2480],
                            ["2031-02-30", 2000, 80, 80, 2000, 100, 50, 200, 5000],
                            ["not a date", 2000, 80, 80, 2000, 100, 50, 200, 5000],
                            [D3],
                        ],
                    )
                ]
            ),
        ),
        case(
            "sheet_titles_and_headers_spaced",
            "Sheet titles and headers are matched without regard to case or extra spaces, units in any case.",
            xlsx_file(
                [
                    (
                        "  quick   EXPORT ",
                        [["  DATE ", "Trend   Weight ( LB )", "calories(KCAL)"], [D1, 170, 2500]],
                    ),
                    (
                        "Workout  Log",
                        [
                            ["date", "WORKOUT DURATION", "workout", "EXERCISE", "set type", "weight ( Kg )", "reps"],
                            [D1, 1200, "Pull", "Chin-Up", "standard set", 10, 8],
                        ],
                    ),
                ]
            ),
        ),
        case(
            "workouts_grouped_by_consecutive_rows",
            "A workout is a run of rows with the same date, name and duration: two on one day, and one name split "
            "by another is two workouts.",
            workbook(
                None,
                [
                    (D1, 1500, "Morning", "Push-Up", "Standard Set", None, 20, 2),
                    (D1, 1500, "Morning", "Push-Up", "Standard Set", None, 18, 1),
                    (D1, 2400, "Evening", "Front Squat", "Standard Set", 135, 6, 2),
                    (D1, 1500, "Morning", "Plank", "Standard Set", None, 1, None),
                    (D2, 1500, "Morning", "Plank", "Standard Set", None, 1, None),
                    (D2, 1600, "Morning", "Plank", "Standard Set", None, 1, None),
                ],
            ),
        ),
        case(
            "workout_without_duration_or_name",
            "No duration: 3 minutes a working set (at least one); no name: Strength.",
            workbook(
                None,
                [
                    (D1, None, None, "Leg Press", "Warm-Up Set", 90, 10, None),
                    (D1, None, None, "Leg Press", "Standard Set", 270, 10, 2),
                    (D1, None, None, "Leg Press", "Drop Set", 180, 12, 0),
                    (D2, 0, "Warm-ups", "Hip Thrust", "warmup", 95, 10, None),
                    (D3, "", "", "Box Jump", "Standard Set", None, 5, None),
                ],
            ),
        ),
        case(
            "set_types_and_leg_exercises",
            "Any set type with 'warm' in it is a warm-up; leg exercises are found by words in their names, "
            "underscores read as spaces.",
            workbook(
                None,
                [
                    (D1, 4200, "Mixed", exercise, set_type, 100, 8, 2)
                    for exercise, set_type in [
                        ("Bulgarian Split Squat", "Standard Set"),
                        ("leg_press", "Standard Set"),
                        ("Hack Squat Machine", "WARM UP"),
                        ("Nordic Curl", "Failure Set"),
                        ("Seated Calf Raise", "Myo-Rep Set"),
                        ("Hip Adductor", "Standard Set"),
                        ("Step-Up", "Standard Set"),
                        ("Good Morning", "Back-off warm set"),
                        ("Sled Push", "Standard Set"),
                        ("Bench Press", "Standard Set"),
                        ("Barbell Row", None),
                        ("Overhead Press", "Standard Set"),
                    ]
                ],
            ),
        ),
        case(
            "weight_without_unit_ignored",
            "A Workout Log weight column without a unit is ignored: the sets have no weight.",
            xlsx_file(
                [
                    (
                        "Workout Log",
                        [
                            ["Date", "Workout Duration", "Workout", "Exercise", "Set Type", "Weight", "Reps", "RIR"],
                            [D1, 1800, "Legs", "Back Squat", "Standard Set", 100, 5, 2],
                        ],
                    )
                ]
            ),
        ),
        case(
            "workout_rows_without_exercise_skipped",
            "Rows without a valid date or an exercise are skipped.",
            xlsx_file(
                [
                    (
                        "Workout Log",
                        [
                            log_header,
                            ["2031-05-05", 1800, "Legs", "", 45, "Standard Set", 100, 5, 2],
                            ["05/05/2031", 1800, "Legs", "Back Squat", 45, "Standard Set", 100, 5, 2],
                            ["2031-05-05", 1800, "Legs", "Back Squat", 45, "Standard Set", 100, 5, 2],
                        ],
                    )
                ]
            ),
        ),
        case("not_a_zip", "A file that starts like a zip but isn't one can't be opened.", b"PK\x03\x04 not a zip"),
        case(
            "no_macrofactor_sheets",
            "A workbook with none of the export's sheets isn't a MacroFactor export.",
            xlsx_file([("Something else", [["Date", "Value"], [D1, 1]])]),
        ),
        case(
            "quick_export_without_date",
            "A Quick Export sheet with no Date column is rejected.",
            xlsx_file([("Quick Export", [["Day", "Calories (kcal)"], [D1, 2000]])]),
        ),
        case(
            "workout_log_without_exercise",
            "A Workout Log sheet with no Exercise column is rejected.",
            xlsx_file([("Workout Log", [["Date", "Workout", "Reps"], [D1, "Legs", 5]])]),
        ),
        case(
            "no_days",
            "Sheets with headers and no rows: the export has no days.",
            xlsx_file([("Quick Export", [[h.format(w="kg") for h in QUICK]]), ("Workout Log", [log_header])]),
        ),
    ]


def _csv_cases() -> list[Case]:
    def case(name: str, description: str, text: str, encoding: str = "utf-8") -> Case:
        return Case(name, description, {"file_base64": csv(text, encoding)})

    return [
        case(
            "commas_in_kilograms",
            "Each row is that many sets; one workout per day and name, 3 minutes a set without a duration.",
            "date,exercise,sets,reps,weight (kg)\n"
            "2031-06-02,Back Squat,3,5,100\n"
            "2031-06-02,Bench Press,3,8,60\n"
            "2031-06-04,Deadlift,1,5,140\n",
        ),
        case(
            "semicolons_names_and_minutes",
            "Semicolons, the other column names, pounds, two named workouts on one day and their longest duration.",
            "Date;Exercise name;Sets;Repetitions;Weight (lb);Workout name;Minutes\n"
            "2031-06-02;Leg Press;2;10;300;Lower;50\n"
            "2031-06-02;Leg Curl;2;12;90;Lower;55\n"
            "2031-06-02;Pull-Up;3;8;;Upper;\n"
            "2031-06-03;Hip Thrust;3;10;225;Lower;40\n",
        ),
        case(
            "tabs",
            "Tab-separated with a duration column.",
            "day\texercise\treps\tduration\n2031-06-02\tLunge\t12\t20\n2031-06-02\tCrunch\t20\t\n",
        ),
        case(
            "byte_order_mark_and_crlf",
            "A UTF-8 byte order mark and Windows line endings read the same.",
            "﻿date,exercise,sets,reps\r\n2031-06-02,Goblet Squat,2,10\r\n",
        ),
        case(
            "weight_without_unit_is_kilograms",
            "A weight column without a unit is in kilograms.",
            "date,exercise,weight,reps\n2031-06-02,Front Squat,82.5,5\n",
        ),
        case(
            "sets_capped",
            "Sets are whole, at least 1 and at most 50; a negative or empty count is 1.",
            "date,exercise,sets\n"
            "2031-06-02,Plank,80\n"
            "2031-06-03,Plank,0\n"
            "2031-06-04,Plank,2.7\n"
            "2031-06-05,Plank,-3\n"
            "2031-06-06,Plank,\n",
        ),
        case(
            "rows_skipped",
            "Rows without a valid date or an exercise are skipped; a date with a time keeps its day.",
            "date,exercise,reps\n"
            "2031-06-02T18:30:00,Step Up,10\n"
            "2031-02-30,Squat,5\n"
            "June 3,Squat,5\n"
            "2031-06-03,,5\n"
            "2031-06-04,Row,abc\n",
        ),
        case(
            "quoted_fields_and_sorted_workouts",
            "Quoted fields keep their commas; workouts come sorted by day, then name.",
            "date,workout,exercise,reps\n"
            '2031-06-05,"Pull, heavy",Chin-Up,6\n'
            "2031-06-02,B,Squat,5\n"
            "2031-06-02,A,Deadlift,5\n",
        ),
        case(
            "missing_exercise_column",
            "A header without an exercise column is rejected.",
            "date,sets,reps\n2031-06-02,3,5\n",
        ),
        case(
            "weight_in_unknown_unit",
            "A weight column in a unit the import doesn't know is rejected.",
            "date,exercise,weight (stone)\n2031-06-02,Squat,10\n",
        ),
        case(
            "no_rows",
            "A header and no usable rows is rejected.",
            "date,exercise\n2031-06-02,\n",
        ),
        case(
            "not_utf8",
            "A file in Latin-1 with an accent isn't UTF-8.",
            "date,exercise\n2031-06-02,Développé\n",
            "latin-1",
        ),
    ]


def _file_cases() -> list[Case]:
    return [
        Case("empty", "An empty file is rejected.", {"file_base64": ""}),
        Case("only_whitespace", "A file of spaces and newlines is empty.", {"file_base64": csv(" \n\t\n")}),
        Case(
            "xlsx_by_content",
            "A file starting with the zip signature is read as an export.",
            {"file_base64": _b64(workbook(DAYS[:1]))},
        ),
        Case(
            "csv_by_content",
            "Anything else is read as a CSV.",
            {"file_base64": csv("date,exercise\n2031-06-02,Squat\n")},
        ),
    ]


VANCOUVER = "America/Vancouver"
NOW = "2031-05-20T16:00:00Z"


def _save_cases() -> list[Case]:
    def case(name: str, description: str, data: bytes, *, earlier=(), tz=VANCOUVER, today="2031-05-20") -> Case:
        return Case(
            name,
            description,
            {
                "file_base64": _b64(data),
                "earlier": [_b64(e) for e in earlier],
                "time_zone": tz,
                "now": NOW,
                "today": today,
            },
        )

    rest = [(D4, 2700, 170.5, 170.0, 2300, 150, 60, 250, 7000), (D5, 2650, 170.4, 170.2, 2200, 148, 65, 240, 6000)]
    return [
        case(
            "export",
            "An export saves its nutrition days, one strength activity at local noon per workout with its sets, and "
            "its leg days.",
            full_export(),
        ),
        case(
            "export_in_a_zone_ahead_of_utc",
            "Local noon in a zone ahead of UTC is the morning in UTC.",
            workbook(None, LEG_DAY),
            tz="Pacific/Auckland",
        ),
        case(
            "two_workouts_on_one_day",
            "Workouts on one day are numbered in file order.",
            workbook(
                None,
                [
                    (D2, 1200, "Morning", "Push-Up", "Standard Set", None, 20, 2),
                    (D2, 2400, "Evening", "Front Squat", "Standard Set", 135, 6, 2),
                ],
            ),
        ),
        case(
            "csv",
            "A workout CSV is saved under its own source, without nutrition.",
            b"date,exercise,sets,reps,weight (kg)\n2031-05-05,Back Squat,2,5,100\n2031-05-07,Bench Press,1,8,60\n",
        ),
        case(
            "implausible_values_and_future_days_skipped",
            "Values no person can have and days after today are skipped and counted; a day left empty isn't saved.",
            xlsx_file(
                [
                    (
                        "Quick Export",
                        [
                            [h.format(w="kg") for h in QUICK[:9]],
                            [D1, 2800, 80.2, 5, 25000, 150, 70, 300, 9000],
                            [D2, None, None, 0, None, None, None, None, 300000],
                            [D3, 2700, 80.1, 80.3, 2400, 140, 60, 280, 8000],
                        ],
                    )
                ]
            ),
            today=D2.isoformat(),
        ),
        case(
            "earlier_future_days_removed",
            "Days after today that an earlier import stored are removed by the next import.",
            workbook(DAYS[:1]),
            earlier=[workbook(DAYS)],
            today=D1.isoformat(),
        ),
        case(
            "no_today",
            "Without today, no day is in the future.",
            workbook(DAYS),
            today=None,
        ),
        case(
            "reimport_replaces_overlapping_days",
            "A second export replaces what the first stored for the days it covers and keeps the others.",
            workbook(
                [(D3, 2600, 170.8, 170.6, 2350, 145, 66, 260, 8100), rest[0]],
                [(D3, 1800, "Program (Upper B)", "Incline Press", "Standard Set", 135, 8, 2)],
            ),
            earlier=[
                workbook(DAYS + rest, LEG_DAY + UPPER_DAY + [(D5, 2000, "Legs", "Squat", "Standard Set", 185, 5, 2)])
            ],
        ),
        case(
            "nutrition_only_keeps_workouts",
            "An export without a Workout Log leaves the workouts and leg days earlier imports stored.",
            workbook(DAYS),
            earlier=[full_export()],
        ),
        case(
            "csv_and_export_kept_apart",
            "A CSV and an export covering the same days each keep their own workouts.",
            workbook(None, UPPER_DAY),
            earlier=[b"date,exercise,sets,reps\n2031-05-07,Squat,3,5\n"],
        ),
        case(
            "across_years",
            "A file across New Year: the summary names the first day's year.",
            workbook(
                [(date(2030, 12, 30), 2500, 75.0, 75.2, 2300, 140, 60, 260, 5000)],
                [(date(2031, 1, 2), 1800, "Legs", "Squat", "Standard Set", 100, 5, 2)],
                unit="kg",
            ),  # fmt: skip
        ),
        case(
            "one_day_of_nutrition",
            "A nutrition-only export of one day: the summary counts days of nutrition.",
            workbook(DAYS[:1]),
        ),
        case(
            "nothing_saved",
            "A file whose only day is after today: no workouts, no days.",
            workbook([(D5, 2600, 170.0, 170.0, 2300, 140, 60, 250, 6000)]),
            today=D1.isoformat(),
        ),
    ]


def _leg_days_cases() -> list[Case]:
    def row(source: str, day: date, sets: float, volume: float | None) -> dict:
        return {"source": source, "day": day.isoformat(), "leg_sets": sets, "leg_volume_kg": volume}

    return [
        Case("nothing", "No rows, no leg days.", {"strength_days": []}),
        Case(
            "one_source",
            "Each day's leg sets and volume, by day.",
            {"strength_days": [row("macrofactor", D3, 2, None), row("macrofactor", D1, 4.5, 1694.3)]},
        ),
        Case(
            "macrofactor_first",
            "On a day both sources have, MacroFactor's figures win; a day only the CSV has keeps the CSV's.",
            {
                "strength_days": [
                    row("workouts-csv", D1, 3, 300.0),
                    row("macrofactor", D1, 4.5, 1694.3),
                    row("workouts-csv", D2, 6, 720.0),
                    row("macrofactor", D3, 2, 1000.0),
                    row("workouts-csv", D3, 5, None),
                ]
            },
        ),
    ]


def _without_duplicates_cases() -> list[Case]:
    def act(source: str, source_id: str, sport: str, start: str, offset: int | None) -> dict:
        return {"source": source, "source_id": source_id, "sport": sport, "start": start, "utc_offset_min": offset}

    imported = act("macrofactor", "2031-05-05#1", "strength", "2031-05-05T19:00:00Z", -420)
    second = act("macrofactor", "2031-05-05#2", "strength", "2031-05-05T19:00:00Z", -420)
    csv_one = act("workouts-csv", "2031-05-05#1", "strength", "2031-05-05T19:00:00Z", -420)
    return [
        Case(
            "no_watch_strength",
            "Without another source's strength activity everything is kept.",
            {
                "time_zone": VANCOUVER,
                "activities": [imported, act("garmin", "g1", "run", "2031-05-05T14:00:00Z", -420)],
            },
        ),
        Case(
            "watch_records_the_same_workout",
            "A watch strength activity on the day drops one imported workout that day.",
            {
                "time_zone": VANCOUVER,
                "activities": [act("garmin", "g1", "strength", "2031-05-06T01:30:00Z", -420), imported, second],
            },
        ),
        Case(
            "csv_workout_dropped_too",
            "Workouts from the CSV are imported too and dropped the same way.",
            {
                "time_zone": VANCOUVER,
                "activities": [csv_one, act("garmin", "g1", "strength", "2031-05-05T15:00:00Z", -420)],
            },
        ),
        Case(
            "another_day_kept",
            "A watch strength activity the next local day keeps this day's imported workout.",
            {
                "time_zone": VANCOUVER,
                "activities": [imported, act("garmin", "g1", "strength", "2031-05-06T07:30:00Z", -420)],
            },
        ),
        Case(
            "day_from_own_offset",
            "The day is local by each activity's own offset, else by the time zone.",
            {
                "time_zone": "UTC",
                "activities": [
                    act("garmin", "g1", "strength", "2031-05-06T03:30:00Z", -420),
                    act("macrofactor", "2031-05-05#1", "strength", "2031-05-05T12:00:00Z", None),
                    act("garmin", "g2", "strength", "2031-05-07T03:30:00Z", None),
                    act("macrofactor", "2031-05-06#1", "strength", "2031-05-06T19:00:00Z", -420),
                ],
            },
        ),
    ]


FUNCTIONS = [
    Function("read_export", _rejected(mf.read_export), _export_cases()),
    Function("read_csv", _rejected(mf.read_csv), _csv_cases()),
    Function("read_file", _rejected(mf.read_file), _file_cases()),
    Function("save", _save, _save_cases()),
    Function("leg_days", _leg_days, _leg_days_cases()),
    Function("without_duplicates", _without_duplicates, _without_duplicates_cases()),
]
