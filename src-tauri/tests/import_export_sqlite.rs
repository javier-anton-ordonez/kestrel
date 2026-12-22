//! Import/export integration tests on SQLite (KES-10).
//!
//! These drive the four public functions the Tauri commands wrap, on throwaway
//! files, so the whole file path is covered without a live server: a whole
//! table paged past one page into a file, the mapping contract of an import
//! (ignored column, unresolvable names, an engine refusal mid-way) and a JSON
//! export that is imported back into an empty copy of the table it came from.

use std::path::{Path, PathBuf};

use kestrel_lib::config::{ConnectionEntry, EngineKind};
use kestrel_lib::db::TableCell;
use kestrel_lib::import_export::FileFormat;
use kestrel_lib::import_export::export::{
    GridExportRequest, TableExportRequest, run_export_grid, run_export_table,
};
use kestrel_lib::import_export::import::{
    ImportColumnMap, ImportRequest, parse_import, run_import_rows, run_preview_import,
};
use rusqlite::Connection;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kestrel-it-io-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn cleanup(dir: &Path) {
    std::fs::remove_dir_all(dir).ok();
}

fn entry(path: &Path) -> ConnectionEntry {
    ConnectionEntry {
        id: "kes10".to_string(),
        name: "kes10".to_string(),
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

fn import_request(
    table: &str,
    format: FileFormat,
    content: &str,
    pairs: &[(&str, Option<&str>)],
) -> ImportRequest {
    ImportRequest {
        table: table.to_string(),
        format,
        content: content.to_string(),
        mapping: pairs
            .iter()
            .map(|(source, target)| ImportColumnMap {
                source: source.to_string(),
                target: target.map(str::to_string),
            })
            .collect(),
    }
}

fn seed_people(path: &Path) {
    let conn = Connection::open(path).expect("open seed database");
    conn.execute_batch(
        "CREATE TABLE people (
             id INTEGER PRIMARY KEY,
             name TEXT NOT NULL UNIQUE,
             quota INTEGER NOT NULL DEFAULT 7,
             note TEXT
         );
         INSERT INTO people(id, name, note) VALUES
             (1, 'ada', 'primera'),
             (2, 'grace', NULL);",
    )
    .expect("create schema");
}

fn names_of(path: &Path, table: &str) -> Vec<String> {
    let conn = Connection::open(path).expect("reopen the database");
    let mut stmt = conn
        .prepare(&format!("SELECT name FROM {table} ORDER BY id"))
        .expect("prepare the query");
    let rows = stmt
        .query_map([], |row| row.get(0))
        .expect("read the names");
    rows.collect::<Result<Vec<_>, _>>()
        .expect("collect the names")
}

#[test]
fn a_whole_table_export_pages_past_one_page_and_reimports_into_a_copy() {
    let dir = temp_dir("roundtrip");
    let path = dir.join("io.db");
    let conn = Connection::open(&path).expect("open seed database");
    conn.execute_batch(
        "CREATE TABLE big (
             id INTEGER PRIMARY KEY,
             label TEXT NOT NULL,
             note TEXT
         );
         CREATE TABLE big_copy (
             id INTEGER PRIMARY KEY,
             label TEXT NOT NULL,
             note TEXT
         );
         CREATE TABLE big_json (
             id INTEGER PRIMARY KEY,
             label TEXT NOT NULL,
             note TEXT
         );",
    )
    .expect("create schema");
    conn.execute(
        "WITH RECURSIVE counter(value) AS (
             VALUES(1)
             UNION ALL
             SELECT value + 1 FROM counter WHERE value < 2505
         )
         INSERT INTO big(id, label, note)
         SELECT value,
                printf('fila-%04d', value),
                CASE WHEN value % 7 = 0 THEN NULL ELSE printf('nota %d', value) END
         FROM counter",
        [],
    )
    .expect("seed 2505 rows");
    drop(conn);

    let out_dir = dir.join("exports");
    let export = run_export_table(
        &entry(&path),
        &TableExportRequest {
            table: "big".to_string(),
            format: FileFormat::Csv,
            context: "tabla big".to_string(),
            sort: None,
            filters: Vec::new(),
        },
        &out_dir,
    )
    .expect("csv export");
    let content = std::fs::read_to_string(&export.path).expect("read the exported file");
    assert_eq!(
        export.row_count, 2505,
        "the command reports every written row"
    );

    let parsed = parse_import(FileFormat::Csv, &content).expect("read our own CSV back");
    assert_eq!(parsed.columns, vec!["id", "label", "note"]);
    assert_eq!(parsed.rows.len(), 2505, "three pages, one header, no loss");
    let header_lines = content
        .lines()
        .filter(|line| *line == "id,label,note")
        .count();
    assert_eq!(header_lines, 1, "page two cannot restate page one's header");
    let first = &parsed.rows[0];
    assert_eq!(
        first.get("label").and_then(|value| value.as_deref()),
        Some("fila-0001")
    );
    assert_eq!(
        first.get("note").and_then(|value| value.as_deref()),
        Some("nota 1")
    );
    let last = &parsed.rows[2504];
    assert_eq!(
        last.get("label").and_then(|value| value.as_deref()),
        Some("fila-2505")
    );
    assert_eq!(last.get("note"), Some(&Some("nota 2505".to_string())));
    let null_row = &parsed.rows[2498];
    assert_eq!(
        null_row.get("id").and_then(|value| value.as_deref()),
        Some("2499"),
        "the last row whose note is NULL"
    );
    assert_eq!(
        null_row.get("note"),
        Some(&None),
        "NULL survives as the empty field"
    );

    let preview = run_preview_import(FileFormat::Csv, &content).expect("preview the export");
    assert_eq!(preview.columns, vec!["id", "label", "note"]);
    assert_eq!(preview.row_count, 2505);

    let csv_import = run_import_rows(
        &entry(&path),
        &import_request(
            "big_copy",
            FileFormat::Csv,
            &content,
            &[
                ("id", Some("id")),
                ("label", Some("label")),
                ("note", Some("note")),
            ],
        ),
    )
    .expect("import our own CSV back");
    assert_eq!(csv_import.total_rows, 2505);
    assert_eq!(csv_import.imported_rows, 2505);
    assert_eq!(csv_import.failed_row, None);
    assert_eq!(csv_import.error, None);

    let json_export = run_export_table(
        &entry(&path),
        &TableExportRequest {
            table: "big".to_string(),
            format: FileFormat::Json,
            context: "tabla big".to_string(),
            sort: None,
            filters: Vec::new(),
        },
        &out_dir,
    )
    .expect("json export");
    let json_content = std::fs::read_to_string(&json_export.path).expect("read the exported JSON");
    let elements: Vec<serde_json::Value> =
        serde_json::from_str(&json_content).expect("the JSON file is an array");
    assert_eq!(elements.len(), 2505, "one JSON object per exported row");
    assert_eq!(elements[0]["label"], "fila-0001");
    assert!(elements[6]["note"].is_null(), "a NULL is a JSON null");

    let json_import = run_import_rows(
        &entry(&path),
        &import_request(
            "big_json",
            FileFormat::Json,
            &json_content,
            &[
                ("id", Some("id")),
                ("label", Some("label")),
                ("note", Some("note")),
            ],
        ),
    )
    .expect("import our own JSON back");
    assert_eq!(json_import.imported_rows, 2505);

    let conn = Connection::open(&path).expect("reopen the database");
    for table in ["big_copy", "big_json"] {
        let (rows, null_notes): (i64, i64) = conn
            .query_row(
                &format!("SELECT COUNT(*), SUM(note IS NULL) FROM {table}"),
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("count the round-tripped rows");
        assert_eq!(rows, 2505, "{table} holds every exported row");
        assert_eq!(
            null_notes, 357,
            "{table} brought the empty fields back as NULL"
        );
    }

    cleanup(&dir);
}

#[test]
fn the_rows_the_grid_holds_are_the_rows_that_reach_the_file() {
    let dir = temp_dir("grid");
    let path = dir.join("io.db");
    seed_people(&path);

    let request = GridExportRequest {
        format: FileFormat::Csv,
        context: "Personas filtradas".to_string(),
        columns: vec!["id".to_string(), "name".to_string()],
        rows: vec![
            vec![TableCell::Integer(2), TableCell::Text("grace".to_string())],
            vec![TableCell::Integer(1), TableCell::Text("ada".to_string())],
        ],
    };
    let result = run_export_grid(&request, &dir).expect("grid export");
    let content = std::fs::read_to_string(&result.path).expect("read the exported file");
    assert_eq!(
        content, "id,name\n2,grace\n1,ada\n",
        "the export echoes the page as sent: no re-query, no re-sort"
    );
    assert_eq!(result.row_count, 2);

    cleanup(&dir);
}

#[test]
fn an_ignored_file_column_is_never_inserted() {
    let dir = temp_dir("ignored");
    let path = dir.join("io.db");
    seed_people(&path);

    let content = "name,quota,origen\nbea,99,archivo\n";
    let preview = run_preview_import(FileFormat::Csv, content).expect("preview");
    assert_eq!(preview.columns, vec!["name", "quota", "origen"]);
    assert_eq!(preview.row_count, 1);

    let summary = run_import_rows(
        &entry(&path),
        &import_request(
            "people",
            FileFormat::Csv,
            content,
            &[("name", Some("name")), ("quota", None), ("origen", None)],
        ),
    )
    .expect("import");
    assert_eq!(summary.total_rows, 1);
    assert_eq!(summary.imported_rows, 1);
    assert_eq!(summary.failed_row, None);

    let conn = Connection::open(&path).expect("reopen the database");
    let quota: i64 = conn
        .query_row("SELECT quota FROM people WHERE name = 'bea'", [], |row| {
            row.get(0)
        })
        .expect("read the imported row");
    assert_eq!(
        quota, 7,
        "the ignored column left the table default in place"
    );
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM people", [], |row| row.get(0))
        .expect("count the rows");
    assert_eq!(count, 3, "only the mapped row was added");

    cleanup(&dir);
}

#[test]
fn a_mapping_that_names_a_file_column_that_does_not_exist_says_so_before_writing() {
    let dir = temp_dir("bad-source");
    let path = dir.join("io.db");
    seed_people(&path);

    let error = run_import_rows(
        &entry(&path),
        &import_request(
            "people",
            FileFormat::Csv,
            "name,quota\nbea,1\n",
            &[("nombre", Some("name"))],
        ),
    )
    .expect_err("the file has no column 'nombre'");
    assert!(
        error.contains("the file has no column 'nombre'"),
        "the error names the missing column: {error}"
    );
    assert!(
        error.contains("its columns are: name, quota"),
        "the error lists what the file really has: {error}"
    );

    let conn = Connection::open(&path).expect("reopen the database");
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM people", [], |row| row.get(0))
        .expect("count the rows");
    assert_eq!(count, 2, "a mapping that does not resolve writes nothing");

    cleanup(&dir);
}

#[test]
fn a_mapping_that_names_a_table_column_that_does_not_exist_fails_on_the_first_row() {
    let dir = temp_dir("bad-target");
    let path = dir.join("io.db");
    seed_people(&path);

    let summary = run_import_rows(
        &entry(&path),
        &import_request(
            "people",
            FileFormat::Csv,
            "name,quota\nbea,1\ncarla,2\n",
            &[("name", Some("name")), ("quota", Some("cupos"))],
        ),
    )
    .expect("an engine refusal is a summary, not an Err");
    assert_eq!(summary.total_rows, 2);
    assert_eq!(summary.imported_rows, 0, "the first row already failed");
    assert_eq!(summary.failed_row, Some(1));
    let error = summary.error.expect("the refusal carries its message");
    assert!(
        error.contains("'cupos' is not a column of 'people'"),
        "the error names the unknown column: {error}"
    );
    assert_eq!(
        names_of(&path, "people"),
        vec!["ada", "grace"],
        "a refused first row writes nothing"
    );

    cleanup(&dir);
}

#[test]
fn a_row_the_engine_refuses_reports_the_rows_that_already_landed() {
    let dir = temp_dir("mid-fail");
    let path = dir.join("io.db");
    seed_people(&path);

    let summary = run_import_rows(
        &entry(&path),
        &import_request(
            "people",
            FileFormat::Csv,
            "name,note\ncarla,una\ndora,dos\nada,repetida\n",
            &[("name", Some("name")), ("note", Some("note"))],
        ),
    )
    .expect("a UNIQUE refusal is a summary, not an Err");
    assert_eq!(summary.total_rows, 3);
    assert_eq!(
        summary.imported_rows, 2,
        "the rows before the refusal landed"
    );
    assert_eq!(summary.failed_row, Some(3));
    let error = summary.error.expect("the refusal carries its message");
    assert!(
        error.contains("row 3 of 3"),
        "the error says which row failed: {error}"
    );
    assert_eq!(
        names_of(&path, "people"),
        vec!["ada", "grace", "carla", "dora"]
    );

    cleanup(&dir);
}

#[test]
fn an_import_into_a_missing_table_or_a_view_says_why_and_lands_nothing() {
    let dir = temp_dir("bad-table");
    let path = dir.join("io.db");
    seed_people(&path);

    let missing = run_import_rows(
        &entry(&path),
        &import_request(
            "nada",
            FileFormat::Csv,
            "name\nbea\n",
            &[("name", Some("name"))],
        ),
    )
    .expect("a missing table is an engine refusal reported as a summary");
    assert_eq!(missing.imported_rows, 0);
    assert_eq!(missing.failed_row, Some(1));
    let error = missing.error.expect("the refusal carries its message");
    assert!(
        error.contains("'nada' is not a table or a view"),
        "the error says why: {error}"
    );

    let conn = Connection::open(&path).expect("open the database");
    conn.execute_batch("CREATE VIEW people_view AS SELECT id, name FROM people;")
        .expect("create the view");
    drop(conn);
    let view = run_import_rows(
        &entry(&path),
        &import_request(
            "people_view",
            FileFormat::Csv,
            "name\nbea\n",
            &[("name", Some("name"))],
        ),
    )
    .expect("views are read-only");
    assert_eq!(view.imported_rows, 0);
    let error = view.error.expect("the refusal carries its message");
    assert!(
        error.contains("'people_view' is a view"),
        "the error says why: {error}"
    );

    cleanup(&dir);
}
