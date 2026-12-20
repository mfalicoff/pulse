//! Strength sessions and their routines (`docs/pulse/data-sources.md`, "Strength workouts").
//!
//! A strength session is a merged activity ([`crate::activities`]) whose sport is strength. It gets its sets from:
//!
//! - **a routine**, linked without asking when one of its recordings is titled with the routine's name
//!   ([`crate::routines::routine_key`]), or picked by the user ([`pick`], stored in `strength_links` against the
//!   recording it was picked for; a pick overrides the title). An unlinked session is offered the [`SUGGESTIONS`]
//!   likeliest routines ([`likeliest`]) for the "which routine?" prompt (`docs/pulse/notifications.md`). A linked
//!   session's sets are the routine's template sets ([`template`]): each a hard set at the exercise's RIR, else
//!   an assumed [`ASSUMED_RIR`], scaled by the session's real length against the routine's usual length (clamped
//!   [`MIN_SCALE`]–[`MAX_SCALE`]), and marked estimated;
//! - **a Workout Log import**, when a workout imported from MacroFactor joined the session: its real sets replace the
//!   template's ([`Logged`]).
//!
//! [`sessions`] puts it together, with no database. [`links`] and [`pick`] are the repository for `strength_links`;
//! every query is scoped to the [`UserScope`].

pub mod handlers;

use std::collections::HashMap;

use chrono::{Datelike, NaiveDate, TimeDelta};
use sqlx::AnyPool;

use crate::activities::Activity;
use crate::exercises::Resolver;
use crate::idempotency::{self, Claim, IdempotencyKey};
use crate::macrofactor::{self, SetRow};
use crate::routines::{Routine, routine_key};
use crate::scope::UserScope;

/// The fewest a routine's template sets are scaled to, as a share of the template, however short the session.
pub const MIN_SCALE: f64 = 0.7;
/// The most a routine's template sets are scaled to, however long the session.
pub const MAX_SCALE: f64 = 1.3;
/// The reps in reserve each template set is assumed to end with, unless its routine exercise sets its own.
pub const ASSUMED_RIR: f64 = 2.0;
/// How many routines an unlinked session is offered.
pub const SUGGESTIONS: usize = 2;
/// How far back the linked sessions that rank the suggestions go.
pub const HISTORY_DAYS: i64 = 56;

/// A user's pick of a routine for one recording of a session, as stored.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Link {
    pub source: String,
    pub source_id: String,
    pub routine_id: String,
    /// Unix milliseconds, UTC.
    pub linked_at: i64,
}

/// How a session's routine was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkedBy {
    /// A recording's title is the routine's name.
    Title,
    /// The user picked it.
    User,
}

/// The routine a session is linked to, if any: the user's latest pick on any of its recordings (a pick of a routine
/// since deleted doesn't count), else the routine whose name is the title of one of its recordings, richest first.
pub fn routine_of<'a>(activity: &Activity, links: &[Link], routines: &'a [Routine]) -> Option<(&'a Routine, LinkedBy)> {
    let by_id = |id: &str| routines.iter().find(|r| r.id == id);
    let picked = links
        .iter()
        .filter(|l| activity.recordings.iter().any(|r| r.source == l.source && r.source_id == l.source_id))
        .filter_map(|l| by_id(&l.routine_id).map(|r| (l.linked_at, r)))
        .max_by_key(|(at, _)| *at);
    if let Some((_, routine)) = picked {
        return Some((routine, LinkedBy::User));
    }
    activity.recordings.iter().filter_map(|r| r.name.as_deref()).find_map(|title| {
        let key = routine_key(title);
        routines.iter().find(|r| routine_key(&r.name) == key).map(|r| (r, LinkedBy::Title))
    })
}

/// What a session's real length makes of a routine's template: its length against the routine's usual length,
/// clamped to [`MIN_SCALE`]–[`MAX_SCALE`]. `None` when the routine has no usual length (or the session none): the
/// template stands as it is.
pub fn scale(duration_s: f64, usual_minutes: Option<i64>) -> Option<f64> {
    let usual_s = usual_minutes.filter(|&m| m > 0)? as f64 * 60.0;
    (duration_s > 0.0).then(|| (duration_s / usual_s).clamp(MIN_SCALE, MAX_SCALE))
}

/// A routine's template sets for one session.
#[derive(Debug, Clone, PartialEq)]
pub struct Template {
    /// What the template sets were multiplied by: 1 when unscaled.
    pub scale: f64,
    /// Whether the session's length scaled them ([`scale`]).
    pub scaled: bool,
    pub exercises: Vec<TemplateExercise>,
}

/// One exercise of a routine's template, for one session.
#[derive(Debug, Clone, PartialEq)]
pub struct TemplateExercise {
    pub name: String,
    /// The exercise it resolved to ([`Resolver`]), `None` while unmapped.
    pub exercise_id: Option<String>,
    /// The routine's sets.
    pub template_sets: i64,
    /// The hard sets counted for the session: the routine's, scaled.
    pub sets: f64,
    pub reps_min: i64,
    pub reps_max: i64,
    pub rir: f64,
}

/// `routine`'s template sets for a session of `duration_s` seconds.
pub fn template(routine: &Routine, duration_s: f64, resolver: &Resolver) -> Template {
    let scaled = scale(duration_s, routine.usual_minutes);
    let factor = scaled.unwrap_or(1.0);
    Template {
        scale: factor,
        scaled: scaled.is_some(),
        exercises: routine
            .exercises
            .iter()
            .map(|e| TemplateExercise {
                name: e.name.clone(),
                exercise_id: resolver.resolve(e.exercise_id.as_deref(), &e.name).map(|r| r.exercise_id),
                template_sets: e.sets,
                sets: e.sets as f64 * factor,
                reps_min: e.reps_min,
                reps_max: e.reps_max,
                rir: e.rir.map_or(ASSUMED_RIR, |r| r as f64),
            })
            .collect(),
    }
}

/// The real sets a Workout Log import gave a session.
#[derive(Debug, Clone, PartialEq)]
pub struct Logged {
    /// The import's source (`macrofactor`, `workouts-csv`).
    pub source: String,
    pub sets: Vec<LoggedSet>,
}

/// One logged set, in kilograms.
#[derive(Debug, Clone, PartialEq)]
pub struct LoggedSet {
    pub exercise: String,
    /// The exercise it resolved to ([`Resolver`]), `None` while unmapped.
    pub exercise_id: Option<String>,
    pub set_type: Option<String>,
    pub warmup: bool,
    pub weight_kg: Option<f64>,
    pub reps: Option<f64>,
    pub rir: Option<f64>,
}

/// The sets of the first workout imported from MacroFactor that joined the session and has any, if one did.
pub fn logged(activity: &Activity, sets: &[SetRow], resolver: &Resolver) -> Option<Logged> {
    activity.recordings.iter().filter(|r| macrofactor::IMPORTED.contains(&r.source.as_str())).find_map(|r| {
        let own: Vec<LoggedSet> = sets
            .iter()
            .filter(|s| s.source == r.source && s.workout_id == r.source_id)
            .map(|s| LoggedSet {
                exercise: s.exercise.clone(),
                exercise_id: resolver.resolve(None, &s.exercise).map(|x| x.exercise_id),
                set_type: s.set_type.clone(),
                warmup: s.warmup != 0,
                weight_kg: s.weight_kg,
                reps: s.reps,
                rir: s.rir,
            })
            .collect();
        (!own.is_empty()).then(|| Logged { source: r.source.clone(), sets: own })
    })
}

/// The routine due next in the program's rotation ([`crate::routines::rotation`]), from `history` (the linked
/// sessions, oldest first): the one after the routine of the latest session that was in the rotation (after the last,
/// the first), or the first when none was. `None` without a rotation.
pub fn due<'a>(history: &[(NaiveDate, &str)], routines: &'a [Routine]) -> Option<&'a Routine> {
    let rotation = crate::routines::rotation(routines);
    let first = *rotation.first()?;
    let latest = history.iter().rev().find_map(|(_, id)| rotation.iter().position(|r| r.id == *id));
    Some(latest.map_or(first, |i| rotation[(i + 1) % rotation.len()]))
}

/// The [`SUGGESTIONS`] routines a session on `date` most likely was, likeliest first, from `history`: the linked
/// sessions before it (date and routine id, oldest first). Each routine is ranked by
///
/// 1. the program's rotation, when the user set one: the routine due in it ([`due`]) first;
/// 2. the order the sessions follow: how often it followed the routine of the latest linked session;
/// 3. the weekday: how often it was done on `date`'s weekday;
/// 4. how long since it was done, in linked sessions (a routine done long ago is due, one never done more so; the
///    latest one isn't);
///
/// then by name. Every routine can be offered, done before or not. The plan's strength session for the day joins the
/// ranking once Pulse plans training.
pub fn likeliest<'a>(date: NaiveDate, history: &[(NaiveDate, &str)], routines: &'a [Routine]) -> Vec<&'a Routine> {
    let previous = history.last().map(|(_, id)| *id);
    let mut rotation: HashMap<&str, usize> = HashMap::new();
    for pair in history.windows(2) {
        if Some(pair[0].1) == previous {
            *rotation.entry(pair[1].1).or_default() += 1;
        }
    }
    let mut weekday: HashMap<&str, usize> = HashMap::new();
    for (d, id) in history {
        if d.weekday() == date.weekday() {
            *weekday.entry(id).or_default() += 1;
        }
    }
    let mut since: HashMap<&str, usize> = HashMap::new();
    for (n, (_, id)) in history.iter().rev().enumerate() {
        since.entry(id).or_insert(n + 1);
    }
    let never = history.len() + 1;
    let due = due(history, routines).map(|r| r.id.as_str());
    let rank = |r: &Routine| {
        let id = r.id.as_str();
        (
            due == Some(id),
            rotation.get(id).copied().unwrap_or(0),
            weekday.get(id).copied().unwrap_or(0),
            since.get(id).copied().unwrap_or(never),
        )
    };
    let mut ranked: Vec<&Routine> = routines.iter().collect();
    ranked.sort_by(|a, b| {
        rank(b).cmp(&rank(a)).then_with(|| routine_key(&a.name).cmp(&routine_key(&b.name))).then(a.id.cmp(&b.id))
    });
    ranked.truncate(SUGGESTIONS);
    ranked
}

/// The linked sessions among `activities` (in start order): each strength session's local date and routine id,
/// oldest first.
pub fn linked<'a>(activities: &[Activity], links: &[Link], routines: &'a [Routine]) -> Vec<(NaiveDate, &'a str)> {
    activities
        .iter()
        .filter(|a| a.sport == macrofactor::SPORT)
        .filter_map(|a| routine_of(a, links, routines).map(|(r, _)| (a.local_date, r.id.as_str())))
        .collect()
}

/// The routine likeliest next on `date`, from `history` (the linked sessions up to it, oldest first): the first of
/// [`likeliest`], for `date`, or for the day after once a linked session is done on it.
pub fn next_routine<'a>(
    history: &[(NaiveDate, &str)],
    routines: &'a [Routine],
    date: NaiveDate,
) -> Option<&'a Routine> {
    let on = if history.iter().any(|(d, _)| *d == date) { date + TimeDelta::days(1) } else { date };
    likeliest(on, history, routines).into_iter().next()
}

/// The local date each routine was last done, by routine id, from `history` (the linked sessions).
pub fn last_done<'a>(history: &[(NaiveDate, &'a str)]) -> HashMap<&'a str, NaiveDate> {
    let mut last: HashMap<&str, NaiveDate> = HashMap::new();
    for (d, id) in history {
        let entry = last.entry(id).or_insert(*d);
        *entry = (*entry).max(*d);
    }
    last
}

/// One strength session, with its routine and sets.
#[derive(Debug, Clone, PartialEq)]
pub struct StrengthSession {
    pub activity: Activity,
    pub routine: Option<(Routine, LinkedBy)>,
    /// The likeliest routines, when it has none ([`likeliest`]).
    pub suggestions: Vec<Routine>,
    /// The routine's template sets, when it has a routine and no logged sets.
    pub template: Option<Template>,
    /// The real sets an import gave it.
    pub logged: Option<Logged>,
}

impl StrengthSession {
    /// Whether its sets are the routine's template, not real ones.
    pub fn estimated(&self) -> bool {
        self.template.is_some()
    }
}

/// The strength sessions among `activities` (in start order) on local dates `from` to `to`, each with its routine
/// and sets. The ones before `from`, back [`HISTORY_DAYS`], rank the suggestions: give them too.
pub fn sessions(
    activities: &[Activity],
    from: NaiveDate,
    to: NaiveDate,
    links: &[Link],
    routines: &[Routine],
    sets: &[SetRow],
    resolver: &Resolver,
) -> Vec<StrengthSession> {
    let strength: Vec<(&Activity, Option<(&Routine, LinkedBy)>)> = activities
        .iter()
        .filter(|a| a.sport == macrofactor::SPORT)
        .map(|a| (a, routine_of(a, links, routines)))
        .collect();
    let mut out = Vec::new();
    for (i, (activity, routine)) in strength.iter().enumerate() {
        if activity.local_date < from || activity.local_date > to {
            continue;
        }
        let logged = logged(activity, sets, resolver);
        let suggestions = if routine.is_some() {
            Vec::new()
        } else {
            let earliest = activity.local_date - TimeDelta::days(HISTORY_DAYS);
            let history: Vec<(NaiveDate, &str)> = strength[..i]
                .iter()
                .filter(|(a, _)| a.local_date >= earliest)
                .filter_map(|(a, r)| r.map(|(r, _)| (a.local_date, r.id.as_str())))
                .collect();
            likeliest(activity.local_date, &history, routines).into_iter().cloned().collect()
        };
        let template = match (routine, &logged) {
            (Some((r, _)), None) => Some(template(r, activity.duration_s.value, resolver)),
            _ => None,
        };
        out.push(StrengthSession {
            activity: (*activity).clone(),
            routine: routine.map(|(r, by)| (r.clone(), by)),
            suggestions,
            template,
            logged,
        });
    }
    out
}

// The repository

/// What [`pick`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picked {
    Stored,
    /// The idempotency key was already applied with this request, so nothing was written.
    Repeat,
    /// The idempotency key was already used with another request. Nothing was written.
    KeyReused,
}

/// Every routine pick of the user.
pub async fn links(pool: &AnyPool, user: &UserScope) -> Result<Vec<Link>, sqlx::Error> {
    crate::query_as!(
        Link,
        "SELECT source, source_id, routine_id, linked_at FROM strength_links
         WHERE user_id = $1 ORDER BY linked_at, source, source_id",
        user.user_id()
    )
    .fetch_all(pool)
    .await
}

/// Stores the user's pick of `routine_id` (one of theirs) for the recording `source_id` from `source`, replacing an
/// earlier pick for it. `key` is the request's `Idempotency-Key` with the request it came with.
pub async fn pick(
    pool: &AnyPool,
    user: &UserScope,
    source: &str,
    source_id: &str,
    routine_id: &str,
    key: Option<(&IdempotencyKey, &str)>,
    at: i64,
) -> Result<Picked, sqlx::Error> {
    let mut tx = pool.begin().await?;
    if let Some((key, request)) = key {
        match idempotency::claim(&mut tx, user, key, request, at).await? {
            Claim::New => {}
            Claim::Reused => return Ok(Picked::KeyReused),
            Claim::Repeat => {
                tx.commit().await?;
                return Ok(Picked::Repeat);
            }
        }
    }
    crate::query!(
        "INSERT INTO strength_links (user_id, source, source_id, routine_id, linked_at)
         SELECT $1, $2, $3, id, $4 FROM routines WHERE user_id = $1 AND id = $5
         ON CONFLICT (user_id, source, source_id) DO UPDATE SET
            routine_id = excluded.routine_id, linked_at = excluded.linked_at",
        user.user_id(),
        source,
        source_id,
        at,
        routine_id
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Picked::Stored)
}
