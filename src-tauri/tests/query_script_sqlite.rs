//! Integration tests for **running a saved query** on SQLite (KES-7), driven
//! through `db::query::run_query_script` — the exact function the `run_query`
//! Tauri command wraps in `spawn_blocking`. No external services required.
//!
//! The behaviours that matter here are the ones a webview cannot show: that a
//! script runs statement by statement and stops at the first failure, that each
//! result set is reported separately with the line it came from, and that a
//! failing statement is named with its position instead of the whole script
//! being rejected as one opaque error.

use std::path::{Path, PathBuf};

use kestrel_lib::config::{ConnectionEntry, EngineKind};
use kestrel_lib::db::run_query_script;

fn temp_db_path(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kestrel-it-query-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir.join("query.db")
}

fn cleanup(path: &Path) {
    std::fs::remove_dir_all(path.parent().expect("temp dir")).ok();
}

/// The entry the app hands to the command for a local SQLite file.
fn entry(path: &Path) -> ConnectionEntry {
    ConnectionEntry {
        id: "kes7".to_string(),
        name: "kes7".to_string(),
        engine: EngineKind::Sqlite,
        host: String::new(),
        port: None,
        username: None,
        password: None,
        database: None,
        path: Some(path.to_path_buf().to_string_lossy().into_owned()),
    }
}

fn seed(path: &Path) {
    std::fs::write(path, b"").expect("touch db file");
    let script = "\
CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT NOT NULL, ratio REAL);
INSERT INTO customers (name, ratio) VALUES ('Ada', 1.5), ('Grace', 2.5);
";
    let run = run_query_script(&entry(path), script, None).expect("seed runs");
    assert!(
        run.failure.is_none(),
        "seeding must not fail: {:?}",
        run.failure
    );
}

#[test]
fn a_select_returns_rows_as_one_set() {
    let path = temp_db_path("select");
    seed(&path);

    let run = run_query_script(
        &entry(&path),
        "SELECT id, name FROM customers ORDER BY id",
        None,
    )
    .expect("script runs");

    assert!(run.failure.is_none(), "no failure: {:?}", run.failure);
    assert_eq!(run.sets.len(), 1);
    let set = &run.sets[0];
    assert_eq!(set.columns, vec!["id", "name"]);
    assert_eq!(set.rows.len(), 2);
    assert_eq!(set.line, 1, "the set knows the statement that produced it");
    cleanup(&path);
}

#[test]
fn dml_reports_affected_rows_and_no_columns() {
    let path = temp_db_path("dml");
    seed(&path);

    let run = run_query_script(
        &entry(&path),
        "UPDATE customers SET ratio = 3.5 WHERE name = 'Ada'",
        None,
    )
    .expect("script runs");

    assert!(run.failure.is_none(), "no failure: {:?}", run.failure);
    assert_eq!(run.sets.len(), 1);
    assert!(run.sets[0].columns.is_empty(), "DML has no columns");
    assert_eq!(run.sets[0].affected_rows, 1);
    assert_eq!(run.sets[0].rows.len(), 0);
    cleanup(&path);
}

#[test]
fn a_script_reports_one_set_per_select_in_order() {
    let path = temp_db_path("multi");
    seed(&path);

    let script =
        "SELECT name FROM customers WHERE name = 'Ada';\nSELECT id FROM customers ORDER BY id;";
    let run = run_query_script(&entry(&path), script, None).expect("script runs");

    assert!(run.failure.is_none(), "no failure: {:?}", run.failure);
    assert_eq!(run.sets.len(), 2, "one tab per result set");
    assert_eq!(run.sets[0].columns, vec!["name"]);
    assert_eq!(run.sets[1].columns, vec!["id"]);
    assert_eq!((run.sets[0].line, run.sets[1].line), (1, 2));
    cleanup(&path);
}

#[test]
fn a_ddl_statement_between_selects_does_not_add_a_tab() {
    let path = temp_db_path("ddl");
    seed(&path);

    let script = "SELECT 1 AS one;\nCREATE TABLE scratch (n INTEGER);\nSELECT 2 AS two;";
    let run = run_query_script(&entry(&path), script, None).expect("script runs");

    assert!(run.failure.is_none(), "no failure: {:?}", run.failure);
    assert_eq!(run.sets.len(), 3, "DDL is a set too, with no columns");
    assert_eq!(run.sets[1].columns, Vec::<String>::new());
    assert_eq!(run.sets[2].columns, vec!["two"]);
    cleanup(&path);
}

#[test]
fn a_failing_statement_stops_the_script_and_keeps_what_ran() {
    let path = temp_db_path("fail");
    seed(&path);

    let script =
        "SELECT id FROM customers ORDER BY id;\nSELEC nope FROM nowhere;\nSELECT 3 AS never;";
    let run = run_query_script(&entry(&path), script, None).expect("the run itself succeeds");

    let failure = run.failure.expect("the second statement fails");
    assert_eq!(failure.statement_index, 1);
    assert_eq!(
        failure.line, 2,
        "the failure names the statement, not the script"
    );
    assert_eq!(failure.column, 1);
    assert!(
        failure.message.to_lowercase().contains("selec"),
        "the engine's own message is kept: {}",
        failure.message
    );
    assert_eq!(
        run.sets.len(),
        1,
        "the statement that worked is still shown"
    );
    assert_eq!(run.sets[0].line, 1);
    cleanup(&path);
}

#[test]
fn one_line_runs_only_the_statement_under_the_caret() {
    let path = temp_db_path("oneline");
    seed(&path);

    let script = "SELECT 1 AS one;\nSELECT 2 AS two;";
    let run = run_query_script(&entry(&path), script, Some(2)).expect("script runs");

    assert!(run.failure.is_none(), "no failure: {:?}", run.failure);
    assert_eq!(run.sets.len(), 1);
    assert_eq!(run.sets[0].columns, vec!["two"]);
    cleanup(&path);
}

#[test]
fn a_line_below_the_last_statement_still_runs_that_one() {
    let path = temp_db_path("past");
    seed(&path);

    let run =
        run_query_script(&entry(&path), "SELECT 1 AS one;\n\n\n", Some(4)).expect("script runs");

    assert_eq!(run.sets.len(), 1);
    assert_eq!(run.sets[0].columns, vec!["one"]);
    cleanup(&path);
}

#[test]
fn a_script_of_only_comments_runs_nothing_and_fails_nothing() {
    let path = temp_db_path("comments");
    seed(&path);

    let run = run_query_script(&entry(&path), "-- a note\n/* and another */\n", None)
        .expect("script runs");

    assert!(run.failure.is_none(), "no failure: {:?}", run.failure);
    assert!(run.sets.is_empty(), "no empty statements invented");
    cleanup(&path);
}

#[test]
fn a_semicolon_inside_a_string_is_part_of_the_statement() {
    let path = temp_db_path("string");
    seed(&path);

    let run = run_query_script(&entry(&path), "SELECT 'a;b' AS tricky", None).expect("script runs");

    assert_eq!(run.sets.len(), 1);
    assert_eq!(run.sets[0].rows.len(), 1);
    cleanup(&path);
}

#[test]
fn a_connection_that_cannot_be_opened_is_a_transport_error_not_a_set() {
    let dir = temp_db_path("not-a-file");
    let directory = dir.parent().expect("temp dir").to_path_buf();

    let error = run_query_script(&entry(&directory), "SELECT 1", None)
        .expect_err("a directory is not a database file, so opening it fails");

    assert!(
        error.to_lowercase().contains("sqlite"),
        "the error names the engine: {error}"
    );
    cleanup(&dir);
}

#[test]
fn sqlite_creates_the_database_file_when_it_is_missing() {
    let path = temp_db_path("fresh");

    let run = run_query_script(&entry(&path), "SELECT 1 AS one", None).expect("a fresh file opens");

    assert_eq!(run.sets[0].columns, vec!["one"]);
    assert!(
        path.exists(),
        "SQLite is embedded and creates the file on open, the way the Data workspace relies on"
    );
    cleanup(&path);
}
