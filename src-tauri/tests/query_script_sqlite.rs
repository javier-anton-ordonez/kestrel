//! Integration tests for **running a saved query** on SQLite (KES-7), driven
//! through `db::query::run_query_script` — the exact function the `run_query`
//! Tauri command wraps in `spawn_blocking`. No external services required.
//!
//! The behaviours that matter here are the ones a webview cannot show: that a
//! script runs statement by statement and stops at the first failure, that each
//! result set is reported separately with the line it came from, and that a
//! failing statement is named with its position instead of the whole script
//! being rejected as one opaque error. KES-70 adds the page bound: a read
//! statement hands the UI at most one page of rows, and the following block is
//! fetched through `run_query_page_script`.

use std::path::{Path, PathBuf};

use kestrel_lib::config::{ConnectionEntry, EngineKind};
use kestrel_lib::db::{TableCell, run_query_page_script, run_query_script};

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
        password_stored: false,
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

fn seed_many(path: &Path, rows: i64) {
    std::fs::write(path, b"").expect("touch db file");
    let script = format!(
        "CREATE TABLE items (n INTEGER PRIMARY KEY);
INSERT INTO items (n)
WITH RECURSIVE cnt(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM cnt WHERE x < {rows})
SELECT x FROM cnt;"
    );
    let run = run_query_script(&entry(path), &script, None).expect("seed runs");
    assert!(
        run.failure.is_none(),
        "seeding must not fail: {:?}",
        run.failure
    );
}

#[test]
fn a_select_delivers_at_most_one_page_of_rows() {
    let path = temp_db_path("bounded");
    seed_many(&path, 1500);

    let run = run_query_script(&entry(&path), "SELECT n FROM items ORDER BY n", None)
        .expect("script runs");

    assert!(run.failure.is_none(), "no failure: {:?}", run.failure);
    assert_eq!(run.sets.len(), 1);
    let set = &run.sets[0];
    assert_eq!(
        set.rows.len(),
        1000,
        "a run hands the UI at most one page of rows"
    );
    assert_eq!(set.rows[0], vec![TableCell::Integer(1)]);
    assert_eq!(set.rows[999], vec![TableCell::Integer(1000)]);
    assert_eq!(set.offset, 0, "the first block starts at the top");
    assert!(
        set.has_more,
        "the engine holds rows past the page, so the UI can offer the next arrow"
    );
    cleanup(&path);
}

#[test]
fn the_following_block_arrives_through_the_page_command() {
    let path = temp_db_path("page2");
    seed_many(&path, 1500);

    let run = run_query_page_script(&entry(&path), "SELECT n FROM items ORDER BY n", 1, 1000)
        .expect("page runs");

    assert!(run.failure.is_none(), "no failure: {:?}", run.failure);
    assert_eq!(run.sets.len(), 1);
    let set = &run.sets[0];
    assert_eq!(set.offset, 1000, "the block names where it starts");
    assert_eq!(
        set.rows.len(),
        500,
        "the second block holds exactly the rows past the first page"
    );
    assert_eq!(set.rows[0], vec![TableCell::Integer(1001)]);
    assert_eq!(set.rows[499], vec![TableCell::Integer(1500)]);
    assert!(
        !set.has_more,
        "nothing follows the last row of a 1500-row answer"
    );
    cleanup(&path);
}

#[test]
fn a_statement_within_one_page_reports_no_following_block() {
    let path = temp_db_path("small");
    seed_many(&path, 40);

    let run = run_query_script(&entry(&path), "SELECT n FROM items ORDER BY n", None)
        .expect("script runs");

    let set = &run.sets[0];
    assert_eq!(set.rows.len(), 40, "a short answer arrives whole");
    assert!(
        !set.has_more,
        "a statement of at most one page behaves exactly as before"
    );
    cleanup(&path);
}

#[test]
fn an_insert_returning_reports_no_next_block() {
    let path = temp_db_path("returning");
    std::fs::write(&path, b"").expect("touch db file");
    let seed_script = "\
CREATE TABLE src (n INTEGER PRIMARY KEY);
CREATE TABLE items (n INTEGER PRIMARY KEY);
INSERT INTO src (n)
WITH RECURSIVE cnt(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM cnt WHERE x < 1500)
SELECT x FROM cnt;";
    let seed_run = run_query_script(&entry(&path), seed_script, None).expect("seed runs");
    assert!(
        seed_run.failure.is_none(),
        "seeding must not fail: {:?}",
        seed_run.failure
    );

    let run = run_query_script(
        &entry(&path),
        "INSERT INTO items (n) SELECT n FROM src RETURNING n",
        None,
    )
    .expect("insert runs");

    assert!(run.failure.is_none(), "no failure: {:?}", run.failure);
    let set = &run.sets[0];
    assert_eq!(
        set.rows.len(),
        1000,
        "the first block holds one page of the RETURNING rows"
    );
    assert!(
        !set.has_more,
        "the write was applied in full by this run, so it has no next block"
    );
    let counted =
        run_query_script(&entry(&path), "SELECT COUNT(*) FROM items", None).expect("count runs");
    assert_eq!(
        counted.sets[0].rows[0],
        vec![TableCell::Integer(1500)],
        "every row was written by the first execution"
    );
    cleanup(&path);
}

#[ignore = "requires the 1M-row bench file target/bench_1m.sqlite (tools/bench/)"]
#[test]
fn the_million_row_bench_table_delivers_one_page_and_then_the_next() {
    let bench = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/bench_1m.sqlite");
    assert!(bench.exists(), "bench file missing: {}", bench.display());

    let started = std::time::Instant::now();
    let run = run_query_script(&entry(&bench), "SELECT * FROM bench_users", None)
        .expect("first page runs");
    let first_page = started.elapsed();
    assert!(run.failure.is_none(), "no failure: {:?}", run.failure);
    let set = &run.sets[0];
    assert_eq!(
        set.rows.len(),
        1000,
        "a 1M-row table hands over exactly one page"
    );
    assert!(set.has_more, "a million rows follow the first page");
    eprintln!("first page of SELECT * over 1,000,000 rows: {first_page:?}");

    let next = run_query_page_script(&entry(&bench), "SELECT * FROM bench_users", 1, 1000)
        .expect("second page runs");
    let set = &next.sets[0];
    assert_eq!(set.offset, 1000);
    assert_eq!(set.rows.len(), 1000, "the second block is a full page too");
    assert!(set.has_more, "the table is nowhere near its end");
}
