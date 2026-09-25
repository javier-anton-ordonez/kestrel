//! The common `Connector` trait and shared result types.
//!
//! Rationale for the trait shape lives in `docs/adr-002-connectors.md`. The
//! short version:
//!
//! - **Sync by design.** All v1 engines use blocking drivers (`rusqlite`,
//!   `mysql`, `redis-rs` sync). Tauri commands offload every potentially slow
//!   operation with `spawn_blocking`; KES-5 adds bounded table pages so a large
//!   table is never materialized as one in-memory result.
//! - **One trait, per-engine semantics.** `list_objects` means *tables* for SQL
//!   engines and *keys* for Redis; `execute` is SQL for SQL engines and an
//!   arbitrary Redis command for Redis. Results are typed (`Cell`,
//!   `QueryResult`, `ConnectorMetadata`) — no string soup.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::db::schema::{SchemaTree, unsupported_schema};
use crate::db::{mysql::MySqlConnector, redis::RedisConnector, sqlite::SqliteConnector};

/// A single cell value, engine-agnostic and explicitly typed.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl Cell {
    /// Human-readable form, used by the spike example logs.
    pub fn display(&self) -> String {
        match self {
            Cell::Null => "NULL".to_string(),
            Cell::Integer(i) => i.to_string(),
            Cell::Real(f) => f.to_string(),
            Cell::Text(s) => s.clone(),
            Cell::Blob(bytes) => format!("<blob: {} bytes>", bytes.len()),
        }
    }
}

/// Typed result of [`Connector::execute`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct QueryResult {
    /// Column names; empty for DML/DDL statements and for single-value Redis replies.
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
    /// Rows affected by DML/DDL statements (0 for read-only queries).
    pub affected_rows: u64,
}

/// Maximum number of rows a single table-grid request may return.
///
/// The frontend defaults to 500 rows and offers smaller/larger bounded choices.
/// A cap is important: even if a caller bypasses the UI, Rust never serializes
/// an unbounded table into the IPC response.
pub const MAX_TABLE_PAGE_SIZE: u32 = 1_000;

/// Maximum filter length accepted by a table-grid request.
pub const MAX_TABLE_FILTER_CHARS: usize = 1_024;

/// A column sort requested by the data grid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableSort {
    pub column: String,
    pub ascending: bool,
}

/// A contains-style filter requested by the data grid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableFilter {
    pub column: String,
    pub query: String,
}

/// One bounded page request for a SQL table or view.
///
/// `offset` and `limit` are pagination coordinates, not a request to load the
/// complete table. `limit` is validated against [`MAX_TABLE_PAGE_SIZE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TablePageRequest {
    pub table: String,
    pub offset: u64,
    pub limit: u32,
    #[serde(default)]
    pub sort: Option<TableSort>,
    #[serde(default)]
    pub filter: Option<TableFilter>,
}

/// JSON-safe value returned for one grid cell.
///
/// BLOBs expose their byte length rather than copying arbitrary binary data
/// through the Tauri IPC bridge. The frontend renders a compact placeholder;
/// KES-6 can extend this value contract when inline editing is introduced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
pub enum TableCell {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob {
        #[serde(rename = "byteLength")]
        byte_length: usize,
    },
}

impl From<Cell> for TableCell {
    fn from(cell: Cell) -> Self {
        match cell {
            Cell::Null => Self::Null,
            Cell::Integer(value) => Self::Integer(value),
            Cell::Real(value) => Self::Real(value),
            Cell::Text(value) => Self::Text(value),
            Cell::Blob(bytes) => Self::Blob {
                byte_length: bytes.len(),
            },
        }
    }
}

/// A bounded page plus the total row count after filtering.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TablePage {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<TableCell>>,
    pub total_rows: u64,
    /// Actual page start. It can be lower than requested when a concurrent
    /// filter/delete leaves the requested last page empty.
    pub offset: u64,
    pub limit: u32,
}

/// Connection-level metadata reported by [`Connector::metadata`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ConnectorMetadata {
    /// Stable engine id ("sqlite", "mysql", "redis").
    pub engine: &'static str,
    /// Engine version as reported by the server, when available.
    pub version: Option<String>,
    /// Current database/schema name (SQL) or logical DB index (Redis).
    pub database: Option<String>,
    /// Number of tables (SQL engines) or keys (Redis) at the moment of the call.
    pub object_count: usize,
}

/// Every failure mode surfaced by the connectors. Each engine maps its own error
/// into the corresponding variant via `#[from]`.
#[derive(Debug, thiserror::Error)]
pub enum ConnectorError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("MySQL/MariaDB error: {0}")]
    MySql(#[from] mysql::Error),
    #[error("Redis error: {0}")]
    Redis(#[from] redis::RedisError),
    #[error("connector error: {0}")]
    Other(String),
}

/// Minimal connector surface shared by SQLite, MySQL/MariaDB and Redis (v1).
///
/// Implementors are `Send` so a `Box<dyn Connector>` can cross threads
/// (e.g. inside `tauri::async_runtime::spawn_blocking` later on).
pub trait Connector: Send {
    /// Stable engine id ("sqlite", "mysql", "redis").
    fn engine_name(&self) -> &'static str;

    /// Metadata about the live connection (version, database, object count).
    fn metadata(&mut self) -> Result<ConnectorMetadata, ConnectorError>;

    /// List top-level objects: tables (SQL engines) or keys (Redis, via SCAN).
    fn list_objects(&mut self) -> Result<Vec<String>, ConnectorError>;

    /// Execute a query/command and return typed results.
    fn execute(&mut self, query: &str) -> Result<QueryResult, ConnectorError>;

    /// Return one bounded, sorted and filtered SQL table/view page — KES-5.
    ///
    /// SQL connectors override this method. Redis inherits a clear unsupported
    /// error because its data browser is a different domain (KES-11).
    fn table_page(&mut self, _request: &TablePageRequest) -> Result<TablePage, ConnectorError> {
        Err(ConnectorError::Other(format!(
            "table browsing is not supported for the {} engine",
            self.engine_name()
        )))
    }

    /// Introspect the database schema — KES-4 (see `docs/adr-004`).
    ///
    /// SQL engines return the full tree (tables/views → columns, PK, FKs,
    /// indexes). Engines without a schema (Redis) keep this default, which
    /// fails with a clear "not supported" message the UI maps to a friendly
    /// placeholder (the Redis browser is KES-11).
    fn schema(&mut self) -> Result<SchemaTree, ConnectorError> {
        Err(unsupported_schema(self.engine_name()))
    }
}

/// Validate the parts of a page request that are common to every SQL engine.
///
/// Identifiers cannot be bind parameters in SQL, so each connector quotes them
/// with its native escaping rules. NUL bytes are rejected up front because
/// neither engine accepts them in an identifier.
pub(crate) fn validate_table_page_request(
    request: &TablePageRequest,
) -> Result<(u32, u64), ConnectorError> {
    validate_table_identifier("table", &request.table)?;
    if request.limit == 0 || request.limit > MAX_TABLE_PAGE_SIZE {
        return Err(ConnectorError::Other(format!(
            "table page limit must be between 1 and {MAX_TABLE_PAGE_SIZE}"
        )));
    }
    if request.offset > i64::MAX as u64 {
        return Err(ConnectorError::Other(
            "table page offset is outside the supported range".to_string(),
        ));
    }
    if let Some(sort) = &request.sort {
        validate_table_identifier("sort column", &sort.column)?;
    }
    if let Some(filter) = &request.filter {
        validate_table_identifier("filter column", &filter.column)?;
        if filter.query.chars().count() > MAX_TABLE_FILTER_CHARS {
            return Err(ConnectorError::Other(format!(
                "table filter must be at most {MAX_TABLE_FILTER_CHARS} characters"
            )));
        }
    }
    Ok((request.limit, request.offset))
}

fn validate_table_identifier(label: &str, value: &str) -> Result<(), ConnectorError> {
    if value.trim().is_empty() {
        return Err(ConnectorError::Other(format!("{label} is required")));
    }
    if value.contains('\0') {
        return Err(ConnectorError::Other(format!(
            "{label} contains an invalid NUL character"
        )));
    }
    Ok(())
}

/// Escape a user filter into a literal contains-pattern.
///
/// `!` is the LIKE escape character. Escaping it first, then `%` and `_`, makes
/// user input literal (searching for `100%` does not become a wildcard query).
pub(crate) fn table_filter_pattern(filter: &TableFilter) -> String {
    let mut escaped = String::with_capacity(filter.query.len() + 2);
    escaped.push('%');
    for character in filter.query.chars() {
        if matches!(character, '!' | '%' | '_') {
            escaped.push('!');
        }
        escaped.push(character);
    }
    escaped.push('%');
    escaped
}

/// Clamp a requested page start to the last available page after counting.
pub(crate) fn bounded_table_offset(requested: u64, total_rows: u64, limit: u32) -> u64 {
    if total_rows == 0 {
        return 0;
    }
    let page_size = u64::from(limit);
    let last_page_start = ((total_rows - 1) / page_size) * page_size;
    requested.min(last_page_start)
}

/// Build the shared deterministic order contract for SQL table pages.
///
/// The requested sort is always the first term. When the object exposes a
/// primary key or a usable unique index, its columns are appended as stable
/// tie-breakers. Every remaining result column is then appended as a final
/// tie-break, which is important for views: their source order is not a
/// relational contract and they generally have no key metadata. Exact
/// duplicate result rows remain interchangeable, but rows that differ in any
/// displayed value have a deterministic order.
///
/// Terms use 1-based result positions rather than interpolating identifiers.
/// This keeps the contract safe even for a view with duplicate column aliases
/// and means no untrusted name can become an ORDER BY fragment. The caller
/// still quotes the table and filter identifiers with its engine's rules.
pub(crate) fn table_order_clause(
    columns: &[String],
    primary_key: &[String],
    unique_keys: &[Vec<String>],
    sort: Option<&TableSort>,
) -> Result<String, ConnectorError> {
    if columns.is_empty() {
        if let Some(sort) = sort {
            return Err(ConnectorError::Other(format!(
                "sort column '{}' is not present in the table/view result",
                sort.column
            )));
        }
        return Ok(String::new());
    }

    let mut used = vec![false; columns.len()];
    let mut terms = Vec::with_capacity(columns.len() + primary_key.len());
    if let Some(sort) = sort {
        let index = table_column_index(columns, &sort.column).ok_or_else(|| {
            ConnectorError::Other(format!(
                "sort column '{}' is not present in the table/view result",
                sort.column
            ))
        })?;
        terms.push(format!(
            "{} {}",
            index + 1,
            if sort.ascending { "ASC" } else { "DESC" }
        ));
        used[index] = true;
    }

    // A primary key is the strongest available key. It is safe to append even
    // when the view metadata happens to expose one, provided all of its names
    // are present in the returned columns.
    let has_primary_key = append_order_key(columns, primary_key, &mut used, &mut terms);

    // One usable unique index is enough to make a table without a primary key
    // cheap to order. Other unique indexes are unnecessary because the full
    // result-column fallback below is already deterministic.
    if !has_primary_key {
        for key in unique_keys {
            if append_order_key(columns, key, &mut used, &mut terms) {
                break;
            }
        }
    }

    for (index, is_used) in used.iter().enumerate() {
        if !is_used {
            terms.push(format!("{} ASC", index + 1));
        }
    }

    Ok(format!(" ORDER BY {}", terms.join(", ")))
}

/// Resolve a result-column name to its 1-based position. SQL identifier case
/// rules differ between engines; exact matches win, with an ASCII-insensitive
/// fallback matching the usual SQLite/MySQL behavior.
fn table_column_index(columns: &[String], name: &str) -> Option<usize> {
    columns
        .iter()
        .position(|column| column == name)
        .or_else(|| {
            columns
                .iter()
                .position(|column| column.eq_ignore_ascii_case(name))
        })
}

/// Append a key if every component names a distinct returned column. The
/// boolean reports whether the key was usable; this lets callers skip
/// expression/partial indexes and try the next candidate.
fn append_order_key(
    columns: &[String],
    key: &[String],
    used: &mut [bool],
    terms: &mut Vec<String>,
) -> bool {
    if key.is_empty() {
        return false;
    }

    let mut indices = Vec::with_capacity(key.len());
    for name in key {
        if name == "(expression)" {
            return false;
        }
        let Some(index) = table_column_index(columns, name) else {
            return false;
        };
        if indices.contains(&index) {
            return false;
        }
        indices.push(index);
    }

    for index in indices {
        if !used[index] {
            terms.push(format!("{} ASC", index + 1));
            used[index] = true;
        }
    }
    true
}

/// Convert the generic in-memory query result into the bounded IPC model.
pub(crate) fn table_page_from_query(
    result: QueryResult,
    total_rows: u64,
    offset: u64,
    limit: u32,
) -> TablePage {
    TablePage {
        columns: result.columns,
        rows: result
            .rows
            .into_iter()
            .take(limit as usize)
            .map(|row| row.into_iter().map(TableCell::from).collect())
            .collect(),
        total_rows,
        offset,
        limit,
    }
}

/// Connection parameters for the v1 engines. The connection form (KES-3) will
/// build this from user input; for now it feeds the spike example.
#[derive(Debug, Clone, PartialEq)]
pub enum ConnectionConfig {
    Sqlite {
        /// Path to the database file; `:memory:` is allowed for tests.
        path: PathBuf,
    },
    MySql {
        host: String,
        port: u16,
        user: String,
        password: String,
        /// Database/schema name; required by MySQL.
        database: String,
    },
    Redis {
        host: String,
        port: u16,
        password: Option<String>,
        /// Logical Redis DB index (0..16 by default configuration).
        db_index: i64,
    },
}

/// Open a connector from its config. Single entry point for the rest of the app
/// and for the spike example, so every engine travels the trait path.
pub fn connect(config: ConnectionConfig) -> Result<Box<dyn Connector>, ConnectorError> {
    match config {
        ConnectionConfig::Sqlite { path } => Ok(Box::new(SqliteConnector::connect(path)?)),
        ConnectionConfig::MySql {
            host,
            port,
            user,
            password,
            database,
        } => Ok(Box::new(MySqlConnector::connect(
            &host, port, &user, &password, &database,
        )?)),
        ConnectionConfig::Redis {
            host,
            port,
            password,
            db_index,
        } => Ok(Box::new(RedisConnector::connect(
            &host,
            port,
            password.as_deref(),
            db_index,
        )?)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(limit: u32, offset: u64) -> TablePageRequest {
        TablePageRequest {
            table: "items".to_string(),
            offset,
            limit,
            sort: None,
            filter: None,
        }
    }

    #[test]
    fn table_page_request_validation_is_bounded() {
        assert_eq!(
            validate_table_page_request(&request(MAX_TABLE_PAGE_SIZE, 12)).unwrap(),
            (MAX_TABLE_PAGE_SIZE, 12)
        );
        assert!(validate_table_page_request(&request(0, 0)).is_err());
        assert!(validate_table_page_request(&request(MAX_TABLE_PAGE_SIZE + 1, 0)).is_err());

        let mut invalid = request(100, 0);
        invalid.table = "  ".to_string();
        assert!(validate_table_page_request(&invalid).is_err());

        invalid = request(100, 0);
        invalid.filter = Some(TableFilter {
            column: "name".to_string(),
            query: "x".repeat(MAX_TABLE_FILTER_CHARS + 1),
        });
        assert!(validate_table_page_request(&invalid).is_err());
    }

    #[test]
    fn table_filter_escapes_like_wildcards_literally() {
        let filter = TableFilter {
            column: "name".to_string(),
            query: "100%_done!ok".to_string(),
        };
        assert_eq!(table_filter_pattern(&filter), "%100!%!_done!!ok%");
    }

    #[test]
    fn table_offset_clamps_to_last_page_and_empty_result() {
        assert_eq!(bounded_table_offset(900, 0, 100), 0);
        assert_eq!(bounded_table_offset(900, 1_005, 100), 900);
        assert_eq!(bounded_table_offset(2_000, 1_005, 100), 1_000);
    }

    #[test]
    fn table_cell_json_contract_is_typed_and_blob_safe() {
        let value = serde_json::to_value(TableCell::Blob { byte_length: 4096 }).unwrap();
        assert_eq!(value["type"], "blob");
        assert_eq!(value["value"]["byteLength"], 4096);
    }

    #[test]
    fn order_clause_keeps_sort_first_and_falls_back_to_result_positions() {
        let columns = vec!["group".to_string(), "id".to_string(), "label".to_string()];
        let sort = TableSort {
            column: "label".to_string(),
            ascending: false,
        };

        assert_eq!(
            table_order_clause(&columns, &[], &[], Some(&sort)).expect("order clause"),
            " ORDER BY 3 DESC, 1 ASC, 2 ASC"
        );
    }

    #[test]
    fn order_clause_rejects_a_sort_column_outside_the_result() {
        let columns = vec!["id".to_string()];
        let sort = TableSort {
            column: "missing".to_string(),
            ascending: true,
        };

        assert!(table_order_clause(&columns, &[], &[], Some(&sort)).is_err());
    }
}
