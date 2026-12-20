//! The v1 insight rules ([scoring.md, Insights](../../docs/pulse/scoring.md#insights)): the sentences the day screens
//! show, worded on the server from scores and inputs it already has. Each rule is deterministic, names what it is based
//! on, and gives nothing when an input it needs is missing. No rule learns from history (that is v3's insights).
//!
//! Pure functions: the day handlers gather the inputs from the day's model. The sentences carry the user's values, so
//! they go in responses only, never in a log line.

use chrono::{Datelike, NaiveDate, Weekday};
use serde::Serialize;

use crate::exercises::Muscle;
use crate::readiness::Level;
use crate::strain::Target;

/// A day's strain from this is a hard day.
pub const HARD_STRAIN: f64 = 14.0;
/// The days before a morning a hard day is still named in "Things that moved it".
pub const HARD_DAYS_BACK: i64 = 3;
/// The drinking mornings (the latest) and dry mornings an alcohol comparison needs at least.
pub const ALCOHOL_MIN_MORNINGS: usize = 2;
/// The drinking mornings compared, the latest.
pub const ALCOHOL_MORNINGS: usize = 4;
/// A bedtime this many minutes later than the week's usual is named.
pub const LATE_BEDTIME_MINUTES: f64 = 45.0;
/// The minimum nights with a bedtime for the week's usual bedtime.
pub const CONSISTENCY_MIN_NIGHTS: usize = 3;
/// A readiness from which a muscle is ready.
pub const READY: f64 = crate::days::READY;
/// A readiness under which a muscle needs rest.
pub const REST: f64 = crate::days::REST;

/// What a sentence is based on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    Recovery,
    TrainingLoad,
    Strain,
    Sleep,
    Hrv,
    RestingHr,
    CheckIn,
    Food,
    MuscleReadiness,
    Routine,
    WeeklySets,
}

/// One generated sentence and what it is based on.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Note {
    pub text: String,
    pub based_on: Vec<Basis>,
}

impl Note {
    fn new(text: String, mut based_on: Vec<Basis>) -> Note {
        based_on.sort_unstable();
        based_on.dedup();
        Note { text, based_on }
    }
}

/// Which Today card an insight is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InsightId {
    RecoveryTarget,
    MuscleRest,
    FuelToGo,
}

/// The score an insight is about, for its icon and colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Domain {
    Recovery,
    Strain,
    Sleep,
    Fuel,
    Muscle,
}

/// The screen an insight's link opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    Recovery,
    Strain,
    Sleep,
    Fuel,
    Train,
}

/// A card under Today's "For you".
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Insight {
    pub id: InsightId,
    pub domain: Domain,
    pub title: String,
    pub text: String,
    pub based_on: Vec<Basis>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<Link>,
}

/// What a row of "Things that moved it" is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FactorKind {
    Alcohol,
    Meal,
    Training,
}

/// How a factor moved the morning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Helped,
    Hurt,
    Neutral,
}

/// A row of Recovery's "Things that moved it".
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Factor {
    pub kind: FactorKind,
    pub title: String,
    pub text: String,
    pub effect: Effect,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drinks: Option<i64>,
    pub based_on: Vec<Basis>,
}

// Words

/// A number as the sentences show it: whole numbers bare, others to one decimal ("14", "7.2").
pub fn number(x: f64) -> String {
    let r = (x * 10.0).round() / 10.0;
    if (r - r.round()).abs() < 1e-9 { format!("{}", r.round() as i64) } else { format!("{r:.1}") }
}

/// A signed whole number: "+4", "−3", "0".
pub fn signed(x: f64) -> String {
    let r = x.round() as i64;
    match r {
        0 => "0".to_owned(),
        r if r > 0 => format!("+{r}"),
        r => format!("\u{2212}{}", -r),
    }
}

/// A duration as "5 h 50 m", "7 h" or "45 m".
pub fn hours_minutes(seconds: f64) -> String {
    let total = (seconds / 60.0).round().max(0.0) as i64;
    match (total / 60, total % 60) {
        (0, m) => format!("{m} m"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} m"),
    }
}

fn weekday_name(d: NaiveDate) -> &'static str {
    match d.weekday() {
        Weekday::Mon => "Monday",
        Weekday::Tue => "Tuesday",
        Weekday::Wed => "Wednesday",
        Weekday::Thu => "Thursday",
        Weekday::Fri => "Friday",
        Weekday::Sat => "Saturday",
        Weekday::Sun => "Sunday",
    }
}

/// A day of the week before `date` as a sentence names it: "today", "yesterday", or its weekday.
pub fn day_before(d: NaiveDate, date: NaiveDate) -> String {
    match (date - d).num_days() {
        0 => "today".to_owned(),
        1 => "yesterday".to_owned(),
        _ => weekday_name(d).to_owned(),
    }
}

/// A day after `date` as a sentence names it: "later today", "tomorrow", its weekday within the week, else "in N
/// days".
pub fn day_after(d: NaiveDate, date: NaiveDate) -> String {
    match (d - date).num_days() {
        n if n <= 0 => "later today".to_owned(),
        1 => "tomorrow".to_owned(),
        n if n < 7 => weekday_name(d).to_owned(),
        n => format!("in {n} days"),
    }
}

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// "a", "a and b", "a, b and c".
pub fn join_and(words: &[String]) -> String {
    match words {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// A muscle's name in a sentence: "quads", "upper back".
pub fn muscle_name(m: Muscle) -> String {
    m.as_str().replace('_', " ")
}

/// Whether a muscle's or group's name takes a singular verb.
fn singular(name: &str) -> bool {
    matches!(name, "chest" | "back" | "upper back" | "lower back")
}

fn verb(names: &[String], one: &'static str, many: &'static str) -> &'static str {
    match names {
        [only] if singular(only) => one,
        _ => many,
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 { one.to_owned() } else { many.to_owned() }
}

fn count_word(n: usize) -> String {
    match n {
        1 => "a".to_owned(),
        2 => "two".to_owned(),
        3 => "three".to_owned(),
        n => n.to_string(),
    }
}

// Today

/// Today's recovery card: the score, form and the strain target. Needs a scored recovery with its target.
pub fn recovery_target(
    score: Option<u8>,
    level: Option<Level>,
    target: Option<Target>,
    form: Option<f64>,
) -> Option<Insight> {
    let (score, level, target) = (score?, level?, target?);
    let title = match level {
        Level::Green => "Good day to push",
        Level::Yellow => "Keep it moderate",
        Level::Red => "Take it easy today",
    };
    let mut based_on = vec![Basis::Recovery];
    let form_part = match form {
        Some(f) => {
            based_on.push(Basis::TrainingLoad);
            format!(" and form is {}", signed(f))
        }
        None => String::new(),
    };
    Some(Insight {
        id: InsightId::RecoveryTarget,
        domain: Domain::Recovery,
        title: title.to_owned(),
        text: format!("Recovery is {score}{form_part}. Aim for strain {}–{}.", number(target.low), number(target.high)),
        based_on,
        link: Some(Link::Recovery),
    })
}

/// A muscle as the muscle card reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct MuscleNow {
    pub muscle: Muscle,
    pub readiness: f64,
    /// The local date it was last trained.
    pub last_trained: Option<NaiveDate>,
    /// The local date it reaches [`READY`]; `None` when it already has.
    pub ready_on: Option<NaiveDate>,
}

/// Today's muscle card: the muscles under [`REST`], lowest first (at most two named). Needs one.
pub fn muscle_rest(muscles: &[MuscleNow], date: NaiveDate) -> Option<Insight> {
    let mut resting: Vec<&MuscleNow> = muscles.iter().filter(|m| m.readiness < REST).collect();
    resting.sort_by(|a, b| a.readiness.total_cmp(&b.readiness));
    let lowest = *resting.first()?;
    let names: Vec<String> = resting.iter().take(2).map(|m| muscle_name(m.muscle)).collect();
    let after = lowest.last_trained.map(|d| format!(" after {}’s session", day_before(d, date))).unwrap_or_default();
    let ready = match lowest.ready_on {
        Some(d) => format!("; ready {}", day_after(d, date)),
        None => String::new(),
    };
    Some(Insight {
        id: InsightId::MuscleRest,
        domain: Domain::Muscle,
        title: format!("Rest your {}", join_and(&names)),
        text: format!(
            "{} at {}%{after}{ready}.",
            capitalised(&muscle_name(lowest.muscle)),
            lowest.readiness.round() as i64
        ),
        based_on: vec![Basis::MuscleReadiness],
        link: Some(Link::Train),
    })
}

/// Today's fuel card, while the day is under way: the nutrient furthest under the bottom of its target, with what is
/// left. Needs the intake and the targets (a weight).
pub fn fuel_to_go(
    today: bool,
    carbohydrate_g: Option<f64>,
    carbs_target_g: Option<(i64, i64)>,
    protein_g: Option<f64>,
    protein_target_g: Option<(i64, i64)>,
) -> Option<Insight> {
    if !today {
        return None;
    }
    let share = |intake: Option<f64>, target: Option<(i64, i64)>| match (intake, target) {
        (Some(i), Some((low, high))) if low > 0 && i < low as f64 => Some((i / low as f64, i, low, high)),
        _ => None,
    };
    let carbs = share(carbohydrate_g, carbs_target_g).map(|s| ("Carbs", "carbohydrate", s));
    let protein = share(protein_g, protein_target_g).map(|s| ("Protein", "protein", s));
    let (title, word, (_, intake, low, high)) = match (carbs, protein) {
        (Some(c), Some(p)) => {
            if p.2.0 < c.2.0 {
                p
            } else {
                c
            }
        }
        (Some(c), None) => c,
        (None, Some(p)) => p,
        (None, None) => return None,
    };
    let left = low as f64 - intake;
    Some(Insight {
        id: InsightId::FuelToGo,
        domain: Domain::Fuel,
        title: format!("{title} to go"),
        text: format!(
            "{} g of today’s {low}–{high} g {word} so far; about {} g more reaches the target.",
            intake.round() as i64,
            left.round() as i64
        ),
        based_on: vec![Basis::Food],
        link: Some(Link::Fuel),
    })
}

// Recovery

/// One morning's check-in and HRV, for the alcohol comparison.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Morning {
    pub date: NaiveDate,
    /// Drinks the night before, as checked in.
    pub drinks: Option<i64>,
    pub hrv: Option<f64>,
}

/// The alcohol row: last night's drinks from the morning's check-in, and how HRV fared after the latest drinking
/// nights against the dry ones, once there are [`ALCOHOL_MIN_MORNINGS`] of each. Needs the check-in's answer.
pub fn alcohol(drinks: Option<i64>, earlier: &[Morning]) -> Option<Factor> {
    let drinks = drinks?;
    let mut wet: Vec<&Morning> =
        earlier.iter().filter(|m| m.drinks.is_some_and(|d| d > 0) && m.hrv.is_some()).collect();
    wet.sort_by_key(|m| std::cmp::Reverse(m.date));
    wet.truncate(ALCOHOL_MORNINGS);
    let dry: Vec<f64> = earlier.iter().filter(|m| m.drinks == Some(0)).filter_map(|m| m.hrv).collect();
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let change = (wet.len() >= ALCOHOL_MIN_MORNINGS && dry.len() >= ALCOHOL_MIN_MORNINGS).then(|| {
        let w: Vec<f64> = wet.iter().filter_map(|m| m.hrv).collect();
        let d = mean(&dry);
        if d > 0.0 { (mean(&w) / d - 1.0) * 100.0 } else { 0.0 }
    });
    let mut based_on = vec![Basis::CheckIn];
    let (text, cut) = match change {
        Some(pct) => {
            based_on.push(Basis::Hrv);
            let n = wet.len();
            let lead = format!("Your last {}", plural(n, "drinking night", &format!("{n} drinking nights")));
            if pct.round() <= -1.0 {
                (format!("{lead} cut HRV {}%", (-pct).round() as i64), true)
            } else {
                (format!("{lead} didn’t lower HRV"), false)
            }
        }
        None => ("From this morning’s check-in".to_owned(), false),
    };
    based_on.sort_unstable();
    Some(Factor {
        kind: FactorKind::Alcohol,
        title: if drinks == 0 {
            "No alcohol".to_owned()
        } else {
            format!("{drinks} {}", plural(drinks as usize, "drink", "drinks"))
        },
        text,
        effect: if drinks > 0 && cut { Effect::Hurt } else { Effect::Neutral },
        drinks: Some(drinks),
        based_on,
    })
}

/// The meal row: the last meal with a known time before the night's bedtime, against the Fuel score's
/// [`crate::fuel::BEFORE_BED_MINUTES`]. Needs both times.
pub fn last_meal(last_meal_at: Option<i64>, bed_at: Option<i64>) -> Option<Factor> {
    let (meal, bed) = (last_meal_at?, bed_at?);
    if meal >= bed {
        return None;
    }
    let gap_s = (bed - meal) as f64 / 1000.0;
    let limit = crate::fuel::BEFORE_BED_MINUTES as f64 * 60.0;
    let early = gap_s >= limit;
    Some(Factor {
        kind: FactorKind::Meal,
        title: format!("Last meal {} before bed", hours_minutes(gap_s)),
        text: if early {
            format!("More than {} before bed", hours_minutes(limit))
        } else {
            format!("Within {} of bed", hours_minutes(limit))
        },
        effect: if early { Effect::Helped } else { Effect::Hurt },
        drinks: None,
        based_on: vec![Basis::Food, Basis::Sleep],
    })
}

/// The training row: the hardest day of the [`HARD_DAYS_BACK`] before the morning, from [`HARD_STRAIN`]. Felt when
/// the morning isn't green.
pub fn hard_day(date: NaiveDate, strain_by_day: &[(NaiveDate, f64)], level: Option<Level>) -> Option<Factor> {
    let (d, strain) = strain_by_day
        .iter()
        .filter(|(d, s)| *d < date && (date - *d).num_days() <= HARD_DAYS_BACK && *s >= HARD_STRAIN)
        .max_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
        .copied()?;
    let ago = match (date - d).num_days() {
        1 => "yesterday".to_owned(),
        n => format!("{} days ago", count_word(n as usize)),
    };
    let when = match (date - d).num_days() {
        1 => "yesterday".to_owned(),
        _ => weekday_name(d).to_owned(),
    };
    Some(Factor {
        kind: FactorKind::Training,
        title: format!("Hard session {when}"),
        text: format!("Strain {}, {ago}", number(strain)),
        effect: if matches!(level, Some(Level::Yellow | Level::Red)) { Effect::Hurt } else { Effect::Neutral },
        drinks: None,
        based_on: vec![Basis::Strain],
    })
}

/// One morning of the last 7, for the note under the history chart.
#[derive(Debug, Clone, PartialEq)]
pub struct RecoveryMorning {
    pub date: NaiveDate,
    pub score: Option<u8>,
    pub level: Option<Level>,
    /// The night's sleep, and its need, in seconds.
    pub asleep_s: Option<f64>,
    pub need_s: Option<f64>,
    /// The strain of the two days before.
    pub strain_before: Vec<f64>,
    pub drinks: Option<i64>,
    pub ill: bool,
}

/// The note under the last 7 days: the lowest yellow or red morning and what came before it (hard days, a short
/// night, drinks, illness), or that every scored morning was green. Needs 3 scored mornings.
pub fn recovery_week(date: NaiveDate, week: &[RecoveryMorning]) -> Option<Note> {
    let scored: Vec<&RecoveryMorning> = week.iter().filter(|m| m.score.is_some()).collect();
    if scored.len() < 3 {
        return None;
    }
    let low = scored
        .iter()
        .filter(|m| matches!(m.level, Some(Level::Yellow | Level::Red)))
        .min_by(|a, b| a.score.cmp(&b.score).then(b.date.cmp(&a.date)));
    let Some(low) = low else {
        if scored.iter().all(|m| m.level == Some(Level::Green)) {
            return Some(Note::new("Every scored morning this week was green.".to_owned(), vec![Basis::Recovery]));
        }
        return None;
    };
    let mut based_on = vec![Basis::Recovery];
    let mut causes = Vec::new();
    let hard = low.strain_before.iter().filter(|s| **s >= HARD_STRAIN).count();
    if hard > 0 {
        causes.push(format!("{} hard {}", count_word(hard), plural(hard, "day", "days")));
        based_on.push(Basis::Strain);
    }
    if let (Some(asleep), Some(need)) = (low.asleep_s, low.need_s)
        && asleep < need
    {
        causes.push(format!("{} of sleep", hours_minutes(asleep)));
        based_on.push(Basis::Sleep);
    }
    if let Some(n) = low.drinks.filter(|n| *n > 0) {
        causes.push(format!("{n} {}", plural(n as usize, "drink", "drinks")));
        based_on.push(Basis::CheckIn);
    }
    if low.ill {
        causes.push("feeling ill".to_owned());
        based_on.push(Basis::CheckIn);
    }
    let score = low.score.unwrap_or_default();
    let day = capitalised(&day_before(low.date, date));
    let text = if causes.is_empty() {
        format!("{day}’s {score} was the week’s lowest.")
    } else {
        format!("{day}’s {score} followed {}.", join_and(&causes))
    };
    Some(Note::new(text, based_on))
}

// Strain

/// The sentence under the strain gauge: how far the strain is from the target. Needs the target.
pub fn strain_target(strain: f64, target: Option<Target>, today: bool) -> Option<Note> {
    let target = target?;
    let value = (strain * 10.0).round() / 10.0;
    let range = format!("{}–{}", number(target.low), number(target.high));
    let text = if value < target.low {
        let left = number(target.low - value);
        if today {
            format!("{left} more to reach your target of {range}.")
        } else {
            format!("{left} short of the target of {range}.")
        }
    } else if value <= target.high {
        if today {
            format!("You’re in your target range of {range}.")
        } else {
            format!("In the target range of {range}.")
        }
    } else {
        format!(
            "{} past the top of {} target of {range}.",
            number(value - target.high),
            if today { "your" } else { "the" }
        )
    };
    Some(Note::new(text, vec![Basis::Strain, Basis::Recovery]))
}

// Sleep

/// One night of the week, for the consistency note.
#[derive(Debug, Clone, PartialEq)]
pub struct NightTimes {
    pub date: NaiveDate,
    /// The bedtime on the clock, minutes past midnight.
    pub bed_min: Option<f64>,
    pub asleep_s: Option<f64>,
    pub need_s: Option<f64>,
    /// The next morning's recovery.
    pub recovery: Option<u8>,
}

/// Minutes `a` is after `b` on the clock, within ±12 hours.
fn clock_after(a: f64, b: f64) -> f64 {
    (a - b + 720.0).rem_euclid(1440.0) - 720.0
}

/// The consistency note: the latest bedtime against the week's usual (from [`LATE_BEDTIME_MINUTES`] later) with what
/// followed it, or how close the bedtimes stayed. Needs [`CONSISTENCY_MIN_NIGHTS`] bedtimes.
pub fn sleep_consistency(date: NaiveDate, week: &[NightTimes]) -> Option<Note> {
    let beds: Vec<f64> = week.iter().filter_map(|n| n.bed_min).collect();
    if beds.len() < CONSISTENCY_MIN_NIGHTS {
        return None;
    }
    let usual = crate::sleep::clock_mean(&beds);
    let latest = week
        .iter()
        .filter_map(|n| n.bed_min.map(|b| (n, clock_after(b, usual))))
        .max_by(|a, b| a.1.total_cmp(&b.1).then(a.0.date.cmp(&b.0.date)));
    let Some((night, late)) = latest.filter(|(_, late)| *late >= LATE_BEDTIME_MINUTES) else {
        let spread = week.iter().filter_map(|n| n.bed_min).map(|b| clock_after(b, usual).abs()).fold(0.0, f64::max);
        return Some(Note::new(
            format!("Your bedtimes stayed within {} min of your usual this week.", spread.round() as i64),
            vec![Basis::Sleep],
        ));
    };
    let mut based_on = vec![Basis::Sleep];
    let mut after = Vec::new();
    if let (Some(asleep), Some(need)) = (night.asleep_s, night.need_s)
        && asleep < need
    {
        after.push(format!("the night came up {} short of your need", hours_minutes(need - asleep)));
    }
    if let Some(r) = night.recovery {
        after.push(format!("that morning’s Recovery was {r}"));
        based_on.push(Basis::Recovery);
    }
    // A night is dated by the morning it ends on.
    let which = if night.date == date {
        "Last night’s bedtime".to_owned()
    } else {
        format!("The bedtime before {}", day_before(night.date, date))
    };
    let lead = format!("{which} was {} min later than your usual", late.round() as i64);
    let text =
        if after.is_empty() { format!("{lead}.") } else { format!("{lead}. {}.", capitalised(&join_and(&after))) };
    Some(Note::new(text, based_on))
}

/// The overnight note: resting heart rate and HRV against their baselines. Needs one of them with its baseline.
pub fn overnight(resting_hr: Option<(f64, f64)>, hrv: Option<(f64, f64)>) -> Option<Note> {
    let mut parts = Vec::new();
    let mut based_on = Vec::new();
    if let Some((value, baseline)) = resting_hr {
        let diff = (value - baseline).round() as i64;
        parts.push(match diff {
            0 => "resting heart rate was at your usual".to_owned(),
            d if d < 0 => format!("resting heart rate was {} bpm under your usual", -d),
            d => format!("resting heart rate was {d} bpm over your usual"),
        });
        based_on.push(Basis::RestingHr);
    }
    if let Some((value, baseline)) = hrv.filter(|(_, b)| *b > 0.0) {
        let pct = ((value / baseline - 1.0) * 100.0).round() as i64;
        parts.push(match pct {
            0 => "HRV was at your usual".to_owned(),
            p if p > 0 => format!("HRV was {p}% above your usual"),
            p => format!("HRV was {}% below your usual", -p),
        });
        based_on.push(Basis::Hrv);
    }
    if parts.is_empty() {
        return None;
    }
    Some(Note::new(format!("{}.", capitalised(&join_and(&parts))), based_on))
}

// Train

/// The next routine's advice: which of its primary muscles are ready, which need until when, and a lighter session
/// when one is under [`REST`]. Needs a primary muscle with a readiness.
pub fn routine_advice(primary: &[MuscleNow], date: NaiveDate) -> Option<Note> {
    if primary.is_empty() {
        return None;
    }
    let ready: Vec<String> = primary.iter().filter(|m| m.readiness >= READY).map(|m| muscle_name(m.muscle)).collect();
    if ready.len() == primary.len() {
        return Some(Note::new(
            "Every muscle it trains is ready.".to_owned(),
            vec![Basis::MuscleReadiness, Basis::Routine],
        ));
    }
    // The muscles not ready, by the day they will be.
    let mut waiting: Vec<(Option<NaiveDate>, String)> =
        primary.iter().filter(|m| m.readiness < READY).map(|m| (m.ready_on, muscle_name(m.muscle))).collect();
    waiting.sort_by_key(|(d, _)| *d);
    let mut groups: Vec<(Option<NaiveDate>, Vec<String>)> = Vec::new();
    for (d, name) in waiting {
        match groups.last_mut() {
            Some((last, names)) if *last == d => names.push(name),
            _ => groups.push((d, vec![name])),
        }
    }
    let mut clauses = Vec::new();
    if !ready.is_empty() {
        clauses.push(format!("{} {} ready", join_and(&ready), verb(&ready, "is", "are")));
    }
    for (d, names) in &groups {
        let until = d.map_or_else(|| "more time".to_owned(), |d| format!("until {}", day_after(d, date)));
        clauses.push(format!("{} {} {until}", join_and(names), verb(names, "needs", "need")));
    }
    let mut text = format!("{}.", capitalised(&clauses.join("; ")));
    let resting: Vec<String> = primary.iter().filter(|m| m.readiness < REST).map(|m| muscle_name(m.muscle)).collect();
    if !resting.is_empty() {
        text.push_str(&format!(" Go light on {} today, or pick another routine.", join_and(&resting)));
    }
    Some(Note::new(text, vec![Basis::MuscleReadiness, Basis::Routine]))
}

/// The weekly hard sets note: the groups under the growth range with the sets that reach it by Sunday, and those past
/// its top. Needs a set this week.
pub fn weekly_sets(groups: &[(&str, f64)], low: f64, high: f64, date: NaiveDate) -> Option<Note> {
    if groups.iter().all(|(_, s)| *s <= 0.0) {
        return None;
    }
    let range = format!("{}–{}", number(low), number(high));
    let under: Vec<(&str, f64)> = groups.iter().filter(|(_, s)| *s < low).map(|(g, s)| (*g, low - s)).collect();
    let over: Vec<String> = groups.iter().filter(|(_, s)| *s > high).map(|(g, _)| (*g).to_owned()).collect();
    let by = if date.weekday() == Weekday::Sun { "today".to_owned() } else { "by Sunday".to_owned() };
    let mut sentences = Vec::new();
    if !under.is_empty() {
        let names: Vec<String> = under.iter().map(|(g, _)| (*g).to_owned()).collect();
        let lead = format!(
            "{} {} under the growth range of {range} hard sets this week",
            capitalised(&join_and(&names)),
            verb(&names, "is", "are")
        );
        let more = match under.as_slice() {
            [(_, n)] => format!("{} more {} {} it {by}", number(*n), plural_sets(*n), reach(*n)),
            many if many.iter().all(|(_, n)| (n - many[0].1).abs() < 1e-9) => {
                format!("{} more {} of each reach it {by}", number(many[0].1), plural_sets(many[0].1))
            }
            many => {
                let parts: Vec<String> = many
                    .iter()
                    .enumerate()
                    .map(|(i, (g, n))| {
                        if i == 0 {
                            format!("{} more {} of {g}", number(*n), plural_sets(*n))
                        } else {
                            format!("{} of {g}", number(*n))
                        }
                    })
                    .collect();
                format!("{} reach it {by}", join_and(&parts))
            }
        };
        sentences.push(format!("{lead}; {more}."));
    }
    if !over.is_empty() {
        sentences.push(format!("{} {} past the top of it.", capitalised(&join_and(&over)), verb(&over, "is", "are")));
    }
    if sentences.is_empty() {
        sentences.push(format!("Every group is in the growth range of {range} hard sets this week."));
    } else if under.is_empty() {
        sentences.insert(0, format!("The growth range is {range} hard sets a week."));
    }
    Some(Note::new(sentences.join(" "), vec![Basis::WeeklySets]))
}

fn plural_sets(n: f64) -> &'static str {
    if (n - 1.0).abs() < 1e-9 { "set" } else { "sets" }
}

fn reach(n: f64) -> &'static str {
    if (n - 1.0).abs() < 1e-9 { "reaches" } else { "reach" }
}
