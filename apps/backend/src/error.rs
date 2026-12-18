//! The `Error` body of `contracts/openapi.yaml`: a stable `code` the app branches on, a `message` for people, and the
//! request id. Messages never hold health values, keys or emails.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use crate::request_id::RequestId;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FieldError {
    pub field: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ErrorBody {
    pub code: &'static str,
    pub message: String,
    pub request_id: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldError>,
}

#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: StatusCode,
    pub body: ErrorBody,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>, request_id: &RequestId) -> Self {
        ApiError {
            status,
            body: ErrorBody { code, message: message.into(), request_id: request_id.0.clone(), fields: Vec::new() },
        }
    }

    pub fn not_found(request_id: &RequestId) -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", "Nothing here.", request_id)
    }

    pub fn method_not_allowed(request_id: &RequestId) -> Self {
        Self::new(
            StatusCode::METHOD_NOT_ALLOWED,
            "method_not_allowed",
            "This path doesn't take that method.",
            request_id,
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(self.body)).into_response()
    }
}
