//! The accounts repository: users, invites, devices and their tokens (`docs/pulse/architecture.md`, "Multi-user").
//!
//! Two kinds of lookup find a user without one being signed in, because they are how a user is found: an email at
//! sign-in, and the hash of a token. Their queries are marked `isolation: unscoped` for `tests/scoped_sql.rs`.
//! Everything else takes the authenticated user's [`UserScope`] and is scoped by it, so one user can never read or
//! revoke another's devices.
//!
//! Tokens and invite codes are stored as their SHA-256 ([`crate::auth::tokens::hash`]), never their value.

use sqlx::{Any, AnyPool, Transaction};

use crate::scope::UserScope;
use crate::server_settings;

/// How long an access token lasts: 15 minutes.
pub const ACCESS_TOKEN_TTL_MS: i64 = 15 * 60 * 1000;
/// How long a refresh token lasts if it isn't used: 60 days. Each use rotates it and starts a new 60 days.
pub const REFRESH_TOKEN_TTL_MS: i64 = 60 * 24 * 60 * 60 * 1000;
/// The `server_settings` key that holds the admin's id once the first account exists.
pub const ADMIN_SETTING: &str = "admin_user_id";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct User {
    pub id: String,
    pub email: String,
    /// The account's name, 1 to 100 characters, if it has one.
    pub name: Option<String>,
    pub password_hash: String,
    /// 1 for the admin, 0 otherwise.
    pub is_admin: i64,
    pub created_at: i64,
    /// When the password was last set: at sign-up, then at each change.
    pub password_changed_at: Option<i64>,
}

impl User {
    pub fn admin(&self) -> bool {
        self.is_admin != 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub created_at: i64,
    pub last_used_at: i64,
}

/// A new access and refresh token pair for a device. The values are returned once and stored only as hashes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tokens {
    pub device_id: String,
    pub access_token: String,
    pub access_expires_at: i64,
    pub refresh_token: String,
    pub refresh_expires_at: i64,
}

/// Who an access token belongs to.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Session {
    pub user_id: String,
    pub device_id: String,
    pub is_admin: i64,
}

#[derive(Debug, sqlx::FromRow)]
struct RefreshRow {
    device_id: String,
    user_id: String,
    expires_at: i64,
    used_at: Option<i64>,
}

/// Changing the email or the name failed.
#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("another account already uses this email")]
    EmailTaken,
    #[error("the account no longer exists")]
    NotFound,
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

#[derive(Debug, thiserror::Error)]
pub enum RegisterError {
    #[error("an account already uses this email")]
    EmailTaken,
    #[error("the invite code is missing, unknown, used or expired")]
    InvalidInvite,
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// What presenting a refresh token did.
#[derive(Debug)]
pub enum Refreshed {
    /// The token was live: here are the device's new tokens, for the user the token proved.
    Rotated { user: UserScope, tokens: Tokens },
    /// Unknown or expired: nothing changed.
    Invalid,
    /// Already used: the device was revoked.
    Reused,
}

/// Whether the server still waits for its first account, which becomes the admin.
pub async fn setup_required(pool: &AnyPool) -> Result<bool, sqlx::Error> {
    Ok(server_settings::get(pool, ADMIN_SETTING).await?.is_none())
}

/// The account with this (normalised) email: how sign-in finds a user.
pub async fn user_by_email(pool: &AnyPool, email: &str) -> Result<Option<User>, sqlx::Error> {
    // isolation: unscoped, sign-in finds the account by its email before anyone is signed in
    crate::query_as!(
        User,
        "SELECT id, email, name, password_hash, is_admin, created_at, password_changed_at FROM users WHERE email = $1",
        email
    )
    .fetch_optional(pool)
    .await
}

/// The signed-in user's own account.
pub async fn user(pool: &AnyPool, user: &UserScope) -> Result<Option<User>, sqlx::Error> {
    let user_id = user.user_id();
    crate::query_as!(
        User,
        "SELECT id, email, name, password_hash, is_admin, created_at, password_changed_at FROM users WHERE id = $1",
        user_id
    )
    .fetch_optional(pool)
    .await
}

/// Creates an account and signs it in on a new device. The first account on the server becomes the admin and needs no
/// invite; every later one needs a live invite (`invite_hash`), which it uses up.
pub async fn register(
    pool: &AnyPool,
    email: &str,
    name: Option<&str>,
    password_hash: &str,
    invite_hash: Option<&str>,
    device_name: &str,
    now: i64,
) -> Result<(User, Tokens), RegisterError> {
    let mut tx = pool.begin().await?;
    // isolation: unscoped, sign-up checks that no account uses the email yet
    let taken = crate::query_scalar!(i64, r#"SELECT count(*) AS "count!" FROM users WHERE email = $1"#, email)
        .fetch_one(&mut *tx)
        .await?;
    if taken > 0 {
        return Err(RegisterError::EmailTaken);
    }

    let id = uuid::Uuid::new_v4().to_string();
    // isolation: unscoped, creates the account, whose id is new
    let inserted = crate::query!(
        "INSERT INTO users (id, email, name, password_hash, is_admin, created_at, password_changed_at)
         VALUES ($1, $2, $3, $4, 0, $5, $6)",
        &id,
        email,
        name,
        password_hash,
        now,
        now
    )
    .execute(&mut *tx)
    .await;
    match inserted {
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => return Err(RegisterError::EmailTaken),
        other => other?,
    };

    // The first account claims the admin setting. The claim is a write in this transaction, so two first sign-ups at
    // once can't both win: the loser falls through to needing an invite.
    let claimed = crate::query!(
        "INSERT INTO server_settings (key, value, updated_at) VALUES ($1, $2, $3) ON CONFLICT (key) DO NOTHING",
        ADMIN_SETTING,
        &id,
        now
    )
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;

    if claimed {
        crate::query!("UPDATE users SET is_admin = 1 WHERE id = $1", &id).execute(&mut *tx).await?;
    } else {
        let invite_hash = invite_hash.ok_or(RegisterError::InvalidInvite)?;
        let used = crate::query!(
            "UPDATE invites SET used_by = $1, used_at = $2
             WHERE code_hash = $3 AND used_at IS NULL AND expires_at > $4",
            &id,
            now,
            invite_hash,
            now
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if used != 1 {
            return Err(RegisterError::InvalidInvite);
        }
    }

    let device_id = create_device(&mut tx, &id, device_name, now).await?;
    let tokens = issue_tokens(&mut tx, &id, &device_id, now).await?;
    let user = crate::query_as!(
        User,
        "SELECT id, email, name, password_hash, is_admin, created_at, password_changed_at FROM users WHERE id = $1",
        &id
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((user, tokens))
}

/// Replaces the user's email and name (`None` removes the name). Returns the account as it is now.
pub async fn update_profile(
    pool: &AnyPool,
    user: &UserScope,
    email: &str,
    name: Option<&str>,
) -> Result<User, ProfileError> {
    let user_id = user.user_id();
    let mut tx = pool.begin().await?;
    // isolation: unscoped, an email belongs to one account, so the check looks at every account's
    let taken = crate::query_scalar!(
        i64,
        r#"SELECT count(*) AS "count!" FROM users WHERE email = $1 AND id <> $2"#,
        email,
        user_id
    )
    .fetch_one(&mut *tx)
    .await?;
    if taken > 0 {
        return Err(ProfileError::EmailTaken);
    }
    let updated = crate::query!("UPDATE users SET email = $1, name = $2 WHERE id = $3", email, name, user_id)
        .execute(&mut *tx)
        .await;
    let updated = match updated {
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => return Err(ProfileError::EmailTaken),
        other => other?.rows_affected(),
    };
    if updated != 1 {
        return Err(ProfileError::NotFound);
    }
    let account = crate::query_as!(
        User,
        "SELECT id, email, name, password_hash, is_admin, created_at, password_changed_at FROM users WHERE id = $1",
        user_id
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(account)
}

/// Replaces the user's password hash, after the current password was checked. Every device stays signed in. Returns
/// whether the account still exists.
pub async fn change_password(
    pool: &AnyPool,
    user: &UserScope,
    password_hash: &str,
    now: i64,
) -> Result<bool, sqlx::Error> {
    let user_id = user.user_id();
    let updated = crate::query!(
        "UPDATE users SET password_hash = $1, password_changed_at = $2 WHERE id = $3",
        password_hash,
        now,
        user_id
    )
    .execute(pool)
    .await?
    .rows_affected();
    Ok(updated == 1)
}

/// Signs the user in on a new device, after its password was checked.
pub async fn sign_in(pool: &AnyPool, user: &UserScope, device_name: &str, now: i64) -> Result<Tokens, sqlx::Error> {
    let user_id = user.user_id();
    let mut tx = pool.begin().await?;
    let device_id = create_device(&mut tx, user_id, device_name, now).await?;
    let tokens = issue_tokens(&mut tx, user_id, &device_id, now).await?;
    tx.commit().await?;
    Ok(tokens)
}

/// Presents a refresh token. A live one is used up and replaced, with a new access token; one already used means it
/// was copied, so its device is revoked.
pub async fn refresh(pool: &AnyPool, refresh_hash: &str, now: i64) -> Result<Refreshed, sqlx::Error> {
    let mut tx = pool.begin().await?;
    // isolation: unscoped, the refresh token is how its user is found
    let row = crate::query_as!(
        RefreshRow,
        "SELECT device_id, user_id, expires_at, used_at FROM refresh_tokens WHERE token_hash = $1",
        refresh_hash
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = row else { return Ok(Refreshed::Invalid) };

    if row.used_at.is_some() {
        revoke_in(&mut tx, &row.user_id, &row.device_id).await?;
        tx.commit().await?;
        return Ok(Refreshed::Reused);
    }
    if row.expires_at <= now {
        return Ok(Refreshed::Invalid);
    }
    let used = crate::query!(
        "UPDATE refresh_tokens SET used_at = $1 WHERE token_hash = $2 AND user_id = $3 AND used_at IS NULL",
        now,
        refresh_hash,
        &row.user_id
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if used != 1 {
        // Used by another request since the read above: the same token twice, so a reuse too.
        revoke_in(&mut tx, &row.user_id, &row.device_id).await?;
        tx.commit().await?;
        return Ok(Refreshed::Reused);
    }

    crate::query!(
        "UPDATE devices SET last_used_at = $1 WHERE id = $2 AND user_id = $3",
        now,
        &row.device_id,
        &row.user_id
    )
    .execute(&mut *tx)
    .await?;
    let tokens = issue_tokens(&mut tx, &row.user_id, &row.device_id, now).await?;
    tx.commit().await?;
    Ok(Refreshed::Rotated { user: UserScope::authenticated(row.user_id), tokens })
}

/// Who a live access token belongs to, if it is one.
pub async fn session(pool: &AnyPool, access_hash: &str, now: i64) -> Result<Option<Session>, sqlx::Error> {
    // isolation: unscoped, the access token is how its user is found
    crate::query_as!(
        Session,
        "SELECT a.user_id, a.device_id, u.is_admin
         FROM access_tokens a JOIN users u ON u.id = a.user_id
         WHERE a.token_hash = $1 AND a.expires_at > $2",
        access_hash,
        now
    )
    .fetch_optional(pool)
    .await
}

/// The user's signed-in devices, oldest first.
pub async fn devices(pool: &AnyPool, user: &UserScope) -> Result<Vec<Device>, sqlx::Error> {
    let user_id = user.user_id();
    crate::query_as!(
        Device,
        "SELECT id, name, created_at, last_used_at FROM devices WHERE user_id = $1 ORDER BY created_at, id",
        user_id
    )
    .fetch_all(pool)
    .await
}

/// Signs one of the user's devices out: deletes it and its tokens. Returns whether the user had that device.
pub async fn revoke_device(pool: &AnyPool, user: &UserScope, device_id: &str) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let found = revoke_in(&mut tx, user.user_id(), device_id).await?;
    tx.commit().await?;
    Ok(found)
}

/// Stores a new invite from the admin `created_by`. Returns its id. The caller checked that `created_by` is the admin.
pub async fn create_invite(
    pool: &AnyPool,
    created_by: &UserScope,
    code_hash: &str,
    now: i64,
    expires_at: i64,
) -> Result<String, sqlx::Error> {
    let id = uuid::Uuid::new_v4().to_string();
    crate::query!(
        "INSERT INTO invites (id, code_hash, created_by, created_at, expires_at) VALUES ($1, $2, $3, $4, $5)",
        &id,
        code_hash,
        created_by.user_id(),
        now,
        expires_at
    )
    .execute(pool)
    .await?;
    Ok(id)
}

/// An account on the server, as the admin sees it: no password hash, nothing of its data.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Member {
    pub id: String,
    pub email: String,
    /// 1 for the admin, 0 otherwise.
    pub is_admin: i64,
    pub created_at: i64,
}

/// An invite the admin created, without its code (never stored), and the account it created while that one exists.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct InviteRecord {
    pub id: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub used_at: Option<i64>,
    pub used_by: Option<String>,
    pub used_by_email: Option<String>,
}

/// What revoking an invite did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Revoked {
    /// It was open (or expired unused) and is gone.
    Revoked,
    /// It already created an account, so it stays.
    Used,
    /// The admin has no invite with this id.
    NotFound,
}

/// Every account on the server, oldest first: the admin's users list. Ids, emails and dates only. The caller checked
/// that `admin` is the admin.
pub async fn members(pool: &AnyPool, _admin: &UserScope) -> Result<Vec<Member>, sqlx::Error> {
    // isolation: unscoped, the admin's users list names every account, by email only and with none of their data
    crate::query_as!(Member, "SELECT id, email, is_admin, created_at FROM users ORDER BY created_at, id")
        .fetch_all(pool)
        .await
}

/// The invites `admin` created, newest first, with the email of the account each one created.
pub async fn invites(pool: &AnyPool, admin: &UserScope) -> Result<Vec<InviteRecord>, sqlx::Error> {
    let admin_id = admin.user_id();
    // isolation: unscoped, an invite the admin made names the account it created, by email only
    crate::query_as!(
        InviteRecord,
        "SELECT i.id, i.created_at, i.expires_at, i.used_at, i.used_by, u.email AS used_by_email
         FROM invites i LEFT JOIN users u ON u.id = i.used_by
         WHERE i.created_by = $1
         ORDER BY i.created_at DESC, i.id",
        admin_id
    )
    .fetch_all(pool)
    .await
}

/// Revokes (deletes) one of `admin`'s invites that hasn't created an account yet.
pub async fn revoke_invite(pool: &AnyPool, admin: &UserScope, invite_id: &str) -> Result<Revoked, sqlx::Error> {
    let admin_id = admin.user_id();
    let mut tx = pool.begin().await?;
    let deleted =
        crate::query!("DELETE FROM invites WHERE id = $1 AND created_by = $2 AND used_at IS NULL", invite_id, admin_id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
    let revoked = if deleted > 0 {
        Revoked::Revoked
    } else {
        let left = crate::query_scalar!(
            i64,
            r#"SELECT count(*) AS "count!" FROM invites WHERE id = $1 AND created_by = $2"#,
            invite_id,
            admin_id
        )
        .fetch_one(&mut *tx)
        .await?;
        if left > 0 { Revoked::Used } else { Revoked::NotFound }
    };
    tx.commit().await?;
    Ok(revoked)
}

async fn create_device(
    tx: &mut Transaction<'_, Any>,
    user_id: &str,
    name: &str,
    now: i64,
) -> Result<String, sqlx::Error> {
    let id = uuid::Uuid::new_v4().to_string();
    crate::query!(
        "INSERT INTO devices (id, user_id, name, created_at, last_used_at) VALUES ($1, $2, $3, $4, $5)",
        &id,
        user_id,
        name,
        now,
        now
    )
    .execute(&mut **tx)
    .await?;
    Ok(id)
}

/// Replaces the device's access token and adds a new refresh token. Expired refresh tokens of the device are dropped;
/// used ones that haven't expired stay, so a reuse is still recognised.
async fn issue_tokens(
    tx: &mut Transaction<'_, Any>,
    user_id: &str,
    device_id: &str,
    now: i64,
) -> Result<Tokens, sqlx::Error> {
    use crate::auth::tokens;

    let access_token = tokens::new_token();
    let refresh_token = tokens::new_token();
    let access_expires_at = now + ACCESS_TOKEN_TTL_MS;
    let refresh_expires_at = now + REFRESH_TOKEN_TTL_MS;

    crate::query!("DELETE FROM access_tokens WHERE device_id = $1 AND user_id = $2", device_id, user_id)
        .execute(&mut **tx)
        .await?;
    crate::query!(
        "DELETE FROM refresh_tokens WHERE device_id = $1 AND user_id = $2 AND expires_at <= $3",
        device_id,
        user_id,
        now
    )
    .execute(&mut **tx)
    .await?;
    crate::query!(
        "INSERT INTO access_tokens (token_hash, device_id, user_id, expires_at) VALUES ($1, $2, $3, $4)",
        tokens::hash(&access_token),
        device_id,
        user_id,
        access_expires_at
    )
    .execute(&mut **tx)
    .await?;
    crate::query!(
        "INSERT INTO refresh_tokens (token_hash, device_id, user_id, created_at, expires_at) VALUES ($1, $2, $3, $4, $5)",
        tokens::hash(&refresh_token),
        device_id,
        user_id,
        now,
        refresh_expires_at
    )
    .execute(&mut **tx)
    .await?;
    Ok(Tokens { device_id: device_id.to_owned(), access_token, access_expires_at, refresh_token, refresh_expires_at })
}

async fn revoke_in(tx: &mut Transaction<'_, Any>, user_id: &str, device_id: &str) -> Result<bool, sqlx::Error> {
    crate::query!("DELETE FROM notification_deliveries WHERE device_id = $1 AND user_id = $2", device_id, user_id)
        .execute(&mut **tx)
        .await?;
    crate::query!("DELETE FROM access_tokens WHERE device_id = $1 AND user_id = $2", device_id, user_id)
        .execute(&mut **tx)
        .await?;
    crate::query!("DELETE FROM refresh_tokens WHERE device_id = $1 AND user_id = $2", device_id, user_id)
        .execute(&mut **tx)
        .await?;
    let deleted = crate::query!("DELETE FROM devices WHERE id = $1 AND user_id = $2", device_id, user_id)
        .execute(&mut **tx)
        .await?
        .rows_affected();
    Ok(deleted > 0)
}
