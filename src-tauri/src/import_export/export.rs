//! Exporting rows to CSV/JSON files — KES-10.
//!
//! Two routes, one writer. [`run_export_grid`] writes the rows the webview
//! already holds (the on-screen grid page with its filter and sort applied, or
//! a query result); [`run_export_table`] reads a whole table back itself,
//! paging through bounded pages until nothing is left. Both routes drive the
//! same [`RowSink`] implementations, so the CSV escaping contract (C5) is
//! written and tested once and cannot drift between them. Design and rationale:
//! `docs/adr-007-import-export.md`.
//!
//! Every file lands under [`exports_dir`] with a slug of the caller's context
//! and a timestamp, and never overwrites another export. The command returns
//! the absolute path, which is the feedback v1 shows in place of a file dialog
//! (the app has no dialog plugin; decision D2 of the ticket).

use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, ErrorKind, Write};
use std::path::{Path, PathBuf};

use chrono::Local;
use serde::{Deserialize, Serialize};

use crate::config::{ConnectionEntry, friendly_error, kestrel_config_dir};
use crate::db::connect as db_connect;
use crate::db::connector::real_cell_text;
use crate::db::{ColumnFilter, MAX_TABLE_PAGE_SIZE, TableCell, TablePageRequest, TableSort};
use crate::import_export::FileFormat;

/// A finished export: the absolute path of the file and the rows it holds.
///
/// This is the whole export feedback (C4): the UI shows `rowCount` and offers
/// `path` for opening/copying. A failed export returns `Err` instead and
/// removes its incomplete file, so `path` always points at a complete one.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResult {
    pub path: String,
    pub row_count: u64,
}

/// The rows the webview is already showing, ready to be written to a file.
///
/// The rows travel in the exact [`TableCell`] shape the grid and `run_query`
/// responses use, so the UI echoes back what it received: what is exported is
/// what is on screen — the same filter and sort the backend already applied,
/// with no second query that could drift from it.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GridExportRequest {
    pub format: FileFormat,
    /// Names the file: a slug of it plus a timestamp becomes the file name.
    pub context: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<TableCell>>,
}

/// A whole table (or view) to be read back and written to a file.
///
/// `sort` and `filters` are the grid's own request parts; omitted, the export is
/// the complete table in the engine's deterministic order.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableExportRequest {
    pub table: String,
    pub format: FileFormat,
    pub context: String,
    #[serde(default)]
    pub sort: Option<TableSort>,
    #[serde(default)]
    pub filters: Vec<ColumnFilter>,
}

/// Where every export file is written: `<kestrel config dir>/exports/`.
///
/// Same precedent as `queries/` (KES-9): the backend owns the path, no dialog
/// plugin, and the command hands the absolute path back to the UI.
pub(crate) fn exports_dir() -> PathBuf {
    kestrel_config_dir().join("exports")
}

/// A destination for exported rows, in either file format.
///
/// Both export routes speak in whole blocks of [`TableCell`]s: the grid route
/// once (everything the webview sent), the table route once per bounded page.
/// The header/array framing belongs to the sink, which is what lets the table
/// route call it repeatedly without repeating itself.
trait RowSink {
    fn write_rows(&mut self, columns: &[String], rows: &[Vec<TableCell>]) -> Result<(), String>;
    fn finish(&mut self) -> Result<(), String>;
}

fn ensure_row_width(row: &[TableCell], expected: usize, position: usize) -> Result<(), String> {
    if row.len() != expected {
        return Err(format!(
            "row {position} has {} values but the export expects {expected}",
            row.len()
        ));
    }
    Ok(())
}

/// The single CSV writer of the application (decision D1).
///
/// Every byte of CSV Kestrel produces comes from here, whichever route asked
/// for it: `run_export_grid` calls it once with the on-screen rows,
/// `run_export_table` once per 1,000-row page until the table ends. The header
/// is written on the first call only, so page two cannot restate page one's.
struct CsvSink<W: Write> {
    writer: csv::Writer<W>,
    header_written: bool,
}

impl<W: Write> CsvSink<W> {
    fn new(inner: W) -> Self {
        Self {
            writer: csv::WriterBuilder::new()
                .terminator(csv::Terminator::Any(b'\n'))
                .from_writer(inner),
            header_written: false,
        }
    }
}

impl<W: Write> RowSink for CsvSink<W> {
    fn write_rows(&mut self, columns: &[String], rows: &[Vec<TableCell>]) -> Result<(), String> {
        if !self.header_written {
            self.writer
                .write_record(columns)
                .map_err(|err| format!("cannot write the CSV header: {err}"))?;
            self.header_written = true;
        }
        for (index, row) in rows.iter().enumerate() {
            ensure_row_width(row, columns.len(), index + 1)?;
            let fields: Vec<String> = row.iter().map(csv_field).collect();
            self.writer
                .write_record(&fields)
                .map_err(|err| format!("cannot write the CSV file: {err}"))?;
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<(), String> {
        self.writer
            .flush()
            .map_err(|err| format!("cannot flush the CSV file: {err}"))
    }
}

/// One cell as its CSV field: NULL is the empty field, everything else is text
/// (the `csv` writer quotes it only when the text needs it).
fn csv_field(cell: &TableCell) -> String {
    match cell {
        TableCell::Null => String::new(),
        TableCell::Integer(value) => value.to_string(),
        TableCell::Real(value) => real_cell_text(*value),
        TableCell::Text(value) => value.clone(),
        TableCell::Blob { byte_length } => blob_placeholder(*byte_length),
    }
}

/// JSON writer: `[` + one compact object per line + `]`.
///
/// One object per line is what makes a JSON export diffable (decision D4); the
/// column order of the result is kept, which a `serde_json::Map` would not do
/// (it is a `BTreeMap`, alphabetized).
struct JsonSink<W: Write> {
    writer: W,
    row_written: bool,
}

impl<W: Write> JsonSink<W> {
    fn new(inner: W) -> Self {
        Self {
            writer: inner,
            row_written: false,
        }
    }
}

impl<W: Write> RowSink for JsonSink<W> {
    fn write_rows(&mut self, columns: &[String], rows: &[Vec<TableCell>]) -> Result<(), String> {
        for (index, row) in rows.iter().enumerate() {
            ensure_row_width(row, columns.len(), index + 1)?;
            if self.row_written {
                self.writer
                    .write_all(b",\n")
                    .map_err(|err| format!("cannot write the JSON file: {err}"))?;
            } else {
                self.writer
                    .write_all(b"[\n")
                    .map_err(|err| format!("cannot write the JSON file: {err}"))?;
                self.row_written = true;
            }
            let line = json_row(columns, row)?;
            self.writer
                .write_all(b"  ")
                .and_then(|_| self.writer.write_all(line.as_bytes()))
                .map_err(|err| format!("cannot write the JSON file: {err}"))?;
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<(), String> {
        let closing: &[u8] = if self.row_written { b"\n]\n" } else { b"[]\n" };
        self.writer
            .write_all(closing)
            .and_then(|_| self.writer.flush())
            .map_err(|err| format!("cannot finish the JSON file: {err}"))
    }
}

/// One row as a compact JSON object, `{"column":value,…}`, in column order.
fn json_row(columns: &[String], row: &[TableCell]) -> Result<String, String> {
    let mut line = String::from("{");
    for (index, (column, cell)) in columns.iter().zip(row).enumerate() {
        if index > 0 {
            line.push(',');
        }
        line.push_str(&serde_json::to_string(column).map_err(|err| err.to_string())?);
        line.push(':');
        line.push_str(&json_cell(cell));
    }
    line.push('}');
    Ok(line)
}

/// One cell as its JSON value: NULL is `null`, integers and reals are JSON
/// numbers (the file is read by tools, not by JavaScript's 2^53 limit), and the
/// reals JSON cannot represent keep the explicit tokens the grid shows.
fn json_cell(cell: &TableCell) -> String {
    match cell {
        TableCell::Null => "null".to_string(),
        TableCell::Integer(value) => value.to_string(),
        TableCell::Real(value) => serde_json::Number::from_f64(*value)
            .map(|number| number.to_string())
            .unwrap_or_else(|| json_text(&real_cell_text(*value))),
        TableCell::Text(value) => json_text(value),
        TableCell::Blob { byte_length } => json_text(&blob_placeholder(*byte_length)),
    }
}

fn json_text(text: &str) -> String {
    serde_json::Value::String(text.to_string()).to_string()
}

/// A BLOB crosses the grid as a length, never as bytes, so both formats write
/// the same placeholder the grid itself shows; a byte-exact export would need a
/// read path the IPC model deliberately does not have (see `TableCell`).
fn blob_placeholder(byte_length: usize) -> String {
    format!("<blob: {byte_length} bytes>")
}

/// The column list a file is written with: never empty, never repeated.
///
/// `SELECT *` over a join reports one name per matching column, and a JSON
/// object cannot carry a key twice — the later value would silently replace the
/// earlier one. A repeat gets a `_2`, `_3`… suffix (skipping names the result
/// already uses), so the file keeps every column and stays importable.
fn columns_for_export(columns: &[String]) -> Result<Vec<String>, String> {
    if columns.is_empty() {
        return Err("there are no columns to export".to_string());
    }
    let mut used: HashSet<String> = HashSet::with_capacity(columns.len());
    let mut unique = Vec::with_capacity(columns.len());
    for name in columns {
        let unique_name = if used.contains(name) {
            let mut suffix = 2;
            loop {
                let candidate = format!("{name}_{suffix}");
                if !used.contains(&candidate) {
                    break candidate;
                }
                suffix += 1;
            }
        } else {
            name.clone()
        };
        used.insert(unique_name.clone());
        unique.push(unique_name);
    }
    Ok(unique)
}

/// Create this export's file: `<slug>-<timestamp>.<ext>`, never an overwrite.
///
/// `create_new` is the actual guarantee; the `AlreadyExists` retry with a
/// numeric tail is what makes a collision within the same second produce
/// `…-143042-1.csv` instead of clobbering `…-143042.csv`.
fn create_export_file(
    out_dir: &Path,
    context: &str,
    format: FileFormat,
) -> Result<(PathBuf, File), String> {
    std::fs::create_dir_all(out_dir)
        .map_err(|err| format!("cannot create {}: {err}", out_dir.display()))?;
    let slug = slugify(context);
    let stamp = Local::now().format("%Y%m%d-%H%M%S");
    let extension = format.extension();
    let mut attempt = 0u32;
    loop {
        let name = match attempt {
            0 => format!("{slug}-{stamp}.{extension}"),
            _ => format!("{slug}-{stamp}-{attempt}.{extension}"),
        };
        let path = out_dir.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(err) if err.kind() == ErrorKind::AlreadyExists => attempt += 1,
            Err(err) => return Err(format!("cannot create {}: {err}", path.display())),
        }
    }
}

/// A file-name-safe form of the export context: lowercase ASCII, every run of
/// other characters collapsed into one `-`, bounded so a long query name cannot
/// exceed the filesystem's component limit. Nothing to slug → `export`.
fn slugify(context: &str) -> String {
    let mut slug = String::with_capacity(context.len());
    let mut pending_separator = false;
    for character in context.chars() {
        let character = character.to_ascii_lowercase();
        if character.is_ascii_alphanumeric() {
            if pending_separator && !slug.is_empty() {
                slug.push('-');
            }
            slug.push(character);
            pending_separator = false;
        } else {
            pending_separator = true;
        }
    }
    slug.truncate(40);
    if slug.is_empty() {
        "export".to_string()
    } else {
        slug
    }
}

/// Run one export end to end: create the file, feed the rows, and only keep a
/// file that was finished.
///
/// On any failure the incomplete file is removed and its path is reported in
/// the error: a truncated CSV that looks complete is worse than no file, and
/// the error still says where the export was being written (C4).
fn write_export<F>(
    out_dir: &Path,
    context: &str,
    format: FileFormat,
    feed: F,
) -> Result<ExportResult, String>
where
    F: FnOnce(&mut dyn RowSink) -> Result<u64, String>,
{
    let (path, file) = create_export_file(out_dir, context, format)?;
    let mut sink: Box<dyn RowSink> = match format {
        FileFormat::Csv => Box::new(CsvSink::new(BufWriter::new(file))),
        FileFormat::Json => Box::new(JsonSink::new(BufWriter::new(file))),
    };
    let outcome = feed(&mut *sink).and_then(|row_count| sink.finish().map(|()| row_count));
    drop(sink);
    let row_count = match outcome {
        Ok(row_count) => row_count,
        Err(message) => {
            std::fs::remove_file(&path).ok();
            return Err(format!(
                "{message} (the incomplete export was removed: {})",
                path.display()
            ));
        }
    };
    let absolute = path.canonicalize().unwrap_or_else(|_| path.clone());
    Ok(ExportResult {
        path: absolute.to_string_lossy().into_owned(),
        row_count,
    })
}

/// Write the rows the webview holds (on-screen grid page or query result) to
/// `exports_dir()` in the requested format.
pub fn run_export_grid(
    request: &GridExportRequest,
    out_dir: &Path,
) -> Result<ExportResult, String> {
    let columns = columns_for_export(&request.columns)?;
    write_export(out_dir, &request.context, request.format, |sink| {
        sink.write_rows(&columns, &request.rows)?;
        Ok(request.rows.len() as u64)
    })
}

/// Read a whole table (or view) back through bounded pages and write it to
/// `exports_dir()` in the requested format.
///
/// One connection serves every page: reopening per page would make a MySQL
/// export pay a handshake per 1,000 rows. The next offset comes from the page
/// itself (`offset + rows`) because a stale request is clamped by the engine,
/// and the loop stops on the first short or empty page or once the reported
/// count is exhausted — so an empty table still yields its header.
pub fn run_export_table(
    entry: &ConnectionEntry,
    request: &TableExportRequest,
    out_dir: &Path,
) -> Result<ExportResult, String> {
    let db_config = entry
        .to_db_config()
        .map_err(|err| format!("{}: {err}", entry.engine.as_str()))?;
    let mut connector = db_connect(db_config).map_err(|err| friendly_error(entry, err))?;

    write_export(out_dir, &request.context, request.format, |sink| {
        let mut columns = Vec::new();
        let mut offset = 0u64;
        let mut written = 0u64;
        loop {
            let page = connector
                .table_page(&TablePageRequest {
                    table: request.table.clone(),
                    offset,
                    limit: MAX_TABLE_PAGE_SIZE,
                    sort: request.sort.clone(),
                    filters: request.filters.clone(),
                })
                .map_err(|err| friendly_error(entry, err))?;
            if columns.is_empty() {
                columns = columns_for_export(&page.columns)?;
            }
            sink.write_rows(&columns, &page.rows)?;
            written += page.rows.len() as u64;
            if page.rows.is_empty() || (page.rows.len() as u32) < page.limit {
                break;
            }
            if written >= page.total_rows {
                break;
            }
            offset = page.offset + page.rows.len() as u64;
        }
        Ok(written)
    })
}

/// Export the rows the webview holds (grid page or query result). Blocking file
/// work off the UI executor, like every other command that can be slow.
#[tauri::command]
pub async fn export_grid(request: GridExportRequest) -> Result<ExportResult, String> {
    tauri::async_runtime::spawn_blocking(move || run_export_grid(&request, &exports_dir()))
        .await
        .map_err(|err| format!("grid export task failed: {err}"))?
}

/// Export a whole table/view, read back by the backend through bounded pages.
#[tauri::command]
pub async fn export_table(
    config: ConnectionEntry,
    request: TableExportRequest,
) -> Result<ExportResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        run_export_table(&config, &request, &exports_dir())
    })
    .await
    .map_err(|err| format!("table export task failed: {err}"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import_export::import::parse_import;
    use std::collections::BTreeMap;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kestrel-export-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn text(value: &str) -> TableCell {
        TableCell::Text(value.to_string())
    }

    fn columns(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    fn write_csv(columns: &[String], rows: &[Vec<TableCell>]) -> Vec<u8> {
        let mut sink = CsvSink::new(Vec::new());
        sink.write_rows(columns, rows).expect("csv rows");
        sink.finish().expect("csv finish");
        sink.writer.into_inner().expect("csv into_inner")
    }

    fn write_json(columns: &[String], rows: &[Vec<TableCell>]) -> Vec<u8> {
        let mut sink = JsonSink::new(Vec::new());
        sink.write_rows(columns, rows).expect("json rows");
        sink.finish().expect("json finish");
        sink.writer
    }

    /// The C5 row: NULL, a comma, a double quote, a single quote, a newline and
    /// a CRLF — all in the same record.
    fn c5_row() -> Vec<TableCell> {
        vec![
            TableCell::Null,
            text("coma, aqui"),
            text(r#"comilla "doble" aqui"#),
            text("comilla 'simple' aqui"),
            text("salto\nde linea"),
            text("crlf\r\ndentro"),
        ]
    }

    fn c5_columns() -> Vec<String> {
        columns(&["nulo", "coma", "doble", "simple", "salto", "crlf"])
    }

    #[test]
    fn csv_quotes_every_c5_character_exactly_as_rfc4180_wants() {
        let bytes = write_csv(&c5_columns(), &[c5_row()]);
        assert_eq!(
            String::from_utf8_lossy(&bytes),
            concat!(
                "nulo,coma,doble,simple,salto,crlf\n",
                ",\"coma, aqui\",\"comilla \"\"doble\"\" aqui\",",
                "comilla 'simple' aqui,",
                "\"salto\nde linea\",\"crlf\r\ndentro\"\n",
            ),
            "NULL is the empty field; comma, double quote and both newlines are quoted, \
             the single quote needs no quoting at all"
        );
    }

    #[test]
    fn a_csv_read_back_holds_the_same_values_and_reexports_byte_identically() {
        let columns = c5_columns();
        let first = write_csv(&columns, &[c5_row()]);

        let parsed = parse_import(
            FileFormat::Csv,
            std::str::from_utf8(&first).expect("utf8 csv"),
        )
        .expect("read our own CSV back");
        assert_eq!(parsed.columns, columns);
        let expected_row: BTreeMap<String, Option<String>> = [
            ("nulo", None),
            ("coma", Some("coma, aqui")),
            ("doble", Some(r#"comilla "doble" aqui"#)),
            ("simple", Some("comilla 'simple' aqui")),
            ("salto", Some("salto\nde linea")),
            ("crlf", Some("crlf\r\ndentro")),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_string(), value.map(str::to_string)))
        .collect();
        assert_eq!(
            parsed.rows,
            vec![expected_row],
            "NULL reads back as NULL and every text survives verbatim"
        );

        let reparsed_cells: Vec<Vec<TableCell>> = parsed
            .rows
            .iter()
            .map(|row| {
                columns
                    .iter()
                    .map(|name| match row.get(name) {
                        Some(None) | None => TableCell::Null,
                        Some(Some(value)) => text(value),
                    })
                    .collect()
            })
            .collect();
        let second = write_csv(&parsed.columns, &reparsed_cells);
        assert_eq!(
            second, first,
            "the CSV we read back re-exports to the same bytes"
        );
    }

    #[test]
    fn json_export_is_an_array_of_named_objects_with_json_null() {
        let columns = columns(&["id", "nombre", "ratio"]);
        let rows = vec![
            vec![
                TableCell::Integer(1),
                text("ana"),
                TableCell::Real(f64::NAN),
            ],
            vec![
                TableCell::Integer(2),
                text(r#"bea "x" y 'z'"#),
                TableCell::Null,
            ],
        ];
        let bytes = write_json(&columns, &rows);
        let value: serde_json::Value = serde_json::from_slice(&bytes).expect("valid JSON");
        let array = value.as_array().expect("an array of objects");
        assert_eq!(array.len(), 2);
        assert_eq!(array[0]["id"], 1);
        assert_eq!(array[0]["nombre"], "ana");
        assert_eq!(
            array[0]["ratio"], "NaN",
            "a non-finite real keeps its token"
        );
        assert_eq!(array[1]["ratio"], serde_json::Value::Null);
        assert_eq!(
            array[1]["nombre"], r#"bea "x" y 'z'"#,
            "a value with both quote styles survives JSON untouched"
        );
        assert!(
            String::from_utf8_lossy(&bytes).starts_with("[\n  {"),
            "one object per line is what makes the file diffable"
        );
    }

    #[test]
    fn repeated_result_columns_get_a_suffix_and_empty_columns_are_refused() {
        assert_eq!(
            columns_for_export(&columns(&["a", "b", "a", "a_2"])).unwrap(),
            columns(&["a", "b", "a_2", "a_2_2"]),
            "a join's repeated names stay distinct and never silently overwrite"
        );
        let err = columns_for_export(&[]).expect_err("nothing to export");
        assert!(err.contains("no columns"), "{err}");
    }

    #[test]
    fn an_export_never_overwrites_a_previous_file() {
        let dir = temp_dir("naming");
        let request = GridExportRequest {
            format: FileFormat::Csv,
            context: "Mi Tabla / 2026".to_string(),
            columns: columns(&["id"]),
            rows: vec![vec![TableCell::Integer(1)]],
        };
        let first = run_export_grid(&request, &dir).expect("first export");
        let second = run_export_grid(&request, &dir).expect("second export");

        assert_ne!(
            first.path, second.path,
            "a same-second export must not clobber"
        );
        for result in [&first, &second] {
            assert!(Path::new(&result.path).is_file(), "{} exists", result.path);
            assert_eq!(result.row_count, 1);
            let name = Path::new(&result.path)
                .file_name()
                .and_then(|name| name.to_str())
                .expect("utf8 file name");
            assert!(
                name.starts_with("mi-tabla-2026-") && name.ends_with(".csv"),
                "{name}"
            );
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_context_that_slugs_to_nothing_gets_a_generic_name() {
        assert_eq!(slugify("  ///  "), "export");
        assert_eq!(slugify("DB.clientes"), "db-clientes");
        assert_eq!(slugify("a".repeat(60).as_str()).len(), 40);
    }

    #[test]
    fn a_row_that_does_not_match_the_columns_leaves_no_file_behind() {
        let dir = temp_dir("width");
        let request = GridExportRequest {
            format: FileFormat::Csv,
            context: "ancho".to_string(),
            columns: columns(&["a"]),
            rows: vec![vec![text("x"), text("y")]],
        };
        let err = run_export_grid(&request, &dir).expect_err("row width must match");
        assert!(
            err.contains("row 1 has 2 values but the export expects 1"),
            "{err}"
        );
        assert!(err.contains("incomplete export was removed"), "{err}");
        assert_eq!(
            std::fs::read_dir(&dir).expect("read dir").count(),
            0,
            "no partial file may survive a failed export"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_empty_result_still_yields_a_valid_empty_file() {
        let dir = temp_dir("empty");
        let csv = run_export_grid(
            &GridExportRequest {
                format: FileFormat::Csv,
                context: "vacio".to_string(),
                columns: columns(&["a", "b"]),
                rows: Vec::new(),
            },
            &dir,
        )
        .expect("empty csv export");
        assert_eq!(csv.row_count, 0);
        assert_eq!(
            std::fs::read_to_string(&csv.path).expect("read csv"),
            "a,b\n",
            "an empty page still writes its header"
        );

        let json = run_export_grid(
            &GridExportRequest {
                format: FileFormat::Json,
                context: "vacio".to_string(),
                columns: columns(&["a"]),
                rows: Vec::new(),
            },
            &dir,
        )
        .expect("empty json export");
        assert_eq!(
            std::fs::read_to_string(&json.path).expect("read json"),
            "[]\n"
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
