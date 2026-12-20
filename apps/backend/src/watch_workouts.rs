//! Planned sessions as watch workouts, ported from tri-planner's `watch_workouts.py`: steps with a duration or a
//! distance and a numeric target. The workout library ([`crate::workout_library`]) gives each session's structure with
//! zone targets; here each step gets the numbers a watch holds it to, from the user's thresholds: watts from FTP, heart
//! rate from threshold heart rate, run pace from threshold pace and swim pace from CSS. A sport with no threshold gets
//! an open target and the perceived effort (RPE) as the step's cue. Swim steps are in metres when there is a CSS.
//!
//! Only swim, bike and run are sent: a brick becomes a ride and a run; strength is not sent. [`intervals_text`] writes
//! a workout in intervals.icu's workout builder format, which [`crate::send_workouts`] sends. Pure. Parity:
//! `contracts/fixtures/watch_workouts` (`tests/watch_workouts.rs`).

use serde::{Deserialize, Serialize};

use crate::nutrition::SessionFuelling;
use crate::workout_library::{self as library, Intensity, Part, Sport, Step, Target, round_even, swim_zone_pace_s};
use crate::zones::{
    DistanceUnit, HEART_RATE_BOUNDS, KM_PER_MILE, POWER_BOUNDS, RUN_PACE_BOUNDS, SWIM_OFFSETS_S, format_pace,
};

/// The open end of zone 1 and zone 5 as a share of the threshold.
const POWER_OPEN: (f64, f64) = (0.40, 1.50);
const HEART_RATE_OPEN: (f64, f64) = (0.55, 1.10);
const RUN_PACE_OPEN: (f64, f64) = (1.45, 0.90);
/// Seconds per 100 m over CSS.
const SWIM_OPEN_S: (i64, i64) = (30, -8);
/// The share of race pace either side of the race effort.
const RACE_BAND: f64 = 0.02;
const RACE_SWIM_BAND_S: f64 = 2.0;

/// The settings the watch workouts read: the thresholds (0 counts as unset, as in Python) and the distance unit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub distance_unit: DistanceUnit,
    pub ftp_w: Option<i64>,
    pub threshold_hr: Option<i64>,
    pub run_threshold_s_per_km: Option<i64>,
    pub swim_css_s_per_100m: Option<i64>,
}

fn set(x: Option<i64>) -> Option<i64> {
    x.filter(|v| *v != 0)
}

impl Settings {
    pub fn ftp(&self) -> Option<i64> {
        set(self.ftp_w)
    }
    pub fn threshold_hr(&self) -> Option<i64> {
        set(self.threshold_hr)
    }
    pub fn run_threshold(&self) -> Option<i64> {
        set(self.run_threshold_s_per_km)
    }
    pub fn css(&self) -> Option<i64> {
        set(self.swim_css_s_per_100m)
    }
}

/// How hard a race's legs are held (`races.RaceEffort`): seconds per 100 m slower than CSS, a share of FTP, a share of
/// threshold speed. `pulse-planner` gives each placement its own (`race_effort`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RaceEffort {
    pub swim_css_plus_s: f64,
    pub bike_ftp: f64,
    pub run_threshold: f64,
}

impl Default for RaceEffort {
    fn default() -> Self {
        RaceEffort { swim_css_plus_s: 9.0, bike_ftp: 0.77, run_threshold: 0.90 }
    }
}

/// What a step is held to. Pace is seconds per km (run) or per 100 m (swim).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Power,
    HeartRate,
    Pace,
    Open,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepKind {
    #[serde(rename = "warmup")]
    WarmUp,
    Active,
    Rest,
    #[serde(rename = "cooldown")]
    CoolDown,
}

/// A step's target from its easier edge to its harder one: watts or heart rate rise, paces (seconds) fall. `rpe` is
/// the perceived effort, the only guide when the target is open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Goal {
    pub kind: Kind,
    pub easier: i64,
    pub harder: i64,
    pub rpe: String,
}

impl Goal {
    fn open(rpe: &str) -> Self {
        Goal { kind: Kind::Open, easier: 0, harder: 0, rpe: rpe.to_owned() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchStep {
    pub kind: StepKind,
    pub seconds: i64,
    pub goal: Goal,
    pub label: String,
    /// A swim step in metres; `seconds` is then its expected length.
    pub metres: Option<i64>,
    pub note: String,
}

/// `count` × the steps (the work, then the rest after it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repeat {
    pub count: i64,
    pub steps: Vec<WatchStep>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Item {
    Step(WatchStep),
    Repeat(Repeat),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchWorkout {
    /// Swim, bike or run.
    pub sport: Sport,
    pub name: String,
    pub steps: Vec<Item>,
    pub notes: String,
    /// Part of a brick (`bike` or `run`), so each part is its own workout; empty for other sessions. A session on the
    /// commute names its parts `to_work`, `home` and `window` ([`crate::send_workouts`]).
    pub part: String,
}

impl WatchWorkout {
    pub fn seconds(&self) -> i64 {
        self.steps
            .iter()
            .map(|s| match s {
                Item::Step(x) => x.seconds,
                Item::Repeat(r) => r.count * r.steps.iter().map(|x| x.seconds).sum::<i64>(),
            })
            .sum()
    }

    /// Every step, repeats opened.
    pub fn flat(&self) -> impl Iterator<Item = &WatchStep> {
        self.steps.iter().flat_map(|s| match s {
            Item::Step(x) => std::slice::from_ref(x).iter(),
            Item::Repeat(r) => r.steps.iter(),
        })
    }
}

/// A planned session, as the planner places it (`plan.Session`): what [`for_session`] reads.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Session {
    pub id: String,
    pub sport: Sport,
    pub name: String,
    pub minutes: i64,
    #[serde(default)]
    pub intensity: Intensity,
    #[serde(default)]
    pub variant: i64,
    #[serde(default)]
    pub work: i64,
}

/// Swim, bike, run and bricks go to the watch; strength doesn't.
pub fn is_sent(sport: Sport) -> bool {
    matches!(sport, Sport::Swim | Sport::Bike | Sport::Run | Sport::Brick)
}

/// Perceived effort on a 1–10 scale for each zone.
fn rpe(zone: u8) -> (u8, u8) {
    match zone {
        1 => (1, 2),
        2 => (3, 4),
        3 => (5, 6),
        4 => (7, 8),
        _ => (9, 10),
    }
}

/// The zone the race's pace falls in.
fn race_zone(sport: Sport, effort: &RaceEffort) -> u8 {
    let n = match sport {
        Sport::Bike => POWER_BOUNDS.iter().filter(|b| effort.bike_ftp >= **b).count(),
        Sport::Run => RUN_PACE_BOUNDS.iter().filter(|b| 1.0 / effort.run_threshold <= **b).count(),
        _ => SWIM_OFFSETS_S.iter().filter(|o| effort.swim_css_plus_s <= **o as f64).count(),
    };
    1 + n as u8
}

fn zones_of(sport: Sport, target: &Target, effort: &RaceEffort) -> (u8, u8) {
    if target.race {
        let z = race_zone(sport, effort);
        return (z, z);
    }
    (target.low, target.high)
}

fn round_times(x: i64, share: f64) -> i64 {
    round_even(x as f64 * share)
}

/// Zones `low` to `high` of a value that rises with effort.
fn rising(values: [i64; 4], low: u8, high: u8, threshold: i64, open: (f64, f64)) -> (i64, i64) {
    let lo = if low > 1 { values[usize::from(low) - 2] } else { round_times(threshold, open.0) };
    let hi = match high {
        5 => round_times(threshold, open.1),
        4 => values[3],
        h => values[usize::from(h) - 1] - 1,
    };
    (lo, hi)
}

/// Zones `low` to `high` of a pace (seconds fall with effort); `None` where the zone is open.
fn falling(values: [i64; 4], low: u8, high: u8) -> (Option<i64>, Option<i64>) {
    let slow = (low > 1).then(|| values[usize::from(low) - 2]);
    let fast = match high {
        5 => None,
        4 => Some(values[3]),
        h => Some(values[usize::from(h) - 1] + 1),
    };
    (slow, fast)
}

/// The target in numbers: what a watch alerts on.
pub fn goal(sport: Sport, target: Option<&Target>, settings: &Settings, effort: &RaceEffort) -> Goal {
    let Some(target) = target else { return Goal::open("RPE 1–2") };
    let (low, high) = zones_of(sport, target, effort);
    let rpe = format!("RPE {}–{}", rpe(low).0, rpe(high).1);
    let make = |kind, (easier, harder): (i64, i64)| Goal { kind, easier, harder, rpe: rpe.clone() };
    if sport == Sport::Bike
        && let Some(ftp) = settings.ftp()
    {
        let share =
            if target.race { Some((effort.bike_ftp - RACE_BAND, effort.bike_ftp + RACE_BAND)) } else { target.ftp };
        if let Some((a, b)) = share {
            return make(Kind::Power, (round_times(ftp, a), round_times(ftp, b)));
        }
        return make(Kind::Power, rising(POWER_BOUNDS.map(|b| round_times(ftp, b)), low, high, ftp, POWER_OPEN));
    }
    if sport == Sport::Run
        && let Some(threshold) = settings.run_threshold()
    {
        if target.race {
            let s = effort.run_threshold;
            return make(
                Kind::Pace,
                (round_even(threshold as f64 / (s - RACE_BAND)), round_even(threshold as f64 / (s + RACE_BAND))),
            );
        }
        let (slow, fast) = falling(RUN_PACE_BOUNDS.map(|b| round_times(threshold, b)), low, high);
        return make(
            Kind::Pace,
            (
                slow.unwrap_or_else(|| round_times(threshold, RUN_PACE_OPEN.0)),
                fast.unwrap_or_else(|| round_times(threshold, RUN_PACE_OPEN.1)),
            ),
        );
    }
    if sport == Sport::Swim
        && let Some(css) = settings.css()
    {
        if target.race {
            let plus = effort.swim_css_plus_s;
            let c = css as f64;
            return make(
                Kind::Pace,
                (round_even(c + plus + RACE_SWIM_BAND_S), round_even(c + plus - RACE_SWIM_BAND_S)),
            );
        }
        let (slow, fast) = falling(SWIM_OFFSETS_S.map(|o| css + o), low, high);
        return make(Kind::Pace, (slow.unwrap_or(css + SWIM_OPEN_S.0), fast.unwrap_or(css + SWIM_OPEN_S.1)));
    }
    if sport != Sport::Swim
        && let Some(thr) = settings.threshold_hr()
    {
        return make(
            Kind::HeartRate,
            rising(HEART_RATE_BOUNDS.map(|b| round_times(thr, b)), low, high, thr, HEART_RATE_OPEN),
        );
    }
    Goal::open(&rpe)
}

/// Metres swum in `seconds` at the target's pace, rounded to 50 m (25 m under 100 m); `None` without a CSS.
pub fn swim_metres(seconds: i64, target: Option<&Target>, settings: &Settings, effort: &RaceEffort) -> Option<i64> {
    let css = settings.css()?;
    let plus = match target {
        None => swim_zone_pace_s(1) as f64,
        Some(t) if t.race => effort.swim_css_plus_s,
        Some(t) => swim_zone_pace_s(t.high) as f64,
    };
    let metres = seconds as f64 / (css as f64 + plus) * 100.0;
    let step = if metres < 100.0 { 25 } else { 50 };
    Some(step.max(round_even(metres / step as f64) * step))
}

fn step_kind(part: Part) -> StepKind {
    match part {
        Part::WarmUp => StepKind::WarmUp,
        Part::Main => StepKind::Active,
        Part::CoolDown => StepKind::CoolDown,
    }
}

fn steps(step: &Step, settings: &Settings, effort: &RaceEffort) -> Item {
    let metres = if step.sport == Sport::Swim {
        step.distance_m
            .filter(|m| *m != 0)
            .or_else(|| swim_metres(step.seconds, step.target.as_ref(), settings, effort))
    } else {
        None
    };
    let work = WatchStep {
        kind: step_kind(step.part),
        seconds: step.seconds,
        goal: goal(step.sport, step.target.as_ref(), settings, effort),
        label: step.label.clone(),
        metres,
        note: step.note.clone(),
    };
    if step.repeats == 1 {
        return Item::Step(work);
    }
    if step.rest_seconds == 0 {
        return Item::Repeat(Repeat { count: step.repeats, steps: vec![work] });
    }
    let rest_goal = match &step.rest {
        Some(t) => goal(step.sport, Some(t), settings, effort),
        None => Goal::open(""),
    };
    let label = if step.rest_label == "walk" {
        "walk"
    } else if step.rest.is_some() {
        "easy"
    } else {
        "rest"
    };
    let rest = WatchStep {
        kind: StepKind::Rest,
        seconds: step.rest_seconds,
        goal: rest_goal,
        label: label.to_owned(),
        metres: None,
        note: String::new(),
    };
    Item::Repeat(Repeat { count: step.repeats, steps: vec![work, rest] })
}

/// A watch repeats the rest after the last repeat too, so the step after a repeat starts that much later: it is
/// shortened by the rest, which keeps the workout its planned length. A step no longer than the rest goes, and the
/// rest comes off the next; a step in metres is never shortened.
fn ending_rest_folded(mut out: Vec<Item>) -> Vec<Item> {
    let mut i = 0;
    while i < out.len() {
        let mut left = match &out[i] {
            Item::Repeat(r) if r.steps.len() > 1 => r.steps.last().map_or(0, |s| s.seconds),
            _ => 0,
        };
        while left != 0 && i + 1 < out.len() {
            let Item::Step(next) = &mut out[i + 1] else { break };
            if next.metres.is_some() {
                break;
            }
            if next.seconds > left {
                next.seconds -= left;
                break;
            }
            left -= next.seconds;
            out.remove(i + 1);
        }
        i += 1;
    }
    out
}

/// One workout per sport in `w` (two for a brick), in order. The fuelling sentence goes with the first, when Session
/// details would show the Fuelling card.
pub fn from_workout(
    name: &str,
    w: &library::Workout,
    settings: &Settings,
    effort: &RaceEffort,
    fuelling: Option<&SessionFuelling>,
) -> Vec<WatchWorkout> {
    let mut sports: Vec<Sport> = Vec::new();
    for s in &w.steps {
        if !sports.contains(&s.sport) {
            sports.push(s.sport);
        }
    }
    let fuel = match fuelling {
        Some(f) if f.card() => format!("Fuelling: {}", f.detail()),
        _ => String::new(),
    };
    let mut out = Vec::new();
    for (i, &sport) in sports.iter().enumerate() {
        if !matches!(sport, Sport::Swim | Sport::Bike | Sport::Run) {
            continue;
        }
        let part = if sports.len() > 1 { sport.as_str().to_owned() } else { String::new() };
        let items = w.steps.iter().filter(|s| s.sport == sport).map(|s| steps(s, settings, effort)).collect();
        let title = if part.is_empty() {
            name.to_owned()
        } else {
            format!("{name} ({})", if sport == Sport::Bike { "ride" } else { "run" })
        };
        let notes: Vec<&str> =
            [w.note.as_str(), if i == 0 { fuel.as_str() } else { "" }].into_iter().filter(|n| !n.is_empty()).collect();
        out.push(WatchWorkout { sport, name: title, steps: ending_rest_folded(items), notes: notes.join(" "), part });
    }
    out
}

/// A planned session's watch workouts at `minutes`; none for strength.
pub fn for_session(
    session: &Session,
    minutes: i64,
    settings: &Settings,
    effort: &RaceEffort,
    fuelling: Option<&SessionFuelling>,
) -> Vec<WatchWorkout> {
    if !is_sent(session.sport) {
        return Vec::new();
    }
    let w = library::workout(
        &session.name,
        session.sport,
        session.intensity,
        minutes,
        settings.css(),
        session.variant,
        session.work,
    );
    from_workout(&session.name, &w, settings, effort, fuelling)
}

// The intervals.icu workout text (its workout builder's format)

/// 1h2m30s, 12m, 20s.
fn duration(seconds: i64) -> String {
    let (h, rest) = (seconds.div_euclid(3600), seconds.rem_euclid(3600));
    let (m, s) = (rest / 60, rest % 60);
    let out: String =
        [(h, "h"), (m, "m"), (s, "s")].iter().filter(|(v, _)| *v != 0).map(|(v, u)| format!("{v}{u}")).collect();
    if out.is_empty() { "0s".to_owned() } else { out }
}

/// The target in intervals.icu's words: "216-228w", "68-83% LTHR", "4:50/km-5:10/km Pace".
pub fn target_words(sport: Sport, g: &Goal, settings: &Settings) -> String {
    match g.kind {
        Kind::Power => format!("{}-{}w", g.easier, g.harder),
        Kind::HeartRate => {
            let thr = settings.threshold_hr().unwrap_or(1) as f64;
            format!("{}-{}% LTHR", round_even(g.easier as f64 / thr * 100.0), round_even(g.harder as f64 / thr * 100.0))
        }
        Kind::Pace if sport == Sport::Swim => {
            format!("{}/100m-{}/100m Pace", format_pace(g.harder as f64), format_pace(g.easier as f64))
        }
        Kind::Pace => {
            let (unit, scale) =
                if settings.distance_unit == DistanceUnit::Miles { ("/mi", KM_PER_MILE) } else { ("/km", 1.0) };
            format!(
                "{}{unit}-{}{unit} Pace",
                format_pace(g.harder as f64 * scale),
                format_pace(g.easier as f64 * scale)
            )
        }
        Kind::Open => String::new(),
    }
}

fn line(sport: Sport, s: &WatchStep, settings: &Settings) -> String {
    let amount = match s.metres {
        Some(m) if m != 0 => format!("{m}mtr"),
        _ => duration(s.seconds),
    };
    let target = target_words(sport, &s.goal, settings);
    let mut cue = if !target.is_empty() || s.goal.rpe.is_empty() {
        s.label.clone()
    } else {
        format!("{}, {}", s.label, s.goal.rpe)
    };
    if !s.note.is_empty() {
        cue = format!("{cue}. {}", s.note);
    }
    ["-", amount.as_str(), target.as_str(), cue.as_str()]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn heading(kind: StepKind) -> &'static str {
    match kind {
        StepKind::WarmUp => "Warmup",
        StepKind::Active => "Main set",
        StepKind::CoolDown => "Cooldown",
        StepKind::Rest => "",
    }
}

/// The workout as intervals.icu's workout builder writes it: notes first, then a block per part, repeats as "3x" over
/// their steps. intervals.icu turns this into the structured workout it sends to Garmin.
pub fn intervals_text(w: &WatchWorkout, settings: &Settings) -> String {
    let mut lines: Vec<String> = Vec::new();
    if !w.notes.is_empty() {
        lines.push(w.notes.clone());
        lines.push(String::new());
    }
    let ends_open = |lines: &Vec<String>| lines.last().is_some_and(|l| !l.is_empty());
    let mut current: Option<StepKind> = None;
    for s in &w.steps {
        match s {
            Item::Repeat(r) => {
                if ends_open(&lines) {
                    lines.push(String::new());
                }
                lines.push(format!("{}x", r.count));
                lines.extend(r.steps.iter().map(|x| line(w.sport, x, settings)));
                lines.push(String::new());
                current = None;
            }
            Item::Step(x) => {
                if current != Some(x.kind) {
                    if ends_open(&lines) {
                        lines.push(String::new());
                    }
                    lines.push(heading(x.kind).to_owned());
                    current = Some(x.kind);
                }
                lines.push(line(w.sport, x, settings));
            }
        }
    }
    format!("{}\n", lines.join("\n").trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_as_intervals_icu_writes_them() {
        assert_eq!(duration(3750), "1h2m30s");
        assert_eq!(duration(720), "12m");
        assert_eq!(duration(20), "20s");
        assert_eq!(duration(0), "0s");
    }
}
