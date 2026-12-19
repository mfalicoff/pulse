//! [`ApiJson`]: axum's `Json` body extractor, refusing a bad body with the contract's `Error` instead of plain text.

use axum::Json;
use axum::extract::{FromRequest, Request};
use serde::de::DeserializeOwned;

use crate::error::ApiError;
use crate::request_id::RequestId;

/// A JSON request body. A missing, malformed or mistyped body answers `400 invalid_request`. The parser's message is
/// not passed on: it can quote the body.
pub struct ApiJson<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for ApiJson<T> {
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let id = req.extensions().get::<RequestId>().cloned().unwrap_or_else(|| RequestId(String::new()));
        match Json::<T>::from_request(req, state).await {
            Ok(Json(value)) => Ok(ApiJson(value)),
            Err(_) => Err(ApiError::new(
                axum::http::StatusCode::BAD_REQUEST,
                "invalid_request",
                "The body isn't the JSON this request takes.",
                &id,
            )),
        }
    }
}
