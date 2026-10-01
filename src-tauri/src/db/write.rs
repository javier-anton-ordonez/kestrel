//! Row writing (INSERT/UPDATE/DELETE) for the SQL connectors.
//!
//! The trait surface lives in [`super::connector`]; this module owns everything
//! the three commands agree on:
//!
//! - the wire types. A value travels in the same tagged shape the grid already
//!   returns ([`EditValue`] mirrors `TableCell`), so no `i64` is rounded on the
//!   way to JavaScript and `NaN`/`Infinity` stay representable;
//! - the parse rule. The webview repeats the tag it was given and nothing else:
//!   which engine type a value becomes is decided here, from the column the target
//!   reports, so there is one source of truth for it and the frontend cannot drift
//!   from it;
//! - the anchoring rule. A write is never built without a `WHERE`, and that
//!   `WHERE` is the row's primary key — or, for a table with none, the whole row,
//!   and only once the row has been proven to be unique. It is built from the
//!   anchor's own values, so a NULL anywhere in a keyless row is nameable and the
//!   clause and the values it binds are produced by the same pass.
//!
//! Statement building is shared too: the two v1 SQL engines differ only in how an
//! identifier is quoted, and both bind values positionally with `?`.
//!
//! Redis does not implement these methods; it keeps the trait default that
//! reports row writing as unsupported.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::config::{ConnectionEntry, friendly_error};
use crate::db::connect as db_connect;
use crate::db::connector::{
    Connector, ConnectorError, SqlDialect, deserialize_integer_cell, deserialize_real_cell,
    real_cell_text, serialize_integer_cell, serialize_real_cell, validate_table_identifier,
};
use crate::db::schema::{SchemaColumn, SchemaObjectKind};

/// One value the user typed, encoded exactly as the grid sends a cell.
///
/// Integers and reals are decimal strings for the reason documented on `TableCell`
/// (see `db/connector.rs`): a JavaScript number cannot hold every `i64` and
/// cannot hold `NaN` at all, and the tag travels with the value so the backend
/// can tell a number the grid reported from text the user typed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
pub enum EditValue {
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
    /// The grid only ever reports a binary cell's length, so there is nothing to
    /// write back. The variant is kept so such a request is refused with a
    /// readable message instead of an unknown-variant error at the IPC boundary.
    Blob {
        #[serde(rename = "byteLength")]
        byte_length: usize,
    },
}

impl EditValue {
    /// The value as the text a column parse reads. Integers and reals use the
    /// canonical spelling the grid itself would have sent.
    fn text(&self) -> String {
        match self {
            Self::Null => String::new(),
            Self::Integer(value) => value.to_string(),
            Self::Real(value) => real_cell_text(*value),
            Self::Text(value) => value.clone(),
            Self::Blob { byte_length } => format!("<blob: {byte_length} bytes>"),
        }
    }
}

/// A value ready to bind, independent of the engine's binding type.
#[derive(Debug, Clone, PartialEq)]
pub enum BindValue {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
}

/// Values to store in a new row, by column name.
///
/// A column the request does not mention keeps whatever the engine does with a
/// missing column: its `DEFAULT`, or the autoincrement it assigns. That is what
/// lets a new row start blank and still insert.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InsertRowRequest {
    pub table: String,
    pub values: BTreeMap<String, EditValue>,
}

/// A new value for some columns of exactly one existing row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateRowRequest {
    pub table: String,
    /// The columns to write. This is not trusted as the key: the backend resolves
    /// the key itself, so a request cannot widen its own write.
    pub values: BTreeMap<String, EditValue>,
    /// Values of the row's key columns, as the grid reported them: the primary
    /// key, or every column when the table has no primary key.
    pub anchor: BTreeMap<String, EditValue>,
}

/// The rows to delete, each named by the key shape of [`UpdateRowRequest`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteRowsRequest {
    pub table: String,
    pub anchors: Vec<BTreeMap<String, EditValue>>,
}

/// What a write may target, resolved from the engine's own catalog.
#[derive(Debug, Clone, PartialEq)]
pub struct WriteTarget {
    columns: Vec<SchemaColumn>,
    primary_key: Vec<String>,
}

impl WriteTarget {
    pub fn new(columns: Vec<SchemaColumn>, primary_key: Vec<String>) -> Self {
        Self {
            columns,
            primary_key,
        }
    }

    /// The columns a row write is anchored to.
    ///
    /// A primary key is the strongest anchor there is: the engine enforces that it
    /// is unique, so a `WHERE` built on it cannot reach more than the row the grid
    /// showed. A table without one can only be written through its whole row,
    /// which is exact for as long as that row is unique — a property of the data,
    /// not of the key, so the write is refused unless the match is checked first.
    pub fn anchor_columns(&self) -> Vec<String> {
        if self.primary_key.is_empty() {
            return self
                .columns
                .iter()
                .map(|column| column.name.clone())
                .collect();
        }
        self.primary_key.clone()
    }

    /// Whether the anchor has to be proven to name a single row before writing.
    pub fn anchor_needs_unique_row(&self) -> bool {
        self.primary_key.is_empty()
    }

    fn column(&self, name: &str) -> Option<&SchemaColumn> {
        self.columns.iter().find(|column| column.name == name)
    }
}

/// One column of a row's anchor, with the value its `WHERE` compares against.
#[derive(Debug, Clone, PartialEq)]
struct AnchorColumn {
    name: String,
    value: BindValue,
}

/// A `WHERE` built from an anchor, with the values it binds.
#[derive(Debug, Clone, PartialEq)]
struct AnchorPredicate {
    clause: String,
    values: Vec<BindValue>,
}

/// A statement ready to run, with the values to bind in order.
#[derive(Debug, Clone, PartialEq)]
pub struct WritePlan {
    pub sql: String,
    pub values: Vec<BindValue>,
    /// The query that proves a keyless anchor names exactly one row. `None` when
    /// the anchor is a primary key and therefore already unique.
    pub unique_row_check: Option<RowMatchCheck>,
}

/// A bounded query that answers "how many rows does this anchor name?".
///
/// It is bounded at two rows on purpose: the answer a keyless write needs is
/// "one, or not one", and counting a whole table to learn that would be the most
/// expensive thing in the request.
#[derive(Debug, Clone, PartialEq)]
pub struct RowMatchCheck {
    pub sql: String,
    pub values: Vec<BindValue>,
}

/// How many rows a write changed.
///
/// A write that changed nothing is not an error, and 0 is not a verdict to read
/// one into: the key it named may be gone or never have been there, and on
/// MySQL/MariaDB an UPDATE that writes the value a row already holds reports 0
/// affected. The grid reloads the page and shows what is there, which is the only
/// thing that can say what landed.
pub type AffectedRows = u64;

/// Resolve the target of a write and refuse anything that is not a writable
/// table.
///
/// The view check belongs here, before a single statement is built, because the UI
/// hiding its controls is a convenience and not a guarantee: a request that names
/// a view anyway gets an error that says why, instead of whatever message the
/// engine happens to produce for it.
pub fn writable_target(
    table: &str,
    kind: Option<SchemaObjectKind>,
    columns: Vec<SchemaColumn>,
    primary_key: Vec<String>,
) -> Result<WriteTarget, ConnectorError> {
    validate_table_identifier("table", table)?;
    match kind {
        Some(SchemaObjectKind::Table) => Ok(WriteTarget::new(columns, primary_key)),
        Some(SchemaObjectKind::View) => Err(ConnectorError::Other(format!(
            "'{table}' is a view: views are read-only"
        ))),
        None => Err(ConnectorError::Other(format!(
            "'{table}' is not a table or a view of this database"
        ))),
    }
}

/// `INSERT INTO "t" ("a", "b") VALUES (?, ?)`.
pub(crate) fn plan_insert(
    dialect: SqlDialect,
    table: &str,
    target: &WriteTarget,
    values: &BTreeMap<String, EditValue>,
) -> Result<WritePlan, ConnectorError> {
    if values.is_empty() {
        return Err(ConnectorError::Other(format!(
            "no values to insert into '{table}': every cell of the new row is empty"
        )));
    }
    let mut names = Vec::with_capacity(values.len());
    let mut bound = Vec::with_capacity(values.len());
    for (name, value) in values {
        let column = known_column(target, table, name)?;
        names.push(dialect.quote(&column.name));
        bound.push(bind_column_value(column, value.clone())?);
    }
    Ok(WritePlan {
        sql: format!(
            "INSERT INTO {} ({}) VALUES ({})",
            dialect.quote(table),
            names.join(", "),
            vec!["?"; names.len()].join(", ")
        ),
        values: bound,
        unique_row_check: None,
    })
}

/// `UPDATE "t" SET "a" = ? WHERE "k" = ?`.
pub(crate) fn plan_update(
    dialect: SqlDialect,
    table: &str,
    target: &WriteTarget,
    request: &UpdateRowRequest,
) -> Result<WritePlan, ConnectorError> {
    if request.values.is_empty() {
        return Err(ConnectorError::Other(format!(
            "no values to update in '{table}': every edited cell was empty"
        )));
    }
    let anchor = anchor_bindings(table, target, &request.anchor)?;
    let predicate = anchor_predicate(dialect, &anchor);

    let mut assignments = Vec::with_capacity(request.values.len());
    let mut values = Vec::with_capacity(request.values.len() + predicate.values.len());
    for (name, value) in &request.values {
        let column = known_column(target, table, name)?;
        assignments.push(format!("{} = ?", dialect.quote(&column.name)));
        values.push(bind_column_value(column, value.clone())?);
    }
    values.extend(predicate.values.iter().cloned());

    Ok(WritePlan {
        sql: format!(
            "UPDATE {} SET {} WHERE {}",
            dialect.quote(table),
            assignments.join(", "),
            predicate.clause
        ),
        values,
        unique_row_check: unique_row_check(dialect, table, target, &predicate),
    })
}

/// `DELETE FROM "t" WHERE "k" = ?`.
pub(crate) fn plan_delete(
    dialect: SqlDialect,
    table: &str,
    target: &WriteTarget,
    anchor: &BTreeMap<String, EditValue>,
) -> Result<WritePlan, ConnectorError> {
    let anchor = anchor_bindings(table, target, anchor)?;
    let predicate = anchor_predicate(dialect, &anchor);
    Ok(WritePlan {
        sql: format!(
            "DELETE FROM {} WHERE {}",
            dialect.quote(table),
            predicate.clause
        ),
        values: predicate.values.clone(),
        unique_row_check: unique_row_check(dialect, table, target, &predicate),
    })
}

/// The anchor's columns, each with the value the request gave for it.
fn anchor_bindings(
    table: &str,
    target: &WriteTarget,
    anchor: &BTreeMap<String, EditValue>,
) -> Result<Vec<AnchorColumn>, ConnectorError> {
    let required = target.anchor_columns();
    if required.is_empty() {
        return Err(ConnectorError::Other(format!(
            "'{table}' has no column to anchor a write to"
        )));
    }
    for name in &required {
        if !anchor.contains_key(name) {
            return Err(ConnectorError::Other(format!(
                "the write on '{table}' is not anchored to column '{name}'"
            )));
        }
    }
    for name in anchor.keys() {
        if !required.contains(name) {
            return Err(ConnectorError::Other(format!(
                "column '{name}' does not identify a row of '{table}'"
            )));
        }
    }
    let mut bound = Vec::with_capacity(required.len());
    for name in &required {
        bound.push(AnchorColumn {
            name: name.clone(),
            value: bind_anchor_value(anchor[name].clone())?,
        });
    }
    Ok(bound)
}

/// The anchor's `WHERE` and the values it binds, from one pass over the same
/// column-to-value pairs: a NULL names its column with `IS NULL` and binds
/// nothing, every other value becomes a `=` placeholder.
///
/// `col = ?` is never true for a NULL, so a keyless row — anchored on every
/// column, and a NULL in one of them in most tables — could not be named at all.
/// The other spelling for this, `<=>`, is not portable, and `IS` is not an
/// equality operator in MySQL/MariaDB: there it only ever precedes NULL.
fn anchor_predicate(dialect: SqlDialect, anchor: &[AnchorColumn]) -> AnchorPredicate {
    let mut clause = Vec::with_capacity(anchor.len());
    let mut values = Vec::with_capacity(anchor.len());
    for column in anchor {
        let name = dialect.quote(&column.name);
        match &column.value {
            BindValue::Null => clause.push(format!("{name} IS NULL")),
            value => {
                clause.push(format!("{name} = ?"));
                values.push(value.clone());
            }
        }
    }
    AnchorPredicate {
        clause: clause.join(" AND "),
        values,
    }
}

/// The query that proves a keyless anchor names exactly one row, reusing the
/// write's own clause and values: the moment the two compare differently,
/// "unique" stops meaning "one row", because the check would be answering a
/// question the write never asks.
fn unique_row_check(
    dialect: SqlDialect,
    table: &str,
    target: &WriteTarget,
    predicate: &AnchorPredicate,
) -> Option<RowMatchCheck> {
    target.anchor_needs_unique_row().then(|| RowMatchCheck {
        sql: format!(
            "SELECT 1 FROM {} WHERE {} LIMIT 2",
            dialect.quote(table),
            predicate.clause
        ),
        values: predicate.values.clone(),
    })
}

/// A delete that stopped at a row the engine refused, carrying how far it got.
///
/// The rows of a multi-row delete are committed one at a time, so the ones
/// before the failure are already gone. The engine's message alone says only
/// that one row failed, and the user would have to guess which of their
/// selection survived it.
pub(crate) fn delete_stopped_here(deleted: u64, err: &ConnectorError) -> ConnectorError {
    let (rows, verb) = if deleted == 1 {
        ("row", "was")
    } else {
        ("rows", "were")
    };
    ConnectorError::Other(format!(
        "{deleted} {rows} of the selection {verb} already deleted, the rest was not: {err}"
    ))
}

fn known_column<'a>(
    target: &'a WriteTarget,
    table: &str,
    name: &str,
) -> Result<&'a SchemaColumn, ConnectorError> {
    target
        .column(name)
        .ok_or_else(|| ConnectorError::Other(format!("'{name}' is not a column of '{table}'")))
}

/// Bind a value the way its column will store it.
///
/// The declared type decides, not the tag the value arrived with, because the tag
/// is only what the grid reported: a brand-new row has no reported cell, so its
/// text has to be read as the column the user is filling in. Numbers the grid did
/// report therefore take the same path as typed text, and the two spellings of
/// "42" cannot end up stored differently.
pub fn bind_column_value(
    column: &SchemaColumn,
    value: EditValue,
) -> Result<BindValue, ConnectorError> {
    match value {
        EditValue::Null => Ok(BindValue::Null),
        EditValue::Blob { byte_length } => Err(binary_value_error(byte_length)),
        value => {
            let text = value.text();
            match numeric_family(&column.data_type) {
                NumericFamily::Integer => text
                    .parse::<i64>()
                    .map(BindValue::Integer)
                    .map_err(|err| not_a_number(column, &text, "an integer", err)),
                NumericFamily::Real => text
                    .parse::<f64>()
                    .map(BindValue::Real)
                    .map_err(|err| not_a_number(column, &text, "a number", err)),
                NumericFamily::Text => Ok(BindValue::Text(text)),
            }
        }
    }
}

/// Bind an anchor value exactly as the engine reported it.
///
/// The declared type is deliberately not consulted. An anchor has to compare equal
/// to the row it identifies, and re-typing it can change what is compared: SQLite
/// compares storage classes for a column that carries no affinity, so the integer
/// `5` and the text `'5'` of such a column are not the same value, and a re-typed
/// anchor would match nothing at all.
pub fn bind_anchor_value(value: EditValue) -> Result<BindValue, ConnectorError> {
    Ok(match value {
        EditValue::Null => BindValue::Null,
        EditValue::Integer(value) => BindValue::Integer(value),
        EditValue::Real(value) => BindValue::Real(value),
        EditValue::Text(value) => BindValue::Text(value),
        EditValue::Blob { byte_length } => {
            return Err(ConnectorError::Other(format!(
                "a binary value of {byte_length} bytes cannot identify a row"
            )));
        }
    })
}

fn binary_value_error(byte_length: usize) -> ConnectorError {
    ConnectorError::Other(format!(
        "a binary cell ({byte_length} bytes) cannot be written back: the grid only shows its length"
    ))
}

fn not_a_number(
    column: &SchemaColumn,
    text: &str,
    expected: &str,
    err: impl fmt::Display,
) -> ConnectorError {
    ConnectorError::Other(format!(
        "column '{}' expects {expected}, got '{text}': {err}",
        column.name
    ))
}

/// The numeric family of a declared SQL type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NumericFamily {
    Integer,
    Real,
    Text,
}

/// Base type names that store a whole number, across the spellings both engines
/// accept (`INTEGER`, `bigint(20) unsigned`, `int8`).
const INTEGER_TYPES: &[&str] = &[
    "bigint",
    "bigserial",
    "int",
    "int1",
    "int2",
    "int3",
    "int4",
    "int8",
    "integer",
    "mediumint",
    "serial",
    "serial2",
    "serial4",
    "serial8",
    "smallint",
    "smallserial",
    "tinyint",
    "year",
];

/// Base type names that store a fraction.
const REAL_TYPES: &[&str] = &[
    "dec", "decimal", "double", "fixed", "float", "float4", "float8", "numeric", "real",
];

/// The numeric family a declared type belongs to.
///
/// The base name is matched whole, never as a substring: `POINT` contains "int" and
/// a spatial column is not an integer. A type outside the two lists is text, which
/// is the safe reading — SQLite re-applies the column's own affinity to a bound
/// string, and MySQL/MariaDB in its default strict mode refuses a string that does
/// not fit the column instead of coercing it. That refusal is the better outcome
/// and reaches the user verbatim, engine label and all.
fn numeric_family(data_type: &str) -> NumericFamily {
    let base = base_type_name(data_type);
    if INTEGER_TYPES.contains(&base.as_str()) {
        NumericFamily::Integer
    } else if REAL_TYPES.contains(&base.as_str()) {
        NumericFamily::Real
    } else {
        NumericFamily::Text
    }
}

/// The type name without its modifier: `int(11) unsigned` is `int`, and
/// `double precision` is `double`.
fn base_type_name(data_type: &str) -> String {
    let lowered = data_type.trim().to_ascii_lowercase();
    let head = match lowered.find('(') {
        Some(index) => &lowered[..index],
        None => lowered.as_str(),
    };
    head.split_whitespace()
        .next()
        .unwrap_or_default()
        .to_string()
}

/// Open a saved connection and insert one row.
pub fn run_insert_row(
    entry: &ConnectionEntry,
    request: &InsertRowRequest,
) -> Result<AffectedRows, String> {
    with_connector(entry, |connector| connector.insert_row(request))
}

/// Open a saved connection and update one row.
pub fn run_update_row(
    entry: &ConnectionEntry,
    request: &UpdateRowRequest,
) -> Result<AffectedRows, String> {
    with_connector(entry, |connector| connector.update_row(request))
}

/// Open a saved connection and delete the named rows.
pub fn run_delete_rows(
    entry: &ConnectionEntry,
    request: &DeleteRowsRequest,
) -> Result<AffectedRows, String> {
    with_connector(entry, |connector| connector.delete_rows(request))
}

fn with_connector(
    entry: &ConnectionEntry,
    write: impl FnOnce(&mut dyn Connector) -> Result<AffectedRows, ConnectorError>,
) -> Result<AffectedRows, String> {
    let db_config = entry
        .to_db_config()
        .map_err(|err| format!("{}: {err}", entry.engine.as_str()))?;
    let mut connector = db_connect(db_config).map_err(|err| friendly_error(entry, err))?;
    write(&mut *connector).map_err(|err| friendly_error(entry, err))
}

/// Insert one row. The blocking driver work is moved off the UI executor like
/// every other command: a write waits on whatever lock the connection holds.
#[tauri::command]
pub async fn insert_row(
    config: ConnectionEntry,
    request: InsertRowRequest,
) -> Result<AffectedRows, String> {
    tauri::async_runtime::spawn_blocking(move || run_insert_row(&config, &request))
        .await
        .map_err(|err| format!("row insert task failed: {err}"))?
}

/// Update one row, anchored to its key. No confirmation: an UPDATE is the one
/// write a user can undo by retyping the value, and asking twice turns editing a
/// cell into a dialog.
#[tauri::command]
pub async fn update_row(
    config: ConnectionEntry,
    request: UpdateRowRequest,
) -> Result<AffectedRows, String> {
    tauri::async_runtime::spawn_blocking(move || run_update_row(&config, &request))
        .await
        .map_err(|err| format!("row update task failed: {err}"))?
}

/// Delete the named rows. The caller confirms first: a DELETE has no undo.
#[tauri::command]
pub async fn delete_rows(
    config: ConnectionEntry,
    request: DeleteRowsRequest,
) -> Result<AffectedRows, String> {
    tauri::async_runtime::spawn_blocking(move || run_delete_rows(&config, &request))
        .await
        .map_err(|err| format!("row delete task failed: {err}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(name: &str, data_type: &str) -> SchemaColumn {
        SchemaColumn {
            name: name.to_string(),
            data_type: data_type.to_string(),
            nullable: true,
        }
    }

    fn target(primary_key: &[&str]) -> WriteTarget {
        WriteTarget::new(
            vec![
                column("id", "INTEGER"),
                column("name", "TEXT"),
                column("score", "REAL"),
            ],
            primary_key.iter().map(|name| name.to_string()).collect(),
        )
    }

    fn pairs(values: &[(&str, EditValue)]) -> BTreeMap<String, EditValue> {
        values
            .iter()
            .map(|(name, value)| (name.to_string(), value.clone()))
            .collect()
    }

    fn text(value: &str) -> EditValue {
        EditValue::Text(value.to_string())
    }

    #[test]
    fn typed_columns_read_the_typed_value_the_grid_reported() {
        let integer = column("id", "INTEGER");
        let real = column("score", "REAL");
        let label = column("name", "varchar(255)");

        assert_eq!(
            bind_column_value(&integer, EditValue::Integer(7)).unwrap(),
            BindValue::Integer(7)
        );
        assert_eq!(
            bind_column_value(&integer, text("7")).unwrap(),
            BindValue::Integer(7),
            "text typed into a new row is read as the column's own type"
        );
        assert_eq!(
            bind_column_value(&integer, EditValue::Real(7.0)).unwrap(),
            BindValue::Integer(7)
        );
        assert_eq!(
            bind_column_value(&real, text("0.25")).unwrap(),
            BindValue::Real(0.25)
        );
        let nan = match bind_column_value(&real, text("NaN")).unwrap() {
            BindValue::Real(value) => value,
            other => panic!("a numeric column stores a number, got {other:?}"),
        };
        assert!(
            nan.is_nan(),
            "the tokens the grid spells are the tokens a parse accepts"
        );
        assert_eq!(
            bind_column_value(&label, EditValue::Integer(7)).unwrap(),
            BindValue::Text("7".to_string()),
            "a text column stores the number as its canonical text"
        );
        assert_eq!(
            bind_column_value(&label, EditValue::Null).unwrap(),
            BindValue::Null
        );
    }

    #[test]
    fn a_value_a_column_cannot_hold_says_which_column_and_why() {
        let integer = column("id", "INTEGER");
        let err = bind_column_value(&integer, text("abc"))
            .expect_err("a non-numeric text is not an integer");
        let message = err.to_string();
        assert!(message.contains("'id'"), "{message}");
        assert!(message.contains("an integer"), "{message}");
        assert!(message.contains("'abc'"), "{message}");

        let blob = bind_column_value(&integer, EditValue::Blob { byte_length: 4096 })
            .expect_err("a binary cell has no bytes to write back");
        assert!(blob.to_string().contains("4096"), "{blob}");
    }

    #[test]
    fn only_whole_base_type_names_count_as_numbers() {
        for name in [
            "INTEGER",
            "int(11) unsigned",
            "bigint",
            "smallint",
            "serial",
            "int8",
            "yeaR",
        ] {
            assert_eq!(numeric_family(name), NumericFamily::Integer, "{name}");
        }
        for name in ["REAL", "double", "DECIMAL(10,2)", "numeric", "float8"] {
            assert_eq!(numeric_family(name), NumericFamily::Real, "{name}");
        }
        for name in [
            "TEXT",
            "varchar(255)",
            "POINT",
            "datetime",
            "",
            "unsigned big int",
        ] {
            assert_eq!(
                numeric_family(name),
                NumericFamily::Text,
                "{name} is in neither numeric family"
            );
        }
    }

    #[test]
    fn an_anchor_keeps_the_storage_class_the_engine_reported() {
        assert_eq!(
            bind_anchor_value(EditValue::Integer(9_007_199_254_740_993)).unwrap(),
            BindValue::Integer(9_007_199_254_740_993)
        );
        assert_eq!(
            bind_anchor_value(text("5")).unwrap(),
            BindValue::Text("5".to_string())
        );
        assert_eq!(bind_anchor_value(EditValue::Null).unwrap(), BindValue::Null);
        assert!(
            bind_anchor_value(EditValue::Blob { byte_length: 12 }).is_err(),
            "a grid cell of 12 bytes carries no bytes to match with"
        );
    }

    #[test]
    fn a_view_is_refused_before_any_statement_is_built() {
        let err = writable_target(
            "active",
            Some(SchemaObjectKind::View),
            vec![column("id", "INTEGER")],
            Vec::new(),
        )
        .expect_err("a view is read-only");
        assert!(err.to_string().contains("read-only"), "{err}");

        let missing = writable_target("ghost", None, Vec::new(), Vec::new())
            .expect_err("an unknown object is not writable");
        assert!(missing.to_string().contains("'ghost'"), "{missing}");

        assert!(
            writable_target("  ", Some(SchemaObjectKind::Table), Vec::new(), Vec::new()).is_err()
        );
    }

    #[test]
    fn an_update_anchors_on_the_primary_key_and_needs_no_check() {
        let request = UpdateRowRequest {
            table: "items".to_string(),
            values: pairs(&[("name", text("Ada"))]),
            anchor: pairs(&[("id", EditValue::Integer(4))]),
        };
        let plan =
            plan_update(SqlDialect::Sqlite, "items", &target(&["id"]), &request).expect("plan");

        assert_eq!(plan.sql, r#"UPDATE "items" SET "name" = ? WHERE "id" = ?"#);
        assert_eq!(
            plan.values,
            vec![BindValue::Text("Ada".to_string()), BindValue::Integer(4)]
        );
        assert!(
            plan.unique_row_check.is_none(),
            "a primary key is unique by construction"
        );
    }

    #[test]
    fn an_anchor_that_does_not_name_the_row_is_refused() {
        let request = UpdateRowRequest {
            table: "items".to_string(),
            values: pairs(&[("name", text("Ada"))]),
            anchor: BTreeMap::new(),
        };
        let err = plan_update(SqlDialect::Sqlite, "items", &target(&["id"]), &request)
            .expect_err("an empty anchor is a write to the whole table");
        assert!(err.to_string().contains("'id'"), "{err}");

        // A column that is not part of the key cannot stand in for one, even with
        // the key itself present.
        let request = UpdateRowRequest {
            anchor: pairs(&[("id", EditValue::Integer(4)), ("name", text("Ada"))]),
            ..request.clone()
        };
        let err = plan_update(SqlDialect::Sqlite, "items", &target(&["id"]), &request)
            .expect_err("a value column is not a key");
        assert!(err.to_string().contains("does not identify a row"), "{err}");

        let request = UpdateRowRequest {
            values: BTreeMap::new(),
            anchor: pairs(&[("id", EditValue::Integer(4))]),
            ..request.clone()
        };
        let err = plan_update(SqlDialect::Sqlite, "items", &target(&["id"]), &request)
            .expect_err("there is nothing to write");
        assert!(err.to_string().contains("no values to update"), "{err}");

        let request = UpdateRowRequest {
            values: pairs(&[("ghost", text("x"))]),
            ..request
        };
        let err = plan_update(SqlDialect::Sqlite, "items", &target(&["id"]), &request)
            .expect_err("a column the target does not have");
        assert!(err.to_string().contains("'ghost'"), "{err}");
    }

    #[test]
    fn a_table_without_a_key_anchors_on_the_whole_row_and_must_be_unique() {
        let keyless = target(&[]);
        let whole_row = pairs(&[
            ("id", EditValue::Integer(1)),
            ("name", text("Ada")),
            ("score", EditValue::Null),
        ]);
        let request = UpdateRowRequest {
            table: "items".to_string(),
            values: pairs(&[("name", text("A."))]),
            anchor: whole_row,
        };
        let plan = plan_update(SqlDialect::MySql, "items", &keyless, &request).expect("plan");

        assert_eq!(
            plan.sql,
            "UPDATE `items` SET `name` = ? WHERE `id` = ? AND `name` = ? AND `score` IS NULL"
        );
        // A NULL in the anchor is named by `IS NULL`, which takes no placeholder:
        // the bound values are exactly the two the clause asks for.
        assert_eq!(
            plan.values,
            vec![
                BindValue::Text("A.".to_string()),
                BindValue::Integer(1),
                BindValue::Text("Ada".to_string()),
            ]
        );
        let check = plan
            .unique_row_check
            .expect("a keyless row write must prove it names one row");
        assert_eq!(
            check.sql,
            "SELECT 1 FROM `items` WHERE `id` = ? AND `name` = ? AND `score` IS NULL LIMIT 2"
        );
        assert_eq!(
            check.values,
            vec![BindValue::Integer(1), BindValue::Text("Ada".to_string())]
        );

        let request = UpdateRowRequest {
            anchor: pairs(&[("id", EditValue::Integer(1))]),
            ..request.clone()
        };
        let err = plan_update(SqlDialect::MySql, "items", &keyless, &request)
            .expect_err("a partial whole-row anchor is not a row");
        assert!(err.to_string().contains("'name'"), "{err}");
    }

    #[test]
    fn a_delete_is_one_statement_anchored_on_the_key() {
        let plan = plan_delete(
            SqlDialect::Sqlite,
            "items",
            &target(&["id"]),
            &pairs(&[("id", EditValue::Integer(4))]),
        )
        .expect("plan");
        assert_eq!(plan.sql, r#"DELETE FROM "items" WHERE "id" = ?"#);
        assert_eq!(plan.values, vec![BindValue::Integer(4)]);
        assert!(plan.unique_row_check.is_none());
    }

    #[test]
    fn a_delete_that_stops_says_how_many_rows_it_had_already_removed() {
        let one = delete_stopped_here(1, &ConnectorError::Other("FOREIGN KEY failed".to_string()));
        assert!(
            one.to_string()
                .contains("1 row of the selection was already deleted"),
            "{one}"
        );
        let many = delete_stopped_here(4, &ConnectorError::Other("FOREIGN KEY failed".to_string()));
        assert!(
            many.to_string()
                .contains("4 rows of the selection were already deleted"),
            "{many}"
        );
        assert!(
            many.to_string().contains("FOREIGN KEY failed"),
            "the engine's own reason is not replaced by the count: {many}"
        );
    }

    #[test]
    fn an_insert_names_its_columns_and_leaves_the_rest_to_the_engine() {
        let values = pairs(&[("score", text("1.5"))]);
        let plan =
            plan_insert(SqlDialect::MySql, "items", &target(&["id"]), &values).expect("plan");
        assert_eq!(plan.sql, "INSERT INTO `items` (`score`) VALUES (?)");
        assert_eq!(plan.values, vec![BindValue::Real(1.5)]);

        let err = plan_insert(
            SqlDialect::MySql,
            "items",
            &target(&["id"]),
            &BTreeMap::new(),
        )
        .expect_err("a row with nothing in it is not a row");
        assert!(err.to_string().contains("no values to insert"), "{err}");
    }

    #[test]
    fn every_identifier_that_reaches_sql_is_quoted_by_its_engine() {
        let hostile = WriteTarget::new(
            vec![column("odd\"column", "TEXT"), column("id", "INTEGER")],
            vec!["id".to_string()],
        );
        let values = pairs(&[("odd\"column", text("safe"))]);
        let plan = plan_insert(SqlDialect::Sqlite, "odd\"table", &hostile, &values).expect("plan");
        assert_eq!(
            plan.sql,
            r#"INSERT INTO "odd""table" ("odd""column") VALUES (?)"#
        );

        let request = UpdateRowRequest {
            table: "odd\"table".to_string(),
            values,
            anchor: pairs(&[("id", EditValue::Integer(1))]),
        };
        let plan = plan_update(SqlDialect::Sqlite, "odd\"table", &hostile, &request).expect("plan");
        assert_eq!(
            plan.sql,
            r#"UPDATE "odd""table" SET "odd""column" = ? WHERE "id" = ?"#
        );
    }

    #[test]
    fn a_null_in_the_anchor_is_named_with_is_null_and_binds_nothing() {
        let keyless = target(&[]);
        let request = UpdateRowRequest {
            table: "items".to_string(),
            values: pairs(&[("score", text("1.5"))]),
            anchor: pairs(&[
                ("id", EditValue::Integer(1)),
                ("name", text("Ada")),
                ("score", EditValue::Null),
            ]),
        };
        let plan = plan_update(SqlDialect::Sqlite, "items", &keyless, &request).expect("plan");

        assert_eq!(
            plan.sql,
            r#"UPDATE "items" SET "score" = ? WHERE "id" = ? AND "name" = ? AND "score" IS NULL"#
        );
        assert_eq!(
            plan.values,
            vec![
                BindValue::Real(1.5),
                BindValue::Integer(1),
                BindValue::Text("Ada".to_string()),
            ],
            "one placeholder per bound value, and the NULL contributes none"
        );
        let check = plan
            .unique_row_check
            .expect("a keyless anchor must prove it names one row");
        assert_eq!(
            check.sql,
            r#"SELECT 1 FROM "items" WHERE "id" = ? AND "name" = ? AND "score" IS NULL LIMIT 2"#
        );
        assert_eq!(
            check.values,
            vec![BindValue::Integer(1), BindValue::Text("Ada".to_string())]
        );
    }

    #[test]
    fn a_composite_key_pairs_every_value_with_its_own_column() {
        let composite = WriteTarget::new(
            vec![
                column("a", "INTEGER"),
                column("b", "INTEGER"),
                column("note", "TEXT"),
            ],
            vec!["a".to_string(), "b".to_string()],
        );
        let request = UpdateRowRequest {
            table: "pairs".to_string(),
            values: pairs(&[("note", text("written"))]),
            // The request is a map, so it carries no order of its own: the values
            // are read by column name, and a `(1, 2)` row can never be written as
            // if it were the `(2, 1)` one.
            anchor: pairs(&[("b", EditValue::Integer(2)), ("a", EditValue::Integer(1))]),
        };
        let plan = plan_update(SqlDialect::MySql, "pairs", &composite, &request).expect("plan");

        assert_eq!(
            plan.sql,
            "UPDATE `pairs` SET `note` = ? WHERE `a` = ? AND `b` = ?"
        );
        assert_eq!(
            plan.values,
            vec![
                BindValue::Text("written".to_string()),
                BindValue::Integer(1),
                BindValue::Integer(2),
            ]
        );
        assert!(
            plan.unique_row_check.is_none(),
            "a composite key is unique by construction too"
        );
    }

    #[test]
    fn the_wire_value_reads_exactly_what_the_grid_sent() {
        for json in [
            r#"{"type":"integer","value":"9007199254740993"}"#,
            r#"{"type":"real","value":"NaN"}"#,
            r#"{"type":"real","value":"-Infinity"}"#,
            r#"{"type":"text","value":"42"}"#,
            r#"{"type":"null"}"#,
        ] {
            let value: EditValue = serde_json::from_str(json).expect("the grid's own shape");
            assert_eq!(serde_json::to_string(&value).unwrap(), json);
        }
        assert!(
            serde_json::from_str::<EditValue>(r#"{"type":"integer","value":"x"}"#).is_err(),
            "an integer cell that is not an integer is refused at the boundary"
        );
    }
}
