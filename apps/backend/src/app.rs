//! The router and the state every handler shares.

use std::time::Duration;

use axum::extract::Extension;
use axum::routing::get;
use axum::{Router, middleware};
use sqlx::AnyPool;
use sqlx::any::AnyPoolOptions;

use crate::config::Config;
use crate::error::ApiError;
use crate::health;
use crate::request_id::{self, RequestId};

#[derive(Clone)]
pub struct AppState {
    pub db: AnyPool,
    pub http: reqwest::Client,
    pub planner_url: String,
    pub ready_timeout: Duration,
}

impl AppState {
    /// Builds the state from the configuration. Nothing connects yet: the database pool opens its first connection on
    /// first use, so the server starts (and `/healthz` answers) while a dependency is still coming up.
    pub fn from_config(config: &Config) -> Result<Self, StateError> {
        sqlx::any::install_default_drivers();
        let db = AnyPoolOptions::new()
            .max_connections(5)
            .acquire_timeout(config.ready_timeout)
            .connect_lazy(&config.database_url)
            .map_err(|_| StateError::Database)?;
        let http = reqwest::Client::builder().timeout(config.ready_timeout).build().map_err(|_| StateError::Http)?;
        Ok(AppState { db, http, planner_url: config.planner_url.clone(), ready_timeout: config.ready_timeout })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StateError {
    #[error("PULSE_DATABASE_URL could not be used")]
    Database,
    #[error("the HTTP client could not be built")]
    Http,
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(health::healthz))
        .route("/readyz", get(health::readyz))
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed)
        .with_state(state)
        .layer(middleware::from_fn(request_id::middleware))
}

async fn not_found(Extension(id): Extension<RequestId>) -> ApiError {
    ApiError::not_found(&id)
}

async fn method_not_allowed(Extension(id): Extension<RequestId>) -> ApiError {
    ApiError::method_not_allowed(&id)
}
