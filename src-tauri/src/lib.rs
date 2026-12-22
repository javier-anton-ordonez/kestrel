mod child;
pub mod config;
pub mod db;
pub mod history;
pub mod import_export;
pub mod lsp;
pub mod python;
pub mod queries;
#[cfg(test)]
pub(crate) mod test_env;
pub mod vault;

use tauri::{Emitter, Manager};

/// Register app state and commands.
///
/// - `config::ConfigStore` (the local `connections.json` store, CONTRACT in
///   KES-3) is created from the resolved config dir and managed as app state.
/// - `queries::QueryStore` (saved queries as real files per connection, CONTRACT
///   in KES-9) lives under the same config dir.
/// - `history::HistoryStore` (per-connection query history, KES-8) lives under
///   the same config dir as `history.json`.
/// - `python::PythonState` (Python "serverless" runner, CONTRACT in KES-12) is
///   managed as app state.
/// - `vault::VaultState` (the credential vault, KES-13, ADR-016) is created
///   from the same config dir, so the vault and `connections.json` travel
///   together.
/// - `lsp::bridge::LspBridge` (LSP client bridge, CONTRACT in KES-51 /
///   `docs/adr-014-lsp-client.md` §10) is created in `setup` with the sink that
///   emits `lsp://status` and `lsp://diagnostics` on the app handle.
/// - Commands: `list_connections`, `save_connection`, `delete_connection`,
///   `test_connection`, `import_connection`, `list_recents`, `touch_recent`
///   (see `config.rs`), `get_schema` (see `db::schema`),
///   `get_table_page` (see `db::grid`), `insert_row`, `update_row`,
///   `delete_rows` (see `db::write`), the seven `queries::*` commands (see
///   `queries.rs`), `list_history`, `delete_history_entry` (see `history.rs`),
///   `scan_keys`, `inspect_key`, `edit_key` (see
///   `db::redis_browser`),
///   `python::run_python_script`, `python::stop_python` (see `python.rs`),
///   the seven `vault::*` commands (see `vault.rs`),
///   the six `lsp::bridge::lsp_*` commands (see `lsp::bridge`) and
///   the four import/export commands `export_grid`, `export_table`,
///   `preview_import`, `import_rows` (see `import_export`).
///
/// `run` ends with [`tauri::App::run_return`] and not with `Builder::run`: the
/// app's closing hook is `RunEvent::ExitRequested`, the event Tauri emits when
/// the user closes the window and the one that still owns the app handle, and
/// it is where every live LSP session is ended through
/// `LspBridge::stop_all` — the `shutdown` that kills each server's process
/// group — so no language server outlives the app (ADR-014 §7; its §7 also
/// records why `Drop` cannot be that path).
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            app.manage(config::ConfigStore::new(config::kestrel_config_dir()));
            app.manage(history::HistoryStore::new(config::kestrel_config_dir()));
            app.manage(vault::VaultState::new(config::kestrel_config_dir()));
            let handle = app.handle().clone();
            let sink: lsp::bridge::EventSink = std::sync::Arc::new(move |event| {
                let _ = handle.emit(event.name(), event.payload());
            });
            app.manage(lsp::bridge::LspBridge::new(sink));
            Ok(())
        })
        .manage(python::PythonState::new())
        .manage(queries::QueryStore::new(queries::queries_dir()))
        .invoke_handler(tauri::generate_handler![
            config::list_connections,
            config::save_connection,
            config::delete_connection,
            config::test_connection,
            config::import_connection,
            config::list_recents,
            config::touch_recent,
            db::schema::get_schema,
            db::grid::get_table_page,
            db::write::insert_row,
            db::write::update_row,
            db::write::delete_rows,
            db::query::run_query,
            db::query::run_query_page,
            history::list_history,
            history::delete_history_entry,
            db::redis_browser::scan_keys,
            db::redis_browser::inspect_key,
            db::redis_browser::edit_key,
            queries::list_queries,
            queries::read_query,
            queries::save_query,
            queries::create_query_node,
            queries::rename_query_node,
            queries::move_query_node,
            queries::delete_query_node,
            python::run_python_script,
            python::stop_python,
            vault::vault_status,
            vault::vault_available_methods,
            vault::vault_unlock,
            vault::vault_lock,
            vault::vault_set_master_password,
            vault::vault_set_method,
            vault::vault_migrate,
            lsp::bridge::lsp_status,
            lsp::bridge::lsp_open,
            lsp::bridge::lsp_completion,
            lsp::bridge::lsp_close,
            lsp::bridge::lsp_stop,
            lsp::bridge::lsp_bind,
            import_export::export::export_grid,
            import_export::export::export_table,
            import_export::import::preview_import,
            import_export::import::import_rows,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run_return(|app, event| {
            if let tauri::RunEvent::ExitRequested { .. } = event
                && let Some(bridge) = app.try_state::<lsp::bridge::LspBridge>()
            {
                bridge.stop_all();
            }
        });
}
