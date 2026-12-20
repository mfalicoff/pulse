"""The headless planner API, `pulse-planner`: the internal planner contract (`contracts/planner.yaml`) over HTTP.

`pulse-api` calls it on localhost or the compose network; it is never exposed. Three endpoints, each a pure function of
its request:

- ``POST /solve-week``: one week placed (`planner.plan_week`, the CP-SAT scheduler), with why it is as it is.
- ``POST /build-plan``: a plan's weeks from its goal (`plan.season`), each with its sessions.
- ``POST /adapt``: the adaptation rules (`adaptation.evaluate`) over a week as solved and what was done.

It stores nothing and reads no clock: "today" and "now" are in the request. Every solve runs
`scheduler.DETERMINISTIC` (one worker, a fixed seed, a deterministic time limit), so the same request always gives the
same response, and `contracts/fixtures/planner/` captures them (`scripts/planner_fixtures.py`).

The handlers (`solve_week`, `build_plan`, `adapt`) take and return JSON-ready dicts; `handle` routes a request to them
and `main` serves them with the standard library's HTTP server. Logs say which endpoint ran, its status and how long
it took, never what was in the request.
"""

from __future__ import annotations

import dataclasses
import json
import logging
import os
import time as clock_time
from collections.abc import Callable
from datetime import UTC, date, datetime, time, timedelta
from enum import Enum
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field, ValidationError, field_validator, model_validator

from . import scheduler
from .adaptation import Signals, evaluate
from .logs import describe_failure
from .matching import Result, Status, WeekActuals
from .multi_plan import Budget, Combined, PlanPart, budget, combine, plan_name, report
from .nutrition import LowIntake
from .plan import Session, Sport, Week, is_past, phase_notes, season
from .planner import WeekEdits, day_before, plan_week, week_sessions, week_windows
from .races import CUSTOM, REGISTRY, goal_check, race_pace, race_type
from .readiness import Level
from .running import EVENT, TEMPLATES, threshold_from
from .scheduler import DayBefore, Leg, Pin, Placement, Schedule, blocking_event, placement_place
from .settings import DAY_FULL, FinishedWeek, RecentRace, RunPlan, Settings, StartingVolume, Window
from .store import SessionLog
from .weather import Forecast, Hour, hour_weather, penalties, reasons
from .workouts import describe, for_session

log = logging.getLogger("tri_planner.planner_api")

# The largest request body read, in bytes. A season's settings and a week's edits are a few kilobytes.
MAX_BODY = 4 * 1024 * 1024


class InvalidRequest(Exception):
    """The request doesn't match the contract: answered 422 with ``code`` and a message that names fields, never
    their values."""

    def __init__(self, code: str, message: str) -> None:
        super().__init__(message)
        self.code = code
        self.message = message


# --- JSON out ----------------------------------------------------------------------------------------------------


def to_json(value: Any) -> Any:
    """``value`` as the contract writes it: dates ISO, clock times ``HH:MM``, enums by value, dataclasses and models
    as objects, tuples and sets as arrays (sets sorted)."""
    if isinstance(value, Enum):
        return value.value
    if isinstance(value, datetime):
        return value.isoformat()
    if isinstance(value, date):
        return value.isoformat()
    if isinstance(value, time):
        return f"{value.hour:02d}:{value.minute:02d}"
    if isinstance(value, BaseModel):
        return to_json(value.model_dump())
    if dataclasses.is_dataclass(value) and not isinstance(value, type):
        return {f.name: to_json(getattr(value, f.name)) for f in dataclasses.fields(value)}
    if isinstance(value, dict):
        return {str(to_json(k)): to_json(v) for k, v in value.items()}
    if isinstance(value, list | tuple):
        return [to_json(v) for v in value]
    if isinstance(value, set | frozenset):
        return sorted(to_json(v) for v in value)
    return value


# --- Requests ----------------------------------------------------------------------------------------------------


class _In(BaseModel):
    model_config = ConfigDict(extra="ignore", arbitrary_types_allowed=True)


class Goal(_In):
    """A plan's goal: a race, its type and date, and when the plan starts. It sets the race fields of `Settings`."""

    kind: Literal["race"] = "race"
    race_type: str
    race_name: str | None = None
    race_date: date
    plan_start: date
    goal_seconds: int | None = None
    custom_legs_km: dict[str, float] | None = None

    @field_validator("race_type")
    @classmethod
    def _known(cls, v: str) -> str:
        if v != CUSTOM and v not in REGISTRY:
            raise ValueError("unknown race type")
        return v

    def apply(self, settings: Settings) -> Settings:
        update: dict[str, Any] = {
            "race_type": self.race_type,
            "race_date": self.race_date,
            "plan_start": self.plan_start,
            "goal_seconds": self.goal_seconds,
        }
        if self.race_name is not None:
            update["race_name"] = self.race_name
        if self.custom_legs_km is not None:
            update["custom_legs_km"] = self.custom_legs_km
        return _settings({**settings.model_dump(), **update, "run_plan": None}, "goal")


class RunGoal(_In):
    """A running plan's goal: its template from the catalogue (`running.TEMPLATES`), when it starts, how it ends (a
    race, an end date, or open-ended) and the template's inputs. It sets the race fields of `Settings` and
    `Settings.run_plan`."""

    kind: Literal["run"]
    template: str
    plan_start: date
    # A race on this date ends the plan (an event).
    race_date: date | None = None
    race_name: str | None = None
    # The plan's last day without a race (a performance's date, a habit's end); neither: open-ended or the template's
    # usual length.
    end_date: date | None = None
    goal_seconds: int | None = Field(default=None, ge=60, le=24 * 3600)
    distance_km: float | None = Field(default=None, gt=0, le=100)
    days_per_week: int | None = Field(default=None, ge=2, le=7)
    long_run_day: int | None = Field(default=None, ge=0, le=6)
    weekly_km: float | None = Field(default=None, gt=0, le=250)
    run_minutes: int | None = Field(default=None, ge=0, le=60)
    weeks_off: int | None = Field(default=None, ge=0, le=104)
    recent_race: RecentRace | None = None

    @field_validator("template")
    @classmethod
    def _known(cls, v: str) -> str:
        if v not in TEMPLATES:
            raise ValueError("unknown running plan template")
        return v

    @model_validator(mode="after")
    def _one_end(self) -> RunGoal:
        if self.race_date is not None and self.end_date is not None:
            raise ValueError("a race date and an end date")
        return self

    def apply(self, settings: Settings) -> Settings:
        template = TEMPLATES[self.template]
        if self.race_date is not None and EVENT not in template.goals:
            raise InvalidRequest("invalid_goal", f"A {template.label} plan has no race: send an end date instead.")
        plan = RunPlan(
            template=self.template,
            days=self.days_per_week,
            long_run_day=self.long_run_day,
            distance_km=self.distance_km,
            end=self.end_date,
            weekly_km=self.weekly_km,
            run_minutes=self.run_minutes,
            weeks_off=self.weeks_off,
            recent_race=self.recent_race,
        )
        update: dict[str, Any] = {
            "race_type": self.template,
            "race_date": self.race_date,
            "plan_start": self.plan_start,
            "goal_seconds": self.goal_seconds,
            "race_name": self.race_name or "",
            "run_plan": plan.model_dump(),
        }
        if settings.run_threshold_s_per_km is None and self.recent_race is not None:
            # Paces from the recent race until a threshold pace is set (`running.threshold_from`).
            update["run_threshold_s_per_km"] = threshold_from(settings.model_copy(update={"run_plan": plan}))
        return _settings({**settings.model_dump(), **update}, "goal")


# A plan's goal, by its kind: a triathlon's race or a running plan.
AnyGoal = Annotated[Goal | RunGoal, Field(discriminator="kind")]


# The most active plans one week's solve takes (plans.md, "Several plans at once").
MAX_PLANS = 4


class WeekPlan(_In):
    """One active plan's week, as `/build-plan` returned it, with the plan's goal."""

    plan_id: str = Field(min_length=1, pattern=r"^[^/]+$")
    # The plan's priority among the user's active plans: the primary plan's sessions go first (`multi_plan`).
    priority: Literal["primary", "secondary"] = "primary"
    # How the week's words name the plan ("Spring half marathon"); else its race's name.
    name: str | None = None
    goal: AnyGoal | None = None
    week: Week


class DoneActivity(_In):
    id: str
    sport: str
    date: date
    start: time
    minutes: int = Field(ge=0)
    session_id: str | None = None


class DayLoad(_In):
    date: date
    tss: float = Field(ge=0)


class DayReadiness(_In):
    date: date
    level: Level


class ForecastHour(_In):
    date: date
    hour: int = Field(ge=0, le=23)
    temperature_c: float | None = None
    feels_like_c: float | None = None
    precipitation_mm: float = 0.0
    rain_probability: float = Field(default=0.0, ge=0, le=100)
    snowfall_cm: float = 0.0
    wind_kmh: float = 0.0
    weather_code: int = 0


class DraftPin(_In):
    """Where the user put a session in a draft week (`scheduler.Pin`). Without a window and start it is a pin to the
    day: the solve takes the first of the day's windows that keeps it there (`_day_pins`)."""

    session_id: str
    day: int = Field(ge=0, le=6)
    window: str | None = None
    start: time | None = None
    minutes: int | None = Field(default=None, ge=0)
    indoor: bool | None = None
    exact: bool = False
    legs: tuple[Leg, ...] = ()

    @model_validator(mode="after")
    def _window_and_start(self) -> DraftPin:
        if (self.window is None) != (self.start is None):
            raise ValueError("a pin has both a window and a start, or neither")
        if self.window is None and (self.exact or self.legs):
            raise ValueError("a pin to a day has no exact time and no commute legs")
        return self

    def at(self, window: Window) -> DraftPin:
        """This pin to a day, in ``window`` from its start."""
        return self.model_copy(update={"window": window.name, "start": window.start})

    def pin(self) -> Pin:
        assert self.window is not None and self.start is not None, "a pin to a day is resolved first"
        return Pin(self.day, self.window, self.start, self.minutes, self.indoor, self.legs, self.exact)


class SolveWeekRequest(_In):
    week_start: date
    today: date
    now: time
    settings: dict[str, Any]
    plans: list[WeekPlan] = Field(max_length=MAX_PLANS)
    day_before: DayBefore | None = None
    recent_load: list[DayLoad] = Field(default_factory=list)
    readiness: list[DayReadiness] = Field(default_factory=list)
    done: list[DoneActivity] = Field(default_factory=list)
    edits: dict[str, Any] | None = None
    pins: list[DraftPin] = Field(default_factory=list)
    previous: list[Placement] | None = None
    forecast: list[ForecastHour] = Field(default_factory=list)

    @field_validator("week_start")
    @classmethod
    def _monday(cls, v: date) -> date:
        if v.weekday() != 0:
            raise ValueError("not a Monday")
        return v

    @model_validator(mode="after")
    def _same_week(self) -> SolveWeekRequest:
        if any(p.week.start != self.week_start for p in self.plans):
            raise ValueError("a plan's week doesn't start on week_start")
        return self

    @field_validator("plans")
    @classmethod
    def _one_primary(cls, v: list[WeekPlan]) -> list[WeekPlan]:
        if sum(p.priority == "primary" for p in v) > 1:
            raise ValueError("more than one primary plan")
        if len({p.plan_id for p in v}) < len(v):
            raise ValueError("a plan is sent twice")
        return v


class BuildPlanRequest(_In):
    today: date
    settings: dict[str, Any]
    goal: AnyGoal
    finished_weeks: list[FinishedWeek] | None = None
    starting_volume: StartingVolume | None = None


class SessionResult(_In):
    session_id: str
    status: Status
    # The user logged it by hand (skipped, or done): a missed key session they skipped says so.
    logged: bool = False


class Fuelling(_In):
    """The last 7 days' intake when enough days were well under expenditure (`nutrition.under_fuelled`)."""

    last: date
    logged: list[date]
    low: list[date]


class AdaptSignals(_In):
    readiness: list[DayReadiness]
    form: float | None = None
    ramp: float | None = None
    fuelling: Fuelling | None = None


class AdaptWeek(_In):
    plan: WeekPlan
    edits: dict[str, Any] | None = None
    placements: list[Placement] = Field(default_factory=list)
    dropped: list[Session] = Field(default_factory=list)
    results: list[SessionResult] = Field(default_factory=list)


class AdaptRequest(_In):
    today: date
    settings: dict[str, Any]
    signals: AdaptSignals
    weeks: list[AdaptWeek] = Field(min_length=1, max_length=2)

    @model_validator(mode="after")
    def _consecutive(self) -> AdaptRequest:
        if len(self.weeks) == 2 and self.weeks[1].plan.week.start != self.weeks[0].plan.week.start + timedelta(7):
            raise ValueError("the second week isn't the week after the first")
        return self


def _where(loc: tuple[int | str, ...], prefix: str = "") -> str:
    path = ".".join(str(p) for p in loc)
    return f"{prefix}.{path}" if prefix and path else prefix or path


def _invalid(e: ValidationError, prefix: str = "") -> InvalidRequest:
    """The fields that are wrong and what kind of wrong, never the values sent."""
    fields = [f"{_where(err['loc'], prefix) or 'body'} ({err['type']})" for err in e.errors()[:10]]
    return InvalidRequest("invalid_request", "Invalid fields: " + ", ".join(fields))


def _parse[T: BaseModel](model: type[T], body: Any) -> T:
    if not isinstance(body, dict):
        raise InvalidRequest("invalid_request", "The body is not a JSON object.")
    try:
        return model.model_validate(body)
    except ValidationError as e:
        raise _invalid(e) from None


def _settings(data: dict[str, Any], prefix: str = "settings") -> Settings:
    try:
        return Settings.model_validate(data)
    except ValidationError as e:
        raise _invalid(e, prefix) from None


def _edits(data: dict[str, Any] | None, prefix: str) -> WeekEdits | None:
    if data is None:
        return None
    try:
        return WeekEdits.model_validate(data)
    except ValidationError as e:
        raise _invalid(e, prefix) from None


def _require_race(settings: Settings) -> None:
    """Settings have no race by default: a request that plans needs one, from its goal or its settings. A running plan
    needs only its start: its end may be a date, its template's usual length or none."""
    if settings.run_plan is not None and settings.plan_start is not None:
        return
    if settings.race_date is None or settings.plan_start is None:
        raise InvalidRequest("invalid_goal", "A plan needs a race date and a start date: send its goal.")


def _season(settings: Settings) -> list[Week]:
    _require_race(settings)
    try:
        return season(settings)
    except ValueError as e:  # the plan's length: the message states the rule, not the user's data
        raise InvalidRequest("invalid_goal", str(e)) from None


# --- Responses ---------------------------------------------------------------------------------------------------


def plan_week_json(settings: Settings, week: Week, today: date) -> dict:
    """A plan's week with its sessions (`planner.week_sessions`), as `/build-plan` returns it."""
    return {
        **to_json(week),
        "past": is_past(week, today),
        "sessions": to_json(week_sessions(settings, week, None)),
    }


def goal_check_json(settings: Settings, weeks: list[Week], today: date) -> dict | None:
    """The goal time's realism check (`races.goal_check`) as `/build-plan` returns it; None without a goal time."""
    check = goal_check(race_type(settings), settings, weeks, today)
    if check is None:
        return None
    return {
        "verdict": check.verdict,
        "goal_seconds": check.goal_seconds,
        "estimate_seconds": check.now_seconds,
        "reachable_seconds": check.reachable_seconds,
        "realistic_seconds": check.realistic_seconds,
        "weeks_left": check.weeks_left,
        "missing": sorted({g.leg.sport.value for g in check.legs if g.leg.sport is not None and not g.from_threshold}),
        "legs": [
            {
                "name": g.leg.name,
                "sport": to_json(g.leg.sport),
                "goal_seconds": g.goal_seconds,
                "estimate_seconds": g.now_seconds,
                "reachable_seconds": g.reachable_seconds,
                "from_threshold": g.from_threshold,
                "out_of_reach": g.from_threshold and not g.reachable,
            }
            for g in check.legs
        ],
    }


def _workout(settings: Settings, week_start: date, p: Placement, effort: Callable[[date], Any]) -> dict:
    """The session's workout at its placed length, in the user's numbers (`workouts.describe`)."""
    s = p.session
    minutes = p.minutes or p.total_minutes
    sport = Sport.BIKE if s.sport is Sport.BRICK else s.sport
    w = for_session(s, minutes, settings.swim_css_s_per_100m)
    d = describe(w, sport, settings, effort(week_start + timedelta(days=p.day)))
    return {
        "summary": d.summary,
        "note": d.note,
        "basis": d.basis,
        "minutes": d.minutes,
        "steps": [
            {"part": t.part, "sport": t.sport, "what": t.what, "target": t.target, "zone": t.zone, "main": t.main}
            for t in d.steps
        ],
    }


def placement_json(
    settings: Settings, week_start: date, p: Placement, effort: Callable[[date], Any], plan_id: str | None = None
) -> dict:
    place = placement_place(settings, p)
    return {
        **to_json(p),
        "plan_id": plan_id,
        "place": place.value if place else None,
        "workout": _workout(settings, week_start, p, effort),
        # Race-pace steps' effort on its day, for the watch workouts `pulse-api` sends (`send_workouts.planned`).
        "race_effort": to_json(effort(week_start + timedelta(days=p.day))),
    }


def _drop_reason(schedule: Schedule, s: Session) -> str:
    """Why no day fit a dropped session, in plain words."""
    if (day := schedule.test_drops.get(s.id)) is not None:
        return f"A test on {DAY_FULL[day]} needs the muscles it loads."
    if (event := blocking_event(schedule, s.id)) is not None:
        return f"{event.label} on {DAY_FULL[event.day]} left no day for it."
    if why := schedule.drop_reasons.get(s.id) or schedule.not_kept.get(s.id):
        return why[:1].upper() + why[1:] + ("" if why.endswith(".") else ".")
    return "No day this week had room for it."


def _effort(settings: Settings) -> Callable[[date], Any]:
    found: dict[date, Any] = {}

    def effort(day: date) -> Any:
        if day not in found:
            found[day] = race_pace(settings, day)
        return found[day]

    return effort


def budget_json(found: Budget | None) -> dict | None:
    """The week's load budget as `/solve-week` answers it: fitness and TSS to one decimal, or None."""
    if found is None:
        return None
    return {"fitness": round(found.fitness, 1), "tss": round(found.tss, 1)}


def schedule_json(
    settings: Settings,
    schedule: Schedule,
    plans: Combined | PlanPart | None = None,
    load_budget: Budget | None = None,
) -> dict:
    """The solved week as `/solve-week` answers it. With ``plans`` (the one plan, or every plan combined), each
    placement and drop names its plan, and reads its plan's settings for its workout; a secondary plan's drop says
    the plan gave it up. ``load_budget`` is the week's load budget (`multi_plan.budget`), None when none was set."""
    if isinstance(plans, PlanPart):
        plans = Combined(primary=plans, parts={"": plans}, sessions=[])
    efforts: dict[str, Callable[[date], Any]] = {}

    def part(s: Session) -> tuple[Settings, Callable[[date], Any], str | None]:
        if plans is None:
            return settings, efforts.setdefault("", _effort(settings)), None
        p = plans.part(s)
        return p.settings, efforts.setdefault(s.plan, _effort(p.settings)), p.plan_id

    def placed(p: Placement) -> dict:
        own, effort, plan_id = part(p.session)
        return placement_json(own, schedule.week_start, p, effort, plan_id)

    def dropped(s: Session) -> dict:
        reason = _drop_reason(schedule, s)
        if plans is not None and s.plan:
            name = plans.part(s).name
            reason = f"{name[:1].upper()}{name[1:]} gave this up. {reason}"
        return {"session": to_json(s), "plan_id": part(s)[2], "reason": reason}

    return {
        "week_start": schedule.week_start.isoformat(),
        "placements": [placed(p) for p in schedule.placements],
        "dropped": [dropped(s) for s in schedule.dropped],
        "fixed": [to_json(f) for f in schedule.fixed],
        "trade_offs": list(schedule.tradeoffs),
        "decisions": to_json(schedule.decisions),
        "not_kept": dict(schedule.not_kept),
        "cost": schedule.cost,
        "optimal": schedule.optimal,
        "day_after": to_json(day_before(schedule, settings.changeover_minutes)),
        "budget": budget_json(load_budget),
    }


# --- The endpoints -----------------------------------------------------------------------------------------------


def _readiness(days: list[DayReadiness]) -> dict[date, Level]:
    return {d.date: d.level for d in days}


def red_days(readiness: dict[date, Level], week_start: date, today: date) -> set[int]:
    """Today, when its readiness is red and it is in the week (`service.red_days`)."""
    day = (today - week_start).days
    return {day} if 0 <= day <= 6 and readiness.get(today) is Level.RED else set()


def recover_days(readiness: dict[date, Level], week_start: date, today: date) -> set[int]:
    """Each red day from the Sunday before up to today, and the day after it (`service.recover_days`)."""
    red = [d for d, level in readiness.items() if level is Level.RED and week_start - timedelta(1) <= d <= today]
    return {i for d in red for i in ((d - week_start).days, (d - week_start).days + 1) if 0 <= i <= 6}


def _actuals(done: list[DoneActivity]) -> WeekActuals:
    """What was done, as far as the solve reads it: the sessions an activity was matched or linked to are done."""
    minutes: dict[str, int] = {}
    for a in done:
        if a.session_id:
            minutes[a.session_id] = minutes.get(a.session_id, 0) + a.minutes
    return WeekActuals(sessions={sid: Result(Status.DONE, m) for sid, m in minutes.items()})


def _forecast(settings: Settings, hours: list[ForecastHour], at: datetime) -> Forecast | None:
    if not hours:
        return None
    zone = settings.zone()
    return Forecast(
        fetched_at=at,
        latitude=0.0,
        longitude=0.0,
        hours=[
            Hour(
                at=datetime.combine(h.date, time(h.hour), tzinfo=zone).astimezone(UTC),
                temperature=h.temperature_c,
                apparent=h.feels_like_c,
                rain_probability=h.rain_probability,
                precipitation=h.precipitation_mm,
                snowfall=h.snowfall_cm,
                wind=h.wind_kmh,
                code=h.weather_code,
            )
            for h in hours
        ],
    )


def _last_solve(week_start: date, previous: list[Placement] | None) -> Schedule | None:
    if previous is None:
        return None
    placements = sorted(previous, key=lambda p: (p.day, p.start))
    return Schedule(week_start, placements, fixed=[], dropped=[], tradeoffs=[], cost=0, optimal=True)


def _empty_week(settings: Settings, req: SolveWeekRequest) -> dict:
    """No active plan: nothing to place."""
    schedule = Schedule(req.week_start, [], fixed=[], dropped=[], tradeoffs=[], cost=0, optimal=True)
    return schedule_json(settings, schedule)


def _parts(settings: Settings, plans: list[WeekPlan]) -> list[PlanPart]:
    """Every plan's week with the settings its goal gives, the primary plan first (else the first sent)."""
    ordered = sorted(plans, key=lambda p: p.priority != "primary")
    parts = []
    for i, plan in enumerate(ordered):
        own = plan.goal.apply(settings) if plan.goal is not None else settings
        _season(own)
        name = plan_name(i, plan.name, plan.goal.race_name if plan.goal is not None else None)
        parts.append(PlanPart(plan.plan_id, name, own, plan.week))
    return parts


def _day_pins(
    req: SolveWeekRequest, windows: list[list[Window]], solve: Callable[[list[DraftPin]], Schedule]
) -> Schedule:
    """The week solved with the request's pins, each pin to a day (no window) resolved in the order sent: in the
    first of the day's windows that keeps it there, those not over yet first, else in the first window (its reason
    not kept is that window's). A day with no window keeps no pin."""
    pins = [p for p in req.pins if p.window is not None]
    unplaced: dict[str, str] = {}
    schedule: Schedule | None = None
    first_open = (req.today - req.week_start).days
    for loose in (p for p in req.pins if p.window is None):
        day = windows[loose.day] if loose.day < len(windows) else []
        if not day:
            unplaced[loose.session_id] = f"{DAY_FULL[loose.day]} has no training window this week"
            continue
        today = loose.day == first_open
        tries = sorted(day, key=lambda w: today and w.end <= req.now)
        first: tuple[DraftPin, Schedule] | None = None
        for w in tries:
            tried = loose.at(w)
            schedule = solve([*pins, tried])
            if tried.session_id not in schedule.not_kept:
                first = (tried, schedule)
                break
            first = first or (tried, schedule)
        assert first is not None
        pins.append(first[0])
        schedule = first[1]
    if schedule is None:
        schedule = solve(pins)
    for sid, reason in unplaced.items():
        schedule.not_kept.setdefault(sid, reason)
    return schedule


def solve_week(body: Any) -> dict:
    req = _parse(SolveWeekRequest, body)
    settings = _settings(req.settings)
    if not req.plans:
        return _empty_week(settings, req)
    parts = _parts(settings, req.plans)
    primary = parts[0]
    settings = primary.settings
    edits = _edits(req.edits, "edits")
    recent = {d.date: d.tss for d in req.recent_load}
    combined = None
    if len(parts) > 1:
        combined = combine(parts, edits, recent)
    # A single plan's solve doesn't fit a budget, but reports it, for the week's load against it.
    found = combined.budget if combined is not None else budget(recent, primary.week)
    now = datetime.combine(req.today, req.now)
    readiness = _readiness(req.readiness)
    weather = hour_weather(
        settings, _forecast(settings, req.forecast, now.replace(tzinfo=UTC)), req.week_start, req.today
    )
    recover = recover_days(readiness, req.week_start, req.today)
    last_solve = _last_solve(req.week_start, req.previous)

    def solve(pins: list[DraftPin]) -> Schedule:
        with scheduler.solver_run(scheduler.DETERMINISTIC):
            return plan_week(
                settings,
                primary.week,
                edits,
                last_solve=last_solve,
                today=req.today,
                weather=penalties(weather),
                weather_reasons=reasons(weather),
                actuals=_actuals(req.done) if last_solve is not None else None,
                pinned={p.session_id: p.pin() for p in pins} or None,
                recover_days=recover,
                now=now,
                red_days=red_days(readiness, req.week_start, req.today),
                before=req.day_before,
                sessions=combined.sessions if combined is not None else None,
                extra_fixed=combined.fixed if combined is not None else None,
            )

    windows = week_windows(settings, edits)
    schedule = _day_pins(req, windows, solve)
    if combined is not None:
        report(schedule, combined)
    return schedule_json(settings, schedule, combined or primary, found)


def build_plan(body: Any) -> dict:
    req = _parse(BuildPlanRequest, body)
    settings = req.goal.apply(_settings(req.settings))
    update: dict[str, Any] = {}
    if req.finished_weeks is not None:
        update["finished_weeks"] = req.finished_weeks
    if req.starting_volume is not None:
        update["starting_volume"] = req.starting_volume
    if update:
        settings = _settings({**settings.model_dump(), **update})
    weeks = _season(settings)
    return {
        "weeks": [plan_week_json(settings, w, req.today) for w in weeks],
        "phase_notes": phase_notes(settings, weeks),
        "goal_check": goal_check_json(settings, weeks, req.today),
    }


def _log(week_start: date, s: Session, status: Status) -> SessionLog:
    """A log by hand standing for the one `pulse-api` holds: the rules only read that there is one."""
    start = datetime.combine(week_start, time(0), tzinfo=UTC)
    kind = "skipped" if status is Status.MISSED else "done"
    return SessionLog(week_start, s.id, s.sport.value, s.name, start, kind, 0, None, start)


def _week_actuals(week: AdaptWeek) -> WeekActuals:
    sessions = {p.session.id: p.session for p in week.placements}
    out: dict[str, Result] = {}
    for r in week.results:
        s = sessions.get(r.session_id)
        logged = _log(week.plan.week.start, s, r.status) if r.logged and s is not None else None
        out[r.session_id] = Result(r.status, log=logged)
    return WeekActuals(sessions=out)


def adapt(body: Any) -> dict:
    req = _parse(AdaptRequest, body)
    settings = _settings(req.settings)
    this = req.weeks[0]
    if this.plan.goal is not None:
        settings = this.plan.goal.apply(settings)
    _require_race(settings)
    nxt = req.weeks[1] if len(req.weeks) == 2 else None
    f = req.signals.fuelling
    signals = Signals(
        today=req.today,
        readiness=_readiness(req.signals.readiness),
        form=req.signals.form,
        ramp=req.signals.ramp,
        fuelling=LowIntake(f.last, tuple(sorted(f.logged)), tuple(sorted(f.low))) if f is not None else None,
    )
    week = this.plan.week
    schedule = Schedule(
        week.start,
        sorted(this.placements, key=lambda p: (p.day, p.start)),
        fixed=[],
        dropped=list(this.dropped),
        tradeoffs=[],
        cost=0,
        optimal=True,
    )
    actions = evaluate(
        settings,
        week,
        schedule,
        _week_actuals(this),
        _edits(this.edits, "weeks.0.edits") or WeekEdits(),
        nxt.plan.week if nxt is not None else None,
        (_edits(nxt.edits, "weeks.1.edits") or WeekEdits()) if nxt is not None else None,
        signals,
    )
    return {
        "changes": [
            {
                "week_start": a.week_start.isoformat(),
                "rule": a.change.rule.value,
                "kind": a.change.kind.value,
                "reason": a.change.reason,
                "session_id": a.change.session,
                "change": to_json(a.change),
            }
            for a in actions
        ]
    }


ENDPOINTS: dict[str, Callable[[Any], dict]] = {
    "/solve-week": solve_week,
    "/build-plan": build_plan,
    "/adapt": adapt,
}


def handle(method: str, path: str, body: bytes) -> tuple[int, dict]:
    """The status and JSON body for one request."""
    if path == "/healthz":
        if method != "GET":
            return 405, {"code": "method_not_allowed", "message": "Use GET."}
        return 200, {"status": "ok"}
    endpoint = ENDPOINTS.get(path)
    if endpoint is None:
        return 404, {"code": "not_found", "message": "No such endpoint."}
    if method != "POST":
        return 405, {"code": "method_not_allowed", "message": "Use POST."}
    try:
        data = json.loads(body or b"null")
    except ValueError:
        return 422, {"code": "invalid_request", "message": "The body is not valid JSON."}
    try:
        return 200, endpoint(data)
    except InvalidRequest as e:
        return 422, {"code": e.code, "message": e.message}


# --- The server --------------------------------------------------------------------------------------------------


class Handler(BaseHTTPRequestHandler):
    server_version = "pulse-planner"
    protocol_version = "HTTP/1.1"

    def _answer(self, method: str) -> None:
        began = clock_time.perf_counter()
        path = self.path.split("?", 1)[0]
        length = int(self.headers.get("Content-Length") or 0)
        if length > MAX_BODY:
            status, out = 413, {"code": "too_large", "message": "The body is too large."}
            self.close_connection = True
        else:
            body = self.rfile.read(length) if length > 0 else b""
            try:
                status, out = handle(method, path, body)
            except Exception as e:  # a bug here: logged by its type and place, never the request
                log.error("%s %s failed: %s", method, path, describe_failure(e))
                status, out = 500, {"code": "internal", "message": "The planner failed on this request."}
        data = json.dumps(out, ensure_ascii=False).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)
        log.info("%s %s %d in %.0f ms", method, path, status, (clock_time.perf_counter() - began) * 1000)

    def do_GET(self) -> None:  # noqa: N802 (the standard library's name)
        self._answer("GET")

    def do_POST(self) -> None:  # noqa: N802
        self._answer("POST")

    def log_message(self, format: str, *args: Any) -> None:  # noqa: A002
        """The server's own access lines would carry the client's address: `_answer` logs instead."""


def server(host: str, port: int) -> ThreadingHTTPServer:
    return ThreadingHTTPServer((host, port), Handler)


def main() -> None:
    """``pulse-planner``: serve on ``PULSE_PLANNER_HOST`` (127.0.0.1) and ``PULSE_PLANNER_PORT`` (8000)."""
    logging.basicConfig(level=logging.INFO, format="%(asctime)s %(levelname)s %(name)s: %(message)s")
    host = os.environ.get("PULSE_PLANNER_HOST", "127.0.0.1")
    port = int(os.environ.get("PULSE_PLANNER_PORT", "8000"))
    httpd = server(host, port)
    log.info("pulse-planner listening on %s:%d", host, port)
    try:
        httpd.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        httpd.server_close()
