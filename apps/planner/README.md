# Pulse planner

tri-planner's planning code, run headless: the season plan counted back from race day, each week solved as a
constraint problem with OR-Tools CP-SAT, the adaptation rules and the workout library. Pulse's backend
(`apps/backend`) will call it behind the internal planner contract; it has no web pages of its own.

```bash
uv sync
uv run pytest -n auto
uv run ruff check . && uv run ruff format --check .
```

[AGENTS.md](AGENTS.md) maps every module and lists the planner's rules.
