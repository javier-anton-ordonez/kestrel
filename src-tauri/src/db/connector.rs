//! The common `Connector` trait and shared result types.
//!
//! Rationale for the trait shape lives in `docs/adr-002-connectors.md`. The
//! short version:
//!
//! - **Sync by design.** All v1 engines use blocking drivers (`rusqlite`,
//!   `mysql`, `redis-rs` sync). Tauri commands offload every potentially slow
//!   operation with `spawn_blocking`; `table_page` adds bounded table pages so a
//!   large table is never materialized as one in-memory result.
//! - **One trait, per-engine semantics.** `list_objects` means *tables* for SQL
//!   engines and *keys* for Redis; `execute` is SQL for SQL engines and an
//!   arbitrary Redis command for Redis. Results are typed (`Cell`,
//!   `QueryResult`, `ConnectorMetadata`) — no string soup.

use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::db::schema::{SchemaTree, unsupported_schema};
use crate::db::write::{DeleteRowsRequest, InsertRowRequest, UpdateRowRequest};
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

/// The engine-specific SQL details the shared page builder needs.
///
/// Exactly two things differ between the v1 SQL engines while building a
/// bounded table page: native identifier quoting and a bytewise comparison
/// expression for the last tie-break of the deterministic order contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SqlDialect {
    /// SQLite: `"name"`, `CAST(x AS BLOB)`.
    Sqlite,
    /// MySQL/MariaDB: `` `name` ``, `CAST(x AS BINARY)`.
    MySql,
}

impl SqlDialect {
    /// Quote exactly one identifier, doubling the engine's quote character when
    /// it appears inside the name. Every identifier that has to reach SQL as
    /// text goes through here: the requested table, the filter column, and the
    /// result-metadata names used by the bytewise tie-break.
    pub(crate) fn quote(self, name: &str) -> String {
        match self {
            Self::Sqlite => format!("\"{}\"", name.replace('"', "\"\"")),
            Self::MySql => format!("`{}`", name.replace('`', "``")),
        }
    }

    /// Bytewise comparison of one column value.
    ///
    /// `CAST(x AS BLOB)` (SQLite) and `CAST(x AS BINARY)` (MySQL/MariaDB) keep
    /// the raw bytes of the value and drop the column collation, so two values
    /// that the logical comparison considers equal can still be ordered.
    fn binary_term(self, name: &str) -> String {
        match self {
            Self::Sqlite => format!("CAST({} AS BLOB)", self.quote(name)),
            Self::MySql => format!("CAST({} AS BINARY)", self.quote(name)),
        }
    }
}

/// JSON-safe value returned for one grid cell.
///
/// Numeric payloads cross the IPC bridge as **strings**. A JavaScript number is
/// an IEEE-754 double: it cannot represent every `i64` (anything above
/// `2^53 - 1` is already rounded) and cannot represent `NaN`/`Infinity` at all.
/// `serde_json` also *refuses* to serialize a non-finite `f64`, so a single
/// such cell would fail the whole page response.
///
/// - `integer`: the exact base-10 decimal of the `i64`.
/// - `real`: the shortest decimal that round-trips back to the same double, or
///   one of the explicit tokens `NaN`, `Infinity`, `-Infinity`.
///
/// The Rust enum keeps its ergonomic `i64`/`f64` payloads; only the JSON
/// projection is stringified, and deserialization still accepts the previous
/// numeric form so an older webview can be upgraded without a cache flush.
/// BLOBs expose their byte length rather than copying arbitrary binary data
/// through the Tauri IPC bridge. The frontend renders a compact placeholder and
/// never sends one back, so a write refuses such a value instead of storing the
/// length it reported (`EditValue`, `db/write.rs`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
pub enum TableCell {
    Null,
    #[serde(
        serialize_with = "serialize_integer_cell",
        deserialize_with = "deserialize_integer_cell"
    )]
    Integer(i64),
    #[serde(
        serialize_with = "serialize_real_cell",
        deserialize_with = "deserialize_real_cell"
    )]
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

/// Canonical JSON spelling of a real cell value.
///
/// `f64::to_string` is the shortest decimal that round-trips through
/// `f64::from_str`, which is exactly what `Number(text)` does in the webview.
/// Non-finite values never reach `serde_json`'s float path (it would error), so
/// they get explicit spellings that `f64::from_str` also accepts.
pub(crate) fn real_cell_text(value: f64) -> String {
    if value.is_nan() {
        "NaN".to_string()
    } else if value == f64::INFINITY {
        "Infinity".to_string()
    } else if value == f64::NEG_INFINITY {
        "-Infinity".to_string()
    } else {
        value.to_string()
    }
}

pub(crate) fn serialize_integer_cell<S: Serializer>(
    value: &i64,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&value.to_string())
}

pub(crate) fn serialize_real_cell<S: Serializer>(
    value: &f64,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&real_cell_text(*value))
}

pub(crate) fn deserialize_integer_cell<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<i64, D::Error> {
    deserializer.deserialize_any(IntegerCellVisitor)
}

pub(crate) fn deserialize_real_cell<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<f64, D::Error> {
    deserializer.deserialize_any(RealCellVisitor)
}

/// Accepts the canonical decimal-string form and, for forward/backward
/// compatibility, a plain JSON integer.
struct IntegerCellVisitor;

impl<'de> Visitor<'de> for IntegerCellVisitor {
    type Value = i64;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an integer cell as a decimal string or a JSON integer")
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<i64, E> {
        value
            .trim()
            .parse::<i64>()
            .map_err(|err| E::custom(format!("invalid integer cell '{value}': {err}")))
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<i64, E> {
        Ok(value)
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<i64, E> {
        i64::try_from(value)
            .map_err(|err| E::custom(format!("integer cell outside the i64 range: {err}")))
    }
}

/// Accepts the canonical decimal-string form (including `NaN`, `Infinity` and
/// `-Infinity`, which `f64::from_str` parses case-insensitively) and, for
/// forward/backward compatibility, a plain JSON number.
struct RealCellVisitor;

impl<'de> Visitor<'de> for RealCellVisitor {
    type Value = f64;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .write_str("a real cell as a decimal string, NaN, Infinity, -Infinity or a JSON number")
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<f64, E> {
        value
            .trim()
            .parse::<f64>()
            .map_err(|err| E::custom(format!("invalid real cell '{value}': {err}")))
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<f64, E> {
        Ok(value)
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<f64, E> {
        Ok(value as f64)
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<f64, E> {
        Ok(value as f64)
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

    /// Return one bounded, sorted and filtered SQL table/view page.
    ///
    /// SQL connectors override this method. Redis inherits a clear unsupported
    /// error because its data browser is a different domain (KES-11).
    fn table_page(&mut self, _request: &TablePageRequest) -> Result<TablePage, ConnectorError> {
        Err(ConnectorError::Other(format!(
            "table browsing is not supported for the {} engine",
            self.engine_name()
        )))
    }

    /// Introspect the database schema — see `docs/adr-004`.
    ///
    /// SQL engines return the full tree (tables/views → columns, PK, FKs,
    /// indexes). Engines without a schema (Redis) keep this default, which
    /// fails with a clear "not supported" message the UI maps to a friendly
    /// placeholder (the Redis browser is KES-11).
    fn schema(&mut self) -> Result<SchemaTree, ConnectorError> {
        Err(unsupported_schema(self.engine_name()))
    }

    /// Insert one row into a table, returning the rows affected.
    ///
    /// SQL connectors override this. Redis inherits the default, which fails with
    /// a clear "not supported" message.
    ///
    /// The contract is in `db/write.rs`: values arrive in the grid's own
    /// encoding, are parsed against the column's declared type, and identifiers
    /// are quoted with the engine's rules. A view is refused before a statement
    /// is built.
    fn insert_row(&mut self, _request: &InsertRowRequest) -> Result<u64, ConnectorError> {
        Err(ConnectorError::Other(format!(
            "row writing is not supported for the {} engine",
            self.engine_name()
        )))
    }

    /// Update exactly one row, anchored to its primary key (or to the whole row,
    /// and only when that row is unique, for a table without one).
    ///
    /// Returns the rows affected, so a caller can tell a write that landed from
    /// one whose anchor named nothing.
    fn update_row(&mut self, _request: &UpdateRowRequest) -> Result<u64, ConnectorError> {
        Err(ConnectorError::Other(format!(
            "row writing is not supported for the {} engine",
            self.engine_name()
        )))
    }

    /// Delete the named rows, returning the rows affected.
    ///
    /// Each row is addressed by its own key, so a row that no longer exists
    /// contributes nothing instead of widening the delete.
    fn delete_rows(&mut self, _request: &DeleteRowsRequest) -> Result<u64, ConnectorError> {
        Err(ConnectorError::Other(format!(
            "row writing is not supported for the {} engine",
            self.engine_name()
        )))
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

pub(crate) fn validate_table_identifier(label: &str, value: &str) -> Result<(), ConnectorError> {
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
/// The logical terms use 1-based result positions rather than interpolating
/// identifiers. This keeps the contract safe even for a view with duplicate
/// column aliases and means no untrusted name can become an ORDER BY fragment.
/// The caller still quotes the table and filter identifiers with its engine's
/// rules.
///
/// Those logical terms are followed by one bytewise term per returned column
/// (see [`append_binary_terms`]): an ordinal comparison still uses the column
/// collation, so `NOCASE` (SQLite) or a case/accent-insensitive, PAD SPACE
/// collation (MySQL/MariaDB) considers visibly different values equal and can
/// let them drift between offset pages.
pub(crate) fn table_order_clause(
    dialect: SqlDialect,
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
    let mut terms = Vec::with_capacity(2 * columns.len() + primary_key.len());
    let mut sorted: Option<(usize, bool)> = None;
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
        sorted = Some((index, sort.ascending));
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

    append_binary_terms(dialect, columns, sorted, &mut terms);

    Ok(format!(" ORDER BY {}", terms.join(", ")))
}

/// Append one bytewise tie-break per returned column, after every logical term.
///
/// Ordinal terms compare with the column's collation, so values that only differ
/// by case, accent or trailing spaces compare *equal*: `ORDER BY 1` can then
/// return those rows in any order, and offset pagination can show one of them
/// on two different pages. A `CAST(... AS BLOB)` (SQLite) / `CAST(...
/// AS BINARY)` (MySQL/MariaDB) term compares the raw bytes of the value and
/// breaks that tie deterministically.
///
/// The term quotes the name the engine itself reported for the result column
/// (a probe of `SELECT * ... LIMIT 0`), never the requested sort/filter name,
/// and doubles the quote character inside the name. Reported names are *not*
/// filtered by shape: a column called `foo:1`, `a b`, `select`, `a"b` or
/// `ñandú` is a legal identifier that the engine resolves, and a view column
/// built from an unaliased expression is reported as that expression text and
/// resolves as well (verified on SQLite 3 and MariaDB 11.4). A name that
/// *cannot* address its position is skipped instead (see [`binary_term`]), and
/// the ordinal term still orders that position.
fn append_binary_terms(
    dialect: SqlDialect,
    columns: &[String],
    sort: Option<(usize, bool)>,
    terms: &mut Vec<String>,
) {
    let mut occurrences: HashMap<&str, usize> = HashMap::with_capacity(columns.len());
    for column in columns {
        *occurrences.entry(column.as_str()).or_default() += 1;
    }

    for (index, column) in columns.iter().enumerate() {
        let Some(term) = binary_term(dialect, column, occurrences[column.as_str()]) else {
            continue;
        };
        // The requested sort keeps its direction, so a descending sort stays the
        // mirror image of the ascending one instead of falling back to ascending
        // for the values the collation calls equal.
        let direction = match sort {
            Some((sorted_index, ascending)) if sorted_index == index => {
                if ascending {
                    "ASC"
                } else {
                    "DESC"
                }
            }
            _ => "ASC",
        };
        terms.push(format!("{term} {direction}"));
    }
}

/// The bytewise comparison term for one result position, or `None` when the
/// reported name cannot address that position.
///
/// Only two reported names are unusable, and both are facts about the engine
/// rather than guesses about the name's shape:
///
/// - **empty** (`SELECT '' AS ""` is legal in SQLite). An empty quoted
///   identifier is a syntax error in MySQL/MariaDB, and it references nothing in
///   SQLite either;
/// - **duplicated** in the result metadata. MySQL/MariaDB resolve a quoted
///   reference to it to the *first* match instead of rejecting it as ambiguous
///   (verified live on MySQL 8.4.11 and MariaDB 11.4.13), so a term for a later
///   occurrence would compare the first column's bytes; and on SQLite the
///   duplicated positions can only be told apart by the `:1`, `:2` … labels the
///   engine appends, which are display labels rather than identifiers.
///
/// Skipping a duplicated name is therefore the conservative choice: the page is
/// correct whether the engine resolves the reference to one occurrence or rejects
/// it. `tests/data_grid_mysql_ordering_facts.rs` is the canary that reports the
/// day an engine starts refusing it.
///
/// Everything else is escaped with the engine's own quote doubling and left to
/// the engine to resolve, which is what keeps a real column named `foo:1` (or
/// with spaces, quotes, unicode, a reserved word, or expression text) from
/// losing its tie-break — and keeps a hostile stored name inert, because the
/// quote character inside it is doubled rather than interpreted.
fn binary_term(dialect: SqlDialect, column: &str, occurrences: usize) -> Option<String> {
    if column.is_empty() || occurrences > 1 {
        return None;
    }
    Some(dialect.binary_term(column))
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
    fn table_cell_numbers_cross_ipc_as_lossless_strings() {
        // 2^53 + 1 is the first integer JavaScript cannot represent exactly,
        // and the i64 bounds are the extremes SQLite can store in a cell.
        let json = serde_json::to_string(&TableCell::Integer(9_007_199_254_740_993)).unwrap();
        assert_eq!(json, r#"{"type":"integer","value":"9007199254740993"}"#);
        assert_eq!(
            serde_json::to_string(&TableCell::Integer(i64::MIN)).unwrap(),
            r#"{"type":"integer","value":"-9223372036854775808"}"#
        );
        assert_eq!(
            serde_json::to_string(&TableCell::Integer(i64::MAX)).unwrap(),
            r#"{"type":"integer","value":"9223372036854775807"}"#
        );

        // Non-finite reals are spelled out instead of failing the response:
        // `serde_json` refuses to serialize NaN/Infinity as a JSON number.
        assert_eq!(
            serde_json::to_string(&TableCell::Real(f64::NAN)).unwrap(),
            r#"{"type":"real","value":"NaN"}"#
        );
        assert_eq!(
            serde_json::to_string(&TableCell::Real(f64::INFINITY)).unwrap(),
            r#"{"type":"real","value":"Infinity"}"#
        );
        assert_eq!(
            serde_json::to_string(&TableCell::Real(f64::NEG_INFINITY)).unwrap(),
            r#"{"type":"real","value":"-Infinity"}"#
        );
        // A finite real keeps the shortest decimal that round-trips.
        assert_eq!(
            serde_json::to_string(&TableCell::Real(0.1)).unwrap(),
            r#"{"type":"real","value":"0.1"}"#
        );

        // The strings round-trip back into the same Rust values, and the
        // previous numeric projection is still accepted when reading.
        for cell in [
            TableCell::Integer(i64::MIN),
            TableCell::Integer(i64::MAX),
            TableCell::Real(0.1),
            TableCell::Real(f64::NAN),
            TableCell::Real(f64::INFINITY),
            TableCell::Real(f64::NEG_INFINITY),
        ] {
            let json = serde_json::to_string(&cell).unwrap();
            let parsed: TableCell = serde_json::from_str(&json).unwrap();
            match (&cell, &parsed) {
                (TableCell::Real(a), TableCell::Real(b)) => {
                    assert!(
                        a == b || (a.is_nan() && b.is_nan()),
                        "{json} did not round-trip"
                    );
                }
                _ => assert_eq!(&cell, &parsed, "{json} did not round-trip"),
            }
        }
        assert_eq!(
            serde_json::from_str::<TableCell>(r#"{"type":"integer","value":42}"#).unwrap(),
            TableCell::Integer(42)
        );
        assert_eq!(
            serde_json::from_str::<TableCell>(r#"{"type":"real","value":1.5}"#).unwrap(),
            TableCell::Real(1.5)
        );
        assert!(serde_json::from_str::<TableCell>(r#"{"type":"integer","value":"x"}"#).is_err());
        assert!(
            serde_json::from_str::<TableCell>(r#"{"type":"integer","value":1.5}"#).is_err(),
            "a fractional value is not an integer cell"
        );
    }

    #[test]
    fn whole_page_response_stays_serializable_with_non_finite_cells() {
        // One non-finite cell must not take the whole page down: this is the
        // exact shape the Tauri command returns.
        let page = TablePage {
            columns: vec!["label".to_string(), "ratio".to_string()],
            rows: vec![vec![
                TableCell::Text("x".to_string()),
                TableCell::Real(f64::INFINITY),
            ]],
            total_rows: 1,
            offset: 0,
            limit: 500,
        };
        let json = serde_json::to_string(&page).expect("page response must serialize");
        assert!(json.contains(r#""value":"Infinity""#), "{json}");
    }

    #[test]
    fn order_clause_keeps_sort_first_and_falls_back_to_result_positions() {
        let columns = vec!["group".to_string(), "id".to_string(), "label".to_string()];
        let sort = TableSort {
            column: "label".to_string(),
            ascending: false,
        };

        // Logical terms first (sort, then every remaining result position), then
        // the bytewise tie-break of each returned column. The sorted column keeps
        // the requested DESC direction.
        assert_eq!(
            table_order_clause(SqlDialect::Sqlite, &columns, &[], &[], Some(&sort))
                .expect("order clause"),
            " ORDER BY 3 DESC, 1 ASC, 2 ASC, \
             CAST(\"group\" AS BLOB) ASC, CAST(\"id\" AS BLOB) ASC, CAST(\"label\" AS BLOB) DESC"
        );
        assert_eq!(
            table_order_clause(SqlDialect::MySql, &columns, &[], &[], Some(&sort))
                .expect("order clause"),
            " ORDER BY 3 DESC, 1 ASC, 2 ASC, \
             CAST(`group` AS BINARY) ASC, CAST(`id` AS BINARY) ASC, \
             CAST(`label` AS BINARY) DESC"
        );
    }

    #[test]
    fn order_clause_keeps_every_engine_reported_name_bytewise() {
        // Reported names are the engine's own and every one of them addresses
        // its position once the engine's quote character is doubled, so a real
        // column keeps its bytewise tie-break no matter how it is spelled. This
        // is the DEFECT-1 regression: `foo:1` used to be skipped as SQLite
        // disambiguation metadata, which left a NOCASE view unordered.
        let columns = vec![
            "foo".to_string(),
            "foo:1".to_string(),
            "a b".to_string(),
            "a\"b".to_string(),
            "ñandú".to_string(),
            "select".to_string(),
            "id + 0".to_string(),
            "odd\"; DROP TABLE t; --".to_string(),
        ];
        let clause =
            table_order_clause(SqlDialect::Sqlite, &columns, &[], &[], None).expect("order clause");
        assert_eq!(
            clause,
            " ORDER BY 1 ASC, 2 ASC, 3 ASC, 4 ASC, 5 ASC, 6 ASC, 7 ASC, 8 ASC, \
             CAST(\"foo\" AS BLOB) ASC, \
             CAST(\"foo:1\" AS BLOB) ASC, \
             CAST(\"a b\" AS BLOB) ASC, \
             CAST(\"a\"\"b\" AS BLOB) ASC, \
             CAST(\"ñandú\" AS BLOB) ASC, \
             CAST(\"select\" AS BLOB) ASC, \
             CAST(\"id + 0\" AS BLOB) ASC, \
             CAST(\"odd\"\"; DROP TABLE t; --\" AS BLOB) ASC"
        );
        // The same names in MySQL/MariaDB, with backtick escaping.
        let clause =
            table_order_clause(SqlDialect::MySql, &columns, &[], &[], None).expect("order clause");
        assert_eq!(
            clause,
            " ORDER BY 1 ASC, 2 ASC, 3 ASC, 4 ASC, 5 ASC, 6 ASC, 7 ASC, 8 ASC, \
             CAST(`foo` AS BINARY) ASC, \
             CAST(`foo:1` AS BINARY) ASC, \
             CAST(`a b` AS BINARY) ASC, \
             CAST(`a\"b` AS BINARY) ASC, \
             CAST(`ñandú` AS BINARY) ASC, \
             CAST(`select` AS BINARY) ASC, \
             CAST(`id + 0` AS BINARY) ASC, \
             CAST(`odd\"; DROP TABLE t; --` AS BINARY) ASC"
        );
    }

    #[test]
    fn order_clause_skips_only_unaddressable_names() {
        // Exactly two reported names cannot address their own position: an empty
        // one, and one the metadata reports more than once (MySQL/MariaDB reject
        // the reference as ambiguous — `ERROR 1052` on MariaDB 11.4). Their
        // positions keep the ordinal term instead of failing the page query.
        let columns = vec![
            "duplicated".to_string(),
            "duplicated".to_string(),
            String::new(),
            "kept".to_string(),
        ];
        let clause =
            table_order_clause(SqlDialect::Sqlite, &columns, &[], &[], None).expect("order clause");
        assert_eq!(
            clause,
            " ORDER BY 1 ASC, 2 ASC, 3 ASC, 4 ASC, CAST(\"kept\" AS BLOB) ASC"
        );
        let clause =
            table_order_clause(SqlDialect::MySql, &columns, &[], &[], None).expect("order clause");
        assert_eq!(
            clause,
            " ORDER BY 1 ASC, 2 ASC, 3 ASC, 4 ASC, CAST(`kept` AS BINARY) ASC"
        );

        // SQLite renames a view's duplicated column to `name:1`, which is a real
        // result name and therefore addressable like any other.
        let columns = vec!["a".to_string(), "a:1".to_string()];
        let clause =
            table_order_clause(SqlDialect::Sqlite, &columns, &[], &[], None).expect("order clause");
        assert_eq!(
            clause,
            " ORDER BY 1 ASC, 2 ASC, \
             CAST(\"a\" AS BLOB) ASC, CAST(\"a:1\" AS BLOB) ASC"
        );
    }

    #[test]
    fn order_clause_rejects_a_sort_column_outside_the_result() {
        let columns = vec!["id".to_string()];
        let sort = TableSort {
            column: "missing".to_string(),
            ascending: true,
        };

        assert!(table_order_clause(SqlDialect::Sqlite, &columns, &[], &[], Some(&sort)).is_err());
    }
}
