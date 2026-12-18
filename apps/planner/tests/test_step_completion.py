"""Per-step completion: a done session's FIT laps against its workout's steps, and the purpose badge. Synthetic."""

from datetime import UTC, datetime, timedelta

from tri_planner.fixtures.fit_file import fit_file
from tri_planner.load import read_fit
from tri_planner.matching import step_completion
from tri_planner.plan import Intensity, Sport
from tri_planner.workouts import RECOVERY_PURPOSE, purpose, workout

START = datetime(2027, 1, 5, 7, 0, tzinfo=UTC)


def _record(seconds: float) -> dict:
    return {"timestamp": START + timedelta(seconds=seconds)}


def _swim_laps(cool_metres: int = 150) -> list[tuple[float, float]]:
    """A 60-minute endurance swim at a 1:52 CSS (400, 4 × 50 drill, 4 × 500, 200) as a watch records it."""
    laps = [(500.0, 400.0)] + [(68.0, 50.0), (15.0, 0.0)] * 4 + [(590.0, 500.0), (30.0, 0.0)] * 4
    return [*laps, (200.0, float(cool_metres))]


def test_fit_laps_are_read():
    laps = [{"total_timer_time": t, "total_distance": d} for t, d in ((300, 0), (720, 6000), (240, 0))]
    summary = read_fit(fit_file([_record(0), _record(1260)], laps=laps))
    assert summary is not None and summary.laps == ((300.0, 0.0), (720.0, 6000.0), (240.0, 0.0))


def test_a_followed_swim_marks_each_step_and_the_short_cool_down():
    w = workout("Endurance swim", Sport.SWIM, Intensity.EASY, 60, 112)
    done = step_completion(w.steps, tuple(_swim_laps()))
    assert done is not None
    assert [d.complete for d in done] == [True, True, True, False]
    assert (done[-1].planned, done[-1].done, done[-1].metres) == (200, 150, True)
    # The whole cool-down done, and one more lap after the workout ended: all complete.
    full = step_completion(w.steps, (*_swim_laps(200), (60.0, 0.0)))
    assert full is not None and all(d.complete for d in full)


def test_a_ride_matches_with_the_rest_folded_into_the_cool_down():
    w = workout("Sweet-spot intervals", Sport.BIKE, Intensity.HARD, 75)
    # Warm-up 5 + 10, 3 × (12 + 4 rest), then the cool-down's 8 minutes less the last rest, then 8.
    laps = [(300, 0), (600, 0), *[(720, 0), (240, 0)] * 3, (240, 0), (480, 0)]
    done = step_completion(w.steps, tuple((float(s), float(m)) for s, m in laps))
    assert done is not None and all(d.complete for d in done)
    # Stopped 3 minutes into the last repeat: the repeats aren't complete and the cool-down isn't reached.
    stopped = step_completion(w.steps, tuple((float(s), 0.0) for s, _ in laps[:6]) + ((180.0, 0.0),))
    assert stopped is not None
    assert [d.complete for d in stopped[2:3]] == [False] and not stopped[3].reached


def test_laps_that_dont_follow_the_workout_give_no_marks():
    w = workout("Sweet-spot intervals", Sport.BIKE, Intensity.HARD, 75)
    assert step_completion(w.steps, ()) is None
    assert step_completion(w.steps, ((4500.0, 0.0),)) is None  # one lap for the whole ride
    assert step_completion(w.steps, tuple((300.0, 0.0) for _ in range(15))) is None  # auto-laps every 5 minutes
    run = workout("Long run", Sport.RUN, Intensity.EASY, 60)
    assert step_completion(run.steps, tuple((300.0, 1000.0) for _ in range(12))) is None  # auto-laps every km


def test_purpose_by_session_type():
    assert purpose("Sweet-spot intervals", Sport.BIKE, Intensity.HARD) == "builds threshold"
    assert purpose("Race rehearsal brick", Sport.BRICK, Intensity.HARD) == "race rehearsal"
    assert purpose("Sweet-spot intervals", Sport.BIKE, Intensity.EASY) == RECOVERY_PURPOSE
    assert purpose("Strength: legs", Sport.STRENGTH, Intensity.EASY) == "strength and durability"
    assert purpose("Something new", Sport.RUN, Intensity.EASY) == ""


def _followed(w, short_by: int = 50) -> list[dict]:
    """The laps of a watch that followed ``w``, the last step stopped ``short_by`` metres early."""
    laps = []
    for s in w.steps:
        for _ in range(s.repeats):
            laps.append({"total_timer_time": s.seconds, "total_distance": s.distance_m})
            if s.repeats > 1 and s.rest_seconds:
                laps.append({"total_timer_time": s.rest_seconds, "total_distance": 0})
    last = w.steps[-1]
    laps[-1] = {"total_timer_time": last.seconds * 0.7, "total_distance": last.distance_m - short_by}
    return laps
