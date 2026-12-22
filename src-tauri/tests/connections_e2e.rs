//! E2E tests for KES-3 connection management.
//!
//! Three of the six need no server and run in a normal `cargo test`. The other three
//! need live engines, so they are `#[ignore]`d and opt-in:
//!
//! ```sh
//! cargo test --test connections_e2e -- --ignored
//! ```
//!
//! Their DSNs come from the environment, so they test the server the operator
//! started rather than one the test file assumes, and a missing variable is a hard
//! failure with the recipe rather than a silent pass:
//!
//! - `KESTREL_TEST_MYSQL_URL` — `mysql://kestrel:kestrel@127.0.0.1:3307/kestrel_test`
//!   for docker `kestrel-mysql-test`; `kestrel-mariadb-test` answers on 3308.
//! - `KESTREL_TEST_REDIS_URL` — `redis://127.0.0.1:6379/0` for docker
//!   `kestrel-redis-test`.
//!
//! Both recipes are in `docs/adr-002-connectors.md` §4. The two wrong-port cases
//! point at closed ports on purpose and need nothing running.
//!
//! They exercise the exact code path the `test_connection` Tauri command runs
//! (`config::run_connection_test`), plus real CRUD through `ConfigStore` on a
//! temp dir — same shape as the app's `~/.config/kestrel/connections.json`.

use kestrel_lib::config::{ConfigStore, ConnectionEntry, EngineKind, run_connection_test};

const MYSQL_URL_ENV: &str = "KESTREL_TEST_MYSQL_URL";
const REDIS_URL_ENV: &str = "KESTREL_TEST_REDIS_URL";

const MYSQL_DSN: &str = "mysql://kestrel:kestrel@127.0.0.1:3307/kestrel_test";
const REDIS_DSN: &str = "redis://127.0.0.1:6379/0";

const START_MYSQL: &str = "docker start kestrel-mysql-test   # kestrel-mariadb-test for 3308\nexport KESTREL_TEST_MYSQL_URL=mysql://kestrel:kestrel@127.0.0.1:3307/kestrel_test";
const START_REDIS: &str = "docker run -d --name kestrel-redis-test -p 6379:6379 redis:7-alpine\nexport KESTREL_TEST_REDIS_URL=redis://127.0.0.1:6379/0";

#[test]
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
fn e2e_config_store_workflow_like_ui() {
    let dir = std::env::temp_dir().join(format!("kestrel-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let store = ConfigStore::new(dir.clone());

    // The same flow the connection dialog runs: save each engine, list them, rename
    // one, delete one, then read a second store off disk.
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
#[ignore = "needs a live server: KESTREL_TEST_MYSQL_URL and the docker recipe in docs/adr-002-connectors.md §4"]
fn e2e_mysql_live_connect_reports_version() {
    let (entry, expected) = live_mysql("mysql-live");
    let info = run_connection_test(&entry).expect("mysql connects");
    assert_eq!(info.engine, "mysql");
    assert_reports_a_version(info.version.as_deref(), "mysql");
    assert_eq!(
        info.database, expected,
        "the connection reports the database the DSN named"
    );
}

#[test]
#[ignore = "needs a live server: KESTREL_TEST_REDIS_URL and the docker recipe in docs/adr-002-connectors.md §4"]
fn e2e_redis_live_connect_reports_version() {
    let (entry, expected) = live_redis("redis-live");
    let info = run_connection_test(&entry).expect("redis connects");
    assert_eq!(info.engine, "redis");
    assert_reports_a_version(info.version.as_deref(), "redis");
    assert_eq!(
        info.database, expected,
        "the connection reports the database the DSN named"
    );
}

#[test]
#[ignore = "needs a live server: KESTREL_TEST_MYSQL_URL and the docker recipe in docs/adr-002-connectors.md §4"]
fn e2e_mysql_live_through_db_layer() {
    // The connector path (list tables) behind a connection entry — proves the entry
    // maps onto the connector config correctly end-to-end.
    let (entry, _) = live_mysql("mysql-live");
    let db_config = entry.to_db_config().expect("validated config");
    let mut conn = kestrel_lib::db::connect(db_config).expect("connect");
    let tables = conn.list_objects().expect("list tables");
    assert!(tables.iter().all(|t| !t.is_empty()));
    assert_reports_a_version(
        conn.metadata().expect("metadata").version.as_deref(),
        "mysql",
    );
}

/// The version string of either engine, whichever the operator pointed the DSN at:
/// `8.4.11` for mysql:8 and `11.4.2-MariaDB` for MariaDB are both answers, a
/// server that says nothing is not.
fn assert_reports_a_version(version: Option<&str>, engine: &str) {
    let version = version.unwrap_or_else(|| panic!("{engine} reports a version"));
    assert!(
        version
            .split('.')
            .next()
            .is_some_and(|major| major.parse::<u32>().is_ok()),
        "{engine} reports a version like 8.4.11 or 11.4.2-MariaDB, got {version:?}"
    );
}

fn sqlite_entry(name: &str, path: &str) -> ConnectionEntry {
    ConnectionEntry {
        id: String::new(),
        name: name.to_string(),
        engine: EngineKind::Sqlite,
        host: String::new(),
        port: None,
        username: None,
        password: None,
        password_stored: false,
        database: None,
        path: Some(path.to_string()),
    }
}

/// An entry for a test that needs no server: the operator's DSN when there is one,
/// the documented recipe otherwise, so a case like the wrong port can still build
/// an entry without asking anybody to start anything.
fn mysql_entry(name: &str) -> ConnectionEntry {
    mysql_entry_from(name, &dsn_or_recipe(MYSQL_URL_ENV, MYSQL_DSN))
}

fn redis_entry(name: &str) -> ConnectionEntry {
    redis_entry_from(name, &dsn_or_recipe(REDIS_URL_ENV, REDIS_DSN))
}

/// The same entry, but a live test has no business falling back to a default: it
/// would report a pass that says nothing about the DSN the operator configured.
/// A live entry, plus the database its own DSN named.
///
/// The caller needs both: the entry to connect with, and the expectation to compare
/// against, which is whatever the operator configured rather than the recipe's name.
fn live_mysql(name: &str) -> (ConnectionEntry, Option<String>) {
    let dsn = dsn_or_fail(MYSQL_URL_ENV, START_MYSQL);
    let database = Dsn::parse(&dsn, "mysql://", 3306).database;
    (mysql_entry_from(name, &dsn), database)
}

fn live_redis(name: &str) -> (ConnectionEntry, Option<String>) {
    let dsn = dsn_or_fail(REDIS_URL_ENV, START_REDIS);
    let database = Dsn::parse(&dsn, "redis://", 6379).database;
    (redis_entry_from(name, &dsn), database)
}

fn dsn_or_recipe(var: &str, recipe: &str) -> String {
    std::env::var(var).unwrap_or_else(|_| recipe.to_string())
}

fn dsn_or_fail(var: &str, recipe: &str) -> String {
    std::env::var(var).unwrap_or_else(|_| {
        panic!(
            "{var} is not set: this test needs a live server.\n{recipe}\n\
             Recipes: docs/adr-002-connectors.md §4"
        )
    })
}

fn mysql_entry_from(name: &str, dsn: &str) -> ConnectionEntry {
    let dsn = Dsn::parse(dsn, "mysql://", 3306);
    ConnectionEntry {
        id: String::new(),
        name: name.to_string(),
        engine: EngineKind::MySql,
        host: dsn.host,
        port: Some(dsn.port),
        username: dsn.username,
        password: dsn.password,
        password_stored: false,
        database: dsn.database,
        path: None,
    }
}

fn redis_entry_from(name: &str, dsn: &str) -> ConnectionEntry {
    let dsn = Dsn::parse(dsn, "redis://", 6379);
    ConnectionEntry {
        id: String::new(),
        name: name.to_string(),
        engine: EngineKind::Redis,
        host: dsn.host,
        port: Some(dsn.port),
        // The Redis connector authenticates with a password only; an ACL user in
        // the URL has nowhere to go.
        username: None,
        password: dsn.password,
        password_stored: false,
        database: dsn.database,
        path: None,
    }
}

/// A connection DSN taken apart into the fields the connection form holds.
///
/// Hand-rolled because the tree has no `url` crate and the app itself takes a
/// connection as a form rather than as a URL; the shape mirrors
/// `config::ConnectionEntry`, which is what the tests here are about.
struct Dsn {
    host: String,
    port: u16,
    username: Option<String>,
    password: Option<String>,
    database: Option<String>,
}

impl Dsn {
    fn parse(url: &str, scheme: &str, default_port: u16) -> Dsn {
        let rest = url
            .strip_prefix(scheme)
            .unwrap_or_else(|| panic!("{} is not a {scheme} DSN", redact(url)));
        let (auth, hostport_db) = match rest.rsplit_once('@') {
            Some((auth, endpoint)) => (Some(auth), endpoint),
            None => (None, rest),
        };
        let hostport_db = hostport_db.trim_end_matches('/');
        let (hostport, database) = match hostport_db.split_once('/') {
            Some((hostport, database)) => (hostport, Some(database.to_string())),
            None => (hostport_db, None),
        };
        let (host, port) = match hostport.rsplit_once(':') {
            Some((host, port)) => (
                host.to_string(),
                port.parse()
                    .unwrap_or_else(|_| panic!("{port:?} is not a port in {}", redact(url))),
            ),
            None => (hostport.to_string(), default_port),
        };
        let (username, password) = match auth {
            Some(auth) => match auth.split_once(':') {
                Some((username, password)) => {
                    (Some(username.to_string()), Some(password.to_string()))
                }
                None => (Some(auth.to_string()), None),
            },
            None => (None, None),
        };
        Dsn {
            host,
            port,
            username,
            password,
            database,
        }
    }
}

/// A DSN with its password masked: enough to see which host was meant, since that
/// is the thing these tests get wrong, and never a credential, because a failure
/// message ends up in a log.
fn redact(url: &str) -> String {
    let Some((head, endpoint)) = url.rsplit_once('@') else {
        return format!("{url} (no @ in it)");
    };
    let credentials = head.split_once("://").map_or(head, |(_, rest)| rest);
    match credentials.split_once(':') {
        Some((user, _)) => format!("{user}:***@{endpoint}"),
        None => format!("{head}@{endpoint}"),
    }
}
