//! Authentication: passwords, tokens, the [`AuthUser`] extractor every signed-in endpoint takes, and the account
//! endpoints (`docs/pulse/architecture.md`, "Multi-user").

pub mod handlers;
pub mod limits;
pub mod password;
pub mod tokens;

use axum::extract::FromRequestParts;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;

use crate::accounts;
use crate::app::AppState;
use crate::db;
use crate::error::ApiError;
use crate::request_id::RequestId;
use crate::scope::UserScope;

/// The signed-in user, from the request's bearer access token. A handler that takes it answers `401 unauthorized`
/// without a live token, before it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthUser {
    /// The user the access token proved: what every repository call of the handler takes.
    pub scope: UserScope,
    /// The device the access token was issued to.
    pub device_id: String,
    pub is_admin: bool,
}

/// [`AuthUser`], for admin-only endpoints: anyone else signed in gets `403 forbidden`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminUser(pub AuthUser);

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let id = request_id(parts);
        let token = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split_once(' '))
            .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
            .map(|(_, token)| token.trim())
            .filter(|token| !token.is_empty())
            .ok_or_else(|| ApiError::unauthorized(&id))?;
        let session = accounts::session(&state.db, &tokens::hash(token), db::now_ms()).await.map_err(|_| {
            tracing::error!("the access token lookup failed");
            ApiError::internal(&id)
        })?;
        let session = session.ok_or_else(|| ApiError::unauthorized(&id))?;
        Ok(AuthUser {
            scope: UserScope::authenticated(session.user_id),
            device_id: session.device_id,
            is_admin: session.is_admin != 0,
        })
    }
}

impl FromRequestParts<AppState> for AdminUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let user = AuthUser::from_request_parts(parts, state).await?;
        if user.is_admin { Ok(AdminUser(user)) } else { Err(ApiError::forbidden(&request_id(parts))) }
    }
}

fn request_id(parts: &Parts) -> RequestId {
    parts.extensions.get::<RequestId>().cloned().unwrap_or_else(|| RequestId(String::new()))
}
