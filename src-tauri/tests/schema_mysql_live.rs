//! Live regression tests for **schema introspection** on MySQL/MariaDB
//! (KES-4): the `information_schema` queries, PK/FK/index grouping and the
//! view flag, exercised through the public `Connector::schema()` path.
//!
//! They are `#[ignore]`d and opt-in — `cargo test` reports them as ignored, so a
//! green baseline never stands for "the live coverage ran":
//!
//! ```sh
//! cargo test --test schema_mysql_live -- --ignored
//! ```
//!
//! `KESTREL_TEST_MYSQL_URL` must point at a reachable MySQL/MariaDB; without one
//! the run fails instead of skipping. Container recipe:
//! `docs/adr-002-connectors.md` §4.
//!
//! Every test uses its OWN table name so concurrent runs cannot race on
//! DROP/CREATE (cargo runs tests in parallel by default).

#[macro_use]
mod common;

use common::{MYSQL_URL_ENV, live_connector, url_to_config};
use kestrel_lib::db::{SchemaForeignKey, SchemaObjectKind};
use std::collections::BTreeSet;

/// Expected database/schema label: whatever schema the URL points at.
fn expected_schema() -> String {
    std::env::var(MYSQL_URL_ENV)
        .ok()
        .and_then(|url| url_to_config(&url))
        .map(|cfg| match cfg {
            kestrel_lib::db::ConnectionConfig::MySql { database, .. } => database,
            _ => String::new(),
        })
        .unwrap_or_default()
}

/// The tree lists table + view with columns (name/type/nullable), PK, FK and
/// index, all via `information_schema`.
#[test]
#[ignore = requires_live_mysql!()]
fn mysql_schema_tree_reports_columns_pk_fk_and_indexes() {
    let mut connector = live_connector();
    let table = "kes4_schema_t";

    connector
        .execute(&format!("DROP TABLE IF EXISTS {table}"))
        .expect("drop");
    connector
        .execute(&format!(
            "CREATE TABLE {table} (\
                 id INT NOT NULL AUTO_INCREMENT,\
                 customer_id INT NOT NULL,\
                 email VARCHAR(255),\
                 PRIMARY KEY (id),\
                 UNIQUE KEY uq_{table}_email (email),\
                 KEY idx_{table}_customer (customer_id),\
                 CONSTRAINT fk_{table}_customer FOREIGN KEY (customer_id) REFERENCES {table} (id)\
             )"
        ))
        .expect("create");
    // A view over the same table proves the view flag + view columns.
    connector
        .execute(&format!(
            "CREATE OR REPLACE VIEW kes4_schema_v AS SELECT id, email FROM {table}"
        ))
        .expect("create view");

    let tree = connector.schema().expect("introspect");
    // Database label = the connected schema name (from the URL).
    assert_eq!(tree.database, expected_schema());

    let obj = tree
        .objects
        .iter()
        .find(|o| o.name == *table)
        .expect("table present");
    assert_eq!(obj.kind, SchemaObjectKind::Table);

    // Columns in ordinal order; PRIMARY column reports NOT NULL via MySQL.
    let names: Vec<&str> = obj.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["id", "customer_id", "email"]);
    assert!(!obj.columns[0].nullable);
    assert!(!obj.columns[1].nullable);
    assert!(obj.columns[2].nullable);
    assert!(obj.columns[1].data_type.starts_with("int"));

    assert_eq!(obj.primary_key, vec!["id".to_string()]);

    // FK with the real constraint name (MySQL exposes it; SQLite does not).
    assert_eq!(
        obj.foreign_keys,
        vec![SchemaForeignKey {
            name: Some(format!("fk_{table}_customer")),
            column: "customer_id".to_string(),
            referenced_table: table.to_string(),
            referenced_column: "id".to_string(),
        }]
    );

    // Both secondary indexes present; PRIMARY auto-index excluded; unique flag
    // mirrors NON_UNIQUE.
    let index_names: BTreeSet<&str> = obj.indexes.iter().map(|i| i.name.as_str()).collect();
    assert!(index_names.contains(&format!("uq_{table}_email").as_str()));
    assert!(index_names.contains(&format!("idx_{table}_customer").as_str()));
    let email_index = obj
        .indexes
        .iter()
        .find(|i| i.name == format!("uq_{table}_email"))
        .expect("unique index");
    assert!(email_index.unique);
    assert_eq!(email_index.columns, vec!["email".to_string()]);

    // View: kind + columns, no PK/FK/indexes.
    let view = tree
        .objects
        .iter()
        .find(|o| o.name == "kes4_schema_v")
        .expect("view present");
    assert_eq!(view.kind, SchemaObjectKind::View);
    let view_names: Vec<&str> = view.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(view_names, vec!["id", "email"]);
    assert!(view.primary_key.is_empty());
    assert!(view.foreign_keys.is_empty());
    assert!(view.indexes.is_empty());

    connector
        .execute("DROP VIEW IF EXISTS kes4_schema_v")
        .expect("drop view");
    connector
        .execute(&format!("DROP TABLE IF EXISTS {table}"))
        .expect("drop table");
}

/// Manual refresh (acceptance #3): after a CREATE TABLE, a fresh `schema()`
/// call sees the new object without reconnecting.
#[test]
#[ignore = requires_live_mysql!()]
fn mysql_schema_tree_sees_manual_changes_after_ddl() {
    let mut connector = live_connector();
    let table = "kes4_schema_refresh";

    connector
        .execute(&format!("DROP TABLE IF EXISTS {table}"))
        .expect("drop");
    connector
        .execute(&format!(
            "CREATE TABLE {table} (id INT PRIMARY KEY, label VARCHAR(50))"
        ))
        .expect("create");

    let first = connector.schema().expect("introspect");
    assert!(
        first.objects.iter().any(|o| o.name == *table),
        "freshly created table must appear on first introspection"
    );

    connector
        .execute("CREATE TABLE kes4_schema_extra (n INT)")
        .expect("create second table");
    let after = connector.schema().expect("re-introspect after DDL");
    let names: Vec<&str> = after.objects.iter().map(|o| o.name.as_str()).collect();
    assert!(
        names.contains(&"kes4_schema_extra"),
        "second introspection must see the new table: {names:?}"
    );

    connector
        .execute(&format!("DROP TABLE IF EXISTS {table}"))
        .expect("drop");
    connector
        .execute("DROP TABLE IF EXISTS kes4_schema_extra")
        .expect("drop extra");
}
