//! `pulse-api`: Pulse's backend, the only service the app talks to. See `apps/backend/AGENTS.md` and
//! `docs/pulse/architecture.md`.

pub mod account_data;
pub mod accounts;
pub mod activities;
pub mod activity_files;
pub mod app;
pub mod auth;
pub mod check_ins;
pub mod config;
pub mod db;
pub mod error;
pub mod exercises;
pub mod fit;
pub mod fuel;
pub mod garmin;
pub mod health;
pub mod health_samples;
pub mod idempotency;
pub mod instant;
pub mod jobs;
pub mod json;
pub mod load;
pub mod logging;
pub mod macrofactor;
pub mod nutrition;
pub mod readiness;
pub mod recovery;
pub mod request_id;
pub mod routines;
pub mod scope;
pub mod secret_box;
pub mod server_settings;
pub mod strain;
pub mod strength;
pub mod user_secrets;
pub mod zones;
