-- The account's profile: an optional name, and when the password was last set.

-- 1 to 100 characters, trimmed; NULL when the account has none.
ALTER TABLE users ADD COLUMN name TEXT;
-- When the password was last set: at sign-up, then at each change. Accounts from before this column count their
-- sign-up.
ALTER TABLE users ADD COLUMN password_changed_at BIGINT;
UPDATE users SET password_changed_at = created_at;
