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
//! motivo y se sale): es un binario que el usuario instala con `go install`,
//! no un requisito de la suite. La degradación —sin servidor, o con la base del
//! servidor caída— la cubren los tests de la lib y del frontend.
//!
//! El cliente es el de producción (`lsp::client::LspClient`) y el fichero de
//! configuración lo escribe el módulo de producción (`lsp::sqls_config`), así
//! que este test también pisa el camino real de arranque de KES-97.

use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use kestrel_lib::{
    config::{ConnectionEntry, EngineKind},
    lsp::{
        client::{LspClient, ServerLaunch, StartOptions},
        discovery::{self, Language},
        sqls_config,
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
