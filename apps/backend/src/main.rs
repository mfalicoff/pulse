use std::process::ExitCode;

use pulse_api::app::{self, AppState};
use pulse_api::config::Config;
use pulse_api::{db, jobs, logging};

/// `pulse-api` serves the API; `pulse-api migrate` applies the migrations and exits.
#[tokio::main]
async fn main() -> ExitCode {
    let migrate_only = match std::env::args().nth(1).as_deref() {
        None => false,
        Some("migrate") => true,
        Some(_) => {
            eprintln!("usage: pulse-api [migrate]");
            return ExitCode::FAILURE;
        }
    };
    let config = match Config::from_env() {
        Ok(config) => config,
        Err(err) => {
            // The logger reads its filter from the configuration, so this one error goes to standard error as JSON.
            eprintln!(
                "{}",
                serde_json::json!({ "level": "ERROR", "message": "configuration refused", "error": err.to_string() })
            );
            return ExitCode::FAILURE;
        }
    };
    logging::init(&config.log);

    let state = match AppState::from_config(&config) {
        Ok(state) => state,
        Err(err) => {
            tracing::error!(error = %err, "start-up failed");
            return ExitCode::FAILURE;
        }
    };

    // The schema is brought up to date before the first request. Without a database there is nothing to serve, so a
    // failure stops start-up and the supervisor (compose) starts it again.
    if let Err(err) = db::migrate(&state.db).await {
        tracing::error!(error = %db::describe_migrate_error(&err), "database migration failed");
        return ExitCode::FAILURE;
    }
    tracing::info!(migrations = db::MIGRATOR.iter().count(), "database schema up to date");
    if migrate_only {
        return ExitCode::SUCCESS;
    }
    match &config.secret_key {
        Some(key) => tracing::info!(key_id = key.id(), "server key loaded"),
        None => tracing::warn!("server key not configured: connecting Garmin or intervals.icu is unavailable"),
    }

    // The per-user jobs (the syncs, the score refresh, …) run on their own task for as long as the server does.
    let scheduler = jobs::Scheduler::new(state.clone(), jobs::registered());
    let _jobs = scheduler.spawn();
    tracing::info!(jobs = jobs::registered().len(), "job scheduler started");

    let listener = match tokio::net::TcpListener::bind(config.bind).await {
        Ok(listener) => listener,
        Err(err) => {
            tracing::error!(bind = %config.bind, error = %err, "cannot listen");
            return ExitCode::FAILURE;
        }
    };
    tracing::info!(bind = %config.bind, version = env!("CARGO_PKG_VERSION"), "pulse-api listening");

    // With each connection's peer address, which the sign-in limits count attempts by (`src/auth/limits.rs`).
    if let Err(err) =
        axum::serve(listener, app::router(state).into_make_service_with_connect_info::<std::net::SocketAddr>())
            .with_graceful_shutdown(shutdown())
            .await
    {
        tracing::error!(error = %err, "server stopped");
        return ExitCode::FAILURE;
    }
    tracing::info!("pulse-api stopped");
    ExitCode::SUCCESS
}

/// Resolves on Ctrl-C or SIGTERM (what compose sends), so requests in flight finish first.
async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    tracing::info!("shutting down");
}
