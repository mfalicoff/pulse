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

## Functions

- `read_export/`: `full_export_in_pounds`, `full_export_in_kilograms`, `workout_log_dates_as_dates`, `leg_sets_from_exercise_names`, `muscle_sets_without_volume`, `muscle_sheets_miss_a_day`, `upper_day_volume_without_leg_sets`, `muscle_sets_only`, `quick_export_only`, `workout_log_only`, `energy_in_kilojoules`, `column_aliases_first_wins`, `unknown_units_ignored`, `messy_cells`, `sheet_titles_and_headers_spaced`, `workouts_grouped_by_consecutive_rows`, `workout_without_duration_or_name`, `set_types_and_leg_exercises`, `weight_without_unit_ignored`, `workout_rows_without_exercise_skipped`, `not_a_zip`, `no_macrofactor_sheets`, `quick_export_without_date`, `workout_log_without_exercise`, `no_days`
- `read_csv/`: `commas_in_kilograms`, `semicolons_names_and_minutes`, `tabs`, `byte_order_mark_and_crlf`, `weight_without_unit_is_kilograms`, `sets_capped`, `rows_skipped`, `quoted_fields_and_sorted_workouts`, `missing_exercise_column`, `weight_in_unknown_unit`, `no_rows`, `not_utf8`
- `read_file/`: `empty`, `only_whitespace`, `xlsx_by_content`, `csv_by_content`
- `save/`: `export`, `export_in_a_zone_ahead_of_utc`, `two_workouts_on_one_day`, `csv`, `implausible_values_and_future_days_skipped`, `earlier_future_days_removed`, `no_today`, `reimport_replaces_overlapping_days`, `nutrition_only_keeps_workouts`, `csv_and_export_kept_apart`, `across_years`, `one_day_of_nutrition`, `nothing_saved`
- `leg_days/`: `nothing`, `one_source`, `macrofactor_first`
- `without_duplicates/`: `no_watch_strength`, `watch_records_the_same_workout`, `csv_workout_dropped_too`, `another_day_kept`, `day_from_own_offset`

## Generating

Generated by `apps/planner/src/tri_planner/fixtures/macrofactor.py`; never edit these files by hand. From `apps/planner`:

```bash
uv run python -m tri_planner.fixtures            # write every module's fixtures
uv run python -m tri_planner.fixtures --check    # fail when they are out of date
```
