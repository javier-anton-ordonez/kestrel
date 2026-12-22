//! The `run_query` command is the single hook that records query history —
//! KES-8. Both workspaces that run queries (the SQL editor and the Redis CLI)
//! go through this command, so these tests drive it exactly as the webview
//! does, with a managed `HistoryStore` over a temp dir, and assert that every
//! answer lands in the store: a success, a failing statement, and a run that
//! never reached the engine.

use std::path::{Path, PathBuf};

use kestrel_lib::config::{ConnectionEntry, EngineKind};
use kestrel_lib::db::query::run_query;
use kestrel_lib::history::HistoryStore;
use tauri::Manager;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kestrel-it-history-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn entry(id: &str, path: &Path) -> ConnectionEntry {
    ConnectionEntry {
        id: id.to_string(),
        name: id.to_string(),
        engine: EngineKind::Sqlite,
        host: String::new(),
        port: None,
        username: None,
        password: None,
        password_stored: false,
        database: None,
        path: Some(path.display().to_string()),
    }
}

fn app_with(store: HistoryStore) -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(store)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("test app")
}

/// A run that answers cleanly is recorded with its text and `ok: true`.
#[test]
fn run_query_records_a_successful_run_in_the_history_store() {
    let dir = temp_dir("ok");
    let store = HistoryStore::new(dir.clone());
    let app = app_with(store.clone());

    let run = tauri::async_runtime::block_on(run_query(
        app.state::<HistoryStore>(),
        entry("conn-ok", &dir.join("query.db")),
        "SELECT 1;".to_string(),
        None,
    ))
    .expect("the run answers");
    assert!(run.failure.is_none(), "{run:?}");

    let entries = store.list("conn-ok").expect("list");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].sql, "SELECT 1;");
    assert_eq!(entries[0].connection_id, "conn-ok");
    assert!(entries[0].ok);
    assert!(entries[0].ran_at_ms > 0);

    std::fs::remove_dir_all(&dir).ok();
}

/// A statement the engine refuses is still an execution, recorded as a fallo.
#[test]
fn run_query_records_a_failing_statement_as_a_fallo() {
    let dir = temp_dir("fallo");
    let store = HistoryStore::new(dir.clone());
    let app = app_with(store.clone());

    let run = tauri::async_runtime::block_on(run_query(
        app.state::<HistoryStore>(),
        entry("conn-fallo", &dir.join("query.db")),
        "SELECT * FROM missing;".to_string(),
        None,
    ))
    .expect("the run answers with its failure");
    assert!(run.failure.is_some(), "{run:?}");

    let entries = store.list("conn-fallo").expect("list");
    assert_eq!(entries.len(), 1);
    assert!(!entries[0].ok, "a failing statement records as a fallo");

    std::fs::remove_dir_all(&dir).ok();
}

/// A run that never reached the engine (the connection is refused) is recorded
/// as a fallo too, and the error still reaches the caller.
#[test]
fn run_query_records_a_refused_connection_as_a_fallo() {
    let dir = temp_dir("refused");
    let store = HistoryStore::new(dir.clone());
    let app = app_with(store.clone());

    let error = tauri::async_runtime::block_on(run_query(
        app.state::<HistoryStore>(),
        entry("conn-refused", &dir),
        "SELECT 1;".to_string(),
        None,
    ))
    .expect_err("a directory is not a database");
    assert!(!error.is_empty());

    let entries = store.list("conn-refused").expect("list");
    assert_eq!(entries.len(), 1);
    assert!(!entries[0].ok, "a refused connection records as a fallo");
    assert_eq!(entries[0].sql, "SELECT 1;");

    std::fs::remove_dir_all(&dir).ok();
}
