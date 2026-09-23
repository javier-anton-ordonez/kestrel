pub mod db;
pub mod python;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(python::PythonState::new())
        .invoke_handler(tauri::generate_handler![
            python::run_python_script,
            python::stop_python
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
