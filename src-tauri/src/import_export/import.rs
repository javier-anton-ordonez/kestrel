//! Importing CSV/JSON text into a table — KES-10.
//!
//! The webview reads the chosen file (`<input type="file">`, UI in another
//! turn) and sends its **text**; parsing lives here so the product has exactly
//! one CSV/JSON parser (decision D5). The column mapping arrives explicitly
//! from the UI ([`ImportColumnMap`]): which file column feeds which table
//! column is a decision the backend never guesses, and a file column the mapping
//! ignores never reaches the table — it does not even need to exist in it.
//!
//! [`preview_import`] parses without writing anything so the UI can build the
//! mapping from the file's real columns; [`import_rows`] parses again, applies
//! the mapping and inserts row by row through the existing write path
//! (`db::write::run_insert_row`), off the UI thread.
//!
//! Design and rationale: `docs/adr-007-import-export.md`.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::config::ConnectionEntry;
use crate::db::write::{EditValue, InsertRowRequest, run_insert_row};
use crate::import_export::FileFormat;

/// One file column and the table column it feeds.
///
/// `target` `null` (or absent) skips the file column entirely: its values are
/// never inserted, which is also why an ignored column may be a name the table
/// does not have at all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportColumnMap {
    /// The column as the file itself spells it (CSV header, JSON key).
    pub source: String,
    pub target: Option<String>,
}

/// Everything the backend needs to import one file's text into one table.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportRequest {
    pub table: String,
    pub format: FileFormat,
    /// The whole file content, as the webview read it.
    pub content: String,
    pub mapping: Vec<ImportColumnMap>,
}

/// The file's own columns and data-row count — what the mapping UI needs.
///
/// Returned by [`preview_import`] before any write: the frontend must not parse
/// CSV itself to know which columns to offer in the dropdowns.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    pub columns: Vec<String>,
    pub row_count: usize,
}

/// How the import ended: always the counts, plus the first row that failed.
///
/// The contract the UI reads (C4):
///
/// - `Ok` with `error: None` — every row was inserted;
/// - `Ok` with `error: Some` — the import stopped at `failed_row` (1-based
///   among the file's data rows) and **`imported_rows` rows are already in the
///   table**: each row commits on its own (there is no transaction across
///   `run_insert_row` calls), so the count is what a retry has to work with;
/// - `Err` — nothing was attempted: the file could not be parsed or the
///   mapping does not resolve.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSummary {
    pub table: String,
    pub total_rows: usize,
    pub imported_rows: usize,
    pub failed_row: Option<usize>,
    pub error: Option<String>,
}

/// A parsed import file: its columns, and one value per column per row.
///
/// `Some(text)` is a value, `None` is NULL. A CSV field is a NULL exactly when
/// it is empty — the one ambiguity CSV cannot avoid (an empty string and a NULL
/// are the same bytes), which is why the export writes a NULL as an empty field
/// and reads it back as one.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedFile {
    pub columns: Vec<String>,
    pub rows: Vec<BTreeMap<String, Option<String>>>,
}

/// Parse import text in either format, without touching any database.
///
/// Values stay text (or NULL) on purpose: which engine type each becomes is
/// decided by `db::write::bind_column_value` from the **table column** the
/// mapping names, exactly like a cell typed into the grid — so `42` lands in an
/// `INTEGER` column as an integer and in a `TEXT` column as `'42'`.
pub fn parse_import(format: FileFormat, content: &str) -> Result<ParsedFile, String> {
    let content = content.strip_prefix('\u{feff}').unwrap_or(content);
    match format {
        FileFormat::Csv => parse_csv(content),
        FileFormat::Json => parse_json(content),
    }
}

fn parse_csv(content: &str) -> Result<ParsedFile, String> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .from_reader(content.as_bytes());
    let mut records = reader.records();
    let header = records
        .next()
        .ok_or_else(|| "the CSV file has no header row".to_string())?
        .map_err(|err| err.to_string())?;
    let columns: Vec<String> = header.iter().map(str::to_string).collect();

    let mut seen: HashSet<&str> = HashSet::with_capacity(columns.len());
    for column in &columns {
        if !seen.insert(column.as_str()) {
            return Err(format!(
                "the CSV file has column '{column}' twice: it cannot be mapped unambiguously"
            ));
        }
    }

    let mut rows = Vec::new();
    for record in records {
        let record = record.map_err(|err| err.to_string())?;
        let mut row = BTreeMap::new();
        for (position, field) in record.iter().enumerate() {
            let value = if field.is_empty() {
                None
            } else {
                Some(field.to_string())
            };
            row.insert(columns[position].clone(), value);
        }
        rows.push(row);
    }
    Ok(ParsedFile { columns, rows })
}

fn parse_json(content: &str) -> Result<ParsedFile, String> {
    let elements: Vec<serde_json::Value> = serde_json::from_str(content)
        .map_err(|err| format!("the JSON file must be an array of objects: {err}"))?;

    let mut columns: Vec<String> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut rows = Vec::with_capacity(elements.len());
    for (index, element) in elements.iter().enumerate() {
        let row_number = index + 1;
        let object = element
            .as_object()
            .ok_or_else(|| format!("row {row_number} of the JSON file is not an object"))?;
        let mut row = BTreeMap::new();
        for (key, value) in object {
            if seen.insert(key.as_str()) {
                columns.push(key.clone());
            }
            row.insert(key.clone(), json_value(row_number, key, value)?);
        }
        rows.push(row);
    }
    Ok(ParsedFile { columns, rows })
}

/// One JSON value as the text an insert will bind.
///
/// A nested container is refused with its place: a single column cannot hold
/// it, and silently stringifying it would store something the user never wrote.
fn json_value(row: usize, key: &str, value: &serde_json::Value) -> Result<Option<String>, String> {
    match value {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::String(text) => Ok(Some(text.clone())),
        serde_json::Value::Number(number) => Ok(Some(number.to_string())),
        serde_json::Value::Bool(flag) => Ok(Some(flag.to_string())),
        serde_json::Value::Array(_) => Err(format!(
            "row {row}, column '{key}': an array cannot be written into a single column"
        )),
        serde_json::Value::Object(_) => Err(format!(
            "row {row}, column '{key}': a nested object cannot be written into a single column"
        )),
    }
}

/// The mapping as it will be applied — file column → table column — with every
/// entry checked against the file's own columns first.
///
/// Resolving up front is what makes a bad mapping a legible error *before* any
/// row is inserted, instead of a partial import of rows that happened to come
/// first.
fn mapping_plan<'a>(
    parsed: &ParsedFile,
    mapping: &'a [ImportColumnMap],
) -> Result<Vec<(&'a str, &'a str)>, String> {
    if mapping.iter().all(|entry| entry.target.is_none()) {
        return Err("the mapping ignores every column: nothing would be imported".to_string());
    }
    let mut plan = Vec::with_capacity(mapping.len());
    let mut sources: HashSet<&str> = HashSet::with_capacity(mapping.len());
    let mut targets: BTreeMap<&str, &str> = BTreeMap::new();
    for entry in mapping {
        let Some(target) = entry.target.as_deref() else {
            continue;
        };
        if !parsed.columns.contains(&entry.source) {
            let available = if parsed.columns.is_empty() {
                "the file has no columns at all".to_string()
            } else {
                parsed.columns.join(", ")
            };
            return Err(format!(
                "the file has no column '{}' (its columns are: {available})",
                entry.source
            ));
        }
        if !sources.insert(entry.source.as_str()) {
            return Err(format!(
                "column '{}' of the file is mapped twice",
                entry.source
            ));
        }
        if let Some(previous) = targets.insert(target, entry.source.as_str()) {
            return Err(format!(
                "columns '{previous}' and '{}' of the file both map to table column '{target}'",
                entry.source
            ));
        }
        plan.push((entry.source.as_str(), target));
    }
    Ok(plan)
}

/// The insert values one parsed row produces under the mapping.
///
/// A mapped column this row does not carry (a JSON object without that key) is
/// left out rather than sent as NULL, so the engine applies its `DEFAULT` — the
/// same rule as a column the grid's insert request never mentions.
fn mapped_row(
    row: &BTreeMap<String, Option<String>>,
    plan: &[(&str, &str)],
) -> BTreeMap<String, EditValue> {
    let mut values = BTreeMap::new();
    for (source, target) in plan {
        if let Some(cell) = row.get(*source) {
            values.insert(target.to_string(), cell_edit_value(cell));
        }
    }
    values
}

fn cell_edit_value(cell: &Option<String>) -> EditValue {
    match cell {
        None => EditValue::Null,
        Some(text) => EditValue::Text(text.clone()),
    }
}

/// The file's columns and row count, parsed without writing — the input the
/// mapping UI is built from.
pub fn run_preview_import(format: FileFormat, content: &str) -> Result<ImportPreview, String> {
    let parsed = parse_import(format, content)?;
    Ok(ImportPreview {
        columns: parsed.columns,
        row_count: parsed.rows.len(),
    })
}

/// Parse, map and insert one file's text into one table, row by row.
///
/// Each row goes through `db::write::run_insert_row` — the same path the grid
/// uses, with its column-type parsing, identifier quoting and view refusals
/// intact — and the first row the engine refuses stops the import (see
/// [`ImportSummary`] for the reporting contract).
pub fn run_import_rows(
    entry: &ConnectionEntry,
    request: &ImportRequest,
) -> Result<ImportSummary, String> {
    let parsed = parse_import(request.format, &request.content)?;
    let plan = mapping_plan(&parsed, &request.mapping)?;
    let total_rows = parsed.rows.len();
    let mut imported_rows = 0;
    for (index, row) in parsed.rows.iter().enumerate() {
        let insert = InsertRowRequest {
            table: request.table.clone(),
            values: mapped_row(row, &plan),
        };
        if let Err(message) = run_insert_row(entry, &insert) {
            let failed_row = index + 1;
            return Ok(ImportSummary {
                table: request.table.clone(),
                total_rows,
                imported_rows,
                failed_row: Some(failed_row),
                error: Some(format!("row {failed_row} of {total_rows}: {message}")),
            });
        }
        imported_rows += 1;
    }
    Ok(ImportSummary {
        table: request.table.clone(),
        total_rows,
        imported_rows,
        failed_row: None,
        error: None,
    })
}

/// Parse an import file and report its columns, without writing anything.
#[tauri::command]
pub async fn preview_import(format: FileFormat, content: String) -> Result<ImportPreview, String> {
    tauri::async_runtime::spawn_blocking(move || run_preview_import(format, &content))
        .await
        .map_err(|err| format!("import preview task failed: {err}"))?
}

/// Import a file's text into a table through the explicit column mapping.
#[tauri::command]
pub async fn import_rows(
    config: ConnectionEntry,
    request: ImportRequest,
) -> Result<ImportSummary, String> {
    tauri::async_runtime::spawn_blocking(move || run_import_rows(&config, &request))
        .await
        .map_err(|err| format!("import task failed: {err}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, Option<&str>)]) -> Vec<ImportColumnMap> {
        pairs
            .iter()
            .map(|(source, target)| ImportColumnMap {
                source: source.to_string(),
                target: target.map(str::to_string),
            })
            .collect()
    }

    #[test]
    fn preview_reports_the_real_columns_and_row_count_of_each_format() {
        let csv =
            run_preview_import(FileFormat::Csv, "id,nombre\n1,ana\n2,bea\n").expect("csv preview");
        assert_eq!(csv.columns, vec!["id", "nombre"]);
        assert_eq!(csv.row_count, 2);

        let json = run_preview_import(FileFormat::Json, r#"[{"id":1,"nombre":"ana"},{"id":2}]"#)
            .expect("json preview");
        assert_eq!(
            json.columns,
            vec!["id", "nombre"],
            "union of the object keys"
        );
        assert_eq!(json.row_count, 2);
    }

    #[test]
    fn a_byte_order_mark_is_not_part_of_the_first_column_name() {
        let preview = run_preview_import(FileFormat::Csv, "\u{feff}id\n1\n").expect("preview");
        assert_eq!(preview.columns, vec!["id"]);
    }

    #[test]
    fn files_that_cannot_be_imported_say_why_and_where() {
        let empty = parse_import(FileFormat::Csv, "").expect_err("no header");
        assert!(empty.contains("header row"), "{empty}");

        let ragged = parse_import(FileFormat::Csv, "a,b\n1\n").expect_err("ragged");
        assert!(ragged.contains("2 fields"), "{ragged}");

        let object = parse_import(FileFormat::Json, r#"{"id":1}"#).expect_err("not an array");
        assert!(object.contains("array of objects"), "{object}");

        let scalar = parse_import(FileFormat::Json, "[1,2]").expect_err("not objects");
        assert!(scalar.contains("row 1"), "{scalar}");
        assert!(scalar.contains("not an object"), "{scalar}");

        let nested = parse_import(FileFormat::Json, r#"[{"a":1},{"a":{"b":2}}]"#)
            .expect_err("nested object");
        assert!(nested.contains("row 2"), "{nested}");
        assert!(nested.contains("'a'"), "{nested}");
        assert!(nested.contains("nested object"), "{nested}");
    }

    #[test]
    fn the_mapping_resolves_against_the_file_columns_before_anything_is_written() {
        let parsed = parse_import(FileFormat::Csv, "a,b\n1,2\n").expect("parse");
        let mapping = map(&[("a", Some("x")), ("b", None)]);
        let plan = mapping_plan(&parsed, &mapping).expect("plan");
        assert_eq!(
            plan,
            vec![("a", "x")],
            "an ignored column leaves no plan entry"
        );

        let bad_source =
            mapping_plan(&parsed, &map(&[("c", Some("x"))])).expect_err("the file has no column c");
        assert!(bad_source.contains("'c'"), "{bad_source}");
        assert!(bad_source.contains("its columns are: a, b"), "{bad_source}");

        let duplicated_target = mapping_plan(&parsed, &map(&[("a", Some("x")), ("b", Some("x"))]))
            .expect_err("two file columns cannot feed one table column");
        assert!(
            duplicated_target.contains("both map to table column 'x'"),
            "{duplicated_target}"
        );

        let duplicated_source = mapping_plan(&parsed, &map(&[("a", Some("x")), ("a", Some("y"))]))
            .expect_err("one file column cannot be mapped twice");
        assert!(
            duplicated_source.contains("mapped twice"),
            "{duplicated_source}"
        );

        let all_ignored = mapping_plan(&parsed, &map(&[("a", None), ("b", None)]))
            .expect_err("nothing would be imported");
        assert!(
            all_ignored.contains("ignores every column"),
            "{all_ignored}"
        );

        let empty_mapping =
            mapping_plan(&parsed, &[]).expect_err("an empty mapping imports nothing");
        assert!(
            empty_mapping.contains("ignores every column"),
            "{empty_mapping}"
        );
    }

    #[test]
    fn an_ignored_column_never_becomes_an_insert_value() {
        let parsed =
            parse_import(FileFormat::Csv, "nombre,nota,quota\nana,interna,99\n").expect("parse");
        let mapping = map(&[("nombre", Some("name")), ("nota", None)]);
        let plan = mapping_plan(&parsed, &mapping).expect("plan");
        let row = &parsed.rows[0];
        assert_eq!(
            mapped_row(row, &plan).keys().collect::<Vec<_>>(),
            vec!["name"],
            "the ignored file column is not inserted and the unmapped table column keeps its default"
        );

        let json = parse_import(FileFormat::Json, r#"[{"nombre":"bea","nota":"interna"}]"#)
            .expect("parse");
        let json_mapping = map(&[("nombre", Some("name")), ("nota", None)]);
        let plan = mapping_plan(&json, &json_mapping).expect("plan");
        assert_eq!(
            mapped_row(&json.rows[0], &plan),
            BTreeMap::from([("name".to_string(), EditValue::Text("bea".to_string()))])
        );
    }

    #[test]
    fn a_null_stays_a_null_and_json_absence_stays_absent() {
        let parsed = parse_import(FileFormat::Csv, "a,b\n,2\n").expect("parse");
        assert_eq!(
            mapped_row(&parsed.rows[0], &[("a", "a"), ("b", "b")]),
            BTreeMap::from([
                ("a".to_string(), EditValue::Null),
                ("b".to_string(), EditValue::Text("2".to_string())),
            ]),
            "an empty CSV field is a NULL, not an empty string"
        );

        let json = parse_import(FileFormat::Json, r#"[{"a":null}]"#).expect("parse");
        assert_eq!(
            mapped_row(&json.rows[0], &[("a", "a"), ("b", "b")]),
            BTreeMap::from([("a".to_string(), EditValue::Null)]),
            "an explicit JSON null is a NULL; a key the object does not carry is left out \
             so the engine default applies"
        );
    }
}
