"""Several plans in one weekly solve (docs/pulse/plans.md, "Several plans at once").

Every active plan's week feeds one solve of the scheduler, not one solve per plan. `combine` builds that solve's
sessions from each plan's week, the primary plan first:

- **Ids.** The primary plan's sessions keep their ids; a secondary plan's carry its id before `PLAN_SEP`
  ("plan-2/run-1", `Session.plan`), so the plans' sessions never collide and the week's edits name either.
- **Phases line up.** While the primary plan is in a recovery week, its taper or its race week, a secondary plan holds
  its volume: its easy sessions are cut to `HOLD_SHARE`. In the taper and race week its hard sessions turn easy and its
  long ones are cut too, so it never peaks against the primary's race (`hold`).
- **Load budget.** From the last weeks' load (`recent_load`): fitness, and the most the week can add up to with
  acute:chronic at most `ACUTE_CHRONIC_MOST` and fitness rising at most `RAMP_MOST` a week (`budget`). The primary
  plan's sessions go first; a secondary plan fills what is left, its easy sessions shortened, then left out, the
  last plan's first (`fit_budget`). Its key sessions are never cut by the budget.
- **Conflicts.** The primary plan's sessions cost `PRIMARY_FIRST` more to drop, so when the week can't hold every
  plan's sessions the solver drops a secondary plan's first. `report` says which plan gave something up, and why.

The rules between plans inside the solve read `Session.plan`: hard days already count every sport, a day holds one
long session whichever plan it comes from, and a hard ride or run of one plan before a key one of another is tired
legs (`scheduler.across_plans`). Plans of the same sport never reach here: `pulse-api` refuses or merges them.
"""

from __future__ import annotations

import math
from collections import Counter
from dataclasses import dataclass, field, replace
from datetime import date, timedelta

from .load import FITNESS_DAYS, fixed_tss, load_series, placement_tss
from .plan import PLAN_SEP, Phase, Session, Sport, Week, season
from .planner import (
    ChangeKind,
    WeekEdits,
    _base_sessions,
    _counted,
    carried_test,
    count_activities,
    easy_version,
    fixed_events,
    variant_of,
    week_sessions,
)
from .races import SHORTEST_EASY, SHORTEST_SWIM
from .scheduler import FixedEvent, FixedKind, Schedule
from .settings import Settings

# What dropping a primary plan's session costs more than its own priority: more than any secondary session's.
PRIMARY_FIRST = 150
# A held secondary plan's easy sessions, as a share of their minutes.
HOLD_SHARE = 0.7
# The load budget (docs/training-science.md, "Several plans"): acute:chronic at most this, and fitness (42-day load)
# rising at most this many points a week.
ACUTE_CHRONIC_MOST = 1.3
RAMP_MOST = 7.0
# Below this fitness the last weeks say too little to set a budget: none is set.
MIN_FITNESS = 10.0


@dataclass(frozen=True)
class PlanPart:
    """One active plan's week, with the settings its goal gives (`Goal.apply`)."""

    plan_id: str
    name: str
    settings: Settings
    week: Week


@dataclass(frozen=True)
class Budget:
    """The week's load budget: fitness going into it and the most its training may add up to, in TSS."""

    fitness: float
    tss: float


@dataclass
class Combined:
    """The sessions of every plan for one solve, and what was decided before it."""

    primary: PlanPart
    parts: dict[str, PlanPart]  # by `Session.plan`: "" is the primary plan
    sessions: list[Session]
    fixed: list[FixedEvent] = field(default_factory=list)  # the secondary plans' race days
    # Left out before the solve (the load budget), with why.
    given_up: list[Session] = field(default_factory=list)
    reasons: dict[str, str] = field(default_factory=dict)
    notes: list[str] = field(default_factory=list)
    # The week's load budget, when the weeks before set one.
    budget: Budget | None = None

    def part(self, s: Session) -> PlanPart:
        return self.parts.get(s.plan, self.primary)


def _five(minutes: float) -> int:
    return max(5, int(5 * round(minutes / 5)))


def budget(recent: dict[date, float], week: Week) -> Budget | None:
    """The week's load budget from each day's load before it, or None without enough of it.

    Fitness and fatigue follow `load.load_series`, seeded with the days' mean (as if the weeks before had been like
    them). Daily load may reach `ACUTE_CHRONIC_MOST` times fitness, and fitness may rise `RAMP_MOST` a week: each day
    moves it 1/42 of the way to the day's load, so a week at fitness + 6 × `RAMP_MOST` a day raises it about that. The
    lower of the two, over the week's days in the plan.
    """
    days = {d: v for d, v in recent.items() if d < week.start}
    if not days:
        return None
    first, last = min(days), max(days)
    seed = sum(days.values()) / ((last - first).days + 1)
    fitness = load_series(days, first, week.start - timedelta(1), week.start, seed)[-1].fitness
    if fitness < MIN_FITNESS:
        return None
    daily = min(ACUTE_CHRONIC_MOST * fitness, fitness + RAMP_MOST * FITNESS_DAYS / 7)
    return Budget(fitness, daily * week.days)


def _tss(sessions: list[Session]) -> float:
    return sum(placement_tss(s.minutes, s.intensity) for s in sessions)


def _shortest(s: Session) -> int | None:
    """The shortest an easy session may be cut to, or None for one that isn't cut (strength, a brick)."""
    if s.sport is Sport.SWIM:
        return SHORTEST_SWIM
    return SHORTEST_EASY.get(s.sport)


def _cuttable(s: Session) -> bool:
    return not (s.key or s.test or s.long or s.rehearsal or s.eve)


def secondary_sessions(part: PlanPart, edits: WeekEdits | None) -> list[Session]:
    """A secondary plan's week of sessions, each id under the plan's (`planner.week_sessions`, with the week's edits
    read by those ids)."""
    settings, week = part.settings, part.week
    sessions = _base_sessions(settings, week, edits)
    if counted := _counted(settings, edits):
        sessions = count_activities(sessions, counted)[0]
    weeks = season(settings)
    sessions = [replace(s, variant=variant_of(weeks, week, s)) for s in sessions]
    sessions = [replace(s, id=f"{part.plan_id}{PLAN_SEP}{s.id}") for s in sessions]
    if edits is None:
        return sessions
    sessions = [replace(s, variant=edits.variants[s.id]) if s.id in edits.variants else s for s in sessions]
    easier = {c.session for c in edits.active(ChangeKind.EASIER)}
    sessions = [easy_version(s) if s.id in easier and s.hard else s for s in sessions]
    for c in edits.active(ChangeKind.TEST):
        sessions = carried_test(sessions, Sport(c.sport))
    skipped = edits.skipped()
    return [s for s in sessions if s.id not in skipped]


def held_by(week: Week) -> str | None:
    """Why the primary plan's week holds the others' volume ("its taper"), or None."""
    if week.race_week:
        return "its race week"
    if week.phase is Phase.TAPER:
        return "its taper"
    if week.recovery or week.after_race:
        return "a recovery week"
    return None


def hold(sessions: list[Session], peak: bool) -> list[Session]:
    """A secondary plan's sessions held while the primary recovers or tapers: its easy sessions cut to `HOLD_SHARE`,
    not below their shortest. With ``peak`` (the primary's taper or race week) every hard session turns easy, tests
    and the race rehearsal included, and long sessions are cut too."""
    out = []
    for s in sessions:
        if peak and (s.hard or s.test or s.rehearsal):
            s = replace(easy_version(s), rehearsal=False)
        if _cuttable(s) or (peak and s.long):
            floor = _shortest(s)
            if floor is not None and s.minutes > floor:
                s = replace(s, minutes=max(floor, _five(s.minutes * HOLD_SHARE)), work=0)
        out.append(s)
    return out


def _race_days(part: PlanPart, taken: set[int]) -> list[FixedEvent]:
    """A secondary plan's race day, in its race week, unless another plan races that day."""
    if not part.week.race_week:
        return []
    events = [e for e in fixed_events(part.settings, part.week, None) if e.kind is FixedKind.RACE]
    return [e for e in events if e.day not in taken]


def _names(sessions: list[Session]) -> str:
    """ "endurance ride (2) and easy run": each name once, in the order first given, with how many."""
    count = Counter(s.name[:1].lower() + s.name[1:] for s in sessions)
    names = [f"{n} ({k})" if k > 1 else n for n, k in count.items()]
    return names[0] if len(names) == 1 else ", ".join(names[:-1]) + " and " + names[-1]


def fit_budget(combined: Combined, found: Budget, fixed: float) -> None:
    """The secondary plans' easy sessions shortened, then left out, until the week fits its load budget: the last
    plan's first, and within a plan the lowest priority first. The primary plan's sessions and every key session stay.
    """
    over = _tss(combined.sessions) + fixed - found.tss
    if over <= 0:
        return
    order = [p for k, p in combined.parts.items() if k][::-1]
    by_id = {s.id: s for s in combined.sessions}
    for part in order:
        shortened: list[Session] = []
        left_out: list[Session] = []
        mine = sorted(
            (s for s in combined.sessions if s.plan == part.plan_id and _cuttable(s)), key=lambda s: s.priority
        )
        for s in mine:
            floor = _shortest(s)
            if over <= 0 or floor is None or s.minutes <= floor:
                continue
            per_minute = placement_tss(1, s.intensity)
            cut = min(s.minutes - floor, 5 * math.ceil(over / per_minute / 5))
            by_id[s.id] = replace(s, minutes=s.minutes - cut, work=0)
            over -= cut * per_minute
            shortened.append(s)
        for s in mine:
            if over <= 0:
                break
            over -= placement_tss(by_id[s.id].minutes, s.intensity)
            left_out.append(by_id.pop(s.id))
        for s in left_out:
            combined.reasons[s.id] = (
                f"the week's load budget was short, and {combined.primary.name}'s sessions go first"
            )
        combined.given_up += left_out
        shortened = [s for s in shortened if s.id in by_id]
        if shortened or left_out:
            what = []
            if shortened:
                what.append(f"shortened {_names(shortened)}")
            if left_out:
                what.append(f"left out {_names(left_out)}")
            combined.notes.append(
                f"Load budget: about {round(found.tss)} TSS this week across your plans (fitness {round(found.fitness)}"
                f"). {_cap(part.name)} {' and '.join(what)}, so {combined.primary.name}'s sessions fit."
            )
    combined.sessions = [by_id[s.id] for s in combined.sessions if s.id in by_id]


def combine(parts: list[PlanPart], edits: WeekEdits | None, recent: dict[date, float] | None = None) -> Combined:
    """The sessions of every plan's week for one solve: ``parts[0]`` is the primary plan."""
    primary, others = parts[0], parts[1:]
    own = week_sessions(primary.settings, primary.week, edits)
    combined = Combined(
        primary=primary,
        parts={"": primary, **{p.plan_id: p for p in others}},
        sessions=[replace(s, priority=s.priority + PRIMARY_FIRST) for s in own],
    )
    why = held_by(primary.week)
    peak = primary.week.race_week or primary.week.phase is Phase.TAPER
    taken = {e.day for e in fixed_events(primary.settings, primary.week, edits) if e.kind is FixedKind.RACE}
    for part in others:
        sessions = secondary_sessions(part, edits)
        if why is not None:
            sessions = hold(sessions, peak)
            note = f"{_cap(part.name)} holds its volume: {primary.name} is in {why}"
            combined.notes.append(note + (", and its hard sessions are easy." if peak else "."))
        combined.sessions += sessions
        races = _race_days(part, taken)
        taken |= {e.day for e in races}
        combined.fixed += races
    found = budget(recent or {}, primary.week)
    combined.budget = found
    if found is not None:
        fixed = sum(fixed_tss(e) for e in [*fixed_events(primary.settings, primary.week, edits), *combined.fixed])
        fit_budget(combined, found, fixed)
    return combined


def report(schedule: Schedule, combined: Combined) -> None:
    """Which plan gave something up, and why: the sessions the budget left out join the week's dropped ones, and a
    line under Trade-offs names each plan's dropped sessions."""
    schedule.dropped += combined.given_up
    for sid, why in combined.reasons.items():
        schedule.drop_reasons[sid] = why
    lines = []
    budgeted = {s.id for s in combined.given_up}
    for key, part in combined.parts.items():
        gave = [s for s in schedule.dropped if s.plan == key and s.id not in budgeted]
        if not gave:
            continue
        if key:
            lines.append(
                f"{_cap(part.name)} gave up {_names(gave)}: the week couldn't hold every plan's sessions, and "
                f"{combined.primary.name}'s go first."
            )
        else:
            lines.append(f"{_cap(part.name)} gave up {_names(gave)}: no day had room for every session.")
    schedule.tradeoffs = [*combined.notes, *lines, *schedule.tradeoffs]


def plan_name(index: int, name: str | None, race_name: str | None) -> str:
    """How the week's words name a plan: its name, its race's, else by its priority."""
    return name or race_name or ("the primary plan" if index == 0 else "the secondary plan")


def _cap(text: str) -> str:
    return text[:1].upper() + text[1:]
