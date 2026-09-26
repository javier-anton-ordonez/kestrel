//! Virtualized data-grid backend contract — KES-5.
//!
//! The SQL connectors build a bounded page (`COUNT` + `LIMIT`/`OFFSET`) and this
//! module exposes it to Svelte. Tauri commands are asynchronous, while the
//! synchronous driver work is moved to `spawn_blocking`; sorting/filtering/counts
//! therefore never run on the UI-facing executor.

use crate::config::{ConnectionEntry, friendly_error};
use crate::db::connect as db_connect;
use crate::db::{TablePage, TablePageRequest};

/// Open a saved connection and load one bounded table/view page.
///
/// This pure function is shared by tests and the Tauri command, matching the
/// existing connection-test and schema-introspection command shape.
pub fn load_table_page(
    entry: &ConnectionEntry,
    request: &TablePageRequest,
) -> Result<TablePage, String> {
    let db_config = entry
        .to_db_config()
        .map_err(|err| format!("{}: {err}", entry.engine.as_str()))?;
    let mut connector = db_connect(db_config).map_err(|err| friendly_error(entry, err))?;
    connector
        .table_page(request)
        .map_err(|err| friendly_error(entry, err))
}

/// Load one page without blocking the webview/UI executor.
///
/// The response is bounded by `TablePageRequest::limit` (maximum 1,000 rows),
/// even when the table has more than 100k records.
#[tauri::command]
pub async fn get_table_page(
    config: ConnectionEntry,
    request: TablePageRequest,
) -> Result<TablePage, String> {
    tauri::async_runtime::spawn_blocking(move || load_table_page(&config, &request))
        .await
        .map_err(|err| format!("table page task failed: {err}"))?
}
