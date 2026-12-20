//! The client for Garmin's Personal API: the key exchanged for a bearer token, the activity list, each activity's FIT
//! file and the daily metrics (HRV, sleep with its stages and timeline, resting heart rate, body battery, stress,
//! steps, SpO2 and VO2 max) and heart rate zones. It reads what tri-planner's `garmin.py` reads, with one key per user
//! (`docs/pulse/data-sources.md`, "Garmin").
//!
//! - **The key** is a user's secret ([`crate::user_secrets::reveal`]); the client takes it as a [`Secret`] and never
//!   logs it, stores it or puts it in an error.
//! - **The bearer token** the key is exchanged for (valid 24 hours) is kept in memory only, per key, and reused until
//!   an hour before it expires ([`Garmin::connect`]).
//! - **Errors** ([`GarminError`]) carry a status code at most, never a response's text, and map to the stable codes
//!   the job status endpoints show ([`GarminError::code`]).
//! - **Missing data** is not an error: a metric the user's watch doesn't record comes back empty or as a 400 or 404
//!   from Garmin, and is simply absent; an activity entered by hand has no FIT file.
//!
//! Garmin publishes no rate limits, so the client stays modest, like tri-planner: activities are listed 50 at a time
//! (at most 40 pages), daily data is asked for 14 days at a time, and SpO2 only for days no summary gave it.

pub mod handlers;
pub mod notify;
pub mod parse;
pub mod store;
pub mod sync;
pub mod zones;

use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Read};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{Days, NaiveDate};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::jobs::JobError;
use crate::secret_box::Secret;

pub use parse::{Activity, ActivityStart, DailyMetrics, HeartRateZones, Sport, ZoneSport};

/// The Personal API's address (`PULSE_GARMIN_URL` changes it, for tests).
pub const DEFAULT_URL: &str = "https://personal.connectapi.garmin.com";
/// How long one request to Garmin may take, a FIT download included.
pub const TIMEOUT: Duration = Duration::from_secs(30);
/// Activities asked for per page.
pub const PAGE_SIZE: u32 = 50;
/// The most pages of activities one listing reads.
pub const MAX_PAGES: u32 = 40;
/// Days of daily data asked for per request.
pub const CHUNK_DAYS: u64 = 14;
/// A cached bearer token is replaced once it has less than this left, in seconds.
pub const REFRESH_WINDOW_S: i64 = 60 * 60;

const TOKEN_PATH: &str = "/personalapitoken-service/personal-api/personal-api-key/token";

/// Why a call to Garmin failed. No variant carries the key, the token or anything Garmin sent back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum GarminError {
    /// Garmin refused the key (401 or 403) and the key says it has expired.
    #[error("Garmin refused the key: it has expired")]
    KeyExpired,
    /// Garmin refused the key or the token (401 or 403): not registered, revoked or mistyped.
    #[error("Garmin refused the key ({status})")]
    KeyRejected { status: u16 },
    /// Garmin asked to slow down (429).
    #[error("Garmin asked to slow down (429)")]
    RateLimited,
    /// Garmin failed (5xx).
    #[error("Garmin is not answering properly ({status})")]
    Unavailable { status: u16 },
    /// Garmin turned the request down (another 4xx).
    #[error("Garmin turned the request down ({status})")]
    Refused { status: u16 },
    /// Garmin couldn't be reached, or didn't answer in time.
    #[error("Garmin could not be reached")]
    Unreachable,
    /// Garmin answered with something the client can't read (not JSON, a token without an expiry).
    #[error("Garmin sent something unexpected")]
    Unexpected,
}

impl GarminError {
    /// The stable snake_case code the job status endpoints show.
    pub const fn code(self) -> &'static str {
        match self {
            GarminError::KeyExpired => "key_expired",
            GarminError::KeyRejected { .. } => "key_rejected",
            GarminError::RateLimited => "rate_limited",
            GarminError::Unavailable { .. } => "service_unavailable",
            GarminError::Refused { .. } => "request_refused",
            GarminError::Unreachable => "unreachable",
            GarminError::Unexpected => "unexpected_response",
        }
    }

    fn from_status(status: u16) -> Self {
        match status {
            401 | 403 => GarminError::KeyRejected { status },
            429 => GarminError::RateLimited,
            500.. => GarminError::Unavailable { status },
            _ => GarminError::Refused { status },
        }
    }

    /// Whether Garmin only has nothing for this request (400 or 404): a metric the watch doesn't record, an activity
    /// with no file.
    fn is_missing(self) -> bool {
        matches!(self, GarminError::Refused { status: 400 | 404 })
    }
}

impl From<GarminError> for JobError {
    fn from(err: GarminError) -> Self {
        JobError::new(err.code())
    }
}

/// A bearer token and when it expires, in Unix seconds. Its `Debug` hides the token.
#[derive(Clone)]
struct BearerToken {
    access: Secret,
    expires_at: i64,
}

/// The Personal API: an HTTP client and the bearer tokens it was given, in memory, per key. Cloning it shares both.
#[derive(Clone)]
pub struct Garmin {
    http: reqwest::Client,
    base_url: Arc<str>,
    tokens: Arc<Mutex<HashMap<[u8; 32], BearerToken>>>,
}

impl std::fmt::Debug for Garmin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Garmin").field("base_url", &self.base_url).finish_non_exhaustive()
    }
}

impl Garmin {
    /// A client for the Personal API at `base_url` (normally [`DEFAULT_URL`]). Fails only when the HTTP client can't
    /// be built.
    pub fn new(base_url: &str) -> Result<Self, reqwest::Error> {
        let http = reqwest::Client::builder().timeout(TIMEOUT).build()?;
        Ok(Garmin {
            http,
            base_url: Arc::from(base_url.trim_end_matches('/')),
            tokens: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    /// The base URL requests go to.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// A session for `key`: its cached bearer token while it has more than [`REFRESH_WINDOW_S`] left, otherwise a new
    /// one from Garmin.
    pub async fn connect(&self, key: &Secret) -> Result<Session, GarminError> {
        self.connect_at(key, chrono::Utc::now().timestamp()).await
    }

    /// [`Garmin::connect`] at `now` (Unix seconds), so tests can move the clock.
    pub async fn connect_at(&self, key: &Secret, now: i64) -> Result<Session, GarminError> {
        let fingerprint = self.fingerprint(key);
        let cached = self.tokens.lock().expect("the token cache lock").get(&fingerprint).cloned();
        let token = match cached {
            Some(token) if token.expires_at - now > REFRESH_WINDOW_S => token,
            _ => {
                let token = self.exchange(key, now).await?;
                let mut tokens = self.tokens.lock().expect("the token cache lock");
                tokens.retain(|_, t| t.expires_at > now);
                tokens.insert(fingerprint, token.clone());
                token
            }
        };
        Ok(Session { http: self.http.clone(), base_url: self.base_url.clone(), token: token.access })
    }

    /// Forgets the bearer token of `key`, after the key is replaced or disconnected.
    pub fn forget(&self, key: &Secret) {
        let fingerprint = self.fingerprint(key);
        self.tokens.lock().expect("the token cache lock").remove(&fingerprint);
    }

    /// Exchanges the key for a bearer token.
    async fn exchange(&self, key: &Secret, now: i64) -> Result<BearerToken, GarminError> {
        let response = self
            .http
            .post(format!("{}{TOKEN_PATH}", self.base_url))
            .header(reqwest::header::ACCEPT, "*/*")
            .header(reqwest::header::AUTHORIZATION, format!("ApiKey {}", key.expose()))
            .send()
            .await
            .map_err(|_| GarminError::Unreachable)?;
        let status = response.status().as_u16();
        if !response.status().is_success() {
            let err = GarminError::from_status(status);
            if matches!(err, GarminError::KeyRejected { .. }) && key_expires_at(key).is_some_and(|at| at <= now * 1000)
            {
                return Err(GarminError::KeyExpired);
            }
            return Err(err);
        }
        let body = response.text().await.map_err(|_| GarminError::Unreachable)?;
        let access = body.trim();
        let expires_at = jwt_expiry(access).ok_or(GarminError::Unexpected)?;
        Ok(BearerToken { access: Secret::new(access), expires_at })
    }

    /// The cache key of a key's token: the SHA-256 of the base URL and the key, so the key itself is never held.
    fn fingerprint(&self, key: &Secret) -> [u8; 32] {
        let mut hash = Sha256::new();
        hash.update(self.base_url.as_bytes());
        hash.update([0]);
        hash.update(key.expose().as_bytes());
        hash.finalize().into()
    }
}

/// When a key that is a JWT expires, in Unix milliseconds (from its `exp` claim, unverified). `None` for a key that
/// isn't a JWT or carries no expiry. The sync warns 14 days before.
pub fn key_expires_at(key: &Secret) -> Option<i64> {
    jwt_expiry(key.expose().trim()).and_then(|s| s.checked_mul(1000))
}

/// The `exp` claim of a JWT, in Unix seconds, without verifying its signature.
fn jwt_expiry(token: &str) -> Option<i64> {
    use base64::Engine;
    let parts: Vec<&str> = token.split('.').collect();
    let [_, payload, _] = parts.as_slice() else { return None };
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    let claims: Value = serde_json::from_slice(&bytes).ok()?;
    let exp = claims.get("exp")?.as_f64()?;
    exp.is_finite().then_some(exp.floor() as i64)
}

/// One user's connection to the Personal API, with a bearer token. Its `Debug` hides the token.
pub struct Session {
    http: reqwest::Client,
    base_url: Arc<str>,
    token: Secret,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session").field("base_url", &self.base_url).finish_non_exhaustive()
    }
}

impl Session {
    /// Every activity started from `start` to `end` (inclusive local dates), [`PAGE_SIZE`] at a time, at most
    /// [`MAX_PAGES`] pages. A row Garmin sends without an id, a start or a duration is left out.
    pub async fn activities(&self, start: NaiveDate, end: NaiveDate) -> Result<Vec<Activity>, GarminError> {
        let mut found = Vec::new();
        for page in 0..MAX_PAGES {
            let rows = self.activity_rows(page * PAGE_SIZE, PAGE_SIZE, start, end).await?;
            let full = rows.len() >= PAGE_SIZE as usize;
            found.extend(rows.iter().filter_map(parse::activity));
            if !full {
                break;
            }
        }
        Ok(found)
    }

    /// One page of the activity list, as Garmin sent it.
    pub async fn activity_rows(
        &self,
        offset: u32,
        limit: u32,
        start: NaiveDate,
        end: NaiveDate,
    ) -> Result<Vec<Map<String, Value>>, GarminError> {
        let path = format!(
            "/activitylist-service/activities/search/activities?start={offset}&limit={limit}&startDate={start}&endDate={end}"
        );
        let payload = self.get_json(&path).await?;
        Ok(parse::rows(payload.as_ref(), &["activities", "activityList"]).into_iter().cloned().collect())
    }

    /// The activity's FIT file, taken out of the ZIP Garmin sends it in. `None` when the activity has no file (one
    /// entered by hand: Garmin answers 400 or 404, or sends nothing).
    pub async fn fit_file(&self, garmin_id: i64) -> Result<Option<Vec<u8>>, GarminError> {
        if garmin_id <= 0 {
            return Ok(None);
        }
        let path = format!("/download-service/files/activity/{garmin_id}");
        let accept = "application/zip, application/x-zip-compressed, application/octet-stream";
        match self.get(&path, accept).await {
            Ok(content) if content.is_empty() => Ok(None),
            Ok(content) => Ok(Some(fit_from_download(content))),
            Err(err) if err.is_missing() => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// The daily metrics from `start` to `end` (inclusive), by day: HRV, sleep and its stages and score, resting heart
    /// rate, body battery, stress, steps, SpO2 and VO2 max. Asked for [`CHUNK_DAYS`] at a time; a metric the watch
    /// doesn't record stays `None`. A day with a night's sleep also gets that night's detail, one request a night: the
    /// stage timeline, the lowest heart rate during sleep, the breathing rate and the wake count. Later sources fill or replace earlier ones for the same day, as tri-planner saves
    /// them.
    pub async fn daily_metrics(
        &self,
        start: NaiveDate,
        end: NaiveDate,
    ) -> Result<BTreeMap<NaiveDate, DailyMetrics>, GarminError> {
        let mut days: BTreeMap<NaiveDate, DailyMetrics> = BTreeMap::new();
        let mut add = |found: Vec<DailyMetrics>| {
            for metrics in found {
                days.entry(metrics.date).or_insert_with(|| DailyMetrics::empty(metrics.date)).merge(&metrics);
            }
        };
        for (a, b) in chunks(start, end) {
            add(parse::hrv(self.get_json(&format!("/hrv-service/hrv/daily/{a}/{b}")).await?.as_ref()));
            add(parse::sleep(
                self.get_json(&format!("/sleep-service/sleep/dailySleepSummariesByDate?startDate={a}&endDate={b}"))
                    .await?
                    .as_ref(),
            ));
            add(parse::daily_summaries(
                self.get_json(&format!("/usersummary-service/v2/dailysummaries?startDate={a}&endDate={b}"))
                    .await?
                    .as_ref(),
            ));
            add(parse::body_battery(
                self.get_json(&format!(
                    "/wellness-service/wellness/bodyBattery/reports/daily?startDate={a}&endDate={b}"
                ))
                .await?
                .as_ref(),
            ));
            add(parse::stress(
                self.optional_json(&format!("/usersummary-service/stats/stress/daily/{a}/{b}")).await?.as_ref(),
            ));
            add(parse::steps(
                self.optional_json(&format!("/usersummary-service/stats/steps/daily/{a}/{b}")).await?.as_ref(),
            ));
            add(parse::vo2_max(
                self.optional_json(&format!("/metrics-service/metrics/maxmet/daily/{a}/{b}")).await?.as_ref(),
            ));
        }
        let mut day = start;
        while day <= end {
            if days.get(&day).is_some_and(|m| m.sleep_seconds.is_some()) {
                let payload = self.optional_json(&format!("/sleep-service/sleep/dailySleepData?date={day}")).await?;
                if let Some(night) = parse::sleep_night(day, payload.as_ref()) {
                    days.entry(night.date).or_insert_with(|| DailyMetrics::empty(night.date)).merge(&night);
                }
            }
            if days.get(&day).is_none_or(|m| m.spo2_avg.is_none()) {
                let payload =
                    self.optional_json(&format!("/wellness-service/wellness/daily/spo2acclimation/{day}")).await?;
                if let Some(value) = parse::spo2(payload.as_ref()) {
                    let entry = days.entry(day).or_insert_with(|| DailyMetrics::empty(day));
                    entry.spo2_avg = Some(value);
                }
            }
            let Some(next) = day.checked_add_days(Days::new(1)) else { break };
            day = next;
        }
        Ok(days)
    }

    /// The user's heart rate zones by sport (default, run, bike, swim), for training load. Empty when Garmin has none.
    pub async fn heart_rate_zones(&self) -> Result<BTreeMap<ZoneSport, HeartRateZones>, GarminError> {
        Ok(parse::heart_rate_zones(self.optional_json("/biometric-service/heartRateZones/v2").await?.as_ref()))
    }

    /// A GET whose answer is JSON, or `None` when Garmin sent nothing.
    async fn get_json(&self, path: &str) -> Result<Option<Value>, GarminError> {
        let content = self.get(path, "application/json").await?;
        if content.is_empty() {
            return Ok(None);
        }
        serde_json::from_slice(&content).map(Some).map_err(|_| GarminError::Unexpected)
    }

    /// [`Session::get_json`] for a metric the watch may not record: `None` when Garmin has nothing for it (400, 404)
    /// or doesn't send JSON for it.
    async fn optional_json(&self, path: &str) -> Result<Option<Value>, GarminError> {
        match self.get_json(path).await {
            Err(err) if err.is_missing() || err == GarminError::Unexpected => Ok(None),
            other => other,
        }
    }

    async fn get(&self, path: &str, accept: &str) -> Result<Vec<u8>, GarminError> {
        let response = self
            .http
            .get(format!("{}{path}", self.base_url))
            .header(reqwest::header::ACCEPT, accept)
            .header(reqwest::header::AUTHORIZATION, format!("Bearer {}", self.token.expose()))
            .send()
            .await
            .map_err(|_| GarminError::Unreachable)?;
        if !response.status().is_success() {
            return Err(GarminError::from_status(response.status().as_u16()));
        }
        let content = response.bytes().await.map_err(|_| GarminError::Unreachable)?;
        Ok(content.to_vec())
    }
}

/// The FIT file inside the ZIP Garmin sends an activity's original file in: its first entry ending in `.fit`. Content
/// that isn't a ZIP, or a ZIP with no FIT file, is returned as it came.
pub fn fit_from_download(content: Vec<u8>) -> Vec<u8> {
    let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(&content)) else { return content };
    for index in 0..archive.len() {
        let Ok(mut entry) = archive.by_index(index) else { continue };
        if !entry.name().is_ok_and(|name| name.to_lowercase().ends_with(".fit")) {
            continue;
        }
        let mut fit = Vec::new();
        if entry.read_to_end(&mut fit).is_ok() {
            return fit;
        }
    }
    content
}

/// `start` to `end` in inclusive runs of [`CHUNK_DAYS`] days.
fn chunks(start: NaiveDate, end: NaiveDate) -> Vec<(NaiveDate, NaiveDate)> {
    let mut found = Vec::new();
    let mut a = start;
    while a <= end {
        let b = a.checked_add_days(Days::new(CHUNK_DAYS - 1)).map_or(end, |b| b.min(end));
        found.push((a, b));
        let Some(next) = b.checked_add_days(Days::new(1)) else { break };
        a = next;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    #[test]
    fn chunks_cover_the_range_in_fourteen_day_runs() {
        assert_eq!(
            chunks(date("2027-01-01"), date("2027-01-30")),
            vec![
                (date("2027-01-01"), date("2027-01-14")),
                (date("2027-01-15"), date("2027-01-28")),
                (date("2027-01-29"), date("2027-01-30")),
            ]
        );
        assert_eq!(chunks(date("2027-01-01"), date("2027-01-01")), vec![(date("2027-01-01"), date("2027-01-01"))]);
        assert!(chunks(date("2027-01-02"), date("2027-01-01")).is_empty());
    }

    #[test]
    fn statuses_map_to_errors_and_codes() {
        assert_eq!(GarminError::from_status(401), GarminError::KeyRejected { status: 401 });
        assert_eq!(GarminError::from_status(403), GarminError::KeyRejected { status: 403 });
        assert_eq!(GarminError::from_status(429), GarminError::RateLimited);
        assert_eq!(GarminError::from_status(503), GarminError::Unavailable { status: 503 });
        assert_eq!(GarminError::from_status(404), GarminError::Refused { status: 404 });
        assert!(GarminError::from_status(404).is_missing() && GarminError::from_status(400).is_missing());
        assert!(!GarminError::from_status(409).is_missing());
        assert_eq!(JobError::from(GarminError::KeyExpired).code, "key_expired");
        assert_eq!(JobError::from(GarminError::Unreachable).code, "unreachable");
    }

    #[test]
    fn reads_the_expiry_of_a_key_that_is_a_jwt() {
        use base64::Engine;
        let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(br#"{"exp":1800000000}"#);
        let key = Secret::new(format!("invented.{payload}.signature"));
        assert_eq!(key_expires_at(&key), Some(1_800_000_000_000));
        assert_eq!(key_expires_at(&Secret::new("invented-key-without-dots")), None);
        assert_eq!(key_expires_at(&Secret::new("a.bm90IGpzb24.c")), None);
    }

    #[test]
    fn debug_hides_the_token() {
        let session = Session {
            http: reqwest::Client::new(),
            base_url: Arc::from("http://garmin.invalid"),
            token: Secret::new("invented-bearer-token"),
        };
        assert!(!format!("{session:?}").contains("invented-bearer-token"));
    }
}
