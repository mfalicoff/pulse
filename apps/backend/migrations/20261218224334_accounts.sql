-- Accounts, invites, devices and their tokens (docs/pulse/architecture.md, "Multi-user").
--
-- Tokens and invite codes are stored only as the SHA-256 of their value: a copy of the database signs nobody in.

-- One account per person. `email` is stored trimmed and lower-cased, so it is unique however it is typed.
CREATE TABLE users (
    id TEXT PRIMARY KEY NOT NULL,
    email TEXT NOT NULL UNIQUE,
    -- The Argon2id PHC string ($argon2id$v=19$...), salt and parameters included.
    password_hash TEXT NOT NULL,
    -- 1 for the admin (the first account on the server), 0 otherwise.
    is_admin BIGINT NOT NULL,
    created_at BIGINT NOT NULL
);

-- Invite codes the admin creates. Each one creates one account, before it expires.
CREATE TABLE invites (
    id TEXT PRIMARY KEY NOT NULL,
    code_hash TEXT NOT NULL UNIQUE,
    created_by TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    created_at BIGINT NOT NULL,
    expires_at BIGINT NOT NULL,
    used_by TEXT REFERENCES users (id) ON DELETE SET NULL,
    used_at BIGINT
);

-- A signed-in device. Revoking it deletes it and its tokens.
CREATE TABLE devices (
    id TEXT PRIMARY KEY NOT NULL,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    last_used_at BIGINT NOT NULL
);
CREATE INDEX devices_user ON devices (user_id);

-- Refresh tokens, one live per device. A used one is kept (with `used_at`) until it expires, so presenting it again
-- is recognised as a reuse, which revokes the device.
CREATE TABLE refresh_tokens (
    token_hash TEXT PRIMARY KEY NOT NULL,
    device_id TEXT NOT NULL REFERENCES devices (id) ON DELETE CASCADE,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    created_at BIGINT NOT NULL,
    expires_at BIGINT NOT NULL,
    used_at BIGINT
);
CREATE INDEX refresh_tokens_device ON refresh_tokens (device_id);

-- Access tokens (15 minutes), one live per device.
CREATE TABLE access_tokens (
    token_hash TEXT PRIMARY KEY NOT NULL,
    device_id TEXT NOT NULL REFERENCES devices (id) ON DELETE CASCADE,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    expires_at BIGINT NOT NULL
);
CREATE INDEX access_tokens_device ON access_tokens (device_id);
