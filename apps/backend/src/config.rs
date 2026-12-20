//! Configuration, read once at start-up from environment variables and files.
//!
//! Every setting `X` comes from the variable `PULSE_X`, or from the file named by `PULSE_X_FILE` (for secrets mounted
//! by compose or another orchestrator). Setting both is an error. Error messages name the variable, never its value,
//! because a value can hold a secret (a database password, for example).

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use crate::auth::limits::AuthLimits;
use crate::secret_box::ServerKey;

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
/// The default Garmin Personal API address.
pub const DEFAULT_GARMIN_URL: &str = crate::garmin::DEFAULT_URL;
/// The default intervals.icu address.
pub const DEFAULT_INTERVALS_URL: &str = crate::send_workouts::DEFAULT_URL;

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
    /// `PULSE_SECRET_KEY` or `PULSE_SECRET_KEY_FILE`: the server key that encrypts each user's secrets, or `None` when
    /// neither is set or the file doesn't exist. Without it the server runs, but storing or reading a secret is refused.
    pub secret_key: Option<ServerKey>,
    /// `PULSE_GARMIN_URL`: the Garmin Personal API's base URL, without a trailing slash. Only tests change it.
    pub garmin_url: String,
    /// `PULSE_INTERVALS_URL`: intervals.icu's base URL, without a trailing slash. Only tests change it.
    pub intervals_url: String,
    /// `PULSE_AUTH_ADDRESS_BURST`, `PULSE_AUTH_ADDRESS_PER_MINUTE`, `PULSE_AUTH_ACCOUNT_FAILURES`,
    /// `PULSE_AUTH_ACCOUNT_LOCKOUT_MINUTES` and `PULSE_TRUSTED_PROXIES`: the limits on sign-up, sign-in and refresh
    /// (`src/auth/limits.rs`).
    pub auth_limits: AuthLimits,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error("set {name} or {name}_FILE, not both")]
    Both { name: String },
    #[error("cannot read the file named by {name}_FILE")]
    File { name: String },
    #[error("{name}_FILE names a file that is not valid: {expected}")]
    InvalidFile { name: String, expected: &'static str },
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

        let secret_key = secret_key(&var)?;

        let garmin_url = get("PULSE_GARMIN_URL")?.unwrap_or_else(|| DEFAULT_GARMIN_URL.to_owned());
        if !(garmin_url.starts_with("http://") || garmin_url.starts_with("https://")) {
            return Err(invalid("PULSE_GARMIN_URL", "an http:// or https:// URL"));
        }
        let garmin_url = garmin_url.trim_end_matches('/').to_owned();

        let intervals_url = get("PULSE_INTERVALS_URL")?.unwrap_or_else(|| DEFAULT_INTERVALS_URL.to_owned());
        if !(intervals_url.starts_with("http://") || intervals_url.starts_with("https://")) {
            return Err(invalid("PULSE_INTERVALS_URL", "an http:// or https:// URL"));
        }
        let intervals_url = intervals_url.trim_end_matches('/').to_owned();

        let auth_limits = auth_limits(&get)?;

        Ok(Config {
            bind,
            database_url,
            planner_url,
            log,
            ready_timeout: Duration::from_millis(ready_timeout),
            files_dir,
            secret_key,
            garmin_url,
            intervals_url,
            auth_limits,
        })
    }
}

/// The limits on sign-up, sign-in and refresh. Each count is a whole number from 1 to 10 000; the lockout is 1 to 1440
/// minutes; the trusted proxies are a comma-separated list of addresses or CIDR ranges.
fn auth_limits(get: &impl Fn(&str) -> Result<Option<String>, ConfigError>) -> Result<AuthLimits, ConfigError> {
    let number = |name: &str, default: u32, max: u32, expected: &'static str| -> Result<u32, ConfigError> {
        match get(name)? {
            None => Ok(default),
            Some(value) => {
                value.parse::<u32>().ok().filter(|n| (1..=max).contains(n)).ok_or_else(|| invalid(name, expected))
            }
        }
    };
    let defaults = AuthLimits::default();
    let lockout_minutes = number(
        "PULSE_AUTH_ACCOUNT_LOCKOUT_MINUTES",
        (defaults.account_lockout.as_secs() / 60) as u32,
        1440,
        "a whole number of minutes from 1 to 1440",
    )?;
    let trusted_proxies = match get("PULSE_TRUSTED_PROXIES")? {
        None => Vec::new(),
        Some(list) => list
            .split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .map(|item| {
                item.parse::<ipnet::IpNet>()
                    .or_else(|_| item.parse::<std::net::IpAddr>().map(ipnet::IpNet::from))
                    .map(|net| net.trunc())
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| {
                invalid("PULSE_TRUSTED_PROXIES", "comma-separated addresses or ranges, such as 127.0.0.1,172.16.0.0/12")
            })?,
    };
    Ok(AuthLimits {
        address_burst: number(
            "PULSE_AUTH_ADDRESS_BURST",
            defaults.address_burst,
            10_000,
            "a whole number from 1 to 10000",
        )?,
        address_per_minute: number(
            "PULSE_AUTH_ADDRESS_PER_MINUTE",
            defaults.address_per_minute,
            10_000,
            "a whole number from 1 to 10000",
        )?,
        account_failures: number(
            "PULSE_AUTH_ACCOUNT_FAILURES",
            defaults.account_failures,
            10_000,
            "a whole number from 1 to 10000",
        )?,
        account_lockout: Duration::from_secs(u64::from(lockout_minutes) * 60),
        trusted_proxies,
    })
}

/// The server key (`docs/pulse/architecture.md`, "Server key"): 32 random bytes as base64, from the variable
/// `PULSE_SECRET_KEY` or from the file `PULSE_SECRET_KEY_FILE` names (the recommended way). Setting both stops start-up,
/// so there is never a doubt about which key is in use. A malformed value stops start-up, and so does a file that exists
/// but can't be read or doesn't hold a key; a file that doesn't exist leaves the key unset. Errors never echo the value.
fn secret_key(var: &impl Fn(&str) -> Option<String>) -> Result<Option<ServerKey>, ConfigError> {
    const NAME: &str = "PULSE_SECRET_KEY";
    const EXPECTED: &str = "32 random bytes as base64 (openssl rand -base64 32)";
    let value = var(NAME).filter(|value| !value.trim().is_empty());
    let path = var(&format!("{NAME}_FILE")).filter(|path| !path.trim().is_empty());
    match (value, path) {
        (Some(_), Some(_)) => Err(ConfigError::Both { name: NAME.to_owned() }),
        (Some(value), None) => ServerKey::from_base64(&value).map(Some).map_err(|_| invalid(NAME, EXPECTED)),
        (None, Some(path)) => {
            let text = match std::fs::read_to_string(PathBuf::from(path)) {
                Ok(text) => text,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(_) => return Err(ConfigError::File { name: NAME.to_owned() }),
            };
            ServerKey::from_base64(&text)
                .map(Some)
                .map_err(|_| ConfigError::InvalidFile { name: NAME.to_owned(), expected: EXPECTED })
        }
        (None, None) => Ok(None),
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
        assert_eq!(config.secret_key, None);
        assert_eq!(config.garmin_url, DEFAULT_GARMIN_URL);
        assert_eq!(config.intervals_url, DEFAULT_INTERVALS_URL);
        assert_eq!(config.auth_limits, AuthLimits::default());
        assert!(config.auth_limits.trusted_proxies.is_empty());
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
            ("PULSE_GARMIN_URL", "http://127.0.0.1:9100/"),
            ("PULSE_INTERVALS_URL", "http://127.0.0.1:9200/"),
            ("PULSE_AUTH_ADDRESS_BURST", "5"),
            ("PULSE_AUTH_ADDRESS_PER_MINUTE", "2"),
            ("PULSE_AUTH_ACCOUNT_FAILURES", "3"),
            ("PULSE_AUTH_ACCOUNT_LOCKOUT_MINUTES", "60"),
            ("PULSE_TRUSTED_PROXIES", "127.0.0.1, 172.16.0.0/12,fd00::/8 ,"),
        ])
        .unwrap();
        assert_eq!(config.bind, "127.0.0.1:9000".parse().unwrap());
        assert_eq!(config.database_url, "postgres://pulse@db/pulse");
        assert_eq!(config.planner_url, "http://localhost:8000");
        assert_eq!(config.log, "debug");
        assert_eq!(config.ready_timeout, Duration::from_millis(500));
        assert_eq!(config.files_dir, PathBuf::from("/data/files"));
        assert_eq!(config.garmin_url, "http://127.0.0.1:9100");
        assert_eq!(config.intervals_url, "http://127.0.0.1:9200");
        let limits = &config.auth_limits;
        assert_eq!((limits.address_burst, limits.address_per_minute, limits.account_failures), (5, 2, 3));
        assert_eq!(limits.account_lockout, Duration::from_secs(3600));
        let proxies: Vec<String> = limits.trusted_proxies.iter().map(ToString::to_string).collect();
        assert_eq!(proxies, ["127.0.0.1/32", "172.16.0.0/12", "fd00::/8"]);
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
            ("PULSE_GARMIN_URL", "personal.connectapi.garmin.com"),
            ("PULSE_READY_TIMEOUT_MS", "0"),
            ("PULSE_READY_TIMEOUT_MS", "soon"),
            ("PULSE_AUTH_ADDRESS_BURST", "0"),
            ("PULSE_AUTH_ADDRESS_PER_MINUTE", "many"),
            ("PULSE_AUTH_ACCOUNT_FAILURES", "-1"),
            ("PULSE_AUTH_ACCOUNT_LOCKOUT_MINUTES", "1441"),
            ("PULSE_TRUSTED_PROXIES", "127.0.0.1,caddy"),
            ("PULSE_TRUSTED_PROXIES", "10.0.0.0/33"),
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

    fn temp_file(contents: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("pulse-config-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("secret_key");
        std::fs::write(&path, contents).unwrap();
        (dir, path)
    }

    #[test]
    fn reads_the_server_key_from_its_file() {
        use base64::Engine;
        let encoded = base64::engine::general_purpose::STANDARD.encode([9u8; 32]);
        let (dir, path) = temp_file(&format!("{encoded}\n"));
        let config = load(&[("PULSE_SECRET_KEY_FILE", path.to_str().unwrap())]).unwrap();
        assert_eq!(config.secret_key, Some(ServerKey::from_bytes([9u8; 32])));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_missing_server_key_file_leaves_the_key_unset() {
        let config = load(&[("PULSE_SECRET_KEY_FILE", "/nowhere/pulse-secret-key")]).unwrap();
        assert_eq!(config.secret_key, None);
    }

    #[test]
    fn a_malformed_server_key_file_is_refused_without_its_contents() {
        for contents in ["", "invented-not-base64", "aW52ZW50ZWQ=\n"] {
            let (dir, path) = temp_file(contents);
            let err = load(&[("PULSE_SECRET_KEY_FILE", path.to_str().unwrap())]).unwrap_err();
            assert!(
                matches!(err, ConfigError::InvalidFile { ref name, .. } if name == "PULSE_SECRET_KEY"),
                "{contents:?}"
            );
            assert!(!err.to_string().contains("invented") && !err.to_string().contains("aW52"), "{err}");
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    fn invented_key(byte: u8) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode([byte; 32])
    }

    #[test]
    fn reads_the_server_key_from_its_variable() {
        let config = load(&[("PULSE_SECRET_KEY", &format!(" {}\n", invented_key(7)))]).unwrap();
        assert_eq!(config.secret_key, Some(ServerKey::from_bytes([7u8; 32])));
    }

    #[test]
    fn refuses_the_server_key_variable_and_its_file_together() {
        let (dir, path) = temp_file(&invented_key(9));
        let err = load(&[("PULSE_SECRET_KEY", &invented_key(7)), ("PULSE_SECRET_KEY_FILE", path.to_str().unwrap())])
            .unwrap_err();
        assert_eq!(err, ConfigError::Both { name: "PULSE_SECRET_KEY".to_owned() });
        // Even when the file doesn't exist: both being set is the mistake.
        let err =
            load(&[("PULSE_SECRET_KEY", &invented_key(7)), ("PULSE_SECRET_KEY_FILE", "/nowhere/pulse-secret-key")])
                .unwrap_err();
        assert_eq!(err, ConfigError::Both { name: "PULSE_SECRET_KEY".to_owned() });
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_malformed_server_key_variable_is_refused_without_its_value() {
        for value in ["invented-not-base64", "aW52ZW50ZWQ=", "aW52ZW50ZWQtaW52ZW50ZWQtaW52ZW50ZWQtaW52ZW4"] {
            let err = load(&[("PULSE_SECRET_KEY", value)]).unwrap_err();
            assert!(matches!(err, ConfigError::Invalid { ref name, .. } if name == "PULSE_SECRET_KEY"), "{value:?}");
            assert!(!err.to_string().contains("invented") && !err.to_string().contains("aW52"), "{err}");
        }
    }

    #[test]
    fn an_empty_server_key_variable_counts_as_unset() {
        let config = load(&[("PULSE_SECRET_KEY", "  ")]).unwrap();
        assert_eq!(config.secret_key, None);
    }
}
