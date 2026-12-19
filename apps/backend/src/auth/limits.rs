//! Limits on the account endpoints that take no access token (sign-up, sign-in, refresh), so a password can't be
//! guessed online as fast as Argon2id allows, and the hashing can't be used to slow the server for everyone.
//!
//! Two limits, both in memory (one `pulse-api` process serves the server, and a restart only forgets them):
//!
//! - **Per client address**, on all three endpoints together: a token bucket of [`AuthLimits::address_burst`]
//!   attempts, refilled at [`AuthLimits::address_per_minute`].
//! - **Per account**, on sign-in only: [`AuthLimits::account_failures`] wrong passwords for one email within
//!   [`AuthLimits::account_lockout`] lock that email's sign-in for [`AuthLimits::account_lockout`]. A right password
//!   clears the count. An email with no account is counted the same way, so the answer never says whether it exists.
//!   Devices already signed in keep working: refresh isn't locked per account.
//!
//! A refused attempt answers `429 too_many_attempts` with `Retry-After`, before any password is hashed or checked.
//!
//! The client address is the connection's peer, unless that peer is one of [`AuthLimits::trusted_proxies`] (Caddy in
//! front): then it is the right-most address in `X-Forwarded-For` that isn't a trusted proxy itself.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use ipnet::IpNet;

use crate::app::AppState;
use crate::error::ApiError;
use crate::request_id::RequestId;

/// Default burst of attempts per client address.
pub const DEFAULT_ADDRESS_BURST: u32 = 20;
/// Default attempts per minute per client address, once the burst is spent.
pub const DEFAULT_ADDRESS_PER_MINUTE: u32 = 10;
/// Default wrong passwords for one account before its sign-in is locked.
pub const DEFAULT_ACCOUNT_FAILURES: u32 = 10;
/// Default window the wrong passwords are counted in, and how long the lock lasts.
pub const DEFAULT_ACCOUNT_LOCKOUT: Duration = Duration::from_secs(15 * 60);
/// The most addresses or accounts remembered at once. Stale entries are dropped first; past this, a new address or
/// account is refused until some go stale, so memory stays bounded.
pub const MAX_ENTRIES: usize = 100_000;

/// The limits' settings (`PULSE_AUTH_*` and `PULSE_TRUSTED_PROXIES`, `src/config.rs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthLimits {
    pub address_burst: u32,
    pub address_per_minute: u32,
    pub account_failures: u32,
    pub account_lockout: Duration,
    /// The proxies whose `X-Forwarded-For` is believed. Empty: the peer is always the client.
    pub trusted_proxies: Vec<IpNet>,
}

impl Default for AuthLimits {
    fn default() -> Self {
        AuthLimits {
            address_burst: DEFAULT_ADDRESS_BURST,
            address_per_minute: DEFAULT_ADDRESS_PER_MINUTE,
            account_failures: DEFAULT_ACCOUNT_FAILURES,
            account_lockout: DEFAULT_ACCOUNT_LOCKOUT,
            trusted_proxies: Vec::new(),
        }
    }
}

/// An attempt refused, and how long to wait before the next one can pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limited {
    pub retry_after: Duration,
}

impl Limited {
    /// `429 too_many_attempts` with `Retry-After` in whole seconds, rounded up.
    pub fn response(self, id: &RequestId) -> Response {
        let err = ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_attempts",
            "Too many attempts. Wait a few minutes, then try again.",
            id,
        );
        let mut res = err.into_response();
        let secs = self.retry_after.as_millis().div_ceil(1000).max(1);
        res.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from(secs as u64));
        res
    }
}

/// The limiter's state, shared by every request (in `AppState`).
#[derive(Debug)]
pub struct AuthLimiter {
    limits: AuthLimits,
    /// Per client address, the instant its bucket is full again.
    addresses: Mutex<HashMap<Option<IpAddr>, Instant>>,
    accounts: Mutex<HashMap<String, Failures>>,
}

#[derive(Debug, Clone, Copy)]
struct Failures {
    count: u32,
    since: Instant,
    locked_until: Option<Instant>,
}

impl AuthLimiter {
    pub fn new(limits: AuthLimits) -> Arc<Self> {
        Arc::new(AuthLimiter { limits, addresses: Mutex::default(), accounts: Mutex::default() })
    }

    pub fn limits(&self) -> &AuthLimits {
        &self.limits
    }

    /// Takes one attempt from `client`'s bucket. `None` is a client whose address isn't known (no peer address, as in
    /// tests through the router): all of them share one bucket.
    ///
    /// The bucket is kept as the instant it would be full again (GCRA): each attempt moves it one interval later, and
    /// an attempt is refused while it is more than the burst's worth of intervals ahead of now.
    pub fn attempt(&self, client: Option<IpAddr>, now: Instant) -> Result<(), Limited> {
        let interval = Duration::from_secs(60) / self.limits.address_per_minute.max(1);
        let tolerance = interval * (self.limits.address_burst.max(1) - 1);
        let mut map = self.addresses.lock().unwrap_or_else(|e| e.into_inner());
        if !map.contains_key(&client) && map.len() >= MAX_ENTRIES {
            // A bucket that is full again is the same as none.
            map.retain(|_, full_at| *full_at > now);
            if map.len() >= MAX_ENTRIES {
                tracing::warn!("the sign-in limiter is full: a new client address was refused");
                return Err(Limited { retry_after: interval });
            }
        }
        let full_at = map.entry(client).or_insert(now);
        let start = (*full_at).max(now);
        let ahead = start - now;
        if ahead > tolerance {
            return Err(Limited { retry_after: ahead - tolerance });
        }
        *full_at = start + interval;
        Ok(())
    }

    /// Whether sign-in is locked for `email` (as stored: trimmed and lower-cased).
    pub fn account_locked(&self, email: &str, now: Instant) -> Result<(), Limited> {
        let map = self.accounts.lock().unwrap_or_else(|e| e.into_inner());
        match map.get(email).and_then(|f| f.locked_until) {
            Some(until) if until > now => Err(Limited { retry_after: until - now }),
            _ => Ok(()),
        }
    }

    /// Counts a wrong password for `email`; the one that reaches the limit locks it.
    pub fn sign_in_failed(&self, email: &str, now: Instant) {
        let window = self.limits.account_lockout;
        let max = self.limits.account_failures.max(1);
        let mut map = self.accounts.lock().unwrap_or_else(|e| e.into_inner());
        if !map.contains_key(email) && map.len() >= MAX_ENTRIES {
            map.retain(|_, f| !stale(f, window, now));
            if map.len() >= MAX_ENTRIES {
                tracing::warn!("the sign-in limiter is full: a failed sign-in was not counted");
                return;
            }
        }
        let entry = map.entry(email.to_owned()).or_insert(Failures { count: 0, since: now, locked_until: None });
        if stale(entry, window, now) {
            *entry = Failures { count: 0, since: now, locked_until: None };
        }
        entry.count += 1;
        if entry.count >= max {
            entry.locked_until = Some(now + window);
            entry.count = 0;
            entry.since = now + window;
            tracing::warn!("an account's sign-in was locked after too many wrong passwords");
        }
    }

    /// A right password: forgets `email`'s wrong ones.
    pub fn sign_in_succeeded(&self, email: &str) {
        self.accounts.lock().unwrap_or_else(|e| e.into_inner()).remove(email);
    }
}

/// An entry with no live lock whose counting window has passed.
fn stale(f: &Failures, window: Duration, now: Instant) -> bool {
    f.locked_until.is_none_or(|until| until <= now) && now.saturating_duration_since(f.since) >= window
}

/// The client's address, as [`client_address`] finds it. `None` when the connection's peer isn't known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientAddr(pub Option<IpAddr>);

impl FromRequestParts<AppState> for ClientAddr {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let peer = parts.extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip());
        Ok(ClientAddr(client_address(peer, &parts.headers, &state.auth_limiter.limits.trusted_proxies)))
    }
}

/// The client's address: `peer`, unless `peer` is a trusted proxy; then the right-most `X-Forwarded-For` address
/// that isn't one (each proxy appends the address it received from). An unreadable header, or one with only trusted
/// addresses, leaves the peer.
pub fn client_address(peer: Option<IpAddr>, headers: &HeaderMap, trusted: &[IpNet]) -> Option<IpAddr> {
    let peer = peer.map(|ip| ip.to_canonical())?;
    let is_trusted = |ip: &IpAddr| trusted.iter().any(|net| net.contains(ip));
    if !is_trusted(&peer) {
        return Some(peer);
    }
    let mut forwarded = Vec::new();
    for value in headers.get_all("x-forwarded-for") {
        let Ok(value) = value.to_str() else { return Some(peer) };
        for part in value.split(',') {
            match part.trim().parse::<IpAddr>() {
                Ok(ip) => forwarded.push(ip.to_canonical()),
                Err(_) => return Some(peer),
            }
        }
    }
    Some(forwarded.into_iter().rev().find(|ip| !is_trusted(ip)).unwrap_or(peer))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limiter(burst: u32, per_minute: u32, failures: u32, lockout_secs: u64) -> Arc<AuthLimiter> {
        AuthLimiter::new(AuthLimits {
            address_burst: burst,
            address_per_minute: per_minute,
            account_failures: failures,
            account_lockout: Duration::from_secs(lockout_secs),
            trusted_proxies: Vec::new(),
        })
    }

    fn ip(s: &str) -> Option<IpAddr> {
        Some(s.parse().unwrap())
    }

    #[test]
    fn an_address_gets_its_burst_then_its_rate() {
        let l = limiter(3, 6, 10, 900);
        let t0 = Instant::now();
        for _ in 0..3 {
            l.attempt(ip("100.64.0.2"), t0).unwrap();
        }
        let err = l.attempt(ip("100.64.0.2"), t0).unwrap_err();
        assert_eq!(err.retry_after, Duration::from_secs(10));
        // Another address has its own bucket.
        l.attempt(ip("100.64.0.3"), t0).unwrap();
        // Six a minute: one more after ten seconds, not before.
        assert!(l.attempt(ip("100.64.0.2"), t0 + Duration::from_secs(9)).is_err());
        l.attempt(ip("100.64.0.2"), t0 + Duration::from_secs(10)).unwrap();
        assert!(l.attempt(ip("100.64.0.2"), t0 + Duration::from_secs(10)).is_err());
        // The bucket refills to the burst, no further.
        let later = t0 + Duration::from_secs(3600);
        for _ in 0..3 {
            l.attempt(ip("100.64.0.2"), later).unwrap();
        }
        assert!(l.attempt(ip("100.64.0.2"), later).is_err());
    }

    #[test]
    fn an_account_is_locked_after_its_wrong_passwords_and_unlocked_after_the_lockout() {
        let l = limiter(100, 100, 3, 900);
        let t0 = Instant::now();
        let email = "someone@example.com";
        l.sign_in_failed(email, t0);
        l.sign_in_failed(email, t0);
        l.account_locked(email, t0).unwrap();
        l.sign_in_failed(email, t0 + Duration::from_secs(60));
        let err = l.account_locked(email, t0 + Duration::from_secs(60)).unwrap_err();
        assert_eq!(err.retry_after, Duration::from_secs(900));
        assert!(l.account_locked("other@example.com", t0).is_ok());
        assert!(l.account_locked(email, t0 + Duration::from_secs(959)).is_err());
        l.account_locked(email, t0 + Duration::from_secs(960)).unwrap();
        // After the lock, the count starts again: one more wrong password doesn't lock it.
        l.sign_in_failed(email, t0 + Duration::from_secs(960));
        l.account_locked(email, t0 + Duration::from_secs(960)).unwrap();
    }

    #[test]
    fn wrong_passwords_outside_the_window_and_a_right_one_are_forgotten() {
        let l = limiter(100, 100, 3, 900);
        let t0 = Instant::now();
        let email = "someone@example.com";
        l.sign_in_failed(email, t0);
        l.sign_in_failed(email, t0);
        l.sign_in_failed(email, t0 + Duration::from_secs(900));
        l.account_locked(email, t0 + Duration::from_secs(900)).unwrap();
        l.sign_in_failed(email, t0 + Duration::from_secs(901));
        l.sign_in_succeeded(email);
        l.sign_in_failed(email, t0 + Duration::from_secs(902));
        l.account_locked(email, t0 + Duration::from_secs(902)).unwrap();
    }

    #[test]
    fn the_client_address_believes_only_trusted_proxies() {
        let trusted: Vec<IpNet> = vec!["127.0.0.0/8".parse().unwrap(), "172.16.0.0/12".parse().unwrap()];
        let headers = |xff: &[&str]| {
            let mut h = HeaderMap::new();
            for v in xff {
                h.append("x-forwarded-for", v.parse().unwrap());
            }
            h
        };
        // An untrusted peer: its header is ignored.
        assert_eq!(client_address(ip("100.64.0.9"), &headers(&["100.64.0.2"]), &trusted), ip("100.64.0.9"));
        // A trusted peer: the right-most untrusted address, whatever the client put to its left.
        assert_eq!(client_address(ip("172.18.0.1"), &headers(&["1.2.3.4, 100.64.0.2"]), &trusted), ip("100.64.0.2"));
        assert_eq!(
            client_address(ip("172.18.0.1"), &headers(&["1.2.3.4", "100.64.0.2, 127.0.0.1"]), &trusted),
            ip("100.64.0.2")
        );
        // No header, a malformed one, or only proxies: the peer.
        assert_eq!(client_address(ip("172.18.0.1"), &headers(&[]), &trusted), ip("172.18.0.1"));
        assert_eq!(client_address(ip("172.18.0.1"), &headers(&["nonsense"]), &trusted), ip("172.18.0.1"));
        assert_eq!(client_address(ip("172.18.0.1"), &headers(&["127.0.0.1"]), &trusted), ip("172.18.0.1"));
        // An IPv4 peer seen on an IPv6 socket is the same address.
        assert_eq!(client_address(ip("::ffff:100.64.0.9"), &headers(&[]), &trusted), ip("100.64.0.9"));
        assert_eq!(client_address(ip("::ffff:127.0.0.1"), &headers(&["100.64.0.2"]), &trusted), ip("100.64.0.2"));
        // No proxies trusted: the header never counts.
        assert_eq!(client_address(ip("127.0.0.1"), &headers(&["100.64.0.2"]), &[]), ip("127.0.0.1"));
        assert_eq!(client_address(None, &headers(&["100.64.0.2"]), &trusted), None);
    }

    #[test]
    fn retry_after_is_whole_seconds_rounded_up() {
        let id = RequestId("id".to_owned());
        let res = Limited { retry_after: Duration::from_millis(1500) }.response(&id);
        assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(res.headers()[header::RETRY_AFTER], "2");
        let res = Limited { retry_after: Duration::ZERO }.response(&id);
        assert_eq!(res.headers()[header::RETRY_AFTER], "1");
    }
}
