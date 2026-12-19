-- The `Idempotency-Key` of each write the app sent (contracts/openapi.yaml, `IdempotencyKey`; src/idempotency.rs).
--
-- The app's write queue sends each queued write with a random key and retries it after a timeout, when nobody knows
-- whether the first attempt arrived. A key is recorded in the same transaction as the write it came with, so a repeat
-- of a key already applied for that user is ignored instead of applied twice. `request` names the operation and its
-- path (`PUT /api/v1/check-ins/2026-03-02`), never a body, so a key sent again with another request is refused.
--
-- Keys older than `idempotency::KEEP_MS` are dropped as the user writes again.
CREATE TABLE idempotency_keys (
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    idempotency_key TEXT NOT NULL,
    request TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    PRIMARY KEY (user_id, idempotency_key)
);

CREATE INDEX idempotency_keys_user_created ON idempotency_keys (user_id, created_at);
