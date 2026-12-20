//! The isolation rule's lint (`apps/backend/AGENTS.md`, "Isolation"): user data is reached only through the repository
//! layer, and only for the user the request proved. It reads `migrations/` and `src/`, and fails naming the file, the
//! line and the rule:
//!
//! - **SQL lives in the repositories.** Only the modules in [`REPOSITORIES`] hold SQL; a handler never does.
//! - **Queries on user data are scoped.** A table with a `user_id` column holds user data. A query naming one compares
//!   `user_id` with a parameter (`user_id = $1`), or an `INSERT` writes its `user_id`. A query on `users` compares its
//!   `id` with a parameter. A lookup that finds a user before anyone is signed in (an email, a token's hash) is marked
//!   on one of the four lines above its SQL with `// isolation: unscoped, <why>`; a marker with no such query below it
//!   is refused too.
//! - **Repositories take a [`UserScope`](pulse_api::scope::UserScope).** A public repository function takes no
//!   `user_id` parameter: the scope is the only way in, and a handler gets one only from the signed-in user.
//! - **Handlers can't mint a scope.** `UserScope::system` (for jobs and tests) appears in no handler, and
//!   `UserScope::authenticated` only where authentication proves who the user is.

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::LazyLock;

use common::rust_sql::{files, manifest_dir, sql_strings_in_rust};
use regex::Regex;

/// The modules allowed to hold SQL, relative to `src/`. A new repository module is added here.
const REPOSITORIES: &[&str] = &[
    "account_data.rs",
    "accounts.rs",
    "activity_files.rs",
    "check_ins.rs",
    "idempotency.rs",
    "server_settings.rs",
    "health.rs",
    "health_samples.rs",
    "user_secrets.rs",
    "jobs/repo.rs",
    "exercises.rs",
    "routines.rs",
    "strength.rs",
    "garmin/store.rs",
    "macrofactor.rs",
    "zones/repo.rs",
    "notifications.rs",
    "user_settings.rs",
    "solved_weeks.rs",
    "plans.rs",
    "muscle_calibration.rs",
    "send_workouts/repo.rs",
];

/// Where `UserScope::authenticated` may be called: where authentication proves who the user is.
const AUTHENTICATION: &[&str] = &["scope.rs", "accounts.rs", "auth/mod.rs", "auth/handlers.rs"];

/// How many lines above a query's SQL its `isolation: unscoped` marker may be.
const MARKER_REACH: usize = 4;

static MARKER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*//\s*isolation:\s*unscoped\b(.*)$").unwrap());
static CREATE_TABLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)create\s+table\s+(?:if\s+not\s+exists\s+)?"?(\w+)"?\s*\((.*?)\);"#).unwrap());
static USER_ID_COLUMN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?im)^\s*user_id\s").unwrap());
static USER_ID_PARAM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\buser_id\s*=\s*\$\d+").unwrap());
static ID_PARAM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bid\s*=\s*\$\d+").unwrap());
static INSERT_COLUMNS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)^\s*insert\s+into\s+\w+\s*\(([^)]*)\)").unwrap());
static USER_ID_PARAMETER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\buser_id\s*:").unwrap());
static PUB_FN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)\bpub\s+(?:async\s+)?fn\s+(\w+)\s*(?:<[^>]*>)?\s*\(([^)]*)\)").unwrap());

/// The tables that hold user data: each with a `user_id` column, in the order the migrations create them.
fn user_tables(migrations: &[String]) -> BTreeSet<String> {
    let mut tables = BTreeSet::new();
    for sql in migrations {
        let sql: String = sql.lines().map(|line| line.split("--").next().unwrap_or("")).collect::<Vec<_>>().join("\n");
        for table in CREATE_TABLE.captures_iter(&sql) {
            if USER_ID_COLUMN.is_match(&table[2]) {
                tables.insert(table[1].to_lowercase());
            }
        }
    }
    tables
}

fn names_table(sql: &str, table: &str) -> bool {
    Regex::new(&format!(r"(?i)\b(from|join|into|update)\s+{table}\b")).unwrap().is_match(sql)
}

/// Why a query reaching user data isn't scoped, if it isn't.
fn unscoped(sql: &str, user_tables: &BTreeSet<String>) -> Option<String> {
    for table in user_tables {
        if !names_table(sql, table) {
            continue;
        }
        let scoped = USER_ID_PARAM.is_match(sql)
            || INSERT_COLUMNS.captures(sql).is_some_and(|c| c[1].split(',').any(|col| col.trim() == "user_id"));
        if !scoped {
            return Some(format!("a query on {table} doesn't compare user_id with a parameter"));
        }
    }
    if names_table(sql, "users") && !ID_PARAM.is_match(sql) {
        return Some("a query on users doesn't compare id with a parameter".to_owned());
    }
    None
}

/// The lint over one source file, `relative` to `src/`.
fn lint_source(relative: &str, source: &str, user_tables: &BTreeSet<String>) -> Vec<String> {
    let mut problems = Vec::new();
    let lines: Vec<&str> = source.lines().collect();
    let is_repository = REPOSITORIES.contains(&relative);

    let mut markers: Vec<usize> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if let Some(reason) = MARKER.captures(line) {
            let reason = reason[1].trim_start_matches([',', ':', ' ']).trim();
            if reason.is_empty() {
                problems.push(format!("{relative}:{}: an `isolation: unscoped` marker says why", i + 1));
            }
            markers.push(i + 1);
        }
    }

    let mut used_markers = BTreeSet::new();
    for (line, sql) in sql_strings_in_rust(source) {
        if !is_repository {
            problems.push(format!("{relative}:{line}: SQL outside the repository layer (REPOSITORIES)"));
            continue;
        }
        let Some(why) = unscoped(&sql, user_tables) else { continue };
        match markers.iter().rev().find(|&&m| m < line && line - m <= MARKER_REACH) {
            Some(&m) => {
                used_markers.insert(m);
            }
            None => problems.push(format!("{relative}:{line}: {why}, and no `// isolation: unscoped, <why>` above it")),
        }
    }
    for m in markers.into_iter().filter(|m| !used_markers.contains(m)) {
        problems.push(format!("{relative}:{m}: an `isolation: unscoped` marker with no unscoped query below it"));
    }

    if is_repository {
        for f in PUB_FN.captures_iter(source) {
            if USER_ID_PARAMETER.is_match(&f[2]) {
                let line = source[..f.get(0).unwrap().start()].matches('\n').count() + 1;
                problems.push(format!("{relative}:{line}: pub fn {} takes a user_id: take a &UserScope", &f[1]));
            }
        }
    }

    let is_handler = relative.starts_with("auth/") || relative.ends_with("handlers.rs") || relative == "app.rs";
    for (i, line) in lines.iter().enumerate() {
        let code = line.split("//").next().unwrap_or("");
        if is_handler && code.contains("UserScope::system") {
            problems.push(format!("{relative}:{}: a handler builds a UserScope with system", i + 1));
        }
        if code.contains("UserScope::authenticated") && !AUTHENTICATION.contains(&relative) {
            problems.push(format!("{relative}:{}: UserScope::authenticated outside authentication", i + 1));
        }
    }
    problems
}

fn migrations() -> Vec<String> {
    files(&manifest_dir().join("migrations"), "sql").iter().map(|p| fs::read_to_string(p).unwrap()).collect()
}

fn relative(src: &Path, path: &Path) -> String {
    path.strip_prefix(src).unwrap().to_string_lossy().replace('\\', "/")
}

#[test]
fn user_data_is_reached_only_through_scoped_repositories() {
    let tables = user_tables(&migrations());
    assert!(tables.contains("devices") && tables.contains("activity_fit_files"), "user tables not found: {tables:?}");
    let src = manifest_dir().join("src");
    let mut problems = Vec::new();
    for path in files(&src, "rs") {
        let source = fs::read_to_string(&path).unwrap();
        problems.extend(lint_source(&relative(&src, &path), &source, &tables));
    }
    assert!(problems.is_empty(), "isolation rule broken:\n{}", problems.join("\n"));
}

#[test]
fn every_repository_listed_exists() {
    let src = manifest_dir().join("src");
    for module in REPOSITORIES.iter().chain(AUTHENTICATION) {
        assert!(src.join(module).is_file(), "src/{module} is listed in tests/scoped_sql.rs but doesn't exist");
    }
}

#[test]
fn user_tables_are_the_tables_with_a_user_id() {
    let migration = "CREATE TABLE users (id TEXT PRIMARY KEY NOT NULL);
        -- user_id in a comment doesn't count
        CREATE TABLE settings (key TEXT NOT NULL, value TEXT NOT NULL);
        CREATE TABLE check_ins (
            id TEXT PRIMARY KEY NOT NULL,
            user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE
        );";
    assert_eq!(user_tables(&[migration.to_owned()]), BTreeSet::from(["check_ins".to_owned()]));
}

#[test]
fn the_lint_refuses_unscoped_queries() {
    let tables = BTreeSet::from(["check_ins".to_owned()]);
    let source = r##"
        pub async fn all(pool: &AnyPool) {
            crate::query!("SELECT id FROM check_ins").fetch_all(pool).await;
        }
        pub async fn by_id(pool: &AnyPool, user_id: &str, id: &str) {
            crate::query!("SELECT id FROM check_ins WHERE id = $1", id).fetch_all(pool).await;
        }
        pub async fn joined(pool: &AnyPool, user: &UserScope) {
            crate::query!("SELECT c.id FROM devices d JOIN check_ins c ON c.user_id = d.user_id").fetch_all(pool).await;
        }
        pub async fn everyone(pool: &AnyPool) {
            crate::query!("SELECT email FROM users").fetch_all(pool).await;
        }
        // isolation: unscoped
        pub async fn stale_marker() {}
    "##;
    let problems = lint_source("accounts.rs", source, &tables);
    for expected in [
        ":3: a query on check_ins",
        ":6: a query on check_ins",
        ":9: a query on check_ins",
        ":12: a query on users",
        ":14: an `isolation: unscoped` marker says why",
        ":14: an `isolation: unscoped` marker with no unscoped query below it",
        ":5: pub fn by_id takes a user_id",
    ] {
        assert!(problems.iter().any(|p| p.contains(expected)), "{expected} not in {problems:#?}");
    }
    assert_eq!(problems.len(), 7, "{problems:#?}");
}

#[test]
fn the_lint_accepts_scoped_and_marked_queries() {
    let tables = BTreeSet::from(["check_ins".to_owned()]);
    let source = r##"
        pub async fn list(pool: &AnyPool, user: &UserScope) {
            crate::query!("SELECT id FROM check_ins WHERE user_id = $1 ORDER BY id", user.user_id());
            crate::query!("INSERT INTO check_ins (id, user_id) VALUES ($1, $2)", id, user.user_id());
            crate::query!("SELECT email FROM users WHERE id = $1", user.user_id());
            crate::query!("SELECT 1");
        }
        pub async fn session(pool: &AnyPool, hash: &str) {
            // isolation: unscoped, the token is how its user is found
            crate::query_as!(
                Session,
                "SELECT c.user_id FROM check_ins c JOIN users u ON u.id = c.user_id WHERE c.token = $1",
                hash
            );
        }
    "##;
    assert_eq!(lint_source("accounts.rs", source, &tables), Vec::<String>::new());
}

#[test]
fn the_lint_keeps_sql_and_scopes_out_of_handlers() {
    let tables = BTreeSet::new();
    let source = r##"
        pub async fn handler() {
            crate::query!("SELECT 1");
            let scope = UserScope::system(id);
            let other = UserScope::authenticated(id);
        }
    "##;
    let problems = lint_source("routines/handlers.rs", source, &tables);
    assert_eq!(problems.len(), 3, "{problems:#?}");
    assert!(problems[0].contains(":3: SQL outside the repository layer"));
    assert!(problems[1].contains(":4: a handler builds a UserScope with system"));
    assert!(problems[2].contains(":5: UserScope::authenticated outside authentication"));
}
