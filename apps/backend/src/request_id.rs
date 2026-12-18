//! The request id: taken from a well-formed `X-Request-Id` header or generated, carried by every log line of the
//! request (the `request` span), returned in the `X-Request-Id` response header and in every error body.

use std::time::Instant;

use axum::extract::{MatchedPath, Request};
use axum::http::{HeaderName, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;
use tracing::Instrument;

pub const REQUEST_ID_HEADER: HeaderName = HeaderName::from_static("x-request-id");

/// The longest request id accepted from a client.
const MAX_LEN: usize = 64;

/// The current request's id, in the request's extensions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestId(pub String);

impl RequestId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A client's id is kept only when it is short and made of letters, digits, `-` and `_`, so it can't forge log
/// content. Anything else is replaced by a new UUID.
fn accepted(value: &HeaderValue) -> Option<String> {
    let value = value.to_str().ok()?;
    let ok = !value.is_empty()
        && value.len() <= MAX_LEN
        && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    ok.then(|| value.to_owned())
}

/// Middleware: sets the request id, runs the request in a `request` span and logs one line when it finishes.
///
/// The span records the route template (`/api/v1/activities/{id}`), never the path itself or its query, so ids and
/// parameters stay out of the logs. Health checks finish at `debug`, so a probe every few seconds doesn't flood the
/// log.
pub async fn middleware(mut req: Request, next: Next) -> Response {
    let id =
        req.headers().get(REQUEST_ID_HEADER).and_then(accepted).unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    req.extensions_mut().insert(RequestId(id.clone()));

    let route = req.extensions().get::<MatchedPath>().map_or("unmatched", |p| p.as_str()).to_owned();
    let quiet = route == "/healthz" || route == "/readyz";
    let span = tracing::info_span!("request", request_id = %id, method = %req.method(), route = %route);

    let started = Instant::now();
    let mut res = next.run(req).instrument(span.clone()).await;
    let status = res.status().as_u16();
    let latency_ms = started.elapsed().as_millis() as u64;
    span.in_scope(|| {
        if quiet && status < 400 {
            tracing::debug!(status, latency_ms, "request finished");
        } else {
            tracing::info!(status, latency_ms, "request finished");
        }
    });

    if let Ok(value) = HeaderValue::from_str(&id) {
        res.headers_mut().insert(REQUEST_ID_HEADER, value);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_a_well_formed_id() {
        assert_eq!(accepted(&HeaderValue::from_static("abc-123_DEF")), Some("abc-123_DEF".to_owned()));
    }

    #[test]
    fn refuses_anything_else() {
        for bad in ["", "has space", "quote\"", "a/b", "{\"json\":1}"] {
            assert_eq!(accepted(&HeaderValue::from_str(bad).unwrap()), None, "{bad:?}");
        }
        assert_eq!(accepted(&HeaderValue::from_str(&"a".repeat(MAX_LEN + 1)).unwrap()), None);
        assert!(accepted(&HeaderValue::from_str(&"a".repeat(MAX_LEN)).unwrap()).is_some());
    }
}
