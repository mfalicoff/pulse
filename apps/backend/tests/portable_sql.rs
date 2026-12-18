//! The portable SQL rule (`apps/backend/AGENTS.md`): migrations and queries use only what SQLite and Postgres both
//! support, so moving to Postgres stays a configuration change. This lint reads every migration and every SQL string
//! in `src/`, and fails naming the file, the line and the rule.
//!
//! A string in `src/` counts as SQL when it starts with a statement keyword (`SELECT`, `INSERT`, …). The column type
//! rules apply to migrations only.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

struct Rule {
    pattern: Regex,
    why: &'static str,
}

fn rule(pattern: &str, why: &'static str) -> Rule {
    Rule { pattern: Regex::new(&format!("(?i){pattern}")).unwrap(), why }
}

/// Rules for every SQL text: statements and functions only one of the two databases has.
static STATEMENT_RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    vec![
        rule(r"\binsert\s+or\s+\w+", "INSERT OR …: use INSERT … ON CONFLICT"),
        rule(r"\breplace\s+into\b", "REPLACE INTO: use INSERT … ON CONFLICT … DO UPDATE"),
        rule(r"\bautoincrement\b", "AUTOINCREMENT is SQLite-only: generate ids in the app"),
        rule(r"\b(small|big)?serial\b", "SERIAL is Postgres-only: generate ids in the app"),
        rule(
            r"\bgenerated\s+(always|by\s+default)\s+as\s+identity\b",
            "identity columns differ: generate ids in the app",
        ),
        rule(r"\bpragma\b", "PRAGMA is SQLite-only: set connection options in code"),
        rule(r"\bwithout\s+rowid\b", "WITHOUT ROWID is SQLite-only"),
        rule(r"\)\s*strict\b", "STRICT tables are SQLite-only"),
        rule(r"\b_?rowid_?\b|\boid\b", "rowid and oid are database-specific: use the table's own key"),
        rule(r"\blast_insert_rowid\s*\(|\b(total_)?changes\s*\(", "SQLite-only: use RETURNING or rows_affected()"),
        rule(
            r"\b(datetime|date|time|julianday|strftime|unixepoch|timediff)\s*\(",
            "SQLite date functions: instants are BIGINT Unix milliseconds computed in the app",
        ),
        rule(
            r"\b(now|to_char|to_timestamp|date_trunc|date_part|age|extract)\s*\(",
            "Postgres date functions: instants are BIGINT Unix milliseconds computed in the app",
        ),
        rule(
            r"\bcurrent_(timestamp|date|time)\b|\blocaltimestamp\b",
            "the database's clock: pass the time from the app (db::now_ms())",
        ),
        rule(
            r"\b(ifnull|iif|zeroblob|randomblob|typeof|printf|instr|unhex|likely|unlikely)\s*\(",
            "SQLite-only function: use COALESCE, CASE or the app",
        ),
        rule(r"\bgroup_concat\s*\(|\bstring_agg\s*\(", "string aggregation differs: aggregate in the app"),
        rule(
            r"\bjsonb?_\w+\s*\(|->>?",
            "JSON functions and operators differ: store JSON as TEXT and parse it in the app",
        ),
        rule(r"\bglob\b|\bilike\b|\bsimilar\s+to\b|~\*?", "pattern operators differ: use LIKE"),
        rule(r"::\s*\w+", "Postgres-only cast: use CAST(… AS …)"),
        rule(r"\bdistinct\s+on\b", "DISTINCT ON is Postgres-only"),
        rule(r"\barray\s*\[|\bunnest\s*\(|\bany\s*\(", "arrays are Postgres-only"),
        rule(r"`", "backtick quoting is not SQL: use double quotes"),
        rule(r"\blimit\s+[^\s,]+\s*,", "LIMIT a, b is not portable: use LIMIT … OFFSET …"),
        rule(
            r"\battach\b|\bdetach\b|\bvacuum\b|\breindex\b",
            "database maintenance belongs in deploy/, not in the app",
        ),
    ]
});

/// Rules for column types in migrations. One type per kind of value, read the same way on both databases.
static TYPE_RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    vec![
        rule(
            r"\b(timestamp|timestamptz|datetime|date|time|timetz|interval)\b",
            "date and time types differ: an instant is BIGINT Unix milliseconds (UTC), a local date TEXT 'YYYY-MM-DD'",
        ),
        rule(
            r"\b(integer|int|int2|int4|int8|smallint|tinyint|mediumint)\b",
            "integers are BIGINT: INTEGER is 32-bit on Postgres",
        ),
        rule(r"\b(real|float|float4|float8|numeric|decimal)\b", "decimals are DOUBLE PRECISION"),
        rule(r"\b(varchar|char|character|nvarchar|clob|citext)\b", "text is TEXT"),
        rule(r"\b(boolean|bool)\b", "BOOLEAN can't be read through the Any driver on SQLite: store 0 or 1 as BIGINT"),
        rule(r"\b(blob|bytea)\b", "no binary type is portable yet: keep files on disk and their path in TEXT"),
        rule(r"\b(json|jsonb|uuid|inet|cidr|money|xml|enum)\b", "Postgres-only type: use TEXT"),
    ]
});

/// A column named `…_at` holds an instant, so it is BIGINT. Matches a `…_at` name followed by a type name.
static INSTANT_COLUMN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(?:^|[\s,(])"?(\w+_at)"?\s+(bigint|text|int\w*|smallint|real|double|float\w*|numeric|decimal|varchar|char\w*|timestamp\w*|date\w*|time\w*|blob|bytea|bool\w*|json\w*|uuid)\b"#,
    )
    .unwrap()
});

static SQL_START: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*(select|insert|update|delete|with|create|alter|drop|upsert|replace|pragma)\b").unwrap()
});

#[derive(Debug, PartialEq, Eq)]
struct Finding {
    line: usize,
    why: String,
}

/// Lints one migration: statements, column types and `…_at` columns.
fn lint_migration(sql: &str) -> Vec<Finding> {
    let mut findings = lint_statements(sql);
    for (i, line) in strip_sql_comments(sql).lines().enumerate() {
        let line_no = i + 1;
        let without_strings = strip_sql_strings(line);
        for rule in TYPE_RULES.iter() {
            if rule.pattern.is_match(&without_strings) {
                findings.push(Finding { line: line_no, why: rule.why.to_owned() });
            }
        }
        for cap in INSTANT_COLUMN.captures_iter(&without_strings) {
            if !cap[2].eq_ignore_ascii_case("bigint") {
                findings.push(Finding {
                    line: line_no,
                    why: format!("{} is an instant: BIGINT Unix milliseconds", &cap[1]),
                });
            }
        }
    }
    findings.sort_by_key(|f| f.line);
    findings
}

/// Lints SQL statements, wherever they come from: the rules every query follows.
fn lint_statements(sql: &str) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (i, line) in strip_sql_comments(sql).lines().enumerate() {
        let without_strings = strip_sql_strings(line);
        for rule in STATEMENT_RULES.iter() {
            if rule.pattern.is_match(&without_strings) {
                findings.push(Finding { line: i + 1, why: rule.why.to_owned() });
            }
        }
        if without_strings.contains('?') {
            findings.push(Finding { line: i + 1, why: "? parameters are SQLite-only: use $1, $2, …".to_owned() });
        }
    }
    findings
}

/// Blanks `-- …` and `/* … */` comments, keeping line numbers.
fn strip_sql_comments(sql: &str) -> String {
    let mut out = String::with_capacity(sql.len());
    let mut chars = sql.chars().peekable();
    let (mut in_line, mut in_block, mut in_string) = (false, false, false);
    while let Some(c) = chars.next() {
        if in_line {
            if c == '\n' {
                in_line = false;
                out.push('\n');
            }
        } else if in_block {
            if c == '*' && chars.peek() == Some(&'/') {
                chars.next();
                in_block = false;
            } else if c == '\n' {
                out.push('\n');
            }
        } else if in_string {
            out.push(c);
            if c == '\'' {
                in_string = false;
            }
        } else if c == '\'' {
            in_string = true;
            out.push(c);
        } else if c == '-' && chars.peek() == Some(&'-') {
            in_line = true;
        } else if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            in_block = true;
        } else {
            out.push(c);
        }
    }
    out
}

/// Blanks the inside of `'…'` string literals, so their text isn't read as SQL.
fn strip_sql_strings(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut in_string = false;
    for c in line.chars() {
        if c == '\'' {
            in_string = !in_string;
            out.push(c);
        } else {
            out.push(if in_string { ' ' } else { c });
        }
    }
    out
}

/// The string literals of a Rust file that hold SQL, with the line each starts on. Reads `"…"` and `r"…"`/`r#"…"#`,
/// skipping comments and char literals.
fn sql_strings_in_rust(source: &str) -> Vec<(usize, String)> {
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

fn files(dir: &Path, extension: &str) -> Vec<PathBuf> {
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

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn migrations_use_only_portable_sql() {
    let migrations = files(&manifest_dir().join("migrations"), "sql");
    assert!(!migrations.is_empty(), "no migrations found");
    let mut problems = Vec::new();
    for path in migrations {
        let sql = fs::read_to_string(&path).unwrap();
        for f in lint_migration(&sql) {
            problems.push(format!("{}:{}: {}", path.display(), f.line, f.why));
        }
    }
    assert!(problems.is_empty(), "non-portable SQL:\n{}", problems.join("\n"));
}

#[test]
fn queries_in_the_code_use_only_portable_sql() {
    let mut problems = Vec::new();
    let mut seen = 0;
    for path in files(&manifest_dir().join("src"), "rs") {
        let source = fs::read_to_string(&path).unwrap();
        for (start, sql) in sql_strings_in_rust(&source) {
            seen += 1;
            for f in lint_statements(&sql) {
                problems.push(format!("{}:{}: {}", path.display(), start + f.line - 1, f.why));
            }
        }
    }
    assert!(seen > 0, "no SQL found in src/: the extractor is broken");
    assert!(problems.is_empty(), "non-portable SQL:\n{}", problems.join("\n"));
}

#[test]
fn the_lint_refuses_what_only_one_database_supports() {
    let bad = [
        "INSERT OR REPLACE INTO t (a) VALUES ($1)",
        "insert or ignore into t (a) values ($1)",
        "REPLACE INTO t (a) VALUES ($1)",
        "SELECT a FROM t WHERE b = ?",
        "SELECT datetime('now')",
        "SELECT strftime('%s', x) FROM t",
        "SELECT now()",
        "SELECT a FROM t WHERE at > CURRENT_TIMESTAMP",
        "SELECT ifnull(a, 0) FROM t",
        "SELECT group_concat(a) FROM t",
        "SELECT json_extract(a, '$.b') FROM t",
        "SELECT a->>'b' FROM t",
        "SELECT a::bigint FROM t",
        "SELECT a FROM t WHERE b ILIKE $1",
        "SELECT DISTINCT ON (a) a FROM t",
        "SELECT `a` FROM t",
        "SELECT a FROM t LIMIT 10, 20",
        "SELECT rowid FROM t",
        "PRAGMA foreign_keys = ON",
        "SELECT last_insert_rowid()",
    ];
    for sql in bad {
        assert!(!lint_statements(sql).is_empty(), "not refused: {sql}");
    }

    let bad_migrations = [
        "CREATE TABLE t (id INTEGER PRIMARY KEY AUTOINCREMENT)",
        "CREATE TABLE t (id BIGSERIAL PRIMARY KEY)",
        "CREATE TABLE t (n INTEGER NOT NULL)",
        "CREATE TABLE t (x REAL)",
        "CREATE TABLE t (s VARCHAR(20))",
        "CREATE TABLE t (b BOOLEAN NOT NULL)",
        "CREATE TABLE t (d BLOB)",
        "CREATE TABLE t (j JSONB)",
        "CREATE TABLE t (created TIMESTAMP)",
        "CREATE TABLE t (created_at TEXT NOT NULL)",
        "CREATE TABLE t (a TEXT) STRICT",
        "CREATE TABLE t (a TEXT PRIMARY KEY) WITHOUT ROWID",
    ];
    for sql in bad_migrations {
        assert!(!lint_migration(sql).is_empty(), "not refused: {sql}");
    }
}

#[test]
fn the_lint_accepts_the_common_subset() {
    let good = [
        "INSERT INTO t (a, b) VALUES ($1, $2) ON CONFLICT (a) DO UPDATE SET b = excluded.b",
        "SELECT a, COALESCE(b, 0) FROM t WHERE c = $1 AND d LIKE $2 ORDER BY a LIMIT 10 OFFSET 20",
        r#"SELECT count(*) AS "count!" FROM t"#,
        "UPDATE t SET b = CAST($1 AS BIGINT) WHERE a = $2 RETURNING a",
        "SELECT a FROM t WHERE note = 'is it ok? -- yes'",
        "DELETE FROM t WHERE a IN (SELECT a FROM u WHERE user_id = $1)",
    ];
    for sql in good {
        assert_eq!(lint_statements(sql), vec![], "refused: {sql}");
    }

    let good_migration = "-- A comment may say INSERT OR REPLACE, datetime() or INTEGER.
CREATE TABLE t (
    id TEXT PRIMARY KEY NOT NULL,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    local_date TEXT NOT NULL, /* 'YYYY-MM-DD' */
    utc_offset_minutes BIGINT NOT NULL,
    distance_m DOUBLE PRECISION,
    done BIGINT NOT NULL DEFAULT 0,
    created_at BIGINT NOT NULL,
    UNIQUE (user_id, local_date)
);
CREATE INDEX t_user_created ON t (user_id, created_at);";
    assert_eq!(lint_migration(good_migration), vec![]);
}

#[test]
fn sql_strings_are_found_in_rust_source() {
    let source = r##"
        // "SELECT in a comment" is not read.
        let c = '"';
        let q = '\'';
        let a = "SELECT a FROM t WHERE b = ?";
        let b = r#"INSERT OR REPLACE INTO t (a)
            VALUES ($1)"#;
        let not_sql = "hello ? world";
        let lifetime: &'static str = "UPDATE t SET a = $1";
    "##;
    let found = sql_strings_in_rust(source);
    assert_eq!(found.len(), 3, "{found:?}");
    assert_eq!(found[0], (5, "SELECT a FROM t WHERE b = ?".to_owned()));
    assert_eq!(found[1].0, 6);
    assert!(found[1].1.starts_with("INSERT OR REPLACE"));
    assert_eq!(found[2], (9, "UPDATE t SET a = $1".to_owned()));
}
