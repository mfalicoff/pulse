# Fixtures

Golden inputs and the outputs the Python in `apps/planner` gives for them. While a module is ported to Rust, the
Rust version must reproduce every fixture of that module before it replaces the Python
([architecture.md, "Rust first, ported gradually"](../../docs/pulse/architecture.md#rust-first-ported-gradually)).
The Python is deleted only after the Rust version has run in production for two weeks without a fixture difference.

## Layout

```
contracts/fixtures/
  <module>/                  one folder per ported Python module: zones, load, readiness, nutrition, workouts…
    README.md                what the cases cover, the generator command and the float tolerance
    <function>/              one folder per function or entry point the Rust must reproduce
      <case>.json            one case
  planner/                   the planner contract's cases, by endpoint
    solve-week/<case>.json
    build-plan/<case>.json
    adapt/<case>.json
```

Names are `snake_case` (endpoints keep their path, `solve-week`). `<module>` is the Python module's name in
`apps/planner/src/tri_planner/`; `<function>` is the Python function's name; `<case>` says what the case is about
(`ftp_250_power_zones`, `missed_long_run`).

Each case is one JSON object:

```json
{
  "description": "What this case checks, in one sentence.",
  "input": { "ftp_w": 250 },
  "output": { "zones": [{ "name": "Z1", "low_w": 0, "high_w": 137 }] }
}
```

- `input`: the function's arguments by name, or for `planner/` the request body.
- `output`: what the Python returned, or for `planner/` the response body. An expected error is
  `{"error": "<code>"}`.
- `description`: optional, one sentence.

No other keys. The values follow the conventions in [../README.md](../README.md#conventions): `snake_case` names, ISO
dates, `HH:MM` clock times, minutes, metric units.

## Generating

Fixtures are generated from `apps/planner`, never written or edited by hand. Each module's generator lives in
`apps/planner` and its command is in the module's `README.md`. Today that is `tri_planner.fixtures`, for `zones`,
`load`, `readiness`, `nutrition`, `macrofactor`, `watch_workouts`, `send_workouts`, `fit_workout` and `matching`: `uv run python -m
tri_planner.fixtures` in `apps/planner` writes them, and the planner's tests fail when the committed files no longer
match the Python. Generators are deterministic, so running one twice gives the same files:

- every input is invented data, never a real person's (no real activities, heart rate, sleep, weight, food, cycle
  data or locations);
- no clock, randomness or network: "today" is an input, the solver runs with its fixed seed and worker count;
- files are written as UTF-8 JSON with keys sorted, two-space indent and a final newline, so diffs are readable.

A change to a ported rule changes the Python, regenerates its fixtures and changes the Rust in the same pull request.
A fixture diff in a pull request is a behaviour change and is reviewed as one.

## Comparing

The Rust test for a module loads every case under its folder, calls the matching function with `input` and compares
the result with `output`:

- objects by key, ignoring key order; a key missing on either side is a difference;
- arrays in order;
- strings, booleans, integers and `null` exactly;
- floats within the module's tolerance, stated in its `README.md` and in the test (absolute `1e-9` when it states
  none). A tolerance covers rounding differences, never a different formula.

A failing case names its file and the JSON path of the first difference. Every case passes before a port merges; a
case is never skipped.

`scripts/check_contracts.py` checks this layout (folders, file names, keys, valid JSON) on every pull request.
