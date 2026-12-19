//! [`UserScope`]: the user a repository call acts for (`docs/pulse/architecture.md`, "Multi-user").
//!
//! Every repository function that reads or writes a user's data takes a `&UserScope`, never a bare user id, and scopes
//! each query by [`UserScope::user_id`]. A scope can't be built from a request's input: a handler gets one only from
//! [`AuthUser`](crate::auth::AuthUser), whose access token proved who the user is, so no handler can act for another
//! user, whatever id it is given. `tests/scoped_sql.rs` checks that the queries use it.
//!
//! Jobs (the syncs, the score refresh) act for a user without a request; they and the tests use [`UserScope::system`],
//! which a handler must never call (the same lint refuses it in `src/auth/` and any `handlers.rs`).

/// The user a repository call acts for. Opaque: its id is read with [`UserScope::user_id`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UserScope {
    user_id: String,
}

impl UserScope {
    /// The scope of a user that authentication proved: a live access token, a refresh token, or a checked password.
    pub(crate) fn authenticated(user_id: String) -> Self {
        UserScope { user_id }
    }

    /// The scope of a user named by the server itself: a job acting for each user in turn, or a test. Never call it
    /// with an id from a request.
    pub fn system(user_id: impl Into<String>) -> Self {
        UserScope { user_id: user_id.into() }
    }

    /// The user's id, the value every `user_id` column is compared with.
    pub fn user_id(&self) -> &str {
        &self.user_id
    }
}
