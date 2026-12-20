//! `/api/v1/days/{date}…` through the router, on SQLite and Postgres: an invented user with 40 days of invented Garmin
//! days, a night, steps, a run, meals, a weigh-in and a strength session from the phone, routines and a check-in;
//! each screen's scores and generated sentences, the Week, Month and 6M ranges, and a user with no data at all. Every
//! value is invented.

mod common;

use axum::Router;
use axum::http::StatusCode;
use chrono::{NaiveDate, TimeDelta};
use common::{TestDb, call, text};
use pulse_api::garmin::DailyMetrics;
use pulse_api::garmin::parse::{SleepLevel, SleepSpan};
use pulse_api::garmin::store;
use pulse_api::load_state;
use pulse_api::scope::UserScope;
use pulse_api::strain;
use serde_json::{Value, json};

const DATE: &str = "2026-03-04";
const ZONE: &str = "time_zone=Europe/Paris";

struct Setup {
    db: TestDb,
    app: Router,
    token: String,
    scope: UserScope,
}

async fn setups() -> Vec<Setup> {
    let mut all = Vec::new();
    for db in common::databases().await {
        let app = common::app(&db.pool);
        let session = common::sign_up(&app, "days@example.com", None).await;
        let token = text(&session, "access_token");
        let scope = UserScope::system(text(&session["account"], "id"));
        all.push(Setup { db, app, token, scope });
    }
    all
}

impl Setup {
    async fn get(&self, uri: &str) -> Value {
        let (status, body) = call(&self.app, "GET", uri, Some(&self.token), None).await;
        assert_eq!(status, StatusCode::OK, "{}: {uri}: {body}", self.db.kind);
        body
    }

    async fn upload(&self, samples: Value) {
        let batch = json!({ "source": "health_connect", "samples": samples });
        let (status, result) = call(&self.app, "POST", "/api/v1/health/samples", Some(&self.token), Some(batch)).await;
        assert_eq!(status, StatusCode::OK, "{result}");
        assert!(result["rejected"].as_array().unwrap().is_empty(), "{result}");
    }

    /// 40 invented Garmin days up to `DATE`: nights of about 7.5 h from 23:00 local (UTC+1), HRV around 60 ms,
    /// resting heart rate around 50, stress around 30, 8,000 steps; `DATE` itself a little better than usual.
    async fn seed_garmin(&self) {
        let last = NaiveDate::parse_from_str(DATE, "%Y-%m-%d").unwrap();
        for i in 0..40 {
            let d = last - TimeDelta::days(i);
            let wobble = [0, 3, -2, 5, -4, 1, -1][i as usize % 7];
            let mut m = DailyMetrics::empty(d);
            let bed =
                d.and_hms_opt(22, 0, 0).unwrap().and_utc().timestamp_millis() - 86_400_000 + i64::from(wobble) * 60_000;
            let asleep = 27_000 + i64::from(wobble) * 120;
            m.hrv_ms = Some(if i == 0 { 68.0 } else { 60.0 + f64::from(wobble) });
            m.resting_hr = Some(if i == 0 { 48 } else { 50 + i64::from(wobble) / 2 });
            m.stress_avg = Some(30 + i64::from(wobble));
            m.body_battery_high = Some(80);
            m.sleep_seconds = Some(asleep);
            m.sleep_deep_seconds = Some(5_400);
            m.sleep_rem_seconds = Some(6_000);
            m.sleep_light_seconds = Some(asleep - 11_400);
            m.sleep_awake_seconds = Some(1_200);
            m.sleep_start_at = Some(bed);
            m.sleep_end_at = Some(bed + (asleep + 1_200) * 1000);
            m.sleep_utc_offset_min = Some(60);
            m.steps = Some(8_000);
            if i == 0 {
                // The night's detail: an invented timeline (light, deep, a wake, REM), the lowest heart rate and the
                // breathing rate.
                let at = |minutes: i64| bed + minutes * 60_000;
                m.sleep_stages = Some(vec![
                    SleepSpan { stage: SleepLevel::Light, start_at: at(0), end_at: at(40) },
                    SleepSpan { stage: SleepLevel::Deep, start_at: at(40), end_at: at(130) },
                    SleepSpan { stage: SleepLevel::Awake, start_at: at(130), end_at: at(140) },
                    SleepSpan { stage: SleepLevel::Rem, start_at: at(140), end_at: at(240) },
                ]);
                m.sleep_lowest_hr = Some(46);
                m.sleep_lowest_hr_at = Some(at(190));
                m.sleep_respiration_avg = Some(14.2);
            }
            store::save_day(&self.db.pool, &self.scope, &m, 1).await.unwrap();
        }
    }

    /// The day's phone data: steps, a run, a strength session titled with a routine, two meals and a weigh-in.
    async fn seed_day(&self) {
        let routine = json!({ "name": "Invented Push", "usual_minutes": 50, "exercises": [
            { "name": "Bench Press", "sets": 4, "reps_min": 6, "reps_max": 8 },
            { "name": "Overhead Press", "sets": 3, "reps_min": 8, "reps_max": 10 } ] });
        let (status, body) = call(&self.app, "POST", "/api/v1/routines", Some(&self.token), Some(routine)).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        let legs = json!({ "name": "Invented Legs", "exercises": [
            { "name": "Back Squat", "sets": 4, "reps_min": 5, "reps_max": 6 } ] });
        let (status, body) = call(&self.app, "POST", "/api/v1/routines", Some(&self.token), Some(legs)).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        self.upload(json!([
            { "record_id": "steps-1", "kind": "steps", "start": "2026-03-04T07:00:00Z", "end": "2026-03-04T11:00:00Z",
              "utc_offset_min": 60, "steps": { "count": 6000 } },
            { "record_id": "run-1", "kind": "workout", "start": "2026-03-04T08:00:00Z", "end": "2026-03-04T09:00:00Z",
              "utc_offset_min": 60, "workout": { "activity_type": "running", "title": "Invented run" } },
            { "record_id": "lift-1", "kind": "workout", "start": "2026-03-04T17:00:00Z", "end": "2026-03-04T17:50:00Z",
              "utc_offset_min": 60, "workout": { "activity_type": "strength_training", "title": "Invented Push" } },
            { "record_id": "meal-1", "kind": "nutrition", "start": "2026-03-04T07:30:00Z", "utc_offset_min": 60,
              "nutrition": { "meal_type": "breakfast", "energy_kcal": 600, "protein_g": 40, "carbohydrate_g": 80 } },
            { "record_id": "meal-2", "kind": "nutrition", "start": "2026-03-04T12:30:00Z", "utc_offset_min": 60,
              "nutrition": { "meal_type": "lunch", "energy_kcal": 900, "protein_g": 50, "carbohydrate_g": 110 } },
            { "record_id": "meal-3", "kind": "nutrition", "start": "2026-03-04T12:45:00Z", "utc_offset_min": 60,
              "nutrition": { "meal_type": "lunch", "energy_kcal": 200, "protein_g": 5, "carbohydrate_g": 30 } },
            { "record_id": "weight-1", "kind": "weight", "start": "2026-03-04T06:20:00Z", "utc_offset_min": 60,
              "weight": { "kg": 72.0 } },
        ]))
        .await;
        let check_in = json!({ "utc_offset_min": 60, "alcohol_drinks": 2, "ill": false });
        let uri = format!("/api/v1/check-ins/{DATE}");
        let (status, body) = call(&self.app, "PUT", &uri, Some(&self.token), Some(check_in)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"))
}

#[tokio::test]
async fn today_assembles_every_score() {
    for s in setups().await {
        s.seed_garmin().await;
        s.seed_day().await;
        let kind = s.db.kind;
        let day = s.get(&format!("/api/v1/days/{DATE}?{ZONE}")).await;
        assert_eq!(day["date"], json!(DATE), "{kind}");

        let r = &day["recovery"];
        assert_eq!(r["status"], json!("scored"), "{kind}: {r}");
        let score = num(&r["score"]);
        assert!((0.0..=100.0).contains(&score), "{kind}: {r}");
        assert!(r["level"].is_string() && r["title"].is_string(), "{kind}: {r}");
        assert_eq!(r["hrv_ms"], json!(68.0), "{kind}");
        assert!(num(&r["hrv_change_pct"]) > 0.0, "{kind}: a better night than usual: {r}");
        assert!(num(&r["resting_hr_change"]) < 0.0, "{kind}: {r}");
        assert_eq!(r["asleep_s"], json!(27_000.0), "{kind}");

        let strain = &day["strain"];
        assert!(num(&strain["strain"]) > 0.0, "{kind}: {strain}");
        assert!(strain["target"]["low"].is_number(), "{kind}: a scored recovery gives a target: {strain}");
        assert_eq!(strain["missing"], json!([]), "{kind}: the phone's steps count");

        let sleep = &day["sleep"];
        assert_eq!(sleep["status"], json!("scored"), "{kind}: {sleep}");
        assert!(num(&sleep["need_s"]) > 0.0, "{kind}");

        let fuel = &day["fuel"];
        assert_eq!(fuel["provisional"], json!(false), "{kind}: the day is over: {fuel}");
        assert!(fuel["score"].is_number(), "{kind}: {fuel}");
        assert_eq!(fuel["energy_kcal"], json!(1700.0), "{kind}");
        assert!(fuel["energy_target_kcal"].is_number(), "{kind}: from the weigh-in: {fuel}");

        let muscles = &day["muscles"];
        assert!(muscles["overall"]["readiness"].is_number(), "{kind}: the session loaded the muscles: {muscles}");

        let kinds: Vec<&str> =
            day["timeline"].as_array().unwrap().iter().map(|i| i["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["sleep", "meals", "activity", "activity"], "{kind}: by start: {}", day["timeline"]);
        let meals = &day["timeline"][1];
        assert_eq!(meals["meals"], json!(2), "{kind}: lunch's two entries are one meal");
        assert_eq!(
            meals["meal_details"],
            json!([
                { "start_at": "2026-03-04T07:30:00Z", "meal_type": "breakfast" },
                { "start_at": "2026-03-04T12:30:00Z", "meal_type": "lunch" },
            ]),
            "{kind}: each meal's start and type"
        );
        assert_eq!(day["timeline"][0]["sources"], json!(["garmin"]), "{kind}");
        assert_eq!(day["timeline"][0]["score"], sleep["score"], "{kind}");

        // "For you": the recovery card leads, with form from the training load; no fuel card on a day that is over.
        let insights = day["insights"].as_array().unwrap();
        assert_eq!(insights[0]["id"], json!("recovery_target"), "{kind}: {insights:?}");
        assert_eq!(insights[0]["link"], json!("recovery"), "{kind}");
        assert_eq!(insights[0]["based_on"], json!(["recovery", "training_load"]), "{kind}");
        let text = insights[0]["text"].as_str().unwrap();
        assert!(text.starts_with(&format!("Recovery is {score} and form is ")), "{kind}: {text}");
        assert!(insights.iter().all(|i| i["id"] != json!("fuel_to_go")), "{kind}: {insights:?}");
        s.db.close().await;
    }
}

#[tokio::test]
async fn recovery_strain_and_sleep_details() {
    for s in setups().await {
        s.seed_garmin().await;
        s.seed_day().await;
        let kind = s.db.kind;

        let r = s.get(&format!("/api/v1/days/{DATE}/recovery?{ZONE}")).await;
        assert_eq!(r["status"], json!("scored"), "{kind}: {r}");
        let inputs: Vec<&str> =
            r["components"].as_array().unwrap().iter().map(|c| c["input"].as_str().unwrap()).collect();
        assert_eq!(inputs, ["hrv", "resting_hr", "sleep", "stress"], "{kind}");
        let weights: f64 = r["components"].as_array().unwrap().iter().map(|c| num(&c["weight"])).sum();
        assert!((weights - 1.0).abs() < 1e-9, "{kind}");
        assert!(num(&r["components"][0]["z"]) > 0.0, "{kind}: HRV above its baseline");
        assert_eq!(r["components"][0]["value"], json!(68.0), "{kind}");
        assert!(r["reason"].is_string() && r["strain_target"]["high"].is_number(), "{kind}: {r}");
        assert_eq!(r["signals"].as_array().unwrap().len(), 4, "{kind}");
        assert_eq!(r["hrv"]["days"].as_array().unwrap().len(), 14, "{kind}");
        assert_eq!(r["hrv"]["days"][13], json!({ "date": DATE, "value": 68.0 }), "{kind}");
        assert!(r["hrv"]["low"].is_number() && r["hrv"]["high"].is_number(), "{kind}: the normal range");
        let history = r["history"].as_array().unwrap();
        assert_eq!(history.len(), 7, "{kind}");
        assert_eq!(history[6]["score"], r["score"], "{kind}");
        assert!(history.iter().all(|d| d["status"] == json!("scored")), "{kind}: {r}");
        let note = &r["history_note"];
        assert!(note["text"].is_string() && note["based_on"][0] == json!("recovery"), "{kind}: {note}");
        // Two drinks checked in: the alcohol row, from the check-in alone without earlier drinking mornings.
        let factors = r["factors"].as_array().unwrap();
        assert_eq!(factors.len(), 1, "{kind}: no meal before bed, no hard day: {factors:?}");
        assert_eq!(
            factors[0],
            json!({ "kind": "alcohol", "title": "2 drinks", "text": "From this morning’s check-in", "effect": "neutral",
                    "drinks": 2, "based_on": ["check_in"] }),
            "{kind}"
        );

        let st = s.get(&format!("/api/v1/days/{DATE}/strain?{ZONE}")).await;
        let activities = st["activities"].as_array().unwrap();
        assert_eq!(activities.len(), 2, "{kind}: {st}");
        assert_eq!(activities[0]["sport"], json!("run"), "{kind}");
        assert_eq!(activities[0]["tss_method"], json!("effort"), "{kind}: no thresholds set");
        assert_eq!(activities[0]["sources"], json!(["health_connect"]), "{kind}");
        // The steps' 4 hours overlap the run's hour: three quarters count.
        assert_eq!(st["steps"], json!(4500.0), "{kind}");
        // The steps' share: the day's strain less the strain of the activities' TSS alone.
        let without = strain::from_tss(num(&st["tss"]) - num(&st["steps_tss"]), &strain::Settings::default());
        assert!((num(&st["steps_strain"]) - (num(&st["strain"]) - without)).abs() < 1e-9, "{kind}: {st}");
        assert!(num(&st["steps_strain"]) > 0.0, "{kind}: {st}");
        let points = st["through_day"].as_array().unwrap();
        assert_eq!(points[0]["strain"], json!(0.0), "{kind}");
        let last = num(&points[points.len() - 1]["strain"]);
        assert!((last - num(&st["strain"])).abs() < 1e-9, "{kind}: the chart ends on the day's strain: {st}");
        assert!(points.windows(2).all(|w| num(&w[1]["strain"]) >= num(&w[0]["strain"])), "{kind}");
        assert!(num(&st["load"]["fitness"]) > 0.0 && st["load"]["ramp"].is_number(), "{kind}: {}", st["load"]);
        // The training-load state from the ramp and form, by the default thresholds.
        let load = &st["load"];
        let state =
            load_state::classify(Some(num(&load["ramp"])), num(&load["form"]), &load_state::Settings::default());
        assert_eq!(load["state"], serde_json::to_value(state).unwrap(), "{kind}: {load}");
        assert_eq!(st["history"].as_array().unwrap().len(), 7, "{kind}");
        assert_eq!(st["heart_rate_zones"], json!([]), "{kind}: no recording with heart rate");
        let target = &st["target_note"];
        assert!(target["text"].as_str().unwrap().contains("target"), "{kind}: {target}");
        assert_eq!(target["based_on"], json!(["recovery", "strain"]), "{kind}");

        let sl = s.get(&format!("/api/v1/days/{DATE}/sleep?{ZONE}")).await;
        assert_eq!(sl["status"], json!("scored"), "{kind}: {sl}");
        assert_eq!(sl["night"]["asleep_s"], json!(27_000.0), "{kind}");
        assert_eq!(sl["night"]["light_s"], json!(15_600.0), "{kind}");
        let stages: Vec<&str> =
            sl["night"]["stages"].as_array().unwrap().iter().map(|x| x["stage"].as_str().unwrap()).collect();
        assert_eq!(stages, ["light", "deep", "awake", "rem"], "{kind}: {sl}");
        assert_eq!(sl["night"]["stages"][0]["start"], sl["night"]["bed_at"], "{kind}");
        assert_eq!(sl["night"]["awake_count"], json!(1), "{kind}: counted from the timeline");
        for stage in ["deep_usual", "rem_usual", "light_usual"] {
            assert_eq!(sl["night"][stage], json!("normal"), "{kind}: {stage}: {sl}");
        }
        assert_eq!(sl["lowest_hr"], json!(46.0), "{kind}");
        assert!(sl["lowest_hr_at"].as_str().unwrap().ends_with("Z"), "{kind}: {sl}");
        assert_eq!(sl["breathing_rate"], json!(14.2), "{kind}");
        let efficiency = num(&sl["night"]["efficiency"]);
        assert!((efficiency - 27_000.0 / 28_200.0).abs() < 1e-9, "{kind}: {sl}");
        assert!(sl["need"]["baseline_learned"].is_boolean(), "{kind}");
        assert!(num(&sl["tonight"]["need"]["total_s"]) > 0.0, "{kind}");
        assert_eq!(sl["tonight"]["need"]["strain"], st["strain"], "{kind}: tonight's need reads today's strain");
        let bed_by = sl["tonight"]["bed_by"].as_str().unwrap();
        assert_eq!(bed_by.len(), 5, "{kind}: {bed_by}");
        assert!(sl["tonight"]["wake"].as_str().unwrap().starts_with("06:"), "{kind}: {sl}");
        assert_eq!(sl["consistency"].as_array().unwrap().len(), 7, "{kind}");
        assert!(num(&sl["drift_min"]) < 10.0, "{kind}: a regular week");
        assert_eq!(sl["hrv_ms"], json!(68.0), "{kind}");
        let consistency = sl["consistency_note"]["text"].as_str().unwrap();
        assert!(consistency.starts_with("Your bedtimes stayed within "), "{kind}: a regular week: {consistency}");
        assert_eq!(sl["overnight_note"]["based_on"], json!(["hrv", "resting_hr"]), "{kind}: {}", sl["overnight_note"]);
        let overnight = sl["overnight_note"]["text"].as_str().unwrap();
        assert!(
            overnight.contains("under your usual") && overnight.contains("above your usual"),
            "{kind}: {overnight}"
        );
        s.db.close().await;
    }
}

#[tokio::test]
async fn train_shows_muscles_the_week_and_the_routines() {
    for s in setups().await {
        s.seed_garmin().await;
        s.seed_day().await;
        let kind = s.db.kind;
        let t = s.get(&format!("/api/v1/days/{DATE}/train?{ZONE}")).await;
        // A past date is scored at its end: local midnight in Paris is 23:00 UTC.
        assert_eq!(t["at"], json!("2026-03-04T23:00:00Z"), "{kind}");
        let muscles = t["muscles"].as_array().unwrap();
        assert_eq!(muscles.len(), 16, "{kind}");
        let readiness: Vec<f64> = muscles.iter().map(|m| num(&m["readiness"])).collect();
        assert!(readiness.windows(2).all(|w| w[0] <= w[1]), "{kind}: lowest first");
        let chest = muscles.iter().find(|m| m["muscle"] == json!("chest")).unwrap();
        assert!(num(&chest["readiness"]) < 80.0, "{kind}: {chest}");
        assert_eq!(chest["estimated"], json!(true), "{kind}: template sets");
        assert!(chest["range"]["low"].is_number(), "{kind}");
        assert_eq!(chest["last_trained"], json!(DATE), "{kind}");
        assert_eq!(chest["last_activity"], json!("Bench Press"), "{kind}: {chest}");
        assert!(chest["ready_at"].as_str().unwrap() > "2026-03-04T23:00:00Z", "{kind}");
        // The phone's run has no distance, so it loads nothing and says so.
        let calves = muscles.iter().find(|m| m["muscle"] == json!("calves")).unwrap();
        assert!(calves.get("last_trained").is_none(), "{kind}: {calves}");
        assert!(t["missing"].as_array().unwrap().contains(&json!("run_distance")), "{kind}: {}", t["missing"]);
        let biceps = muscles.iter().find(|m| m["muscle"] == json!("biceps")).unwrap();
        assert_eq!(biceps["readiness"], json!(100.0), "{kind}");
        assert!(biceps.get("last_trained").is_none() && biceps.get("ready_at").is_none(), "{kind}: {biceps}");

        assert!(t["overall"]["readiness"].is_number(), "{kind}");
        assert_eq!(
            t["next_routine"]["name"],
            json!("Invented Legs"),
            "{kind}: Push was done today: {}",
            t["next_routine"]
        );
        assert!(t.get("next_routine").unwrap().get("est_strain").is_none(), "{kind}: Legs has no usual length");
        assert_eq!(
            t["next_routine"]["advice"],
            json!({ "text": "Every muscle it trains is ready.", "based_on": ["muscle_readiness", "routine"] }),
            "{kind}: nothing trained the legs"
        );

        let week = &t["weekly_sets"];
        assert_eq!((week["from"].as_str(), week["to"].as_str()), (Some("2026-03-02"), Some(DATE)), "{kind}");
        let chest_sets = week["groups"].as_array().unwrap().iter().find(|g| g["group"] == json!("chest")).unwrap();
        assert!(num(&chest_sets["sets"]) > 0.0, "{kind}: {week}");
        let note = week["note"]["text"].as_str().unwrap();
        assert!(note.contains("under the growth range of 10–20 hard sets this week"), "{kind}: {note}");
        assert!(note.ends_with("by Sunday."), "{kind}: a Wednesday: {note}");

        let previews = t["routines"].as_array().unwrap();
        assert_eq!(previews.len(), 2, "{kind}");
        let push = previews.iter().find(|p| p["name"] == json!("Invented Push")).unwrap();
        let after_chest = push["after"].as_array().unwrap().iter().find(|a| a["muscle"] == json!("chest")).unwrap();
        assert!(num(&after_chest["readiness"]) < num(&chest["readiness"]), "{kind}: pushing again tires the chest");
        assert_eq!(t["unmapped"], json!([]), "{kind}");
        s.db.close().await;
    }
}

#[tokio::test]
async fn train_previews_a_session_as_each_routine() {
    for s in setups().await {
        s.seed_garmin().await;
        s.seed_day().await;
        let kind = s.db.kind;
        let list = s.get(&format!("/api/v1/strength-sessions?from={DATE}&to={DATE}&{ZONE}")).await;
        let session = &list["sessions"][0];
        let id = session["id"].as_str().unwrap();
        let plain = s.get(&format!("/api/v1/days/{DATE}/train?{ZONE}")).await;
        let t = s.get(&format!("/api/v1/days/{DATE}/train?{ZONE}&session_id={id}")).await;
        // The screen's own parts don't change; only the previews do.
        assert_eq!(t["muscles"], plain["muscles"], "{kind}");
        assert_eq!(t["weekly_sets"], plain["weekly_sets"], "{kind}");

        let preview = |day: &Value, name: &str| {
            day["routines"].as_array().unwrap().iter().find(|p| p["name"] == json!(name)).unwrap().clone()
        };
        let chest_after = |p: &Value| {
            num(&p["after"].as_array().unwrap().iter().find(|a| a["muscle"] == json!("chest")).unwrap()["readiness"])
        };
        // 50 minutes against Push's usual 50: scaled, at 1. Legs has no usual length, so nothing scales it.
        let push = preview(&t, "Invented Push");
        assert_eq!(push["scale"], json!(1.0), "{kind}: {push}");
        assert!(preview(&t, "Invented Legs").get("scale").is_none(), "{kind}");
        assert!(preview(&plain, "Invented Push").get("scale").is_none(), "{kind}: without a session");
        // The session was Push already: previewed as itself, it doesn't count twice.
        let chest_now =
            num(&t["muscles"].as_array().unwrap().iter().find(|m| m["muscle"] == json!("chest")).unwrap()["readiness"]);
        assert!(chest_after(&push) > chest_after(&preview(&plain, "Invented Push")), "{kind}: {push}");
        assert!((chest_after(&push) - chest_now).abs() < 1e-9, "{kind}: as the session is counted now: {push}");

        // A session the user doesn't have.
        let uri = format!("/api/v1/days/{DATE}/train?{ZONE}&session_id=health_connect:nobody");
        let (status, body) = call(&s.app, "GET", &uri, Some(&s.token), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{kind}: {body}");
        s.db.close().await;
    }
}

#[tokio::test]
async fn week_month_and_six_month_ranges() {
    for s in setups().await {
        s.seed_garmin().await;
        s.seed_day().await;
        let kind = s.db.kind;
        let range = |part: &str, range: &str| format!("/api/v1/days/{DATE}/{part}/range?range={range}&{ZONE}");
        let values = |points: &Value| -> Vec<Option<f64>> {
            points.as_array().unwrap().iter().map(|p| p["value"].as_f64()).collect()
        };

        // Recovery: each point's score is the morning's; the mean, its band and the levels over the range.
        let day = s.get(&format!("/api/v1/days/{DATE}/recovery?{ZONE}")).await;
        let week = s.get(&range("recovery", "week")).await;
        assert_eq!((&week["range"], &week["from"], &week["to"]), (&json!("week"), &json!("2026-02-26"), &json!(DATE)));
        let history = values(&week["history"]);
        assert_eq!(history.len(), 7, "{kind}");
        let day_scores: Vec<Option<f64>> =
            day["history"].as_array().unwrap().iter().map(|d| d["score"].as_f64()).collect();
        assert_eq!(history, day_scores, "{kind}: the week's points are the Day tab's last 7 days");
        let mean = history.iter().flatten().sum::<f64>() / history.iter().flatten().count() as f64;
        assert_eq!(num(&week["score"]), mean.round(), "{kind}: {week}");
        assert_eq!(week["scored"], json!(7), "{kind}");
        let levels = &week["levels"];
        assert_eq!(num(&levels["green"]) + num(&levels["yellow"]) + num(&levels["red"]), 7.0, "{kind}: {levels}");
        let inputs: Vec<&str> =
            week["components"].as_array().unwrap().iter().map(|c| c["input"].as_str().unwrap()).collect();
        assert_eq!(inputs, ["hrv", "resting_hr", "sleep", "stress"], "{kind}");
        assert!(week["components"][0].get("baseline").is_none(), "{kind}");
        assert_eq!(week["hrv"]["points"][6], json!({ "from": DATE, "to": DATE, "value": 68.0 }), "{kind}");
        assert!((num(&week["hrv"]["mean"]) - 430.0 / 7.0).abs() < 1e-9, "{kind}: {}", week["hrv"]);
        assert_eq!((&week["hrv"]["low"], &week["hrv"]["high"]), (&day["hrv"]["low"], &day["hrv"]["high"]), "{kind}");
        let month = s.get(&range("recovery", "month")).await;
        assert_eq!(month["history"].as_array().unwrap().len(), 30, "{kind}");
        assert_eq!(month["resting_hr"]["points"].as_array().unwrap().len(), 30, "{kind}");
        let six = s.get(&range("recovery", "six_months")).await;
        let points = six["hrv"]["points"].as_array().unwrap();
        assert_eq!(points.len(), 26, "{kind}");
        assert_eq!(points[25]["from"], json!("2026-02-26"), "{kind}: a week a point");
        let last_week = [68.0, 59.0, 61.0, 56.0, 65.0, 58.0, 63.0];
        let expected = last_week.iter().sum::<f64>() / 7.0;
        assert!((num(&points[25]["value"]) - expected).abs() < 1e-9, "{kind}: the week's mean: {}", points[25]);
        assert!(points[0].get("value").is_none(), "{kind}: no nights that far back");
        assert_eq!(six["from"], json!("2025-09-04"), "{kind}");

        // Strain: the mean day, the activities by type, and the same training load as the Day tab.
        let st_day = s.get(&format!("/api/v1/days/{DATE}/strain?{ZONE}")).await;
        let st = s.get(&range("strain", "week")).await;
        let history = values(&st["history"]);
        assert_eq!(history.len(), 7, "{kind}");
        assert_eq!(history[6], st_day["strain"].as_f64(), "{kind}");
        let mean = history.iter().flatten().sum::<f64>() / 7.0;
        assert!((num(&st["strain"]) - mean).abs() < 1e-9, "{kind}: {st}");
        let totals = st["activities"].as_array().unwrap();
        assert_eq!(totals.len(), 2, "{kind}: {totals:?}");
        assert!(num(&totals[0]["tss"]) >= num(&totals[1]["tss"]), "{kind}: the most stress first: {totals:?}");
        let run = totals.iter().find(|t| t["sport"] == json!("run")).unwrap();
        assert_eq!((&run["count"], &run["duration_s"]), (&json!(1), &json!(3600.0)), "{kind}");
        assert_eq!(run["strain"], st_day["activities"][0]["strain"], "{kind}");
        assert_eq!(st["load"], st_day["load"], "{kind}: training load doesn't move with the range");
        // Garmin's 8,000 steps on the other days, the phone's 4,500 outside the run on the date.
        assert!((num(&st["steps"]) - (6.0 * 8_000.0 + 4_500.0) / 7.0).abs() < 1e-9, "{kind}: {st}");
        assert_eq!(st["missing"], json!([]), "{kind}");
        let six = s.get(&range("strain", "six_months")).await;
        assert_eq!(six["history"].as_array().unwrap().len(), 26, "{kind}");
        assert_eq!(six["load"], st_day["load"], "{kind}");

        // Sleep: the mean night, the usual times, and each point's.
        let sl = s.get(&range("sleep", "week")).await;
        assert_eq!((&sl["nights"], &sl["scored"]), (&json!(7), &json!(7)), "{kind}: {sl}");
        let asleep = 27_000.0 + 120.0 * [0.0, 3.0, -2.0, 5.0, -4.0, 1.0, -1.0].iter().sum::<f64>() / 7.0;
        assert!((num(&sl["asleep_s"]) - asleep).abs() < 1e-9, "{kind}: {sl}");
        assert_eq!((&sl["deep_s"], &sl["awake_s"]), (&json!(5_400.0), &json!(1_200.0)), "{kind}");
        assert!(sl["bed"].as_str().unwrap().starts_with("23:"), "{kind}: {sl}");
        assert!(sl["wake"].as_str().unwrap().starts_with("06:"), "{kind}: {sl}");
        assert!(num(&sl["drift_min"]) < 10.0, "{kind}: a regular week");
        let nights = sl["consistency"].as_array().unwrap();
        assert_eq!(nights.len(), 7, "{kind}");
        assert_eq!(nights[6]["from"], json!(DATE), "{kind}");
        assert_eq!(nights[6]["bed"], json!("23:00"), "{kind}: {}", nights[6]);
        assert!(num(&sl["need_s"]) > 0.0 && num(&sl["efficiency"]) < 1.0, "{kind}");
        let month = s.get(&range("sleep", "month")).await;
        assert_eq!(month["nights"], json!(30), "{kind}");
        let six = s.get(&range("sleep", "six_months")).await;
        assert_eq!(six["nights"], json!(40), "{kind}");
        let weeks = six["consistency"].as_array().unwrap();
        assert_eq!(weeks.len(), 26, "{kind}");
        assert!(weeks[0].get("bed").is_none() && weeks[25]["bed"].is_string(), "{kind}");
        s.db.close().await;
    }
}

#[tokio::test]
async fn ranges_with_no_data_and_refused_ranges() {
    for s in setups().await {
        let kind = s.db.kind;
        let r = s.get(&format!("/api/v1/days/{DATE}/recovery/range?range=month")).await;
        assert_eq!((&r["scored"], &r["components"]), (&json!(0), &json!([])), "{kind}: {r}");
        assert!(r.get("score").is_none() && r.get("level").is_none(), "{kind}");
        assert!(r["history"].as_array().unwrap().iter().all(|p| p.get("value").is_none()), "{kind}");
        let st = s.get(&format!("/api/v1/days/{DATE}/strain/range?range=week")).await;
        assert_eq!((&st["strain"], &st["missing"]), (&json!(0.0), &json!(["steps"])), "{kind}: {st}");
        assert!(st.get("steps").is_none() && st["activities"] == json!([]), "{kind}");
        let sl = s.get(&format!("/api/v1/days/{DATE}/sleep/range?range=six_months")).await;
        assert_eq!(sl["nights"], json!(0), "{kind}: {sl}");
        assert!(sl.get("asleep_s").is_none() && sl.get("bed").is_none() && sl.get("drift_min").is_none(), "{kind}");

        for (uri, field) in [
            ("/api/v1/days/2026-03-04/recovery/range", "range"),
            ("/api/v1/days/2026-03-04/strain/range?range=year", "range"),
            ("/api/v1/days/2026-03-04/sleep/range?range=week&time_zone=Nowhere/Land", "time_zone"),
            ("/api/v1/days/1999-12-31/sleep/range?range=week", "date"),
        ] {
            let (status, err) = call(&s.app, "GET", uri, Some(&s.token), None).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{kind}: {uri}: {err}");
            assert_eq!(err["fields"][0]["field"], json!(field), "{kind}: {uri}");
        }
        s.db.close().await;
    }
}

#[tokio::test]
async fn a_user_with_no_data_gets_every_score_with_what_it_lacks() {
    for s in setups().await {
        let kind = s.db.kind;
        let day = s.get(&format!("/api/v1/days/{DATE}")).await;
        assert_eq!(day["recovery"]["status"], json!("unavailable"), "{kind}: {day}");
        assert_eq!(day["recovery"]["missing"], json!(["hrv", "resting_hr", "sleep", "stress"]), "{kind}");
        assert_eq!(day["strain"], json!({ "strain": 0.0, "missing": ["steps"] }), "{kind}");
        assert_eq!(day["sleep"]["status"], json!("no_sleep"), "{kind}");
        assert_eq!(day["fuel"]["missing"][0], json!("food"), "{kind}: {}", day["fuel"]);
        assert_eq!(day["muscles"], json!({ "rest": [] }), "{kind}");
        assert_eq!(day["timeline"], json!([]), "{kind}");
        assert_eq!(day["insights"], json!([]), "{kind}: no sentence without its inputs");
        assert!(day.get("synced_at").is_none(), "{kind}");

        let t = s.get(&format!("/api/v1/days/{DATE}/train")).await;
        assert!(t["muscles"].as_array().unwrap().iter().all(|m| m["readiness"] == json!(100.0)), "{kind}");
        assert!(t.get("overall").is_none() && t.get("next_routine").is_none(), "{kind}");
        assert_eq!(t["missing"][0], json!("sets"), "{kind}");
        assert!(t["weekly_sets"].get("note").is_none(), "{kind}");
        let r = s.get(&format!("/api/v1/days/{DATE}/recovery")).await;
        assert!(r.get("history_note").is_none() && r["factors"] == json!([]), "{kind}: {r}");
        let st = s.get(&format!("/api/v1/days/{DATE}/strain")).await;
        assert!(st.get("target_note").is_none(), "{kind}");
        assert!(st["load"].get("state").is_none(), "{kind}: no fitness, no state: {}", st["load"]);
        let sl = s.get(&format!("/api/v1/days/{DATE}/sleep")).await;
        assert!(sl.get("consistency_note").is_none() && sl.get("overnight_note").is_none(), "{kind}: {sl}");
        assert!(sl.get("lowest_hr").is_none() && sl.get("breathing_rate").is_none(), "{kind}: {sl}");
        s.db.close().await;
    }
}

#[tokio::test]
async fn a_phone_night_serves_its_own_stages() {
    for s in setups().await {
        let kind = s.db.kind;
        s.upload(json!([
            { "record_id": "night-1", "kind": "sleep", "start": "2026-03-03T22:00:00Z", "end": "2026-03-04T06:00:00Z",
              "utc_offset_min": 60, "sleep": { "stages": [
                  { "stage": "light", "start": "2026-03-03T22:00:00Z", "end": "2026-03-04T01:00:00Z" },
                  { "stage": "awake", "start": "2026-03-04T01:00:00Z", "end": "2026-03-04T01:15:00Z" },
                  { "stage": "deep", "start": "2026-03-04T01:15:00Z", "end": "2026-03-04T03:00:00Z" },
                  { "stage": "rem", "start": "2026-03-04T03:00:00Z", "end": "2026-03-04T06:00:00Z" } ] } },
        ]))
        .await;
        let sl = s.get(&format!("/api/v1/days/{DATE}/sleep")).await;
        let night = &sl["night"];
        let stages: Vec<&str> =
            night["stages"].as_array().unwrap().iter().map(|x| x["stage"].as_str().unwrap()).collect();
        assert_eq!(stages, ["light", "awake", "deep", "rem"], "{kind}: {sl}");
        assert_eq!(night["stages"][1]["start"], json!("2026-03-04T01:00:00Z"), "{kind}");
        assert_eq!((&night["light_s"], &night["awake_s"]), (&json!(10_800.0), &json!(900.0)), "{kind}: {sl}");
        assert_eq!(night["awake_count"], json!(1), "{kind}");
        assert!(night.get("deep_usual").is_none(), "{kind}: no nights before to compare with");
        assert!(sl.get("lowest_hr").is_none() && sl.get("breathing_rate").is_none(), "{kind}: Garmin's alone");
        s.db.close().await;
    }
}

#[tokio::test]
async fn bad_dates_and_zones_are_refused() {
    for s in setups().await {
        for (uri, field) in [
            ("/api/v1/days/2026-13-01", "date"),
            ("/api/v1/days/1999-12-31/sleep", "date"),
            ("/api/v1/days/2026-3-4/train", "date"),
            ("/api/v1/days/2026-03-04/strain?time_zone=Nowhere/Land", "time_zone"),
        ] {
            let (status, err) = call(&s.app, "GET", uri, Some(&s.token), None).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{}: {uri}: {err}", s.db.kind);
            assert_eq!(err["fields"][0]["field"], json!(field), "{}: {uri}", s.db.kind);
            assert!(!err.to_string().contains("Nowhere"), "the message never echoes the value");
        }
        let (status, _) = call(&s.app, "GET", "/api/v1/days/2026-03-04", None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        s.db.close().await;
    }
}
