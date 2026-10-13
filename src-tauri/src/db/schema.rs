//! Schema introspection — KES-4.
//!
//! Shared, engine-agnostic model for the schema explorer plus the Tauri
//! command that feeds the workspace sidebar. Design decisions and the SQL per
//! engine live in `docs/adr-004-schema-introspection.md`; short version:
//!
//! - SQL engines expose the whole schema tree (`SchemaTree`: tables + views,
//!   each with columns, primary key, foreign keys and indexes) through the
//!   `Connector::schema()` method. Redis keeps the trait default, which fails
//!   with a clear "not supported" error (the dedicated Redis browser is
//!   KES-11).
//! - SQLite uses PRAGMA (`table_info` / `foreign_key_list` / `index_list` /
//!   `index_info`) — the canonical, version-stable introspection API.
//! - MySQL/MariaDB uses `information_schema` (`TABLES`, `COLUMNS`,
//!   `KEY_COLUMN_USAGE`, `STATISTICS`).
//! - The command `get_schema` runs `spawn_blocking` like `test_connection`
//!   (KES-3): introspection issues several round-trips per object and must not
//!   block the UI thread.

use serde::{Deserialize, Serialize};

use crate::config::{ConnectionEntry, friendly_error};
use crate::db::connect as db_connect;
use crate::db::connector::ConnectorError;

/// Kind of a schema object: a base table or a view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SchemaObjectKind {
    Table,
    View,
}

/// One column of a table/view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaColumn {
    pub name: String,
    /// Engine-reported type, as shown in the details panel
    /// (e.g. "INTEGER", "varchar(255)").
    pub data_type: String,
    /// `true` when the column accepts NULL.
    pub nullable: bool,
    /// `true` when the column holds binary or spatial data the grid cannot
    /// faithfully represent or write back. Decided by the catalog
    /// (`type_family::is_opaque_type`), never by the cell value.
    pub binary: bool,
}

/// One foreign-key pair: local `column` → `referenced_table.referenced_column`.
///
/// Composite FKs surface as one entry per column pair (they share the
/// constraint `name` on MySQL; SQLite FKs are unnamed, so `name` is `None`
/// and the UI synthesizes a readable label from the pair itself).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaForeignKey {
    /// Constraint name when the engine exposes one (MySQL/MariaDB); `None`
    /// for SQLite, whose `PRAGMA foreign_key_list` has no constraint names.
    pub name: Option<String>,
    /// Local column holding the reference.
    pub column: String,
    pub referenced_table: String,
    pub referenced_column: String,
}

/// One index (PRIMARY KEY excluded — it is exposed separately).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaIndex {
    pub name: String,
    pub columns: Vec<String>,
    pub unique: bool,
}

/// One table or view of the schema tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaObject {
    pub name: String,
    pub kind: SchemaObjectKind,
    pub columns: Vec<SchemaColumn>,
    /// Primary-key column names, in key order (composite PKs are supported).
    pub primary_key: Vec<String>,
    pub foreign_keys: Vec<SchemaForeignKey>,
    pub indexes: Vec<SchemaIndex>,
}

/// The full schema of one connection, as shown in the workspace sidebar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaTree {
    /// Display name of the database/schema (file path for SQLite, schema
    /// name for MySQL/MariaDB).
    pub database: String,
    /// Tables and views, sorted by name (SQL engines).
    pub objects: Vec<SchemaObject>,
}

/// Open the connection described by `entry` and introspect its schema.
/// Pure logic (no Tauri), so unit tests and the command exercise one path —
/// same shape as `config::run_connection_test`.
pub fn load_schema(entry: &ConnectionEntry) -> Result<SchemaTree, String> {
    let db_config = entry
        .to_db_config()
        .map_err(|err| format!("{}: {err}", entry.engine.as_str()))?;
    let mut connector = db_connect(db_config).map_err(|err| friendly_error(entry, err))?;
    connector.schema().map_err(|err| friendly_error(entry, err))
}

/// Introspect the schema of a saved connection. Runs on a blocking thread
/// pool (several information_schema/PRAGMA round-trips per object) so the UI
/// never freezes on slow or unreachable servers.
#[tauri::command]
pub async fn get_schema(config: ConnectionEntry) -> Result<SchemaTree, String> {
    tauri::async_runtime::spawn_blocking(move || load_schema(&config))
        .await
        .map_err(|err| format!("schema introspection task failed: {err}"))?
}

/// Failure message for the default `Connector::schema()` implementation — the
/// frontend matches on it to offer the Redis-specific placeholder (KES-11)
/// instead of a generic error.
pub const UNSUPPORTED_MSG_PREFIX: &str = "schema introspection is not supported";

/// The default implementation every non-SQL connector inherits.
pub fn unsupported_schema(engine: &'static str) -> ConnectorError {
    ConnectorError::Other(format!("{UNSUPPORTED_MSG_PREFIX} for the {engine} engine"))
}
