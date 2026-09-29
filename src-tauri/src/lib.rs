pub mod config;
pub mod db;
pub mod python;
#[cfg(test)]
pub(crate) mod test_env;

use tauri::Manager;

/// Register app state and commands.
///
/// - `config::ConfigStore` (the local `connections.json` store, CONTRACT in
///   KES-3) is created from the resolved config dir and managed as app state.
/// - `python::PythonState` (Python "serverless" runner, CONTRACT in KES-12) is
///   managed as app state.
/// - Commands: `list_connections`, `save_connection`, `delete_connection`,
///   `test_connection` (see `config.rs`), `get_schema` (see `db::schema`,
///   KES-4), `get_table_page` (see `db::grid`, KES-5), `insert_row`,
///   `update_row`, `delete_rows` (see `db::write`, KES-6) and
///   `python::run_python_script`, `python::stop_python` (see `python.rs`).
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            app.manage(config::ConfigStore::new(config::kestrel_config_dir()));
            Ok(())
        })
        .manage(python::PythonState::new())
        .invoke_handler(tauri::generate_handler![
            config::list_connections,
            config::save_connection,
            config::delete_connection,
            config::test_connection,
            db::schema::get_schema,
            db::grid::get_table_page,
            db::write::insert_row,
            db::write::update_row,
            db::write::delete_rows,
            python::run_python_script,
            python::stop_python,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
