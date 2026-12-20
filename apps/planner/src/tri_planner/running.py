"""Running plans (docs/pulse/plans.md, "Running plans (catalogue)"; the science in docs/training-science.md,
"Running plans").

Seven templates (`TEMPLATES`): start running, a first 5 km or 10 km, a 5 km or 10 km personal best, the half
marathon, the marathon, base building and return to running. Each has its goal types, its length, the inputs it reads
(`settings.RunPlan`) and a session library by phase. A running plan is a `RaceType` with one run leg (`race_type`), so
the weekly solve, several plans at once, strength, the race day, race pace and the goal time's realism check treat it
like a triathlon; only its weeks (`season`) and their sessions (`sessions`) are its own:

- **Volume in minutes, from the runner's inputs.** A running plan doesn't read the triathlon hours range: the week's
  running grows from the runner's recent running (`StartingVolume.run_hours`, else a share of the plan's peak) by at
  most `RAMP` a week to the peak its template, distance and days a week set (`peak_minutes`), or the weekly distance
  the runner asked for at their easy pace. Every 4th week is lighter (`RECOVERY_SHARE`).
- **Long run +10% a week at most** (`LONG_RAMP`), within the template's floor and cap; the taper never goes longer
  than the long runs before it (`Week.longest_run` holds each week's long run).
- **About 80/20.** At most two hard sessions a week (one with three runs or fewer), the rest easy: the hard work, its
  warm-up and cool-down aside, stays near a fifth of the running.
- **Phases.** An event or a performance goal counts back from its date: Base, Build, Peak, then the taper and race
  week (or a time trial week when the goal has no race). Habit plans are Base, with run-walk weeks first (Prep) when
  the runner starts or comes back from a break.
- **Paces** come from the threshold pace in Settings (Garmin, a run test), else from a recent race or time trial
  (`threshold_from`); a test week every 4th week (its lighter week) re-measures them for the plans that test.
- **Treadmill and terrain.** The scheduler puts a run on the treadmill when the weather or the dark asks for it, and
  each interval session has versions with other repeats (`workouts.LIBRARY`).
"""

from __future__ import annotations

from dataclasses import dataclass, replace
from datetime import date, timedelta

from .plan import Intensity, Phase, Session, Sport, Week, monday_of
from .races import RUN_TEST, RUN_WALK_PREFIX, SHORTEST_EASY, TEST_MINUTES, Caps, Leg, RaceEffort, RaceType
from .settings import FinishedWeek, RunPlan, Settings

HABIT, EVENT, PERFORMANCE = "habit", "event", "performance"
FIVE_K, TEN_K = 5.0, 10.0
HALF_KM, MARATHON_KM = 21.0975, 42.195


@dataclass(frozen=True)
class Template:
    """One running plan type of the catalogue."""

    key: str
    label: str
    # The catalogue's line about it.
    summary: str
    # The goal types it takes: an event (a race on a date), a performance (a time by a date) or a habit.
    goals: tuple[str, ...]
    # Its fewest and most weeks with a date, the last week included.
    weeks: tuple[int, int]
    # The distances it trains for, the first the default; () for none.
    distances: tuple[float, ...]
    # Runs a week when the runner doesn't say.
    days: int
    # Taper weeks before race week.
    taper: int = 0
    # A run test in each lighter week of Base and Build, so the paces follow the runner.
    tests: bool = False
    # A race date is required (the half and the marathon).
    needs_race: bool = False
    # Its weeks without a date: None for an open-ended plan (`OPEN_WEEKS`).
    default_weeks: int | None = None


START = Template(
    "start-running",
    "Start running",
    "From walking to running 5 km without stopping, with run-walk sessions that grow each week.",
    (HABIT,),
    (8, 10),
    (FIVE_K,),
    3,
    default_weeks=9,
)
FIRST = Template(
    "5k-10k",
    "First 5K or 10K",
    "Run your first 5 km or 10 km, with or without a race: easy running, a long run and a little speed.",
    (EVENT, HABIT),
    (6, 10),
    (FIVE_K, TEN_K),
    3,
    default_weeks=8,
)
BEST = Template(
    "personal-best",
    "5K or 10K personal best",
    "A faster 5 km or 10 km: hills, threshold and VO2max intervals, then race pace, from your recent race.",
    (PERFORMANCE, EVENT),
    (8, 12),
    (FIVE_K, TEN_K),
    4,
    tests=True,
    default_weeks=10,
)
HALF = Template(
    "half-marathon",
    "Half marathon",
    "A half marathon on race day: long runs to two hours or more, threshold work, then race pace.",
    (EVENT,),
    (10, 16),
    (HALF_KM,),
    4,
    taper=1,
    tests=True,
    needs_race=True,
)
MARATHON = Template(
    "marathon",
    "Marathon",
    "A marathon on race day: long runs to three hours, tempo and race-pace long runs, then a two-week taper.",
    (EVENT,),
    (14, 20),
    (MARATHON_KM,),
    4,
    taper=2,
    tests=True,
    needs_race=True,
)
BASE = Template(
    "base-building",
    "Base building",
    "More easy running, week by week, to the weekly distance you choose, then holding it.",
    (HABIT,),
    (4, 52),
    (),
    4,
    tests=True,
)
RETURN = Template(
    "return-to-running",
    "Return to running",
    "Back after a break or an injury: run-walk first, then easy runs, at the pace your weeks off allow.",
    (HABIT,),
    (4, 8),
    (),
    3,
    default_weeks=6,
)

TEMPLATES: dict[str, Template] = {t.key: t for t in (START, FIRST, BEST, HALF, MARATHON, BASE, RETURN)}

# An open-ended plan is planned this many weeks ahead.
OPEN_WEEKS = 52

# The week's running grows by at most this share a week (docs/training-science.md, "Running plans").
RAMP = 0.10
# The long run grows by at most this share a week.
LONG_RAMP = 0.10
# Every 4th week is lighter: this share of the week before (and of its long run).
RECOVERY_SHARE = 0.7
LONG_RECOVERY_SHARE = 0.75
# Without measured running, a plan starts at this share of its peak.
START_SHARE = 0.6
# The easy pace without a threshold pace, in seconds per km (6:30 per km), and easy pace's share of threshold speed.
EASY_PACE_S = 390
EASY_SHARE = 0.78
# The threshold pace a time trial is sized for without one (5:30 per km).
DEFAULT_THRESHOLD_S = 330
# The long run's share of the week, by runs a week.
LONG_SHARE = {2: 0.45, 3: 0.38, 4: 0.32, 5: 0.3, 6: 0.28, 7: 0.26}
# The longest easy run, and a hard session's share of the week.
EASY_MOST = 75
HARD_SHARE = 0.2
HARD_LEAST = 40
# The taper's weeks before race week, as shares of the peak (the last one last), and race week's, the race aside.
TAPER_SHARES = {1: (0.7,), 2: (0.8, 0.65)}
RACE_WEEK_SHARE = 0.45
TRIAL_WEEK_SHARE = 0.6
# Run-walk becomes continuous running once a run part reaches this many minutes; start running aims for this many
# minutes without stopping before its last week.
CONTINUOUS = 15
START_TARGET = 30

# Peak weekly minutes for 4 runs a week, by template and distance: the long run's usual peak plus three runs. Fewer or
# more runs move it (`DAYS_SCALE`).
PEAK_MINUTES = {
    (FIRST.key, FIVE_K): 150,
    (FIRST.key, TEN_K): 200,
    (BEST.key, FIVE_K): 210,
    (BEST.key, TEN_K): 240,
    (HALF.key, HALF_KM): 280,
    (MARATHON.key, MARATHON_KM): 360,
}
DAYS_SCALE = {2: 0.6, 3: 0.8, 4: 1.0, 5: 1.15, 6: 1.3, 7: 1.4}
# The long run's floor and cap in minutes, by distance (0: a plan with no race distance).
LONG_RUN = {FIVE_K: (30, 75), TEN_K: (40, 90), HALF_KM: (60, 135), MARATHON_KM: (75, 180), 0.0: (30, 120)}
# Race effort as a share of threshold speed, by distance: faster than threshold over 5 km, slower over longer races
# (docs/training-science.md, "Running plans").
EFFORT = ((FIVE_K, 1.05), (TEN_K, 1.0), (HALF_KM, 0.95), (MARATHON_KM, 0.89))

# The hard sessions of each phase, by template and distance, in the order a week takes them (`hard_sessions`).
HARD: dict[tuple[str, float], dict[Phase, tuple[str, ...]]] = {
    (FIRST.key, FIVE_K): {Phase.BUILD: ("Tempo run",), Phase.PEAK: ("Race-pace repeats",)},
    (FIRST.key, TEN_K): {Phase.BUILD: ("Tempo run",), Phase.PEAK: ("Race-pace repeats",)},
    (BEST.key, FIVE_K): {
        Phase.BASE: ("Hill repeats",),
        Phase.BUILD: ("VO2max intervals", "Threshold intervals"),
        Phase.PEAK: ("Race-pace repeats", "VO2max intervals"),
        Phase.TAPER: ("Race-pace repeats",),
    },
    (BEST.key, TEN_K): {
        Phase.BASE: ("Hill repeats",),
        Phase.BUILD: ("Threshold intervals", "VO2max intervals"),
        Phase.PEAK: ("Race-pace repeats", "Threshold intervals"),
        Phase.TAPER: ("Race-pace repeats",),
    },
    (HALF.key, HALF_KM): {
        Phase.BASE: ("Hill repeats",),
        Phase.BUILD: ("Threshold intervals", "Tempo run"),
        Phase.PEAK: ("Race-pace run", "Threshold intervals"),
        Phase.TAPER: ("Race-pace run",),
    },
    (MARATHON.key, MARATHON_KM): {
        Phase.BASE: ("Hill repeats",),
        Phase.BUILD: ("Tempo run", "Threshold intervals"),
        Phase.PEAK: ("Race-pace run", "Threshold intervals"),
        Phase.TAPER: ("Race-pace run",),
    },
}
# The most minutes of each hard session.
HARD_MOST = {
    "Tempo run": 55,
    "Threshold intervals": 60,
    "VO2max intervals": 55,
    "Hill repeats": 50,
    "Race-pace repeats": 55,
    "Progression run": 60,
}
RACE_PACE_MOST = {HALF_KM: 70, MARATHON_KM: 90}
# The long run with a race-pace finish, every other week of Build and Peak in these plans.
RACE_FINISH = (HALF.key, MARATHON.key)
FIRST_RUN = "Continuous 5 km run"


# --- Inputs --------------------------------------------------------------------------------------------------------


def template_of(settings: Settings) -> Template | None:
    """The settings' running template, or None for a triathlon."""
    plan = settings.run_plan
    return TEMPLATES.get(plan.template) if plan is not None else None


def runs_a_week(plan: RunPlan) -> int:
    """The runs a week the runner asked for, else their template's usual."""
    return plan.days or TEMPLATES[plan.template].days


def distance(template: Template, plan: RunPlan) -> float:
    """The race or time trial distance the plan trains for: the runner's, else the template's first; 0 for none."""
    if not template.distances:
        return 0.0
    if plan.distance_km is not None and len(template.distances) > 1:
        return min(template.distances, key=lambda d: abs(d - plan.distance_km))
    return template.distances[0]


def effort_share(km: float) -> float:
    """Race effort as a share of threshold speed over ``km``, between the distances `EFFORT` names."""
    if km <= EFFORT[0][0]:
        return EFFORT[0][1]
    for (d0, e0), (d1, e1) in zip(EFFORT, EFFORT[1:], strict=False):
        if km <= d1:
            return e0 + (e1 - e0) * (km - d0) / (d1 - d0)
    return EFFORT[-1][1]


def threshold_from(settings: Settings) -> int | None:
    """Threshold pace in seconds per km: Settings', else from the recent race or time trial (its pace times its
    distance's effort share), else None."""
    if settings.run_threshold_s_per_km:
        return settings.run_threshold_s_per_km
    plan = settings.run_plan
    if plan is None or plan.recent_race is None:
        return None
    race = plan.recent_race
    return round(race.seconds / race.distance_km * effort_share(race.distance_km))


def easy_pace(settings: Settings) -> float:
    """Easy pace in seconds per km: from the threshold pace, else `EASY_PACE_S`."""
    threshold = threshold_from(settings)
    return threshold / EASY_SHARE if threshold else EASY_PACE_S


def race_type(settings: Settings) -> RaceType:
    """The running plan as a race type with one run leg (`races.race_type`)."""
    plan = settings.run_plan
    assert plan is not None
    template = TEMPLATES[plan.template]
    km = distance(template, plan)
    floor, cap = LONG_RUN[km if km in LONG_RUN else 0.0]
    return RaceType(
        key=template.key,
        label=template.label,
        legs=(Leg("Run", Sport.RUN, km),),
        hours=(0.0, 0.0),
        library=_library,
        caps=Caps(long_run=cap, min_long_run=floor, brick_run=0),
        taper_weeks=template.taper,
        summary=template.summary,
        effort=RaceEffort(run_threshold=round(effort_share(km or FIVE_K), 3)),
    )


# --- Weeks ---------------------------------------------------------------------------------------------------------


def plan_length(settings: Settings) -> int:
    """The plan's weeks, its last included, checked against the template: ValueError naming the rule otherwise."""
    plan = settings.run_plan
    assert plan is not None and settings.plan_start is not None
    template = TEMPLATES[plan.template]
    end = settings.race_date or plan.end
    if settings.race_date is not None and EVENT not in template.goals:
        raise ValueError(f"A {template.label} plan has no race: give it an end date instead.")
    if settings.race_date is not None and plan.end is not None:
        raise ValueError("A plan ends with a race or on an end date, not both.")
    if end is None:
        if template.needs_race:
            raise ValueError(f"A {template.label} plan needs its race date.")
        return default_weeks(template, plan)
    total = (monday_of(end) - monday_of(settings.plan_start)).days // 7 + 1
    lo, hi = template.weeks
    if not lo <= total <= hi:
        raise ValueError(
            f"A {template.label} plan runs {lo} to {hi} weeks, its last included. This plan would be {total} weeks."
        )
    return total


def default_weeks(template: Template, plan: RunPlan) -> int:
    """A plan's weeks without a date: by the runner's ability to start running, their weeks off to return, the
    distance for a first 5K or 10K, the template's otherwise; open-ended plans `OPEN_WEEKS`."""
    if template is START:
        now = plan.run_minutes or 0
        return 10 if now <= 1 else 9 if now <= 5 else 8
    if template is RETURN:
        off = plan.weeks_off or 0
        return 4 if off <= 2 else 6 if off <= 8 else 8
    if template is FIRST:
        return 10 if distance(template, plan) == TEN_K else 8
    return template.default_weeks or OPEN_WEEKS


def _five(x: float) -> int:
    return max(5, int(round(x / 5) * 5))


def peak_minutes(settings: Settings, template: Template, plan: RunPlan) -> int:
    """The week's running at the plan's peak, in minutes: the runner's weekly distance at their easy pace for the
    marathon and base building when they give one, else the template's for the distance and runs a week."""
    km = distance(template, plan)
    scale = DAYS_SCALE[runs_a_week(plan)]
    if plan.weekly_km is not None and template in (MARATHON, BASE):
        return _five(plan.weekly_km * easy_pace(settings) / 60)
    if template is BASE:
        return _five(max(start_minutes(settings, template, plan, 0) * 1.4, 150 * scale))
    if template in (START, RETURN):
        return _five(runs_a_week(plan) * START_TARGET + 10)
    return _five(PEAK_MINUTES[(template.key, km)] * scale)


def start_minutes(settings: Settings, template: Template, plan: RunPlan, peak: int) -> int:
    """Where the week's running starts: the runner's measured running, at most the peak; else `START_SHARE` of it."""
    volume = settings.starting_volume
    if volume is not None and volume.run_hours:
        measured = _five(volume.run_hours * 60)
        return min(measured, peak) if peak else measured
    if peak:
        return _five(peak * START_SHARE)
    return _five(DAYS_SCALE[runs_a_week(plan)] * 100)


def _phases(template: Template, total: int, race: bool, trial: bool) -> list[Phase]:
    """Each week's phase: Base, Build, Peak, the taper and the last week for a goal with a date; Prep then Base for
    the run-walk plans; Base for base building."""
    if template in (START, RETURN, BASE):
        return [Phase.BASE] * total  # the run-walk weeks become Prep (`season`)
    last = 1 if race or trial else 0
    taper = min(template.taper, max(total - last - 4, 0)) if race else 0
    peak = min(2 if total >= 10 else 1, total - last - taper)
    rest = total - last - taper - peak
    build = min(rest // 2, 6)
    base = rest - build
    return [Phase.BASE] * base + [Phase.BUILD] * build + [Phase.PEAK] * peak + [Phase.TAPER] * (taper + last)


def _run_walk(template: Template, plan: RunPlan, total: int) -> list[tuple[int, int]]:
    """The run-walk plans' run and walk minutes each week, (0, 0) for continuous easy running: start running grows
    from what the runner can run now to `START_TARGET` minutes without stopping before its last week; return to
    running from what the weeks off allow to continuous running about two thirds of the way."""
    if template is START:
        first = max(1, plan.run_minutes or 1)
        steps = max(total - 2, 1)
        target = START_TARGET
    elif template is RETURN:
        off = plan.weeks_off or 0
        if off <= 2:
            return [(0, 0)] * total
        first = 5 if off <= 8 else 2
        steps = max(round(total * 2 / 3) - 1, 1)
        target = CONTINUOUS
    else:
        return [(0, 0)] * total
    out: list[tuple[int, int]] = []
    run = first
    for k in range(total):
        if first < target:
            run = max(run, int(first * (target / first) ** (min(k, steps) / steps)))
        if run >= CONTINUOUS:
            out.append((0, 0))
        else:
            out.append((run, 2 if run < 3 else 1))
    return out


def season(settings: Settings) -> list[Week]:
    """A running plan's weeks: phase, the week's running in hours, the lighter, test and race weeks, and each week's
    long run (`Week.longest_run`). Finished weeks (`Settings.finished_weeks`) keep their phase, hours and lighter
    flag, and the weeks after them ramp on from there."""
    plan = settings.run_plan
    assert plan is not None
    if settings.plan_start is None:
        return []
    template = TEMPLATES[plan.template]
    total = plan_length(settings)
    race = settings.race_date is not None
    # A first 5K or 10K, or a personal best, without a race ends with a time trial.
    trial = not race and template in (FIRST, BEST)
    walks = _run_walk(template, plan, total)
    phases = _phases(template, total, race, trial)
    phases = [Phase.PREP if w != (0, 0) else p for p, w in zip(phases, walks, strict=True)]
    first = monday_of(settings.plan_start)
    mondays = [first + timedelta(weeks=i) for i in range(total)]
    kept: dict[date, FinishedWeek] = {f.start: f for f in settings.finished_weeks if first <= f.start}
    km = distance(template, plan)
    floor, cap = LONG_RUN[km if km in LONG_RUN else 0.0]
    days_share = LONG_SHARE[runs_a_week(plan)]
    peak = peak_minutes(settings, template, plan)
    start = start_minutes(settings, template, plan, peak)
    # Without a threshold pace, the first week measures it (when it has room for a test on fresh legs).
    unknown = threshold_from(settings) is None
    weeks: list[Week] = []
    load = None  # the last loading week's minutes
    long_run = None  # the last loading week's long run
    top_long = 0
    position = 0
    for i, phase in enumerate(phases):
        days = 7 - settings.plan_start.weekday() if i == 0 else 7
        last = i == total - 1
        race_week = race and last
        trial_week = trial and last
        taper_before = phase is Phase.TAPER and not last
        if (f := kept.get(mondays[i])) is not None:
            # A finished week stands for its running as planned: the ramp and the long run go on from it.
            minutes = f.hours * 60 * 7 / f.days
            if f.recovery:
                long_minutes = int((long_run or floor) * LONG_RECOVERY_SHARE)
            else:
                load = minutes
                long_run = long_minutes = _long(minutes, days_share, floor, cap, None)
                top_long = max(top_long, long_minutes)
            weeks.append(
                Week(
                    i, mondays[i], Phase(f.phase), f.hours, f.recovery, race_week, longest_run=long_minutes,
                    days=f.days,
                )
            )  # fmt: skip
            position += 1
            continue
        # Every 4th week of Base and Build is lighter; the run-walk plans' gentle steps need none.
        recovery = phase in (Phase.BASE, Phase.BUILD) and position % 4 == 3 and template not in (START, RETURN)
        position += 1
        if race_week or trial_week:
            minutes = peak * (RACE_WEEK_SHARE if race_week else TRIAL_WEEK_SHARE)
            long_minutes = None
        elif last and template is START:
            # 5 km without stopping, at the runner's easy pace.
            minutes = load or start
            long_minutes = max(_five(FIVE_K * easy_pace(settings) / 60), 30)
        elif taper_before:
            k = sum(1 for p in phases[:i] if p is Phase.TAPER)
            shares = TAPER_SHARES.get(template.taper, (0.7,))
            share = shares[min(k, len(shares) - 1)]
            minutes = (load or peak) * share
            long_minutes = int(top_long * share) if top_long else None
        elif recovery:
            minutes = (load or start) * RECOVERY_SHARE
            long_minutes = int((long_run or floor) * LONG_RECOVERY_SHARE)
        else:
            minutes = start if load is None else min(load * (1 + RAMP), max(peak, load))
            long_minutes = _long(minutes, days_share, floor, cap, long_run)
            load, long_run = minutes, long_minutes
            top_long = max(top_long, long_minutes)
        if days < 7:
            minutes = minutes * days / 7
        test = template.tests and (recovery or (i == 0 and unknown and days >= 5 and not last))
        weeks.append(
            Week(
                index=i,
                start=mondays[i],
                phase=phase,
                hours=round(_five(minutes) / 60, 2),
                recovery=recovery,
                race_week=race_week,
                test=test,
                longest_run=long_minutes,
                days=days,
            )
        )
    return weeks


def _long(minutes: float, share: float, floor: int, cap: int, before: int | None) -> int:
    """The week's long run: its share of the week, within the floor and cap, and at most `LONG_RAMP` over the last
    one (whole minutes, so the 10% holds for short long runs too)."""
    want = min(max(minutes * share, floor), cap)
    if before is not None:
        want = min(want, max(before * (1 + LONG_RAMP), floor))
    return int(want)


# --- Sessions ------------------------------------------------------------------------------------------------------


def _session(n: int, name: str, minutes: float, **kw) -> Session:
    return Session(id=f"run-{n}", sport=Sport.RUN, name=name, minutes=max(int(minutes), 5), **kw)


def hard_sessions(template: Template, km: float, week: Week, runs: int) -> list[str]:
    """The week's hard sessions, in order: at most two, one with three runs or fewer; none in a lighter week."""
    if week.recovery or runs < 2:
        return []
    if template is BASE:
        if week.index < 2:
            return []
        return ["Progression run" if week.index % 2 == 0 else "Hill repeats"]
    names = HARD.get((template.key, km), {}).get(week.phase, ())
    most = 1 if runs <= 3 or week.phase is Phase.TAPER else 2
    return list(names[:most])


def _library(race: RaceType, settings: Settings, week: Week) -> list[Session]:
    return sessions(settings, week)


def sessions(settings: Settings, week: Week) -> list[Session]:
    """The week's runs (`RaceType.library` of a running plan)."""
    plan = settings.run_plan
    assert plan is not None
    template = TEMPLATES[plan.template]
    km = distance(template, plan)
    runs = max(1, round(runs_a_week(plan) * week.days / 7))
    total = week.hours * 60
    if week.race_week:
        return _race_week(km, runs, total)
    weeks = season(settings)
    walk = _run_walk(template, plan, len(weeks))[week.index] if week.index < len(weeks) else (0, 0)
    last = week.index == len(weeks) - 1
    if walk != (0, 0):
        return _run_walk_week(walk, runs, total)
    if last and template is START:
        return _first_run_week(runs, total, week.longest_run or 35)
    if last and week.phase is Phase.TAPER:
        return _trial_week(settings, km, runs, total)
    return _training_week(settings, template, km, week, runs, total, plan.long_run_day)


def _run_walk_week(walk: tuple[int, int], runs: int, total: float) -> list[Session]:
    """Run-walk sessions, all alike: the walk breaks are what the week trains."""
    run, rest = walk
    name = f"{RUN_WALK_PREFIX}{run} min run, {rest} min walk"
    each = max(_five(total / runs), 20)
    return [_session(i + 1, name, each, priority=40) for i in range(runs)]


def _first_run_week(runs: int, total: float, five_k: int) -> list[Session]:
    """Start running's last week: easy runs, then 5 km without stopping."""
    out = [_session(1, FIRST_RUN, five_k, key=True, long=True, priority=100)]
    easy = max(_five((total - out[0].minutes) / max(runs - 1, 1)), 20)
    out += [_session(i + 2, "Easy run", easy, priority=15) for i in range(runs - 1)]
    return out


def _trial_week(settings: Settings, km: float, runs: int, total: float) -> list[Session]:
    """A goal without a race ends with a time trial over its distance on fresh legs, and easy runs."""
    threshold = threshold_from(settings) or DEFAULT_THRESHOLD_S
    trial_pace = threshold / effort_share(km)
    minutes = _five(25 + km * trial_pace / 60)
    name = f"{km:g} km time trial"
    out = [_session(1, name, minutes, intensity=Intensity.HARD, key=True, test=True, priority=60)]
    left = max(runs - 1, 0)
    if left:
        easy = max(_five((total - minutes) / left), 20)
        out += [_session(i + 2, "Easy run", easy, priority=15, commute=True) for i in range(left)]
    return out


def _race_week(km: float, runs: int, total: float) -> list[Session]:
    """Race week: a short race-pace session early, an easy run with strides, and the shakeout the day before."""
    sharpen = "Race-pace run" if km > TEN_K else "Race-pace repeats"
    out = [
        _session(1, sharpen, max(_five(total * 0.35), 30), intensity=Intensity.MODERATE, key=True, priority=50),
        _session(2, "Easy run with strides", max(_five(total * 0.35), 25), priority=20),
        _session(3, "Short shakeout run", 20, priority=30, eve=True),
    ]
    return out[: max(min(runs - 1, 3), 1)]


def _training_week(
    settings: Settings,
    template: Template,
    km: float,
    week: Week,
    runs: int,
    total: float,
    long_day: int | None,
) -> list[Session]:
    """A week of training: the long run, the hard sessions (or a run test), and easy runs for the rest, one with
    strides, the shortest a recovery run when the week has five runs or more."""
    out: list[Session] = []
    n = 0

    def add(name: str, minutes: float, **kw) -> None:
        nonlocal n
        n += 1
        out.append(_session(n, name, minutes, **kw))

    long_minutes = week.longest_run or _long(total, LONG_SHARE[min(max(runs, 2), 7)], 30, 120, None)
    taper = week.phase is Phase.TAPER
    if runs >= 2:
        finish = template.key in RACE_FINISH and week.phase in (Phase.BUILD, Phase.PEAK) and week.index % 2 == 1
        name = "Long run with race-pace finish" if finish and not week.recovery else "Long run"
        add(name, long_minutes, key=True, long=True, priority=100, day=long_day,
            intensity=Intensity.MODERATE if finish and not week.recovery else Intensity.EASY)  # fmt: skip
    left = total - (long_minutes if out else 0)
    hard = hard_sessions(template, km, week, runs)
    if week.test:
        minutes = TEST_MINUTES[Sport.RUN]
        add(RUN_TEST, minutes, intensity=Intensity.HARD, key=True, test=True, priority=60)
        left -= minutes
        hard = []
    for name in hard:
        most = RACE_PACE_MOST.get(km, 60) if name == "Race-pace run" else HARD_MOST.get(name, 60)
        minutes = min(max(_five(total * HARD_SHARE), HARD_LEAST), most)
        if taper:
            minutes = max(min(minutes, _five(total * 0.25)), 30)
        moderate = name in ("Progression run",)
        add(name, minutes, intensity=Intensity.MODERATE if moderate else Intensity.HARD, key=True, priority=50)
        left -= minutes
    easy = runs - len(out)
    shortest = SHORTEST_EASY[Sport.RUN]
    while easy > 0 and left / easy < shortest:
        easy -= 1
    for i in range(easy):
        each = min(_five(left / easy), EASY_MOST)
        strides = i == 0 and not taper and (template is not RETURN or week.index >= 2)
        recovery = easy >= 2 and runs >= 5 and i == easy - 1
        if recovery:
            add("Recovery run", max(min(each, 40), shortest), priority=10, commute=True)
        elif strides:
            add("Easy run with strides", each, priority=20)
        else:
            add("Easy run", each, priority=15, commute=True)
    held = runs - len(out)
    if held > 0 and out:
        word = "run" if held == 1 else "runs"
        note = f"This week holds {held} {word} fewer than your {runs}: the rest of its running fits in the others."
        out[0] = replace(out[0], trade_off=note)
    return out
