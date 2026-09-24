//! E2E tests for KES-3 connection management against **live engines**.
//!
//! These tests are `#[ignore]`d by default (they need running servers) and are
//! opt-in:
//!
//! ```sh
//! cargo test --test connections_e2e -- --ignored
//! ```
//!
//! Expected environment (dev machine, docker containers — see
//! `docs/adr-002-connectors.md` §4):
//! - MySQL 8.4 at `mysql://kestrel:kestrel@127.0.0.1:3306/kestrel_test`
//! - Redis 7.4 at `redis://127.0.0.1:6379/0`
//!
//! The mysql failure case (wrong port) needs no server on that port.
//!
//! They exercise the exact code path the `test_connection` Tauri command runs
//! (`config::run_connection_test`), plus real CRUD through `ConfigStore` on a
//! temp dir — same shape as the app's `~/.config/kestrel/connections.json`.

use kestrel_lib::config::{ConfigStore, ConnectionEntry, EngineKind, run_connection_test};

fn sqlite_entry(name: &str, path: &str) -> ConnectionEntry {
    ConnectionEntry {
        id: String::new(),
        name: name.to_string(),
        engine: EngineKind::Sqlite,
        host: String::new(),
        port: None,
        username: None,
        password: None,
        database: None,
        path: Some(path.to_string()),
    }
}

fn mysql_entry(name: &str) -> ConnectionEntry {
    ConnectionEntry {
        id: String::new(),
        name: name.to_string(),
        engine: EngineKind::MySql,
        host: "127.0.0.1".to_string(),
        port: Some(3306),
        username: Some("kestrel".to_string()),
        password: Some("kestrel".to_string()),
        database: Some("kestrel_test".to_string()),
        path: None,
    }
}

fn redis_entry(name: &str) -> ConnectionEntry {
    ConnectionEntry {
        id: String::new(),
        name: name.to_string(),
        engine: EngineKind::Redis,
        host: "127.0.0.1".to_string(),
        port: Some(6379),
        username: None,
        password: None,
        database: Some("0".to_string()),
        path: None,
    }
}

#[test]
#[ignore = "requires live docker MySQL (kestrel-mysql) and Redis (kestrel-redis)"]
fn e2e_mysql_live_connect_reports_version() {
    let info = run_connection_test(&mysql_entry("mysql-live")).expect("mysql connects");
    assert_eq!(info.engine, "mysql");
    let version = info.version.expect("mysql reports a version");
    assert!(
        version.starts_with("8."),
        "docker mysql is 8.4.x, got {version}"
    );
    assert_eq!(info.database.as_deref(), Some("kestrel_test"));
}

#[test]
#[ignore = "requires live docker Redis (kestrel-redis)"]
fn e2e_redis_live_connect_reports_version() {
    let info = run_connection_test(&redis_entry("redis-live")).expect("redis connects");
    assert_eq!(info.engine, "redis");
    let version = info.version.expect("redis reports a version");
    assert!(
        version.starts_with("7."),
        "docker redis is 7.4.x, got {version}"
    );
    assert_eq!(info.database.as_deref(), Some("0"));
}

#[test]
#[ignore = "requires a live docker MySQL (used for the auth/db evidence)"]
fn e2e_mysql_wrong_port_fails_with_clear_message() {
    let entry = ConnectionEntry {
        port: Some(3399),
        ..mysql_entry("mysql-bad-port")
    };
    let err = run_connection_test(&entry).expect_err("wrong port must fail");
    assert!(err.contains("mysql"), "engine label present: {err}");
    let lower = err.to_lowercase();
    assert!(
        lower.contains("refused") || lower.contains("timeout"),
        "readable network error expected, got: {err}"
    );
}

#[test]
#[ignore = "requires a live docker Redis (used for the auth/db evidence)"]
fn e2e_redis_wrong_port_fails_with_clear_message() {
    let entry = ConnectionEntry {
        port: Some(6399),
        ..redis_entry("redis-bad-port")
    };
    let err = run_connection_test(&entry).expect_err("wrong port must fail");
    assert!(err.contains("redis"), "engine label present: {err}");
    assert!(
        err.to_lowercase().contains("refused"),
        "readable network error expected, got: {err}"
    );
}

#[test]
#[ignore = "live E2E evidence of the app's real config workflow (temp dir)"]
fn e2e_config_store_workflow_like_ui() {
    let dir = std::env::temp_dir().join(format!("kestrel-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let store = ConfigStore::new(dir.clone());

    // UI flow: create three connections (the docker engines from this session),
    // list them, edit one, delete one, reload from disk.
    let mysql = store.upsert(mysql_entry("mysql-live")).expect("save mysql");
    let redis = store.upsert(redis_entry("redis-live")).expect("save redis");
    store
        .upsert(sqlite_entry("sqlite-probe", "/tmp/kestrel-e2e-probe.db"))
        .expect("save sqlite");
    assert_eq!(store.list().expect("list").len(), 3);

    let mut edited = mysql.clone();
    edited.name = "mysql-live-renamed".to_string();
    store.upsert(edited).expect("edit mysql");
    store.delete(&redis.id).expect("delete redis");

    let reloaded = ConfigStore::new(dir.clone());
    let conns = reloaded.list().expect("reload");
    assert_eq!(conns.len(), 2);
    assert!(conns.iter().any(|c| c.name == "mysql-live-renamed"));
    assert!(conns.iter().all(|c| c.id != redis.id));

    // The file on disk matches the CONTRACT shape.
    let file: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(store.config_file()).expect("read file"))
            .expect("parse config");
    assert_eq!(file["version"], 1);
    assert_eq!(file["connections"].as_array().expect("array").len(), 2);
    assert_eq!(file["connections"][0]["engine"], "mysql");

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
#[ignore = "requires live docker MySQL"]
fn e2e_mysql_live_through_db_layer() {
    // KES-2 connector path (list tables) behind a KES-3 entry — proves the
    // CONTRACT entry maps onto the connector config correctly end-to-end.
    let entry = mysql_entry("mysql-live");
    let db_config = entry.to_db_config().expect("validated config");
    let mut conn = kestrel_lib::db::connect(db_config).expect("connect");
    let tables = conn.list_objects().expect("list tables");
    assert!(tables.iter().all(|t| !t.is_empty()));
    let meta = conn.metadata().expect("metadata");
    assert!(meta.version.as_deref().is_some_and(|v| v.starts_with("8.")));
}
