//! Each user's settings through the router and the repository, on SQLite and Postgres: the defaults, the units saved
//! and read back, refused bodies, a section saved without touching the others, and a workout's splits in the user's
//! distance unit when the request names none. Saving the units asks for the week solve. Every user and workout is invented.

mod common;

use axum::http::StatusCode;
use common::workouts::Run;
use common::{call, text};
use pulse_api::scope::UserScope;
use pulse_api::user_settings::{self, Clock, PoolUnit, Settings, TemperatureUnit, Units, WeekStart, WeightUnit};
use pulse_api::zones::DistanceUnit;
use serde_json::json;

/// An invented start, as the other workout tests use.
const START_S: i64 = 1_935_752_400;

fn imperial() -> serde_json::Value {
    json!({ "distance": "mi", "weight": "lb", "temperature": "f", "pool": "yd", "week_start": "sunday", "clock": "12h" })
}

#[tokio::test]
async fn units_are_the_defaults_until_saved_then_what_was_saved() {
    for db in common::databases().await {
        let kind = db.kind;
        let app = common::app(&db.pool);
        let session = common::sign_up(&app, "units@example.com", None).await;
        let token = text(&session, "access_token");

        let (status, settings) = call(&app, "GET", "/api/v1/settings", Some(&token), None).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {settings}");
        assert_eq!(
            settings,
            json!({ "units": {
                "distance": "km", "weight": "kg", "temperature": "c", "pool": "m", "week_start": "monday",
                "clock": "24h",
            } }),
            "{kind}"
        );

        let scope = UserScope::system(text(&session["account"], "id"));
        assert!(!common::week_solve_due(&db.pool, &scope).await, "{kind}");
        let (status, saved) = call(&app, "PUT", "/api/v1/settings/units", Some(&token), Some(imperial())).await;
        assert_eq!((status, &saved), (StatusCode::OK, &imperial()), "{kind}");
        // The planned workouts' targets are in the units: the weeks ahead are solved again.
        assert!(common::week_solve_due(&db.pool, &scope).await, "{kind}");
        let (_, settings) = call(&app, "GET", "/api/v1/settings", Some(&token), None).await;
        assert_eq!(settings["units"], imperial(), "{kind}");

        // Saved again: replaced, not added.
        let mut mixed = imperial();
        mixed["distance"] = json!("km");
        let (status, _) = call(&app, "PUT", "/api/v1/settings/units", Some(&token), Some(mixed.clone())).await;
        assert_eq!(status, StatusCode::OK, "{kind}");
        let (_, settings) = call(&app, "GET", "/api/v1/settings", Some(&token), None).await;
        assert_eq!(settings["units"], mixed, "{kind}");

        // The repository reads what the router saved.
        let stored = user_settings::settings(&db.pool, &scope).await.unwrap();
        assert_eq!(
            stored,
            Settings {
                units: Units {
                    distance: DistanceUnit::Km,
                    weight: WeightUnit::Lb,
                    temperature: TemperatureUnit::F,
                    pool: PoolUnit::Yd,
                    week_start: WeekStart::Sunday,
                    clock: Clock::H12,
                }
            },
            "{kind}"
        );
    }
}

#[tokio::test]
async fn refused_units_change_nothing() {
    for db in common::databases().await {
        let kind = db.kind;
        let app = common::app(&db.pool);
        let session = common::sign_up(&app, "units@example.com", None).await;
        let token = text(&session, "access_token");
        let (status, _) = call(&app, "PUT", "/api/v1/settings/units", Some(&token), Some(imperial())).await;
        assert_eq!(status, StatusCode::OK, "{kind}");

        let mut unknown = imperial();
        unknown["weight"] = json!("stone");
        let mut missing = imperial();
        missing.as_object_mut().unwrap().remove("clock");
        for body in [unknown, missing, json!("mi")] {
            let (status, err) = call(&app, "PUT", "/api/v1/settings/units", Some(&token), Some(body)).await;
            assert_eq!((status, err["code"].as_str()), (StatusCode::BAD_REQUEST, Some("invalid_request")), "{kind}");
        }
        let (_, settings) = call(&app, "GET", "/api/v1/settings", Some(&token), None).await;
        assert_eq!(settings["units"], imperial(), "{kind}");

        // A field a later app adds is ignored, so an older server still saves the rest.
        let mut later = imperial();
        later["energy"] = json!("kj");
        let (status, saved) = call(&app, "PUT", "/api/v1/settings/units", Some(&token), Some(later)).await;
        assert_eq!((status, &saved), (StatusCode::OK, &imperial()), "{kind}");

        let (status, _) = call(&app, "GET", "/api/v1/settings", None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{kind}");
    }
}

#[tokio::test]
async fn a_workouts_splits_are_in_the_users_unit_unless_the_request_names_one() {
    for db in common::databases().await {
        let kind = db.kind;
        let app = common::app(&db.pool);
        let session = common::sign_up(&app, "runner@example.com", None).await;
        let token = text(&session, "access_token");
        let scope = UserScope::system(text(&session["account"], "id"));
        Run::new(4100, START_S).save(&db.pool, &scope).await;
        let unit = async |query: &str| {
            let uri = format!("/api/v1/workouts/garmin:4100{query}");
            let (status, detail) = call(&app, "GET", &uri, Some(&token), None).await;
            assert_eq!(status, StatusCode::OK, "{kind}: {detail}");
            detail["distance_unit"].clone()
        };

        assert_eq!(unit("").await, json!("km"), "{kind}: the default");
        let (status, _) = call(&app, "PUT", "/api/v1/settings/units", Some(&token), Some(imperial())).await;
        assert_eq!(status, StatusCode::OK, "{kind}");
        assert_eq!(unit("").await, json!("mi"), "{kind}: the user's unit");
        assert_eq!(unit("?distance_unit=km").await, json!("km"), "{kind}: the request's unit");
    }
}
