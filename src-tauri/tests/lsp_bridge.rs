//! Integration tests del puente Tauri del LSP (KES-51, paso 6).
//!
//! Ejercitan `lsp::bridge` entero sin app de Tauri: el ciclo completo a través
//! del override (`open` → `Running`, completion con las dos fuentes, el
//! diagnóstico llegando al sink inyectado, `close`, `stop` y el proceso del
//! servidor ausente de `/proc`), el refresco del esquema al atar una conexión
//! SQLite real, que es lo que hace útil la completion de SQL, el cambio de
//! conexión, que tiene que llevarse también al descendiente que el servidor dejó
//! vivo dentro de su grupo, y la tira del reviewer sobre el arranque: un fallo
//! se recuerda hasta un `stop`/`bind` explícito sin que `open` reintente, un
//! arranque en vuelo no arranca un segundo servidor, y el `Exited` de una
//! sesión vieja no pisa al `running` de la que la sustituyó. A una completion
//! que el servidor vivo rechaza le queda la oferta vacía y el estado de la
//! sesión que la rechazó, nunca `gone` (KES-104).
//!
//! El servidor es el fixture de `tests/fixtures/fake_lsp_server.py`, el mismo que
//! usa `tests/lsp_client.rs`, y el criterio de huérfanos es el de
//! `docs/adr-014-lsp-client.md` §7: un `Z` sigue contando como vivo.
//!
//! `KESTREL_CONFIG_DIR` es global al proceso, así que los tests del override lo
//! fijan y lo restauran dentro de sí mismos y se serializan con un cerrojo; el
//! del esquema no lo necesita.
//!
//! `PATH` es global igual, y este binario enlaza la lib **sin** `cfg(test)`, así
//! que el lector de `python3` no se serializa por sí solo: el helper `python3()`
//! devuelve el `PathGuard` que sostiene el cerrojo junto al camino, y ningún test
//! resuelve el camino sin él. El test del estado que necesita un `PATH` falso
//! —y el `NoServer` de su rama final— libera primero ese guard y luego fija el
//! suyo: el cerrojo es un `Mutex` no reentrante y anidar dos es un autobloqueo.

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
        client::StartOptions,
        discovery::Language,
        state::ConnectionBinding,
    },
};
use tauri::Manager;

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

/// El `python3` del PATH real de la máquina, resuelto **bajo** el cerrojo que
/// serializa los lectores y los fijadores de `PATH`.
///
/// En este binario la lib no compila `cfg(test)`, así que
/// [`kestrel_lib::python::find_python3`] no toma el cerrojo por su cuenta: quien
/// lo llama tiene que sostener uno. Devuelve el guard junto al camino —en vez
/// de tomarlo dentro y soltarlo al volver— para que no haya forma de llamar al
/// lector con el cerrojo suelto: el llamador conserva el binding
/// (`let (_path_guard, program) = python3();`) y el cerrojo sigue vivo mientras
/// el test usa el camino.
///
/// El guard **no** se anida: `PATH_LOCK` es un `Mutex` no reentrante, así que
/// un test que necesite su propio `PATH` falso libera este primero
/// (`drop(_path_guard);`) y solo entonces fija el suyo con otro
/// [`kestrel_lib::python::PathGuard`]. Anidar los dos es un autobloqueo.
fn python3() -> (kestrel_lib::python::PathGuard, PathBuf) {
    let guard = kestrel_lib::python::PathGuard::env("PATH");
    let program =
        kestrel_lib::python::find_python3().expect("python3 disponible en el entorno de test");
    (guard, program)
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

/// El segundo pid que el fixture escribe: espera a que el fichero deje de decir
/// el de la sesión anterior, que es lo que un re-arranque sobreescribe.
fn wait_for_other_pid(pidfile: &Path, old: u32) -> u32 {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(text) = fs::read_to_string(pidfile)
            && let Ok(pid) = text.trim().parse::<u32>()
            && pid != old
        {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "el fixture no escribió un pid distinto de {old} en {}",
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
            password_stored: false,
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
    let _serial = serial_env();
    let (_path_guard, program) = python3();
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
    let config = TempDir::new();
    let path = dir.path().join("kestrel-lsp-bridge.db");
    let seed = rusqlite::Connection::open(&path).expect("abrir la base semilla");
    seed.execute_batch("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT);")
        .expect("sembrar la base");
    drop(seed);

    let _serial = serial_env();
    let _config = ConfigDirGuard::set(config.path());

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
}

#[test]
fn a_connection_change_takes_the_server_and_its_descendant_with_it() {
    let dir = TempDir::new();
    let config = TempDir::new();
    let pidfile = dir.path().join("descendant.pid");
    let reportfile = dir.path().join("descendant.report.json");
    let _serial = serial_env();
    let (_path_guard, program) = python3();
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

#[test]
fn stopping_every_session_takes_each_server_and_its_descendant_with_it() {
    let dir = TempDir::new();
    let config = TempDir::new();
    let python_pidfile = dir.path().join("descendant.pid");
    let python_report = dir.path().join("descendant.report.json");
    let sql_pidfile = dir.path().join("orphan.pid");
    let sql_report = dir.path().join("orphan.report.json");
    let _serial = serial_env();
    let (_path_guard, program) = python3();
    let override_file = serde_json::json!({
        "version": 1,
        "servers": {
            "python": {
                "program": program.display().to_string(),
                "args": [
                    fixture().display().to_string(),
                    "descendant",
                    python_pidfile.display().to_string(),
                    python_report.display().to_string(),
                ],
            },
            "sql": {
                "program": program.display().to_string(),
                "args": [
                    fixture().display().to_string(),
                    "orphan",
                    sql_pidfile.display().to_string(),
                    sql_report.display().to_string(),
                ],
            }
        }
    });
    fs::write(config.path().join("lsp.json"), override_file.to_string())
        .expect("el override se escribe");
    let _config = ConfigDirGuard::set(config.path());

    let bridge = LspBridge::silent();
    let python = bridge.open(
        Language::Python,
        "file:///tmp/kes51-stop-all.py",
        "import os\n",
    );
    assert_eq!(python.state, LspStatusState::Running, "{python:?}");
    let (python_pid, python_descendant) = wait_for_pids(&python_pidfile);
    let sql = bridge.open(
        Language::Sql,
        "file:///tmp/kes51-stop-all.sql",
        "SELECT 1\n",
    );
    assert_eq!(sql.state, LspStatusState::Running, "{sql:?}");
    let (sql_pid, sql_descendant) = wait_for_pids(&sql_pidfile);
    wait_until("el servidor SQL caído por su cuenta", || {
        bridge.status(Language::Sql).state == LspStatusState::Gone
    });

    bridge.stop_all();

    for language in [Language::Python, Language::Sql] {
        assert_eq!(
            bridge.status(language).state,
            LspStatusState::Stopped,
            "{language:?} queda parado tras stop_all"
        );
    }
    for pid in [python_pid, python_descendant, sql_pid, sql_descendant] {
        assert_process_is_gone(pid);
    }
}

#[test]
fn a_start_in_flight_is_not_started_again() {
    let dir = TempDir::new();
    let config = TempDir::new();
    let pidfile = dir.path().join("single.pid");
    let reportfile = dir.path().join("single.report.json");
    let _serial = serial_env();
    let (_path_guard, program) = python3();
    let override_file = serde_json::json!({
        "version": 1,
        "servers": {
            "python": {
                "program": program.display().to_string(),
                "args": [
                    fixture().display().to_string(),
                    "mute",
                    pidfile.display().to_string(),
                    reportfile.display().to_string(),
                ],
            }
        }
    });
    fs::write(config.path().join("lsp.json"), override_file.to_string())
        .expect("el override se escribe");
    let _config = ConfigDirGuard::set(config.path());

    let options = StartOptions {
        startup_timeout: Duration::from_millis(700),
        ..StartOptions::default()
    };
    let bridge = Arc::new(LspBridge::with_start_options(Arc::new(|_| {}), options));
    let uri = "file:///tmp/kes51-single.py";
    let first = {
        let bridge = Arc::clone(&bridge);
        thread::spawn(move || bridge.open(Language::Python, uri, "import os\n"))
    };
    let pid = wait_for_pid(&pidfile);

    let second = bridge.open(Language::Python, uri, "import os\n");
    assert_eq!(
        second.state,
        LspStatusState::Running,
        "con un arranque en vuelo el segundo open dice que el servidor está subiendo: {second:?}"
    );
    assert_eq!(
        second.server.as_deref(),
        Some(program.display().to_string().as_str())
    );
    thread::sleep(Duration::from_millis(100));
    assert_eq!(
        fs::read_to_string(&pidfile)
            .expect("el fixture escribió su pid")
            .trim()
            .parse::<u32>()
            .expect("el pid es un número"),
        pid,
        "un solo proceso: el open en vuelo no arrancó un segundo servidor"
    );

    let first = first.join().expect("el hilo del primer open");
    assert_eq!(first.state, LspStatusState::Gone, "{first:?}");
    assert!(
        first
            .reason
            .expect("el arranque fallido se explica")
            .contains("initialize"),
        "el arranque en vuelo terminó por su propio timeout"
    );
    assert_eq!(bridge.status(Language::Python).state, LspStatusState::Gone);
    assert_process_is_gone(pid);
    bridge.stop(Language::Python);
}

#[test]
fn a_failed_start_stays_reported_and_is_not_retried_behind_the_editor() {
    let dir = TempDir::new();
    let config = TempDir::new();
    let pidfile = dir.path().join("die.pid");
    let reportfile = dir.path().join("die.report.json");
    let _serial = serial_env();
    let (_path_guard, program) = python3();
    let override_file = serde_json::json!({
        "version": 1,
        "servers": {
            "python": {
                "program": program.display().to_string(),
                "args": [
                    fixture().display().to_string(),
                    "die",
                    pidfile.display().to_string(),
                    reportfile.display().to_string(),
                ],
            }
        }
    });
    fs::write(config.path().join("lsp.json"), override_file.to_string())
        .expect("el override se escribe");
    let _config = ConfigDirGuard::set(config.path());

    let bridge = LspBridge::silent();
    let uri = "file:///tmp/kes51-die.py";
    let first = bridge.open(Language::Python, uri, "import os\n");
    assert_eq!(first.state, LspStatusState::Gone, "{first:?}");
    let reason = first.reason.expect("el arranque fallido se explica");
    assert!(reason.contains("exited with code 3"), "{reason}");
    let pid = wait_for_pid(&pidfile);
    assert_process_is_gone(pid);

    let second = bridge.open(Language::Python, uri, "import os\n");
    assert_eq!(second.state, LspStatusState::Gone, "{second:?}");
    assert_eq!(
        second.reason.as_deref(),
        Some(reason.as_str()),
        "el fallo sigue contestando con su motivo en llamadas sucesivas"
    );
    assert_eq!(
        fs::read_to_string(&pidfile)
            .expect("el fixture escribió su pid")
            .trim()
            .parse::<u32>()
            .expect("el pid es un número"),
        pid,
        "lsp_open no volvió a arrancar el servidor: el pid no cambió"
    );

    let reply = bridge.completion(Language::Python, uri, "import os\n", 1, 0);
    assert_eq!(
        reply.status.state,
        LspStatusState::Gone,
        "{:?}",
        reply.status
    );
    assert_eq!(reply.status.reason.as_deref(), Some(reason.as_str()));
    assert!(!reply.own.is_empty(), "la fuente propia sigue respondiendo");

    bridge.stop(Language::Python);
    assert_eq!(
        bridge.status(Language::Python).state,
        LspStatusState::Stopped
    );
}

#[test]
fn a_refused_completion_keeps_reporting_the_live_session_it_had() {
    let dir = TempDir::new();
    let config = TempDir::new();
    let pidfile = dir.path().join("refuse.pid");
    let reportfile = dir.path().join("refuse.report.json");
    let _serial = serial_env();
    let (_path_guard, program) = python3();
    let override_file = serde_json::json!({
        "version": 1,
        "servers": {
            "python": {
                "program": program.display().to_string(),
                "args": [
                    fixture().display().to_string(),
                    "refuse",
                    pidfile.display().to_string(),
                    reportfile.display().to_string(),
                ],
            }
        }
    });
    fs::write(config.path().join("lsp.json"), override_file.to_string())
        .expect("el override se escribe");
    let _config = ConfigDirGuard::set(config.path());

    let bridge = LspBridge::silent();
    let uri = "file:///tmp/kes104-refuse.py";
    let opened = bridge.open(Language::Python, uri, "import os\n");
    assert_eq!(opened.state, LspStatusState::Running, "{opened:?}");
    let pid = wait_for_pid(&pidfile);

    let reply = bridge.completion(Language::Python, uri, "import os\n", 0, 3);
    assert!(
        !reply.own.is_empty(),
        "la fuente propia sigue respondiendo: {:?}",
        reply.own.iter().map(|item| &item.label).collect::<Vec<_>>()
    );
    assert!(
        reply.server.is_empty(),
        "la oferta del servidor queda vacia y el popup cae al modulo propio: {:?}",
        reply.server
    );
    assert_eq!(
        reply.status.state,
        LspStatusState::Running,
        "una peticion rechazada no declara muerta a una sesion viva: {:?}",
        reply.status
    );
    let reason = reply
        .status
        .reason
        .expect("la peticion rechazada viaja como nota del estado");
    assert!(reason.contains("was refused"), "{reason}");
    assert!(reason.contains("code 0"), "{reason}");
    assert_eq!(
        bridge.status(Language::Python).state,
        LspStatusState::Running,
        "la sesion sigue viva tras la peticion rechazada"
    );

    bridge.stop(Language::Python);
    assert_process_is_gone(pid);
}

/// Un cerrojo de un solo uso: `hold` deja bloqueado a quien lo alcance hasta que
/// `release` lo abra. Es lo que convierte una carrera de planificador en un orden
/// forzado: el hilo `drain` de la sesión vieja se queda dentro del `sink`
/// entregando un diagnóstico, así que el `Exited` que llega después se lee
/// garantizadamente más tarde que el arranque de la sesión nueva.
struct Gate {
    open: Mutex<bool>,
    released: std::sync::Condvar,
}

impl Gate {
    fn new() -> Self {
        Gate {
            open: Mutex::new(false),
            released: std::sync::Condvar::new(),
        }
    }

    fn hold(&self) {
        let mut open = self.open.lock().expect("poisoned lock");
        while !*open {
            open = self.released.wait(open).expect("poisoned lock");
        }
    }

    fn release(&self) {
        *self.open.lock().expect("poisoned lock") = true;
        self.released.notify_all();
    }
}

#[test]
fn the_gone_of_an_old_session_does_not_paint_over_the_new_one() {
    let dir = TempDir::new();
    let config = TempDir::new();
    let pidfile = dir.path().join("generation.pid");
    let reportfile = dir.path().join("generation.report.json");
    let _serial = serial_env();
    let (_path_guard, program) = python3();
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
    let _config = ConfigDirGuard::set(config.path());

    let events: Arc<Mutex<Vec<BridgeEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let gate = Arc::new(Gate::new());
    let sink: EventSink = {
        let events = Arc::clone(&events);
        let gate = Arc::clone(&gate);
        Arc::new(move |event| {
            if matches!(event, BridgeEvent::Diagnostics { .. }) {
                gate.hold();
            }
            events.lock().expect("poisoned lock").push(event);
        })
    };
    let bridge = LspBridge::new(sink);
    let uri = "file:///tmp/kes51-generation.py";

    let first = bridge.open(Language::Python, uri, "import os\n");
    assert_eq!(first.state, LspStatusState::Running, "{first:?}");
    let first_pid = wait_for_pid(&pidfile);

    bridge.stop(Language::Python);
    let second = bridge.open(Language::Python, uri, "import os\n");
    assert_eq!(second.state, LspStatusState::Running, "{second:?}");
    let second_pid = wait_for_other_pid(&pidfile, first_pid);
    assert_ne!(first_pid, second_pid);

    gate.release();
    thread::sleep(Duration::from_millis(300));
    let painted = events
        .lock()
        .expect("poisoned lock")
        .iter()
        .filter_map(|event| match event {
            BridgeEvent::Status { status, .. } => Some(status.state.clone()),
            BridgeEvent::Diagnostics { .. } => None,
        })
        .collect::<Vec<_>>();
    let last = painted
        .iter()
        .rposition(|state| *state == LspStatusState::Running)
        .expect("la sesión nueva pintó su running");
    assert!(
        painted[last..]
            .iter()
            .all(|state| *state != LspStatusState::Gone),
        "el Exited de la sesión vieja no pisa a la nueva: {painted:?}"
    );
    assert_eq!(
        bridge.status(Language::Python).state,
        LspStatusState::Running
    );
    assert!(
        process_state(second_pid).is_some(),
        "el servidor de la sesión nueva sigue vivo"
    );

    bridge.stop(Language::Python);
    assert_process_is_gone(first_pid);
    assert_process_is_gone(second_pid);
}

#[test]
fn a_start_in_flight_that_comes_back_late_does_not_replace_the_newer_one() {
    let dir = TempDir::new();
    let config = TempDir::new();
    let slow_pidfile = dir.path().join("old.pid");
    let new_pidfile = dir.path().join("new.pid");
    let reportfile = dir.path().join("generation.report.json");
    let _serial = serial_env();
    let (_path_guard, program) = python3();
    let override_for = |pidfile: &Path, delay_ms: u32| {
        serde_json::json!({
            "version": 1,
            "servers": {
                "python": {
                    "program": program.display().to_string(),
                    "args": [
                        fixture().display().to_string(),
                        "slow",
                        pidfile.display().to_string(),
                        reportfile.display().to_string(),
                        delay_ms.to_string(),
                    ],
                }
            }
        })
    };
    fs::write(
        config.path().join("lsp.json"),
        override_for(&slow_pidfile, 400).to_string(),
    )
    .expect("el override se escribe");
    let _config = ConfigDirGuard::set(config.path());

    let bridge = Arc::new(LspBridge::silent());
    let uri = "file:///tmp/kes51-late.py";

    let late = {
        let bridge = Arc::clone(&bridge);
        thread::spawn(move || bridge.open(Language::Python, uri, "import os\n"))
    };
    let old_pid = wait_for_pid(&slow_pidfile);

    fs::write(
        config.path().join("lsp.json"),
        override_for(&new_pidfile, 800).to_string(),
    )
    .expect("el override nuevo se escribe");
    bridge.stop(Language::Python);
    let newer = {
        let bridge = Arc::clone(&bridge);
        thread::spawn(move || bridge.open(Language::Python, uri, "import os\n"))
    };
    let new_pid = wait_for_pid(&new_pidfile);
    assert_ne!(old_pid, new_pid);

    let late = late.join().expect("el hilo del arranque viejo");
    assert_eq!(
        late.state,
        LspStatusState::Stopped,
        "un arranque que vuelve tarde y encuentra otro nuevo no se instala: {late:?}"
    );
    assert!(
        process_state(old_pid).is_none(),
        "el arranque viejo se rechaza y su proceso se apaga"
    );

    let newer = newer.join().expect("el hilo del arranque nuevo");
    assert_eq!(newer.state, LspStatusState::Running, "{newer:?}");
    assert_eq!(
        bridge.status(Language::Python).state,
        LspStatusState::Running
    );
    assert!(
        process_state(new_pid).is_some(),
        "el servidor del arranque nuevo es el que queda vivo"
    );

    bridge.stop(Language::Python);
    assert_process_is_gone(new_pid);
}

#[test]
fn lsp_status_answers_over_a_real_state_and_starts_nothing() {
    let empty = TempDir::new();
    let path = TempDir::new();
    let (path_guard, program) = python3();
    let fake = path.path().join("pylsp");
    fs::copy(&program, &fake).expect("un pylsp de mentira en el PATH");
    drop(path_guard);
    let _serial = serial_env();
    let _env = ConfigDirGuard::set(empty.path());

    let app = tauri::test::mock_builder()
        .manage(LspBridge::silent())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("la app de prueba");
    {
        let _path = kestrel_lib::python::PathGuard::set(path.path().as_os_str());
        let status =
            kestrel_lib::lsp::bridge::lsp_status("python".to_string(), app.state::<LspBridge>())
                .expect("lsp_status contesta el idioma que conoce");
        assert_eq!(status.state, LspStatusState::Stopped, "{status:?}");
        assert_eq!(
            status.server.as_deref(),
            Some(fake.display().to_string().as_str())
        );

        let again =
            kestrel_lib::lsp::bridge::lsp_status("SQL".to_string(), app.state::<LspBridge>())
                .expect("el idioma se reconoce sin distinguir mayúsculas");
        assert_ne!(
            again.state,
            LspStatusState::Running,
            "lsp_status no arranca nada: {again:?}"
        );

        let unknown =
            kestrel_lib::lsp::bridge::lsp_status("ruby".to_string(), app.state::<LspBridge>())
                .expect_err("un idioma que Kestrel no conoce se rechaza");
        assert!(unknown.contains("ruby"), "{unknown}");
    }

    let none = {
        let _path = kestrel_lib::python::PathGuard::unset();
        kestrel_lib::lsp::bridge::lsp_status("python".to_string(), app.state::<LspBridge>())
            .expect("lsp_status contesta aunque no haya servidor")
    };
    assert_eq!(none.state, LspStatusState::NoServer, "{none:?}");
}

#[test]
fn lsp_status_says_running_once_the_session_is_up() {
    let dir = TempDir::new();
    let config = TempDir::new();
    let pidfile = dir.path().join("status.pid");
    let reportfile = dir.path().join("status.report.json");
    let _serial = serial_env();
    let (_path_guard, program) = python3();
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
    let _config = ConfigDirGuard::set(config.path());

    let app = tauri::test::mock_builder()
        .manage(LspBridge::silent())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("la app de prueba");
    let bridge = app.state::<LspBridge>();
    let uri = "file:///tmp/kes51-lsp-status.py";

    let before = kestrel_lib::lsp::bridge::lsp_status("python".to_string(), bridge.clone())
        .expect("lsp_status contesta antes de arrancar");
    assert_eq!(before.state, LspStatusState::Stopped, "{before:?}");

    bridge.open(Language::Python, uri, "import os\n");
    let pid = wait_for_pid(&pidfile);

    let running = kestrel_lib::lsp::bridge::lsp_status("python".to_string(), bridge.clone())
        .expect("lsp_status contesta la sesión viva");
    assert_eq!(running.state, LspStatusState::Running, "{running:?}");
    assert_eq!(
        running.server.as_deref(),
        Some(program.display().to_string().as_str())
    );

    bridge.close(Language::Python, uri);
    bridge.stop(Language::Python);
    assert_process_is_gone(pid);
}
