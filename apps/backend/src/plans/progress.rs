//! What the plan screens show of a plan's built weeks (`docs/pulse/plans.md`, "The plan model"): its phases in order,
//! each week's targets as past, this week or ahead, and how far the plan has come on the user's date. Pure functions
//! over the weeks `/build-plan` answered (`PlanWeek` in `contracts/planner.yaml`), as they are stored with the plan.

use chrono::{NaiveDate, TimeDelta};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::load::{Intensity, placement_tss};

/// A built week, as much of it as the screens read.
#[derive(Debug, Clone, Deserialize)]
struct Stored {
    start: NaiveDate,
    phase: String,
    hours: f64,
    #[serde(default)]
    recovery: bool,
    #[serde(default)]
    race_week: bool,
    #[serde(default)]
    test: bool,
    #[serde(default = "seven")]
    days: u32,
    #[serde(default)]
    sessions: Vec<StoredSession>,
}

fn seven() -> u32 {
    7
}

#[derive(Debug, Clone, Deserialize)]
struct StoredSession {
    minutes: u32,
    #[serde(default)]
    intensity: Option<Intensity>,
}

/// Where a week stands against the user's date.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    Past,
    Current,
    Ahead,
}

/// One week's targets (`PlanWeekTarget`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WeekTarget {
    /// 1 for the plan's first week.
    pub number: u32,
    pub start_date: NaiveDate,
    pub phase: String,
    pub hours: f64,
    pub recovery: bool,
    pub race_week: bool,
    pub test: bool,
    /// The week's days in the plan: fewer than 7 in a first week that starts after its Monday.
    pub days: u32,
    /// The week's sessions before any edit or solve.
    pub sessions: u32,
    /// The longest of them, in minutes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub longest_minutes: Option<u32>,
    /// Their projected training stress, rounded (`load::placement_tss`).
    pub tss: u32,
    pub when: When,
}

/// A run of weeks in one phase (`PlanPhase`), named in lower case (`base`). A phase can come back after a change of
/// race (build, base, build).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PhaseSpan {
    pub phase: String,
    pub first_week: u32,
    pub last_week: u32,
    pub start_date: NaiveDate,
    /// The Sunday of its last week.
    pub end_date: NaiveDate,
}

/// Where the plan stands as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    NotStarted,
    InProgress,
    Finished,
}

/// How far the plan has come (`PlanProgress`): "Week 4 of 17", the phase, the weeks to go.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Progress {
    pub stage: Stage,
    /// This week's number, while in progress.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub week: Option<u32>,
    pub weeks: u32,
    /// This week's phase, while in progress.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    /// The weeks after this one (to race day for an event plan).
    pub weeks_left: u32,
}

/// A plan's weeks read for the screens on `today`.
#[derive(Debug, Clone, PartialEq)]
pub struct Overview {
    pub progress: Progress,
    pub phases: Vec<PhaseSpan>,
    pub weeks: Vec<WeekTarget>,
}

fn when(start: NaiveDate, today: NaiveDate) -> When {
    if today < start {
        When::Ahead
    } else if today < start + TimeDelta::days(7) {
        When::Current
    } else {
        When::Past
    }
}

/// The weeks' targets, phases and progress on `today`; `None` when there are no weeks or one can't be read.
pub fn overview(weeks: &[Value], today: NaiveDate) -> Option<Overview> {
    let mut stored: Vec<Stored> =
        weeks.iter().map(|w| serde_json::from_value(w.clone()).ok()).collect::<Option<_>>()?;
    if stored.is_empty() {
        return None;
    }
    stored.sort_by_key(|w| w.start);
    let targets: Vec<WeekTarget> = stored
        .iter()
        .zip(1u32..)
        .map(|(w, number)| WeekTarget {
            number,
            start_date: w.start,
            phase: w.phase.to_lowercase(),
            hours: w.hours,
            recovery: w.recovery,
            race_week: w.race_week,
            test: w.test,
            days: w.days,
            sessions: u32::try_from(w.sessions.len()).unwrap_or(u32::MAX),
            longest_minutes: w.sessions.iter().map(|s| s.minutes).max(),
            tss: w
                .sessions
                .iter()
                .map(|s| placement_tss(f64::from(s.minutes), s.intensity.unwrap_or_default()))
                .sum::<f64>()
                .round() as u32,
            when: when(w.start, today),
        })
        .collect();

    let mut phases: Vec<PhaseSpan> = Vec::new();
    for t in &targets {
        match phases.last_mut() {
            Some(last) if last.phase == t.phase => {
                last.last_week = t.number;
                last.end_date = t.start_date + TimeDelta::days(6);
            }
            _ => phases.push(PhaseSpan {
                phase: t.phase.clone(),
                first_week: t.number,
                last_week: t.number,
                start_date: t.start_date,
                end_date: t.start_date + TimeDelta::days(6),
            }),
        }
    }

    let total = u32::try_from(targets.len()).unwrap_or(u32::MAX);
    let current = targets.iter().find(|t| t.when == When::Current);
    let progress = match current {
        Some(t) => Progress {
            stage: Stage::InProgress,
            week: Some(t.number),
            weeks: total,
            phase: Some(t.phase.clone()),
            weeks_left: total - t.number,
        },
        None if targets.iter().all(|t| t.when == When::Ahead) => {
            Progress { stage: Stage::NotStarted, week: None, weeks: total, phase: None, weeks_left: total }
        }
        // Past the last week, or (never from the planner) between two weeks: what is left is what is ahead.
        None => {
            let left = u32::try_from(targets.iter().filter(|t| t.when == When::Ahead).count()).unwrap_or(0);
            let stage = if left == 0 { Stage::Finished } else { Stage::InProgress };
            Progress { stage, week: None, weeks: total, phase: None, weeks_left: left }
        }
    };
    Some(Overview { progress, phases, weeks: targets })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn week(start: &str, phase: &str, sessions: Value) -> Value {
        json!({"index": 0, "start": start, "phase": phase, "hours": 6.5, "recovery": false, "race_week": false,
               "past": false, "sessions": sessions})
    }

    fn plan() -> Vec<Value> {
        let s = json!([{"id": "a", "sport": "run", "name": "Easy", "minutes": 40, "intensity": "easy"},
                       {"id": "b", "sport": "bike", "name": "Long", "minutes": 120, "intensity": "moderate"}]);
        vec![
            week("2027-01-04", "Base", s.clone()),
            week("2027-01-11", "Base", s.clone()),
            week("2027-01-18", "Build", s.clone()),
            week("2027-01-25", "Base", s.clone()),
            week("2027-02-01", "Taper", json!([])),
        ]
    }

    #[test]
    fn phases_are_runs_of_weeks_in_order() {
        let o = overview(&plan(), d("2027-01-12")).unwrap();
        let runs: Vec<_> = o.phases.iter().map(|p| (p.phase.as_str(), p.first_week, p.last_week)).collect();
        assert_eq!(runs, [("base", 1, 2), ("build", 3, 3), ("base", 4, 4), ("taper", 5, 5)]);
        assert_eq!(o.phases[0].start_date, d("2027-01-04"));
        assert_eq!(o.phases[0].end_date, d("2027-01-17"));
    }

    #[test]
    fn weeks_are_past_current_or_ahead_with_their_sessions() {
        let o = overview(&plan(), d("2027-01-17")).unwrap();
        let when: Vec<_> = o.weeks.iter().map(|w| w.when).collect();
        assert_eq!(when, [When::Past, When::Current, When::Ahead, When::Ahead, When::Ahead]);
        let w = &o.weeks[1];
        assert_eq!((w.number, w.sessions, w.longest_minutes), (2, 2, Some(120)));
        // 40 min easy (IF 0.65) and 2 h moderate (IF 0.8): 28.2 + 128.
        assert_eq!(w.tss, 156);
        assert_eq!((o.weeks[4].sessions, o.weeks[4].longest_minutes, o.weeks[4].tss), (0, None, 0));
        assert_eq!(
            o.progress,
            Progress { stage: Stage::InProgress, week: Some(2), weeks: 5, phase: Some("base".into()), weeks_left: 3 }
        );
    }

    #[test]
    fn before_and_after_the_plan() {
        let before = overview(&plan(), d("2027-01-03")).unwrap().progress;
        assert_eq!(before, Progress { stage: Stage::NotStarted, week: None, weeks: 5, phase: None, weeks_left: 5 });
        let after = overview(&plan(), d("2027-02-08")).unwrap().progress;
        assert_eq!(after, Progress { stage: Stage::Finished, week: None, weeks: 5, phase: None, weeks_left: 0 });
    }

    #[test]
    fn no_weeks_or_unreadable_weeks_give_nothing() {
        assert_eq!(overview(&[], d("2027-01-04")), None);
        assert_eq!(overview(&[json!({"start": "soon"})], d("2027-01-04")), None);
    }
}
