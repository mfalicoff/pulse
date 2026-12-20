//! The Garmin Personal API client against a fake Garmin on a local port, and the reading of Garmin's JSON. Every key,
//! token, activity and metric here is invented.

use std::collections::HashMap;
use std::io::Write;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use base64::Engine;
use chrono::NaiveDate;
use pulse_api::garmin::parse::{SleepLevel, SleepSpan};
use pulse_api::garmin::{
    self, ActivityStart, DailyMetrics, Garmin, GarminError, HeartRateZones, Sport, ZoneSport, parse,
};
use pulse_api::secret_box::Secret;
use serde_json::{Value, json};

const KEY: &str = "invented-garmin-key-0123456789-abcd";
const NOW: i64 = 1_800_000_000;

fn date(text: &str) -> NaiveDate {
    text.parse().unwrap()
}

/// An unsigned JWT with `exp`, like the tokens (and some keys) Garmin issues.
fn jwt(exp: i64, subject: &str) -> String {
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    format!(
        "{}.{}.{}",
        b64.encode(br#"{"alg":"none"}"#),
        b64.encode(json!({ "exp": exp, "sub": subject }).to_string()),
        b64.encode(b"invented-signature")
    )
}

/// One request the fake received.
#[derive(Debug, Clone)]
struct Seen {
    method: Method,
    path: String,
    query: String,
    authorization: String,
}

/// A stand-in for the Personal API: canned answers by path (the token exchange and the activity list are worked out
/// from the request), and a record of every request.
#[derive(Default)]
struct Fake {
    seen: Vec<Seen>,
    /// Canned answers by path: status and body.
    answers: HashMap<String, (u16, Vec<u8>)>,
    /// The token exchange's answer, when not a fresh token.
    token_answer: Option<(u16, String)>,
    tokens_issued: u32,
    /// The activity list, filtered by date and paged by the request's `start` and `limit`.
    activities: Vec<Value>,
}

type Shared = Arc<Mutex<Fake>>;

async fn handle(State(fake): State<Shared>, method: Method, uri: Uri, headers: HeaderMap) -> (StatusCode, Bytes) {
    let mut fake = fake.lock().unwrap();
    let path = uri.path().to_owned();
    let query = uri.query().unwrap_or_default().to_owned();
    let authorization = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned();
    fake.seen.push(Seen { method: method.clone(), path: path.clone(), query: query.clone(), authorization });

    let answer = |status: u16, body: Vec<u8>| (StatusCode::from_u16(status).unwrap(), Bytes::from(body));
    if path == "/personalapitoken-service/personal-api/personal-api-key/token" {
        if let Some((status, body)) = fake.token_answer.clone() {
            return answer(status, body.into_bytes());
        }
        fake.tokens_issued += 1;
        let token = jwt(NOW + 24 * 3600, &format!("token-{}", fake.tokens_issued));
        return answer(200, format!("{token}\n").into_bytes());
    }
    if path == "/activitylist-service/activities/search/activities" {
        let params: HashMap<&str, &str> = query.split('&').filter_map(|p| p.split_once('=')).collect();
        let (start, limit) = (params["start"].parse::<usize>().unwrap(), params["limit"].parse::<usize>().unwrap());
        let (from, to) = (params["startDate"], params["endDate"]);
        let found: Vec<Value> = fake
            .activities
            .iter()
            .filter(|a| {
                let day = a.get("startTimeGMT").and_then(Value::as_str).map_or(from, |t| &t[..10]);
                from <= day && day <= to
            })
            .skip(start)
            .take(limit)
            .cloned()
            .collect();
        return answer(200, serde_json::to_vec(&found).unwrap());
    }
    match fake.answers.get(&path) {
        Some((status, body)) => answer(*status, body.clone()),
        None => answer(404, b"{\"message\":\"invented: nothing here\"}".to_vec()),
    }
}

/// Starts a fake Garmin on a free local port, and a client pointed at it.
async fn fake_garmin() -> (Shared, Garmin) {
    let fake: Shared = Arc::default();
    let app = Router::new().fallback(handle).with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (fake, Garmin::new(&format!("http://{addr}/")).unwrap())
}

fn set(fake: &Shared, path: &str, status: u16, body: Value) {
    fake.lock().unwrap().answers.insert(path.to_owned(), (status, serde_json::to_vec(&body).unwrap()));
}

fn set_bytes(fake: &Shared, path: &str, status: u16, body: Vec<u8>) {
    fake.lock().unwrap().answers.insert(path.to_owned(), (status, body));
}

fn seen(fake: &Shared) -> Vec<Seen> {
    fake.lock().unwrap().seen.clone()
}

fn key() -> Secret {
    Secret::new(KEY)
}

fn activity(id: i64, type_key: &str, day: &str) -> Value {
    json!({
        "activityId": id,
        "activityName": format!("Invented {type_key}"),
        "activityType": { "typeKey": type_key },
        "startTimeGMT": format!("{day} 11:00:00"),
        "startTimeLocal": format!("{day} 06:00:00"),
        "duration": 3600.0,
        "distance": 10000.0,
        "averageHR": 140.0,
        "maxHR": 170,
        "avgPower": 210.5,
        "calories": 600.0,
    })
}

fn fit_zip(name: &str, content: &[u8]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut out);
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("readme.txt", options).unwrap();
        zip.write_all(b"invented").unwrap();
        zip.start_file(name, options).unwrap();
        zip.write_all(content).unwrap();
        zip.finish().unwrap();
    }
    out.into_inner()
}

// The key and the bearer token

#[tokio::test]
async fn exchanges_the_key_once_and_reuses_the_token() {
    let (fake, garmin) = fake_garmin().await;
    set(&fake, "/biometric-service/heartRateZones/v2", 200, json!([]));

    let session = garmin.connect_at(&key(), NOW).await.unwrap();
    session.heart_rate_zones().await.unwrap();
    let again = garmin.connect_at(&key(), NOW + 3600).await.unwrap();
    again.heart_rate_zones().await.unwrap();

    let seen = seen(&fake);
    let exchanges: Vec<&Seen> = seen.iter().filter(|s| s.path.ends_with("/token")).collect();
    assert_eq!(exchanges.len(), 1, "the cached token is reused");
    assert_eq!(exchanges[0].method, Method::POST);
    assert_eq!(exchanges[0].authorization, format!("ApiKey {KEY}"));
    let token = jwt(NOW + 24 * 3600, "token-1");
    let reads: Vec<&Seen> = seen.iter().filter(|s| s.path.starts_with("/biometric")).collect();
    assert_eq!(reads.len(), 2);
    assert!(reads.iter().all(|s| s.method == Method::GET && s.authorization == format!("Bearer {token}")));
}

#[tokio::test]
async fn a_token_close_to_expiry_is_replaced() {
    let (fake, garmin) = fake_garmin().await;
    garmin.connect_at(&key(), NOW).await.unwrap();
    // The token lasts 24 hours; within the last hour a new one is asked for.
    garmin.connect_at(&key(), NOW + 23 * 3600 - 1).await.unwrap();
    assert_eq!(fake.lock().unwrap().tokens_issued, 1);
    garmin.connect_at(&key(), NOW + 23 * 3600 + 1).await.unwrap();
    assert_eq!(fake.lock().unwrap().tokens_issued, 2);
}

#[tokio::test]
async fn each_key_has_its_own_token_and_a_forgotten_key_exchanges_again() {
    let (fake, garmin) = fake_garmin().await;
    let other = Secret::new("another-invented-garmin-key-9876");
    garmin.connect_at(&key(), NOW).await.unwrap();
    garmin.connect_at(&other, NOW).await.unwrap();
    assert_eq!(fake.lock().unwrap().tokens_issued, 2);

    garmin.forget(&key());
    garmin.connect_at(&key(), NOW).await.unwrap();
    garmin.connect_at(&other, NOW).await.unwrap();
    assert_eq!(fake.lock().unwrap().tokens_issued, 3);
}

#[tokio::test]
async fn a_refused_key_is_rejected_or_expired() {
    let (fake, garmin) = fake_garmin().await;
    fake.lock().unwrap().token_answer = Some((401, "invented refusal text".to_owned()));
    assert_eq!(garmin.connect_at(&key(), NOW).await.unwrap_err(), GarminError::KeyRejected { status: 401 });

    // A key that is a JWT says when it expires: refused after that, it has expired.
    let expired = Secret::new(jwt(NOW - 60, "invented-key"));
    assert_eq!(garmin.connect_at(&expired, NOW).await.unwrap_err(), GarminError::KeyExpired);
    let live = Secret::new(jwt(NOW + 60, "invented-key"));
    assert_eq!(garmin.connect_at(&live, NOW).await.unwrap_err(), GarminError::KeyRejected { status: 401 });
    assert_eq!(garmin::key_expires_at(&live), Some((NOW + 60) * 1000));

    fake.lock().unwrap().token_answer = Some((403, String::new()));
    assert_eq!(garmin.connect_at(&key(), NOW).await.unwrap_err().code(), "key_rejected");
}

#[tokio::test]
async fn a_token_without_an_expiry_is_unexpected() {
    let (fake, garmin) = fake_garmin().await;
    fake.lock().unwrap().token_answer = Some((200, "invented-opaque-token".to_owned()));
    assert_eq!(garmin.connect_at(&key(), NOW).await.unwrap_err(), GarminError::Unexpected);
}

#[tokio::test]
async fn errors_carry_a_status_at_most_never_what_garmin_said() {
    let (fake, garmin) = fake_garmin().await;
    let session = garmin.connect_at(&key(), NOW).await.unwrap();
    let path = "/hrv-service/hrv/daily/2027-02-01/2027-02-01";
    for (status, expected, code) in [
        (429, GarminError::RateLimited, "rate_limited"),
        (503, GarminError::Unavailable { status: 503 }, "service_unavailable"),
        (409, GarminError::Refused { status: 409 }, "request_refused"),
        (401, GarminError::KeyRejected { status: 401 }, "key_rejected"),
    ] {
        set_bytes(&fake, path, status, format!("invented body {KEY}").into_bytes());
        let err = session.daily_metrics(date("2027-02-01"), date("2027-02-01")).await.unwrap_err();
        assert_eq!(err, expected);
        assert_eq!(err.code(), code);
        assert!(!err.to_string().contains("invented") && !format!("{err:?}").contains("invented"), "{err}");
    }
    assert!(!format!("{session:?}").contains("Bearer"));
}

#[tokio::test]
async fn an_unreachable_garmin_is_reported_as_such() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    let garmin = Garmin::new(&format!("http://{addr}")).unwrap();
    assert_eq!(garmin.connect_at(&key(), NOW).await.unwrap_err(), GarminError::Unreachable);
}

// Activities and FIT files

#[tokio::test]
async fn lists_activities_page_by_page() {
    let (fake, garmin) = fake_garmin().await;
    {
        let mut fake = fake.lock().unwrap();
        fake.activities = (1..=120).map(|i| activity(1000 + i, "running", "2027-02-10")).collect();
        fake.activities.push(activity(5000, "cycling", "2027-03-01")); // after the range
        fake.activities.push(json!({ "activityName": "no id", "startTimeGMT": "2027-02-10 10:00:00", "duration": 60 }));
        fake.activities.push(json!({ "activityId": 6000, "startTimeGMT": "2027-02-10 10:00:00" })); // no duration
    }
    let session = garmin.connect_at(&key(), NOW).await.unwrap();
    let found = session.activities(date("2027-02-01"), date("2027-02-16")).await.unwrap();
    assert_eq!(found.len(), 120);
    assert_eq!(found.iter().map(|a| a.garmin_id).collect::<Vec<_>>(), (1001..=1120).collect::<Vec<_>>());

    let pages: Vec<String> =
        seen(&fake).into_iter().filter(|s| s.path.contains("activitylist")).map(|s| s.query).collect();
    assert_eq!(
        pages,
        vec![
            "start=0&limit=50&startDate=2027-02-01&endDate=2027-02-16",
            "start=50&limit=50&startDate=2027-02-01&endDate=2027-02-16",
            "start=100&limit=50&startDate=2027-02-01&endDate=2027-02-16",
        ]
    );

    let first = &found[0];
    assert_eq!(first.type_key, "running");
    assert_eq!(first.sport, Sport::Run);
    assert_eq!(first.name.as_deref(), Some("Invented running"));
    let start = NaiveDate::from_ymd_opt(2027, 2, 10).unwrap().and_hms_opt(11, 0, 0).unwrap().and_utc();
    assert_eq!(first.start, ActivityStart::Utc(start.timestamp_millis()));
    assert_eq!(first.utc_offset_min, Some(-300));
    assert_eq!(first.duration_s, 3600.0);
    assert_eq!(first.distance_m, Some(10000.0));
    assert_eq!((first.avg_hr, first.max_hr), (Some(140.0), Some(170.0)));
    assert_eq!((first.avg_power, first.max_power), (Some(210.5), None));
    assert_eq!(first.calories, Some(600.0));
}

#[tokio::test]
async fn an_empty_activity_list_is_one_request() {
    let (fake, garmin) = fake_garmin().await;
    let session = garmin.connect_at(&key(), NOW).await.unwrap();
    assert!(session.activities(date("2027-02-01"), date("2027-02-16")).await.unwrap().is_empty());
    assert_eq!(seen(&fake).iter().filter(|s| s.path.contains("activitylist")).count(), 1);
}

#[tokio::test]
async fn downloads_the_fit_file_out_of_its_zip() {
    let (fake, garmin) = fake_garmin().await;
    set_bytes(&fake, "/download-service/files/activity/1001", 200, fit_zip("1001_ACTIVITY.FIT", b"invented fit 1001"));
    set_bytes(&fake, "/download-service/files/activity/1002", 200, b"invented raw fit".to_vec());
    set_bytes(&fake, "/download-service/files/activity/1003", 200, Vec::new());
    set_bytes(&fake, "/download-service/files/activity/1004", 400, b"invented: manual activity".to_vec());
    set_bytes(&fake, "/download-service/files/activity/1005", 500, Vec::new());
    let session = garmin.connect_at(&key(), NOW).await.unwrap();

    assert_eq!(session.fit_file(1001).await.unwrap().as_deref(), Some(&b"invented fit 1001"[..]));
    assert_eq!(session.fit_file(1002).await.unwrap().as_deref(), Some(&b"invented raw fit"[..]));
    assert_eq!(session.fit_file(1003).await.unwrap(), None, "nothing sent");
    assert_eq!(session.fit_file(1004).await.unwrap(), None, "an activity entered by hand");
    assert_eq!(session.fit_file(9999).await.unwrap(), None, "404");
    assert_eq!(session.fit_file(1005).await.unwrap_err(), GarminError::Unavailable { status: 500 });
    assert_eq!(session.fit_file(0).await.unwrap(), None);

    let download = seen(&fake).into_iter().find(|s| s.path.ends_with("/1001")).unwrap();
    assert_eq!(download.method, Method::GET);
    assert!(download.authorization.starts_with("Bearer "));
}

#[test]
fn a_zip_without_a_fit_file_is_kept_as_it_came() {
    let zip = fit_zip("notes.txt", b"invented");
    assert_eq!(garmin::fit_from_download(zip.clone()), zip);
}

// Daily metrics

/// Synthetic answers for every daily endpoint over one chunk, `a` to `b`.
fn daily_answers(fake: &Shared, a: &str, b: &str) {
    set(
        fake,
        &format!("/hrv-service/hrv/daily/{a}/{b}"),
        200,
        json!({ "hrvSummaries": [
            { "calendarDate": a, "lastNightAvg": 48 },
            { "calendarDate": b, "lastNight5MinHigh": 61.5 },
            { "lastNightAvg": 50 },
        ]}),
    );
    set(
        fake,
        "/sleep-service/sleep/dailySleepSummariesByDate",
        200,
        json!([
            { "dailySleepDTO": {
                "calendarDate": a, "sleepTimeSeconds": 27000, "deepSleepSeconds": 5400.5, "lightSleepSeconds": 14400,
                "remSleepSeconds": 6000, "awakeSleepSeconds": 1200, "sleepScores": { "overall": { "value": 81 } },
                "sleepStartTimestampGMT": 1801434600000_i64, "sleepEndTimestampGMT": 1801463400000_i64,
                "sleepStartTimestampLocal": 1801438200000_i64, "napTimeSeconds": 1800,
            }},
            { "calendarDate": b, "sleepDurationInSeconds": 25200, "sleepScore": 74, "remSleepInSeconds": 4800,
              "startTimeInSeconds": 1801609200, "durationInSeconds": 27000, "startTimeOffsetInSeconds": -18000 },
        ]),
    );
    set(
        fake,
        "/usersummary-service/v2/dailysummaries",
        200,
        json!({ "data": [
            { "calendarDate": a, "restingHeartRate": 52, "bodyBatteryHighestValue": 90, "bodyBatteryLowestValue": 20,
              "averageStressLevel": 31, "totalSteps": 10234, "averageSpo2": 96.0 },
            { "calendarDate": b, "restingHeartRate": 54, "averageStressLevel": -1, "totalSteps": 8000 },
        ]}),
    );
    set(
        fake,
        "/wellness-service/wellness/bodyBattery/reports/daily",
        200,
        json!([
            { "date": b, "bodyBatteryValuesArray": [[1, 15], [2, 80.5], [3, 40], [4], "x"] },
        ]),
    );
    set(fake, &format!("/usersummary-service/stats/stress/daily/{a}/{b}"), 404, json!({}));
    set(
        fake,
        &format!("/usersummary-service/stats/steps/daily/{a}/{b}"),
        200,
        json!([{ "calendarDate": b, "values": { "totalSteps": 8100 } }]),
    );
    set(
        fake,
        &format!("/metrics-service/metrics/maxmet/daily/{a}/{b}"),
        200,
        json!([{ "calendarDate": a,
                 "generic": { "vo2MaxValue": 50 },
                 "running": { "calendarDate": a, "vo2MaxPreciseValue": 51.4 },
                 "cycling": { "vo2MaxValue": 55 } }]),
    );
}

#[tokio::test]
async fn reads_every_daily_metric() {
    let (fake, garmin) = fake_garmin().await;
    let (a, b) = ("2027-02-01", "2027-02-03");
    daily_answers(&fake, a, b);
    // SpO2 is asked for day by day, only for days no summary gave it.
    set(&fake, &format!("/wellness-service/wellness/daily/spo2acclimation/{b}"), 200, json!({ "averageSpO2": 95.5 }));
    set_bytes(&fake, "/wellness-service/wellness/daily/spo2acclimation/2027-02-02", 200, b"not json".to_vec());

    let session = garmin.connect_at(&key(), NOW).await.unwrap();
    let days = session.daily_metrics(date(a), date(b)).await.unwrap();
    assert_eq!(days.keys().copied().collect::<Vec<_>>(), vec![date(a), date(b)]);

    let first = &days[&date(a)];
    let mut expected = DailyMetrics::empty(date(a));
    expected.hrv_ms = Some(48.0);
    expected.sleep_seconds = Some(27000);
    expected.sleep_score = Some(81);
    expected.sleep_deep_seconds = Some(5400); // 5400.5 rounds half to even
    expected.sleep_light_seconds = Some(14400);
    expected.sleep_rem_seconds = Some(6000);
    expected.sleep_awake_seconds = Some(1200);
    expected.sleep_start_at = Some(1801434600000);
    expected.sleep_end_at = Some(1801463400000);
    expected.sleep_utc_offset_min = Some(60);
    expected.nap_seconds = Some(1800);
    expected.resting_hr = Some(52);
    expected.body_battery_high = Some(90);
    expected.body_battery_low = Some(20);
    expected.stress_avg = Some(31);
    expected.steps = Some(10234);
    expected.spo2_avg = Some(96.0);
    expected.vo2max_run = Some(51.4);
    expected.vo2max_bike = Some(55.0);
    assert_eq!(first, &expected);

    let last = &days[&date(b)];
    let mut expected = DailyMetrics::empty(date(b));
    expected.hrv_ms = Some(61.5);
    expected.sleep_seconds = Some(25200);
    expected.sleep_score = Some(74);
    expected.sleep_rem_seconds = Some(4800);
    expected.sleep_start_at = Some(1801609200000);
    expected.sleep_end_at = Some(1801636200000);
    expected.sleep_utc_offset_min = Some(-300);
    expected.resting_hr = Some(54);
    expected.body_battery_high = Some(80); // 80.5 rounds half to even
    expected.body_battery_low = Some(15);
    expected.steps = Some(8100);
    expected.spo2_avg = Some(95.5);
    assert_eq!(last, &expected);

    let spo2: Vec<String> = seen(&fake).into_iter().filter(|s| s.path.contains("spo2")).map(|s| s.path).collect();
    assert_eq!(
        spo2,
        vec![
            "/wellness-service/wellness/daily/spo2acclimation/2027-02-02",
            "/wellness-service/wellness/daily/spo2acclimation/2027-02-03",
        ]
    );
}

#[tokio::test]
async fn reads_each_nights_detail_for_the_days_with_sleep() {
    let (fake, garmin) = fake_garmin().await;
    let (a, b) = ("2027-02-01", "2027-02-03");
    daily_answers(&fake, a, b);
    // One invented night, Garmin Connect's shape; its summary carries no date, so each asked date keeps it.
    set(
        &fake,
        "/sleep-service/sleep/dailySleepData",
        200,
        json!({
            "dailySleepDTO": { "averageRespirationValue": 14.2, "awakeCount": 2 },
            "sleepLevels": [
                { "startGMT": "2027-01-31T23:00:00.0", "endGMT": "2027-01-31T23:40:00.0", "activityLevel": 1.0 },
                { "startGMT": "2027-01-31T23:40:00.0", "endGMT": "2027-02-01T00:30:00.0", "activityLevel": 0.0 },
                { "startGMT": "2027-02-01T00:30:00.0", "endGMT": "2027-02-01T00:35:00.0", "activityLevel": 3.0 },
                { "startGMT": "2027-02-01T00:35:00.0", "endGMT": "2027-02-01T01:20:00.0", "activityLevel": 2.0 },
                { "startGMT": "2027-02-01T01:20:00.0", "endGMT": "2027-02-01T01:20:00.0", "activityLevel": 1.0 },
                { "startGMT": "2027-02-01T01:20:00.0", "endGMT": "2027-02-01T01:30:00.0", "activityLevel": 7.0 },
            ],
            "sleepHeartRate": [
                { "value": 52, "startGMT": 1801530000000_i64 },
                { "value": 47, "startGMT": 1801533600000_i64 },
                { "value": 47, "startGMT": 1801537200000_i64 },
                { "value": 5, "startGMT": 1801540800000_i64 },
            ],
        }),
    );

    let session = garmin.connect_at(&key(), NOW).await.unwrap();
    let days = session.daily_metrics(date(a), date(b)).await.unwrap();
    let ms = |text: &str| {
        chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap().and_utc().timestamp_millis()
    };
    let span = |stage, from: &str, to: &str| SleepSpan { stage, start_at: ms(from), end_at: ms(to) };
    let first = &days[&date(a)];
    assert_eq!(
        first.sleep_stages,
        Some(vec![
            span(SleepLevel::Light, "2027-01-31 23:00", "2027-01-31 23:40"),
            span(SleepLevel::Deep, "2027-01-31 23:40", "2027-02-01 00:30"),
            span(SleepLevel::Awake, "2027-02-01 00:30", "2027-02-01 00:35"),
            span(SleepLevel::Rem, "2027-02-01 00:35", "2027-02-01 01:20"),
        ]),
        "empty spans and unknown levels are left out"
    );
    assert_eq!((first.sleep_lowest_hr, first.sleep_lowest_hr_at), (Some(47), Some(1801533600000)));
    assert_eq!(first.sleep_respiration_avg, Some(14.2));
    assert_eq!(first.sleep_awake_count, Some(2));
    // The summaries' own figures stay as they were.
    assert_eq!((first.sleep_seconds, first.sleep_score), (Some(27000), Some(81)));
    assert!(days[&date(b)].sleep_stages.is_some());

    // Asked once a night, only for the days with sleep.
    let nights: Vec<String> =
        seen(&fake).into_iter().filter(|s| s.path.ends_with("dailySleepData")).map(|s| s.query).collect();
    assert_eq!(nights, vec![format!("date={a}"), format!("date={b}")]);
}

#[tokio::test]
async fn a_night_without_detail_keeps_the_summary() {
    let (fake, garmin) = fake_garmin().await;
    let (a, b) = ("2027-02-01", "2027-02-03");
    daily_answers(&fake, a, b);
    // No dailySleepData answer: 404.
    let session = garmin.connect_at(&key(), NOW).await.unwrap();
    let days = session.daily_metrics(date(a), date(b)).await.unwrap();
    let first = &days[&date(a)];
    assert_eq!(first.sleep_seconds, Some(27000));
    assert_eq!((first.sleep_stages.as_ref(), first.sleep_lowest_hr, first.sleep_respiration_avg), (None, None, None));
}

#[test]
fn reads_the_personal_apis_night() {
    let night = parse::sleep_night(
        date("2027-03-02"),
        Some(&json!({
            "calendarDate": "2027-03-02", "durationInSeconds": 3000, "startTimeInSeconds": 1803942000,
            "sleepLevelsMap": {
                "deep": [{ "startTimeInSeconds": 1803942600, "endTimeInSeconds": 1803943800 }],
                "light": [{ "startTimeInSeconds": 1803942000, "endTimeInSeconds": 1803942600 },
                          { "startTimeInSeconds": 1803944100, "endTimeInSeconds": 1803945000 }],
                "awake": [{ "startTimeInSeconds": 1803943800, "endTimeInSeconds": 1803944100 }],
            },
            "timeOffsetSleepRespiration": { "0": 13.0, "60": 15.0, "120": 0.0 },
        })),
    )
    .unwrap();
    assert_eq!(night.date, date("2027-03-02"));
    let stages: Vec<(SleepLevel, i64)> =
        night.sleep_stages.unwrap().iter().map(|s| (s.stage, s.start_at / 1000)).collect();
    assert_eq!(
        stages,
        vec![
            (SleepLevel::Light, 1803942000),
            (SleepLevel::Deep, 1803942600),
            (SleepLevel::Awake, 1803943800),
            (SleepLevel::Light, 1803944100),
        ]
    );
    assert_eq!(night.sleep_respiration_avg, Some(14.0), "readings out of range are left out");
    assert_eq!(night.sleep_lowest_hr, None);

    assert_eq!(parse::sleep_night(date("2027-03-02"), None), None);
    assert_eq!(parse::sleep_night(date("2027-03-02"), Some(&json!({}))), None);
    assert_eq!(parse::sleep_night(date("2027-03-02"), Some(&json!([1, 2]))), None);
}

#[tokio::test]
async fn asks_for_daily_data_fourteen_days_at_a_time() {
    let (fake, garmin) = fake_garmin().await;
    for (a, b) in [("2027-01-01", "2027-01-14"), ("2027-01-15", "2027-01-20")] {
        set(&fake, &format!("/hrv-service/hrv/daily/{a}/{b}"), 200, json!({ "hrvSummaries": [] }));
    }
    for path in [
        "/sleep-service/sleep/dailySleepSummariesByDate",
        "/usersummary-service/v2/dailysummaries",
        "/wellness-service/wellness/bodyBattery/reports/daily",
    ] {
        set_bytes(&fake, path, 200, Vec::new());
    }
    let session = garmin.connect_at(&key(), NOW).await.unwrap();
    let days = session.daily_metrics(date("2027-01-01"), date("2027-01-20")).await.unwrap();
    assert!(days.is_empty(), "a watch that records nothing");

    let seen = seen(&fake);
    let sleep: Vec<&str> =
        seen.iter().filter(|s| s.path.contains("dailySleepSummaries")).map(|s| s.query.as_str()).collect();
    assert_eq!(sleep, vec!["startDate=2027-01-01&endDate=2027-01-14", "startDate=2027-01-15&endDate=2027-01-20"]);
    assert_eq!(seen.iter().filter(|s| s.path.contains("spo2acclimation")).count(), 20);
}

#[tokio::test]
async fn reads_heart_rate_zones() {
    let (fake, garmin) = fake_garmin().await;
    set(
        &fake,
        "/biometric-service/heartRateZones/v2",
        200,
        json!([
            { "sport": "DEFAULT", "lactateThresholdHeartRateUsed": 165, "maxHeartRateUsed": 190, "restingHeartRateUsed": 50 },
            { "sport": "RUNNING", "zone2Floor": 131, "zone3Floor": 148, "zone4Floor": 160, "zone5Floor": 172 },
            { "sport": "CYCLING", "maxHeartRateUsed": 0 },
            { "sport": "HOCKEY", "maxHeartRateUsed": 185 },
        ]),
    );
    let session = garmin.connect_at(&key(), NOW).await.unwrap();
    let zones = session.heart_rate_zones().await.unwrap();
    assert_eq!(zones.len(), 2);
    assert_eq!(
        zones[&ZoneSport::Default],
        HeartRateZones { threshold_hr: Some(165.0), max_hr: Some(190.0), resting_hr: Some(50.0), floors: [None; 4] }
    );
    let run = zones[&ZoneSport::Run];
    assert_eq!(run, HeartRateZones { floors: [Some(131.0), Some(148.0), Some(160.0), Some(172.0)], ..run });
    assert_eq!(run.bounds(), Some(vec![131, 148, 160, 172]));
    assert_eq!(zones[&ZoneSport::Default].bounds(), None, "no floors");

    set(&fake, "/biometric-service/heartRateZones/v2", 404, json!({}));
    assert!(session.heart_rate_zones().await.unwrap().is_empty());
}

// Reading Garmin's JSON

#[test]
fn sports_from_type_keys() {
    for (key, sport) in [
        ("lap_swimming", Sport::Swim),
        ("open_water_swimming", Sport::Swim),
        ("strength_training", Sport::Strength),
        ("road_biking", Sport::Bike),
        ("indoor_cycling", Sport::Bike),
        ("virtual_ride", Sport::Bike),
        ("trail_running", Sport::Run),
        ("treadmill_running", Sport::Run),
        ("multi_sport", Sport::Other),
        ("triathlon", Sport::Other),
        ("ice_hockey", Sport::Other),
        ("other", Sport::Other),
    ] {
        assert_eq!(Sport::from_type_key(key), sport, "{key}");
    }
}

fn object(value: Value) -> serde_json::Map<String, Value> {
    value.as_object().unwrap().clone()
}

#[test]
fn an_activity_start_comes_from_utc_else_local_time() {
    let local_only = parse::activity(&object(json!({
        "activityId": "77", "startTimeLocal": "2027-02-10T07:30:00", "elapsedDuration": 1800,
        "activityType": "yoga",
    })))
    .unwrap();
    assert_eq!(local_only.garmin_id, 77);
    assert_eq!(local_only.type_key, "yoga");
    assert_eq!(local_only.start, ActivityStart::Local(date("2027-02-10").and_hms_opt(7, 30, 0).unwrap()));
    assert_eq!(local_only.utc_offset_min, None);

    let zoned = parse::activity(&object(json!({
        "activityId": 78, "startTimeGMT": "2027-02-10T07:30:00+01:00", "duration": 60,
    })))
    .unwrap();
    let at = date("2027-02-10").and_hms_opt(6, 30, 0).unwrap().and_utc().timestamp_millis();
    assert_eq!(zoned.start, ActivityStart::Utc(at));
    assert_eq!(zoned.type_key, "other");

    // A difference that isn't a real offset (not quarter hours) is dropped.
    let odd = parse::activity(&object(json!({
        "activityId": 79, "startTimeGMT": "2027-02-10 07:00:00", "startTimeLocal": "2027-02-10 12:37:00",
        "duration": 60,
    })))
    .unwrap();
    assert_eq!(odd.utc_offset_min, None);
    let india = parse::activity(&object(json!({
        "activityId": 80, "startTimeGMT": "2027-02-10 07:00:00.0", "startTimeLocal": "2027-02-10 12:30:00.0",
        "duration": 60,
    })))
    .unwrap();
    assert_eq!(india.utc_offset_min, Some(330));

    assert!(parse::activity(&object(json!({ "activityId": 81, "duration": 60 }))).is_none());
    assert!(
        parse::activity(&object(json!({ "activityId": true, "startTimeGMT": "2027-02-10 07:00:00", "duration": 60 })))
            .is_none()
    );
}

#[test]
fn booleans_are_not_numbers_and_stress_below_zero_is_unknown() {
    let days = parse::daily_summaries(Some(&json!([
        { "calendarDate": "2027-02-01T00:00:00", "restingHeartRate": true, "averageStressLevel": -2, "steps": 12.5 },
    ])));
    let mut expected = DailyMetrics::empty(date("2027-02-01"));
    expected.steps = Some(12);
    assert_eq!(days, vec![expected]);

    let stress = parse::stress(Some(
        &json!({ "values": [{ "calendarDate": "2027-02-01", "values": { "overallStressLevel": 40 } }] }),
    ));
    assert_eq!(stress[0].stress_avg, Some(40));
    assert!(parse::hrv(Some(&json!("not a list"))).is_empty());
    assert!(parse::hrv(None).is_empty());
    assert_eq!(parse::spo2(Some(&json!({ "avgSleepSpO2": 93 }))), Some(93.0));
    assert_eq!(parse::spo2(Some(&json!([]))), None);
}

#[test]
fn a_later_source_fills_and_replaces_a_day() {
    let mut day = DailyMetrics::empty(date("2027-02-01"));
    day.steps = Some(100);
    day.stress_avg = Some(20);
    let mut later = DailyMetrics::empty(date("2027-02-01"));
    later.steps = Some(200);
    later.hrv_ms = Some(45.0);
    day.merge(&later);
    assert_eq!((day.steps, day.stress_avg, day.hrv_ms), (Some(200), Some(20), Some(45.0)));
}
