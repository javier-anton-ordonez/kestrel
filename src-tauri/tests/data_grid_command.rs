//! Command-level responsiveness test.
//!
//! This deliberately holds SQLite's exclusive write lock so the connector's
//! `COUNT(*)` must wait on rusqlite's busy handler. The first poll of the async
//! Tauri command must still return `Pending` promptly: all database work has to
//! be inside `spawn_blocking`, not on the executor that polls the command.

use std::future::Future;
use std::path::PathBuf;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};

use kestrel_lib::config::{ConnectionEntry, EngineKind};
use kestrel_lib::db::TablePageRequest;
use kestrel_lib::db::grid::get_table_page;
use rusqlite::Connection;

fn temp_db_path() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kestrel-it-grid-command-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("locked.db");
    let _ = std::fs::remove_file(&path);
    path
}

fn connection_entry(path: &std::path::Path) -> ConnectionEntry {
    ConnectionEntry {
        id: "grid-command-test".to_string(),
        name: "grid command test".to_string(),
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

#[test]
fn get_table_page_yields_while_blocking_database_work_is_locked() {
    let path = temp_db_path();
    let lock = Connection::open(&path).expect("open database");
    lock.execute_batch(
        "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT);
         INSERT INTO items (id, name) VALUES (1, 'one');
         BEGIN EXCLUSIVE;",
    )
    .expect("seed and lock database");

    let releaser = thread::spawn(move || {
        thread::sleep(Duration::from_millis(500));
        lock.execute_batch("COMMIT")
            .expect("release exclusive database lock");
    });

    let request = TablePageRequest {
        table: "items".to_string(),
        offset: 0,
        limit: 100,
        sort: None,
        filters: Vec::new(),
    };
    let mut future = pin!(get_table_page(connection_entry(&path), request));
    let waker = Waker::noop();
    let mut context = Context::from_waker(waker);
    let started = Instant::now();
    let first_poll = future.as_mut().poll(&mut context);
    let first_poll_elapsed = started.elapsed();

    // Wait for the lock holder even when the implementation regresses, so a
    // failing assertion does not leave a worker or file lock behind.
    releaser.join().expect("lock releaser thread");

    assert!(
        matches!(first_poll, Poll::Pending),
        "the command must await its blocking task instead of completing on the polling executor"
    );
    assert!(
        first_poll_elapsed < Duration::from_millis(250),
        "first command poll took {first_poll_elapsed:?}; expected it to yield well before the 500ms DB lock"
    );

    let page = tauri::async_runtime::block_on(future).expect("table page task should complete");
    assert_eq!(page.total_rows, 1);
    assert_eq!(page.rows.len(), 1);

    std::fs::remove_dir_all(path.parent().expect("temp dir")).ok();
}
