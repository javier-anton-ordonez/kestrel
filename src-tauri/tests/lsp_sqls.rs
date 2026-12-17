//! Integración real con `sqls` — KES-97 (`docs/adr-015-sql-lsp.md`).
//!
//! El único test de la suite que arranca el `sqls` de verdad (resuelto en el
//! `PATH`, sin red: habla solo por stdio contra una base SQLite sembrada aquí
//! mismo), para comprobar el contrato que el spike KES-96 dejó escrito y que
//! ningún fake puede garantizar: con el `sqls.yml` generado para la conexión
//! activa, `initialize` completa, `didOpen` se acepta y `textDocument/completion`
//! en `SELECT * FROM ` devuelve la tabla de la base con su `kind` de tabla.
//!
//! Si `sqls` no está en el `PATH` el test se omite en silencio (se imprime el
//! motivo y se sale): es un binario que el usuario instala con el `go install`
//! pineado de `docs/adr-015-sql-lsp.md` (§ Packaging), no un requisito de la
//! suite.
//!
//! El cliente es el de producción (`lsp::client::LspClient`) y el fichero de
//! configuración lo escribe el módulo de producción (`lsp::sqls_config`), así
//! que este test también pisa el camino real de arranque de KES-97.
//!
//! El segundo test es la degradación con la **base del servidor caída** (KES-101):
//! `sqls` sano con un DSN que apunta a un puerto sin nadie, que es el estado que
//! el usuario ve cuando el MySQL se apaga por debajo. Un contenedor parado es un
//! estado no determinista de montar, así que aquí se fija el DSN muerto en su
//! lugar: la aserción es que el editor no se cuelga, que la lista del servidor
//! queda vacía y que la fuente propia de Kestrel sigue respondiendo — lo que el
//! popup convierte en el fallback a `sqlLanguage.ts`, cubierto en
//! `src/lib/lspSqlFlow.test.ts`. El camino completo contra MySQL **real** vive
//! en `tests/sqls_mysql_live.rs`.

use std::{
    ffi::OsString,
    fs,
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use kestrel_lib::{
    config::{ConnectionEntry, EngineKind},
    lsp::{
        bridge::{LspBridge, LspStatusState},
        client::{LspClient, ServerLaunch, StartOptions},
        discovery::{self, Language},
        sqls_config,
        state::ConnectionBinding,
    },
};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kes97-sqls-{tag}-{}-{count}", std::process::id()));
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

fn seed(database: &Path) {
    let connection = rusqlite::Connection::open(database).expect("abrir la base semilla");
    connection
        .execute_batch(
            "CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT);
             CREATE TABLE invoices (id INTEGER PRIMARY KEY, customer_id INTEGER);",
        )
        .expect("sembrar las tablas");
}

#[test]
fn sqls_completes_against_the_bound_sqlite_database() {
    let path = std::env::var("PATH").unwrap_or_default();
    let Some(command) = discovery::discover(Language::Sql, &path) else {
        eprintln!("sqls no está en el PATH: test de integración omitido");
        return;
    };

    let dir = TempDir::new("completion");
    let database = dir.path().join("shop.db");
    seed(&database);
    let entry = ConnectionEntry {
        id: "kes97-sqls".to_string(),
        name: "sqls integration".to_string(),
        engine: EngineKind::Sqlite,
        host: String::new(),
        port: None,
        username: None,
        password: None,
        database: None,
        path: Some(database.display().to_string()),
    };
    let config = sqls_config::generate_in(dir.path(), &entry)
        .expect("el fichero se escribe")
        .expect("SQLite siempre lleva fichero");
    let launch = ServerLaunch::new(
        command.program.clone(),
        vec![
            OsString::from("-config"),
            OsString::from(config.display().to_string()),
        ],
    );

    let (client, events) =
        LspClient::start(&launch, StartOptions::default()).expect("sqls arranca y contesta");
    let uri = format!("file:///kes97/{}", database.display());
    client
        .did_open(&uri, Language::Sql.id(), "SELECT * FROM ")
        .expect("sqls acepta el documento");

    let answer = client
        .completion(&uri, 0, 14)
        .expect("sqls responde a la completion");
    let items = answer.as_array().expect("la respuesta es una lista");
    let customers = items
        .iter()
        .find(|item| item.get("label").and_then(|label| label.as_str()) == Some("customers"))
        .expect("la tabla de la base se ofrece");
    assert_eq!(
        customers.get("kind"),
        Some(&serde_json::json!(7)),
        "una tabla llega con el kind de tabla: {customers}"
    );

    let _ = client.shutdown();
    let _ = events;
}

/// Fija `KESTREL_CONFIG_DIR` y lo restaura al salir: el `sqls.yml` de la
/// degradación tiene que caer en el árbol temporal del test, no en el perfil de
/// la máquina (donde un `lsp.json` ajeno mandaría sobre la discovery).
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

/// Un puerto de `127.0.0.1` que acaba de quedarse sin nadie detrás: el DSN
/// apunta ahí y la conexión del servidor muere en `connection refused`, sin
/// contenedor y sin esperas.
fn closed_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("un puerto libre en localhost");
    let port = listener
        .local_addr()
        .expect("la dirección del puerto")
        .port();
    drop(listener);
    assert!(
        TcpStream::connect(("127.0.0.1", port)).is_err(),
        "el puerto {port} sigue libre tras soltarlo"
    );
    port
}

#[test]
fn a_dead_database_dsn_answers_empty_and_the_editor_keeps_completing() {
    let path = std::env::var("PATH").unwrap_or_default();
    if discovery::discover(Language::Sql, &path).is_none() {
        eprintln!("sqls no está en el PATH: test de degradación omitido");
        return;
    }

    let config = TempDir::new("dead-dsn");
    let _config = ConfigDirGuard::set(config.path());
    let port = closed_port();

    let bridge = LspBridge::silent();
    bridge.bind(Some(ConnectionBinding {
        connection: ConnectionEntry {
            id: "kes101-dead-dsn".to_string(),
            name: "KES-101 DSN muerto".to_string(),
            engine: EngineKind::MySql,
            host: "127.0.0.1".to_string(),
            port: Some(port),
            username: Some("kestrel".to_string()),
            password: Some("kestrel".to_string()),
            database: Some("kestrel_test".to_string()),
            path: None,
        },
        catalog: None,
        schema: None,
    }));

    let generated =
        fs::read_to_string(config.path().join("sqls.yml")).expect("el sqls.yml generado");
    assert!(
        generated.contains(&format!("tcp(127.0.0.1:{port})")),
        "el DSN del puerto muerto: {generated}"
    );

    let uri = "file:///kes101/dead.sql";
    let status = bridge.open(Language::Sql, uri, "SELECT * FROM ");
    assert_eq!(
        status.state,
        LspStatusState::Running,
        "la caída de la base no mata el proceso: {status:?}"
    );

    let reply = bridge.completion(Language::Sql, uri, "SELECT * FROM ", 0, 14);
    assert!(
        reply.server.is_empty(),
        "sin base no hay items del servidor: {:?}",
        reply.server
    );
    assert!(
        !reply.own.is_empty(),
        "la fuente propia de Kestrel sigue respondiendo: {:?}",
        reply.own.iter().map(|item| &item.label).collect::<Vec<_>>()
    );
    assert_eq!(
        reply.status.state,
        LspStatusState::Running,
        "el proceso sigue sano con la base caída: {reply:?}"
    );

    bridge.stop_all();
}
