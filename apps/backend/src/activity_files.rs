//! Each activity's FIT file, per user: the raw file on disk under the files folder (`PULSE_FILES_DIR`), and its parsed
//! form ([`crate::fit::ParsedFit`]) in `activity_fit_files`. Load, the workout metrics and the workout views read the
//! parsed streams from here.
//!
//! Every public function takes the [`UserScope`] the data belongs to, and every query is scoped to it. Raw files live in
//! `<files>/<user_id>/fit/<random>.fit`, so the account delete and the export can find all of a user's files, and the
//! backups (`deploy/backup.sh`) carry them with the database.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use sqlx::AnyPool;

use crate::db;
use crate::fit::{self, FitError, PARSER_VERSION, ParsedFit};
use crate::scope::UserScope;

/// The longest activity id accepted, in bytes.
pub const MAX_ACTIVITY_ID_LEN: usize = 128;

/// A stored FIT file, parsed.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredFit {
    pub activity_id: String,
    /// The raw file's size in bytes.
    pub file_size: i64,
    pub parser_version: i64,
    pub parsed: ParsedFit,
    /// Unix milliseconds, UTC.
    pub created_at: i64,
    pub updated_at: i64,
}

/// Why storing or reading a FIT file failed. No variant carries a value from the file, a path or an id, so each can be
/// logged as it is.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("the FIT file could not be parsed: {0}")]
    Fit(#[from] FitError),
    #[error("the user or activity id is not valid")]
    InvalidId,
    #[error("the files folder could not be read or written")]
    Io,
    #[error("the stored parsed data could not be read")]
    Corrupt,
    #[error("the database refused the query or could not be reached")]
    Database(#[from] sqlx::Error),
}

#[derive(sqlx::FromRow)]
struct Row {
    activity_id: String,
    file_size: i64,
    parser_version: i64,
    parsed: String,
    created_at: i64,
    updated_at: i64,
}

impl Row {
    fn into_stored(self) -> Result<StoredFit, StoreError> {
        let parsed = serde_json::from_str(&self.parsed).map_err(|_| StoreError::Corrupt)?;
        Ok(StoredFit {
            activity_id: self.activity_id,
            file_size: self.file_size,
            parser_version: self.parser_version,
            parsed,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

/// Parses `bytes`, keeps the raw file and stores the result as `user_id`'s FIT file for `activity_id`, replacing any
/// earlier one. Nothing is stored when the file doesn't parse.
pub async fn save(
    pool: &AnyPool,
    files_dir: &Path,
    user: &UserScope,
    activity_id: &str,
    bytes: &[u8],
) -> Result<StoredFit, StoreError> {
    save_at(pool, files_dir, user, activity_id, bytes, db::now_ms()).await
}

/// [`save`] with the write time given, so tests can order writes.
pub async fn save_at(
    pool: &AnyPool,
    files_dir: &Path,
    user: &UserScope,
    activity_id: &str,
    bytes: &[u8],
    at: i64,
) -> Result<StoredFit, StoreError> {
    let user_id = user.user_id();
    check_ids(user_id, activity_id)?;
    let parsed = fit::parse(bytes)?;
    let json = serde_json::to_string(&parsed).map_err(|_| StoreError::Corrupt)?;
    let file_size = i64::try_from(bytes.len()).map_err(|_| StoreError::Io)?;

    let file_path = write_file(files_dir, user_id, bytes).await?;
    let stored = upsert(pool, user_id, activity_id, &file_path, file_size, &parsed, &json, at).await;
    let previous = match stored {
        Ok(previous) => previous,
        Err(err) => {
            remove_file(files_dir, &file_path).await;
            return Err(err);
        }
    };
    if let Some(previous) = previous.filter(|p| *p != file_path) {
        remove_file(files_dir, &previous).await;
    }
    get(pool, user, activity_id).await?.ok_or(StoreError::Corrupt)
}

/// Writes the row and returns the file path it had before, if any.
#[allow(clippy::too_many_arguments)]
async fn upsert(
    pool: &AnyPool,
    user_id: &str,
    activity_id: &str,
    file_path: &str,
    file_size: i64,
    parsed: &ParsedFit,
    json: &str,
    at: i64,
) -> Result<Option<String>, StoreError> {
    let sport = parsed.sessions.first().map(|s| s.sport.clone());
    let mut tx = pool.begin().await?;
    let previous = crate::query_scalar!(
        String,
        "SELECT file_path FROM activity_fit_files WHERE user_id = $1 AND activity_id = $2",
        user_id,
        activity_id
    )
    .fetch_optional(&mut *tx)
    .await?;
    crate::query!(
        "INSERT INTO activity_fit_files
            (user_id, activity_id, file_path, file_size, parser_version, start_at, utc_offset_s, local_date, sport,
             parsed, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
         ON CONFLICT (user_id, activity_id) DO UPDATE SET
            file_path = excluded.file_path, file_size = excluded.file_size,
            parser_version = excluded.parser_version, start_at = excluded.start_at,
            utc_offset_s = excluded.utc_offset_s, local_date = excluded.local_date, sport = excluded.sport,
            parsed = excluded.parsed, updated_at = excluded.updated_at",
        user_id,
        activity_id,
        file_path,
        file_size,
        PARSER_VERSION,
        parsed.start_at,
        parsed.utc_offset_s,
        parsed.local_date.clone(),
        sport,
        json,
        at,
        at
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(previous)
}

/// The user's parsed FIT file for `activity_id`, if one is stored.
pub async fn get(pool: &AnyPool, user: &UserScope, activity_id: &str) -> Result<Option<StoredFit>, StoreError> {
    let row = crate::query_as!(
        Row,
        "SELECT activity_id, file_size, parser_version, parsed, created_at, updated_at
         FROM activity_fit_files WHERE user_id = $1 AND activity_id = $2",
        user.user_id(),
        activity_id
    )
    .fetch_optional(pool)
    .await?;
    row.map(Row::into_stored).transpose()
}

/// The ids of the user's activities with a stored FIT file, in start order.
pub async fn activity_ids(pool: &AnyPool, user: &UserScope) -> Result<Vec<String>, StoreError> {
    Ok(crate::query_scalar!(
        String,
        "SELECT activity_id FROM activity_fit_files WHERE user_id = $1 ORDER BY start_at, activity_id",
        user.user_id()
    )
    .fetch_all(pool)
    .await?)
}

/// The user's parsed FIT files whose first session is a run (`running`), on local dates `from` to `to` (inclusive,
/// `YYYY-MM-DD`), in start order.
pub async fn runs_between(
    pool: &AnyPool,
    user: &UserScope,
    from: &str,
    to: &str,
) -> Result<Vec<StoredFit>, StoreError> {
    let rows = crate::query_as!(
        Row,
        "SELECT activity_id, file_size, parser_version, parsed, created_at, updated_at
         FROM activity_fit_files
         WHERE user_id = $1 AND sport = $2 AND local_date >= $3 AND local_date <= $4
         ORDER BY start_at, activity_id",
        user.user_id(),
        "running",
        from,
        to
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(Row::into_stored).collect()
}

/// The raw FIT file the user stored for `activity_id`, for the export.
pub async fn raw(
    pool: &AnyPool,
    files_dir: &Path,
    user: &UserScope,
    activity_id: &str,
) -> Result<Option<Vec<u8>>, StoreError> {
    let Some(path) = file_path(pool, user.user_id(), activity_id).await? else { return Ok(None) };
    let bytes = tokio::fs::read(files_dir.join(&path)).await.map_err(|_| StoreError::Io)?;
    Ok(Some(bytes))
}

/// Parses again, from their raw files, the user's FIT files stored by an older parser. Returns how many it updated.
/// A raw file the new parser refuses keeps its old parsed data.
pub async fn reparse_outdated(pool: &AnyPool, files_dir: &Path, user: &UserScope) -> Result<usize, StoreError> {
    let outdated = crate::query_scalar!(
        String,
        "SELECT activity_id FROM activity_fit_files WHERE user_id = $1 AND parser_version < $2 ORDER BY activity_id",
        user.user_id(),
        PARSER_VERSION
    )
    .fetch_all(pool)
    .await?;
    let mut updated = 0;
    for activity_id in outdated {
        let Some(bytes) = raw(pool, files_dir, user, &activity_id).await? else { continue };
        match save(pool, files_dir, user, &activity_id, &bytes).await {
            Ok(_) => updated += 1,
            Err(StoreError::Fit(_)) => {}
            Err(err) => return Err(err),
        }
    }
    Ok(updated)
}

/// Removes the user's FIT file for `activity_id`, row and raw file. Returns whether there was one.
pub async fn delete(pool: &AnyPool, files_dir: &Path, user: &UserScope, activity_id: &str) -> Result<bool, StoreError> {
    let user_id = user.user_id();
    let Some(path) = file_path(pool, user_id, activity_id).await? else { return Ok(false) };
    crate::query!("DELETE FROM activity_fit_files WHERE user_id = $1 AND activity_id = $2", user_id, activity_id)
        .execute(pool)
        .await?;
    remove_file(files_dir, &path).await;
    Ok(true)
}

/// Removes every FIT file of the user, rows and raw files, for the account delete. Returns how many rows it removed.
pub async fn delete_all(pool: &AnyPool, files_dir: &Path, user: &UserScope) -> Result<u64, StoreError> {
    let user_id = user.user_id();
    check_user_id(user_id)?;
    let done = crate::query!("DELETE FROM activity_fit_files WHERE user_id = $1", user_id).execute(pool).await?;
    match tokio::fs::remove_dir_all(user_fit_dir(files_dir, user_id)).await {
        Ok(()) => {}
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(_) => return Err(StoreError::Io),
    }
    Ok(done.rows_affected())
}

async fn file_path(pool: &AnyPool, user_id: &str, activity_id: &str) -> Result<Option<String>, StoreError> {
    Ok(crate::query_scalar!(
        String,
        "SELECT file_path FROM activity_fit_files WHERE user_id = $1 AND activity_id = $2",
        user_id,
        activity_id
    )
    .fetch_optional(pool)
    .await?)
}

/// Writes `bytes` to a new file in the user's FIT folder and returns its path relative to `files_dir`. The file is
/// written under a temporary name and renamed, so a crash never leaves a half-written file under its final name.
async fn write_file(files_dir: &Path, user_id: &str, bytes: &[u8]) -> Result<String, StoreError> {
    let dir = user_fit_dir(files_dir, user_id);
    tokio::fs::create_dir_all(&dir).await.map_err(|_| StoreError::Io)?;
    let name = format!("{}.fit", uuid::Uuid::new_v4().simple());
    let temporary = dir.join(format!("{name}.tmp"));
    if tokio::fs::write(&temporary, bytes).await.is_err()
        || tokio::fs::rename(&temporary, dir.join(&name)).await.is_err()
    {
        let _ = tokio::fs::remove_file(&temporary).await;
        return Err(StoreError::Io);
    }
    Ok(format!("{user_id}/fit/{name}"))
}

/// Removes a stored file. A file already gone is fine; any other failure leaves an orphan file, which costs disk but
/// no data, so it isn't an error.
async fn remove_file(files_dir: &Path, relative: &str) {
    let _ = tokio::fs::remove_file(files_dir.join(relative)).await;
}

/// The user's own folder in the files folder, `<files>/<user_id>`: their FIT files and imports. The account delete
/// removes it whole.
pub fn user_dir(files_dir: &Path, user: &UserScope) -> Result<PathBuf, StoreError> {
    check_user_id(user.user_id())?;
    Ok(files_dir.join(user.user_id()))
}

fn user_fit_dir(files_dir: &Path, user_id: &str) -> PathBuf {
    files_dir.join(user_id).join("fit")
}

fn check_ids(user_id: &str, activity_id: &str) -> Result<(), StoreError> {
    check_user_id(user_id)?;
    if activity_id.is_empty() || activity_id.len() > MAX_ACTIVITY_ID_LEN {
        return Err(StoreError::InvalidId);
    }
    Ok(())
}

/// A user id names a folder, so it is 1 to 64 letters, digits, `-` or `_`.
fn check_user_id(user_id: &str) -> Result<(), StoreError> {
    let valid = !user_id.is_empty()
        && user_id.len() <= 64
        && user_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if valid { Ok(()) } else { Err(StoreError::InvalidId) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_ids_that_could_leave_the_folder_are_refused() {
        for id in ["", "..", "a/b", "a\\b", ".hidden", &"x".repeat(65)] {
            assert!(matches!(check_user_id(id), Err(StoreError::InvalidId)), "{id}");
        }
        assert!(check_user_id("0b1c6f9e-7d3a-4c1e-9a55-2f7c1d3e4b5a").is_ok());
    }

    #[test]
    fn activity_ids_have_a_length_limit() {
        assert!(check_ids("u1", "").is_err());
        assert!(check_ids("u1", &"9".repeat(MAX_ACTIVITY_ID_LEN + 1)).is_err());
        assert!(check_ids("u1", "garmin:12345").is_ok());
    }
}
