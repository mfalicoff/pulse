//! The account endpoints of `contracts/openapi.yaml`: the server's setup state, sign-up, sign-in, token refresh, the
//! signed-in account, its devices, and the admin's invites.

use std::time::Instant;

use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use super::limits::ClientAddr;
use super::{AdminUser, AuthUser, password, tokens};
use crate::accounts::{self, ProfileError, Refreshed, RegisterError, Tokens, User};
use crate::app::AppState;
use crate::db;
use crate::error::{ApiError, FieldError};
use crate::instant::rfc3339;
use crate::json::ApiJson;
use crate::request_id::RequestId;
use crate::scope::UserScope;

/// The shortest password accepted at sign-up.
pub const MIN_PASSWORD_CHARS: usize = 8;
/// The longest password accepted, so a huge body can't keep the hasher busy.
pub const MAX_PASSWORD_CHARS: usize = 256;
/// The longest email accepted (RFC 5321's limit for a path).
pub const MAX_EMAIL_CHARS: usize = 254;
/// The longest account name accepted.
pub const MAX_NAME_CHARS: usize = 100;
/// The longest device name accepted.
pub const MAX_DEVICE_NAME_CHARS: usize = 100;
/// How long an invite lasts when the admin doesn't say.
pub const DEFAULT_INVITE_DAYS: i64 = 7;
/// The longest an invite can last.
pub const MAX_INVITE_DAYS: i64 = 30;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Serialize)]
pub struct ServerStatus {
    pub setup_required: bool,
}

#[derive(Debug, Deserialize)]
pub struct RegisterRequest {
    pub email: String,
    pub password: String,
    pub device_name: String,
    #[serde(default)]
    pub invite_code: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct AccountUpdate {
    pub email: String,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PasswordChange {
    pub current_password: String,
    pub new_password: String,
}

#[derive(Debug, Deserialize)]
pub struct SignInRequest {
    pub email: String,
    pub password: String,
    pub device_name: String,
}

#[derive(Debug, Deserialize)]
pub struct RefreshRequest {
    pub refresh_token: String,
}

#[derive(Debug, Serialize)]
pub struct Account {
    pub id: String,
    pub email: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub is_admin: bool,
    pub created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password_changed_at: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Session {
    pub token_type: &'static str,
    pub access_token: String,
    pub access_expires_at: String,
    pub refresh_token: String,
    pub refresh_expires_at: String,
    pub device_id: String,
    pub account: Account,
}

#[derive(Debug, Serialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub last_used_at: String,
    /// Whether this is the device the request came from.
    pub current: bool,
}

#[derive(Debug, Serialize)]
pub struct DeviceList {
    pub devices: Vec<Device>,
}

#[derive(Debug, Default, Deserialize)]
pub struct InviteRequest {
    #[serde(default)]
    pub expires_in_days: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct Invite {
    pub id: String,
    pub code: String,
    pub created_at: String,
    pub expires_at: String,
}

/// `GET /api/v1/server`: whether the server waits for its first account.
pub async fn server_status(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
) -> Result<Json<ServerStatus>, ApiError> {
    let setup_required = accounts::setup_required(&state.db).await.map_err(db_error(&id))?;
    Ok(Json(ServerStatus { setup_required }))
}

/// `POST /api/v1/auth/register`: creates an account (the admin on an empty server, otherwise with an invite) and signs
/// it in on this device. Limited per client address (`src/auth/limits.rs`).
pub async fn register(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    ClientAddr(client): ClientAddr,
    ApiJson(req): ApiJson<RegisterRequest>,
) -> Result<(StatusCode, Json<Session>), Response> {
    if let Err(limited) = state.auth_limiter.attempt(client, Instant::now()) {
        tracing::info!("sign-up refused: too many attempts from this client");
        return Err(limited.response(&id));
    }
    register_checked(&state, &id, req).await.map_err(IntoResponse::into_response)
}

async fn register_checked(
    state: &AppState,
    id: &RequestId,
    req: RegisterRequest,
) -> Result<(StatusCode, Json<Session>), ApiError> {
    let id = id.clone();
    let email = normalize_email(&req.email);
    let device_name = req.device_name.trim().to_owned();
    let name = normalize_name(req.name.as_deref());
    let mut fields = Vec::new();
    check_email(&email, &mut fields);
    check_name(name.as_deref(), &mut fields);
    check_new_password(&req.password, "password", &mut fields);
    check_device_name(&device_name, &mut fields);
    if !fields.is_empty() {
        return Err(ApiError::invalid_request(fields, &id));
    }

    let invite_hash = req
        .invite_code
        .as_deref()
        .map(tokens::normalize_invite_code)
        .filter(|code| !code.is_empty())
        .map(|code| tokens::hash(&code));
    let password_hash = password::hash(req.password).await.ok_or_else(|| {
        tracing::error!("password hashing failed");
        ApiError::internal(&id)
    })?;
    let now = db::now_ms();
    match accounts::register(
        &state.db,
        &email,
        name.as_deref(),
        &password_hash,
        invite_hash.as_deref(),
        &device_name,
        now,
    )
    .await
    {
        Ok((user, tokens)) => {
            tracing::info!(admin = user.admin(), "account created");
            Ok((StatusCode::CREATED, Json(session(&user, tokens))))
        }
        Err(RegisterError::EmailTaken) => Err(ApiError::new(
            StatusCode::CONFLICT,
            "email_taken",
            "An account already uses this email. Sign in instead.",
            &id,
        )),
        Err(RegisterError::InvalidInvite) => Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_invite",
            "This server needs a valid invite code from its admin. The code may be wrong, used or expired.",
            &id,
        )),
        Err(RegisterError::Db(err)) => Err(db_error(&id)(err)),
    }
}

/// `POST /api/v1/auth/sign-in`: checks the email and password and signs the account in on a new device. Limited per
/// client address, and per account after too many wrong passwords (`src/auth/limits.rs`).
pub async fn sign_in(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    ClientAddr(client): ClientAddr,
    ApiJson(req): ApiJson<SignInRequest>,
) -> Result<Json<Session>, Response> {
    if let Err(limited) = state.auth_limiter.attempt(client, Instant::now()) {
        tracing::info!("sign-in refused: too many attempts from this client");
        return Err(limited.response(&id));
    }
    let email = normalize_email(&req.email);
    if let Err(limited) = state.auth_limiter.account_locked(&email, Instant::now()) {
        tracing::info!("sign-in refused: the account is locked after too many wrong passwords");
        return Err(limited.response(&id));
    }
    sign_in_checked(&state, &id, req).await.map_err(IntoResponse::into_response)
}

async fn sign_in_checked(state: &AppState, id: &RequestId, req: SignInRequest) -> Result<Json<Session>, ApiError> {
    let id = id.clone();
    let email = normalize_email(&req.email);
    let device_name = req.device_name.trim().to_owned();
    let mut fields = Vec::new();
    if email.is_empty() {
        fields.push(FieldError::new("email", "Enter your email."));
    }
    if req.password.is_empty() {
        fields.push(FieldError::new("password", "Enter your password."));
    } else if req.password.chars().count() > MAX_PASSWORD_CHARS {
        fields.push(FieldError::new("password", "Use at most 256 characters."));
    }
    check_device_name(&device_name, &mut fields);
    if !fields.is_empty() {
        return Err(ApiError::invalid_request(fields, &id));
    }

    let user = accounts::user_by_email(&state.db, &email).await.map_err(db_error(&id))?;
    let matches = password::verify(req.password, user.as_ref().map(|u| u.password_hash.clone())).await;
    let Some(user) = user.filter(|_| matches) else {
        state.auth_limiter.sign_in_failed(&email, Instant::now());
        tracing::info!("sign-in refused");
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            "The email or password is wrong.",
            &id,
        ));
    };
    state.auth_limiter.sign_in_succeeded(&email);
    // The password proved who this is.
    let scope = UserScope::authenticated(user.id.clone());
    let tokens = accounts::sign_in(&state.db, &scope, &device_name, db::now_ms()).await.map_err(db_error(&id))?;
    Ok(Json(session(&user, tokens)))
}

/// `POST /api/v1/auth/refresh`: trades a refresh token for new tokens. The old one is used up; presenting it again
/// revokes the device. Limited per client address (`src/auth/limits.rs`).
pub async fn refresh(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    ClientAddr(client): ClientAddr,
    ApiJson(req): ApiJson<RefreshRequest>,
) -> Result<Json<Session>, Response> {
    if let Err(limited) = state.auth_limiter.attempt(client, Instant::now()) {
        tracing::info!("refresh refused: too many attempts from this client");
        return Err(limited.response(&id));
    }
    refresh_checked(&state, &id, req).await.map_err(IntoResponse::into_response)
}

async fn refresh_checked(state: &AppState, id: &RequestId, req: RefreshRequest) -> Result<Json<Session>, ApiError> {
    let id = id.clone();
    let token = req.refresh_token.trim();
    if token.is_empty() {
        return Err(ApiError::invalid_request(vec![FieldError::new("refresh_token", "Required.")], &id));
    }
    let refreshed = accounts::refresh(&state.db, &tokens::hash(token), db::now_ms()).await.map_err(db_error(&id))?;
    match refreshed {
        Refreshed::Rotated { user, tokens } => {
            let user = accounts::user(&state.db, &user).await.map_err(db_error(&id))?;
            let user = user.ok_or_else(|| ApiError::unauthorized(&id))?;
            Ok(Json(session(&user, tokens)))
        }
        Refreshed::Reused => {
            tracing::warn!("a used refresh token was presented again: its device was revoked");
            Err(ApiError::unauthorized(&id))
        }
        Refreshed::Invalid => Err(ApiError::unauthorized(&id)),
    }
}

/// `GET /api/v1/me`: the signed-in account.
pub async fn me(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
) -> Result<Json<Account>, ApiError> {
    let user = accounts::user(&state.db, &auth.scope).await.map_err(db_error(&id))?;
    let user = user.ok_or_else(|| ApiError::unauthorized(&id))?;
    Ok(Json(account(&user)))
}

/// `PUT /api/v1/me`: replaces the signed-in account's email and name. No name, or a blank one, removes it.
pub async fn update_me(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    ApiJson(req): ApiJson<AccountUpdate>,
) -> Result<Json<Account>, ApiError> {
    let email = normalize_email(&req.email);
    let name = normalize_name(req.name.as_deref());
    let mut fields = Vec::new();
    check_email(&email, &mut fields);
    check_name(name.as_deref(), &mut fields);
    if !fields.is_empty() {
        return Err(ApiError::invalid_request(fields, &id));
    }
    match accounts::update_profile(&state.db, &auth.scope, &email, name.as_deref()).await {
        Ok(user) => {
            tracing::info!("account profile changed");
            Ok(Json(account(&user)))
        }
        Err(ProfileError::EmailTaken) => {
            Err(ApiError::new(StatusCode::CONFLICT, "email_taken", "Another account already uses this email.", &id))
        }
        Err(ProfileError::NotFound) => Err(ApiError::unauthorized(&id)),
        Err(ProfileError::Db(err)) => Err(db_error(&id)(err)),
    }
}

/// `POST /api/v1/me/password`: replaces the signed-in account's password once the current one is confirmed. Every
/// device stays signed in. Wrong current passwords count towards the account's sign-in lock (`src/auth/limits.rs`),
/// so a signed-in phone can't be used to guess the password faster than sign-in allows.
pub async fn change_password(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    ApiJson(req): ApiJson<PasswordChange>,
) -> Result<StatusCode, Response> {
    let mut fields = Vec::new();
    if req.current_password.is_empty() {
        fields.push(FieldError::new("current_password", "Enter your current password."));
    } else if req.current_password.chars().count() > MAX_PASSWORD_CHARS {
        fields.push(FieldError::new("current_password", "Use at most 256 characters."));
    }
    check_new_password(&req.new_password, "new_password", &mut fields);
    if !fields.is_empty() {
        return Err(ApiError::invalid_request(fields, &id).into_response());
    }

    let user = accounts::user(&state.db, &auth.scope).await.map_err(|e| db_error(&id)(e).into_response())?;
    let user = user.ok_or_else(|| ApiError::unauthorized(&id).into_response())?;
    if let Err(limited) = state.auth_limiter.account_locked(&user.email, Instant::now()) {
        tracing::info!("password change refused: the account is locked after too many wrong passwords");
        return Err(limited.response(&id));
    }
    if !password::verify(req.current_password, Some(user.password_hash.clone())).await {
        state.auth_limiter.sign_in_failed(&user.email, Instant::now());
        tracing::info!("password change refused: wrong current password");
        // Not 401: the session is fine, and the app must not take this for a signed-out device.
        return Err(ApiError::new(StatusCode::FORBIDDEN, "invalid_credentials", "The current password is wrong.", &id)
            .into_response());
    }
    state.auth_limiter.sign_in_succeeded(&user.email);

    let password_hash = password::hash(req.new_password).await.ok_or_else(|| {
        tracing::error!("password hashing failed");
        ApiError::internal(&id).into_response()
    })?;
    let changed = accounts::change_password(&state.db, &auth.scope, &password_hash, db::now_ms())
        .await
        .map_err(|e| db_error(&id)(e).into_response())?;
    if !changed {
        return Err(ApiError::unauthorized(&id).into_response());
    }
    tracing::info!("password changed");
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/v1/devices`: the signed-in account's devices.
pub async fn devices(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
) -> Result<Json<DeviceList>, ApiError> {
    let devices = accounts::devices(&state.db, &auth.scope).await.map_err(db_error(&id))?;
    let devices = devices
        .into_iter()
        .map(|d| Device {
            current: d.id == auth.device_id,
            id: d.id,
            name: d.name,
            created_at: rfc3339(d.created_at),
            last_used_at: rfc3339(d.last_used_at),
        })
        .collect();
    Ok(Json(DeviceList { devices }))
}

/// `DELETE /api/v1/devices/{id}`: signs one of the account's devices out, this one included. Another account's device
/// is not found.
pub async fn revoke_device(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    auth: AuthUser,
    Path(device_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let found = accounts::revoke_device(&state.db, &auth.scope, &device_id).await.map_err(db_error(&id))?;
    if found {
        tracing::info!("device revoked");
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found(&id))
    }
}

/// `POST /api/v1/admin/invites`: the admin creates an invite code. The code is shown once; the server keeps its hash.
pub async fn create_invite(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    AdminUser(admin): AdminUser,
    body: axum::body::Bytes,
) -> Result<(StatusCode, Json<Invite>), ApiError> {
    // The body is optional: none means the defaults.
    let req: InviteRequest = if body.iter().all(u8::is_ascii_whitespace) {
        InviteRequest::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| {
            ApiError::new(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "The body isn't the JSON this request takes.",
                &id,
            )
        })?
    };
    let days = req.expires_in_days.unwrap_or(DEFAULT_INVITE_DAYS);
    if !(1..=MAX_INVITE_DAYS).contains(&days) {
        return Err(ApiError::invalid_request(
            vec![FieldError::new("expires_in_days", "Use a whole number of days from 1 to 30.")],
            &id,
        ));
    }
    let code = tokens::new_invite_code();
    let now = db::now_ms();
    let expires_at = now + days * DAY_MS;
    let invite_id = accounts::create_invite(
        &state.db,
        &admin.scope,
        &tokens::hash(&tokens::normalize_invite_code(&code)),
        now,
        expires_at,
    )
    .await
    .map_err(db_error(&id))?;
    tracing::info!("invite created");
    Ok((
        StatusCode::CREATED,
        Json(Invite { id: invite_id, code, created_at: rfc3339(now), expires_at: rfc3339(expires_at) }),
    ))
}

/// An email as stored and looked up: trimmed and lower-cased.
pub fn normalize_email(email: &str) -> String {
    email.trim().to_lowercase()
}

fn check_email(email: &str, fields: &mut Vec<FieldError>) {
    let valid = email.chars().count() <= MAX_EMAIL_CHARS
        && !email.chars().any(char::is_whitespace)
        && email.split_once('@').is_some_and(|(local, domain)| !local.is_empty() && domain.contains('.'))
        && !email.ends_with('.');
    if !valid {
        fields.push(FieldError::new("email", "Enter an email address, such as name@example.com."));
    }
}

/// A name as stored: trimmed, and none when blank.
pub fn normalize_name(name: Option<&str>) -> Option<String> {
    name.map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned)
}

fn check_name(name: Option<&str>, fields: &mut Vec<FieldError>) {
    let Some(name) = name else { return };
    if name.chars().count() > MAX_NAME_CHARS {
        fields.push(FieldError::new("name", "Use at most 100 characters."));
    } else if name.chars().any(char::is_control) {
        fields.push(FieldError::new("name", "Use letters, spaces and punctuation only."));
    }
}

/// The account rule for a new password (architecture.md, "Multi-user"): 8 to 256 characters.
fn check_new_password(password: &str, field: &'static str, fields: &mut Vec<FieldError>) {
    let chars = password.chars().count();
    if chars < MIN_PASSWORD_CHARS {
        fields.push(FieldError::new(field, "Use at least 8 characters."));
    } else if chars > MAX_PASSWORD_CHARS {
        fields.push(FieldError::new(field, "Use at most 256 characters."));
    }
}

fn check_device_name(name: &str, fields: &mut Vec<FieldError>) {
    if name.is_empty() {
        fields.push(FieldError::new("device_name", "Name this device."));
    } else if name.chars().count() > MAX_DEVICE_NAME_CHARS {
        fields.push(FieldError::new("device_name", "Use at most 100 characters."));
    }
}

fn account(user: &User) -> Account {
    Account {
        id: user.id.clone(),
        email: user.email.clone(),
        name: user.name.clone(),
        is_admin: user.admin(),
        created_at: rfc3339(user.created_at),
        password_changed_at: user.password_changed_at.map(rfc3339),
    }
}

fn session(user: &User, tokens: Tokens) -> Session {
    Session {
        token_type: "Bearer",
        access_token: tokens.access_token,
        access_expires_at: rfc3339(tokens.access_expires_at),
        refresh_token: tokens.refresh_token,
        refresh_expires_at: rfc3339(tokens.refresh_expires_at),
        device_id: tokens.device_id,
        account: account(user),
    }
}

/// Maps a database error to `500 internal`, logging only that the database failed.
fn db_error<E>(id: &RequestId) -> impl Fn(E) -> ApiError + '_ {
    move |_| {
        tracing::error!("a database query failed");
        ApiError::internal(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn email_errors(email: &str) -> usize {
        let mut fields = Vec::new();
        check_email(&normalize_email(email), &mut fields);
        fields.len()
    }

    #[test]
    fn emails_are_normalised_and_checked() {
        assert_eq!(normalize_email("  Someone@Example.COM "), "someone@example.com");
        assert_eq!(email_errors("someone@example.com"), 0);
        for bad in ["", "someone", "@example.com", "someone@localhost", "some one@example.com", "a@example."] {
            assert_eq!(email_errors(bad), 1, "{bad:?}");
        }
        assert_eq!(email_errors(&format!("{}@example.com", "a".repeat(250))), 1);
    }

    fn name_errors(name: &str) -> usize {
        let mut fields = Vec::new();
        check_name(normalize_name(Some(name)).as_deref(), &mut fields);
        fields.len()
    }

    #[test]
    fn names_are_trimmed_optional_and_checked() {
        assert_eq!(normalize_name(Some("  Alex Example ")), Some("Alex Example".to_owned()));
        assert_eq!(normalize_name(Some("   ")), None);
        assert_eq!(normalize_name(None), None);
        assert_eq!(name_errors("A"), 0);
        assert_eq!(name_errors(&"é".repeat(100)), 0);
        assert_eq!(name_errors(&"a".repeat(101)), 1);
        assert_eq!(name_errors("Alex\nExample"), 1);
    }
}
