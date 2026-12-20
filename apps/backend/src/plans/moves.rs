//! Moving or skipping a planned session (`contracts/openapi.yaml`, the `plan-weeks/{week_start}/sessions/{session_id}`
//! operations; plans.md, "Moving or skipping a session"):
//!
//! - **the options**, `GET …/moves`: each day of the week still open other than the session's own, whether the
//!   session fits there and why not, and what the rest of the week does about it; and what skipping it does. Each is
//!   a dry run of the week's solve (`/solve-week`) with the session pinned to that day (a pin with no window, which the
//!   planner puts in the day's first window that keeps it), or skipped, against the week as last solved. Nothing is
//!   stored. The solves run together, each a fraction of a second.
//! - **a move**, `POST …/move`: the session's pin to the day goes into the week's pins, replacing an earlier pin of it.
//! - **a skip**, `POST …/skip`: a skip of the session goes into the week's edits (`WeekEdits.choices`, tri-planner's
//!   "Your call" skip), and its pin comes off.
//!
//! A move or a skip asks for the week solve ([`super::job`]), which re-plans the rest of the week around it. A week
//! never solved, or another user's, or a session not placed in it, is not found; a session on a day that is over
//! stays (`409 session_over`). Days run on the clock of the week solves (the planning settings' time zone).

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Datelike, NaiveDate, TimeDelta, Weekday};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::app::AppState;
use crate::auth::AuthUser;
use crate::db;
use crate::error::{ApiError, FieldError};
use crate::json::ApiJson;
use crate::macrofactor::Zone;
use crate::planner::solve::{self, SolveError, WeekInput};
use crate::planner::{PlannerError, SolveWeekRequest, SolveWeekResponse};
use crate::request_id::RequestId;
use crate::solved_weeks::{self, SolvedWeek};

/// The options for one session (`SessionMoves`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionMovesView {
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_id: Option<String>,
    pub name: String,
    /// Where it is now.
    pub date: NaiveDate,
    pub weekday: u32,
    /// Every day of the week still open but the session's own, in order.
    pub days: Vec<MoveDayView>,
    pub skip: SkipView,
}

/// Moving the session to one day.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MoveDayView {
    pub date: NaiveDate,
    pub weekday: u32,
    /// Whether the week's solve keeps it on that day.
    pub fits: bool,
    /// Why it doesn't fit there, in plain words (the planner's), when it doesn't.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// What the rest of the week does about it.
    pub changes: Vec<SessionChangeView>,
}

/// Skipping the session this week.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SkipView {
    /// What the rest of the week does about it.
    pub changes: Vec<SessionChangeView>,
}

/// How a move or a skip changes another session of the week.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    /// On another day.
    Moved,
    /// Shorter on its day.
    Shortened,
    /// Longer on its day.
    Lengthened,
    /// Left out of the week.
    Dropped,
    /// Placed, when the week had left it out.
    Placed,
}

/// Another session a move or a skip changes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionChangeView {
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_id: Option<String>,
    pub name: String,
    pub change: ChangeKind,
    /// Its day and minutes before (absent for a session placed).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_weekday: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_minutes: Option<u32>,
    /// Its day and minutes after (absent for a session dropped).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_weekday: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_minutes: Option<u32>,
}

/// `POST …/move`'s body.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoveRequest {
    pub weekday: u32,
}

// The planner's placements, as much as the options read.

#[derive(Deserialize)]
struct RawSession {
    id: String,
    name: String,
}

#[derive(Deserialize)]
struct RawLeg {
    minutes: u32,
}

#[derive(Deserialize)]
struct RawPlacement {
    session: RawSession,
    day: u32,
    minutes: u32,
    #[serde(default)]
    legs: Vec<RawLeg>,
    #[serde(default)]
    plan_id: Option<String>,
}

/// A placed session: its name, plan, day and minutes (commute legs included).
#[derive(Debug, Clone, PartialEq)]
struct Placed {
    name: String,
    plan_id: Option<String>,
    day: u32,
    minutes: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Corrupt;

fn placed(solution: &SolveWeekResponse) -> Result<BTreeMap<String, Placed>, Corrupt> {
    let mut out = BTreeMap::new();
    for value in &solution.placements {
        let p = RawPlacement::deserialize(value).map_err(|_| Corrupt)?;
        if p.day > 6 {
            return Err(Corrupt);
        }
        let minutes = p.minutes + p.legs.iter().map(|l| l.minutes).sum::<u32>();
        out.insert(p.session.id, Placed { name: p.session.name, plan_id: p.plan_id, day: p.day, minutes });
    }
    Ok(out)
}

/// What `after` changes for every session of `before` but `session_id`: those on another day, shorter or longer,
/// left out, or placed when they weren't. A move within its day is no change. By id.
fn changes(
    before: &BTreeMap<String, Placed>,
    after: &BTreeMap<String, Placed>,
    session_id: &str,
) -> Vec<SessionChangeView> {
    let change = |id: &str, p: &Placed, kind, from: Option<&Placed>, to: Option<&Placed>| SessionChangeView {
        session_id: id.to_owned(),
        plan_id: p.plan_id.clone(),
        name: p.name.clone(),
        change: kind,
        from_weekday: from.map(|f| f.day),
        from_minutes: from.map(|f| f.minutes),
        to_weekday: to.map(|t| t.day),
        to_minutes: to.map(|t| t.minutes),
    };
    let mut out = Vec::new();
    for (id, b) in before.iter().filter(|(id, _)| id.as_str() != session_id) {
        match after.get(id) {
            None => out.push(change(id, b, ChangeKind::Dropped, Some(b), None)),
            Some(a) if a.day != b.day => out.push(change(id, b, ChangeKind::Moved, Some(b), Some(a))),
            Some(a) if a.minutes < b.minutes => out.push(change(id, b, ChangeKind::Shortened, Some(b), Some(a))),
            Some(a) if a.minutes > b.minutes => out.push(change(id, b, ChangeKind::Lengthened, Some(b), Some(a))),
            Some(_) => {}
        }
    }
    for (id, a) in after.iter().filter(|(id, _)| id.as_str() != session_id && !before.contains_key(*id)) {
        out.push(change(id, a, ChangeKind::Placed, None, Some(a)));
    }
    out
}

/// A pin of `session_id` to `day` (`Pin` with no window: the day's first window that keeps it).
fn day_pin(session_id: &str, day: u32) -> Value {
    json!({ "session_id": session_id, "day": day })
}

/// `pins` without `session_id`'s.
fn pins_without(pins: &[Value], session_id: &str) -> Vec<Value> {
    pins.iter().filter(|p| p.get("session_id").and_then(Value::as_str) != Some(session_id)).cloned().collect()
}

/// `edits` with `session_id` skipped this week: a skip in `choices` (once), and no keep holding it somewhere.
fn with_skip(edits: Option<&Value>, session_id: &str, name: &str) -> Value {
    let mut edits = match edits {
        Some(Value::Object(m)) => m.clone(),
        _ => serde_json::Map::new(),
    };
    let is_it = |v: &Value| v.get("session").and_then(Value::as_str) == Some(session_id);
    if let Some(Value::Array(keep)) = edits.get_mut("keep") {
        keep.retain(|k| !is_it(k));
    }
    let choices = edits.entry("choices").or_insert_with(|| json!([]));
    if !choices.is_array() {
        *choices = json!([]);
    }
    let list = choices.as_array_mut().expect("an array");
    if !list.iter().any(|c| is_it(c) && c.get("action").and_then(Value::as_str) == Some("skip")) {
        list.push(json!({ "session": session_id, "action": "skip", "name": name }));
    }
    Value::Object(edits)
}

/// The week, the session and the user's clock a request acts on.
struct Context {
    week: SolvedWeek,
    monday: NaiveDate,
    zone: Zone,
    now: i64,
    planning: serde_json::Map<String, Value>,
    /// The first day of the week that isn't over, 0 (Monday) to 7 (the week is over).
    first_open: u32,
    session_id: String,
    session: Placed,
}

fn internal(kind: &'static str, id: &RequestId) -> ApiError {
    tracing::error!(kind, "a session's move could not be read or stored");
    ApiError::internal(id)
}

async fn context(
    state: &AppState,
    auth: &AuthUser,
    week_start: &str,
    session_id: String,
    id: &RequestId,
) -> Result<Context, ApiError> {
    let monday =
        NaiveDate::parse_from_str(week_start, "%Y-%m-%d").ok().filter(|d| d.weekday() == Weekday::Mon).ok_or_else(
            || ApiError::invalid_request(vec![FieldError::new("week_start", "Give a Monday as YYYY-MM-DD.")], id),
        )?;
    let week = solved_weeks::get(&state.db, &auth.scope, &monday.format("%Y-%m-%d").to_string())
        .await
        .map_err(|_| internal("solved_week", id))?
        .ok_or_else(|| ApiError::not_found(id))?;
    let session = placed(&week.solution)
        .map_err(|Corrupt| internal("corrupt", id))?
        .remove(&session_id)
        .ok_or_else(|| ApiError::not_found(id))?;
    let planning =
        super::planning_settings(&state.db, &auth.scope).await.map_err(|_| internal("planning_settings", id))?;
    let zone = planning.time_zone.as_deref().and_then(Zone::get).unwrap_or_else(Zone::utc);
    let now = db::now_ms();
    let today = zone.local(DateTime::from_timestamp_millis(now).unwrap_or_default()).date();
    let first_open = (today - monday).num_days().clamp(0, 7) as u32;
    if session.day < first_open {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "session_over",
            "This session's day is over, so it stays where it was.",
            id,
        ));
    }
    Ok(Context { week, monday, zone, now, planning: planning.settings, first_open, session_id, session })
}

fn planner_failed(e: SolveError, id: &RequestId) -> ApiError {
    match e {
        SolveError::Planner(p) => {
            tracing::warn!(code = p.code(), "a session's moves could not be solved");
            ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "planner_unavailable",
                "The planner can't check the days right now: try again soon.",
                id,
            )
        }
        SolveError::NotMonday | SolveError::Database | SolveError::Corrupt => {
            tracing::error!(code = e.code(), "a session's moves could not be solved");
            ApiError::internal(id)
        }
    }
}

/// `GET /api/v1/plan-weeks/{week_start}/sessions/{session_id}/moves`: each open day the session could move to, whether
/// it fits and what it changes, and what skipping it changes. Nothing is stored.
pub async fn get_moves(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path((week_start, session_id)): Path<(String, String)>,
) -> Result<Json<SessionMovesView>, ApiError> {
    let cx = context(&state, &auth, &week_start, session_id, &id).await?;
    let input = WeekInput {
        week_start: cx.monday,
        zone: cx.zone.clone(),
        now_ms: cx.now,
        planning: cx.planning.clone(),
        plans: cx.week.plans.clone(),
        edits: cx.week.edits.clone(),
        pins: cx.week.pins.clone(),
        forecast: Vec::new(),
    };
    let base = solve::request(&state.db, &auth.scope, &input).await.map_err(|e| planner_failed(e, &id))?;
    let others = pins_without(&cx.week.pins, &cx.session_id);
    let days: Vec<u32> = (cx.first_open..7).filter(|d| *d != cx.session.day).collect();

    // One dry run per day, and one for the skip, together.
    let mut runs = tokio::task::JoinSet::new();
    let mut ask = |key: Option<u32>, request: SolveWeekRequest| {
        let planner = state.planner.clone();
        runs.spawn(async move { (key, planner.solve_week(&request).await) });
    };
    for &day in &days {
        let mut request = base.clone();
        request.pins = [others.clone(), vec![day_pin(&cx.session_id, day)]].concat();
        ask(Some(day), request);
    }
    let mut skipped = base.clone();
    skipped.pins = others.clone();
    skipped.edits = Some(with_skip(cx.week.edits.as_ref(), &cx.session_id, &cx.session.name));
    ask(None, skipped);

    let mut answers: BTreeMap<Option<u32>, SolveWeekResponse> = BTreeMap::new();
    while let Some(joined) = runs.join_next().await {
        let (key, answer) = joined.map_err(|_| internal("join", &id))?;
        answers.insert(key, answer.map_err(|e: PlannerError| planner_failed(SolveError::Planner(e), &id))?);
    }

    let before = placed(&cx.week.solution).map_err(|Corrupt| internal("corrupt", &id))?;
    let mut views = Vec::with_capacity(days.len());
    for day in days {
        let answer = answers.get(&Some(day)).ok_or_else(|| internal("answer", &id))?;
        let after = placed(answer).map_err(|Corrupt| internal("planner_answer", &id))?;
        let there = after.get(&cx.session_id).is_some_and(|p| p.day == day);
        let not_kept = answer.not_kept.get(&cx.session_id).cloned();
        let fits = there && not_kept.is_none();
        let reason = (!fits).then(|| {
            not_kept
                .or_else(|| {
                    answer.dropped.iter().find(|d| d.session["id"] == cx.session_id.as_str()).map(|d| d.reason.clone())
                })
                .unwrap_or_else(|| "the rest of the week couldn't be planned around it".to_owned())
        });
        views.push(MoveDayView {
            date: cx.monday + TimeDelta::days(i64::from(day)),
            weekday: day,
            fits,
            reason,
            changes: if fits { changes(&before, &after, &cx.session_id) } else { Vec::new() },
        });
    }
    let skip = answers.get(&None).ok_or_else(|| internal("answer", &id))?;
    let skip = SkipView {
        changes: changes(&before, &placed(skip).map_err(|Corrupt| internal("planner_answer", &id))?, &cx.session_id),
    };
    Ok(Json(SessionMovesView {
        date: cx.monday + TimeDelta::days(i64::from(cx.session.day)),
        weekday: cx.session.day,
        session_id: cx.session_id,
        plan_id: cx.session.plan_id,
        name: cx.session.name,
        days: views,
        skip,
    }))
}

/// `POST /api/v1/plan-weeks/{week_start}/sessions/{session_id}/move`: the session pinned to another open day of its
/// week; the week solve asked for.
pub async fn move_session(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path((week_start, session_id)): Path<(String, String)>,
    ApiJson(req): ApiJson<MoveRequest>,
) -> Result<StatusCode, ApiError> {
    let cx = context(&state, &auth, &week_start, session_id, &id).await?;
    if req.weekday > 6 || req.weekday < cx.first_open || req.weekday == cx.session.day {
        return Err(ApiError::invalid_request(
            vec![FieldError::new("weekday", "Pick a day of this week that isn't over and isn't the session's day.")],
            &id,
        ));
    }
    let mut pins = pins_without(&cx.week.pins, &cx.session_id);
    pins.push(day_pin(&cx.session_id, req.weekday));
    store(&state, &auth, &cx, cx.week.edits.as_ref(), &pins, &id).await?;
    tracing::info!("a session was moved");
    Ok(StatusCode::ACCEPTED)
}

/// `POST /api/v1/plan-weeks/{week_start}/sessions/{session_id}/skip`: the session skipped this week; the week solve
/// asked for.
pub async fn skip_session(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path((week_start, session_id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let cx = context(&state, &auth, &week_start, session_id, &id).await?;
    let edits = with_skip(cx.week.edits.as_ref(), &cx.session_id, &cx.session.name);
    let pins = pins_without(&cx.week.pins, &cx.session_id);
    store(&state, &auth, &cx, Some(&edits), &pins, &id).await?;
    tracing::info!("a session was skipped");
    Ok(StatusCode::ACCEPTED)
}

async fn store(
    state: &AppState,
    auth: &AuthUser,
    cx: &Context,
    edits: Option<&Value>,
    pins: &[Value],
    id: &RequestId,
) -> Result<(), ApiError> {
    let stored = solved_weeks::set_edits_and_pins(&state.db, &auth.scope, &cx.week.week_start, edits, pins)
        .await
        .map_err(|_| internal("solved_week", id))?;
    if !stored {
        return Err(ApiError::not_found(id));
    }
    super::job::request(&state.db, &auth.scope, db::now_ms()).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str, day: u32, minutes: u32) -> Placed {
        Placed { name: name.into(), plan_id: Some("plan-1".into()), day, minutes }
    }

    #[test]
    fn changes_name_each_other_session_moved_resized_dropped_or_placed() {
        let before: BTreeMap<String, Placed> = [
            ("moved".to_owned(), p("Invented swim", 2, 45)),
            ("a".to_owned(), p("Invented ride", 3, 60)),
            ("b".to_owned(), p("Invented long run", 6, 120)),
            ("c".to_owned(), p("Invented strength", 4, 40)),
            ("d".to_owned(), p("Invented easy run", 1, 30)),
        ]
        .into();
        let after: BTreeMap<String, Placed> = [
            ("moved".to_owned(), p("Invented swim", 5, 45)),
            ("a".to_owned(), p("Invented ride", 4, 60)),
            ("b".to_owned(), p("Invented long run", 6, 90)),
            ("d".to_owned(), p("Invented easy run", 1, 30)),
            ("e".to_owned(), p("Invented drills", 0, 20)),
        ]
        .into();
        let got: Vec<_> = changes(&before, &after, "moved")
            .into_iter()
            .map(|c| (c.session_id, c.change, c.from_weekday, c.from_minutes, c.to_weekday, c.to_minutes))
            .collect();
        assert_eq!(
            got,
            [
                ("a".to_owned(), ChangeKind::Moved, Some(3), Some(60), Some(4), Some(60)),
                ("b".to_owned(), ChangeKind::Shortened, Some(6), Some(120), Some(6), Some(90)),
                ("c".to_owned(), ChangeKind::Dropped, Some(4), Some(40), None, None),
                ("e".to_owned(), ChangeKind::Placed, None, None, Some(0), Some(20)),
            ]
        );
    }

    #[test]
    fn a_skip_goes_into_the_choices_once_and_frees_the_session() {
        let edits = json!({
            "keep": [{ "session": "s", "weekday": 1 }, { "session": "t", "weekday": 2 }],
            "choices": [{ "session": "t", "action": "keep" }],
            "variants": { "s": 1 },
        });
        let once = with_skip(Some(&edits), "s", "Invented swim");
        assert_eq!(once["keep"], json!([{ "session": "t", "weekday": 2 }]));
        assert_eq!(
            once["choices"],
            json!([{ "session": "t", "action": "keep" }, { "session": "s", "action": "skip", "name": "Invented swim" }])
        );
        assert_eq!(once["variants"], json!({ "s": 1 }));
        assert_eq!(with_skip(Some(&once), "s", "Invented swim"), once);
        assert_eq!(
            with_skip(None, "s", "Invented swim"),
            json!({ "choices": [{ "session": "s", "action": "skip", "name": "Invented swim" }] })
        );
    }

    #[test]
    fn a_move_replaces_the_sessions_earlier_pin() {
        let pins = vec![day_pin("s", 2), json!({ "session_id": "t", "day": 3, "window": "Morning", "start": "06:00" })];
        assert_eq!(pins_without(&pins, "s"), pins[1..]);
    }
}
