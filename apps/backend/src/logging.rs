//! JSON logs, one object per line. Each line inside a request carries its `request_id` (in `span`).
//!
//! Logs say what ran and whether it worked, never values: no health values, keys, emails, cycle data or connection
//! strings.

use tracing::Subscriber;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::MakeWriter;

/// A JSON subscriber filtered by `filter` (`PULSE_LOG`) that writes to `writer`. An invalid filter falls back to
/// `info`.
pub fn subscriber<W>(filter: &str, writer: W) -> impl Subscriber + Send + Sync
where
    W: for<'w> MakeWriter<'w> + Send + Sync + 'static,
{
    let filter = EnvFilter::try_new(filter).unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .json()
        .flatten_event(true)
        .with_current_span(true)
        .with_span_list(false)
        .with_target(true)
        .with_env_filter(filter)
        .with_writer(writer)
        .finish()
}

/// Installs the subscriber for the process, writing to standard output.
pub fn init(filter: &str) {
    tracing::subscriber::set_global_default(subscriber(filter, std::io::stdout))
        .expect("the logger is installed once, at start-up");
}
