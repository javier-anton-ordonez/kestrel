//! Integration tests del runner Python de Kestrel (KES-12, contexto montado
//! KES-18).
//!
//! Cubren el flujo real del subproceso `python3` sin Tauri (núcleo puro de
//! `kestrel_lib::python`): stdout/stderr, exit code, env `KESTREL_CONFIG`,
//! API Python vía helper `kestrel.py` (SQLite stdlib + errores elegantes de
//! MySQL/Redis sin driver), el caso "python3 ausente", y el contexto que el
//! launcher monta antes del script: `db` con la conexión activa, `NameError`
//! claro sin conexión, y un traceback que señala `script.py` y su línea real.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use kestrel_lib::python::{Stream, find_python3, run_script, run_script_with};

/// Id de la entrada SQLite que escriben los helpers de config de este fichero.
const SQLITE_CONN_ID: &str = "c1";

/// Mutex global para tests que tocan el entorno del proceso (PATH).
/// Los tests que usan `run_script` (auto-detección de python3 vía PATH) deben
/// tomarlo para no pisarse entre sí; los de `run_script_with` no lo necesitan.
/// El `PATH` en sí lo serializa `kestrel_lib::python::PathGuard`; este mutex
/// cierra el caso de dos mutadores de este fichero.
///
/// Ojo: `find_python3()` en este binario **no** toma el cerrojo compartido por su
/// cuenta —la lib se enlaza sin `cfg(test)`—, así que el helper `python3()` lo
/// toma él mismo; sin él, `python3()` resolvería con el `PATH` falso que
/// `missing_python3_is_handled_gracefully` deja puesto durante su cuerpo
/// (defecto intermitente de KES-51, mismo mecanismo que el del binario
/// `lsp_bridge`).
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

/// El `python3` del `PATH` real, resuelto bajo los dos cerrojos que serializan
/// el `PATH` de este binario: el mutex de fichero —
/// que cierra el caso de los dos mutadores locales— y el compartido que
/// [`kestrel_lib::python::PathGuard`] expone, que aquí hay que tomar a mano
/// porque la lib se enlaza sin `cfg(test)` y [`find_python3`] no lo toma solo.
/// Sin él, esta resolución leería el `PATH` falso que
/// `missing_python3_is_handled_gracefully` deja puesto durante su cuerpo.
fn python3() -> PathBuf {
    let _env = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let _path = kestrel_lib::python::PathGuard::env("PATH");
    find_python3().expect("python3 disponible en el entorno de test")
}

fn find_event(events: &[Event], needle: &str) -> Option<Event> {
    events.iter().find(|(_, l)| l.contains(needle)).cloned()
}

#[test]
fn prints_hola_to_stdout_and_exits_zero() {
    let (events, emit) = collector();
    let code = run_script_with(&python3(), "print('hola')", &config_tmp(), None, emit).unwrap();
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
        None,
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
    let code = run_script_with(&python3(), script, &cfg, None, emit).unwrap();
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
    let code = run_script_with(&python3(), &script, &config_tmp(), None, emit).unwrap();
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
    let code = run_script_with(&python3(), script, &config_tmp(), None, emit).unwrap();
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
    let code = run_script_with(&python3(), script, &config_tmp(), None, emit).unwrap();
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
    let code = run_script_with(&python3(), script, &missing, None, emit).unwrap();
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
    let cfg = sqlite_config("dispatch", &db_path);

    let script = r#"
import json, kestrel
conn = kestrel.find_connection("demo")
db = kestrel.connect(conn)
db.execute("CREATE TABLE t (v TEXT)")
db.execute("INSERT INTO t VALUES ('ok')")
print(json.dumps(db.query("SELECT v FROM t")), flush=True)
"#;
    let (events, emit) = collector();
    let code = run_script_with(&python3(), script, &cfg, None, emit).unwrap();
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
    let _path = kestrel_lib::python::PathGuard::set(std::ffi::OsStr::new("/tmp/kes12-sin-python"));
    let (events, emit) = collector();
    let err = run_script("print('x')", None, emit).unwrap_err();

    assert!(
        err.contains("no se encontró 'python3'"),
        "mensaje claro de python3 ausente: {err}"
    );
    assert!(
        events.lock().unwrap().is_empty(),
        "no se emite nada si no hay python3"
    );
}

/// C2 + C3: el script del usuario no importa nada —ni driver, ni el helper— y
/// solo usa `db`, que el launcher deja montado con la conexión activa.
#[test]
fn the_script_imports_nothing_and_queries_the_mounted_connection() {
    let db_path = seeded_sqlite("montada", "hola desde sqlite");
    let cfg = sqlite_config("montada", &db_path);

    let script = r#"
resultado = db.query("SELECT texto FROM notas ORDER BY id")
print(resultado["columns"], resultado["rows"], flush=True)
"#;
    assert!(
        !script.contains("import"),
        "el script del usuario no debe importar nada: {script}"
    );

    let (events, emit) = collector();
    let code = run_script_with(&python3(), script, &cfg, Some(SQLITE_CONN_ID), emit).unwrap();
    assert_eq!(code, 0, "el script debe salir sin error");

    let events = events.lock().unwrap();
    let stdout = stdout_of(&events);
    assert!(
        stdout.contains("['texto']"),
        "columnas de la consulta: {stdout}"
    );
    assert!(
        stdout.contains("[['hola desde sqlite']]"),
        "el script recibio las filas: {stdout}"
    );

    let _ = std::fs::remove_file(&cfg);
    let _ = std::fs::remove_file(db_path);
}

/// Sin conexión activa el launcher no inyecta `db`: el fallo debe decirlo
/// ("no existe ese nombre"), no ser un `AttributeError` sobre `None`.
#[test]
fn a_script_that_uses_db_without_a_connection_says_db_is_not_defined() {
    let script = "print(db.query('SELECT 1')['rows'], flush=True)";
    let (events, emit) = collector();
    let code = run_script_with(&python3(), script, &config_tmp(), None, emit).unwrap();

    assert_ne!(code, 0, "un script que usa db sin conexion debe fallar");
    let events = events.lock().unwrap();
    let stderr = stderr_of(&events);
    assert!(
        stderr.contains("NameError: name 'db' is not defined"),
        "debe nombrar el simbolo que falta: {stderr}"
    );
    assert!(
        !stderr.contains("AttributeError"),
        "no debe ser un AttributeError sobre None: {stderr}"
    );
}

/// El motivo de no concatenar nada al script: el traceback apunta a
/// `script.py` y a su línea real, con el texto original de esa línea.
#[test]
fn a_traceback_points_at_the_users_script_and_its_line() {
    let script = "\
total = 1 + 1
print('antes', flush=True)
raise RuntimeError('boom-kes18')
";
    let (events, emit) = collector();
    let code = run_script_with(&python3(), script, &config_tmp(), None, emit).unwrap();

    assert_ne!(code, 0);
    let events = events.lock().unwrap();
    assert_eq!(
        find_event(&events, "antes"),
        Some((Stream::Stdout, "antes".into()))
    );
    let stderr = stderr_of(&events);
    assert!(
        stderr.contains(r#"script.py", line 3"#),
        "el traceback debe señalar script.py linea 3: {stderr}"
    );
    assert!(
        stderr.contains("raise RuntimeError('boom-kes18')"),
        "el traceback debe mostrar el codigo original de esa linea: {stderr}"
    );
    assert!(
        stderr.contains("boom-kes18"),
        "el mensaje del error se propaga: {stderr}"
    );
}

/// C6: cambiar de conexión re-monta el contexto, porque el id viaja en la
/// llamada y no en el fichero de configuración.
#[test]
fn each_run_mounts_the_connection_it_asks_for() {
    let db_alpha = seeded_sqlite("alpha", "soy alpha");
    let db_beta = seeded_sqlite("beta", "soy beta");
    let cfg = two_sqlite_config(&db_alpha, &db_beta);
    let script = "print(db.query('SELECT texto FROM notas')['rows'][0][0], flush=True)";

    let run = |id: &'static str| {
        let (events, emit) = collector();
        let code = run_script_with(&python3(), script, &cfg, Some(id), emit).unwrap();
        assert_eq!(code, 0, "el script debe salir sin error con {id}");
        let events = events.lock().unwrap();
        stdout_of(&events)
    };

    assert_eq!(run("a"), "soy alpha");
    assert_eq!(run("b"), "soy beta");

    let _ = std::fs::remove_file(&cfg);
    let _ = std::fs::remove_file(db_alpha);
    let _ = std::fs::remove_file(db_beta);
}
fn config_tmp() -> PathBuf {
    // El fichero real no hace falta que exista para scripts que no lo leen.
    std::env::temp_dir().join("kes12-config.json")
}

/// `connections.json` temporal con una entrada SQLite real (la forma que
/// `kestrel.find_connection` lee en el hijo). Devuelve la ruta.
fn sqlite_config(tag: &str, db_path: &Path) -> PathBuf {
    let cfg = std::env::temp_dir().join(format!("kes18-{tag}-connections.json"));
    let cfg_json = format!(
        r#"{{"version":1,"connections":[{{"id":"{SQLITE_CONN_ID}","name":"demo","engine":"sqlite","path":{db:?}}}]}}"#,
        db = db_path
    );
    std::fs::write(&cfg, cfg_json).expect("write connections.json");
    cfg
}

/// `connections.json` temporal con dos entradas SQLite: sirve para probar que el
/// contexto se monta por ejecución y no una vez para siempre.
fn two_sqlite_config(db_a: &Path, db_b: &Path) -> PathBuf {
    let cfg =
        std::env::temp_dir().join(format!("kes18-dos-connections-{}.json", std::process::id()));
    let cfg_json = format!(
        r#"{{"version":1,"connections":[
            {{"id":"a","name":"alpha","engine":"sqlite","path":{a:?}}},
            {{"id":"b","name":"beta","engine":"sqlite","path":{b:?}}}
        ]}}"#,
        a = db_a,
        b = db_b
    );
    std::fs::write(&cfg, cfg_json).expect("write connections.json");
    cfg
}

/// BD SQLite temporal ya sembrada: es la base de datos que el usuario tenía
/// abierta antes de entrar al workspace Python.
fn seeded_sqlite(tag: &str, value: &str) -> PathBuf {
    let db_path = std::env::temp_dir().join(format!("kes18-{tag}-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&db_path);
    let db = rusqlite::Connection::open(&db_path).expect("open sqlite");
    db.execute_batch("CREATE TABLE notas (id INTEGER PRIMARY KEY, texto TEXT);")
        .expect("create table");
    db.execute("INSERT INTO notas (texto) VALUES (?1)", [value])
        .expect("seed row");
    drop(db);
    db_path
}

fn stdout_of(events: &[Event]) -> String {
    events
        .iter()
        .filter(|(s, _)| *s == Stream::Stdout)
        .map(|(_, l)| l.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn stderr_of(events: &[Event]) -> String {
    events
        .iter()
        .filter(|(s, _)| *s == Stream::Stderr)
        .map(|(_, l)| l.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}
