pub mod config;
pub mod db;

use tauri::Manager;

/// Register app state and commands.
///
/// - `config::ConfigStore` (the local `connections.json` store, CONTRACT in
///   KES-3) is created from the resolved config dir and managed as app state.
/// - Commands: `list_connections`, `save_connection`, `delete_connection`,
///   `test_connection` (see `config.rs`).
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            app.manage(config::ConfigStore::new(config::kestrel_config_dir()));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            config::list_connections,
            config::save_connection,
            config::delete_connection,
            config::test_connection,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
