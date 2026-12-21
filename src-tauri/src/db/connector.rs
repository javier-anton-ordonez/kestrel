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

use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::db::schema::{SchemaColumn, SchemaTree, unsupported_schema};
use crate::db::type_family::{ColumnFamily, column_family};
use crate::db::write::{BindValue, DeleteRowsRequest, InsertRowRequest, UpdateRowRequest};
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

/// One bounded window of a statement's execution: its result as the window
/// holds it, plus whether the engine has another row past that window.
#[derive(Debug, Clone, PartialEq)]
pub struct QueryWindow {
    pub result: QueryResult,
    /// True when a row follows the last row of `result.rows`. Always false
    /// for DML/DDL, which report affected rows instead of rows.
    pub has_more: bool,
}

/// Maximum number of rows a single table-grid request may return.
///
/// The frontend defaults to 500 rows and offers smaller/larger bounded choices.
/// A cap is important: even if a caller bypasses the UI, Rust never serializes
/// an unbounded table into the IPC response.
pub const MAX_TABLE_PAGE_SIZE: u32 = 1_000;

/// Maximum number of filters accepted by one table-grid request.
pub const MAX_TABLE_FILTERS: usize = 5;

/// Maximum filter value length accepted by a table-grid request.
pub const MAX_TABLE_FILTER_CHARS: usize = 1_024;

/// A column sort requested by the data grid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableSort {
    pub column: String,
    pub ascending: bool,
}

/// The comparison a [`ColumnFilter`] asks for.
///
/// The serialized spellings (`"eq"`, `"notEq"`, `"contains"`, `"startsWith"`,
/// `"gt"`, `"gte"`, `"lt"`, `"lte"`, `"isNull"`, `"isNotNull"`) are the IPC
/// contract with the frontend and are pinned by a test.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FilterOperator {
    Eq,
    NotEq,
    Contains,
    StartsWith,
    Gt,
    Gte,
    Lt,
    Lte,
    IsNull,
    IsNotNull,
}

/// One `column operator value` filter requested by the data grid.
///
/// `value` is absent for [`FilterOperator::IsNull`] and
/// [`FilterOperator::IsNotNull`], which take no comparison value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnFilter {
    pub column: String,
    pub operator: FilterOperator,
    #[serde(default)]
    pub value: Option<String>,
}

/// One bounded page request for a SQL table or view.
///
/// `offset` and `limit` are pagination coordinates, not a request to load the
/// complete table. `limit` is validated against [`MAX_TABLE_PAGE_SIZE`].
///
/// `filters` are combined with `AND`; an empty list means the page is
/// unfiltered. At most [`MAX_TABLE_FILTERS`] are accepted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TablePageRequest {
    pub table: String,
    pub offset: u64,
    pub limit: u32,
    #[serde(default)]
    pub sort: Option<TableSort>,
    #[serde(default)]
    pub filters: Vec<ColumnFilter>,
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

    /// The text cast a case-insensitive `LIKE` compares through: `TEXT` on
    /// SQLite, `CHAR` on MySQL/MariaDB (which has no `TEXT` cast).
    fn text_cast(self) -> &'static str {
        match self {
            Self::Sqlite => "TEXT",
            Self::MySql => "CHAR",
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

    /// Execute a query/command and return typed results, unbounded.
    ///
    /// This is the convenience shape for callers that want everything a
    /// statement returns (tests, probes); the app's read path goes through
    /// [`Connector::execute_window`], which is what bounds one answer.
    fn execute(&mut self, query: &str) -> Result<QueryResult, ConnectorError> {
        self.execute_window(query, 0, u64::MAX)
            .map(|window| window.result)
    }

    /// Execute `query` and keep only the rows of the `[offset, offset + limit)`
    /// window, reporting whether a row follows it.
    ///
    /// The bound belongs to the driver, not to the SQL text: no engine
    /// rewrites the statement with `LIMIT`/`OFFSET`, so a query that already
    /// carries its own `LIMIT`, a CTE or a stored expression keeps its exact
    /// meaning, and a DML statement is never given a `LIMIT` it does not
    /// accept. How much each engine reads on the way to the window differs:
    /// SQLite stops at the window's rows plus the one that proves `has_more`;
    /// MySQL/MariaDB walks the whole result set — the window only decides
    /// which rows are kept, and the crate's `Drop for ResultSet` drains any
    /// remainder if the walk stops early; Redis materializes the whole reply
    /// before windowing it. DML/DDL keeps its contract anyway: no rows, the
    /// affected count, `has_more == false`.
    ///
    /// `limit == u64::MAX` is the unbounded window [`Connector::execute`]
    /// asks for.
    fn execute_window(
        &mut self,
        query: &str,
        offset: u64,
        limit: u64,
    ) -> Result<QueryWindow, ConnectorError>;

    /// Return one bounded, sorted and filtered SQL table/view page.
    ///
    /// SQL connectors override this method. Redis inherits a clear unsupported
    /// error because it has no SQL schema or table grid.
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
    /// fails with a clear "not supported" message. That is not an error in the
    /// engine: Redis has no SQL schema to introspect.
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
    /// contributes nothing instead of widening the delete. A multi-row delete is
    /// all-or-nothing: the whole request is one transaction and a refused row rolls
    /// every row back — the atomic-delete rule in `db/write.rs`'s module doc.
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

/// Escape one user value for a `LIKE` pattern whose escape character is `!`.
///
/// `!` is escaped first, then `%` and `_`, so the value is literal (searching
/// for `100%` does not become a wildcard query). Both the contains and the
/// starts-with pattern are built from this one pass, so neither can forget a
/// character the other escapes.
fn escaped_like(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        if matches!(character, '!' | '%' | '_') {
            escaped.push('!');
        }
        escaped.push(character);
    }
    escaped
}

pub(crate) fn contains_like_pattern(value: &str) -> String {
    format!("%{}%", escaped_like(value))
}

pub(crate) fn starts_with_like_pattern(value: &str) -> String {
    format!("{}%", escaped_like(value))
}

impl FilterOperator {
    /// The SQL comparison for the positional operators, or `None` for the like
    /// and null operators, which have their own spelling.
    fn comparison(self) -> Option<&'static str> {
        Some(match self {
            Self::Eq => "=",
            Self::NotEq => "<>",
            Self::Gt => ">",
            Self::Gte => ">=",
            Self::Lt => "<",
            Self::Lte => "<=",
            Self::Contains | Self::StartsWith | Self::IsNull | Self::IsNotNull => return None,
        })
    }

    /// Whether the operator compares two orderable values, so it is refused on
    /// a text column (text only supports `=`, `!=`, contains and starts-with).
    fn is_ordering(self) -> bool {
        matches!(self, Self::Gt | Self::Gte | Self::Lt | Self::Lte)
    }

    /// Whether the operator spells a pattern match (`LIKE`) and is therefore
    /// text-only.
    fn is_like(self) -> bool {
        matches!(self, Self::Contains | Self::StartsWith)
    }

    /// Whether the operator takes a comparison value at all.
    fn takes_value(self) -> bool {
        !matches!(self, Self::IsNull | Self::IsNotNull)
    }

    /// The operator's IPC spelling, reused in error messages so the user reads
    /// the same word the frontend sent.
    fn name(self) -> &'static str {
        match self {
            Self::Eq => "eq",
            Self::NotEq => "notEq",
            Self::Contains => "contains",
            Self::StartsWith => "startsWith",
            Self::Gt => "gt",
            Self::Gte => "gte",
            Self::Lt => "lt",
            Self::Lte => "lte",
            Self::IsNull => "isNull",
            Self::IsNotNull => "isNotNull",
        }
    }
}

/// A `WHERE` clause built from the request's column filters, with the values to
/// bind, in the order the placeholders appear.
#[derive(Debug)]
pub(crate) struct TableFilterClause {
    /// Empty when there is no filter, otherwise `" WHERE ..."`.
    pub where_clause: String,
    pub values: Vec<BindValue>,
}

/// Validate the filters against the target's columns and build one `WHERE`
/// clause with the values it binds, in order.
///
/// Every filter is checked here — the count, the operators allowed for the
/// column's family, the value length and the value's fit for that family — and
/// the same clause feeds the `COUNT` and the page query. One builder is what
/// makes the two queries agree on what "filtered" means and keeps their bind
/// order aligned, so reordering the filters cannot mix their values.
pub(crate) fn table_filter_clause(
    dialect: SqlDialect,
    filters: &[ColumnFilter],
    columns: &[SchemaColumn],
) -> Result<TableFilterClause, ConnectorError> {
    if filters.len() > MAX_TABLE_FILTERS {
        return Err(ConnectorError::Other(format!(
            "at most {MAX_TABLE_FILTERS} filters are allowed"
        )));
    }

    let mut terms = Vec::with_capacity(filters.len());
    let mut values = Vec::new();
    for filter in filters {
        validate_table_identifier("filter column", &filter.column)?;
        let column = columns
            .iter()
            .find(|column| column.name == filter.column)
            .ok_or_else(|| {
                ConnectorError::Other(format!(
                    "'{}' is not a column of the table/view",
                    filter.column
                ))
            })?;
        let family = column_family(&column.data_type);
        // IsNull/IsNotNull carry no value; one supplied anyway is ignored rather
        // than an error, so a stale value in a chip cannot block the filter.
        let value = filter.value.as_deref().unwrap_or_default();
        if filter.operator.takes_value() && value.chars().count() > MAX_TABLE_FILTER_CHARS {
            return Err(ConnectorError::Other(format!(
                "table filter must be at most {MAX_TABLE_FILTER_CHARS} characters"
            )));
        }
        if filter.operator.is_like() && family != ColumnFamily::Text {
            return Err(operator_not_allowed(filter, "a text column"));
        }
        if filter.operator.is_ordering() && family == ColumnFamily::Text {
            return Err(operator_not_allowed(filter, "a text column"));
        }

        let name = dialect.quote(&column.name);
        if filter.operator.is_like() {
            terms.push(format!(
                "LOWER(CAST({name} AS {})) LIKE LOWER(?) ESCAPE '!'",
                dialect.text_cast()
            ));
            let pattern = if filter.operator == FilterOperator::Contains {
                contains_like_pattern(value)
            } else {
                starts_with_like_pattern(value)
            };
            values.push(BindValue::Text(pattern));
        } else if let Some(comparison) = filter.operator.comparison() {
            terms.push(format!("{name} {comparison} ?"));
            values.push(bind_filter_value(column, family, value)?);
        } else {
            let keyword = if filter.operator == FilterOperator::IsNull {
                "IS NULL"
            } else {
                "IS NOT NULL"
            };
            terms.push(format!("{name} {keyword}"));
        }
    }

    Ok(TableFilterClause {
        where_clause: if terms.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", terms.join(" AND "))
        },
        values,
    })
}

fn operator_not_allowed(filter: &ColumnFilter, expected: &str) -> ConnectorError {
    ConnectorError::Other(format!(
        "operator '{}' is not available for column '{}': it needs {expected}",
        filter.operator.name(),
        filter.column
    ))
}

fn bind_filter_value(
    column: &SchemaColumn,
    family: ColumnFamily,
    value: &str,
) -> Result<BindValue, ConnectorError> {
    match family {
        ColumnFamily::Integer => value
            .trim()
            .parse::<i64>()
            .map(BindValue::Integer)
            .map_err(|_| filter_value_error(column, value, "a valid integer")),
        ColumnFamily::Real => {
            // A non-finite `f64` (`NaN`, `±inf`, or an overflow that folds to
            // one) is a valid parse, but binding it is not a filter: SQLite
            // stores `NaN` as `NULL`, so the query would match zero rows and
            // report success. MySQL/MariaDB reject it, so the same input would
            // be an error there. Refused here, both engines fail the same way.
            let parsed = value
                .trim()
                .parse::<f64>()
                .map_err(|_| filter_value_error(column, value, "a valid number"))?;
            if !parsed.is_finite() {
                return Err(filter_value_error(column, value, "a valid number"));
            }
            Ok(BindValue::Real(parsed))
        }
        ColumnFamily::Date => {
            if parse_filter_date(value).is_none() {
                return Err(filter_value_error(column, value, "a valid date"));
            }
            Ok(BindValue::Text(value.to_string()))
        }
        ColumnFamily::Text => Ok(BindValue::Text(value.to_string())),
    }
}

fn filter_value_error(column: &SchemaColumn, value: &str, expected: &str) -> ConnectorError {
    ConnectorError::Other(format!(
        "'{value}' is not {expected} for column '{}'",
        column.name
    ))
}

/// Whether a filter value is a date, a date-and-time (space or `T` separator,
/// optional fractional seconds) or a clock time.
fn parse_filter_date(value: &str) -> Option<()> {
    let value = value.trim();
    let valid = NaiveDate::parse_from_str(value, "%Y-%m-%d").is_ok()
        || NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S%.f").is_ok()
        || NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f").is_ok()
        || NaiveTime::parse_from_str(value, "%H:%M:%S%.f").is_ok();
    valid.then_some(())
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
            filters: Vec::new(),
        }
    }

    fn column(name: &str, data_type: &str) -> SchemaColumn {
        SchemaColumn {
            name: name.to_string(),
            data_type: data_type.to_string(),
            nullable: true,
            binary: crate::db::type_family::is_opaque_type(data_type),
        }
    }

    fn filter(column: &str, operator: FilterOperator, value: Option<&str>) -> ColumnFilter {
        ColumnFilter {
            column: column.to_string(),
            operator,
            value: value.map(str::to_string),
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
    }

    #[test]
    fn contains_and_starts_with_escape_like_wildcards_literally() {
        assert_eq!(contains_like_pattern("100%_done!ok"), "%100!%!_done!!ok%");
        assert_eq!(contains_like_pattern(""), "%%");
        // starts-with shares the same escape and only drops the leading `%`.
        assert_eq!(starts_with_like_pattern("100%_done!ok"), "100!%!_done!!ok%");
        assert_eq!(starts_with_like_pattern(""), "%");
    }

    #[test]
    fn filter_operator_json_literals_are_the_frontend_contract() {
        for (operator, literal) in [
            (FilterOperator::Eq, "eq"),
            (FilterOperator::NotEq, "notEq"),
            (FilterOperator::Contains, "contains"),
            (FilterOperator::StartsWith, "startsWith"),
            (FilterOperator::Gt, "gt"),
            (FilterOperator::Gte, "gte"),
            (FilterOperator::Lt, "lt"),
            (FilterOperator::Lte, "lte"),
            (FilterOperator::IsNull, "isNull"),
            (FilterOperator::IsNotNull, "isNotNull"),
        ] {
            assert_eq!(
                serde_json::to_string(&operator).unwrap(),
                format!("\"{literal}\""),
                "{operator:?} serializes as {literal}"
            );
            assert_eq!(
                serde_json::from_str::<FilterOperator>(&format!("\"{literal}\"")).unwrap(),
                operator
            );
        }
    }

    #[test]
    fn column_filter_json_shape_and_request_defaults() {
        let with_value = filter("name", FilterOperator::Contains, Some("x"));
        assert_eq!(
            serde_json::to_string(&with_value).unwrap(),
            r#"{"column":"name","operator":"contains","value":"x"}"#
        );
        let without_value = filter("note", FilterOperator::IsNull, None);
        assert_eq!(
            serde_json::to_string(&without_value).unwrap(),
            r#"{"column":"note","operator":"isNull","value":null}"#
        );

        // `value` may be omitted entirely, and a request with no `filters` key
        // is an unfiltered page — the backward-compatible default.
        let request: TablePageRequest = serde_json::from_str(
            r#"{"table":"t","offset":0,"limit":10,"sort":null,"filters":[{"column":"note","operator":"isNull"}]}"#,
        )
        .expect("filters without a value");
        assert_eq!(request.filters, vec![without_value]);

        let request: TablePageRequest =
            serde_json::from_str(r#"{"table":"t","offset":0,"limit":10}"#).expect("no filters key");
        assert!(request.filters.is_empty());
        assert!(request.sort.is_none());
    }

    #[test]
    fn filters_are_combined_with_and_and_bind_in_order() {
        let columns = [
            column("name", "TEXT"),
            column("id", "INTEGER"),
            column("score", "REAL"),
            column("note", "TEXT"),
        ];
        let filters = vec![
            filter("name", FilterOperator::Contains, Some("a%_b")),
            filter("id", FilterOperator::Gte, Some("7")),
            filter("note", FilterOperator::IsNull, None),
        ];

        let sqlite = table_filter_clause(SqlDialect::Sqlite, &filters, &columns).expect("sqlite");
        assert_eq!(
            sqlite.where_clause,
            r#" WHERE LOWER(CAST("name" AS TEXT)) LIKE LOWER(?) ESCAPE '!' AND "id" >= ? AND "note" IS NULL"#
        );
        assert_eq!(
            sqlite.values,
            vec![
                BindValue::Text("%a!%!_b%".to_string()),
                BindValue::Integer(7),
            ],
            "one bind per placeholder, in the order the terms appear"
        );

        let mysql = table_filter_clause(SqlDialect::MySql, &filters, &columns).expect("mysql");
        assert_eq!(
            mysql.where_clause,
            " WHERE LOWER(CAST(`name` AS CHAR)) LIKE LOWER(?) ESCAPE '!' AND `id` >= ? AND `note` IS NULL"
        );
        assert_eq!(mysql.values, sqlite.values);
    }

    #[test]
    fn filter_validation_bounds_count_length_and_type() {
        let columns = [
            column("name", "TEXT"),
            column("id", "INTEGER"),
            column("score", "REAL"),
            column("created_at", "DATETIME"),
        ];

        let at_max: Vec<ColumnFilter> = (0..MAX_TABLE_FILTERS)
            .map(|_| filter("name", FilterOperator::Contains, Some("x")))
            .collect();
        assert!(table_filter_clause(SqlDialect::Sqlite, &at_max, &columns).is_ok());

        let over_max: Vec<ColumnFilter> = (0..=MAX_TABLE_FILTERS)
            .map(|_| filter("name", FilterOperator::Contains, Some("x")))
            .collect();
        let err = table_filter_clause(SqlDialect::Sqlite, &over_max, &columns)
            .expect_err("too many filters");
        assert!(
            err.to_string().contains("at most 5 filters are allowed"),
            "{err}"
        );

        let long_value = "x".repeat(MAX_TABLE_FILTER_CHARS + 1);
        let long = vec![filter(
            "name",
            FilterOperator::Contains,
            Some(long_value.as_str()),
        )];
        let err = table_filter_clause(SqlDialect::Sqlite, &long, &columns)
            .expect_err("an over-long value");
        assert!(err.to_string().contains("at most 1024 characters"), "{err}");

        // contains/starts-with are text-only; ordering is not available on text.
        for (op, value) in [
            (FilterOperator::Contains, Some("x")),
            (FilterOperator::StartsWith, Some("x")),
        ] {
            let err = table_filter_clause(SqlDialect::Sqlite, &[filter("id", op, value)], &columns)
                .expect_err("a like operator on a number");
            assert!(err.to_string().contains("not available"), "{err}");
            assert!(err.to_string().contains("'id'"), "{err}");
        }
        for op in [
            FilterOperator::Gt,
            FilterOperator::Gte,
            FilterOperator::Lt,
            FilterOperator::Lte,
        ] {
            let err = table_filter_clause(
                SqlDialect::Sqlite,
                &[filter("name", op, Some("x"))],
                &columns,
            )
            .expect_err("an ordering operator on text");
            assert!(err.to_string().contains("text column"), "{err}");
        }

        // A value that does not fit the column's family is a readable error, not
        // a filter that silently matches nothing.
        let err = table_filter_clause(
            SqlDialect::Sqlite,
            &[filter("id", FilterOperator::Eq, Some("abc"))],
            &columns,
        )
        .expect_err("non-numeric text for an integer column");
        assert!(
            err.to_string()
                .contains("'abc' is not a valid integer for column 'id'"),
            "{err}"
        );
        let err = table_filter_clause(
            SqlDialect::Sqlite,
            &[filter("score", FilterOperator::Gt, Some("1,5"))],
            &columns,
        )
        .expect_err("a localized number for a real column");
        assert!(err.to_string().contains("a valid number"), "{err}");

        // The column must exist in the target's own columns.
        let err = table_filter_clause(
            SqlDialect::Sqlite,
            &[filter("ghost", FilterOperator::Eq, Some("x"))],
            &columns,
        )
        .expect_err("an unknown column");
        assert!(err.to_string().contains("'ghost'"), "{err}");

        let err = table_filter_clause(
            SqlDialect::Sqlite,
            &[filter("  ", FilterOperator::Eq, Some("x"))],
            &columns,
        )
        .expect_err("an empty column name");
        assert!(
            err.to_string().contains("filter column is required"),
            "{err}"
        );
    }

    #[test]
    fn real_filter_values_must_be_finite() {
        let columns = [column("score", "REAL")];
        for value in [
            "NaN",
            "nan",
            "inf",
            "-inf",
            "Infinity",
            "-Infinity",
            "1e400",
            "-1e400",
        ] {
            let err = table_filter_clause(
                SqlDialect::Sqlite,
                &[filter("score", FilterOperator::Eq, Some(value))],
                &columns,
            )
            .expect_err("a non-finite number is not a filter value");
            assert!(
                err.to_string().contains(&format!(
                    "'{value}' is not a valid number for column 'score'"
                )),
                "{err}"
            );
        }

        let clause = table_filter_clause(
            SqlDialect::Sqlite,
            &[filter("score", FilterOperator::Eq, Some("-2.5e3"))],
            &columns,
        )
        .expect("a finite real still passes");
        assert_eq!(clause.values, vec![BindValue::Real(-2500.0)]);
    }

    #[test]
    fn null_operators_ignore_a_supplied_value() {
        let columns = [column("note", "TEXT")];
        for (operator, keyword) in [
            (FilterOperator::IsNull, "IS NULL"),
            (FilterOperator::IsNotNull, "IS NOT NULL"),
        ] {
            let clause = table_filter_clause(
                SqlDialect::Sqlite,
                &[filter("note", operator, Some("a stale value"))],
                &columns,
            )
            .expect("a null operator ignores its value");
            assert_eq!(clause.where_clause, format!(" WHERE \"note\" {keyword}"));
            assert!(clause.values.is_empty());
        }
    }

    #[test]
    fn date_filter_values_are_validated() {
        let columns = [column("created_at", "DATETIME")];
        for value in ["2024-01-01", "2024-01-01 12:30:00", "2024-01-01T12:30:00.5"] {
            assert!(
                table_filter_clause(
                    SqlDialect::Sqlite,
                    &[filter("created_at", FilterOperator::Gte, Some(value))],
                    &columns,
                )
                .is_ok(),
                "{value} is a valid date value"
            );
        }
        let err = table_filter_clause(
            SqlDialect::Sqlite,
            &[filter(
                "created_at",
                FilterOperator::Gte,
                Some("last tuesday"),
            )],
            &columns,
        )
        .expect_err("a non-date value");
        assert!(
            err.to_string()
                .contains("'last tuesday' is not a valid date for column 'created_at'"),
            "{err}"
        );

        // contains stays text-only, so a date column cannot accept it.
        let err = table_filter_clause(
            SqlDialect::Sqlite,
            &[filter("created_at", FilterOperator::Contains, Some("2024"))],
            &columns,
        )
        .expect_err("contains on a date");
        assert!(err.to_string().contains("not available"), "{err}");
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
