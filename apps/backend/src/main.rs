use std::process::ExitCode;

use pulse_api::app::{self, AppState};
use pulse_api::config::Config;
use pulse_api::logging;

#[tokio::main]
async fn main() -> ExitCode {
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

    let listener = match tokio::net::TcpListener::bind(config.bind).await {
        Ok(listener) => listener,
        Err(err) => {
            tracing::error!(bind = %config.bind, error = %err, "cannot listen");
            return ExitCode::FAILURE;
        }
    };
    tracing::info!(bind = %config.bind, version = env!("CARGO_PKG_VERSION"), "pulse-api listening");

    if let Err(err) = axum::serve(listener, app::router(state)).with_graceful_shutdown(shutdown()).await {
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
