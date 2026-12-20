//! Zones through the router and the repository, on SQLite and Postgres (`src/zones/`): versions by date, so earlier
//! days keep their zones; suggestions accepted, dismissed, replaced and ignored; refused set-ups. Invented users and
//! thresholds only.

mod common;

use axum::Router;
use axum::http::StatusCode;
use common::{TestUser, TwoUsers, call};
use pulse_api::zones::repo::{self as zones, NewSuggestion, Suggested};
use pulse_api::zones::{ThresholdName, ThresholdSource, ZoneKind};
use serde_json::{Value, json};
use sqlx::AnyPool;

fn token(user: &TestUser) -> Option<&str> {
    Some(&user.access_token)
}

async fn put(app: &Router, user: &TestUser, kind: &str, body: Value) -> (StatusCode, Value) {
    call(app, "PUT", &format!("/api/v1/zones/{kind}"), token(user), Some(body)).await
}

/// The zones of `kind` in `user`'s answer to `GET /api/v1/zones` (with `query`).
async fn kind_on(app: &Router, user: &TestUser, query: &str, kind: &str) -> Value {
    let (status, zones) = call(app, "GET", &format!("/api/v1/zones{query}"), token(user), None).await;
    assert_eq!(status, StatusCode::OK, "{zones}");
    zones["kinds"].as_array().unwrap().iter().find(|k| k["kind"] == kind).unwrap().clone()
}

fn lthr(value: i64, from: &str) -> Value {
    json!({
        "effective_from": from, "method": "lthr",
        "thresholds": {
            "lthr_bpm": { "value": value, "source": "garmin", "measured_on": "2026-02-01" },
            "max_hr_bpm": { "value": 191, "source": "manual" },
            "resting_hr_bpm": { "value": 50, "source": "manual" },
        },
    })
}

fn suggestion(kind: ZoneKind, threshold: ThresholdName, value: i64, source: ThresholdSource) -> NewSuggestion {
    NewSuggestion {
        kind,
        threshold,
        value,
        source,
        detected_on: "2026-03-10".to_owned(),
        basis: [("best_5min_w".to_owned(), 331.0)].into(),
        derived: None,
    }
}

async fn suggest(pool: &AnyPool, user: &TestUser, new: NewSuggestion) -> Suggested {
    zones::suggest(pool, &user.scope(), &new, 1_772_600_000_000).await.unwrap()
}

#[tokio::test]
async fn versions_keep_earlier_days_zones() {
    for test_db in common::databases().await {
        let kind = test_db.kind;
        let app = common::app(&test_db.pool);
        let TwoUsers { a, .. } = common::two_users(&app).await;

        // Never set up: the default method, and what it needs.
        let none = kind_on(&app, &a, "", "heart_rate_running").await;
        assert_eq!((&none["method"], &none["missing"]), (&json!("lthr"), &json!(["lthr_bpm"])), "{kind}");
        assert!(none.get("zones").is_none() && none.get("effective_from").is_none(), "{kind}: {none}");

        assert!(!common::week_solve_due(&test_db.pool, &a.scope()).await, "{kind}");
        let (status, saved) = put(&app, &a, "heart_rate_running", lthr(172, "2026-01-01")).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {saved}");
        // The planned workouts' targets come from the zones: the weeks ahead are solved again.
        assert!(common::week_solve_due(&test_db.pool, &a.scope()).await, "{kind}");
        assert_eq!(saved["zones"][1], json!({ "number": 2, "low": 146, "high": 154 }), "{kind}");
        assert_eq!(saved["zones"][0], json!({ "number": 1, "high": 145 }), "{kind}");
        assert_eq!(saved["missing"], json!([]), "{kind}");

        // A later version with another method; the day before it keeps the first version.
        let mut hrr = lthr(172, "2026-03-01");
        hrr["method"] = json!("heart_rate_reserve");
        put(&app, &a, "heart_rate_running", hrr).await;
        let before = kind_on(&app, &a, "?date=2026-02-28", "heart_rate_running").await;
        assert_eq!((&before["method"], &before["effective_from"]), (&json!("lthr"), &json!("2026-01-01")), "{kind}");
        let after = kind_on(&app, &a, "?date=2026-03-01", "heart_rate_running").await;
        assert_eq!(after["method"], json!("heart_rate_reserve"), "{kind}");
        assert_eq!(after["zones"][0], json!({ "number": 1, "low": 120, "high": 134 }), "{kind}");
        let latest = kind_on(&app, &a, "", "heart_rate_running").await;
        assert_eq!(latest["effective_from"], json!("2026-03-01"), "{kind}");
        // Before any version, nothing.
        let earlier = kind_on(&app, &a, "?date=2025-12-31", "heart_rate_running").await;
        assert!(earlier.get("effective_from").is_none(), "{kind}: {earlier}");

        // Saving again on the same day replaces that day's version.
        put(&app, &a, "heart_rate_running", lthr(180, "2026-03-01")).await;
        let replaced = kind_on(&app, &a, "", "heart_rate_running").await;
        assert_eq!((&replaced["method"], &replaced["thresholds"]["lthr_bpm"]["value"]), (&json!("lthr"), &json!(180)));
        assert_eq!(zones::list(&test_db.pool, &a.scope()).await.unwrap().len(), 2, "{kind}");

        // Kinds are independent: cycling has its own threshold.
        assert!(kind_on(&app, &a, "", "heart_rate_cycling").await.get("zones").is_none(), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn refused_set_ups_name_their_fields() {
    for test_db in common::databases().await {
        let kind = test_db.kind;
        let app = common::app(&test_db.pool);
        let TwoUsers { a, .. } = common::two_users(&app).await;
        let fields = |err: &Value| -> Vec<String> {
            err["fields"].as_array().unwrap().iter().map(|f| f["field"].as_str().unwrap().to_owned()).collect()
        };
        let body = json!({
            "effective_from": "2999-01-01", "method": "coggan", "bounds": [1, 2, 3, 4],
            "thresholds": { "ftp_w": { "value": 250, "source": "manual" } },
        });
        let (status, err) = put(&app, &a, "heart_rate_other", body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}");
        assert_eq!(fields(&err), ["effective_from", "method", "thresholds.ftp_w", "bounds"], "{kind}");
        let (status, err) = put(&app, &a, "rowing", json!({ "effective_from": "2026-03-01", "method": "x" })).await;
        assert_eq!((status, fields(&err)), (StatusCode::BAD_REQUEST, vec!["kind".into(), "method".into()]), "{kind}");
        let (status, _) = call(&app, "GET", "/api/v1/zones?date=yesterday", token(&a), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn suggestions_change_the_zones_only_when_accepted() {
    for test_db in common::databases().await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let app = common::app(pool);
        let TwoUsers { a, .. } = common::two_users(&app).await;
        let (power, ftp) = (ZoneKind::Power, ThresholdName::FtpW);
        put(&app, &a, "heart_rate_cycling", lthr(165, "2026-01-01")).await;
        let mut hrr = lthr(165, "2026-01-01");
        hrr["method"] = json!("heart_rate_reserve");
        put(&app, &a, "heart_rate_cycling", hrr).await;

        // A threshold the kind doesn't keep is a job's mistake.
        let wrong = suggestion(power, ThresholdName::LthrBpm, 170, ThresholdSource::Garmin);
        assert!(zones::suggest(pool, &a.scope(), &wrong, 0).await.is_err(), "{kind}");

        // A newer suggestion replaces the pending one for the same threshold.
        let Suggested::Stored(first) = suggest(pool, &a, suggestion(power, ftp, 280, ThresholdSource::Workout)).await
        else {
            panic!("{kind}: not stored")
        };
        let Suggested::Stored(second) = suggest(pool, &a, suggestion(power, ftp, 292, ThresholdSource::Workout)).await
        else {
            panic!("{kind}: not stored")
        };
        let (_, all) = call(&app, "GET", "/api/v1/zones", token(&a), None).await;
        assert_eq!(all["suggestions"].as_array().unwrap().len(), 1, "{kind}: {all}");
        assert_eq!(all["suggestions"][0]["id"], json!(second), "{kind}");
        assert_eq!(all["suggestions"][0]["basis"], json!({ "best_5min_w": 331.0 }), "{kind}");
        assert!(all["suggestions"][0].get("current").is_none(), "{kind}: no FTP yet");
        let body = json!({ "effective_from": "2026-03-11" });
        let uri = format!("/api/v1/zone-suggestions/{first}/accept");
        assert_eq!(call(&app, "POST", &uri, token(&a), Some(body.clone())).await.0, StatusCode::NOT_FOUND, "{kind}");
        assert!(kind_on(&app, &a, "", "power").await.get("zones").is_none(), "{kind}: unchanged until accepted");

        // Accepting saves a version from the date with the new threshold, its source and date, and asks for the week
        // solve.
        let later = pulse_api::db::now_ms() + 86_400_000;
        let solved = pulse_api::jobs::repo::RunStatus::Ok;
        pulse_api::jobs::repo::finished(pool, &a.scope(), "week_solve", solved, None, 0, later).await.unwrap();
        assert!(!common::week_solve_due(pool, &a.scope()).await, "{kind}");
        let uri = format!("/api/v1/zone-suggestions/{second}/accept");
        let (status, accepted) = call(&app, "POST", &uri, token(&a), Some(body.clone())).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {accepted}");
        assert!(common::week_solve_due(pool, &a.scope()).await, "{kind}");
        assert_eq!(accepted["effective_from"], json!("2026-03-11"), "{kind}");
        assert_eq!(
            accepted["thresholds"]["ftp_w"],
            json!({ "value": 292, "source": "workout", "measured_on": "2026-03-10" }),
            "{kind}"
        );
        assert_eq!(accepted["zones"].as_array().unwrap().len(), 7, "{kind}");
        assert_eq!(call(&app, "POST", &uri, token(&a), Some(body)).await.0, StatusCode::NOT_FOUND, "{kind}");

        // The value in use isn't suggested again.
        assert_eq!(suggest(pool, &a, suggestion(power, ftp, 292, ThresholdSource::Test)).await, Suggested::Unchanged);

        // Accepting a heart rate threshold keeps the kind's method and its other thresholds.
        let cycling = ZoneKind::HeartRateCycling;
        let Suggested::Stored(max) =
            suggest(pool, &a, suggestion(cycling, ThresholdName::MaxHrBpm, 195, ThresholdSource::Garmin)).await
        else {
            panic!("{kind}: not stored")
        };
        let uri = format!("/api/v1/zone-suggestions/{max}/accept");
        let (_, accepted) = call(&app, "POST", &uri, token(&a), Some(json!({ "effective_from": "2026-03-12" }))).await;
        assert_eq!(accepted["method"], json!("heart_rate_reserve"), "{kind}");
        assert_eq!(accepted["thresholds"]["resting_hr_bpm"]["value"], json!(50), "{kind}");
        assert_eq!(accepted["thresholds"]["max_hr_bpm"]["value"], json!(195), "{kind}");
        let before = kind_on(&app, &a, "?date=2026-03-11", "heart_rate_cycling").await;
        assert_eq!(before["thresholds"]["max_hr_bpm"]["value"], json!(191), "{kind}: earlier days keep theirs");

        // Dismissed: gone, the zones as they were.
        let Suggested::Stored(other) = suggest(pool, &a, suggestion(power, ftp, 300, ThresholdSource::Race)).await
        else {
            panic!("{kind}: not stored")
        };
        let uri = format!("/api/v1/zone-suggestions/{other}/dismiss");
        assert_eq!(call(&app, "POST", &uri, token(&a), None).await.0, StatusCode::NO_CONTENT, "{kind}");
        assert_eq!(call(&app, "POST", &uri, token(&a), None).await.0, StatusCode::NOT_FOUND, "{kind}");
        assert_eq!(kind_on(&app, &a, "", "power").await["thresholds"]["ftp_w"]["value"], json!(292), "{kind}");

        // Garmin off: its pending suggestions are dismissed and new ones ignored; other sources still suggest.
        let pending =
            suggest(pool, &a, suggestion(cycling, ThresholdName::LthrBpm, 170, ThresholdSource::Garmin)).await;
        assert!(matches!(pending, Suggested::Stored(_)), "{kind}");
        let off = json!({ "update_from_garmin": false });
        let (status, saved) = call(&app, "PUT", "/api/v1/zone-preferences", token(&a), Some(off.clone())).await;
        assert_eq!((status, saved), (StatusCode::OK, off), "{kind}");
        let (_, all) = call(&app, "GET", "/api/v1/zones", token(&a), None).await;
        assert_eq!((&all["suggestions"], &all["update_from_garmin"]), (&json!([]), &json!(false)), "{kind}");
        assert_eq!(
            suggest(pool, &a, suggestion(cycling, ThresholdName::LthrBpm, 171, ThresholdSource::Garmin)).await,
            Suggested::GarminOff,
            "{kind}"
        );
        let test = suggest(pool, &a, suggestion(cycling, ThresholdName::LthrBpm, 171, ThresholdSource::Test)).await;
        assert!(matches!(test, Suggested::Stored(_)), "{kind}");
        test_db.close().await;
    }
}

/// An invented Garmin activity of `sport` on `date` (UTC), reaching `max_hr`.
fn ride_or_run(id: i64, sport: &str, date: &str, max_hr: f64) -> pulse_api::garmin::store::GarminActivity {
    let start = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .unwrap()
        .and_hms_opt(7, 0, 0)
        .unwrap()
        .and_utc()
        .timestamp_millis();
    pulse_api::garmin::store::GarminActivity {
        garmin_id: id,
        type_key: if sport == "run" { "running" } else { "cycling" }.to_owned(),
        sport: sport.to_owned(),
        name: None,
        start_at: start,
        utc_offset_min: Some(0),
        local_date: date.to_owned(),
        duration_s: 3_600.0,
        distance_m: None,
        avg_hr: Some(max_hr - 30.0),
        max_hr: Some(max_hr),
        avg_power: None,
        max_power: None,
        calories: None,
        fit_file: "none".to_owned(),
    }
}

#[tokio::test]
async fn max_and_resting_hr_are_derived_as_suggestions() {
    use pulse_api::garmin::parse::DailyMetrics;
    use pulse_api::garmin::store as garmin_store;
    use pulse_api::macrofactor::Zone;
    use pulse_api::zones::derive;

    for test_db in common::databases().await {
        let kind = test_db.kind;
        let pool = &test_db.pool;
        let app = common::app(pool);
        let TwoUsers { a, b } = common::two_users(&app).await;
        let today = chrono::NaiveDate::from_ymd_opt(2027, 3, 10).unwrap();
        let now = 1_805_000_000_000;

        // Three runs in the year, the highest 189; two rides, too few; an old run outside the 12 months.
        for (id, sport, date, hr) in [
            (1, "run", "2026-06-01", 183.0),
            (2, "run", "2026-11-20", 189.0),
            (3, "run", "2027-03-01", 186.0),
            (4, "bike", "2027-02-01", 181.0),
            (5, "bike", "2027-02-02", 182.0),
            (6, "run", "2025-12-01", 199.0),
        ] {
            garmin_store::save_activity(pool, &a.scope(), &ride_or_run(id, sport, date, hr), 1).await.unwrap();
        }
        for (day, rest) in [(2, 40), (4, 49), (8, 51), (9, 52), (10, 53)] {
            let mut m = DailyMetrics::empty(chrono::NaiveDate::from_ymd_opt(2027, 3, day).unwrap());
            m.resting_hr = Some(rest);
            garmin_store::save_day(pool, &a.scope(), &m, 1).await.unwrap();
        }

        let report = derive::derive(pool, &a.scope(), today, &Zone::utc(), now).await.unwrap();
        // Max HR for running; resting HR (51, the four nights from the 4th) for each heart rate kind.
        assert_eq!(report.suggested, 4, "{kind}");
        let (_, zones) = call(&app, "GET", "/api/v1/zones", token(&a), None).await;
        let suggestions = zones["suggestions"].as_array().unwrap();
        let max = suggestions.iter().find(|s| s["threshold"] == "max_hr_bpm").unwrap();
        assert_eq!(
            (&max["kind"], &max["value"], &max["source"], &max["derived"], &max["detected_on"]),
            (
                &json!("heart_rate_running"),
                &json!(189),
                &json!("workout"),
                &json!("highest_seen"),
                &json!("2026-11-20")
            ),
            "{kind}: {max}"
        );
        assert_eq!(max["basis"], json!({ "days": 365.0, "activities": 3.0 }), "{kind}");
        let rest: Vec<&Value> = suggestions.iter().filter(|s| s["threshold"] == "resting_hr_bpm").collect();
        assert_eq!(rest.len(), 3, "{kind}");
        assert!(rest.iter().all(|s| s["value"] == 51 && s["derived"] == "sleep_average"), "{kind}: {rest:?}");

        // Accepting keeps how it was worked out on the threshold.
        let id = max["id"].as_str().unwrap();
        let (status, accepted) = call(
            &app,
            "POST",
            &format!("/api/v1/zone-suggestions/{id}/accept"),
            token(&a),
            Some(json!({ "effective_from": "2026-12-01" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{kind}: {accepted}");
        assert_eq!(
            accepted["thresholds"]["max_hr_bpm"],
            json!({ "value": 189, "source": "workout", "measured_on": "2026-11-20", "derived": "highest_seen", "days": 365 }),
            "{kind}"
        );

        // The next day's run suggests nothing new: the same values, already suggested or in use.
        let again = derive::derive(pool, &a.scope(), today, &Zone::utc(), now + 1).await.unwrap();
        assert_eq!(again.suggested, 0, "{kind}");

        // The other user has no data: nothing to do, nothing suggested.
        let none = derive::derive(pool, &b.scope(), today, &Zone::utc(), now).await.unwrap();
        assert_eq!((none.had_data, none.suggested), (false, 0), "{kind}");
        let (_, theirs) = call(&app, "GET", "/api/v1/zones", token(&b), None).await;
        assert_eq!(theirs["suggestions"], json!([]), "{kind}");
    }
}

#[tokio::test]
async fn a_test_or_race_names_its_protocol() {
    for test_db in common::databases().await {
        let kind = test_db.kind;
        let app = common::app(&test_db.pool);
        let TwoUsers { a, .. } = common::two_users(&app).await;

        let ftp = |source: &str, protocol: &str| {
            json!({
                "effective_from": "2026-03-01", "method": "coggan",
                "thresholds": { "ftp_w": { "value": 285, "source": source, "measured_on": "2026-02-03", "protocol": protocol } },
            })
        };
        let (status, saved) = put(&app, &a, "power", ftp("test", "ramp")).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {saved}");
        assert_eq!(saved["thresholds"]["ftp_w"]["protocol"], "ramp", "{kind}");
        let pace = json!({
            "effective_from": "2026-03-01", "method": "threshold_pace",
            "thresholds": { "threshold_pace_s_per_km": { "value": 260, "source": "race", "protocol": "10k" } },
        });
        let (status, saved) = put(&app, &a, "run_pace", pace).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {saved}");
        assert_eq!(saved["thresholds"]["threshold_pace_s_per_km"]["protocol"], "10k", "{kind}");

        // A race distance on a test, a protocol on a manual value, and a test FTP doesn't take.
        for (source, protocol) in [("test", "10k"), ("manual", "ramp"), ("test", "30_min")] {
            let (status, refused) = put(&app, &a, "power", ftp(source, protocol)).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}: {source} {protocol}");
            assert_eq!(refused["fields"][0]["field"], "thresholds.ftp_w.protocol", "{kind}: {refused}");
        }
        // Derived only on the threshold it gives, from Pulse.
        let derived = json!({
            "effective_from": "2026-03-01", "method": "lthr",
            "thresholds": { "lthr_bpm": { "value": 170, "source": "workout", "derived": "highest_seen", "days": 365 } },
        });
        let (status, refused) = put(&app, &a, "heart_rate_running", derived).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}");
        assert_eq!(refused["fields"][0]["field"], "thresholds.lthr_bpm.derived", "{kind}: {refused}");
    }
}
