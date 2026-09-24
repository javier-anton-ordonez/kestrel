//! Live regression tests for **schema introspection** on MySQL/MariaDB
//! (KES-4): the `information_schema` queries, PK/FK/index grouping and the
//! view flag, exercised through the public `Connector::schema()` path.
//!
//! They need a running MySQL/MariaDB server. When `KESTREL_TEST_MYSQL_URL` is
//! unset or the server is unreachable they SKIP (early return, no failure) so
//! the baseline stays green on machines without one — same policy as
//! `connector_mysql_live.rs` (KES-15). Run locally against the dockerized
//! MySQL 8 image (see `docs/adr-002-connectors.md` §4):
//!
//! ```text
//! docker run -d --name kestrel-mysql -e MYSQL_ROOT_PASSWORD=secret \
//!   -e MYSQL_DATABASE=mydb -p 3306:3306 mysql:8
//! KESTREL_TEST_MYSQL_URL=mysql://root:secret@127.0.0.1:3306/mydb \
//!   cargo test --test schema_mysql_live
//! ```
//!
//! Every test uses its OWN table name so concurrent runs cannot race on
//! DROP/CREATE (cargo runs tests in parallel by default).

use kestrel_lib::db::{Connector, SchemaForeignKey, SchemaObjectKind};

use kestrel_lib::db::connect;
use std::collections::BTreeSet;

const MYSQL_URL_ENV: &str = "KESTREL_TEST_MYSQL_URL";

/// Parse `mysql://user:pass@host:port/db` (same shape as the spike example).
fn url_to_config(url: &str) -> Option<kestrel_lib::db::ConnectionConfig> {
    let rest = url.strip_prefix("mysql://")?;
    let (auth, hostport_db) = rest.split_once('@').unwrap_or(("", rest));
    let hostport_db = hostport_db.strip_suffix('/').unwrap_or(hostport_db);
    let (hostport, database) = hostport_db.split_once('/')?;
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse().ok()?),
        None => (hostport.to_string(), 3306),
    };
    let (user, password) = match auth.split_once(':') {
        Some((u, p)) => (u.to_string(), p.to_string()),
        None => (auth.to_string(), String::new()),
    };
    Some(kestrel_lib::db::ConnectionConfig::MySql {
        host,
        port,
        user,
        password,
        database: database.to_string(),
    })
}

/// Build a connector from `KESTREL_TEST_MYSQL_URL`; `None` means "no live
/// engine available" and the caller skips.
fn live_connector() -> Option<Box<dyn Connector>> {
    let Ok(url) = std::env::var(MYSQL_URL_ENV) else {
        eprintln!("SKIPPED: {MYSQL_URL_ENV} not set (no live MySQL/MariaDB)");
        return None;
    };
    let Some(config) = url_to_config(&url) else {
        eprintln!("SKIPPED: cannot parse {MYSQL_URL_ENV}={url}");
        return None;
    };
    match connect(config) {
        Ok(connector) => Some(connector),
        Err(err) => {
            eprintln!("SKIPPED: MySQL/MariaDB not reachable: {err}");
            None
        }
    }
}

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

/// KES-4 acceptance #1/#2/#4 (MySQL side): the tree lists table + view with
/// columns (name/type/nullable), PK, FK and index, all via `information_schema`.
#[test]
fn mysql_schema_tree_reports_columns_pk_fk_and_indexes() {
    let Some(mut connector) = live_connector() else {
        return;
    };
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
fn mysql_schema_tree_sees_manual_changes_after_ddl() {
    let Some(mut connector) = live_connector() else {
        return;
    };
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
