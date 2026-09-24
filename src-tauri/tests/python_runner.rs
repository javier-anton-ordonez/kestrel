//! Integration tests del runner Python de Kestrel (KES-12).
//!
//! Cubren el flujo real del subproceso `python3` sin Tauri (núcleo puro de
//! `kestrel_lib::python`): stdout/stderr, exit code, env `KESTREL_CONFIG`,
//! API Python vía helper `kestrel.py` (SQLite stdlib + errores elegantes de
//! MySQL/Redis sin driver), y el caso "python3 ausente".

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use kestrel_lib::python::{Stream, find_python3, run_script, run_script_with};

/// Mutex global para tests que tocan el entorno del proceso (PATH).
/// Los tests que usan `run_script` (auto-detección de python3 vía PATH) deben
/// tomarlo para no pisarse entre sí; los de `run_script_with` no lo necesitan.
static ENV_LOCK: Mutex<()> = Mutex::new(());

type Event = (Stream, String);

type Collected = Arc<Mutex<Vec<Event>>>;

fn collector() -> (Collected, Arc<kestrel_lib::python::Emit>) {
    let events: Collected = Arc::new(Mutex::new(Vec::new()));
    let events_clone = Arc::clone(&events);
    let emit: Arc<kestrel_lib::python::Emit> = Arc::new(move |stream: Stream, line: String| {
        events_clone.lock().unwrap().push((stream, line));
    });
    (events, emit)
}

fn python3() -> PathBuf {
    // La resolución depende del PATH del proceso; toma el candado para no
    // colisionar con `missing_python3_is_handled_gracefully` (que muta PATH).
    let _guard = ENV_LOCK.lock().unwrap();
    find_python3().expect("python3 disponible en el entorno de test")
}

fn find_event(events: &[Event], needle: &str) -> Option<Event> {
    events.iter().find(|(_, l)| l.contains(needle)).cloned()
}

#[test]
fn prints_hola_to_stdout_and_exits_zero() {
    let (events, emit) = collector();
    let code = run_script_with(&python3(), "print('hola')", &config_tmp(), emit).unwrap();
    assert_eq!(code, 0);
    let events = events.lock().unwrap();
    assert_eq!(
        find_event(&events, "hola"),
        Some((Stream::Stdout, "hola".into()))
    );
}

#[test]
fn raising_script_reports_stderr_and_nonzero_exit() {
    let (events, emit) = collector();
    let code = run_script_with(
        &python3(),
        "import sys; print('antes', flush=True); raise ValueError('algo se rompió')",
        &config_tmp(),
        emit,
    )
    .unwrap();
    assert_ne!(code, 0);
    let events = events.lock().unwrap();
    // stdout sigue llegando antes del error
    assert!(
        find_event(&events, "antes").is_some(),
        "stdout antes del raise"
    );
    // el traceback cae en stderr
    assert!(find_event(&events, "algo se rompió").is_some());
    assert!(events.iter().any(|(s, _)| *s == Stream::Stderr));
}

#[test]
fn kestrel_config_env_is_visible_in_the_child() {
    let cfg = std::env::temp_dir().join("kes12-integration-config.json");
    let script = "import os; print(os.environ['KESTREL_CONFIG'], flush=True)";
    let (events, emit) = collector();
    let code = run_script_with(&python3(), script, &cfg, emit).unwrap();
    assert_eq!(code, 0);
    let events = events.lock().unwrap();
    assert!(
        find_event(&events, &cfg.to_string_lossy()).is_some(),
        "el hijo debe ver KESTREL_CONFIG={}; eventos: {events:?}",
        cfg.display()
    );
}

#[test]
fn sqlite_query_through_helper_api() {
    // Crea una BD sqlite temporal, la rellena y la consulta usando el helper
    // `kestrel.py` (la misma API que expone Kestrel a los scripts).
    let db_path = std::env::temp_dir().join(format!("kes12-e2e-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&db_path);

    let script = format!(
        r#"
import json, kestrel

db = kestrel.sqlite({db:?})
db.execute("CREATE TABLE IF NOT EXISTS usuarios (id INTEGER PRIMARY KEY, nombre TEXT)")
db.execute("INSERT INTO usuarios (nombre) VALUES (?), (?)", ("ana", "luis"))
res = db.query("SELECT id, nombre FROM usuarios ORDER BY id")
print(json.dumps(res), flush=True)
db.close()
"#,
        db = db_path
    );

    let (events, emit) = collector();
    let code = run_script_with(&python3(), &script, &config_tmp(), emit).unwrap();
    assert_eq!(code, 0, "el script de sqlite debe terminar bien");

    let events = events.lock().unwrap();
    let stdout_all: String = events
        .iter()
        .filter(|(s, _)| *s == Stream::Stdout)
        .map(|(_, l)| l.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        stdout_all.contains("[[1, \"ana\"], [2, \"luis\"]]"),
        "consulta sqlite devuelve las filas insertadas: {stdout_all}"
    );

    let _ = std::fs::remove_file(db_path);
}

#[test]
fn mysql_without_driver_fails_gracefully() {
    let script =
        "import kestrel; kestrel.mysql('127.0.0.1', 3306, 'kestrel', 'kestrel', 'kestrel_test')";
    let (events, emit) = collector();
    let code = run_script_with(&python3(), script, &config_tmp(), emit).unwrap();
    assert_ne!(code, 0);
    let events = events.lock().unwrap();
    let all: String = events
        .iter()
        .map(|(_, l)| l.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        all.contains("mysql-connector-python"),
        "error elegante nombrando el driver: {all}"
    );
}

#[test]
fn redis_without_driver_fails_gracefully() {
    let script = "import kestrel; kestrel.redis('127.0.0.1', 6379, None, 0)";
    let (events, emit) = collector();
    let code = run_script_with(&python3(), script, &config_tmp(), emit).unwrap();
    assert_ne!(code, 0);
    let events = events.lock().unwrap();
    let all: String = events
        .iter()
        .map(|(_, l)| l.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        all.contains("redis-py"),
        "error elegante nombrando el driver: {all}"
    );
}

#[test]
fn connections_missing_config_file_fails_clearly() {
    let missing = std::env::temp_dir().join("kes12-no-existe-connections.json");
    let _ = std::fs::remove_file(&missing);
    let script = "import kestrel; print(kestrel.connections())";
    let (events, emit) = collector();
    let code = run_script_with(&python3(), script, &missing, emit).unwrap();
    assert_ne!(code, 0);
    let events = events.lock().unwrap();
    let all: String = events
        .iter()
        .map(|(_, l)| l.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        all.contains("no se encontró el config"),
        "mensaje claro: {all}"
    );
}

#[test]
fn connect_dispatches_sqlite_by_engine() {
    let db_path = std::env::temp_dir().join(format!("kes12-dispatch-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&db_path);
    let cfg = std::env::temp_dir().join("kes12-dispatch-connections.json");
    let cfg_json = format!(
        r#"{{"version":1,"connections":[{{"id":"c1","name":"demo","engine":"sqlite","path":{db:?}}}]}}"#,
        db = db_path
    );
    std::fs::write(&cfg, cfg_json).unwrap();

    let script = r#"
import json, kestrel
conn = kestrel.find_connection("demo")
db = kestrel.connect(conn)
db.execute("CREATE TABLE t (v TEXT)")
db.execute("INSERT INTO t VALUES ('ok')")
print(json.dumps(db.query("SELECT v FROM t")), flush=True)
"#;
    let (events, emit) = collector();
    let code = run_script_with(&python3(), script, &cfg, emit).unwrap();
    assert_eq!(code, 0);
    let events = events.lock().unwrap();
    let stdout_all: String = events
        .iter()
        .filter(|(s, _)| *s == Stream::Stdout)
        .map(|(_, l)| l.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        stdout_all.contains("[[\"ok\"]]"),
        "despacho por engine: {stdout_all}"
    );

    let _ = std::fs::remove_file(&cfg);
    let _ = std::fs::remove_file(db_path);
}

#[test]
fn missing_python3_is_handled_gracefully() {
    let _guard = ENV_LOCK.lock().unwrap();
    let prev_path = std::env::var_os("PATH");
    // Safety: tests con el mutex ENV_LOCK; el PATH se restaura antes de salir.
    unsafe { std::env::set_var("PATH", "/tmp/kes12-sin-python") };
    let (events, emit) = collector();
    // `run_script` resuelve python3 desde el PATH → debe fallar con mensaje claro.
    let err = run_script("print('x')", emit).unwrap_err();
    // Safety: restaura el PATH del proceso; ver arriba.
    unsafe { std::env::set_var("PATH", prev_path.unwrap_or_default()) };
    drop(_guard);

    assert!(
        err.contains("no se encontró 'python3'"),
        "mensaje claro de python3 ausente: {err}"
    );
    assert!(
        events.lock().unwrap().is_empty(),
        "no se emite nada si no hay python3"
    );
}

fn config_tmp() -> PathBuf {
    // El fichero real no hace falta que exista para scripts que no lo leen.
    std::env::temp_dir().join("kes12-config.json")
}
