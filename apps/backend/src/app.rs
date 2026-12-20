//! The router and the state every handler shares.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::Extension;
use axum::handler::Handler;
use axum::routing::{MethodFilter, on};
use axum::{Router, middleware};
use sqlx::AnyPool;

use crate::account_data::handlers as account_data;
use crate::admin::handlers as admin;
use crate::auth::handlers as auth;
use crate::auth::limits::AuthLimiter;
use crate::check_ins::handlers as check_ins;
use crate::config::Config;
use crate::days::handlers as days;
use crate::days::ranges as day_ranges;
use crate::db;
use crate::error::ApiError;
use crate::exercises::handlers as exercises;
use crate::garmin::Garmin;
use crate::garmin::handlers as garmin;
use crate::health;
use crate::health_samples::handlers as health_samples;
use crate::jobs::handlers as jobs;
use crate::macrofactor::handlers as macrofactor;
use crate::notifications::handlers as notifications;
use crate::planner::Planner;
use crate::plans::handlers as plans;
use crate::request_id::{self, RequestId};
use crate::routines::handlers as routines;
use crate::secret_box::ServerKey;
use crate::send_workouts::handlers as intervals;
use crate::strength::handlers as strength;
use crate::user_settings::handlers as user_settings;
use crate::workouts::handlers as workouts;
use crate::zones::handlers as zones;

#[derive(Clone)]
pub struct AppState {
    pub db: AnyPool,
    pub http: reqwest::Client,
    /// The `pulse-planner` client (`PULSE_PLANNER_URL`).
    pub planner: Planner,
    pub ready_timeout: Duration,
    /// The files folder (`PULSE_FILES_DIR`): raw FIT files and imports, one folder per user.
    pub files_dir: PathBuf,
    /// The server key (`PULSE_SECRET_KEY` or `PULSE_SECRET_KEY_FILE`) that encrypts each user's secrets; `None` when it isn't configured.
    pub secret_key: Option<ServerKey>,
    /// The Garmin Personal API client, with the bearer tokens it holds in memory.
    pub garmin: Garmin,
    /// intervals.icu's base URL (`PULSE_INTERVALS_URL`), where planned workouts are sent.
    pub intervals_url: String,
    /// The limits on sign-up, sign-in and refresh, per client address and per account (`src/auth/limits.rs`).
    pub auth_limiter: Arc<AuthLimiter>,
}

impl AppState {
    /// Builds the state from the configuration. Nothing connects yet: the database pool opens its first connection on
    /// first use, so the server starts (and `/healthz` answers) while a dependency is still coming up.
    pub fn from_config(config: &Config) -> Result<Self, StateError> {
        let db = db::connect_lazy(&config.database_url, config.ready_timeout).map_err(|_| StateError::Database)?;
        let http = reqwest::Client::builder().timeout(config.ready_timeout).build().map_err(|_| StateError::Http)?;
        Ok(AppState {
            db,
            http,
            planner: Planner::new(&config.planner_url).map_err(|_| StateError::Http)?,
            ready_timeout: config.ready_timeout,
            files_dir: config.files_dir.clone(),
            secret_key: config.secret_key.clone(),
            garmin: Garmin::new(&config.garmin_url).map_err(|_| StateError::Http)?,
            intervals_url: config.intervals_url.clone(),
            auth_limiter: AuthLimiter::new(config.auth_limits.clone()),
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StateError {
    #[error("PULSE_DATABASE_URL could not be used")]
    Database,
    #[error("the HTTP client could not be built")]
    Http,
}

/// Every operation `pulse-api` serves. A route is added here, and only here, so the list stays complete:
/// `tests/contract.rs` compares it with the operations of `contracts/openapi.yaml`.
pub fn routes() -> Routes {
    Routes::new()
        .get("/healthz", health::healthz)
        .get("/readyz", health::readyz)
        .get("/api/v1/server", auth::server_status)
        .post("/api/v1/auth/register", auth::register)
        .post("/api/v1/auth/sign-in", auth::sign_in)
        .post("/api/v1/auth/refresh", auth::refresh)
        .get("/api/v1/me", auth::me)
        .put("/api/v1/me", auth::update_me)
        .post("/api/v1/me/password", auth::change_password)
        .get("/api/v1/me/export", account_data::export)
        .post("/api/v1/me/delete", account_data::delete)
        .get("/api/v1/devices", auth::devices)
        .delete("/api/v1/devices/{id}", auth::revoke_device)
        .post("/api/v1/admin/invites", auth::create_invite)
        .get("/api/v1/admin/invites", admin::list_invites)
        .delete("/api/v1/admin/invites/{id}", admin::revoke_invite)
        .get("/api/v1/admin/users", admin::list_users)
        .get("/api/v1/admin/planner", admin::planner_status)
        .get("/api/v1/jobs", jobs::list_jobs)
        .get("/api/v1/admin/jobs", jobs::admin_jobs)
        .post("/api/v1/health/samples", health_samples::upload)
        .get("/api/v1/exercises", exercises::list_exercises)
        .post("/api/v1/exercises", exercises::create_exercise)
        .get("/api/v1/exercises/unmapped", exercises::list_unmapped)
        .put("/api/v1/exercises/{id}", exercises::update_exercise)
        .delete("/api/v1/exercises/{id}", exercises::delete_exercise)
        .get("/api/v1/routines", routines::list_routines)
        .post("/api/v1/routines", routines::create_routine)
        .get("/api/v1/routines/{id}", routines::get_routine)
        .put("/api/v1/routines/{id}", routines::replace_routine)
        .delete("/api/v1/routines/{id}", routines::delete_routine)
        .get("/api/v1/strength-sessions", strength::list_strength_sessions)
        .put("/api/v1/strength-sessions/{id}/routine", strength::pick_routine)
        .get("/api/v1/workouts", workouts::list_workouts)
        .get("/api/v1/workouts/{id}", workouts::get_workout)
        .get("/api/v1/workouts/{id}/streams", workouts::get_workout_streams)
        .get("/api/v1/check-ins", check_ins::list_check_ins)
        .get("/api/v1/check-ins/{date}", check_ins::get_check_in)
        .get("/api/v1/days/{date}", days::get_day)
        .get("/api/v1/days/{date}/recovery", days::get_recovery_day)
        .get("/api/v1/days/{date}/strain", days::get_strain_day)
        .get("/api/v1/days/{date}/sleep", days::get_sleep_day)
        .get("/api/v1/days/{date}/train", days::get_train_day)
        .get("/api/v1/days/{date}/recovery/range", day_ranges::get_recovery_range)
        .get("/api/v1/days/{date}/strain/range", day_ranges::get_strain_range)
        .get("/api/v1/days/{date}/sleep/range", day_ranges::get_sleep_range)
        .put("/api/v1/check-ins/{date}", check_ins::put_check_in)
        .get("/api/v1/garmin", garmin::get_garmin)
        .put("/api/v1/garmin/key", garmin::put_garmin_key)
        .delete("/api/v1/garmin/key", garmin::delete_garmin_key)
        .post("/api/v1/garmin/sync", garmin::request_garmin_sync)
        .get("/api/v1/intervals", intervals::get_intervals)
        .put("/api/v1/intervals/key", intervals::put_intervals_key)
        .delete("/api/v1/intervals/key", intervals::delete_intervals_key)
        .post("/api/v1/intervals/send", intervals::request_intervals_send)
        .get("/api/v1/imports/macrofactor", macrofactor::last_import)
        .post("/api/v1/imports/macrofactor", macrofactor::import)
        .get("/api/v1/zones", zones::get_zones)
        .put("/api/v1/zones/{kind}", zones::put_zones)
        .post("/api/v1/zone-suggestions/{id}/accept", zones::accept_suggestion)
        .post("/api/v1/zone-suggestions/{id}/dismiss", zones::dismiss_suggestion)
        .put("/api/v1/zone-preferences", zones::put_preferences)
        .get("/api/v1/notifications", notifications::inbox)
        .get("/api/v1/notifications/pending", notifications::pending)
        .post("/api/v1/notifications/delivered", notifications::delivered)
        .post("/api/v1/notifications/{id}/opened", notifications::opened)
        .get("/api/v1/notification-settings", notifications::get_settings)
        .put("/api/v1/notification-settings", notifications::put_settings)
        .get("/api/v1/settings", user_settings::get_settings)
        .put("/api/v1/settings/units", user_settings::put_units)
        .put("/api/v1/settings/calculations", user_settings::put_calculations)
        .get("/api/v1/plans", plans::list_plans)
        .post("/api/v1/plans", plans::create_plan)
        .post("/api/v1/plans/preview", plans::preview_plan)
        .get("/api/v1/plans/{id}", plans::get_plan)
        .patch("/api/v1/plans/{id}", plans::change_plan)
        .get("/api/v1/plan-weeks/{week_start}", crate::plans::week::get_plan_week)
        .get("/api/v1/plan-weeks/{week_start}/sessions/{session_id}/moves", crate::plans::moves::get_moves)
        .post("/api/v1/plan-weeks/{week_start}/sessions/{session_id}/move", crate::plans::moves::move_session)
        .post("/api/v1/plan-weeks/{week_start}/sessions/{session_id}/skip", crate::plans::moves::skip_session)
        .post(
            "/api/v1/plan-weeks/{week_start}/sessions/{session_id}/send",
            crate::send_workouts::session::send_planned_session,
        )
        .get(
            "/api/v1/plan-weeks/{week_start}/sessions/{session_id}/fit",
            crate::send_workouts::session::get_planned_session_fit,
        )
        .get("/api/v1/planning-settings", plans::get_planning_settings)
        .put("/api/v1/planning-settings", plans::put_planning_settings)
}

pub fn router(state: AppState) -> Router {
    routes()
        .router
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed)
        .with_state(state)
        .layer(middleware::from_fn(request_id::middleware))
}

/// One operation: a lower-case HTTP method and a route template, written as `contracts/openapi.yaml` writes them
/// (`/api/v1/activities/{id}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Operation {
    pub method: &'static str,
    pub path: &'static str,
}

/// The router being built, and the operations added to it. Axum can't list a router's routes, so each one is recorded
/// as it is added.
pub struct Routes {
    router: Router<AppState>,
    operations: Vec<Operation>,
}

impl Routes {
    fn new() -> Self {
        Routes { router: Router::new(), operations: Vec::new() }
    }

    /// The operations, in the order they were added.
    pub fn operations(&self) -> &[Operation] {
        &self.operations
    }

    fn add<H, T>(mut self, method: &'static str, filter: MethodFilter, path: &'static str, handler: H) -> Self
    where
        H: Handler<T, AppState>,
        T: 'static,
    {
        self.operations.push(Operation { method, path });
        // Axum merges the methods of a path added twice, and panics on a method added twice.
        self.router = self.router.route(path, on(filter, handler));
        self
    }

    pub fn get<H: Handler<T, AppState>, T: 'static>(self, path: &'static str, handler: H) -> Self {
        self.add("get", MethodFilter::GET, path, handler)
    }

    pub fn post<H: Handler<T, AppState>, T: 'static>(self, path: &'static str, handler: H) -> Self {
        self.add("post", MethodFilter::POST, path, handler)
    }

    pub fn put<H: Handler<T, AppState>, T: 'static>(self, path: &'static str, handler: H) -> Self {
        self.add("put", MethodFilter::PUT, path, handler)
    }

    pub fn patch<H: Handler<T, AppState>, T: 'static>(self, path: &'static str, handler: H) -> Self {
        self.add("patch", MethodFilter::PATCH, path, handler)
    }

    pub fn delete<H: Handler<T, AppState>, T: 'static>(self, path: &'static str, handler: H) -> Self {
        self.add("delete", MethodFilter::DELETE, path, handler)
    }
}

async fn not_found(Extension(id): Extension<RequestId>) -> ApiError {
    ApiError::not_found(&id)
}

async fn method_not_allowed(Extension(id): Extension<RequestId>) -> ApiError {
    ApiError::method_not_allowed(&id)
}
