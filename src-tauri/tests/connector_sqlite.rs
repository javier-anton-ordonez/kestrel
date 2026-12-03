//! Integration tests for the SQLite connector, driven exclusively through the
//! public entry point `kestrel_lib::db::connect` — the same path the app and
//! the `spike_connectors` example use (KES-2 criterion: "Conectar a SQLite
//! (archivo local)" + "Listar tablas" through the shared `Connector` trait).
//!
//! No external services required: SQLite is embedded (`rusqlite` bundled).

use std::path::{Path, PathBuf};

use kestrel_lib::db::{
    Cell, ColumnFilter, ConnectionConfig, ConnectorError, FilterOperator, TablePageRequest, connect,
};

/// A throwaway SQLite file under the system temp dir.
fn temp_db_path(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kestrel-it-sqlite-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("spike.db");
    let _ = std::fs::remove_file(&path);
    path
}

fn cleanup(path: &Path) {
    std::fs::remove_dir_all(path.parent().expect("temp dir")).ok();
}

#[test]
fn connect_factory_lists_tables_executes_and_reports_metadata() {
    let path = temp_db_path("roundtrip");
    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    // Fresh file: no user tables yet.
    assert!(
        connector.list_objects().expect("list objects").is_empty(),
        "fresh DB must have no user tables"
    );

    // DDL through the trait.
    connector
        .execute("CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")
        .expect("create customers");
    connector
        .execute("CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INTEGER NOT NULL)")
        .expect("create orders");

    // DML through the trait reports affected rows.
    let inserted = connector
        .execute("INSERT INTO customers (name) VALUES ('Ada'), ('Grace')")
        .expect("insert");
    assert_eq!(inserted.affected_rows, 2);

    // list_objects: only user tables, sorted, no sqlite_% internals.
    assert_eq!(
        connector.list_objects().expect("list tables"),
        vec!["customers".to_string(), "orders".to_string()]
    );

    // Metadata from the live connection.
    let meta = connector.metadata().expect("metadata");
    assert_eq!(meta.engine, "sqlite");
    assert!(meta.version.is_some(), "sqlite version must be reported");
    assert_eq!(meta.object_count, 2);
    assert!(meta.database.is_some());

    // SELECT through the trait with typed cells.
    let result = connector
        .execute("SELECT id, name FROM customers ORDER BY id")
        .expect("select");
    assert_eq!(result.columns, vec!["id".to_string(), "name".to_string()]);
    assert_eq!(
        result.affected_rows, 0,
        "read-only query reports 0 affected rows"
    );
    assert_eq!(
        result.rows,
        vec![
            vec![Cell::Integer(1), Cell::Text("Ada".to_string())],
            vec![Cell::Integer(2), Cell::Text("Grace".to_string())],
        ]
    );

    cleanup(&path);
}

#[test]
fn typed_cells_null_real_and_blob_survive_round_trip() {
    let path = temp_db_path("cells");
    let mut connector = connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect");

    connector
        .execute("CREATE TABLE typed (id INTEGER, t TEXT, f REAL, b BLOB, n TEXT)")
        .expect("create");
    connector
        .execute("INSERT INTO typed VALUES (1, 'x', 1.5, x'00FF', NULL)")
        .expect("insert");

    let result = connector
        .execute("SELECT id, t, f, b, n FROM typed")
        .expect("select");
    assert_eq!(result.rows.len(), 1);
    assert_eq!(
        result.rows[0],
        vec![
            Cell::Integer(1),
            Cell::Text("x".to_string()),
            Cell::Real(1.5),
            Cell::Blob(vec![0x00, 0xFF]),
            Cell::Null,
        ]
    );

    cleanup(&path);
}

#[test]
fn dml_affected_rows_update_delete_and_noop() {
    let path = temp_db_path("dml");
    let mut connector = connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect");
    connector
        .execute("CREATE TABLE t (id INTEGER PRIMARY KEY, v TEXT)")
        .expect("create");
    connector
        .execute("INSERT INTO t (v) VALUES ('a'), ('b'), ('c')")
        .expect("insert");

    let updated = connector
        .execute("UPDATE t SET v = 'x' WHERE id <= 2")
        .expect("update");
    assert_eq!(updated.affected_rows, 2);

    let deleted = connector
        .execute("DELETE FROM t WHERE id = 3")
        .expect("delete");
    assert_eq!(deleted.affected_rows, 1);

    let noop = connector
        .execute("DELETE FROM t WHERE id = 99")
        .expect("delete noop");
    assert_eq!(noop.affected_rows, 0, "no-op DML reports 0 affected rows");

    let count = connector.execute("SELECT COUNT(*) FROM t").expect("count");
    assert_eq!(count.rows, vec![vec![Cell::Integer(2)]]);

    cleanup(&path);
}

#[test]
fn sql_errors_are_surfaced_through_connector_error() {
    let path = temp_db_path("errors");
    let mut connector = connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect");
    connector
        .execute("CREATE TABLE u (id INTEGER PRIMARY KEY, v TEXT UNIQUE)")
        .expect("create");
    connector
        .execute("INSERT INTO u (v) VALUES ('one')")
        .expect("insert");

    // Syntax error / unknown table -> ConnectorError::Sqlite (no panic).
    let bad_sql = connector.execute("SELEC nope FROM missing_table");
    assert!(
        matches!(bad_sql, Err(ConnectorError::Sqlite(_))),
        "bad SQL must surface as Sqlite error, got {bad_sql:?}"
    );

    // Constraint violation (UNIQUE) -> ConnectorError::Sqlite.
    let dup = connector.execute("INSERT INTO u (v) VALUES ('one')");
    assert!(
        matches!(dup, Err(ConnectorError::Sqlite(_))),
        "UNIQUE violation must surface as Sqlite error, got {dup:?}"
    );

    cleanup(&path);
}

#[test]
fn memory_database_and_connector_is_send_across_threads() {
    // `:memory:` is supported, and `Box<dyn Connector>` is `Send` so the UI can
    // move it into `spawn_blocking` later (design decision in ADR-002).
    let mut connector = connect(ConnectionConfig::Sqlite {
        path: ":memory:".into(),
    })
    .expect("connect memory");

    let handle = std::thread::spawn(move || {
        connector
            .execute("CREATE TABLE t (n INTEGER)")
            .expect("create on background thread");
        connector
            .execute("INSERT INTO t VALUES (7)")
            .expect("insert");
        connector.execute("SELECT n FROM t").expect("select").rows
    });
    let rows = handle.join().expect("thread joined");
    assert_eq!(rows, vec![vec![Cell::Integer(7)]]);
}

#[test]
fn ddl_through_execute_invalidates_the_cached_table_meta() {
    let path = temp_db_path("meta-invalidation");
    let mut connector = connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect");

    connector
        .execute("CREATE TABLE items (id INTEGER PRIMARY KEY, label TEXT NOT NULL)")
        .expect("create");
    let tree = connector.schema().expect("warm the table meta cache");
    assert_eq!(tree.objects.len(), 1);

    let before = connector
        .table_page(&TablePageRequest {
            table: "items".to_string(),
            offset: 0,
            limit: 1000,
            sort: None,
            filters: vec![],
        })
        .expect("first page before the ddl");
    assert_eq!(
        before.columns,
        vec!["id".to_string(), "label".to_string()],
        "the warmed cache serves the pre-ddl shape"
    );

    connector
        .execute("ALTER TABLE items ADD COLUMN extra TEXT")
        .expect("ddl through execute");

    let after = connector
        .table_page(&TablePageRequest {
            table: "items".to_string(),
            offset: 0,
            limit: 1000,
            sort: None,
            filters: vec![ColumnFilter {
                column: "extra".to_string(),
                operator: FilterOperator::IsNull,
                value: None,
            }],
        })
        .expect("a filter on the column the ddl just added must be accepted");
    assert_eq!(
        after.columns,
        vec!["id".to_string(), "label".to_string(), "extra".to_string()],
        "the page reports the post-ddl shape"
    );

    cleanup(&path);
}
