//! The workout library, ported from tri-planner's `workouts.py`: the structure of every session the plan holds, scaled
//! to its minutes. Each session name the plan gives has a builder here that lays out a warm-up, a main set and a
//! cool-down for a given length: durations in seconds, and targets as training zones (1 to 5), a share of FTP for
//! targets narrower than a zone, or the race's own pace. Pure, so the watch workouts ([`crate::watch_workouts`]) are
//! built from it.
//!
//! Only the structures are ported (`workout` and what it reads); the words the planner writes for each step
//! (`workouts.describe`) come with each placement from `pulse-planner`. The reasoning behind the structures is in
//! `docs/training-science.md`, "Workouts". Parity: `contracts/fixtures/watch_workouts` (`tests/watch_workouts.rs`).
//!
//! Python's arithmetic is kept as it is: `round` rounds half to even, `//` floors.

use serde::{Deserialize, Serialize};

/// A session's sport (`plan.Sport`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sport {
    Swim,
    Bike,
    Run,
    Brick,
    Strength,
}

impl Sport {
    pub fn as_str(self) -> &'static str {
        match self {
            Sport::Swim => "swim",
            Sport::Bike => "bike",
            Sport::Run => "run",
            Sport::Brick => "brick",
            Sport::Strength => "strength",
        }
    }
}

/// How hard a session is (`plan.Intensity`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Intensity {
    #[default]
    Easy,
    Moderate,
    Hard,
}

/// Where a step is in the workout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    WarmUp,
    Main,
    CoolDown,
}

/// How hard: zones `low` to `high` (1 to 5). `ftp` narrows a bike target to a share of FTP (sweet spot); `race` means
/// the race's own pace instead of zones.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    pub low: u8,
    pub high: u8,
    pub ftp: Option<(f64, f64)>,
    pub race: bool,
}

impl Target {
    pub const fn zones(low: u8, high: u8) -> Self {
        Target { low, high, ftp: None, race: false }
    }
}

/// One block of a workout: `repeats` × `seconds` at `target`, with `rest_seconds` at `rest` between repeats (no rest
/// target: stand at the wall). `distance_m` fixes a swim distance; `seconds` is then its expected length. Strength
/// steps have no target.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub part: Part,
    pub sport: Sport,
    pub seconds: i64,
    pub target: Option<Target>,
    pub label: String,
    pub repeats: i64,
    pub rest_seconds: i64,
    pub rest: Option<Target>,
    pub note: String,
    pub distance_m: Option<i64>,
    /// Words shown instead of the numbers ("Relaxed"); the watch still gets the target.
    pub cue: String,
    /// What the rest between repeats is: "easy" (at `rest`), "walk", or at the wall when `rest` is `None`.
    pub rest_label: String,
}

impl Step {
    fn new(part: Part, sport: Sport, seconds: i64, target: Option<Target>, label: &str) -> Self {
        Step {
            part,
            sport,
            seconds,
            target,
            label: label.to_owned(),
            repeats: 1,
            rest_seconds: 0,
            rest: None,
            note: String::new(),
            distance_m: None,
            cue: String::new(),
            rest_label: "easy".to_owned(),
        }
    }

    fn at(part: Part, sport: Sport, seconds: i64, target: Target, label: &str) -> Self {
        Step::new(part, sport, seconds, Some(target), label)
    }

    fn note(mut self, note: &str) -> Self {
        self.note = note.to_owned();
        self
    }

    fn cue(mut self, cue: &str) -> Self {
        self.cue = cue.to_owned();
        self
    }

    fn repeated(mut self, repeats: i64, rest_seconds: i64, rest: Option<Target>) -> Self {
        self.repeats = repeats;
        self.rest_seconds = rest_seconds;
        self.rest = rest;
        self
    }

    pub fn total_seconds(&self) -> i64 {
        self.repeats * self.seconds + (self.repeats - 1) * self.rest_seconds
    }
}

/// A workout: its steps, and a line about the whole of it (why a recovery week's interval session is easy).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Workout {
    pub steps: Vec<Step>,
    pub note: String,
}

impl Workout {
    fn of(steps: Vec<Step>) -> Self {
        Workout { steps, note: String::new() }
    }

    pub fn total_seconds(&self) -> i64 {
        self.steps.iter().map(Step::total_seconds).sum()
    }
}

// Building blocks

pub const EASY: Target = Target::zones(1, 1);
pub const EASY_2: Target = Target::zones(1, 2);
pub const STEADY: Target = Target::zones(2, 2);
pub const TEMPO: Target = Target::zones(3, 3);
pub const THRESHOLD: Target = Target::zones(4, 4);
pub const HARD: Target = Target::zones(4, 5);
pub const SPRINT: Target = Target::zones(5, 5);
pub const RACE: Target = Target { low: 3, high: 3, ftp: None, race: true };
pub const SWEET_SPOT: Target = Target { low: 3, high: 4, ftp: Some((0.88, 0.93)), race: false };

/// A swim or run cool-down is by feel; a bike cool-down keeps its numbers (the trainer holds them).
const RELAXED: &str = "Relaxed";
const RELAXED_STRETCH: &str = "Relaxed, then stretch";
const CADENCE: &str = "Cadence 85–95.";

/// Python's `round` to a whole number: half to even.
pub fn round_even(x: f64) -> i64 {
    x.round_ties_even() as i64
}

/// Python's `//` by a positive divisor.
fn floor_div(a: i64, b: i64) -> i64 {
    a.div_euclid(b)
}

fn clamp(x: f64, lo: i64, hi: i64) -> i64 {
    round_even(x).clamp(lo, hi)
}

/// A bike cool-down of 10 minutes or more spins down from zone 2 to zone 1; a run cool-down is relaxed jogging, then
/// stretching.
fn cool_down(sport: Sport, seconds: i64) -> Vec<Step> {
    if sport == Sport::Bike && seconds >= 10 * 60 {
        let first = seconds / 2 / 60 * 60;
        return vec![
            Step::at(Part::CoolDown, sport, first, STEADY, "easy"),
            Step::at(Part::CoolDown, sport, seconds - first, EASY, "spinning"),
        ];
    }
    let cue = if sport == Sport::Run { RELAXED_STRETCH } else { "" };
    vec![Step::at(Part::CoolDown, sport, seconds, EASY, "easy").cue(cue)]
}

/// Before bike intervals, a third easy and the rest building into zone 2 (at least 10 minutes in all).
fn warm_up(sport: Sport, seconds: i64) -> Vec<Step> {
    if sport == Sport::Bike && seconds >= 10 * 60 {
        let first = seconds / 3 / 60 * 60;
        return vec![
            Step::at(Part::WarmUp, sport, first, EASY, "easy"),
            Step::at(Part::WarmUp, sport, seconds - first, STEADY, "building"),
        ];
    }
    vec![Step::at(Part::WarmUp, sport, seconds, EASY_2, "building")]
}

/// Warm up, hold one target, cool down.
fn steady(sport: Sport, minutes: i64, target: Target, label: &str, note: &str) -> Workout {
    let warm = if minutes >= 20 { clamp(minutes as f64 * 0.1, 5, 15) } else { 0 };
    let cool = if minutes >= 25 { clamp(minutes as f64 * 0.1, 5, 10) } else { 0 };
    let main = minutes - warm - cool;
    let mut steps = Vec::new();
    if warm != 0 {
        steps.push(Step::at(Part::WarmUp, sport, warm * 60, EASY, "easy"));
    }
    steps.push(Step::at(Part::Main, sport, main * 60, target, label).note(note));
    if cool != 0 {
        let cue = if sport == Sport::Run { RELAXED_STRETCH } else { "" };
        steps.push(Step::at(Part::CoolDown, sport, cool * 60, EASY, "easy").cue(cue));
    }
    Workout::of(steps)
}

/// How many repeats of `rep_s` (with `rest_s` between) fit in `available_s`, and the repeat length: at least `least`
/// repeats, shortened when even those don't fit.
fn reps(available_s: i64, mut rep_s: i64, rest_s: i64, least: i64, most: i64) -> (i64, i64) {
    let count = least.max(most.min(floor_div(available_s + rest_s, rep_s + rest_s)));
    if count * rep_s + (count - 1) * rest_s > available_s {
        rep_s = 60.max(floor_div(floor_div(available_s - (count - 1) * rest_s, count), 60) * 60);
    }
    (count, rep_s)
}

// Before hard work a warm-up is never under 10 minutes, a cool-down never under 5. Together they take at most this
// share of a session: a short one shrinks them before its main set.
const WARM_UP_LEAST: i64 = 10;
const COOL_DOWN_LEAST: i64 = 5;
const AROUND_SHARE: f64 = 0.45;

/// The warm-up and cool-down of an interval session, shrunk (the warm-up first, then the cool-down, to 10 and 5
/// minutes at least) so they take at most [`AROUND_SHARE`] of it, and whether they were.
fn shrink(minutes: i64, warm: i64, cool: i64) -> (i64, i64, bool) {
    let over = warm + cool - (minutes as f64 * AROUND_SHARE).floor() as i64;
    if over <= 0 {
        return (warm, cool, false);
    }
    let cut = over.min(0.max(warm - WARM_UP_LEAST));
    let (warm, over) = (warm - cut, over - cut);
    let cool = cool - over.min(0.max(cool - COOL_DOWN_LEAST));
    (warm, cool, true)
}

/// The shape of an interval session (`_intervals`' keyword arguments).
struct Intervals {
    sport: Sport,
    warm: i64,
    rep: f64,
    rest: f64,
    target: Target,
    label: &'static str,
    rest_target: Option<Target>,
    cool_least: i64,
    note: &'static str,
    least: i64,
    most: i64,
    work: Option<i64>,
    count: Option<i64>,
}

impl Intervals {
    fn new(sport: Sport, warm: i64, rep: f64, rest: f64, target: Target, label: &'static str) -> Self {
        Intervals {
            sport,
            warm,
            rep,
            rest,
            target,
            label,
            rest_target: Some(EASY),
            cool_least: 5,
            note: "",
            least: 2,
            most: 12,
            work: None,
            count: None,
        }
    }
}

/// Warm up for `warm` minutes, as many `rep`-minute repeats as fit, and cool down for the rest. With `work` (seconds)
/// and `count`, that many repeats making up that much work instead (another version of a session), the rest between
/// them shortened, to a minute at least, when they don't fit.
fn intervals(minutes: i64, s: Intervals) -> Workout {
    let (mut rep_s, mut rest_s) = (round_even(s.rep * 60.0), round_even(s.rest * 60.0));
    let (warm, cool_least, shrunk) = shrink(minutes, s.warm, s.cool_least);
    let available = (minutes - warm - cool_least) * 60;
    let count;
    if let (Some(work), Some(c)) = (s.work, s.count) {
        count = c;
        rep_s = 60.max(round_even(work as f64 / count as f64 / 60.0) * 60);
        if count > 1 && count * rep_s + (count - 1) * rest_s > available {
            rest_s = floor_div(floor_div(available - count * rep_s, count - 1), 30) * 30;
        }
        if (count > 1 && rest_s < 60) || count * rep_s + (count - 1) * rest_s > available {
            return Workout::default();
        }
    } else {
        let (c, r) = reps(available, rep_s, rest_s, s.least, s.most);
        count = c;
        rep_s = r;
        if shrunk {
            // A short session: the repeats fill the main set rather than leave a long cool-down.
            rep_s = rep_s.max(floor_div(floor_div(available - (count - 1) * rest_s, count), 60) * 60);
        }
    }
    let main =
        Step::at(Part::Main, s.sport, rep_s, s.target, s.label).repeated(count, rest_s, s.rest_target).note(s.note);
    let cool = minutes * 60 - warm * 60 - main.total_seconds();
    let mut steps = warm_up(s.sport, warm * 60);
    steps.push(main);
    if cool > 0 {
        steps.extend(cool_down(s.sport, cool));
    }
    Workout::of(steps)
}

// Swim
//
// Swims are laid out in metres, as a pool session is written: each piece's distance, and its expected time at the
// athlete's CSS (a reference CSS without one), so the session still fills its minutes.

pub const REFERENCE_CSS_S: i64 = 120;
/// Typical swim pace in each zone, as seconds per 100 m over CSS, to turn swim time into metres.
pub fn swim_zone_pace_s(zone: u8) -> i64 {
    match zone {
        1 => 22,
        2 => 12,
        3 => 5,
        4 => 0,
        _ => -4,
    }
}
const DRILL_PLUS_S: i64 = 25;
const KICK_PLUS_S: i64 = 45;

/// Expected seconds per 100 m.
fn pace(css: i64, target: Option<Target>, plus: Option<i64>) -> i64 {
    let plus = plus.unwrap_or_else(|| match target {
        Some(t) if !t.race => swim_zone_pace_s(t.high),
        _ => swim_zone_pace_s(3),
    });
    css + plus
}

/// One swim piece of `metres`, its seconds at the expected pace.
#[allow(clippy::too_many_arguments)]
fn piece(
    part: Part,
    css: i64,
    metres: i64,
    target: Target,
    label: &str,
    repeats: i64,
    rest: i64,
    plus: Option<i64>,
) -> Step {
    let seconds = 1.max(round_even(metres as f64 / 100.0 * pace(css, Some(target), plus) as f64));
    let mut s = Step::at(part, Sport::Swim, seconds, target, label).repeated(repeats, rest, None);
    s.distance_m = Some(metres);
    s
}

fn rounded(metres: f64) -> i64 {
    let step = if metres < 300.0 { 50 } else { 100 };
    50.max(round_even(metres / step as f64) * step)
}

/// The pieces, with the warm-up's first swim and the cool-down's first swim taking up the time left over, in
/// proportion to their own length. Those two keep their exact seconds; their metres are rounded.
fn swim(minutes: i64, css: i64, warm: Vec<Step>, main: Vec<Step>, cool: Vec<Step>) -> Workout {
    let fixed: i64 = warm[1..].iter().chain(&main).chain(&cool[1..]).map(Step::total_seconds).sum();
    let left = minutes * 60 - fixed;
    let (a, b) = (warm[0].seconds, cool[0].seconds);
    let first = 1.max(round_even((left * a) as f64 / (a + b) as f64));
    let second = left - first;
    if second <= 0 {
        return Workout::default(); // doesn't fit: `workout` holds the intensity instead
    }
    let fill = |s: &Step, seconds: i64| {
        let metres = rounded(seconds as f64 / pace(css, s.target, None) as f64 * 100.0);
        let mut out = Step::new(s.part, s.sport, seconds, s.target, &s.label).note(&s.note).cue(&s.cue);
        out.distance_m = Some(metres);
        out
    };
    let mut steps = vec![fill(&warm[0], first)];
    steps.extend(warm[1..].iter().cloned());
    steps.extend(main);
    steps.push(fill(&cool[0], second));
    steps.extend(cool[1..].iter().cloned());
    Workout::of(steps)
}

/// Repeats of `one` filling about `share` of the session.
fn count_of(minutes: i64, share: f64, one: &Step, least: i64, most: i64) -> i64 {
    let n = ((minutes * 60) as f64 * share + one.rest_seconds as f64) / (one.seconds + one.rest_seconds) as f64;
    clamp(n, least, most)
}

fn times(mut step: Step, count: i64) -> Step {
    step.repeats = count;
    step
}

fn technique(minutes: i64, css: Option<i64>) -> Workout {
    let css = css.unwrap_or(REFERENCE_CSS_S);
    let drill = piece(Part::Main, css, 50, EASY_2, "drill", 1, 15, Some(DRILL_PLUS_S))
        .note("Pick 2 or 3 drills; swim each smoothly.");
    let relaxed = piece(Part::Main, css, 100, STEADY, "relaxed", 1, 15, None);
    let (d, r) = (count_of(minutes, 0.3, &drill, 4, 16), count_of(minutes, 0.3, &relaxed, 3, 10));
    swim(
        minutes,
        css,
        vec![piece(Part::WarmUp, css, 300, EASY_2, "easy", 1, 0, None)],
        vec![times(drill, d), times(relaxed, r)],
        vec![piece(Part::CoolDown, css, 200, EASY, "easy choice", 1, 0, None).cue(RELAXED)],
    )
}

fn endurance_swim(minutes: i64, css: Option<i64>, rep: Option<i64>, rest: i64, count: Option<i64>) -> Workout {
    let css = css.unwrap_or(REFERENCE_CSS_S);
    let rep = rep.unwrap_or(if minutes >= 50 {
        500
    } else if minutes >= 35 {
        400
    } else {
        200
    });
    let one = piece(Part::Main, css, rep, STEADY, "steady", 1, rest, None);
    let count = count.unwrap_or_else(|| count_of(minutes, 0.7, &one, 1, 12));
    swim(
        minutes,
        css,
        vec![
            piece(Part::WarmUp, css, 400, EASY_2, "easy", 1, 0, None),
            piece(Part::WarmUp, css, 50, EASY_2, "drill", 4, 15, Some(DRILL_PLUS_S)),
        ],
        vec![times(one, count)],
        vec![piece(Part::CoolDown, css, 200, EASY, "easy choice", 1, 0, None).cue(RELAXED)],
    )
}

/// CSS repeats, about 40% of the session; with `count`, that many `rep` repeats.
fn css_intervals(minutes: i64, css: Option<i64>, rep: i64, rest: i64, count: Option<i64>) -> Workout {
    let css = css.unwrap_or(REFERENCE_CSS_S);
    let one = piece(Part::Main, css, rep, THRESHOLD, "at CSS", 1, rest, None);
    let count = count.unwrap_or_else(|| count_of(minutes, 0.4, &one, 3, 12));
    swim(
        minutes,
        css,
        vec![
            piece(Part::WarmUp, css, 400, EASY_2, "easy", 1, 0, None),
            piece(Part::WarmUp, css, 50, TEMPO, "build", 4, 15, None),
        ],
        vec![times(one, count)],
        vec![
            piece(Part::CoolDown, css, 300, EASY, "easy", 1, 0, None).cue(RELAXED),
            piece(Part::CoolDown, css, 200, EASY, "kick", 1, 0, Some(KICK_PLUS_S)),
        ],
    )
}

fn race_pace_swim(minutes: i64, css: Option<i64>) -> Workout {
    let css = css.unwrap_or(REFERENCE_CSS_S);
    let one = piece(Part::Main, css, 200, RACE, "at race pace", 1, 30, None);
    let count = count_of(minutes, 0.3, &one, 2, 4);
    swim(
        minutes,
        css,
        vec![
            piece(Part::WarmUp, css, 300, EASY_2, "easy", 1, 0, None),
            piece(Part::WarmUp, css, 50, TEMPO, "build", 4, 15, None),
        ],
        vec![times(one, count)],
        vec![piece(Part::CoolDown, css, 200, EASY, "easy", 1, 0, None).cue(RELAXED)],
    )
}

fn easy_swim(minutes: i64, css: Option<i64>, note: &str) -> Workout {
    let css = css.unwrap_or(REFERENCE_CSS_S);
    let one = piece(Part::Main, css, 200, EASY_2, "easy", 1, 20, None).note(note);
    let count = count_of(minutes, 0.6, &one, 1, 12);
    swim(
        minutes,
        css,
        vec![piece(Part::WarmUp, css, 200, EASY_2, "easy", 1, 0, None)],
        vec![times(one, count)],
        vec![piece(Part::CoolDown, css, 100, EASY, "easy choice", 1, 0, None).cue(RELAXED)],
    )
}

/// Warm-up and cool-down minutes around a `core` that must stay whole (a test).
fn around(minutes: i64, core: i64, warm_most: i64, cool_least: i64) -> (i64, i64) {
    let spare = minutes - core;
    let warm = warm_most.min(0.max(spare - cool_least));
    (warm, spare - warm)
}

fn too_short_for_test(sport: Sport, minutes: i64) -> Workout {
    steady(sport, minutes, THRESHOLD, "hard", "")
}

fn swim_test(minutes: i64) -> Workout {
    let (tt400, tt200) = (7 * 60, 4 * 60);
    let gap = if minutes >= 45 { 10 } else { 5 };
    if minutes < 11 + gap + 10 {
        return too_short_for_test(Sport::Swim, minutes);
    }
    let (warm, cool) = around(minutes, 11 + gap, 15, 5);
    let (gap, cool) = (gap * 60, cool * 60);
    let note = "Your best even effort. Note both times: your CSS per 100 m is (400 m time − 200 m time) ÷ 2, and \
                Settings works it out from them.";
    let trial = |seconds: i64, metres: i64| {
        let mut s = Step::at(Part::Main, Sport::Swim, seconds, HARD, "time trial").note(note);
        s.distance_m = Some(metres);
        s
    };
    Workout::of(vec![
        Step::at(Part::WarmUp, Sport::Swim, warm * 60, EASY_2, "easy, with a few builds"),
        trial(tt400, 400),
        Step::at(Part::Main, Sport::Swim, gap, EASY, "easy"),
        trial(tt200, 200),
        Step::at(Part::CoolDown, Sport::Swim, cool, EASY, "easy").cue(RELAXED),
    ])
}

// Bike

fn sweet_spot(minutes: i64, rep: f64, rest: f64, work: Option<i64>, count: Option<i64>) -> Workout {
    let mut s = Intervals::new(Sport::Bike, clamp(minutes as f64 * 0.2, 10, 15), rep, rest, SWEET_SPOT, "sweet spot");
    s.cool_least = 8;
    s.note = CADENCE;
    s.most = 5;
    s.work = work;
    s.count = count;
    intervals(minutes, s)
}

fn race_pace_intervals(minutes: i64, rep: f64, rest: f64, work: Option<i64>, count: Option<i64>) -> Workout {
    let mut s = Intervals::new(Sport::Bike, 15, rep, rest, RACE, "at race pace");
    s.cool_least = 10;
    s.most = 5;
    s.work = work;
    s.count = count;
    intervals(minutes, s)
}

fn race_pace_ride(minutes: i64) -> Workout {
    let mut s = Intervals::new(Sport::Bike, 15, 20.0, 5.0, RACE, "at race pace");
    s.cool_least = 10;
    s.least = 1;
    s.most = 4;
    intervals(minutes, s)
}

fn openers(minutes: i64) -> Workout {
    let mut s = Intervals::new(Sport::Bike, 15, 3.0, 3.0, RACE, "at race pace");
    s.most = 3;
    intervals(minutes, s)
}

fn long_ride_with_efforts(minutes: i64) -> Workout {
    let warm = clamp(minutes as f64 * 0.1, 10, 20);
    let cool = clamp(minutes as f64 * 0.08, 10, 15);
    let available = minutes - warm - cool;
    let count = clamp(available as f64 * 0.4 / 30.0, 1, 4);
    let efforts =
        Step::at(Part::Main, Sport::Bike, 20 * 60, RACE, "at race pace").repeated(count, 10 * 60, Some(STEADY));
    let steady_s = available * 60 - efforts.total_seconds();
    let mut steps = warm_up(Sport::Bike, warm * 60);
    steps.push(Step::at(Part::Main, Sport::Bike, steady_s, STEADY, "steady").note(CADENCE));
    steps.push(efforts);
    steps.extend(cool_down(Sport::Bike, cool * 60));
    Workout::of(steps)
}

fn bike_test(minutes: i64) -> Workout {
    let (settle, test) = (5, 20);
    if minutes < settle + test + 15 {
        return too_short_for_test(Sport::Bike, minutes);
    }
    let (warm, cool) = around(minutes, settle + test, 20, 5);
    let mut steps = vec![
        Step::at(
            Part::WarmUp,
            Sport::Bike,
            warm * 60,
            Target::zones(1, 3),
            "building, with 3 × 1 min hard near the end",
        ),
        Step::at(Part::Main, Sport::Bike, settle * 60, EASY, "easy"),
        Step::at(Part::Main, Sport::Bike, test * 60, HARD, "time trial")
            .note("Your best even effort. Your FTP is 95% of the average power."),
    ];
    steps.extend(cool_down(Sport::Bike, cool * 60));
    Workout::of(steps)
}

// Run

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Strides {
    Flat,
    Hill,
    Progression,
}

/// An easy run, then 6 × 20 s strides with a minute's walk (or 8 × 15 s hill strides, walking back down), then a
/// short jog. The progression version finishes the easy part with 5 minutes in zone 3 instead of the strides.
fn strides(minutes: i64, kind: Strides) -> Workout {
    let cool = if minutes < 50 { 3 } else { 5 };
    let mut steps = match kind {
        Strides::Progression => {
            let easy = minutes * 60 - cool * 60 - 5 * 60;
            vec![
                Step::at(Part::Main, Sport::Run, easy, STEADY, "easy"),
                Step::at(Part::Main, Sport::Run, 5 * 60, TEMPO, "progressing to steady").cue("Build to zone 3, smooth"),
            ]
        }
        Strides::Flat | Strides::Hill => {
            let (label, cue, count, seconds, walk) = if kind == Strides::Flat {
                ("strides", "Fast and relaxed, not a sprint", 6, 20, 60)
            } else {
                ("hill strides", "Up a gentle hill, quick and tall; walk back down", 8, 15, 60)
            };
            let mut rep =
                Step::at(Part::Main, Sport::Run, seconds, SPRINT, label).repeated(count, walk, Some(EASY)).cue(cue);
            rep.rest_label = "walk".to_owned();
            let easy = minutes * 60 - cool * 60 - rep.total_seconds();
            vec![Step::at(Part::Main, Sport::Run, easy, STEADY, "easy"), rep]
        }
    };
    steps.push(Step::at(Part::CoolDown, Sport::Run, cool * 60, EASY, "easy").cue(RELAXED));
    Workout::of(steps)
}

fn tempo(minutes: i64, rep: f64, rest: f64, work: Option<i64>, count: Option<i64>) -> Workout {
    let mut s = Intervals::new(Sport::Run, 15, rep, rest, TEMPO, "tempo");
    s.cool_least = 10;
    s.note = "Or the same efforts up a steady hill, jogging down.";
    s.most = 5;
    s.work = work;
    s.count = count;
    intervals(minutes, s)
}

fn race_pace_run(minutes: i64) -> Workout {
    steady(Sport::Run, minutes, RACE, "at race pace", "")
}

fn run_test(minutes: i64) -> Workout {
    let test = 30;
    if minutes < test + 10 {
        return too_short_for_test(Sport::Run, minutes);
    }
    let (warm, cool) = around(minutes, test, 15, 5);
    Workout::of(vec![
        Step::at(Part::WarmUp, Sport::Run, warm * 60, EASY_2, "easy, with 3 strides"),
        Step::at(Part::Main, Sport::Run, test * 60, HARD, "time trial")
            .note("Your best even effort, alone. Threshold pace is your average over the 30 minutes."),
        Step::at(Part::CoolDown, Sport::Run, cool * 60, EASY, "easy").cue(RELAXED_STRETCH),
    ])
}

// Brick

/// The minutes of a brick's run off the bike, its cool-down included: the last part of the session.
pub fn brick_run(minutes: i64) -> i64 {
    clamp(minutes as f64 * 0.2 / 5.0, 3, 8) * 5
}

fn brick(minutes: i64, race: bool) -> Workout {
    let run = brick_run(minutes);
    let warm = 15;
    let ride = minutes - run - warm;
    let cool = 5;
    let effort = if race { RACE } else { STEADY };
    let mut steps = warm_up(Sport::Bike, warm * 60);
    steps.push(
        Step::at(Part::Main, Sport::Bike, ride * 60, effort, if race { "at race pace" } else { "steady" })
            .note(if race { "Rehearse your race fuelling." } else { CADENCE }),
    );
    steps.push(
        Step::at(Part::Main, Sport::Run, (run - cool) * 60, effort, "run off the bike")
            .note("Change quickly, as in transition."),
    );
    steps.push(Step::at(Part::CoolDown, Sport::Run, cool * 60, EASY, "walk or jog").cue(RELAXED));
    Workout::of(steps)
}

// Strength

fn exercises(part: &str) -> &'static str {
    match part {
        "lower" | "legs" => "Squat, Romanian deadlift, split squat, calf raise, side plank",
        "upper" => "Bench press or push-up, row, overhead press, pull-up, plank",
        "push" => "Bench press or push-up, overhead press, dips, plank",
        "pull" => "Row, pull-up, face pull, back extension, side plank",
        "upper body and core" => "Bench press or push-up, row, pull-up, plank, dead bug, side plank",
        "lower body and core" => "Squat, Romanian deadlift, split squat, calf raise, dead bug, side plank",
        "body weight" => "Squat, split squat, push-up, towel or table row, glute bridge, calf raise, plank",
        "body weight, upper body and core" => "Push-up, towel or table row, pike push-up, plank, dead bug, side plank",
        "body weight, lower body and core" => "Squat, split squat, glute bridge, calf raise, dead bug, side plank",
        _ => "Squat, Romanian deadlift, push-up or bench press, row, plank",
    }
}

/// Running back from an injury: `run` minutes of easy running and `walk` of walking, repeated, the last walk the
/// cool-down; from 30 minutes, a 5-minute brisk walk first.
fn run_walk(minutes: i64, run: i64, walk: i64) -> Workout {
    let total = minutes * 60;
    let warm = if minutes >= 30 { 5 * 60 } else { 0 };
    let (rep, rest) = ((run * 60).min(total), walk * 60);
    let count = 1.max(floor_div(total - warm, (rep + rest).max(1)));
    let mut main = Step::at(Part::Main, Sport::Run, rep, EASY_2, "run")
        .repeated(count, if count > 1 { rest } else { 0 }, Some(EASY))
        .cue("Easy: you can talk");
    main.rest_label = "walk".to_owned();
    let mut steps = Vec::new();
    if warm != 0 {
        steps.push(Step::at(Part::WarmUp, Sport::Run, warm, EASY, "brisk walk"));
    }
    let cool = total - warm - main.total_seconds();
    steps.push(main);
    if cool != 0 {
        steps.push(Step::at(Part::CoolDown, Sport::Run, cool, EASY, "walk"));
    }
    Workout {
        steps,
        note: "Stop if pain builds as you go. If it's worse the next morning, make the next run shorter.".to_owned(),
    }
}

/// `Run-walk: 4 min run, 1 min walk` → (4, 1).
fn run_walk_ratio(name: &str) -> Option<(i64, i64)> {
    let rest = name.strip_prefix("Run-walk: ")?;
    let (run, rest) = rest.split_once(" min run, ")?;
    let walk = rest.strip_suffix(" min walk")?;
    let digits = |s: &str| (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok()).flatten();
    Some((digits(run)?, digits(walk)?))
}

fn strength(part: &str, minutes: i64) -> Workout {
    let (warm, cool) = if minutes >= 40 { (10, 5) } else { (5, 5) };
    Workout::of(vec![
        Step::new(Part::WarmUp, Sport::Strength, warm * 60, None, "mobility and activation"),
        Step::new(Part::Main, Sport::Strength, (minutes - warm - cool) * 60, None, exercises(part))
            .note("3 sets of 6–10, stopping 2 reps short of failure."),
        Step::new(Part::CoolDown, Sport::Strength, cool * 60, None, "stretch"),
    ])
}

// The library

/// How a session's structure is built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Build {
    Technique,
    EnduranceSwim,
    CssIntervals,
    SwimTest,
    RacePaceSwim,
    ShortSwim,
    EasySwim,
    LongRide,
    EnduranceRide,
    EasyRide,
    EasySpin,
    SweetSpot,
    RacePaceIntervals,
    RacePaceRide,
    Openers,
    LongRideWithEfforts,
    BikeTest,
    LongRun,
    EasyRun,
    Strides,
    Tempo,
    RacePaceRun,
    RunTest,
    Brick,
    RaceRehearsal,
}

/// Another version of a session.
#[derive(Debug, Clone, Copy)]
enum Variant {
    /// About `rep`-minute repeats making up the base's work, with rest in proportion (`_same_work`).
    SameWork {
        rep: f64,
        rest: f64,
        more: bool,
    },
    /// About `rep`-metre repeats making up the base's metres (`_same_metres`).
    SameMetres {
        rep: i64,
        rest: i64,
        more: bool,
    },
    Strides(Strides),
}

struct Entry {
    build: Build,
    hard: bool,
    swim: bool,
    variants: &'static [Variant],
}

const LEGS_HEAVY: &str = "Stop early if your legs feel heavy.";
pub const RECOVERY_NOTE: &str = "Recovery week: easy throughout, no hard efforts.";

const CSS_SETS: &[Variant] =
    &[Variant::SameMetres { rep: 100, rest: 15, more: true }, Variant::SameMetres { rep: 400, rest: 30, more: false }];
const ENDURANCE_SWIMS: &[Variant] =
    &[Variant::SameMetres { rep: 300, rest: 20, more: true }, Variant::SameMetres { rep: 1000, rest: 45, more: false }];
const STRIDES_SETS: &[Variant] = &[Variant::Strides(Strides::Hill), Variant::Strides(Strides::Progression)];
const SWEET_SPOTS: &[Variant] =
    &[Variant::SameWork { rep: 9.0, rest: 3.0, more: true }, Variant::SameWork { rep: 18.0, rest: 6.0, more: false }];
const RACE_PACE_SETS: &[Variant] =
    &[Variant::SameWork { rep: 10.0, rest: 3.0, more: true }, Variant::SameWork { rep: 20.0, rest: 6.0, more: false }];
const TEMPOS: &[Variant] =
    &[Variant::SameWork { rep: 12.0, rest: 3.0, more: false }, Variant::SameWork { rep: 6.0, rest: 1.5, more: true }];

/// Session name → its structure. Names are the ones `races.py` gives sessions, and the easy versions the rules swap in.
fn library(name: &str) -> Option<Entry> {
    let e = |build, hard, swim, variants| Some(Entry { build, hard, swim, variants });
    match name {
        "Technique and drills" => e(Build::Technique, false, true, &[]),
        "Endurance swim" => e(Build::EnduranceSwim, false, true, ENDURANCE_SWIMS),
        "Threshold intervals (CSS)" | "Threshold swim (CSS)" => e(Build::CssIntervals, true, true, CSS_SETS),
        "Swim test: 400 m and 200 m time trials (CSS)" => e(Build::SwimTest, true, false, &[]),
        "Easy swim with race-pace efforts" => e(Build::RacePaceSwim, false, true, &[]),
        "Short swim" => e(Build::ShortSwim, false, true, &[]),
        "Easy swim" => e(Build::EasySwim, false, true, &[]),
        "Long ride" => e(Build::LongRide, false, false, &[]),
        "Endurance ride" => e(Build::EnduranceRide, false, false, &[]),
        "Easy ride" => e(Build::EasyRide, false, false, &[]),
        "Easy spin" => e(Build::EasySpin, false, false, &[]),
        "Sweet-spot intervals" => e(Build::SweetSpot, true, false, SWEET_SPOTS),
        "Race-pace intervals" => e(Build::RacePaceIntervals, true, false, RACE_PACE_SETS),
        "Race-pace ride" => e(Build::RacePaceRide, false, false, &[]),
        "Ride with race-pace openers" => e(Build::Openers, false, false, &[]),
        "Long ride with race-pace efforts" => e(Build::LongRideWithEfforts, false, false, &[]),
        "Bike test: 20-minute time trial (FTP)" => e(Build::BikeTest, true, false, &[]),
        "Long run" => e(Build::LongRun, false, false, &[]),
        "Easy run" | "Short shakeout run" => e(Build::EasyRun, false, false, &[]),
        "Easy run with strides" | "Run with strides" => e(Build::Strides, false, false, STRIDES_SETS),
        "Tempo or hills" => e(Build::Tempo, true, false, TEMPOS),
        "Race-pace run" => e(Build::RacePaceRun, true, false, &[]),
        "Run test: 30-minute time trial (threshold pace)" => e(Build::RunTest, true, false, &[]),
        "Brick: long ride then run" => e(Build::Brick, false, false, &[]),
        "Race rehearsal brick" => e(Build::RaceRehearsal, false, false, &[]),
        _ => None,
    }
}

/// A base structure, or another version's: `rep` and `rest` (minutes, or metres and seconds for a swim) and `work`
/// (seconds, or metres for a swim) with `count` repeats.
#[derive(Debug, Clone, Copy, Default)]
struct Shape {
    rep: Option<f64>,
    rest: Option<f64>,
    work_count: Option<(i64, i64)>,
}

fn build(b: Build, minutes: i64, css: Option<i64>, shape: Shape) -> Workout {
    let rep = |default: f64| shape.rep.unwrap_or(default);
    let rest = |default: f64| shape.rest.unwrap_or(default);
    let (work, count) = match shape.work_count {
        Some((w, c)) => (Some(w), Some(c)),
        None => (None, None),
    };
    let swim_rep = shape.rep.map(|r| r as i64);
    match b {
        Build::Technique => technique(minutes, css),
        Build::EnduranceSwim => endurance_swim(minutes, css, swim_rep, rest(30.0) as i64, count),
        Build::CssIntervals => css_intervals(minutes, css, swim_rep.unwrap_or(200), rest(20.0) as i64, count),
        Build::SwimTest => swim_test(minutes),
        Build::RacePaceSwim => race_pace_swim(minutes, css),
        Build::ShortSwim => easy_swim(minutes, css, ""),
        Build::EasySwim => easy_swim(minutes, css, LEGS_HEAVY),
        Build::LongRide => {
            steady(Sport::Bike, minutes, STEADY, "steady", "Cadence 85–95. Last 20 min may drift to the top of zone 2.")
        }
        Build::EnduranceRide => steady(Sport::Bike, minutes, STEADY, "steady", CADENCE),
        Build::EasyRide => steady(Sport::Bike, minutes, EASY_2, "easy", ""),
        Build::EasySpin => steady(Sport::Bike, minutes, EASY_2, "easy", LEGS_HEAVY),
        Build::SweetSpot => sweet_spot(minutes, rep(12.0), rest(4.0), work, count),
        Build::RacePaceIntervals => race_pace_intervals(minutes, rep(15.0), rest(5.0), work, count),
        Build::RacePaceRide => race_pace_ride(minutes),
        Build::Openers => openers(minutes),
        Build::LongRideWithEfforts => long_ride_with_efforts(minutes),
        Build::BikeTest => bike_test(minutes),
        Build::LongRun => {
            steady(Sport::Run, minutes, STEADY, "steady", "Keep it conversational; walk the steep hills.")
        }
        Build::EasyRun => steady(Sport::Run, minutes, EASY_2, "easy", ""),
        Build::Strides => strides(minutes, Strides::Flat),
        Build::Tempo => tempo(minutes, rep(8.0), rest(2.0), work, count),
        Build::RacePaceRun => race_pace_run(minutes),
        Build::RunTest => run_test(minutes),
        Build::Brick => brick(minutes, false),
        Build::RaceRehearsal => brick(minutes, true),
    }
}

/// The base version's repeated set: the main step with the most repeats (the first of them).
fn main_set(w: &Workout) -> Option<&Step> {
    let mut best: Option<&Step> = None;
    for s in w.steps.iter().filter(|s| s.part == Part::Main) {
        if best.is_none_or(|b| s.repeats > b.repeats) {
            best = Some(s);
        }
    }
    best
}

/// How many repeats another version splits the base's `total` into: about `total / rep`, but more than the base's
/// `base` repeats for a version of shorter ones (`more`) and fewer for longer ones. Of the counts next to that, the one
/// whose repeats, `rounded` as they are written, add up nearest the total. 0: there is no fewer.
fn other_count(base: i64, total: f64, rep: f64, more: bool, rounded: impl Fn(f64) -> f64) -> i64 {
    let mut n = 1.max(round_even(total / rep));
    n = if more { n.max(base + 1) } else { n.min(base - 1) };
    let near: Vec<i64> =
        [n - 1, n, n + 1].into_iter().filter(|&c| c >= 1 && if more { c > base } else { c < base }).collect();
    let key = |c: i64| ((c as f64 * rounded(total / c as f64) - total).abs(), (c - n).abs());
    near.into_iter()
        .fold(None::<i64>, |best, c| match best {
            Some(b) if key(b).partial_cmp(&key(c)) != Some(std::cmp::Ordering::Greater) => Some(b),
            _ => Some(c),
        })
        .unwrap_or(0)
}

/// A swim repeat's distance as a pool set writes it: to 50 m, or 100 m from 400 m.
fn pool_metres(metres: f64) -> i64 {
    let step = if metres >= 400.0 { 100 } else { 50 };
    50.max(round_even(metres / step as f64) * step)
}

fn version(entry: &Entry, v: Variant, minutes: i64, css: Option<i64>) -> Workout {
    match v {
        Variant::Strides(kind) => strides(minutes, kind),
        Variant::SameWork { rep, rest, more } => {
            let base_w = build(entry.build, minutes, css, Shape::default());
            let Some(base) = main_set(&base_w) else { return Workout::default() };
            let work = base.repeats * base.seconds;
            let rounded = |x: f64| 60.0_f64.max((round_even(x / 60.0) * 60) as f64);
            let count = other_count(base.repeats, work as f64, rep * 60.0, more, rounded);
            if count < 1 {
                return Workout::default();
            }
            let rest_min = 1.0_f64.max(round_even(rest / rep * work as f64 / count as f64 / 60.0 / 0.5) as f64 * 0.5);
            build(
                entry.build,
                minutes,
                css,
                Shape { rep: Some(rep), rest: Some(rest_min), work_count: Some((work, count)) },
            )
        }
        Variant::SameMetres { rep, rest, more } => {
            let base_w = build(entry.build, minutes, css, Shape::default());
            let Some(base) = main_set(&base_w) else { return Workout::default() };
            let Some(distance) = base.distance_m.filter(|d| *d != 0) else { return Workout::default() };
            let metres = base.repeats * distance;
            let count = other_count(base.repeats, metres as f64, rep as f64, more, |x| pool_metres(x) as f64);
            if count < 1 {
                return Workout::default();
            }
            let rep = pool_metres(metres as f64 / count as f64);
            build(
                entry.build,
                minutes,
                css,
                Shape { rep: Some(rep as f64), rest: Some(rest as f64), work_count: Some((metres, count)) },
            )
        }
    }
}

fn fits(w: &Workout, minutes: i64) -> bool {
    !w.steps.is_empty()
        && w.total_seconds() == minutes * 60
        && w.steps.iter().all(|s| s.seconds > 0 && s.rest_seconds >= 0)
}

/// A workout's main set as an athlete tells versions apart: what each block is and how many repeats.
fn structure(w: &Workout) -> Vec<(&str, i64)> {
    w.steps.iter().filter(|s| s.part == Part::Main).map(|s| (s.label.as_str(), s.repeats)).collect()
}

/// The versions of a session that fit `minutes`, each a different structure.
fn versions(entry: &Entry, minutes: i64, css: Option<i64>) -> Vec<Workout> {
    let mut out: Vec<Workout> = Vec::new();
    let built = std::iter::once(build(entry.build, minutes, css, Shape::default()))
        .chain(entry.variants.iter().map(|v| version(entry, *v, minutes, css)));
    for w in built {
        if fits(&w, minutes) && out.iter().all(|o| structure(o) != structure(&w)) {
            out.push(w);
        }
    }
    out
}

/// `w` with `extra_s` more seconds of easy work: half on its first warm-up step, the rest on its first cool-down step
/// (a swim's metres follow). Unchanged without both.
fn padded(w: Workout, extra_s: i64, css: Option<i64>) -> Workout {
    let warm = w.steps.iter().position(|s| s.part == Part::WarmUp && s.repeats == 1);
    let cool = w.steps.iter().position(|s| s.part == Part::CoolDown && s.repeats == 1);
    let (Some(warm), Some(cool)) = (warm, cool) else { return w };
    let first = extra_s / 2 / 60 * 60;
    let mut steps = w.steps;
    for (i, more) in [(warm, first), (cool, extra_s - first)] {
        let s = &mut steps[i];
        s.seconds += more;
        if s.distance_m.is_some() {
            let css = css.unwrap_or(REFERENCE_CSS_S);
            s.distance_m = Some(rounded(s.seconds as f64 / pace(css, s.target, None) as f64 * 100.0));
        }
    }
    Workout { steps, note: w.note }
}

/// The structure of a session called `name`, `minutes` long (`workouts.workout`). `css` (seconds per 100 m) sets a
/// swim's metres; without it they come from a reference CSS. `variant` picks one of its versions (0: the base), counted
/// among those distinct at this length.
///
/// A hard session made easy becomes a steady one. A name the library doesn't know is held at its intensity between a
/// warm-up and a cool-down. With `work` shorter than `minutes` (a key session that easy minutes were folded into), the
/// hard set is the one for `work` minutes and the rest is a longer warm-up and cool-down.
pub fn workout(
    name: &str,
    sport: Sport,
    intensity: Intensity,
    minutes: i64,
    css: Option<i64>,
    variant: i64,
    work: i64,
) -> Workout {
    let css = css.filter(|c| *c != 0);
    if sport == Sport::Strength {
        let part = name.strip_prefix("Strength: ").unwrap_or(name).trim().to_lowercase();
        return strength(&part, minutes);
    }
    if sport == Sport::Run
        && let Some((run, walk)) = run_walk_ratio(name)
    {
        return run_walk(minutes, run, walk);
    }
    let entry = library(name);
    let main = if sport == Sport::Brick { Sport::Bike } else { sport };
    if let Some(e) = &entry
        && e.hard
        && intensity == Intensity::Easy
    {
        let mut easy =
            if sport == Sport::Swim { endurance_swim(minutes, css, None, 30, None) } else { Workout::default() };
        if !fits(&easy, minutes) {
            easy = steady(main, minutes, STEADY, "steady", "");
        }
        return Workout { steps: easy.steps, note: RECOVERY_NOTE.to_owned() };
    }
    if 0 < work && work < minutes {
        let sized = workout(name, sport, intensity, work, css, variant, 0);
        let padded = padded(sized, (minutes - work) * 60, css);
        if padded.total_seconds() == minutes * 60 {
            return padded;
        }
    }
    if let Some(e) = &entry {
        if variant == 0 {
            let base = build(e.build, minutes, if e.swim { css } else { None }, Shape::default());
            if fits(&base, minutes) {
                return base;
            }
        }
        // Far shorter than the plan ever makes it, a structure may not fit at all: hold the intensity instead.
        let found = versions(e, minutes, if e.swim { css } else { None });
        if !found.is_empty() {
            let i = usize::try_from(variant.rem_euclid(found.len() as i64)).unwrap_or(0);
            return found.into_iter().nth(i).unwrap_or_default();
        }
    }
    let (target, label) = match intensity {
        Intensity::Easy => (EASY_2, "steady"),
        Intensity::Moderate => (TEMPO, ""),
        Intensity::Hard => (THRESHOLD, ""),
    };
    steady(main, minutes, target, label, "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_walk_names_are_read() {
        assert_eq!(run_walk_ratio("Run-walk: 4 min run, 1 min walk"), Some((4, 1)));
        assert_eq!(run_walk_ratio("Run-walk: 4 min run, 1 min walk!"), None);
        assert_eq!(run_walk_ratio("Run-walk:  min run, 1 min walk"), None);
    }

    #[test]
    fn every_named_session_fills_its_minutes() {
        for name in [
            "Technique and drills",
            "Endurance swim",
            "Threshold swim (CSS)",
            "Sweet-spot intervals",
            "Race-pace intervals",
            "Tempo or hills",
            "Run with strides",
            "Brick: long ride then run",
            "Long ride with race-pace efforts",
        ] {
            for minutes in [30, 45, 60, 90] {
                for variant in 0..3 {
                    let sport = match name {
                        n if n.contains("swim") || n.contains("Technique") => Sport::Swim,
                        n if n.contains("run") || n.contains("Tempo") => Sport::Run,
                        n if n.starts_with("Brick") => Sport::Brick,
                        _ => Sport::Bike,
                    };
                    let w = workout(name, sport, Intensity::Moderate, minutes, Some(100), variant, 0);
                    assert_eq!(w.total_seconds(), minutes * 60, "{name} at {minutes} min, version {variant}");
                }
            }
        }
    }
}
