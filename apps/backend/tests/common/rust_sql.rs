//! Reading the backend's own source for the lints (`tests/portable_sql.rs`, `tests/scoped_sql.rs`): the Rust files under
//! a folder, and the SQL string literals in a Rust file.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

static SQL_START: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*(select|insert|update|delete|with|create|alter|drop|upsert|replace|pragma)\s").unwrap()
});

/// The string literals of a Rust file that hold SQL, with the line each starts on. Reads `"…"` and `r"…"`/`r#"…"#`,
/// skipping comments and char literals.
pub fn sql_strings_in_rust(source: &str) -> Vec<(usize, String)> {
    let bytes = source.as_bytes();
    let mut strings = Vec::new();
    let (mut i, mut line) = (0, 1);
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => {
                line += 1;
                i += 1;
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i < bytes.len() && !(bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/')) {
                    line += usize::from(bytes[i] == b'\n');
                    i += 1;
                }
                i += 2;
            }
            b'\'' => {
                // A char literal ('x', '\n', '\'') or a lifetime ('a): skip either without reading a string.
                if bytes.get(i + 1) == Some(&b'\\') {
                    i += 3;
                    while i < bytes.len() && bytes[i] != b'\'' {
                        i += 1;
                    }
                    i += 1;
                } else if bytes.get(i + 2) == Some(&b'\'') {
                    i += 3;
                } else {
                    i += 1;
                }
            }
            b'r' if matches!(bytes.get(i + 1), Some(b'"' | b'#'))
                && (i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_')) =>
            {
                let mut j = i + 1;
                let mut hashes = 0;
                while bytes.get(j) == Some(&b'#') {
                    hashes += 1;
                    j += 1;
                }
                if bytes.get(j) != Some(&b'"') {
                    i += 1;
                    continue;
                }
                let start = j + 1;
                let closing: Vec<u8> = std::iter::once(b'"').chain(std::iter::repeat_n(b'#', hashes)).collect();
                let mut k = start;
                while k < bytes.len() && !bytes[k..].starts_with(&closing) {
                    k += 1;
                }
                let text = &source[start..k.min(bytes.len())];
                strings.push((line, text.to_owned()));
                line += text.matches('\n').count();
                i = k + closing.len();
            }
            b'"' => {
                let mut text = String::new();
                let start_line = line;
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        if bytes[i + 1] == b'\n' {
                            line += 1;
                        }
                        text.push(match bytes[i + 1] {
                            b'n' => '\n',
                            b'"' => '"',
                            b'\\' => '\\',
                            b'\n' => ' ',
                            other => other as char,
                        });
                        i += 2;
                        continue;
                    }
                    line += usize::from(bytes[i] == b'\n');
                    let ch = source[i..].chars().next().unwrap();
                    text.push(ch);
                    i += ch.len_utf8();
                }
                strings.push((start_line, text));
                i += 1;
            }
            _ => i += 1,
        }
    }
    strings.into_iter().filter(|(_, text)| SQL_START.is_match(text)).collect()
}

pub fn files(dir: &Path, extension: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else { return out };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(files(&path, extension));
        } else if path.extension().is_some_and(|e| e == extension) {
            out.push(path);
        }
    }
    out.sort();
    out
}

pub fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}
