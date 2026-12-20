//! A stand-in for Garmin's Personal API on a local port, for the Garmin sync tests: the token exchange, the activity
//! list (filtered by date and paged), FIT downloads in a ZIP, and two daily metrics (HRV and sleep, with each night's
//! timeline, lowest heart rate and breathing rate); every other daily endpoint answers with no data. Every key, token, activity and metric is invented.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{StatusCode, Uri};
use base64::Engine;
use pulse_api::app::{AppState, router};
use pulse_api::garmin::Garmin;
use pulse_api::secret_box::ServerKey;
use serde_json::{Value, json};
use sqlx::AnyPool;

/// The server key the Garmin tests encrypt keys with. Invented.
pub fn server_key() -> ServerKey {
    ServerKey::from_bytes([7; 32])
}

/// An unsigned JWT expiring at `exp` (Unix seconds), like the keys and tokens Garmin issues. Invented.
pub fn jwt(exp: i64, subject: &str) -> String {
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    format!(
        "{}.{}.{}",
        b64.encode(br#"{"alg":"none"}"#),
        b64.encode(json!({ "exp": exp, "sub": subject }).to_string()),
        b64.encode(b"invented-signature")
    )
}

/// What the fake serves, and what it was asked.
#[derive(Default)]
pub struct FakeGarmin {
    /// Every request, as `path?query`.
    pub seen: Vec<String>,
    /// The token exchange's status when it refuses the key (401), `None` to issue tokens.
    pub refuse_key: Option<u16>,
    /// The activity list, as Garmin sends its rows.
    pub activities: Vec<Value>,
    /// FIT downloads by Garmin id: the status and the body (a ZIP holding the file). Missing ids answer 404.
    pub downloads: HashMap<i64, (u16, Vec<u8>)>,
    /// Last night's HRV by date.
    pub hrv: BTreeMap<String, f64>,
    /// Sleep seconds by date.
    pub sleep: BTreeMap<String, i64>,
    /// The heart rate zones answer, `None` to answer 404.
    pub heart_rate_zones: Option<Value>,
}

pub type Shared = Arc<Mutex<FakeGarmin>>;

impl FakeGarmin {
    /// Adds an activity started at `start_gmt` (`YYYY-MM-DD HH:MM:SS`, UTC) whose watch was `offset_min` ahead of UTC.
    pub fn activity(&mut self, id: i64, type_key: &str, start_gmt: &str, offset_min: i64) {
        let utc = chrono::NaiveDateTime::parse_from_str(start_gmt, "%Y-%m-%d %H:%M:%S").unwrap();
        let local = utc + chrono::Duration::minutes(offset_min);
        self.activities.push(json!({
            "activityId": id,
            "activityName": format!("Invented activity {id}"),
            "activityType": { "typeKey": type_key },
            "startTimeGMT": start_gmt,
            "startTimeLocal": local.format("%Y-%m-%d %H:%M:%S").to_string(),
            "duration": 1800.0,
            "distance": 5000.0,
            "averageHR": 140.0,
        }));
    }

    /// Serves `fit` for the activity, in a ZIP as Garmin sends it.
    pub fn fit(&mut self, id: i64, fit: &[u8]) {
        let mut out = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut out);
            zip.start_file(format!("{id}_ACTIVITY.fit"), zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(fit).unwrap();
            zip.finish().unwrap();
        }
        self.downloads.insert(id, (200, out.into_inner()));
    }

    /// The requests made to `prefix`, in order.
    pub fn requests_to(&self, prefix: &str) -> Vec<String> {
        self.seen.iter().filter(|s| s.starts_with(prefix)).cloned().collect()
    }
}

fn params(query: &str) -> HashMap<String, String> {
    query.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_owned(), v.to_owned())).collect()
}

/// The dates of `days` from `from` to `to`, inclusive.
fn in_range<'a, T>(days: &'a BTreeMap<String, T>, from: &str, to: &str) -> impl Iterator<Item = (&'a String, &'a T)> {
    days.iter().filter(move |(d, _)| from <= d.as_str() && d.as_str() <= to)
}

async fn handle(State(fake): State<Shared>, uri: Uri) -> (StatusCode, Bytes) {
    let mut fake = fake.lock().unwrap();
    let path = uri.path().to_owned();
    let query = uri.query().unwrap_or_default().to_owned();
    fake.seen.push(format!("{path}?{query}"));
    let ok = |body: Value| (StatusCode::OK, Bytes::from(serde_json::to_vec(&body).unwrap()));
    let missing = (StatusCode::NOT_FOUND, Bytes::from_static(b"{}"));

    if path == "/personalapitoken-service/personal-api/personal-api-key/token" {
        if let Some(status) = fake.refuse_key {
            return (StatusCode::from_u16(status).unwrap(), Bytes::from_static(b"invented refusal"));
        }
        let token = jwt(chrono::Utc::now().timestamp() + 24 * 3600, "invented-token");
        return (StatusCode::OK, Bytes::from(token));
    }
    if path == "/activitylist-service/activities/search/activities" {
        let p = params(&query);
        let (start, limit): (usize, usize) = (p["start"].parse().unwrap(), p["limit"].parse().unwrap());
        let found: Vec<Value> = fake
            .activities
            .iter()
            .filter(|a| {
                let day = &a["startTimeGMT"].as_str().unwrap()[..10];
                p["startDate"].as_str() <= day && day <= p["endDate"].as_str()
            })
            .skip(start)
            .take(limit)
            .cloned()
            .collect();
        return ok(Value::Array(found));
    }
    if let Some(id) = path.strip_prefix("/download-service/files/activity/") {
        return match fake.downloads.get(&id.parse::<i64>().unwrap()) {
            Some((status, body)) => (StatusCode::from_u16(*status).unwrap(), Bytes::from(body.clone())),
            None => missing,
        };
    }
    if let Some(range) = path.strip_prefix("/hrv-service/hrv/daily/") {
        let (from, to) = range.split_once('/').unwrap();
        let rows: Vec<Value> =
            in_range(&fake.hrv, from, to).map(|(d, v)| json!({ "calendarDate": d, "lastNightAvg": v })).collect();
        return ok(json!({ "hrvSummaries": rows }));
    }
    if path == "/sleep-service/sleep/dailySleepSummariesByDate" {
        let p = params(&query);
        let rows: Vec<Value> = in_range(&fake.sleep, &p["startDate"], &p["endDate"])
            .map(|(d, s)| json!({ "calendarDate": d, "sleepTimeSeconds": s }))
            .collect();
        return ok(Value::Array(rows));
    }
    if path == "/biometric-service/heartRateZones/v2" {
        return fake.heart_rate_zones.clone().map_or(missing, ok);
    }
    if path == "/sleep-service/sleep/dailySleepData" {
        let p = params(&query);
        let date = p.get("date").cloned().unwrap_or_default();
        let Some(seconds) = fake.sleep.get(&date) else { return missing };
        // An invented night ending on `date`: from 23:00 UTC the evening before.
        let wake = chrono::NaiveDate::parse_from_str(&date, "%Y-%m-%d").unwrap();
        let bed = wake.pred_opt().unwrap().and_hms_opt(23, 0, 0).unwrap().and_utc().timestamp_millis();
        let at = |minutes: i64| {
            chrono::DateTime::from_timestamp_millis(bed + minutes * 60_000)
                .unwrap()
                .naive_utc()
                .format("%Y-%m-%dT%H:%M:%S.0")
                .to_string()
        };
        return ok(json!({
            "dailySleepDTO": { "calendarDate": date, "sleepTimeSeconds": seconds, "averageRespirationValue": 15.0 },
            "sleepLevels": [
                { "startGMT": at(0), "endGMT": at(120), "activityLevel": 1.0 },
                { "startGMT": at(120), "endGMT": at(180), "activityLevel": 0.0 },
                { "startGMT": at(180), "endGMT": at(185), "activityLevel": 3.0 },
                { "startGMT": at(185), "endGMT": at(240), "activityLevel": 2.0 },
            ],
            "sleepHeartRate": [{ "value": 49, "startGMT": bed + 150 * 60_000 }],
        }));
    }
    if path == "/usersummary-service/v2/dailysummaries"
        || path == "/wellness-service/wellness/bodyBattery/reports/daily"
    {
        return ok(json!([]));
    }
    missing
}

/// Starts a fake Garmin on a free local port. Returns its state and base URL.
pub async fn start() -> (Shared, String) {
    let fake: Shared = Arc::default();
    let app = Router::new().fallback(handle).with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (fake, format!("http://{addr}"))
}

/// The state of a server on `pool` with a server key, `files` as its files folder and Garmin at `garmin_url`.
pub fn state(pool: &AnyPool, files: &Path, garmin_url: &str) -> AppState {
    AppState {
        db: pool.clone(),
        http: reqwest::Client::new(),
        planner: pulse_api::planner::Planner::new("http://127.0.0.1:9").unwrap(),
        ready_timeout: Duration::from_millis(500),
        files_dir: files.to_path_buf(),
        secret_key: Some(server_key()),
        garmin: Garmin::new(garmin_url).unwrap(),
        intervals_url: "http://127.0.0.1:9".into(),
        auth_limiter: pulse_api::auth::limits::AuthLimiter::new(Default::default()),
    }
}

/// The router of [`state`].
pub fn app(pool: &AnyPool, files: &Path, garmin_url: &str) -> Router {
    router(state(pool, files, garmin_url))
}
