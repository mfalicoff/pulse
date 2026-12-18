//! Configuration, read once at start-up from environment variables and files.
//!
//! Every setting `X` comes from the variable `PULSE_X`, or from the file named by `PULSE_X_FILE` (for secrets mounted
//! by compose or another orchestrator). Setting both is an error. Error messages name the variable, never its value,
//! because a value can hold a secret (a database password, for example).

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

/// The default address `pulse-api` listens on.
pub const DEFAULT_BIND: &str = "0.0.0.0:8080";
/// The default database: a SQLite file in the working directory, created if missing.
pub const DEFAULT_DATABASE_URL: &str = "sqlite://pulse.db?mode=rwc";
/// The default `pulse-planner` address, on the compose network (`contracts/planner.yaml`).
pub const DEFAULT_PLANNER_URL: &str = "http://pulse-planner:8000";
/// The default log filter, in `tracing_subscriber::EnvFilter` syntax.
pub const DEFAULT_LOG: &str = "info";
/// The default time each readiness check gets, in milliseconds.
pub const DEFAULT_READY_TIMEOUT_MS: u64 = 2000;
/// The default files folder (raw FIT files and imports, one folder per user): `files` in the working directory, next
/// to the default database. Compose sets `/data/files`, on the volume the backups copy.
pub const DEFAULT_FILES_DIR: &str = "files";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// `PULSE_BIND`: the socket address to listen on.
    pub bind: SocketAddr,
    /// `PULSE_DATABASE_URL`: a `sqlite://` or `postgres://` URL. May hold a password, so it is never logged.
    pub database_url: String,
    /// `PULSE_PLANNER_URL`: the base URL of `pulse-planner`, without a trailing slash.
    pub planner_url: String,
    /// `PULSE_LOG`: the log filter.
    pub log: String,
    /// `PULSE_READY_TIMEOUT_MS`: how long each `/readyz` check may take.
    pub ready_timeout: Duration,
    /// `PULSE_FILES_DIR`: the folder for raw files (FIT files, imports), one folder per user inside it.
    pub files_dir: PathBuf,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error("set {name} or {name}_FILE, not both")]
    Both { name: String },
    #[error("cannot read the file named by {name}_FILE")]
    File { name: String },
    #[error("{name} is not valid: {expected}")]
    Invalid { name: String, expected: &'static str },
}

impl Config {
    /// Reads the configuration from the process environment and the files it names.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::load(|name| std::env::var(name).ok())
    }

    /// Reads the configuration through `var`, which looks up one environment variable. Tests pass their own.
    pub fn load(var: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let get = |name: &str| setting(&var, name);

        let bind = get("PULSE_BIND")?.unwrap_or_else(|| DEFAULT_BIND.to_owned());
        let bind = bind.parse().map_err(|_| invalid("PULSE_BIND", "an address such as 0.0.0.0:8080"))?;

        let database_url = get("PULSE_DATABASE_URL")?.unwrap_or_else(|| DEFAULT_DATABASE_URL.to_owned());
        if !(database_url.starts_with("sqlite:")
            || database_url.starts_with("postgres://")
            || database_url.starts_with("postgresql://"))
        {
            return Err(invalid("PULSE_DATABASE_URL", "a sqlite: or postgres:// URL"));
        }

        let planner_url = get("PULSE_PLANNER_URL")?.unwrap_or_else(|| DEFAULT_PLANNER_URL.to_owned());
        if !(planner_url.starts_with("http://") || planner_url.starts_with("https://")) {
            return Err(invalid("PULSE_PLANNER_URL", "an http:// or https:// URL"));
        }
        let planner_url = planner_url.trim_end_matches('/').to_owned();

        let log = get("PULSE_LOG")?.unwrap_or_else(|| DEFAULT_LOG.to_owned());

        let ready_timeout = match get("PULSE_READY_TIMEOUT_MS")? {
            None => DEFAULT_READY_TIMEOUT_MS,
            Some(ms) => ms
                .parse::<u64>()
                .ok()
                .filter(|ms| *ms > 0)
                .ok_or_else(|| invalid("PULSE_READY_TIMEOUT_MS", "a whole number of milliseconds above 0"))?,
        };

        let files_dir = PathBuf::from(get("PULSE_FILES_DIR")?.unwrap_or_else(|| DEFAULT_FILES_DIR.to_owned()));

        Ok(Config {
            bind,
            database_url,
            planner_url,
            log,
            ready_timeout: Duration::from_millis(ready_timeout),
            files_dir,
        })
    }
}

/// One setting: `name`, or the contents of the file `name_FILE` names, with surrounding whitespace removed. An empty
/// value counts as unset.
fn setting(var: &impl Fn(&str) -> Option<String>, name: &str) -> Result<Option<String>, ConfigError> {
    let file_name = format!("{name}_FILE");
    let value = match (var(name), var(&file_name)) {
        (Some(_), Some(_)) => return Err(ConfigError::Both { name: name.to_owned() }),
        (Some(value), None) => value,
        (None, Some(path)) => {
            std::fs::read_to_string(PathBuf::from(path)).map_err(|_| ConfigError::File { name: name.to_owned() })?
        }
        (None, None) => return Ok(None),
    };
    let value = value.trim();
    Ok((!value.is_empty()).then(|| value.to_owned()))
}

fn invalid(name: &str, expected: &'static str) -> ConfigError {
    ConfigError::Invalid { name: name.to_owned(), expected }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn load(vars: &[(&str, &str)]) -> Result<Config, ConfigError> {
        let vars: HashMap<String, String> = vars.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        Config::load(|name| vars.get(name).cloned())
    }

    #[test]
    fn defaults_when_nothing_is_set() {
        let config = load(&[]).unwrap();
        assert_eq!(config.bind, DEFAULT_BIND.parse().unwrap());
        assert_eq!(config.database_url, DEFAULT_DATABASE_URL);
        assert_eq!(config.planner_url, DEFAULT_PLANNER_URL);
        assert_eq!(config.log, DEFAULT_LOG);
        assert_eq!(config.ready_timeout, Duration::from_millis(DEFAULT_READY_TIMEOUT_MS));
        assert_eq!(config.files_dir, PathBuf::from(DEFAULT_FILES_DIR));
    }

    #[test]
    fn reads_variables() {
        let config = load(&[
            ("PULSE_BIND", "127.0.0.1:9000"),
            ("PULSE_DATABASE_URL", "postgres://pulse@db/pulse"),
            ("PULSE_PLANNER_URL", "http://localhost:8000/"),
            ("PULSE_LOG", "debug"),
            ("PULSE_READY_TIMEOUT_MS", "500"),
            ("PULSE_FILES_DIR", "/data/files"),
        ])
        .unwrap();
        assert_eq!(config.bind, "127.0.0.1:9000".parse().unwrap());
        assert_eq!(config.database_url, "postgres://pulse@db/pulse");
        assert_eq!(config.planner_url, "http://localhost:8000");
        assert_eq!(config.log, "debug");
        assert_eq!(config.ready_timeout, Duration::from_millis(500));
        assert_eq!(config.files_dir, PathBuf::from("/data/files"));
    }

    #[test]
    fn reads_a_setting_from_its_file() {
        let dir = std::env::temp_dir().join(format!("pulse-config-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("database_url");
        std::fs::write(&path, "postgres://invented:secret@db/pulse\n").unwrap();

        let config = load(&[("PULSE_DATABASE_URL_FILE", path.to_str().unwrap())]).unwrap();
        assert_eq!(config.database_url, "postgres://invented:secret@db/pulse");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn refuses_a_setting_and_its_file_together() {
        let err = load(&[("PULSE_LOG", "info"), ("PULSE_LOG_FILE", "/nowhere")]).unwrap_err();
        assert_eq!(err, ConfigError::Both { name: "PULSE_LOG".to_owned() });
    }

    #[test]
    fn a_missing_file_names_the_variable_only() {
        let err = load(&[("PULSE_DATABASE_URL_FILE", "/nowhere/pulse-secret")]).unwrap_err();
        assert_eq!(err.to_string(), "cannot read the file named by PULSE_DATABASE_URL_FILE");
    }

    #[test]
    fn invalid_values_never_echo_the_value() {
        let err = load(&[("PULSE_DATABASE_URL", "mysql://invented:secret@db")]).unwrap_err();
        assert!(!err.to_string().contains("secret"));
        assert!(matches!(err, ConfigError::Invalid { ref name, .. } if name == "PULSE_DATABASE_URL"));

        for (name, value) in [
            ("PULSE_BIND", "not an address"),
            ("PULSE_PLANNER_URL", "pulse-planner:8000"),
            ("PULSE_READY_TIMEOUT_MS", "0"),
            ("PULSE_READY_TIMEOUT_MS", "soon"),
        ] {
            let err = load(&[(name, value)]).unwrap_err();
            assert!(matches!(err, ConfigError::Invalid { name: ref n, .. } if n == name), "{name}={value}");
        }
    }

    #[test]
    fn empty_values_count_as_unset() {
        let config = load(&[("PULSE_LOG", "  ")]).unwrap();
        assert_eq!(config.log, DEFAULT_LOG);
    }
}
