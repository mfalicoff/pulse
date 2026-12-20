//! Sending planned swim, bike and run workouts to the Garmin watch through intervals.icu, ported from tri-planner's
//! `send_workouts.py`.
//!
//! Garmin's Personal API only reads, so workouts go through intervals.icu: the user links intervals.icu to Garmin
//! Connect once and saves an intervals.icu API key in Pulse, stored encrypted like the Garmin key
//! ([`crate::user_secrets`], `intervals_icu`). Each watch workout ([`crate::watch_workouts`]) of a placed session
//! becomes a planned workout on intervals.icu's calendar (`POST /api/v1/athlete/0/events`, category `WORKOUT`, in its
//! workout text format), which intervals.icu sends on to Garmin Connect and the watch. Without a key nothing is sent.
//!
//! The send ([`job`]) brings intervals.icu's calendar in line with the plan: the next 7 days of workouts, once a day and
//! after every solve. It keeps what it sent per workout (the event id and a [`fingerprint`] of the event), so a session
//! the plan moves or changes is updated in place, one it drops is removed, and one that didn't change is left alone.
//! Sessions on past days are never touched. Disconnecting ([`handlers`]) first removes the workouts sent for today on
//! ([`withdraw`]), since nothing would keep them up to date any more.
//!
//! Failures are worded for the user and carry no value: a refused key (401, 403) or an unreachable intervals.icu stops
//! the send, and every workout still to send is marked failed with that message without a call; any other failure
//! marks only its workout. Parity: `contracts/fixtures/send_workouts` (`tests/send_workouts.rs`).

pub mod handlers;
pub mod job;
pub mod repo;
pub mod session;

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::time::Duration;

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::nutrition::{self, SessionFuelling};
use crate::watch_workouts::{self as watch, Kind, RaceEffort, Session, Settings, WatchWorkout};
use crate::workout_library::Sport;

/// intervals.icu's address.
pub const DEFAULT_URL: &str = "https://intervals.icu";
/// How many days ahead workouts are sent, today included.
pub const AHEAD_DAYS: i64 = 7;
const TIMEOUT: Duration = Duration::from_secs(30);
/// intervals.icu sits behind Cloudflare, which turns away some library user agents.
const USER_AGENT: &str = "Mozilla/5.0 (compatible; pulse-api)";

// What to send

/// A commute leg a session is partly or wholly done on (`scheduler.Leg`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Leg {
    /// `to_work` or `home`.
    pub direction: String,
    /// `HH:MM`.
    pub start: String,
    pub minutes: i64,
}

impl Leg {
    fn label(&self) -> &'static str {
        if self.direction == "to_work" { "To work" } else { "Home" }
    }
}

/// A placed session as the planner answers it (`SolveWeekResponse.placements`): what the send reads.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Placement {
    pub session: Session,
    /// 0 for Monday to 6 for Sunday.
    pub day: i64,
    #[serde(default)]
    pub window: String,
    /// `HH:MM`.
    pub start: String,
    /// The minutes in the window; the commute legs add theirs.
    pub minutes: i64,
    #[serde(default)]
    pub indoor: bool,
    #[serde(default)]
    pub legs: Vec<Leg>,
    /// The effort race-pace steps are held to on its day; the race type's usual one when absent.
    #[serde(default)]
    pub race_effort: Option<RaceEffort>,
}

fn minute_of(clock: &str) -> i64 {
    let (h, m) = clock.split_once(':').unwrap_or(("0", "0"));
    h.parse::<i64>().unwrap_or(0) * 60 + m.parse::<i64>().unwrap_or(0)
}

/// One part of a session on the commute (`commute_view.PartView`).
struct PartView<'a> {
    n: usize,
    of: usize,
    minutes: i64,
    leg: Option<&'a Leg>,
    /// "To work", "Home", or the window's name.
    place: String,
}

/// A session's parts in time order, numbered: its legs and its time in a window; empty off the commute.
fn parts(p: &Placement) -> Vec<PartView<'_>> {
    if p.legs.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<(i64, i64, Option<&Leg>)> =
        p.legs.iter().map(|l| (minute_of(&l.start), l.minutes, Some(l))).collect();
    if p.minutes != 0 {
        found.push((minute_of(&p.start), p.minutes, None));
    }
    found.sort_by_key(|f| f.0);
    let of = found.len();
    found
        .into_iter()
        .enumerate()
        .map(|(i, (_, minutes, leg))| PartView {
            n: i + 1,
            of,
            minutes,
            leg,
            place: leg.map_or_else(|| p.window.clone(), |l| l.label().to_owned()),
        })
        .collect()
}

/// One watch workout of a planned session, and the intervals.icu event that carries it.
#[derive(Debug, Clone, PartialEq)]
pub struct Planned {
    pub key: String,
    pub week_start: NaiveDate,
    pub session_id: String,
    pub part: String,
    pub day: NaiveDate,
    pub event: Value,
}

/// A workout's key: `<week_start>/<session_id>`, then `/<part>` for a brick's or a commute's parts.
pub fn key_of(monday: NaiveDate, session_id: &str, part: &str) -> String {
    let base = format!("{}/{session_id}", monday.format("%Y-%m-%d"));
    if part.is_empty() { base } else { format!("{base}/{part}") }
}

/// A session on the commute: one workout per part ("Easy run 1/2: to work", "Easy run 2/2: evening"). A leg is easy
/// throughout; the part in a window is the session at its own length.
fn commute_workouts(settings: &Settings, p: &Placement, effort: &RaceEffort) -> Vec<WatchWorkout> {
    let word = if p.session.sport == Sport::Bike { "Easy ride" } else { "Easy run" };
    let easy = Session { name: word.to_owned(), variant: 0, ..p.session.clone() };
    let mut out = Vec::new();
    for v in parts(p) {
        let session = if v.leg.is_some() { &easy } else { &p.session };
        for mut w in watch::for_session(session, v.minutes, settings, effort, None) {
            w.part = v.leg.map_or_else(|| "window".to_owned(), |l| l.direction.clone());
            w.name = format!("{word} {}/{}: {}", v.n, v.of, v.place.to_lowercase());
            out.push(w);
        }
    }
    out
}

/// A placement's watch workouts, with fuelling in the notes of long sessions: more to drink, and sodium, when `hot`.
pub fn workouts_for(
    settings: &Settings,
    fuel_settings: Option<&nutrition::Settings>,
    p: &Placement,
    effort: &RaceEffort,
    weight_kg: Option<f64>,
    hot: bool,
) -> Vec<WatchWorkout> {
    if !p.legs.is_empty() {
        return commute_workouts(settings, p, effort);
    }
    let fuel: Option<SessionFuelling> = (p.session.sport != Sport::Strength)
        .then(|| nutrition::session_fuelling(p.minutes, weight_kg, fuel_settings, hot));
    watch::for_session(&p.session, p.minutes, settings, effort, fuel.as_ref())
}

/// The intervals.icu event for one workout, on its day at its start time (a commute part's own).
pub fn event(settings: &Settings, w: &WatchWorkout, day: NaiveDate, p: &Placement, external_id: &str) -> Value {
    let leg = p.legs.iter().find(|l| l.direction == w.part);
    let (start, indoor) = match leg {
        Some(l) => (l.start.as_str(), false),
        None => (p.start.as_str(), p.indoor),
    };
    let kinds: BTreeSet<&str> = w
        .flat()
        .map(|s| match s.goal.kind {
            Kind::Power => "power",
            Kind::Pace => "pace",
            Kind::HeartRate => "heart_rate",
            Kind::Open => "open",
        })
        .collect();
    let target = [("power", "POWER"), ("pace", "PACE"), ("heart_rate", "HR")]
        .into_iter()
        .find(|(k, _)| kinds.contains(k))
        .map_or("AUTO", |(_, t)| t);
    let kind = match w.sport {
        Sport::Swim => "Swim",
        Sport::Bike => "Ride",
        _ => "Run",
    };
    json!({
        "category": "WORKOUT",
        "start_date_local": format!("{}T{start}:00", day.format("%Y-%m-%d")),
        "type": kind,
        "name": w.name,
        "description": watch::intervals_text(w, settings),
        "moving_time": w.seconds(),
        "indoor": indoor || w.sport == Sport::Swim,
        "target": target,
        "external_id": external_id,
    })
}

/// A placement's watch workouts in the week starting `week_start`, each with its key and event.
pub fn planned(
    settings: &Settings,
    fuel_settings: Option<&nutrition::Settings>,
    week_start: NaiveDate,
    p: &Placement,
    weight_kg: Option<f64>,
    hot: bool,
) -> Vec<Planned> {
    let day = week_start + TimeDelta::days(p.day);
    let effort = p.race_effort.unwrap_or_default();
    workouts_for(settings, fuel_settings, p, &effort, weight_kg, hot)
        .into_iter()
        .map(|w| {
            let key = key_of(week_start, &p.session.id, &w.part);
            let event = event(settings, &w, day, p, &key);
            Planned { key, week_start, session_id: p.session.id.clone(), part: w.part, day, event }
        })
        .collect()
}

/// The first 32 hex digits of the SHA-256 of `event` as Python's `json.dumps(event, sort_keys=True)` writes it.
pub fn fingerprint(event: &Value) -> String {
    let mut text = String::new();
    python_json(event, &mut text);
    let digest = Sha256::digest(text.as_bytes());
    digest.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// `json.dumps` with its defaults and sorted keys: `", "` and `": "` between items, non-ASCII as `\uXXXX`.
fn python_json(v: &Value, out: &mut String) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => python_string(s, out),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                python_json(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            out.push('{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                python_string(k, out);
                out.push_str(": ");
                python_json(&map[k], out);
            }
            out.push('}');
        }
    }
}

fn python_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            c => {
                let mut units = [0u16; 2];
                for u in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{u:04x}"));
                }
            }
        }
    }
    out.push('"');
}

// What was sent

/// What was sent of one watch workout, or why it couldn't be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    pub key: String,
    pub week_start: NaiveDate,
    pub session_id: String,
    pub part: String,
    pub day: NaiveDate,
    /// intervals.icu's event id; `None` when it was never sent.
    pub event_id: Option<String>,
    pub fingerprint: Option<String>,
    pub sent_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    /// Why the last send or update failed, worded for the user.
    pub error: Option<String>,
    pub failed_at: Option<DateTime<Utc>>,
}

impl Sent {
    /// Sent, and as the plan has it now: a row whose last send or update failed doesn't count.
    pub fn on_calendar(&self) -> bool {
        self.event_id.is_some() && self.error.is_none()
    }

    fn failed(row: Option<&Sent>, p: &Planned, error: &str, now: DateTime<Utc>) -> Sent {
        match row {
            Some(r) => Sent { error: Some(error.to_owned()), failed_at: Some(now), ..r.clone() },
            None => Sent {
                key: p.key.clone(),
                week_start: p.week_start,
                session_id: p.session_id.clone(),
                part: p.part.clone(),
                day: p.day,
                event_id: None,
                fingerprint: None,
                sent_at: None,
                updated_at: None,
                error: Some(error.to_owned()),
                failed_at: Some(now),
            },
        }
    }
}

/// Where the send keeps what it sent ([`repo`] in the database; the tests keep it in memory).
pub trait Rows: Send {
    fn save(&mut self, row: &Sent) -> impl Future<Output = Result<(), StoreFailed>> + Send;
    fn forget(&mut self, key: &str) -> impl Future<Output = Result<(), StoreFailed>> + Send;
}

/// The database refused to keep what was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the database refused the query or could not be reached")]
pub struct StoreFailed;

// intervals.icu

/// A failed call, worded for the user. Never carries the key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct SendError {
    pub message: String,
    /// A stable code for the job's status: `intervals_key_rejected`, `intervals_unavailable`, `intervals_rate_limited`,
    /// `intervals_refused`, `intervals_unexpected_reply`.
    pub code: &'static str,
    /// Every later call would hit it too (the key refused, intervals.icu unreachable): the send stops.
    pub stop: bool,
}

impl SendError {
    fn new(code: &'static str, message: &str, stop: bool) -> Self {
        SendError { message: message.to_owned(), code, stop }
    }

    fn unreachable() -> Self {
        SendError::new("intervals_unavailable", "Couldn't reach intervals.icu. The next send tries again.", true)
    }

    fn unexpected() -> Self {
        SendError::new("intervals_unexpected_reply", "intervals.icu sent something unexpected back.", false)
    }

    /// The failure for an HTTP status of 400 or more (other than 404).
    pub fn from_status(status: u16) -> Self {
        match status {
            401 | 403 => SendError::new(
                "intervals_key_rejected",
                "intervals.icu refused the API key. Check it in Settings.",
                true,
            ),
            429 => SendError::new(
                "intervals_rate_limited",
                "intervals.icu asked to slow down (429). The next send tries again.",
                false,
            ),
            s if s >= 500 => SendError {
                message: format!("intervals.icu is not answering properly ({s}). The next send tries again."),
                code: "intervals_unavailable",
                stop: false,
            },
            s => SendError {
                message: format!("intervals.icu turned the workout down ({s})."),
                code: "intervals_refused",
                stop: false,
            },
        }
    }
}

/// How a call to the calendar went wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    /// The event is gone from the calendar (the user deleted it there).
    NotFound,
    Failed(SendError),
}

/// Planned workouts on the user's calendar.
pub trait Calendar: Send {
    fn create(&mut self, event: &Value) -> impl Future<Output = Result<String, CallError>> + Send;
    fn update(&mut self, event_id: &str, event: &Value) -> impl Future<Output = Result<(), CallError>> + Send;
    fn delete(&mut self, event_id: &str) -> impl Future<Output = Result<(), CallError>> + Send;
}

/// An HTTP verb the calendar uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    Post,
    Put,
    Delete,
}

impl Verb {
    pub fn as_str(self) -> &'static str {
        match self {
            Verb::Post => "POST",
            Verb::Put => "PUT",
            Verb::Delete => "DELETE",
        }
    }
}

/// One call to intervals.icu's API; the tests answer it in memory.
pub trait Http: Send + Sync {
    /// The status and body, or `Err` when intervals.icu couldn't be reached.
    fn request(
        &self,
        verb: Verb,
        url: String,
        body: Option<String>,
    ) -> impl Future<Output = Result<(u16, Vec<u8>), ()>> + Send;
}

/// intervals.icu over HTTPS with a user's API key: basic auth with the user `API_KEY`.
pub struct Reqwest {
    client: reqwest::Client,
    key: String,
}

impl Reqwest {
    pub fn new(client: reqwest::Client, key: String) -> Self {
        Reqwest { client, key }
    }
}

impl std::fmt::Debug for Reqwest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Reqwest(...)")
    }
}

impl Http for Reqwest {
    async fn request(&self, verb: Verb, url: String, body: Option<String>) -> Result<(u16, Vec<u8>), ()> {
        let method = match verb {
            Verb::Post => reqwest::Method::POST,
            Verb::Put => reqwest::Method::PUT,
            Verb::Delete => reqwest::Method::DELETE,
        };
        let mut request = self
            .client
            .request(method, url)
            .basic_auth("API_KEY", Some(&self.key))
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .timeout(TIMEOUT);
        if let Some(body) = body {
            request = request.header(reqwest::header::CONTENT_TYPE, "application/json").body(body);
        }
        let response = request.send().await.map_err(|_| ())?;
        let status = response.status().as_u16();
        let bytes = response.bytes().await.map_err(|_| ())?;
        Ok((status, bytes.to_vec()))
    }
}

/// intervals.icu's events of the key's own athlete (athlete `0`).
pub struct IntervalsIcu<H> {
    http: H,
    events: String,
}

impl<H: Http> IntervalsIcu<H> {
    pub fn new(base_url: &str, http: H) -> Self {
        IntervalsIcu { http, events: format!("{}/api/v1/athlete/0/events", base_url.trim_end_matches('/')) }
    }

    async fn call(&self, verb: Verb, url: String, event: Option<&Value>) -> Result<Vec<u8>, CallError> {
        let body = event.map(Value::to_string);
        let (status, bytes) =
            self.http.request(verb, url, body).await.map_err(|()| CallError::Failed(SendError::unreachable()))?;
        match status {
            404 => Err(CallError::NotFound),
            s if s >= 400 => Err(CallError::Failed(SendError::from_status(s))),
            _ => Ok(bytes),
        }
    }
}

impl<H: Http> Calendar for IntervalsIcu<H> {
    async fn create(&mut self, event: &Value) -> Result<String, CallError> {
        let bytes = self.call(Verb::Post, format!("{}?upsertOnUid=false", self.events), Some(event)).await?;
        let reply: Value = serde_json::from_slice(&bytes).map_err(|_| CallError::Failed(SendError::unexpected()))?;
        match reply.get("id") {
            Some(Value::Number(n)) => Ok(n.to_string()),
            Some(Value::String(s)) => Ok(s.clone()),
            _ => Err(CallError::Failed(SendError::unexpected())),
        }
    }

    async fn update(&mut self, event_id: &str, event: &Value) -> Result<(), CallError> {
        self.call(Verb::Put, format!("{}/{event_id}", self.events), Some(event)).await.map(drop)
    }

    async fn delete(&mut self, event_id: &str) -> Result<(), CallError> {
        self.call(Verb::Delete, format!("{}/{event_id}", self.events), None).await.map(drop)
    }
}

// The send

/// What a send changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub created: i64,
    pub updated: i64,
    pub removed: i64,
    pub unchanged: i64,
}

/// The summary Settings shows of the last daily send: when, how many workouts the next 7 days hold and how many of them
/// intervals.icu holds as planned, the first failure's message, and the days it covered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LastSend {
    pub at: DateTime<Utc>,
    pub workouts: i64,
    pub sent: i64,
    pub error: Option<String>,
    pub first: NaiveDate,
    pub last: NaiveDate,
}

/// What a send did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub counts: Counts,
    /// The send's first failure; the rest of the send went on unless it stopped it.
    pub failure: Option<SendError>,
    /// The summary of a daily send; `None` after a "Send now".
    pub last_send: Option<LastSend>,
    /// Every row afterwards, by key.
    pub rows: BTreeMap<String, Sent>,
}

fn monday_of(d: NaiveDate) -> NaiveDate {
    use chrono::Datelike;
    d - TimeDelta::days(i64::from(d.weekday().num_days_from_monday()))
}

/// The Mondays of the weeks from `first` to `last`.
fn weeks(first: NaiveDate, last: NaiveDate) -> BTreeSet<NaiveDate> {
    let (a, b) = (monday_of(first), monday_of(last));
    let n = (b - a).num_days() / 7;
    (0..=n).map(|i| a + TimeDelta::days(7 * i)).collect()
}

/// Brings the calendar in line with the plan: the next 7 days from `today`, and any later workout already sent.
///
/// `before` is what was sent, in the order kept; `all` every watch workout of the solved weeks from `today`'s week on
/// (the send reads the ones in the weeks it asks for, from `today` on). `only` sends just those sessions ("Send now",
/// by [`key_of`] without a part), wherever they are in the plan. Each row is kept in `rows` as soon as it changes.
pub async fn send<R: Rows, C: Calendar>(
    rows: &mut R,
    calendar: &mut C,
    before: Vec<Sent>,
    all: &[Planned],
    today: NaiveDate,
    now: DateTime<Utc>,
    only: Option<&BTreeSet<String>>,
) -> Result<Report, StoreFailed> {
    let mut current: BTreeMap<String, Sent> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();
    for s in before {
        if !current.contains_key(&s.key) {
            order.push(s.key.clone());
        }
        current.insert(s.key.clone(), s);
    }
    let before = current.clone();
    let window_end = today + TimeDelta::days(AHEAD_DAYS - 1);
    let plan_for = |mondays: &BTreeSet<NaiveDate>| -> BTreeMap<String, &Planned> {
        all.iter().filter(|p| mondays.contains(&p.week_start) && p.day >= today).map(|p| (p.key.clone(), p)).collect()
    };
    let (plan, wanted, gone): (BTreeMap<String, &Planned>, Vec<&Planned>, Vec<Sent>) = match only {
        Some(only) => {
            let mondays = only
                .iter()
                .filter_map(|k| k.split('/').next().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()))
                .collect();
            let plan = plan_for(&mondays);
            let wanted =
                plan.values().copied().filter(|p| only.contains(&key_of(p.week_start, &p.session_id, ""))).collect();
            (plan, wanted, Vec::new())
        }
        None => {
            // Sessions sent earlier (by Send now, or before a move) are kept up to date wherever they are now.
            let mut mondays = weeks(today, window_end);
            mondays.extend(before.values().filter(|s| s.event_id.is_some() && s.day >= today).map(|s| s.week_start));
            let plan = plan_for(&mondays);
            let wanted = plan
                .values()
                .copied()
                .filter(|p| p.day <= window_end || before.get(&p.key).is_some_and(|s| s.event_id.is_some()))
                .collect();
            let gone = order
                .iter()
                .filter_map(|k| before.get(k))
                .filter(|s| s.event_id.is_some() && !plan.contains_key(&s.key) && s.day >= today)
                .cloned()
                .collect();
            (plan, wanted, gone)
        }
    };

    let mut counts = Counts::default();
    let mut failure: Option<SendError> = None;
    // Once set, nothing more is sent: every later call would fail too.
    let mut stopped: Option<SendError> = None;

    for s in gone {
        match calendar.delete(s.event_id.as_deref().unwrap_or_default()).await {
            Ok(()) | Err(CallError::NotFound) => {}
            Err(CallError::Failed(e)) => {
                failure.get_or_insert_with(|| e.clone());
                if e.stop {
                    stopped = Some(e);
                    break;
                }
                continue; // kept, so the next send removes it
            }
        }
        rows.forget(&s.key).await?;
        current.remove(&s.key);
        counts.removed += 1;
    }

    let mut wanted = wanted;
    wanted.sort_by(|a, b| (a.day, &a.key).cmp(&(b.day, &b.key)));
    for p in wanted {
        let row = before.get(&p.key);
        let fp = fingerprint(&p.event);
        if let Some(r) = row
            && r.event_id.is_some()
            && r.fingerprint.as_deref() == Some(fp.as_str())
            && only.is_none()
        {
            // Already on the calendar as planned: nothing to send, so nothing that could fail.
            counts.unchanged += 1;
            if r.error.is_some() {
                let cleared = Sent { error: None, failed_at: None, ..r.clone() };
                rows.save(&cleared).await?;
                current.insert(cleared.key.clone(), cleared);
            }
            continue;
        }
        if let Some(e) = &stopped {
            let failed = Sent::failed(row, p, &e.message, now);
            rows.save(&failed).await?;
            current.insert(failed.key.clone(), failed);
            continue;
        }
        let sent_id = row.and_then(|r| r.event_id.clone());
        let attempt = match &sent_id {
            Some(id) => match calendar.update(id, &p.event).await {
                Ok(()) => Ok((id.clone(), true)),
                Err(CallError::NotFound) => calendar.create(&p.event).await.map(|id| (id, false)),
                Err(e) => Err(e),
            },
            None => calendar.create(&p.event).await.map(|id| (id, false)),
        };
        let (event_id, updated) = match attempt {
            Ok(done) => done,
            Err(err) => {
                let e = match err {
                    CallError::Failed(e) => e,
                    // A create answered 404: intervals.icu turned it down.
                    CallError::NotFound => SendError::from_status(404),
                };
                failure.get_or_insert_with(|| e.clone());
                let failed = Sent::failed(row, p, &e.message, now);
                if e.stop {
                    stopped = Some(e);
                }
                rows.save(&failed).await?;
                current.insert(failed.key.clone(), failed);
                continue;
            }
        };
        if updated {
            counts.updated += 1;
        } else {
            counts.created += 1;
        }
        let first = match row {
            Some(r) if r.event_id.is_some() && updated => r.sent_at,
            _ => Some(now),
        };
        let saved = Sent {
            key: p.key.clone(),
            week_start: p.week_start,
            session_id: p.session_id.clone(),
            part: p.part.clone(),
            day: p.day,
            event_id: Some(event_id),
            fingerprint: Some(fp),
            sent_at: first,
            updated_at: updated.then_some(now),
            error: None,
            failed_at: None,
        };
        rows.save(&saved).await?;
        current.insert(saved.key.clone(), saved);
    }

    // "Last send" counts what intervals.icu holds as planned, not what the plan wanted to send.
    let last_send = only.is_none().then(|| {
        let in_window: Vec<&&Planned> = plan.values().filter(|p| p.day <= window_end).collect();
        LastSend {
            at: now,
            workouts: in_window.len() as i64,
            sent: in_window.iter().filter(|p| current.get(&p.key).is_some_and(Sent::on_calendar)).count() as i64,
            error: failure.as_ref().map(|f| f.message.clone()),
            first: today,
            last: window_end,
        }
    });
    Ok(Report { counts, failure, last_send, rows: current })
}

/// What [`withdraw`] did: workouts removed from intervals.icu, and those it couldn't remove, with why.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Withdrawn {
    pub removed: i64,
    pub left: i64,
    pub error: Option<String>,
}

/// Removes from intervals.icu (and so the watch) every workout sent for `today` on. Past days stay: they are the record
/// of what was planned. A workout that couldn't be removed is kept, so a later send can update it. `calendar` is the
/// user's calendar, or why it can't be reached (no key saved, or the key can't be read).
pub async fn withdraw<R: Rows, C: Calendar>(
    rows: &mut R,
    calendar: Result<C, String>,
    before: Vec<Sent>,
    today: NaiveDate,
) -> Result<Withdrawn, StoreFailed> {
    let mut left: Vec<Sent> = Vec::new();
    for s in before.into_iter().filter(|s| s.day >= today) {
        if s.event_id.is_none() {
            rows.forget(&s.key).await?; // a send that failed: nothing on the calendar
        } else {
            left.push(s);
        }
    }
    if left.is_empty() {
        return Ok(Withdrawn::default());
    }
    let total = left.len() as i64;
    let mut calendar = match calendar {
        Ok(c) => c,
        Err(error) => return Ok(Withdrawn { removed: 0, left: total, error: Some(error) }),
    };
    left.sort_by(|a, b| (a.day, &a.key).cmp(&(b.day, &b.key)));
    let (mut removed, mut error) = (0, None::<String>);
    for s in left {
        match calendar.delete(s.event_id.as_deref().unwrap_or_default()).await {
            Ok(()) | Err(CallError::NotFound) => {}
            Err(CallError::Failed(e)) => {
                error.get_or_insert_with(|| e.message.clone());
                if e.stop {
                    break;
                }
                continue;
            }
        }
        rows.forget(&s.key).await?;
        removed += 1;
    }
    Ok(Withdrawn { removed, left: total - removed, error })
}

fn first_sentence(error: &str) -> &str {
    error.split(". ").next().unwrap_or_default().trim_end_matches('.')
}

/// The sentence about the workouts already sent after a disconnect, or `None` when there were none.
pub fn withdrawn_text(done: &Withdrawn) -> Option<String> {
    if done.left != 0 {
        let n = done.left;
        let reason = done.error.as_deref().map(|e| format!(": {}", first_sentence(e))).unwrap_or_default();
        let s = if n != 1 { "s" } else { "" };
        return Some(format!(
            "{n} workout{s} sent to intervals.icu couldn't be removed{reason}. Delete them on the intervals.icu calendar."
        ));
    }
    if done.removed != 0 {
        let n = done.removed;
        let were = if n != 1 { "workouts sent to intervals.icu were" } else { "workout sent to intervals.icu was" };
        return Some(format!("The {n} {were} removed from its calendar and your watch."));
    }
    None
}
