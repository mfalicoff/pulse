//! `pulse-api`: Pulse's backend, the only service the app talks to. See `apps/backend/AGENTS.md` and
//! `docs/pulse/architecture.md`.

pub mod app;
pub mod config;
pub mod error;
pub mod health;
pub mod logging;
pub mod request_id;
