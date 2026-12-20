//! A week's solve: the `/solve-week` request built from the user's data, the planner called, and its answer stored
//! per user ([`crate::solved_weeks`]). The planner only computes; everything it reads comes from here:
//!
//! - **settings**: the user's planning settings as tri-planner's `Settings` (windows, facilities, other activities…),
//!   with what Pulse already knows written over them: the time zone, the units ([`crate::user_settings`]) and the
//!   thresholds in force today ([`crate::zones`]: FTP, the running LTHR, threshold pace and CSS, each only within the
//!   range the planner accepts). The caller passes the stored planning settings ([`crate::plans`]); the planner's
//!   default other activities are never used, as they are someone else's.
//! - **readiness**: each day's verdict from the Sunday before through today ([`crate::days::Model::recovery`]);
//! - **done**: the week's activities so far, merged from every source ([`crate::activities`]), on their own clock;
//! - **recent_load**: each day's training stress, from what has started, over the [`RECENT_LOAD_DAYS`] days to today
//!   (or to the week's Sunday for a week that is over);
//! - **previous**: the week's last solve's placements, so what is over or done stays and the rest stays near it;
//! - **day_before**: the week before's `day_after`, when that week was solved.
//!
//! The plans' weeks, the edits, the pins and the forecast are the caller's (the week solve, [`crate::plans::job`],
//! passes the plans' weeks and the week's last edits and pins; the week view and the forecast come later); they are
//! stored with the answer.

use chrono::{DateTime, Datelike, NaiveDate, TimeDelta, Timelike, Weekday};
use serde_json::{Map, Value, json};
use sqlx::AnyPool;

use crate::activities::Activity;
use crate::days::{self, DaysError, Model};
use crate::macrofactor::Zone;
use crate::planner::{DayLoad, DayReadiness, DoneActivity, Planner, PlannerError, SolveWeekRequest};
use crate::readiness::Level;
use crate::scope::UserScope;
use crate::solved_weeks::{self, SolvedWeek, SolvedWeekError};
use crate::user_settings::{self, SettingsError};
use crate::zones::repo::Version;
use crate::zones::{Setup, ThresholdName, ZoneKind};

/// How many days of training stress a solve sends.
pub const RECENT_LOAD_DAYS: i64 = 42;

/// What a week is solved with that the caller chooses.
#[derive(Debug, Clone)]
pub struct WeekInput {
    /// The week's Monday, a local date.
    pub week_start: NaiveDate,
    /// The user's time zone now.
    pub zone: Zone,
    /// Now, Unix milliseconds.
    pub now_ms: i64,
    /// The user's planning settings, tri-planner's `Settings` as JSON (`{}` for its defaults). A field Pulse knows is
    /// written over (see the module's documentation).
    pub planning: Map<String, Value>,
    /// Every active plan's week (`WeekPlan`); none places nothing.
    pub plans: Vec<Value>,
    /// The week's edits (`WeekEdits`).
    pub edits: Option<Value>,
    /// The user's pins (`Pin`).
    pub pins: Vec<Value>,
    /// The forecast by hour (`ForecastHour`), on the user's clock.
    pub forecast: Vec<Value>,
}

/// Why a solve failed. No variant carries a value, so each can be logged as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SolveError {
    /// `week_start` isn't a Monday.
    #[error("a week starts on a Monday")]
    NotMonday,
    #[error("the database refused the query or could not be reached")]
    Database,
    #[error("stored data could not be read")]
    Corrupt,
    #[error(transparent)]
    Planner(#[from] PlannerError),
}

impl SolveError {
    /// The stable snake_case code a job or an endpoint reports.
    pub const fn code(self) -> &'static str {
        match self {
            SolveError::NotMonday => "not_monday",
            SolveError::Database => "database",
            SolveError::Corrupt => "corrupt",
            SolveError::Planner(e) => e.code(),
        }
    }
}

impl From<DaysError> for SolveError {
    fn from(e: DaysError) -> Self {
        match e {
            DaysError::Database => SolveError::Database,
            DaysError::Corrupt => SolveError::Corrupt,
        }
    }
}

impl From<SolvedWeekError> for SolveError {
    fn from(e: SolvedWeekError) -> Self {
        match e {
            SolvedWeekError::Database(_) => SolveError::Database,
            SolvedWeekError::Corrupt => SolveError::Corrupt,
        }
    }
}

impl From<SettingsError> for SolveError {
    fn from(e: SettingsError) -> Self {
        match e {
            SettingsError::Database(_) => SolveError::Database,
            SettingsError::Corrupt => SolveError::Corrupt,
        }
    }
}

fn ymd(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// Solves `user`'s week: builds the request ([`request`]), calls the planner and stores its answer, replacing an earlier
/// solve of the week (whose edits and pins stay as stored). Returns the week as stored. Nothing is stored when the
/// planner fails.
pub async fn solve(
    pool: &AnyPool,
    planner: &Planner,
    user: &UserScope,
    input: &WeekInput,
) -> Result<SolvedWeek, SolveError> {
    let request = request(pool, user, input).await?;
    let solution = planner.solve_week(&request).await?;
    let week = SolvedWeek {
        week_start: request.week_start,
        plans: request.plans,
        edits: request.edits,
        pins: request.pins,
        solution,
        solved_today: request.today,
        solved_now: request.now,
        solved_at: input.now_ms,
    };
    solved_weeks::save(pool, user, &week).await?;
    tracing::info!(placements = week.solution.placements.len(), dropped = week.solution.dropped.len(), "week solved");
    // A week already stored keeps the edits and pins the user or the rules changed meanwhile (`solved_weeks::save`).
    Ok(solved_weeks::get(pool, user, &week.week_start).await?.unwrap_or(week))
}

/// The `/solve-week` request for `user`'s week, from their data and `input`.
pub async fn request(pool: &AnyPool, user: &UserScope, input: &WeekInput) -> Result<SolveWeekRequest, SolveError> {
    let week_start = input.week_start;
    if week_start.weekday() != Weekday::Mon {
        return Err(SolveError::NotMonday);
    }
    let week_end = week_start + TimeDelta::days(6);
    let sunday_before = week_start - TimeDelta::days(1);
    let local_now = input.zone.local(DateTime::from_timestamp_millis(input.now_ms).unwrap_or_default());
    let today = local_now.date();

    // The days read: through today, or the week's Sunday when the week is over; from the Sunday before (readiness) and
    // from the recent load's first day, whichever is earlier.
    let last = today.min(week_end);
    let first = (last - TimeDelta::days(RECENT_LOAD_DAYS - 1)).min(sunday_before);
    let span = (last - first).num_days() + 1;
    let inputs = days::load_span(pool, user, last, input.zone.clone(), input.now_ms, span).await?;
    let model = Model::new(&inputs);

    let mut readiness = Vec::new();
    let mut d = sunday_before;
    while d <= last {
        if let Some(level) = model.recovery(d).readiness.level {
            readiness.push(DayReadiness { date: ymd(d), level: level_name(level).to_owned() });
        }
        d += TimeDelta::days(1);
    }

    let done = inputs
        .activities
        .iter()
        .filter(|a| a.local_date >= week_start && a.local_date <= week_end && a.start_at.value <= input.now_ms)
        .map(|a| done_activity(a, &input.zone))
        .collect();

    let mut recent_load = Vec::new();
    let mut d = last - TimeDelta::days(RECENT_LOAD_DAYS - 1);
    while d <= last {
        let tss: f64 = model
            .scored
            .iter()
            .filter(|s| s.activity.local_date == d && s.activity.start_at.value <= input.now_ms)
            .map(|s| s.stress.tss)
            .sum();
        recent_load.push(DayLoad { date: ymd(d), tss: tss.max(0.0) });
        d += TimeDelta::days(1);
    }

    let settings = planner_settings(pool, user, &input.planning, &input.zone, &inputs.zones, today).await?;

    let previous = solved_weeks::get(pool, user, &ymd(week_start)).await?.map(|w| w.solution.placements);
    let day_before = solved_weeks::get(pool, user, &ymd(week_start - TimeDelta::days(7)))
        .await?
        .and_then(|w| w.solution.day_after)
        .filter(|v| !v.is_null());

    Ok(SolveWeekRequest {
        week_start: ymd(week_start),
        today: ymd(today),
        now: format!("{:02}:{:02}", local_now.hour(), local_now.minute()),
        settings,
        plans: input.plans.clone(),
        day_before,
        recent_load,
        readiness,
        done,
        edits: input.edits.clone(),
        pins: input.pins.clone(),
        previous,
        forecast: input.forecast.clone(),
    })
}

/// tri-planner's `Settings` for `user` on `today`: their planning settings with what Pulse already knows written over
/// them (the time zone, the units, and the thresholds in force today from `zones`), and no other activities unless
/// they added theirs.
pub async fn planner_settings(
    pool: &AnyPool,
    user: &UserScope,
    planning: &Map<String, Value>,
    zone: &Zone,
    zones: &[Version],
    today: NaiveDate,
) -> Result<Map<String, Value>, SolveError> {
    let units = user_settings::settings(pool, user).await?.units;
    let mut settings = planning.clone();
    settings.insert("timezone".into(), json!(zone.name()));
    settings.insert("distance_unit".into(), serde_json::to_value(units.distance).unwrap_or(Value::Null));
    settings.insert("temperature_unit".into(), serde_json::to_value(units.temperature).unwrap_or(Value::Null));
    settings.insert("week_start".into(), serde_json::to_value(units.week_start).unwrap_or(Value::Null));
    // tri-planner's default other activities are one person's; a user has none until they add theirs.
    settings.entry("activities").or_insert_with(|| json!([]));
    let setups = days::setups_on(zones, &ymd(today));
    for (field, value) in thresholds(&setups) {
        match value {
            Some(v) => settings.insert(field.to_owned(), json!(v)),
            None => settings.remove(field),
        };
    }
    Ok(settings)
}

/// The planner's name for a readiness verdict.
pub fn level_name(level: Level) -> &'static str {
    match level {
        Level::Green => "green",
        Level::Yellow => "yellow",
        Level::Red => "red",
    }
}

/// An activity as the planner reads it: its start on the clock where it happened (its own offset, else the user's time
/// zone) and its length in whole minutes.
fn done_activity(a: &Activity, zone: &Zone) -> DoneActivity {
    let start = DateTime::from_timestamp_millis(a.start_at.value).unwrap_or_default();
    let local = match &a.utc_offset_min {
        Some(offset) => (start + TimeDelta::minutes(offset.value)).naive_utc(),
        None => zone.local(start),
    };
    DoneActivity {
        id: a.id.clone(),
        sport: a.sport.clone(),
        date: ymd(a.local_date),
        start: format!("{:02}:{:02}", local.hour(), local.minute()),
        minutes: (a.duration_s.value.max(0.0) / 60.0).round() as u32,
        session_id: None,
    }
}

/// tri-planner's threshold fields from the zones in force, each `None` when unset or outside the range its `Settings`
/// accepts (which would refuse the whole request).
fn thresholds(setups: &std::collections::BTreeMap<ZoneKind, Setup>) -> [(&'static str, Option<i64>); 4] {
    let value = |kind: ZoneKind, name: ThresholdName, (low, high): (i64, i64)| {
        setups.get(&kind).and_then(|s| s.thresholds.get(name)).map(|t| t.value).filter(|v| (low..=high).contains(v))
    };
    [
        ("ftp_w", value(ZoneKind::Power, ThresholdName::FtpW, (50, 700))),
        ("threshold_hr", value(ZoneKind::HeartRateRunning, ThresholdName::LthrBpm, (80, 230))),
        ("run_threshold_s_per_km", value(ZoneKind::RunPace, ThresholdName::ThresholdPaceSPerKm, (120, 720))),
        ("swim_css_s_per_100m", value(ZoneKind::SwimPace, ThresholdName::CssSPer100m, (50, 300))),
    ]
}
