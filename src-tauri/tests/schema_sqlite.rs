//! Integration tests for **schema introspection** on SQLite (KES-4), driven
//! exclusively through the public entry points — `db::connect` then the
//! `Connector::schema()` method — the exact path the `get_schema` Tauri
//! command runs. No external services required (SQLite is embedded).
//!
//! Mirrors `connector_sqlite.rs` (KES-2) in shape; the MySQL/MariaDB live
//! counterpart is `schema_mysql_live.rs`.

use std::path::{Path, PathBuf};

use kestrel_lib::db::{ConnectionConfig, SchemaForeignKey, SchemaObjectKind, connect};

/// A throwaway SQLite file under the system temp dir.
fn temp_db_path(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kestrel-it-schema-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir.join("schema.db")
}

fn cleanup(path: &Path) {
    std::fs::remove_dir_all(path.parent().expect("temp dir")).ok();
}

/// Seed the DB schema exactly like the acceptance criteria describe: tables
/// with PK/FK/indexes plus a view, so the tree can be walked end to end.
/// One statement per `execute` call — the connector's `execute` prepares a
/// single statement (same contract the app uses).
fn seed(path: &Path) {
    std::fs::write(path, b"").expect("touch db file");
    let mut connector = connect(ConnectionConfig::Sqlite {
        path: path.to_path_buf(),
    })
    .expect("connect");
    for stmt in [
        "CREATE TABLE customers (
             id INTEGER PRIMARY KEY,
             name TEXT NOT NULL,
             email TEXT
         )",
        "CREATE TABLE orders (
             id INTEGER PRIMARY KEY,
             customer_id INTEGER NOT NULL,
             status TEXT,
             FOREIGN KEY (customer_id) REFERENCES customers (id)
         )",
        "CREATE UNIQUE INDEX idx_customers_email ON customers (email)",
        "CREATE INDEX idx_orders_status ON orders (status)",
        "CREATE VIEW active_customers AS SELECT id, name FROM customers",
    ] {
        connector.execute(stmt).expect("seed schema");
    }
}

#[test]
fn schema_via_public_path_lists_objects_with_full_detail() {
    let path = temp_db_path("roundtrip");
    seed(&path);

    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");
    let tree = connector.schema().expect("introspect schema");

    // Database label = file path for SQLite.
    assert_eq!(tree.database, path.display().to_string());

    // Tables + views, sorted, no sqlite_% internals.
    let names: Vec<&str> = tree.objects.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, vec!["active_customers", "customers", "orders"]);

    let customers = tree
        .objects
        .iter()
        .find(|o| o.name == "customers")
        .expect("customers");
    assert_eq!(customers.kind, SchemaObjectKind::Table);
    assert_eq!(customers.columns.len(), 3);
    // PK member is reported non-nullable; nullable columns stay nullable.
    assert!(!customers.columns[0].nullable);
    assert!(!customers.columns[1].nullable);
    assert!(customers.columns[2].nullable);
    assert_eq!(customers.primary_key, vec!["id".to_string()]);
    assert_eq!(customers.indexes.len(), 1);
    assert_eq!(customers.indexes[0].name, "idx_customers_email");
    assert!(customers.indexes[0].unique);

    let orders = tree
        .objects
        .iter()
        .find(|o| o.name == "orders")
        .expect("orders");
    assert_eq!(
        orders.foreign_keys,
        vec![SchemaForeignKey {
            name: None,
            column: "customer_id".to_string(),
            referenced_table: "customers".to_string(),
            referenced_column: "id".to_string(),
        }]
    );

    let view = tree
        .objects
        .iter()
        .find(|o| o.name == "active_customers")
        .expect("view");
    assert_eq!(view.kind, SchemaObjectKind::View);
    assert_eq!(view.columns.len(), 2);
    assert!(view.primary_key.is_empty());
    assert!(view.foreign_keys.is_empty());
    assert!(view.indexes.is_empty());

    cleanup(&path);
}

#[test]
fn schema_reflects_manual_changes_after_ddl() {
    let path = temp_db_path("refresh");
    seed(&path);
    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    // Acceptance #3 ("refrescar tras cambios"): alter the schema through the
    // connector, re-introspect, and see the new table appear.
    connector
        .execute("CREATE TABLE new_items (id INTEGER PRIMARY KEY, label TEXT)")
        .expect("create table");
    let after = connector.schema().expect("re-introspect");
    let names: Vec<&str> = after.objects.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["active_customers", "customers", "new_items", "orders"]
    );

    cleanup(&path);
}
