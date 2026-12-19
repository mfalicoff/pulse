-- Each user's secrets for the services Pulse connects to (the Garmin Personal API key, the intervals.icu key), one row
-- per user and kind. `ciphertext` is `v1:<key id>:<base64 of nonce and ciphertext>`, XChaCha20-Poly1305 under the
-- server key with the user id and kind as associated data (src/secret_box.rs, docs/pulse/architecture.md "Secrets per
-- user"). `last4` is the secret's last 4 characters in plain text, so listing a user's connections decrypts nothing.
CREATE TABLE user_secrets (
    user_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    ciphertext TEXT NOT NULL,
    last4 TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL,
    PRIMARY KEY (user_id, kind)
);
