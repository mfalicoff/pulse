# planner

The planner contract's cases ([`../../planner.yaml`](../../planner.yaml)), by endpoint: each `input` is a request body
and each `output` the headless planner API's response body, or `{"error": "<code>"}` for a 422.

| Folder | What the cases cover |
| --- | --- |
| `build-plan/` | A plan from a race goal with no history, a late start from measured training and a finished week, a goal time realistic, out of reach and without thresholds to judge it by (the realism check, `goal_check`), and a race too soon for a plan |
| `solve-week/` | A week before it starts; Tuesday after Monday's sessions were done; rain all Wednesday; red readiness today; a draft pin kept; a hard Sunday before; one plan with the load before it, its load budget reported; two plans sharing a load budget; no active plan; a `week_start` that isn't a Monday |
| `adapt/` | A key session missed, and one logged as skipped; red readiness easing today's hard sessions; deep fatigue cutting next week's hours; a fast ramp holding them; under-fuelling raising carbohydrate; nothing to change |

Every input is invented: default settings (which have no race and no other activities) with a made-up goal and time zone, made-up readiness, activities and
forecasts. Some inputs are built from earlier answers (a week's placements are the `/build-plan` and `/solve-week`
answers for it), so the cases follow the planner when it changes.

Generate them from `apps/planner`:

```bash
uv run python -m tri_planner.planner_fixtures           # write every case
uv run python -m tri_planner.planner_fixtures --check   # exit 1 if a file differs from what the planner answers now
```

`tests/test_planner_api.py` fails when a case differs, and checks each case's input and output against
`planner.yaml`. The solver runs deterministically (one worker, a fixed seed, a deterministic time limit), so the
same request gives the same answer on any machine.

Tolerance: the default, absolute `1e-9` for floats.
