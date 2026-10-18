//! Integration tests del puente Tauri del LSP (KES-51, paso 6).
//!
//! Ejercitan `lsp::bridge` entero sin app de Tauri: el ciclo completo a través
//! del override (`open` → `Running`, completion con las dos fuentes, el
//! diagnóstico llegando al sink inyectado, `close`, `stop` y el proceso del
//! servidor ausente de `/proc`), el refresco del esquema al atar una conexión
//! SQLite real, que es lo que hace útil la completion de SQL, y el cambio de
//! conexión, que tiene que llevarse también al descendiente que el servidor dejó
//! vivo dentro de su grupo.
//!
//! El servidor es el fixture de `tests/fixtures/fake_lsp_server.py`, el mismo que
//! usa `tests/lsp_client.rs`, y el criterio de huérfanos es el de
//! `docs/adr-014-lsp-client.md` §7: un `Z` sigue contando como vivo.
//!
//! `KESTREL_CONFIG_DIR` es global al proceso, así que los dos tests del override
//! lo fijan y lo restauran dentro de sí mismos y se serializan con un cerrojo; el
//! del esquema no lo necesita.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use kestrel_lib::{
    config::{ConnectionEntry, EngineKind},
    lsp::{
        bridge::{BridgeEvent, EventSink, LspBridge, LspStatusState},
        discovery::Language,
        state::ConnectionBinding,
    },
};

/// Directorio temporal propio del test (el de `test_env` no es visible desde
/// `tests/`): se borra al salir, pase lo que pase.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kes51-bridge-{}-{}", std::process::id(), count));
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
/// proceso y el otro test de este fichero corre en paralelo.
struct ConfigDirGuard {
    saved: Option<std::ffi::OsString>,
}

/// Serializa los dos tests que escriben un override: `KESTREL_CONFIG_DIR` es
/// global al proceso, así que sin el cerrojo uno de ellos lee el fichero del otro
/// —o ninguno, cuando la guarda ajena restaura la variable— mientras el suyo
/// sigue vivo.
static ENV: Mutex<()> = Mutex::new(());

fn serial_env() -> std::sync::MutexGuard<'static, ()> {
    ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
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

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("fake_lsp_server.py")
}

fn python3() -> PathBuf {
    kestrel_lib::python::find_python3().expect("python3 disponible en el entorno de test")
}

/// El pid que el fixture escribe nada más arrancar.
fn wait_for_pid(pidfile: &Path) -> u32 {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(text) = fs::read_to_string(pidfile)
            && let Ok(pid) = text.trim().parse::<u32>()
        {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "el fixture no escribió su pid en {}",
            pidfile.display()
        );
        thread::sleep(Duration::from_millis(20));
    }
}

/// El campo de estado de `/proc/<pid>/stat`, tras el último `)`.
fn process_state(pid: u32) -> Option<char> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?.1.trim_start().chars().next()
}

/// Los dos pids que el fixture en modo `descendant` deja: el suyo y el de su
/// descendiente, uno por línea.
fn wait_for_pids(pidfile: &Path) -> (u32, u32) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(text) = fs::read_to_string(pidfile) {
            let pids: Vec<u32> = text
                .lines()
                .filter_map(|line| line.trim().parse().ok())
                .collect();
            if let [server, descendant] = pids[..] {
                return (server, descendant);
            }
        }
        assert!(
            Instant::now() < deadline,
            "el fixture no escribió sus dos pids en {}",
            pidfile.display()
        );
        thread::sleep(Duration::from_millis(20));
    }
}

/// Una conexión SQLite: lo único que `bind` necesita para tener una conexión
/// activa, y lo que hace que la siguiente sea un cambio de conexión.
fn sqlite_binding(id: &str, path: &Path) -> ConnectionBinding {
    ConnectionBinding {
        connection: ConnectionEntry {
            id: id.to_string(),
            name: "lsp bridge test".to_string(),
            engine: EngineKind::Sqlite,
            host: String::new(),
            port: None,
            username: None,
            password: None,
            database: None,
            path: Some(path.display().to_string()),
        },
        catalog: None,
        schema: None,
    }
}

/// Muerto es solo que `/proc/<pid>/stat` no esté: un `Z` sigue contando como
/// huérfano sin recoger, que es justo lo que este criterio persigue.
fn assert_process_is_gone(pid: u32) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if process_state(pid).is_none() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "el proceso {pid} del fixture sigue ahí en estado {:?} (un 'Z' es un hijo sin recoger)",
            process_state(pid)
        );
        thread::sleep(Duration::from_millis(20));
    }
}

/// Espera a que se cumpla una condición, o falla diciendo qué no llegó. El
/// refresco del esquema es asíncrono y el diagnóstico del fixture viaja por un
/// hilo: los dos necesitan plazo, y un plazo vencido tiene que verse.
fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if ready() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "no llegó {what} dentro del plazo"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn the_bridge_runs_a_server_through_the_override_and_leaves_no_child() {
    let dir = TempDir::new();
    let config = TempDir::new();
    let pidfile = dir.path().join("normal.pid");
    let reportfile = dir.path().join("normal.report.json");
    let program = python3();
    let override_file = serde_json::json!({
        "version": 1,
        "servers": {
            "python": {
                "program": program.display().to_string(),
                "args": [
                    fixture().display().to_string(),
                    "normal",
                    pidfile.display().to_string(),
                    reportfile.display().to_string(),
                ],
            }
        }
    });
    fs::write(config.path().join("lsp.json"), override_file.to_string())
        .expect("el override se escribe");
    let _serial = serial_env();
    let _config = ConfigDirGuard::set(config.path());

    let events: Arc<Mutex<Vec<BridgeEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink: EventSink = {
        let events = Arc::clone(&events);
        Arc::new(move |event| events.lock().expect("poisoned lock").push(event))
    };
    let bridge = LspBridge::new(sink);

    let uri = "file:///tmp/kes51-bridge.py";
    let status = bridge.open(Language::Python, uri, "import os\n");
    assert_eq!(status.state, LspStatusState::Running, "{status:?}");
    assert_eq!(
        status.server.as_deref(),
        Some(program.display().to_string().as_str())
    );

    let pid = wait_for_pid(&pidfile);
    wait_until("el diagnóstico del fixture", || {
        events.lock().expect("poisoned lock").iter().any(|event| {
            matches!(event, BridgeEvent::Diagnostics { diagnostics, .. }
                if diagnostics.iter().any(|item| item["message"] == "fake-kes51-diagnostic"))
        })
    });

    let reply = bridge.completion(Language::Python, uri, "import os\n", 0, 3);
    assert!(
        !reply.own.is_empty(),
        "la fuente propia de Python responde siempre"
    );
    assert!(
        reply
            .server
            .iter()
            .any(|item| item["label"] == "fake_kestrel_item"),
        "el item del servidor llega crudo: {:?}",
        reply.server
    );
    assert_eq!(
        reply.status.state,
        LspStatusState::Running,
        "{:?}",
        reply.status
    );

    bridge.close(Language::Python, uri);
    bridge.stop(Language::Python);
    assert_eq!(
        bridge.status(Language::Python).state,
        LspStatusState::Stopped
    );
    assert_process_is_gone(pid);

    let raw = fs::read_to_string(&reportfile).expect("el fixture escribió su informe");
    let report: serde_json::Value = serde_json::from_str(&raw).expect("el informe es JSON");
    for check in ["configuration", "registerCapability", "unknownMethod"] {
        assert_eq!(
            report[check],
            serde_json::json!("ok"),
            "el fixture informa del ciclo: {report}"
        );
    }
}

#[test]
fn binding_a_sqlite_file_fills_the_cache_and_sql_completion_offers_the_table() {
    let dir = TempDir::new();
    let path = dir.path().join("kestrel-lsp-bridge.db");
    let seed = rusqlite::Connection::open(&path).expect("abrir la base semilla");
    seed.execute_batch("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT);")
        .expect("sembrar la base");
    drop(seed);

    let bridge = LspBridge::silent();
    bridge.bind(Some(sqlite_binding("lsp-bridge-test", &path)));

    wait_until("el esquema de la conexión activa", || {
        bridge.schema_snapshot().cache.is_some()
    });
    let snapshot = bridge.schema_snapshot();
    assert!(!snapshot.loading);
    assert_eq!(snapshot.engine, Some(EngineKind::Sqlite));
    assert_eq!(
        snapshot.cache.expect("caché cargada").objects[0].name,
        "items"
    );

    let reply = bridge.completion(
        Language::Sql,
        "file:///tmp/kes51-bridge.sql",
        "SELECT * FROM ",
        0,
        14,
    );
    assert!(
        reply.server.is_empty(),
        "sin servidor SQL no hay fuente externa"
    );
    assert!(
        reply.own.iter().any(|item| item.label == "items"),
        "la tabla de la conexión activa se ofrece: {:?}",
        reply.own.iter().map(|item| &item.label).collect::<Vec<_>>()
    );
    assert!(!reply.incomplete);
}

#[test]
fn a_connection_change_takes_the_server_and_its_descendant_with_it() {
    let dir = TempDir::new();
    let config = TempDir::new();
    let pidfile = dir.path().join("descendant.pid");
    let reportfile = dir.path().join("descendant.report.json");
    let program = python3();
    let override_file = serde_json::json!({
        "version": 1,
        "servers": {
            "python": {
                "program": program.display().to_string(),
                "args": [
                    fixture().display().to_string(),
                    "descendant",
                    pidfile.display().to_string(),
                    reportfile.display().to_string(),
                ],
            }
        }
    });
    fs::write(config.path().join("lsp.json"), override_file.to_string())
        .expect("el override se escribe");
    let _serial = serial_env();
    let _config = ConfigDirGuard::set(config.path());

    let bridge = LspBridge::silent();
    let db = dir.path().join("kestrel-lsp-bridge-descendant.db");
    bridge.bind(Some(sqlite_binding("lsp-bridge-c1", &db)));

    let uri = "file:///tmp/kes51-bridge-descendant.py";
    let status = bridge.open(Language::Python, uri, "import os\n");
    assert_eq!(status.state, LspStatusState::Running, "{status:?}");

    let (pid, descendant) = wait_for_pids(&pidfile);
    assert!(
        process_state(descendant).is_some(),
        "el descendiente {descendant} del fixture tiene que estar vivo antes del cambio"
    );

    bridge.bind(Some(sqlite_binding(
        "lsp-bridge-other",
        &dir.path().join("other.db"),
    )));

    assert_eq!(
        bridge.status(Language::Python).state,
        LspStatusState::Stopped
    );
    assert_process_is_gone(pid);
    assert_process_is_gone(descendant);
}
