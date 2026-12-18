# Pulse planner

tri-planner's planning code, run headless: the season plan counted back from race day, each week solved as a
constraint problem with OR-Tools CP-SAT, the adaptation rules and the workout library. Pulse's backend
(`apps/backend`) calls it behind the internal planner contract (`contracts/planner.yaml`), served by `pulse-planner`;
it has no web pages of its own.

```bash
uv sync
uv run pytest -n auto
uv run ruff check . && uv run ruff format --check .
uv run pulse-planner          # serve /solve-week, /build-plan and /adapt on 127.0.0.1:8000
```

[AGENTS.md](AGENTS.md) maps every module and lists the planner's rules.
