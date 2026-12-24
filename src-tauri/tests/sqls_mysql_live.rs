//! Optional live coverage for the whole `sqls` path against a real
//! MySQL/MariaDB — KES-101 (`docs/adr-015-sql-lsp.md`, NB-13 of KES-97).
//!
//! The live tests are `#[ignore]`d and opt-in — `cargo test` reports them as
//! ignored, so a green baseline never stands for "the live coverage ran":
//!
//! ```sh
//! docker run -d --name kestrel-mysql-test \
//!   -e MYSQL_ROOT_PASSWORD=kestrel -e MYSQL_DATABASE=kestrel_test \
//!   -e MYSQL_USER=kestrel -e MYSQL_PASSWORD=kestrel \
//!   -p 3307:3306 mysql:8
//! docker logs kestrel-mysql-test 2>&1 | grep -m2 "ready for connections"
//! PATH=$PATH:$HOME/go/bin \
//! KESTREL_TEST_MYSQL_URL=mysql://kestrel:kestrel@127.0.0.1:3307/kestrel_test \
//!   cargo test --test sqls_mysql_live -- --ignored --nocapture
//! ```
//!
//! Container recipe, credentials and the MariaDB variant (port 3308):
//! `docs/adr-002-connectors.md` §4. `sqls` itself is the pinned install of
//! `docs/adr-015-sql-lsp.md` (§ Packaging), found on the `PATH` by the
//! production discovery — hence the `PATH` line above on a machine whose shell
//! profile does not carry `~/go/bin`.
//!
//! What only a live server can prove, where KES-97 had fixtures: the
//! `sqls.yml` Kestrel generates for the bound connection starts the real
//! `sqls` (`initialize` completes), its own db worker opens MySQL out of the
//! go-sql-driver DSN inside that file, and `textDocument/completion` answers
//! with the **container's** schema — a table and its columns created by this
//! test, not a list replayed from a transcript.
//!
//! The run goes through the shipped path end to end — `LspBridge::bind` →
//! `sqls_config::generate` → `plan` (override read + discovery + `-config`) →
//! `open` → `completion` — so nothing here talks to the `sqls` process by
//! hand: what is under test is the path the app ships, against a real database.
//!
//! Degradation is deliberately absent here: a database that is down is a
//! non-deterministic state to arrange, so the dead-DSN case is pinned
//! deterministically in `tests/lsp_sqls.rs`
//! (`a_dead_database_dsn_answers_empty_and_the_editor_keeps_completing`), and
//! the popup falling back to `sqlLanguage.ts` on an empty server list is
//! `src/lib/lspSqlFlow.test.ts`.
//!
//! The one test here that is **not** `#[ignore]`d,
//! `the_generated_config_contract_never_reports_the_password`, needs no server:
//! it pins the credential policy the asserts below must keep, so a green
//! baseline still proves the panic messages are safe to paste.

#[macro_use]
mod common;

use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};

use common::{MYSQL_DSN, live_config, live_connector};
use kestrel_lib::{
    config::{ConnectionEntry, EngineKind},
    db::ConnectionConfig,
    lsp::{
        bridge::{LspBridge, LspStatusState},
        discovery::{self, Language},
        state::ConnectionBinding,
    },
    python::PathGuard,
};
use serde_json::Value;

const TABLE: &str = "kes101_live_widgets";

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kes101-{tag}-{}-{count}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("directorio temporal del test");
        TempDir { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Fija `KESTREL_CONFIG_DIR` y lo restaura al salir: la variable es global al
/// proceso, y fijarla al árbol temporal es lo que hace que el override y el
/// `sqls.yml` de este test sean suyos y no los del perfil de la máquina.
struct ConfigDirGuard {
    saved: Option<std::ffi::OsString>,
}

impl ConfigDirGuard {
    fn set(path: &Path) -> Self {
        let saved = std::env::var_os("KESTREL_CONFIG_DIR");
        unsafe { std::env::set_var("KESTREL_CONFIG_DIR", path) };
        Self { saved }
    }
}

impl Drop for ConfigDirGuard {
    fn drop(&mut self) {
        match &self.saved {
            Some(value) => unsafe { std::env::set_var("KESTREL_CONFIG_DIR", value) },
            None => unsafe { std::env::remove_var("KESTREL_CONFIG_DIR") },
        }
    }
}

/// The generated body with every occurrence of the password replaced: the
/// driver and the endpoint stay readable, the credential never does.
fn mask_password(body: &str, password: &str) -> String {
    if password.is_empty() {
        body.to_string()
    } else {
        body.replace(password, "***")
    }
}

/// What the live run demands of the generated `sqls.yml`: the `driver`, the
/// user and the endpoint of `dsn`. `None` when the file carries all three, and
/// otherwise the name of the part that is missing plus the body a panic may
/// print — masked, so the message echoes the endpoint and never the password.
fn config_mismatch(generated: &str, driver: &str, dsn: &str) -> Option<(&'static str, String)> {
    let (credentials, endpoint) = dsn.split_once('@')?;
    let (user, password) = credentials.split_once(':').unwrap_or((credentials, ""));
    let missing = if !generated.contains(&format!("driver: {driver}")) {
        "driver"
    } else if !generated.contains(&format!("dataSourceName: \"{user}:")) {
        "user"
    } else if !generated.contains(endpoint) {
        "endpoint"
    } else {
        return None;
    };
    Some((missing, mask_password(generated, password)))
}

/// The `ConnectionEntry` the bridge binds: the same live URL the connector
/// opens, so the generated `sqls.yml` and the session agree on the endpoint.
fn live_entry() -> ConnectionEntry {
    let ConnectionConfig::MySql {
        host,
        port,
        user,
        password,
        database,
    } = live_config()
    else {
        unreachable!("url_to_config builds only the MySQL config this suite drives")
    };
    ConnectionEntry {
        id: "kes101-live".to_string(),
        name: "KES-101 live sqls".to_string(),
        engine: EngineKind::MySql,
        host,
        port: Some(port),
        username: Some(user),
        password: Some(password),
        password_stored: false,
        database: Some(database),
        path: None,
    }
}

/// The `PATH` the bridge's discovery will be given, held under the reader's
/// lock for the whole test: an integration binary does not serialize its PATH
/// readers by itself (`kestrel_lib::python::PathGuard`), and every plan this
/// test asks for reads it.
fn sqls_on_path() -> PathGuard {
    let path = std::env::var("PATH").unwrap_or_default();
    let guard = PathGuard::set(OsStr::new(&path));
    if discovery::discover(Language::Sql, &path).is_none() {
        panic!(
            "sqls is not on the PATH of this run: the live suite drives the real server.\n\
             go install github.com/sqls-server/sqls@v0.2.48\n\
             PATH=$PATH:$HOME/go/bin KESTREL_TEST_MYSQL_URL={MYSQL_DSN} \\\n\
               cargo test --test sqls_mysql_live -- --ignored"
        );
    }
    guard
}

fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !ready() {
        assert!(Instant::now() < deadline, "{what} did not arrive in time");
        thread::sleep(Duration::from_millis(25));
    }
}

#[test]
#[ignore = requires_live_mysql!()]
fn sqls_completes_against_the_live_container_through_the_bridge() {
    let entry = live_entry();
    let mut connector = live_connector();
    connector
        .execute(&format!("DROP TABLE IF EXISTS {TABLE}"))
        .expect("drop old table");
    connector
        .execute(&format!(
            "CREATE TABLE {TABLE} (
                 id INT NOT NULL AUTO_INCREMENT PRIMARY KEY,
                 label VARCHAR(64) NOT NULL,
                 quota INT
             )"
        ))
        .expect("create table");
    connector
        .execute(&format!(
            "INSERT INTO {TABLE} (label, quota) VALUES ('live', 3)"
        ))
        .expect("seed row");

    let config = TempDir::new("sqls-live");
    let _config = ConfigDirGuard::set(config.path());
    let _path = sqls_on_path();

    let expected_dsn = format!(
        "{}:{}@tcp({}:{})/{}",
        entry.username.as_deref().unwrap_or_default(),
        entry.password.as_deref().unwrap_or_default(),
        entry.host,
        entry.port.unwrap_or(3306),
        entry.database.as_deref().unwrap_or_default()
    );

    let bridge = LspBridge::silent();
    bridge.bind(Some(ConnectionBinding {
        connection: entry,
        catalog: None,
        schema: None,
    }));
    wait_until("the schema cache of the bound connection", || {
        bridge.schema_snapshot().cache.is_some()
    });

    let sqls_yml = config.path().join("sqls.yml");
    let generated = fs::read_to_string(&sqls_yml).expect("the generated sqls.yml is on disk");
    if let Some((part, masked)) = config_mismatch(&generated, "mysql", &expected_dsn) {
        panic!("the generated sqls.yml has no {part}: {masked}");
    }

    let uri = "file:///kes101/live.sql";
    let status = bridge.open(Language::Sql, uri, "SELECT * FROM ");
    assert_eq!(
        status.state,
        LspStatusState::Running,
        "sqls starts and answers initialize on the generated config: {status:?}"
    );

    let tables = bridge.completion(Language::Sql, uri, "SELECT * FROM kes101_", 0, 20);
    assert_eq!(
        tables.status.state,
        LspStatusState::Running,
        "the session is still up while it completes: {tables:?}"
    );
    assert!(
        tables
            .server
            .iter()
            .any(|item| item.get("label") == Some(&Value::from(TABLE))
                && item.get("kind") == Some(&Value::from(7))),
        "the container's table, with the kind sqls gives a table: {:?}",
        tables.server
    );
    assert!(
        tables.own.iter().any(|item| item.label == TABLE),
        "Kestrel's own source reads the same live schema: {:?}",
        tables
            .own
            .iter()
            .map(|item| &item.label)
            .collect::<Vec<_>>()
    );

    let columns_text = format!("SELECT  FROM {TABLE}");
    let columns = bridge.completion(Language::Sql, uri, &columns_text, 0, 7);
    for column in ["id", "label", "quota"] {
        assert!(
            columns
                .server
                .iter()
                .any(|item| item.get("label") == Some(&Value::from(column))
                    && item.get("kind") == Some(&Value::from(5))
                    && item
                        .get("detail")
                        .and_then(Value::as_str)
                        .is_some_and(|detail| detail.contains(TABLE))),
            "the live columns of {TABLE}, as members of this table: {:?}",
            columns.server
        );
    }

    bridge.stop_all();
    assert!(
        !sqls_yml.exists(),
        "the generated credential goes with the sessions it served"
    );

    connector
        .execute(&format!("DROP TABLE {TABLE}"))
        .expect("drop table");
}

#[test]
fn the_generated_config_contract_never_reports_the_password() {
    let dsn = "kestrel:topsecret@tcp(127.0.0.1:3307)/kestrel_test";
    let generated = format!(
        "connections:\n  - alias: kestrel\n    driver: mysql\n    dataSourceName: \"{dsn}\"\n"
    );

    assert_eq!(config_mismatch(&generated, "mysql", dsn), None);

    let (part, masked) = config_mismatch(
        &generated.replace("driver: mysql", "driver: postgres"),
        "mysql",
        dsn,
    )
    .expect("un driver distinto cae");
    assert_eq!(part, "driver");
    assert!(!masked.contains("topsecret"), "{masked}");

    let mutated = generated.replace("127.0.0.1:3307", "10.0.0.1:3306");
    let (part, masked) = config_mismatch(&mutated, "mysql", dsn).expect("un endpoint distinto cae");
    assert_eq!(part, "endpoint");
    assert!(
        masked.contains("driver: mysql") && masked.contains("tcp(10.0.0.1:3306)/kestrel_test"),
        "{masked}"
    );
    assert!(!masked.contains("topsecret"), "{masked}");
}
