//! One activity per real session, merged from every source that recorded it (`docs/pulse/data-sources.md`, "Merging
//! sources"): Garmin, the phone's health store (Health Connect, HealthKit) and MacroFactor's imported workouts.
//!
//! Every source's recording stays stored as it came ([`crate::garmin::store`], [`crate::health_samples`],
//! [`crate::macrofactor`]); the merge is computed when activities are read, so a later sync, upload or import is
//! reflected at once and nothing has to be kept in step.
//!
//! - [`distinct`] is tri-planner's `matching.distinct`, ported with its fixtures (`contracts/fixtures/matching`): two
//!   recordings of one sport that overlap by at least half of the shorter ([`SAME_TRAINING`]) are one piece of
//!   training, and the one with power, then heart rate, then the longer is kept; a multisport activity whose legs were
//!   recorded too counts as its legs only.
//! - [`merge`] builds on it: each kept recording and the ones it stood for become one [`Activity`], each field taken
//!   from the richest recording that has it (a FIT file with streams first, then power, heart rate and length, as
//!   [`distinct`] ranks them), and every value names its source. Unlike [`distinct`], two imported workouts are never
//!   merged with each other: both sit at local noon however far apart they were done. A workout imported from MacroFactor has no time of
//!   day (local noon), so it rarely overlaps the watch's; as tri-planner's `macrofactor.without_duplicates` does, it
//!   joins a strength session another source recorded the same local day, and only fills the fields that session
//!   lacks.
//! - [`between`] reads the user's recordings from every source, through their repositories, and merges them.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use serde::Serialize;
use sqlx::AnyPool;

use crate::garmin::parse::Sport;
use crate::garmin::store::{self as garmin_store, FitFile, GarminActivity};
use crate::health_samples::{self, Kind, StoredSample, Values};
use crate::macrofactor::{self, Session, WorkoutRow, Zone};
use crate::scope::UserScope;

/// Two recordings of one sport are one piece of training when they overlap by at least this share of the shorter one;
/// a run saved in two parts, one after the other, isn't.
pub const SAME_TRAINING: f64 = 0.5;
/// A multisport activity's legs start within it; the watch's clock may round a minute either side.
pub const LEG_SLACK_MS: i64 = 60_000;
/// Words in a source's type that make it a multisport activity.
pub const MULTISPORT: [&str; 3] = ["multi_sport", "triathlon", "duathlon"];
/// The sports a multisport activity's legs are.
const TRI_SPORTS: [&str; 3] = ["swim", "bike", "run"];
const OTHER: &str = "other";
const DAY_MS: i64 = 86_400_000;

/// A Garmin recording's source. The others are the health store's (`health_connect`, `healthkit`) and the imports'
/// (`macrofactor`, `workouts-csv`).
pub const GARMIN: &str = "garmin";

/// One source's recording of a session, as the merge reads it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Recording {
    pub source: String,
    /// Its id within the source: the Garmin activity id, the platform's record id, the imported workout's id.
    pub source_id: String,
    /// swim, bike, run, strength or other.
    pub sport: String,
    /// The source's own type (`running`, `strength_training`, `ice_hockey`).
    pub type_key: String,
    pub name: Option<String>,
    /// Unix milliseconds, UTC.
    pub start_at: i64,
    /// Minutes the clock where it was done was ahead of UTC, when the source says.
    pub utc_offset_min: Option<i64>,
    pub duration_s: f64,
    pub distance_m: Option<f64>,
    pub avg_hr: Option<f64>,
    pub max_hr: Option<f64>,
    pub avg_power: Option<f64>,
    pub max_power: Option<f64>,
    pub calories: Option<f64>,
    /// A parsed FIT file with its streams is stored for it ([`crate::activity_files`]).
    pub streams: bool,
}

impl Recording {
    fn end_ms(&self) -> f64 {
        self.start_at as f64 + self.duration_s * 1000.0
    }

    fn utc_day(&self) -> i64 {
        self.start_at.div_euclid(DAY_MS)
    }

    /// Whether the source's type makes it a multisport activity (a triathlon, a duathlon).
    pub fn is_multisport(&self) -> bool {
        let key = self.type_key.to_lowercase();
        MULTISPORT.iter().any(|w| key.contains(w))
    }

    /// What two recordings must share to be one piece of training: the sport, and for other activities the source's
    /// type. Every multisport activity shares one.
    fn kind(&self) -> String {
        if self.is_multisport() {
            "multisport".to_owned()
        } else if self.sport == OTHER {
            format!("other:{}", self.type_key.to_lowercase())
        } else {
            self.sport.clone()
        }
    }

    /// The local date it started on: by its own offset, else by `zone`.
    pub fn local_date(&self, zone: &Zone) -> NaiveDate {
        self.session().local_day(zone)
    }

    fn start(&self) -> DateTime<Utc> {
        DateTime::from_timestamp_millis(self.start_at).unwrap_or_default()
    }

    fn session(&self) -> Session {
        Session {
            source: self.source.clone(),
            source_id: self.source_id.clone(),
            sport: self.sport.clone(),
            start: self.start(),
            utc_offset_min: self.utc_offset_min,
        }
    }

    fn imported(&self) -> bool {
        macrofactor::IMPORTED.contains(&self.source.as_str())
    }
}

/// Whether `a` and `b` are one piece of training: the same kind, overlapping by at least half of the shorter.
fn same_training(a: &Recording, b: &Recording) -> bool {
    if a.kind() != b.kind() {
        return false;
    }
    let shorter = a.duration_s.min(b.duration_s);
    let overlap_s = (a.end_ms().min(b.end_ms()) - (a.start_at.max(b.start_at) as f64)) / 1000.0;
    shorter > 0.0 && overlap_s >= shorter * SAME_TRAINING
}

/// Which of two recordings of one session [`distinct`] keeps: the one with power, then heart rate, then the longer.
fn richer(a: &Recording, b: &Recording) -> Ordering {
    (a.avg_power.is_some(), a.avg_hr.is_some())
        .cmp(&(b.avg_power.is_some(), b.avg_hr.is_some()))
        .then(a.duration_s.total_cmp(&b.duration_s))
}

/// Which recording's values [`merge`] takes first: a FIT file with streams, then one with a real start time (not an
/// imported workout at noon), then as [`richer`].
fn richest(a: &Recording, b: &Recording) -> Ordering {
    (a.streams, !a.imported()).cmp(&(b.streams, !b.imported())).then_with(|| richer(a, b))
}

/// Indexes of recordings by the UTC day they started on, in the order added.
type ByDay = BTreeMap<i64, Vec<usize>>;

/// The recordings that started the UTC day before `a` to the day after: all that can overlap it, as none lasts a day.
fn near<'a>(by_day: &'a ByDay, a: &Recording) -> impl Iterator<Item = usize> + 'a {
    let day = a.utc_day();
    (-1..=1).flat_map(move |d| by_day.get(&(day + d)).into_iter().flatten().copied())
}

fn has_legs(recordings: &[Recording], parent: &Recording, every: &ByDay) -> bool {
    let start = (parent.start_at - LEG_SLACK_MS) as f64;
    let end = parent.end_ms() + LEG_SLACK_MS as f64;
    near(every, parent).map(|i| &recordings[i]).any(|a| {
        TRI_SPORTS.contains(&a.sport.as_str())
            && !a.is_multisport()
            && start <= a.start_at as f64
            && a.start_at as f64 <= end
    })
}

/// One piece of training: the recording [`distinct`] kept, and the ones it stood for, by index.
struct Group {
    kept: usize,
    others: Vec<usize>,
}

/// [`distinct`]'s groups, in start order. With `imports_apart`, two imported workouts are never one piece of training:
/// both are at local noon, whatever time of day they were done.
fn groups(recordings: &[Recording], imports_apart: bool) -> Vec<Group> {
    let mut every = ByDay::new();
    for (i, a) in recordings.iter().enumerate() {
        every.entry(a.utc_day()).or_default().push(i);
    }
    let mut legs: Vec<usize> = (0..recordings.len())
        .filter(|&i| {
            let a = &recordings[i];
            !(a.is_multisport() && has_legs(recordings, a, &every))
        })
        .collect();
    // Richest first; a stable sort keeps the given order among equals, as Python's `sorted(reverse=True)` does.
    legs.sort_by(|&a, &b| richer(&recordings[b], &recordings[a]));
    let mut kept: Vec<Group> = Vec::new();
    let mut kept_by_day = ByDay::new();
    for i in legs {
        let a = &recordings[i];
        let same = near(&kept_by_day, a).find(|&g| {
            let k = &recordings[kept[g].kept];
            same_training(a, k) && !(imports_apart && a.imported() && k.imported())
        });
        match same {
            Some(g) => kept[g].others.push(i),
            None => {
                kept_by_day.entry(a.utc_day()).or_default().push(kept.len());
                kept.push(Group { kept: i, others: Vec::new() });
            }
        }
    }
    kept.sort_by_key(|g| recordings[g.kept].start_at);
    kept
}

/// The recordings with each piece of training once, in start order: a multisport activity whose swim, ride or run legs
/// are there too is left out (its legs count), and of two recordings of one kind that overlap ([`SAME_TRAINING`])
/// only the one with power, then heart rate, then the longer stays (the first given, on a tie).
///
/// A workout imported from MacroFactor has no real start time (local noon), so it rarely overlaps the watch's; when it
/// does, this keeps the watch's, as it has heart rate. [`merge`] handles the rest.
pub fn distinct(recordings: &[Recording]) -> Vec<Recording> {
    groups(recordings, false).into_iter().map(|g| recordings[g.kept].clone()).collect()
}

/// A value and the source it came from.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sourced<T> {
    pub value: T,
    pub source: String,
}

/// One real session, merged from every recording of it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Activity {
    /// `<source>:<source_id>` of its richest recording, the one its start and length come from.
    pub id: String,
    pub sport: String,
    pub type_key: Sourced<String>,
    pub name: Option<Sourced<String>>,
    /// Unix milliseconds, UTC.
    pub start_at: Sourced<i64>,
    pub duration_s: Sourced<f64>,
    pub utc_offset_min: Option<Sourced<i64>>,
    /// The local date it started on: by its offset, else by the user's time zone.
    pub local_date: NaiveDate,
    pub distance_m: Option<Sourced<f64>>,
    pub avg_hr: Option<Sourced<f64>>,
    pub max_hr: Option<Sourced<f64>>,
    pub avg_power: Option<Sourced<f64>>,
    pub max_power: Option<Sourced<f64>>,
    pub calories: Option<Sourced<f64>>,
    /// The recording whose FIT file holds the streams, as `(source, source_id)`, when one has them.
    pub streams: Option<(String, String)>,
    /// Every recording of it, richest first: an imported workout's sets are found through its own.
    pub recordings: Vec<Recording>,
}

impl Activity {
    /// Whether `source` recorded it.
    pub fn recorded_by(&self, source: &str) -> bool {
        self.recordings.iter().any(|r| r.source == source)
    }

    fn from_recordings(recordings: Vec<Recording>, zone: &Zone) -> Activity {
        let top = &recordings[0];
        fn sourced<T>(r: &Recording, value: T) -> Sourced<T> {
            Sourced { value, source: r.source.clone() }
        }
        let first = |f: fn(&Recording) -> Option<f64>| recordings.iter().find_map(|r| f(r).map(|v| sourced(r, v)));
        Activity {
            id: format!("{}:{}", top.source, top.source_id),
            sport: top.sport.clone(),
            type_key: sourced(top, top.type_key.clone()),
            name: recordings.iter().find_map(|r| r.name.as_ref().map(|n| sourced(r, n.clone()))),
            start_at: sourced(top, top.start_at),
            duration_s: sourced(top, top.duration_s),
            utc_offset_min: recordings.iter().find_map(|r| r.utc_offset_min.map(|v| sourced(r, v))),
            local_date: top.local_date(zone),
            distance_m: first(|r| r.distance_m),
            avg_hr: first(|r| r.avg_hr),
            max_hr: first(|r| r.max_hr),
            avg_power: first(|r| r.avg_power),
            max_power: first(|r| r.max_power),
            calories: first(|r| r.calories),
            streams: recordings.iter().find(|r| r.streams).map(|r| (r.source.clone(), r.source_id.clone())),
            recordings,
        }
    }
}

/// One activity per real session, in start order: [`distinct`]'s groups, each merged field by field from its richest
/// recordings, and each workout imported from MacroFactor joined to a strength session another source recorded the
/// same local day (by its own offset, else `zone`), as `macrofactor.without_duplicates` drops it. Such a workout fills
/// only the fields the session lacks.
pub fn merge(recordings: &[Recording], zone: &Zone) -> Vec<Activity> {
    let groups = groups(recordings, true);
    let kept: Vec<&Recording> = groups.iter().map(|g| &recordings[g.kept]).collect();
    let mut members: Vec<Vec<Recording>> = groups
        .iter()
        .map(|g| {
            let mut m: Vec<Recording> =
                std::iter::once(g.kept).chain(g.others.iter().copied()).map(|i| recordings[i].clone()).collect();
            m.sort_by(|a, b| richest(b, a));
            m
        })
        .collect();

    // The imported workouts another source's strength session stands for, as tri-planner drops them.
    let sessions: Vec<Session> = kept.iter().map(|r| r.session()).collect();
    let left = macrofactor::without_duplicates(&sessions, zone);
    let dropped: Vec<usize> = (0..kept.len()).filter(|&i| kept[i].imported() && !left.contains(&sessions[i])).collect();
    if !dropped.is_empty() {
        // Each local day's strength sessions from other sources take that day's dropped workouts in order, one each
        // (`without_duplicates` drops no more than there are).
        let mut timed: BTreeMap<NaiveDate, Vec<usize>> = BTreeMap::new();
        for (i, r) in kept.iter().enumerate() {
            if r.sport == macrofactor::SPORT && !r.imported() {
                timed.entry(r.local_date(zone)).or_default().push(i);
            }
        }
        let mut taken: BTreeMap<NaiveDate, usize> = BTreeMap::new();
        for &i in &dropped {
            let day = kept[i].local_date(zone);
            let Some(days_sessions) = timed.get(&day) else { continue };
            let n = taken.entry(day).or_default();
            let target = days_sessions[(*n).min(days_sessions.len() - 1)];
            *n += 1;
            let workout = std::mem::take(&mut members[i]);
            members[target].extend(workout);
        }
        members.retain(|m| !m.is_empty());
    }
    members.into_iter().map(|m| Activity::from_recordings(m, zone)).collect()
}

// Each source's recordings

/// A Garmin activity as a recording: its FIT file's streams when one is stored.
pub fn from_garmin(a: &GarminActivity) -> Recording {
    Recording {
        source: GARMIN.to_owned(),
        source_id: a.garmin_id.to_string(),
        sport: a.sport.clone(),
        type_key: a.type_key.clone(),
        name: a.name.clone(),
        start_at: a.start_at,
        utc_offset_min: a.utc_offset_min,
        duration_s: a.duration_s,
        distance_m: a.distance_m,
        avg_hr: a.avg_hr,
        max_hr: a.max_hr,
        avg_power: a.avg_power,
        max_power: a.max_power,
        calories: a.calories,
        streams: a.fit() == FitFile::Stored,
    }
}

/// The sport of a phone workout, from the platform's exercise type in lower snake_case (`strength_training`,
/// `running`, `swimming_pool`): read as Garmin's type keys are, with weightlifting as strength.
pub fn workout_sport(activity_type: &str) -> &'static str {
    if activity_type.to_lowercase().contains("weightlifting") {
        return macrofactor::SPORT;
    }
    Sport::from_type_key(activity_type).as_str()
}

/// A phone workout as a recording, or `None` for a sample of another kind. It has no heart rate, power or distance:
/// only its type, title and times.
pub fn from_health_sample(s: &StoredSample) -> Option<Recording> {
    let Values::Workout(w) = &s.values else { return None };
    let duration_ms = s.end_at.map_or(0, |end| (end - s.start_at).max(0));
    Some(Recording {
        source: s.source.as_str().to_owned(),
        source_id: s.record_id.clone(),
        sport: workout_sport(&w.activity_type).to_owned(),
        type_key: w.activity_type.clone(),
        name: w.title.clone(),
        start_at: s.start_at,
        utc_offset_min: Some(s.utc_offset_min),
        duration_s: duration_ms as f64 / 1000.0,
        distance_m: None,
        avg_hr: None,
        max_hr: None,
        avg_power: None,
        max_power: None,
        calories: None,
        streams: false,
    })
}

/// A workout imported from MacroFactor as a recording: strength, at local noon.
pub fn from_imported(w: &WorkoutRow) -> Recording {
    Recording {
        source: w.source.clone(),
        source_id: w.workout_id.clone(),
        sport: macrofactor::SPORT.to_owned(),
        type_key: macrofactor::TYPE_KEY.to_owned(),
        name: Some(w.name.clone()).filter(|n| !n.trim().is_empty()),
        start_at: w.start_at,
        utc_offset_min: Some(w.utc_offset_min),
        duration_s: w.duration_s,
        distance_m: None,
        avg_hr: None,
        max_hr: None,
        avg_power: None,
        max_power: None,
        calories: None,
        streams: false,
    }
}

/// Why reading the user's activities failed. No variant carries a value, so each can be logged as it is.
#[derive(Debug, thiserror::Error)]
pub enum ActivitiesError {
    #[error("the database refused the query or could not be reached")]
    Database(#[from] sqlx::Error),
    #[error("a stored sample could not be read")]
    Corrupt,
}

impl From<health_samples::SampleError> for ActivitiesError {
    fn from(e: health_samples::SampleError) -> Self {
        match e {
            health_samples::SampleError::Database(e) => ActivitiesError::Database(e),
            health_samples::SampleError::Corrupt => ActivitiesError::Corrupt,
        }
    }
}

/// Every recording the user's sources hold that started on local dates `from` to `to` (inclusive), give or take: a
/// day either side, so a session recorded on both sides of a range's edge is merged whole.
pub async fn recordings(
    pool: &AnyPool,
    user: &UserScope,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Vec<Recording>, ActivitiesError> {
    let first = (from - TimeDelta::days(1)).format("%Y-%m-%d").to_string();
    let last = (to + TimeDelta::days(1)).format("%Y-%m-%d").to_string();
    let mut out: Vec<Recording> =
        garmin_store::activities(pool, user, &first, &last).await?.iter().map(from_garmin).collect();
    // A local date is at most 14 hours from UTC: two days either side holds every sample of the padded dates.
    let window = |d: NaiveDate| d.and_hms_opt(0, 0, 0).map_or(0, |t| t.and_utc().timestamp_millis());
    let samples = health_samples::list(
        pool,
        user,
        Kind::Workout,
        window(from - TimeDelta::days(2)),
        window(to + TimeDelta::days(3)),
    )
    .await?;
    out.extend(samples.iter().filter(|s| s.local_date >= first && s.local_date <= last).filter_map(from_health_sample));
    out.extend(macrofactor::workouts(pool, user, &first, &last).await?.iter().map(from_imported));
    out.sort_by(|a, b| {
        a.start_at.cmp(&b.start_at).then_with(|| a.source.cmp(&b.source)).then_with(|| a.source_id.cmp(&b.source_id))
    });
    Ok(out)
}

/// The user's recording `source_id` from `source` (`garmin`, `health_connect`, `healthkit`, `macrofactor`,
/// `workouts-csv`), if they have it: a phone sample only when it is a workout.
pub async fn recording(
    pool: &AnyPool,
    user: &UserScope,
    source: &str,
    source_id: &str,
) -> Result<Option<Recording>, ActivitiesError> {
    Ok(match source {
        GARMIN => match source_id.parse::<i64>() {
            Ok(id) if id.to_string() == source_id => {
                garmin_store::activity(pool, user, id).await?.as_ref().map(from_garmin)
            }
            _ => None,
        },
        "health_connect" | "healthkit" => {
            health_samples::get(pool, user, source, source_id).await?.as_ref().and_then(from_health_sample)
        }
        s if macrofactor::IMPORTED.contains(&s) => {
            macrofactor::imported_workout(pool, user, source, source_id).await?.as_ref().map(from_imported)
        }
        _ => None,
    })
}

/// The user's activities that started on local dates `from` to `to` (inclusive), one per real session, merged from
/// every source ([`merge`]), in start order. `zone` is the user's time zone, for a recording without its own offset.
pub async fn between(
    pool: &AnyPool,
    user: &UserScope,
    from: NaiveDate,
    to: NaiveDate,
    zone: &Zone,
) -> Result<Vec<Activity>, ActivitiesError> {
    let recordings = recordings(pool, user, from, to).await?;
    Ok(merge(&recordings, zone).into_iter().filter(|a| a.local_date >= from && a.local_date <= to).collect())
}
