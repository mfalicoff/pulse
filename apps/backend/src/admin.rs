//! The admin's tools (`docs/pulse/architecture.md`, "Multi-user"): the accounts on the server with their jobs, the
//! invites with revoking, and whether `pulse-planner` answers. Served by [`handlers`] (`/api/v1/admin/...`), admin only.
//! The admin sees accounts, job health and invites, never anyone's health data. The SQL is in [`crate::accounts`] and
//! [`crate::jobs::repo`].

pub mod handlers;
