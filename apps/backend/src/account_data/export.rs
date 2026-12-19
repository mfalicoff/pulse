//! The account export archive: a zip with `pulse-export.json` (every row of the user's that the export carries, see
//! [`super::USER_TABLES`]) and their raw files under `fit/`. The layout is documented in `contracts/openapi.yaml`
//! (`GET /api/v1/me/export`), and `pulse-export.json` is its `AccountExport` schema.
//!
//! The archive is written to an unnamed temporary file in the files folder, read from the database and the disk, so a
//! large export never sits in memory; the file disappears when the response is sent or dropped.

use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;
use zip::CompressionMethod;
use zip::write::{SimpleFileOptions, ZipWriter};

use super::{AccountDataError, UserData};
use crate::instant::rfc3339;

/// The name of the JSON file inside the archive.
pub const JSON_NAME: &str = "pulse-export.json";
/// `format` of `pulse-export.json`.
pub const FORMAT: &str = "pulse-export";
/// `version` of `pulse-export.json`. Goes up when a field changes meaning or goes away; new fields don't change it.
pub const VERSION: i64 = 1;

/// `pulse-export.json`.
#[derive(Debug, Serialize)]
pub struct ExportJson {
    pub format: &'static str,
    pub version: i64,
    pub exported_at: String,
    pub account: Account,
    pub devices: Vec<Device>,
    pub invites: Vec<Invite>,
    pub activity_files: Vec<ActivityFile>,
    pub health_samples: Vec<HealthSample>,
}

#[derive(Debug, Serialize)]
pub struct Account {
    pub id: String,
    pub email: String,
    pub is_admin: bool,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub last_used_at: String,
}

#[derive(Debug, Serialize)]
pub struct Invite {
    pub id: String,
    pub created_at: String,
    pub expires_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used_at: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ActivityFile {
    pub activity_id: String,
    /// The raw FIT file's path inside the archive (`fit/<name>.fit`); absent when it was missing from the disk.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    pub file_size: i64,
    pub parser_version: i64,
    pub start: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub utc_offset_s: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sport: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct HealthSample {
    pub source: String,
    pub record_id: String,
    pub kind: String,
    pub start: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<String>,
    pub utc_offset_min: i64,
    pub local_date: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// The kind's values, as stored.
    pub data: Value,
    pub time_unknown: bool,
    pub created_at: String,
    pub updated_at: String,
}

/// The archive's file name for an export made at `now`: `pulse-export-YYYY-MM-DD.zip` (the UTC date).
pub fn file_name(now: i64) -> String {
    format!("pulse-export-{}.zip", &rfc3339(now)[..10])
}

/// Writes the archive of `data`, with the raw files read from `files_dir`, to an unnamed temporary file in `files_dir`,
/// and returns it rewound, with its size. Blocking: run it on the blocking pool.
pub fn write_archive(data: &UserData, files_dir: &Path, now: i64) -> Result<(File, u64), AccountDataError> {
    std::fs::create_dir_all(files_dir).map_err(|_| AccountDataError::Io)?;
    let file = tempfile::tempfile_in(files_dir).map_err(|_| AccountDataError::Io)?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).large_file(true);

    let mut activity_files = Vec::with_capacity(data.fit_files.len());
    for row in &data.fit_files {
        let file = match raw_file(files_dir, &row.file_path) {
            Some((source, name)) => {
                let inside = format!("fit/{name}");
                zip.start_file(inside.as_str(), options).map_err(|_| AccountDataError::Archive)?;
                let mut source = source;
                std::io::copy(&mut source, &mut zip).map_err(|_| AccountDataError::Io)?;
                Some(inside)
            }
            None => {
                tracing::warn!("a stored FIT file is missing from the files folder; the export lists it without it");
                None
            }
        };
        activity_files.push(ActivityFile {
            activity_id: row.activity_id.clone(),
            file,
            file_size: row.file_size,
            parser_version: row.parser_version,
            start: rfc3339(row.start_at),
            utc_offset_s: row.utc_offset_s,
            local_date: row.local_date.clone(),
            sport: row.sport.clone(),
            created_at: rfc3339(row.created_at),
            updated_at: rfc3339(row.updated_at),
        });
    }

    let json = export_json(data, activity_files, now);
    zip.start_file(JSON_NAME, options).map_err(|_| AccountDataError::Archive)?;
    serde_json::to_writer_pretty(&mut zip, &json).map_err(|_| AccountDataError::Archive)?;
    zip.flush().map_err(|_| AccountDataError::Io)?;

    let mut file = zip.finish().map_err(|_| AccountDataError::Archive)?;
    let size = file.seek(SeekFrom::End(0)).map_err(|_| AccountDataError::Io)?;
    file.seek(SeekFrom::Start(0)).map_err(|_| AccountDataError::Io)?;
    Ok((file, size))
}

/// The stored raw file at `relative` (to the files folder), opened, and its file name. `None` when it is missing, or
/// when the stored path isn't a plain `<user_id>/fit/<name>` one.
fn raw_file(files_dir: &Path, relative: &str) -> Option<(File, String)> {
    let path = PathBuf::from(relative);
    let plain = path.components().all(|c| matches!(c, std::path::Component::Normal(_)));
    if !plain {
        return None;
    }
    let name = path.file_name()?.to_str()?.to_owned();
    let file = File::open(files_dir.join(&path)).ok()?;
    Some((file, name))
}

fn export_json(data: &UserData, activity_files: Vec<ActivityFile>, now: i64) -> ExportJson {
    let user = &data.user;
    ExportJson {
        format: FORMAT,
        version: VERSION,
        exported_at: rfc3339(now),
        account: Account {
            id: user.id.clone(),
            email: user.email.clone(),
            is_admin: user.admin(),
            created_at: rfc3339(user.created_at),
        },
        devices: data
            .devices
            .iter()
            .map(|d| Device {
                id: d.id.clone(),
                name: d.name.clone(),
                created_at: rfc3339(d.created_at),
                last_used_at: rfc3339(d.last_used_at),
            })
            .collect(),
        invites: data
            .invites
            .iter()
            .map(|i| Invite {
                id: i.id.clone(),
                created_at: rfc3339(i.created_at),
                expires_at: rfc3339(i.expires_at),
                used_at: i.used_at.map(rfc3339),
            })
            .collect(),
        activity_files,
        health_samples: data
            .samples
            .iter()
            .map(|s| HealthSample {
                source: s.source.clone(),
                record_id: s.record_id.clone(),
                kind: s.kind.clone(),
                start: rfc3339(s.start_at),
                end: s.end_at.map(rfc3339),
                utc_offset_min: s.utc_offset_min,
                local_date: s.local_date.clone(),
                origin: s.origin.clone(),
                // Stored as a JSON object by `health_samples`; kept as text if it somehow isn't, rather than dropped.
                data: serde_json::from_str::<Value>(&s.data)
                    .ok()
                    .filter(Value::is_object)
                    .unwrap_or_else(|| serde_json::json!({ "raw": s.data })),
                time_unknown: s.time_unknown != 0,
                created_at: rfc3339(s.created_at),
                updated_at: rfc3339(s.updated_at),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_name_carries_the_utc_date() {
        assert_eq!(file_name(1_772_432_100_000), "pulse-export-2026-03-02.zip");
    }

    #[test]
    fn only_plain_stored_paths_are_read() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("u1/fit")).unwrap();
        std::fs::write(dir.path().join("u1/fit/a.fit"), b"x").unwrap();
        assert_eq!(raw_file(dir.path(), "u1/fit/a.fit").map(|(_, n)| n).as_deref(), Some("a.fit"));
        assert!(raw_file(dir.path(), "u1/fit/missing.fit").is_none());
        assert!(raw_file(dir.path(), "../u1/fit/a.fit").is_none());
        assert!(raw_file(dir.path(), "/etc/passwd").is_none());
    }
}
