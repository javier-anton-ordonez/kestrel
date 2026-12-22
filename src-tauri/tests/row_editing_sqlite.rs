//! Row-editing integration tests on SQLite.
//!
//! These drive the three public connector methods the Tauri commands call, on a
//! throwaway file, so the whole write path is covered without a live server:
//! key anchoring, the refusals (ambiguous keyless row, view, a write that is not
//! anchored), the engine's own error text reaching the caller, and the claim
//! that a column which was left out is not written.
//!
//! Two contracts these assertions lean on live where they are implemented:
//!
//! - compare-and-set and the refusal of an opaque, unknown or unparseable
//!   column (`docs/adr-012-null-binary-and-no-op-writes.md`);
//! - the atomic delete, whose keyless uniqueness proof runs inside the same
//!   transaction (`src-tauri/src/db/write.rs`'s module doc).

use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};

use kestrel_lib::config::{ConnectionEntry, EngineKind};
use kestrel_lib::db::write::{run_delete_rows, run_insert_row, run_update_row};
use kestrel_lib::db::{
    Cell, ConnectionConfig, Connector, DeleteRowsRequest, EditValue, InsertRowRequest, TableCell,
    TablePageRequest, UpdateRowRequest, connect, write,
};
use rusqlite::Connection;

fn temp_db_path(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kestrel-it-write-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("write.db");
    let _ = std::fs::remove_file(&path);
    path
}

fn cleanup(path: &Path) {
    std::fs::remove_dir_all(path.parent().expect("temp dir")).ok();
}

/// `people` is the keyed table, `readings` has no key at all, and `items_view`
/// is a read-only projection of the first one.
fn seed(path: &Path) {
    let conn = Connection::open(path).expect("open seed database");
    conn.execute_batch(
        "CREATE TABLE people (
             id INTEGER PRIMARY KEY,
             name TEXT NOT NULL UNIQUE,
             score REAL,
             quota INTEGER NOT NULL DEFAULT 7,
             payload BLOB
         );
         INSERT INTO people(id, name, score) VALUES
             (1, 'Ada', 1.5),
             (2, 'Grace', 2.5),
             (3, 'Alan', NULL);
         CREATE TABLE readings (
             label TEXT NOT NULL,
             value REAL,
             note TEXT
         );
         INSERT INTO readings(label, value, note) VALUES
             ('same', 1.0, 'first'),
             ('same', 1.0, 'second'),
             ('dup', 2.0, NULL),
             ('dup', 2.0, NULL),
             ('unique', 3.0, NULL);
         CREATE VIEW people_view AS SELECT id, name, score FROM people;
         CREATE TABLE \"odd\"\"table\" (
             \"odd\"\"id\" INTEGER PRIMARY KEY,
             \"odd\"\"name\" TEXT NOT NULL
         );
         INSERT INTO \"odd\"\"table\" VALUES (1, 'safe value');",
    )
    .expect("create schema");
}

fn values(pairs: &[(&str, EditValue)]) -> BTreeMap<String, EditValue> {
    pairs
        .iter()
        .map(|(name, value)| (name.to_string(), value.clone()))
        .collect()
}

fn text(value: &str) -> EditValue {
    EditValue::Text(value.to_string())
}

fn integer(value: i64) -> EditValue {
    EditValue::Integer(value)
}

fn update(
    table: &str,
    edited: &[(&str, EditValue)],
    anchor: &[(&str, EditValue)],
) -> UpdateRowRequest {
    UpdateRowRequest {
        table: table.to_string(),
        values: values(edited),
        anchor: values(anchor),
    }
}

fn delete(table: &str, rows: &[&[(&str, EditValue)]]) -> DeleteRowsRequest {
    DeleteRowsRequest {
        table: table.to_string(),
        anchors: rows.iter().map(|row| values(row)).collect(),
    }
}

fn page_request(table: &str) -> TablePageRequest {
    TablePageRequest {
        table: table.to_string(),
        offset: 0,
        limit: 100,
        sort: None,
        filters: Vec::new(),
    }
}

fn cell_text(cell: &TableCell) -> String {
    match cell {
        TableCell::Null => "NULL".to_string(),
        TableCell::Integer(value) => value.to_string(),
        TableCell::Real(value) => value.to_string(),
        TableCell::Text(value) => value.clone(),
        TableCell::Blob { byte_length } => format!("blob:{byte_length}"),
    }
}

fn entry(path: &Path) -> ConnectionEntry {
    ConnectionEntry {
        id: "write-test".to_string(),
        name: "write test".to_string(),
        engine: EngineKind::Sqlite,
        host: String::new(),
        port: None,
        username: None,
        password: None,
        password_stored: false,
        database: None,
        path: Some(path.display().to_string()),
    }
}

#[test]
fn insert_update_and_delete_are_anchored_to_the_primary_key() {
    let path = temp_db_path("primary-key");
    seed(&path);
    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    let inserted = connector
        .insert_row(&InsertRowRequest {
            table: "people".to_string(),
            values: values(&[("name", text("Edsger")), ("score", text("3.5"))]),
        })
        .expect("insert a keyed row");
    assert_eq!(inserted, 1);

    // The omitted columns were not written: `quota` kept its DEFAULT and `score`
    // was parsed against the column's own declared type.
    let page = connector
        .table_page(&page_request("people"))
        .expect("page after insert");
    let ed_sger = page
        .rows
        .iter()
        .find(|row| row[1] == TableCell::Text("Edsger".to_string()))
        .expect("the inserted row");
    assert_eq!(ed_sger[2], TableCell::Real(3.5));
    assert_eq!(ed_sger[3], TableCell::Integer(7));

    // The anchor is the key the grid showed, and it reaches exactly one row even
    // though two other rows carry the same score.
    let updated = connector
        .update_row(&update(
            "people",
            &[("name", text("Ada Lovelace")), ("score", integer(9))],
            &[("id", integer(1))],
        ))
        .expect("update by primary key");
    assert_eq!(updated, 1);
    assert_eq!(
        connector
            .table_page(&page_request("people"))
            .expect("page after update")
            .rows
            .iter()
            .map(|row| cell_text(&row[1]))
            .collect::<Vec<_>>(),
        vec!["Ada Lovelace", "Grace", "Alan", "Edsger",]
    );

    let deleted = connector
        .delete_rows(&delete(
            "people",
            &[&[("id", integer(2))], &[("id", integer(3))]],
        ))
        .expect("delete two rows by primary key");
    assert_eq!(deleted, 2, "the count is what the engine really removed");
    let names: Vec<String> = connector
        .table_page(&page_request("people"))
        .expect("page after delete")
        .rows
        .iter()
        .map(|row| cell_text(&row[1]))
        .collect();
    assert_eq!(names, vec!["Ada Lovelace", "Edsger"]);

    cleanup(&path);
}

#[test]
fn a_key_that_names_nothing_writes_nothing_and_reports_zero() {
    let path = temp_db_path("missing-key");
    seed(&path);
    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    // A stale grid: the row it showed is already gone. Not an error — the caller
    // gets the count and reloads.
    assert_eq!(
        connector
            .update_row(&update(
                "people",
                &[("name", text("ghost"))],
                &[("id", integer(404))],
            ))
            .expect("update of an absent row is not a failure"),
        0
    );
    assert_eq!(
        connector
            .delete_rows(&delete("people", &[&[("id", integer(404))]]))
            .expect("delete of an absent row is not a failure"),
        0
    );
    assert_eq!(
        connector
            .table_page(&page_request("people"))
            .expect("page after the no-op writes")
            .total_rows,
        3
    );

    cleanup(&path);
}

#[test]
fn a_keyless_table_is_written_through_the_whole_row_and_only_when_unique() {
    let path = temp_db_path("keyless");
    seed(&path);
    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    // Two rows are identical in every column, so the grid cannot tell them
    // apart and a write anchored on that row would hit both.
    let duplicate_row: &[(&str, EditValue)] = &[
        ("label", text("dup")),
        ("value", integer(2)),
        ("note", EditValue::Null),
    ];
    let message = connector
        .update_row(&update(
            "readings",
            &[("note", text("rewritten"))],
            duplicate_row,
        ))
        .expect_err("a keyless anchor matching two rows must be refused")
        .to_string();
    assert!(message.contains("more than one row"), "{message}");

    // The same failure shape for a delete, and nothing was deleted.
    let ambiguous_delete = connector
        .delete_rows(&delete("readings", &[duplicate_row]))
        .expect_err("ambiguous delete must be refused")
        .to_string();
    assert!(
        ambiguous_delete.contains("more than one row"),
        "{ambiguous_delete}"
    );
    assert_eq!(
        connector
            .table_page(&page_request("readings"))
            .expect("page after refused writes")
            .total_rows,
        5
    );

    // A whole row that is unique is writable, and its NULL cell is nameable
    // because the anchor compares with `IS`.
    let unique_row: &[(&str, EditValue)] = &[
        ("label", text("unique")),
        ("value", integer(3)),
        ("note", EditValue::Null),
    ];
    let updated = connector
        .update_row(&update(
            "readings",
            &[("note", text("written"))],
            unique_row,
        ))
        .expect("a keyless anchor that holds NULL names its row");
    assert_eq!(updated, 1);

    // The write reached exactly that row: the identical pair is untouched.
    let page = connector
        .table_page(&page_request("readings"))
        .expect("page after the keyless update");
    let written = page
        .rows
        .iter()
        .filter(|row| row[2] == TableCell::Text("written".to_string()))
        .count();
    assert_eq!(written, 1, "only the unique row took the write: {page:?}");

    // The row is now spelled by its current values, which is what a reloaded grid
    // would send. Anchoring on the pre-update values instead matches nothing, and
    // says so with a count rather than deleting whatever happens to be there.
    assert_eq!(
        connector
            .delete_rows(&delete("readings", &[unique_row]))
            .expect("delete against the stale anchor"),
        0
    );
    let written_row: &[(&str, EditValue)] = &[
        ("label", text("unique")),
        ("value", integer(3)),
        ("note", text("written")),
    ];
    assert_eq!(
        connector
            .delete_rows(&delete("readings", &[written_row]))
            .expect("delete the unique row"),
        1
    );

    // The identical pair is still not nameable, so it survives: without a key
    // there is no way to say which of the two is meant, and deleting both because
    // they look alike is exactly what a keyed anchor prevents.
    assert_eq!(
        connector
            .table_page(&page_request("readings"))
            .expect("page after the keyless writes")
            .total_rows,
        4
    );

    cleanup(&path);
}

#[test]
fn an_unanchored_write_is_refused_before_the_engine_sees_it() {
    let path = temp_db_path("unanchored");
    seed(&path);
    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    // A keyless table needs every column, so an anchor missing one is not a row.
    let short = connector
        .update_row(&update(
            "readings",
            &[("note", text("x"))],
            &[("label", text("same"))],
        ))
        .expect_err("a partial anchor cannot identify a row")
        .to_string();
    assert!(short.contains("not anchored to column"), "{short}");

    let ghost = connector
        .update_row(&update(
            "people",
            &[("name", text("x"))],
            &[("id", integer(1)), ("ghost", text("Ada"))],
        ))
        .expect_err("a column the table does not have cannot anchor")
        .to_string();
    assert!(ghost.contains("does not identify a row"), "{ghost}");

    assert_eq!(
        connector
            .update_row(&update(
                "people",
                &[("name", text("x"))],
                &[("id", integer(1)), ("name", text("Nope"))],
            ))
            .expect("a guarded write that matches nothing is 0 rows, not an error"),
        0
    );
    assert_eq!(
        connector
            .update_row(&update(
                "people",
                &[("name", text("x"))],
                &[("id", integer(1)), ("name", text("Ada"))],
            ))
            .expect("the guard with the real previous value lands"),
        1
    );

    // An empty selection deletes nothing at all rather than everything.
    assert!(
        connector.delete_rows(&delete("people", &[])).is_err(),
        "a delete with no named row is refused"
    );

    // A write with no values is refused too: an all-empty new row inserts
    // nothing, and an all-empty edit changes nothing.
    assert!(
        connector
            .insert_row(&InsertRowRequest {
                table: "people".to_string(),
                values: BTreeMap::new(),
            })
            .is_err()
    );
    assert!(
        connector
            .update_row(&update("people", &[], &[("id", integer(1))]))
            .is_err()
    );
    assert_eq!(
        connector
            .table_page(&page_request("people"))
            .expect("page after refused writes")
            .total_rows,
        3,
        "not one refused request changed a row"
    );

    cleanup(&path);
}

#[test]
fn a_view_is_refused_for_every_write() {
    let path = temp_db_path("view");
    seed(&path);
    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    for message in [
        connector
            .insert_row(&InsertRowRequest {
                table: "people_view".to_string(),
                values: values(&[("name", text("nope"))]),
            })
            .expect_err("insert into a view")
            .to_string(),
        connector
            .update_row(&update(
                "people_view",
                &[("name", text("nope"))],
                &[("id", integer(1))],
            ))
            .expect_err("update a view")
            .to_string(),
        connector
            .delete_rows(&delete("people_view", &[&[("id", integer(1))]]))
            .expect_err("delete from a view")
            .to_string(),
    ] {
        assert!(message.contains("views are read-only"), "{message}");
    }

    // An object that is not in the catalog at all is refused the same way, not
    // passed to the engine as SQL.
    let missing = connector
        .insert_row(&InsertRowRequest {
            table: "no_such_table".to_string(),
            values: values(&[("name", text("nope"))]),
        })
        .expect_err("insert into a table that does not exist")
        .to_string();
    assert!(missing.contains("is not a table or a view"), "{missing}");

    cleanup(&path);
}

#[test]
fn constraint_violations_reach_the_caller_in_the_engine_own_words() {
    let path = temp_db_path("violations");
    seed(&path);
    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    let duplicate = connector
        .insert_row(&InsertRowRequest {
            table: "people".to_string(),
            values: values(&[("name", text("Ada"))]),
        })
        .expect_err("the unique name is already taken");
    assert!(
        matches!(duplicate, kestrel_lib::db::ConnectorError::Sqlite(_)),
        "the driver's own error type travels, not a rewritten one"
    );
    assert!(
        duplicate
            .to_string()
            .contains("UNIQUE constraint failed: people.name"),
        "{duplicate}"
    );

    // The key itself: a new row may name its own `id`, so inserting one that is
    // already taken has to reach the engine as a duplicate key and not be
    // silently reassigned by the autoincrement.
    let duplicate_key = connector
        .insert_row(&InsertRowRequest {
            table: "people".to_string(),
            values: values(&[("id", integer(1)), ("name", text("Turing"))]),
        })
        .expect_err("id 1 is already taken")
        .to_string();
    assert!(
        duplicate_key.contains("UNIQUE constraint failed: people.id"),
        "{duplicate_key}"
    );

    let not_null = connector
        .insert_row(&InsertRowRequest {
            table: "people".to_string(),
            values: values(&[("name", EditValue::Null)]),
        })
        .expect_err("name is NOT NULL");
    assert!(
        not_null
            .to_string()
            .contains("NOT NULL constraint failed: people.name"),
        "{not_null}"
    );

    // A value the column cannot hold is refused by the parse rule before any
    // statement is built, and the message names the column and the text.
    let wrong_type = connector
        .update_row(&update(
            "people",
            &[("quota", text("not a number"))],
            &[("id", integer(1))],
        ))
        .expect_err("quota is an INTEGER")
        .to_string();
    assert!(wrong_type.contains("'quota'"), "{wrong_type}");
    assert!(wrong_type.contains("an integer"), "{wrong_type}");

    // A column the request does not know is refused too, rather than quoted
    // into a statement that would fail with a driver message.
    let unknown = connector
        .insert_row(&InsertRowRequest {
            table: "people".to_string(),
            values: values(&[("nope", text("x"))]),
        })
        .expect_err("'nope' is not a column")
        .to_string();
    assert!(
        unknown.contains("'nope' is not a column of 'people'"),
        "{unknown}"
    );

    // A binary cell has no text to write back, and says so instead of failing
    // as an unknown variant at the IPC boundary.
    let blob = connector
        .insert_row(&InsertRowRequest {
            table: "people".to_string(),
            values: values(&[("name", EditValue::Blob { byte_length: 12 })]),
        })
        .expect_err("a blob cannot be written back")
        .to_string();
    assert!(blob.contains("12 bytes"), "{blob}");

    assert_eq!(
        connector
            .table_page(&page_request("people"))
            .expect("page after refused writes")
            .total_rows,
        3
    );

    cleanup(&path);
}

#[test]
fn identifiers_are_quoted_so_a_hostile_name_stays_data() {
    let path = temp_db_path("quoting");
    seed(&path);
    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    let inserted = connector
        .insert_row(&InsertRowRequest {
            table: "odd\"table".to_string(),
            values: values(&[("odd\"name", text("second value"))]),
        })
        .expect("insert through embedded quotes");
    assert_eq!(inserted, 1);
    let updated = connector
        .update_row(&update(
            "odd\"table",
            &[("odd\"name", text("renamed"))],
            &[("odd\"id", integer(1))],
        ))
        .expect("update through embedded quotes");
    assert_eq!(updated, 1);
    let deleted = connector
        .delete_rows(&delete("odd\"table", &[&[("odd\"id", integer(1))]]))
        .expect("delete through embedded quotes");
    assert_eq!(deleted, 1);

    // The name is still one table, and the injected DDL never ran.
    assert!(
        connector
            .list_objects()
            .expect("list objects")
            .contains(&"odd\"table".to_string())
    );

    cleanup(&path);
}

#[test]
fn a_non_finite_real_survives_the_wire_and_stays_a_real() {
    let path = temp_db_path("non-finite");
    seed(&path);
    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    // What the grid sends for a value the user typed is text; what it sends for
    // a cell the engine reported as a non-finite real is a real whose spelling is
    // that same token. Both must cross the boundary unchanged, and it is the
    // column's declared type that decides the engine-side type.
    let typed = InsertRowRequest {
        table: "readings".to_string(),
        values: values(&[
            ("label", text("inf")),
            ("value", text("Infinity")),
            ("note", EditValue::Real(f64::NEG_INFINITY)),
        ]),
    };
    let json = serde_json::to_string(&typed).expect("insert request serializes");
    assert!(json.contains(r#""value":"Infinity""#), "{json}");
    assert!(json.contains(r#""value":"-Infinity""#), "{json}");
    let decoded: InsertRowRequest = serde_json::from_str(&json).expect("insert request parses");
    assert_eq!(decoded, typed, "the wire shape is lossless both ways");
    match &decoded.values["note"] {
        EditValue::Real(value) => assert!(value.is_infinite() && value.is_sign_negative()),
        other => panic!("a reported real keeps its tag, got {other:?}"),
    }

    assert_eq!(
        connector
            .insert_row(&decoded)
            .expect("store non-finite reals"),
        1
    );
    let page = connector
        .table_page(&page_request("readings"))
        .expect("page with the non-finite reals");
    let stored = page
        .rows
        .iter()
        .find(|row| row[0] == TableCell::Text("inf".to_string()))
        .expect("the row holding the non-finite reals");
    match &stored[1] {
        TableCell::Real(value) => assert!(
            value.is_infinite() && value.is_sign_positive(),
            "the typed token is read as the column's own type: {stored:?}"
        ),
        other => panic!("the column is REAL, so the value comes back as a real: {other:?}"),
    }

    cleanup(&path);
}

#[test]
fn the_command_path_reports_the_engine_message_verbatim() {
    let path = temp_db_path("command");
    seed(&path);
    let entry = entry(&path);

    // `run_*` is what the Tauri command runs, so the string the webview shows is
    // the one asserted here: the engine's own words behind the engine label.
    let violation = run_insert_row(
        &entry,
        &InsertRowRequest {
            table: "people".to_string(),
            values: values(&[("name", text("Ada"))]),
        },
    )
    .expect_err("the unique name is already taken");
    assert!(
        violation.starts_with("sqlite: "),
        "the engine label is the only prefix: {violation}"
    );
    assert!(
        violation.contains("UNIQUE constraint failed: people.name"),
        "{violation}"
    );

    let view = run_update_row(
        &entry,
        &update(
            "people_view",
            &[("name", text("nope"))],
            &[("id", integer(1))],
        ),
    )
    .expect_err("a view is read-only");
    assert!(view.contains("views are read-only"), "{view}");

    let deleted = run_delete_rows(&entry, &delete("people", &[&[("id", integer(1))]]))
        .expect("delete through the command path");
    assert_eq!(deleted, 1);
    let remaining = Connection::open(&path)
        .expect("reopen for the final count")
        .query_row("SELECT COUNT(*) FROM people", [], |row| {
            row.get::<_, i64>(0)
        })
        .expect("count rows");
    assert_eq!(remaining, 2);

    cleanup(&path);
}

#[test]
fn a_cell_the_grid_reports_and_a_value_a_write_carries_are_the_same_json() {
    // The grid reports a value and a write carries it back, so the two shapes have
    // to be one. Pinned across the whole enum: each side round-trips on its own
    // today, and that is exactly how they could drift apart while both stay green.
    for (cell, value) in [
        (TableCell::Null, EditValue::Null),
        (TableCell::Integer(-7), EditValue::Integer(-7)),
        (
            TableCell::Integer(9_007_199_254_740_993),
            EditValue::Integer(9_007_199_254_740_993),
        ),
        (TableCell::Real(0.1), EditValue::Real(0.1)),
        (TableCell::Real(-0.0), EditValue::Real(-0.0)),
        (
            TableCell::Real(f64::INFINITY),
            EditValue::Real(f64::INFINITY),
        ),
        (
            TableCell::Real(f64::NEG_INFINITY),
            EditValue::Real(f64::NEG_INFINITY),
        ),
        (
            TableCell::Text("42".to_string()),
            EditValue::Text("42".to_string()),
        ),
        (
            TableCell::Text(String::new()),
            EditValue::Text(String::new()),
        ),
        (
            TableCell::Blob { byte_length: 12 },
            EditValue::Blob { byte_length: 12 },
        ),
    ] {
        let json = serde_json::to_string(&value).expect("the write value serializes");
        assert_eq!(
            serde_json::to_string(&cell).expect("the cell serializes"),
            json,
            "the grid spells {cell:?} the way a write carries it"
        );
        assert_eq!(
            serde_json::from_str::<EditValue>(&json).expect("a write takes it back"),
            value
        );
        assert_eq!(
            serde_json::from_str::<TableCell>(&json).expect("the grid reads it back"),
            cell
        );
    }

    // `NaN` never equals itself, so only its spelling can be compared.
    let nan = serde_json::to_string(&EditValue::Real(f64::NAN)).expect("serializes");
    assert_eq!(nan, r#"{"type":"real","value":"NaN"}"#);
    assert_eq!(
        serde_json::to_string(&TableCell::Real(f64::NAN)).expect("serializes"),
        nan
    );
    match serde_json::from_str::<EditValue>(&nan).expect("NaN parses") {
        EditValue::Real(value) => assert!(value.is_nan(), "{nan}"),
        other => panic!("NaN keeps its real tag, got {other:?}"),
    }
}

#[test]
fn a_write_waits_on_the_database_lock_without_blocking_the_command() {
    let path = temp_db_path("locking");
    let lock = Connection::open(&path).expect("open database");
    lock.execute_batch(
        "CREATE TABLE people (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
         INSERT INTO people(id, name) VALUES (1, 'Ada');
         BEGIN EXCLUSIVE;",
    )
    .expect("seed and lock database");

    // A thread releases the lock while the command is in flight, so the test
    // never hangs and the write's wait on the lock is the real one.
    let releaser = thread::spawn(move || {
        thread::sleep(Duration::from_millis(500));
        lock.execute_batch("COMMIT")
            .expect("release exclusive database lock");
    });

    let request = InsertRowRequest {
        table: "people".to_string(),
        values: values(&[("name", text("blocked"))]),
    };
    let mut future = pin!(write::insert_row(entry(&path), request));
    let waker = Waker::noop();
    let mut context = Context::from_waker(waker);
    let started = Instant::now();
    let first_poll = future.as_mut().poll(&mut context);
    let elapsed = started.elapsed();

    // Wait for the lock holder even when the implementation regresses, so a
    // failing assertion does not leave a worker or file lock behind.
    releaser.join().expect("lock releaser thread");

    assert!(
        matches!(first_poll, Poll::Pending),
        "the command must await its blocking task instead of completing on the polling executor"
    );
    assert!(
        elapsed < Duration::from_millis(250),
        "first poll took {elapsed:?}; expected it to yield well before the 500ms DB lock"
    );

    let affected = tauri::async_runtime::block_on(future).expect("insert task should complete");
    assert_eq!(affected, 1);

    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("reconnect");
    let page = connector
        .table_page(&page_request("people"))
        .expect("page after the locked insert");
    assert_eq!(page.total_rows, 2);

    cleanup(&path);
}

#[test]
fn a_composite_key_writes_the_row_it_names_and_not_its_mirror() {
    let path = temp_db_path("composite-key");
    let seed = Connection::open(&path).expect("open database");
    seed.execute_batch(
        "CREATE TABLE pairs (
             a INTEGER NOT NULL,
             b INTEGER NOT NULL,
             note TEXT NOT NULL,
             PRIMARY KEY (a, b)
         );
         INSERT INTO pairs(a, b, note) VALUES (1, 2, 'first'), (2, 1, 'second');",
    )
    .expect("seed a composite key");
    drop(seed);

    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    // The anchor is a map of column names to values, so nothing in the request
    // says which value belongs to which column. Pairing them the wrong way round
    // writes to (1, 2) instead of (2, 1) and still reports one affected row,
    // which is why this reads the rows back instead of trusting the count.
    assert_eq!(
        connector
            .update_row(&update(
                "pairs",
                &[("note", text("written"))],
                &[("a", integer(2)), ("b", integer(1))],
            ))
            .expect("update through a composite key"),
        1
    );
    assert_eq!(
        pair_notes(&mut *connector),
        vec!["first", "written"],
        "only the (2, 1) row took the write"
    );

    assert_eq!(
        connector
            .delete_rows(&delete("pairs", &[&[("a", integer(1)), ("b", integer(2))]]))
            .expect("delete through a composite key"),
        1
    );
    assert_eq!(
        pair_notes(&mut *connector),
        vec!["written"],
        "the mirror row is the one that survived: it was never the row named"
    );

    cleanup(&path);
}

/// The `note` of every `pairs` row, in `(a, b)` order.
fn pair_notes(connector: &mut dyn Connector) -> Vec<String> {
    connector
        .execute("SELECT note FROM pairs ORDER BY a, b")
        .expect("read the pairs rows")
        .rows
        .iter()
        .map(|row| match &row[0] {
            Cell::Text(value) => value.clone(),
            other => panic!("note is TEXT, got {other:?}"),
        })
        .collect()
}

#[test]
fn a_delete_refused_on_the_first_row_leaves_every_parent_in_place() {
    a_refused_parent_delete_rolls_back(temp_db_path("refused-first"), 1);
}

#[test]
fn a_delete_refused_on_a_middle_row_leaves_every_parent_in_place() {
    a_refused_parent_delete_rolls_back(temp_db_path("refused-middle"), 2);
}

#[test]
fn a_delete_refused_on_the_last_row_leaves_every_parent_in_place() {
    a_refused_parent_delete_rolls_back(temp_db_path("refused-last"), 3);
}

/// Seed `parents`/`children` with one child row pointing at `blocked_parent`,
/// try deleting all three parents, and assert the whole delete bounced: the
/// engine's own reason, the all-or-nothing message, and every parent still in
/// the table with its content — not just a count.
fn a_refused_parent_delete_rolls_back(path: PathBuf, blocked_parent: i64) {
    let seed = Connection::open(&path).expect("open database");
    seed.execute_batch(&format!(
        "CREATE TABLE parents (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
         CREATE TABLE children (id INTEGER PRIMARY KEY, parent_id INTEGER NOT NULL
             REFERENCES parents(id));
         INSERT INTO parents(id, name) VALUES (1, 'p1'), (2, 'p2'), (3, 'p3');
         INSERT INTO children(id, parent_id) VALUES (12, {blocked_parent});"
    ))
    .expect("seed parents and children");
    drop(seed);

    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");
    let message = connector
        .delete_rows(&delete(
            "parents",
            &[
                &[("id", integer(1))],
                &[("id", integer(2))],
                &[("id", integer(3))],
            ],
        ))
        .expect_err("a child row blocks the delete of its parent")
        .to_string();
    assert!(
        message.contains("FOREIGN KEY constraint failed"),
        "the engine's own reason, not a rewritten one: {message}"
    );
    assert!(
        message.contains("no row was deleted"),
        "all or nothing, wherever the refusal lands: {message}"
    );
    assert!(
        !message.contains("already deleted"),
        "the row-by-row contract is gone: {message}"
    );

    let parents = connector
        .execute("SELECT id, name FROM parents ORDER BY id")
        .expect("read every parent back")
        .rows;
    assert_eq!(
        parents,
        vec![
            vec![Cell::Integer(1), Cell::Text("p1".to_string())],
            vec![Cell::Integer(2), Cell::Text("p2".to_string())],
            vec![Cell::Integer(3), Cell::Text("p3".to_string())],
        ],
        "the whole delete rolled back, refused row {blocked_parent} included"
    );

    cleanup(&path);
}

#[test]
fn a_delete_refused_on_a_keyless_parent_rolls_the_whole_table_back() {
    let path = temp_db_path("refused-keyless");
    let seed = Connection::open(&path).expect("open database");
    seed.execute_batch(
        "CREATE TABLE keyless_parents (label TEXT NOT NULL UNIQUE, note TEXT);
         CREATE TABLE keyless_children (
             id INTEGER PRIMARY KEY,
             parent_label TEXT NOT NULL REFERENCES keyless_parents(label)
         );
         INSERT INTO keyless_parents(label, note) VALUES
             ('p1', 'n1'),
             ('p2', 'n2'),
             ('p3', 'n3');
         INSERT INTO keyless_children(id, parent_label) VALUES (1, 'p2');",
    )
    .expect("seed keyless parents and children");
    drop(seed);

    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    let message = connector
        .delete_rows(&delete(
            "keyless_parents",
            &[
                &[("label", text("p1")), ("note", text("n1"))],
                &[("label", text("p2")), ("note", text("n2"))],
                &[("label", text("p3")), ("note", text("n3"))],
            ],
        ))
        .expect_err("a child row blocks the delete of its keyless parent")
        .to_string();
    assert!(
        message.contains("FOREIGN KEY constraint failed"),
        "the engine's own reason: {message}"
    );
    assert!(
        message.contains("no row was deleted"),
        "all or nothing, keyless included: {message}"
    );

    let parents = connector
        .execute("SELECT label, note FROM keyless_parents ORDER BY label")
        .expect("read every keyless parent back")
        .rows;
    assert_eq!(
        parents,
        vec![
            vec![Cell::Text("p1".to_string()), Cell::Text("n1".to_string())],
            vec![Cell::Text("p2".to_string()), Cell::Text("n2".to_string())],
            vec![Cell::Text("p3".to_string()), Cell::Text("n3".to_string())],
        ],
        "the whole keyless delete rolled back, content and all"
    );

    assert_eq!(
        connector
            .delete_rows(&delete(
                "keyless_parents",
                &[
                    &[("label", text("p1")), ("note", text("n1"))],
                    &[("label", text("p3")), ("note", text("n3"))],
                ],
            ))
            .expect("delete the two unreferenced keyless rows"),
        2
    );

    cleanup(&path);
}

#[test]
fn a_null_written_to_a_nullable_column_lands_as_null() {
    let path = temp_db_path("explicit-null");
    seed(&path);
    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    assert_eq!(
        connector
            .insert_row(&InsertRowRequest {
                table: "people".to_string(),
                values: values(&[("name", text("Nullrow")), ("score", EditValue::Null)]),
            })
            .expect("insert a row whose nullable column is NULL"),
        1
    );

    assert_eq!(
        connector
            .update_row(&update(
                "people",
                &[("score", EditValue::Null)],
                &[("id", integer(1)), ("score", EditValue::Real(1.5))],
            ))
            .expect("write NULL over a stored value"),
        1
    );

    let page = connector
        .table_page(&page_request("people"))
        .expect("page after the NULL writes");
    let by_name = |name: &str| {
        page.rows
            .iter()
            .find(|row| row[1] == TableCell::Text(name.to_string()))
            .unwrap_or_else(|| panic!("the row named {name}: {page:?}"))
            .clone()
    };
    assert_eq!(
        by_name("Nullrow")[2],
        TableCell::Null,
        "an inserted NULL is a NULL, never an empty string"
    );
    assert_eq!(
        by_name("Ada")[2],
        TableCell::Null,
        "the updated NULL is a NULL, never an empty string"
    );

    cleanup(&path);
}

#[test]
fn a_write_to_an_opaque_column_is_refused_by_the_parse_rule() {
    let path = temp_db_path("opaque-write");
    seed(&path);
    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect by factory");

    let on_update = connector
        .update_row(&update(
            "people",
            &[("payload", text("plain text"))],
            &[("id", integer(1))],
        ))
        .expect_err("a BLOB column cannot be written")
        .to_string();
    assert!(on_update.contains("'payload'"), "{on_update}");
    assert!(on_update.contains("binary/spatial column"), "{on_update}");

    let on_insert = connector
        .insert_row(&InsertRowRequest {
            table: "people".to_string(),
            values: values(&[("name", text("Blobby")), ("payload", text("plain text"))]),
        })
        .expect_err("a BLOB column cannot be written")
        .to_string();
    assert!(on_insert.contains("'payload'"), "{on_insert}");
    assert!(on_insert.contains("binary/spatial column"), "{on_insert}");

    assert_eq!(
        connector
            .table_page(&page_request("people"))
            .expect("page after the refused writes")
            .total_rows,
        3
    );

    cleanup(&path);
}

#[test]
fn the_catalog_marks_a_blob_column_unsendable_not_the_cell_value() {
    let path = temp_db_path("opaque-projection");
    seed(&path);
    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    let tree = connector.schema().expect("introspect the schema");
    let people = tree
        .objects
        .iter()
        .find(|object| object.name == "people")
        .expect("the people table");
    let payload = people
        .columns
        .iter()
        .find(|column| column.name == "payload")
        .expect("the payload column");
    assert!(
        payload.binary,
        "the catalog projection marks the BLOB column non-editable: {payload:?}"
    );
    assert_eq!(payload.data_type, "BLOB");
    let score = people
        .columns
        .iter()
        .find(|column| column.name == "score")
        .expect("the score column");
    assert!(!score.binary, "a REAL column stays editable: {score:?}");

    cleanup(&path);
}

/// The grid refuses to build an anchor on an opaque column, so this pins the
/// backend's own guard: a request carrying one anyway is refused with the column
/// and the type the engine reported, never with a generic phrase.
#[test]
fn an_opaque_column_cannot_help_naming_a_row() {
    let path = temp_db_path("opaque-anchor");
    seed(&path);
    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect by factory");

    let message = connector
        .update_row(&update(
            "people",
            &[("name", text("Renamed"))],
            &[("id", integer(1)), ("payload", text("looks like text"))],
        ))
        .expect_err("a BLOB in the anchor cannot name a row")
        .to_string();
    assert!(message.contains("'payload'"), "{message}");
    assert!(
        message.contains("BLOB"),
        "the type is named, not just the column: {message}"
    );
    assert!(message.contains("cannot identify a row"), "{message}");

    assert_eq!(
        connector
            .table_page(&page_request("people"))
            .expect("page after the refused write")
            .total_rows,
        3
    );

    cleanup(&path);
}

#[test]
fn a_null_written_to_a_not_null_column_keeps_the_engine_message() {
    let path = temp_db_path("null-not-null");
    seed(&path);
    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    let message = connector
        .update_row(&update(
            "people",
            &[("name", EditValue::Null)],
            &[("id", integer(1)), ("name", text("Ada"))],
        ))
        .expect_err("name is NOT NULL, so the NULL is refused by the engine")
        .to_string();
    assert!(
        message.contains("NOT NULL constraint failed: people.name"),
        "the engine's own words, not a silent conversion: {message}"
    );

    let page = connector
        .table_page(&page_request("people"))
        .expect("page after the refused NULL");
    let ada = page
        .rows
        .iter()
        .find(|row| row[1] == TableCell::Text("Ada".to_string()))
        .expect("the row is still there");
    assert_eq!(
        cell_text(&ada[1]),
        "Ada",
        "the stored value was not replaced by NULL or by an empty string"
    );

    cleanup(&path);
}

/// The uniqueness proof reads inside the delete's own transaction; that is what
/// makes a later anchor matching two rows undo the earlier anchor's delete.
#[test]
fn a_delete_whose_later_anchor_is_not_unique_rolls_the_earlier_ones_back() {
    let path = temp_db_path("keyless-ambiguous-delete");
    seed(&path);
    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    let message = connector
        .delete_rows(&delete(
            "readings",
            &[
                &[
                    ("label", text("unique")),
                    ("value", integer(3)),
                    ("note", EditValue::Null),
                ],
                &[
                    ("label", text("dup")),
                    ("value", integer(2)),
                    ("note", EditValue::Null),
                ],
            ],
        ))
        .expect_err("the second anchor matches two rows, so the whole delete is refused")
        .to_string();
    assert!(message.contains("no row was deleted"), "{message}");
    assert!(message.contains("more than one row"), "{message}");

    let page = connector
        .table_page(&page_request("readings"))
        .expect("page after the refused delete");
    assert_eq!(
        page.total_rows, 5,
        "the first anchor's row was rolled back with the second anchor's refusal"
    );

    cleanup(&path);
}
