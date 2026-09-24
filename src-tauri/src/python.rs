//! Python "serverless" runner (KES-12).
//!
//! Ejecuta scripts Python como subproceso externo `python3` con acceso a las
//! conexiones de Kestrel (DSN/credenciales vía env) y transmite la salida a la
//! UI por eventos Tauri. El diseño completo (modelo de hilos, contrato de
//! eventos, API Python, alcance v1) está documentado en
//! `docs/adr-003-python-serverless.md`.
//!
//! Resumen del modelo:
//!
//! - `run_python_script` (comando Tauri) escribe el script y el helper
//!   `kestrel.py` en un directorio temporal, lanza `python3 -u <file>` en un
//!   **nuevo grupo de procesos** (Unix) y mueve toda la espera/lectura a
//!   `tauri::async_runtime::spawn_blocking`: la UI nunca se bloquea.
//! - La salida (stdout y stderr) se lee línea a línea en hilos propios y se
//!   emite en tiempo real como eventos `python://output`
//!   `{stream: "stdout"|"stderr", line}`; al terminar se emite `python://exit`
//!   `{code}` y al arrancar `python://start` `{pid}`.
//! - `stop_python` mata el grupo de procesos del script (hijos incluidos).
//! - Antirrebosadero: como mucho `MAX_LINES_PER_STREAM` líneas emitidas por
//!   stream; el resto se drena sin emitir y se avisa una vez.
//!
//! Variables de entorno del hijo:
//!
//! - `KESTREL_CONFIG` → ruta al config de conexiones (contrato KES-3,
//!   por defecto `~/.config/kestrel/connections.json`).
//! - `PYTHONPATH` → directorio temporal donde se escribe el helper
//!   `kestrel.py` (embebido en el binario vía `include_str!`).

use std::{
    fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

/// Líneas máximas emitidas por stream y ejecución (antirrebosadero).
const MAX_LINES_PER_STREAM: usize = 20_000;
/// Aviso emitido una vez cuando un stream supera el límite.
const TRUNCATION_NOTICE: &str =
    "[kestrel] salida truncada: se superó el límite de líneas de este stream";
/// Mensaje claro cuando no hay `python3` en el PATH.
const MISSING_PYTHON_MSG: &str =
    "no se encontró 'python3' en el PATH. Instala Python 3 para usar el editor de scripts.";
/// Mensaje cuando ya hay una ejecución activa.
const ALREADY_RUNNING_MSG: &str = "ya hay un script en ejecución: detenlo o espera a que termine";

/// Stream de salida de un script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
}

impl Stream {
    pub fn as_str(self) -> &'static str {
        match self {
            Stream::Stdout => "stdout",
            Stream::Stderr => "stderr",
        }
    }
}

/// Callback de emisión de una línea (stdout/stderr) hacia el consumidor.
pub type Emit = dyn Fn(Stream, String) + Send + Sync;

/// Estado global del runner: proceso en ejecución (si lo hay).
///
/// `Arc<Mutex<..>>` para poder liberar el slot desde el hilo de
/// `spawn_blocking` (que no puede retener un `State<'_, _>`).
#[derive(Default)]
pub struct PythonState {
    running: Arc<Mutex<Option<Running>>>,
}

struct Running {
    /// PID del proceso `python3` (== pgid, lanzado con `process_group(0)`).
    pid: u32,
}

impl PythonState {
    pub fn new() -> Self {
        Self::default()
    }
}

fn lock_err(_: std::sync::PoisonError<std::sync::MutexGuard<'_, Option<Running>>>) -> String {
    "estado del runner corrupto".to_string()
}

/// Evento de salida por línea (payload de `python://output`).
#[derive(Debug, Clone, Serialize)]
pub struct OutputEvent {
    pub stream: &'static str,
    pub line: String,
}

/// Evento de arranque (payload de `python://start`).
#[derive(Debug, Clone, Serialize)]
pub struct StartEvent {
    pub pid: u32,
}

/// Evento final (payload de `python://exit`).
#[derive(Debug, Clone, Serialize)]
pub struct ExitEvent {
    pub code: i32,
}

/// Ruta del config de conexiones (env `KESTREL_CONFIG` o `~/.config/kestrel/connections.json`).
pub fn config_path() -> PathBuf {
    if let Some(p) = std::env::var_os("KESTREL_CONFIG") {
        return PathBuf::from(p);
    }
    #[cfg(unix)]
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home)
            .join(".config")
            .join("kestrel")
            .join("connections.json");
    }
    PathBuf::from("connections.json")
}

/// Busca el ejecutable `python3` en el PATH actual.
pub fn find_python3() -> Option<PathBuf> {
    find_python3_from(std::env::var_os("PATH")?.as_ref())
}

/// Busca `python3` en un PATH dado (inyectable para tests).
pub fn find_python3_from(path_env: &std::ffi::OsStr) -> Option<PathBuf> {
    let exe = if cfg!(windows) {
        "python3.exe"
    } else {
        "python3"
    };
    std::env::split_paths(path_env)
        .filter(|p| !p.as_os_str().is_empty())
        .map(|dir| dir.join(exe))
        .find(|p| p.is_file())
}

// ---------------------------------------------------------------------------
// Núcleo puro (sin Tauri) — testeable en unit/integration tests
// ---------------------------------------------------------------------------

fn unique_run_dir() -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("kestrel-py-{}-{nanos}-{n}", std::process::id()))
}

/// Crea el directorio temporal con `script.py` y el helper `kestrel.py`.
pub fn prepare_run_dir(script: &str) -> Result<(PathBuf, PathBuf, PathBuf), String> {
    let dir = unique_run_dir();
    fs::create_dir_all(&dir)
        .map_err(|e| format!("no se pudo crear el directorio temporal: {e}"))?;
    let script_path = dir.join("script.py");
    fs::write(&script_path, script)
        .map_err(|e| format!("no se pudo escribir el script temporal: {e}"))?;
    let helper_path = dir.join("kestrel.py");
    fs::write(&helper_path, include_str!("python/kestrel.py"))
        .map_err(|e| format!("no se pudo escribir el helper kestrel.py: {e}"))?;
    Ok((dir, script_path, helper_path))
}

/// Lanza `python3 -u <script>` con `KESTREL_CONFIG` y `PYTHONPATH` en env.
pub fn spawn_python(
    python: &Path,
    script: &Path,
    run_dir: &Path,
    config: &Path,
) -> Result<Child, String> {
    let mut cmd = Command::new(python);
    cmd.arg("-u")
        .arg(script)
        .env("KESTREL_CONFIG", config)
        .env("PYTHONPATH", run_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Nuevo grupo de procesos: `stop` puede matar el árbol completo.
        // Safety: process_group() no toca memoria del padre más allá del Command.
        cmd.process_group(0);
    }
    cmd.spawn()
        .map_err(|e| format!("error al lanzar python3 ('{}'): {e}", python.display()))
}

/// Drena un stream línea a línea y las emite, con tope antirrebosadero.
fn pump_lines<R>(reader: R, stream: Stream, emit: Arc<Emit>)
where
    R: Read,
{
    let mut reader = BufReader::new(reader);
    let mut emitted: usize = 0;
    let mut truncated = false;
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader.read_line(&mut line).unwrap_or(0);
        if read == 0 {
            break;
        }
        if !truncated && emitted >= MAX_LINES_PER_STREAM {
            truncated = true;
            emit(stream, TRUNCATION_NOTICE.to_string());
        }
        if truncated {
            // Seguir drenando para no bloquear al hijo, pero sin emitir.
            continue;
        }
        let trimmed = line.trim_end_matches(['\n', '\r']).to_string();
        emit(stream, trimmed);
        emitted += 1;
    }
}

/// Ejecuta un script ya lanzado: lee ambas salidas en paralelo y espera.
fn run_prepared(mut child: Child, emit: Arc<Emit>) -> Result<i32, String> {
    let stdout = child.stdout.take().expect("stdout pipe configurada");
    let stderr = child.stderr.take().expect("stderr pipe configurada");
    let emit_out: Arc<Emit> = emit;
    let emit_err = Arc::clone(&emit_out);
    let t_out = thread::spawn(move || pump_lines(stdout, Stream::Stdout, emit_out));
    let t_err = thread::spawn(move || pump_lines(stderr, Stream::Stderr, emit_err));
    let code = child
        .wait()
        .map(|s| s.code().unwrap_or(-1))
        .map_err(|e| format!("error al esperar al proceso python3: {e}"))?;
    // Las lectoras terminan cuando el hijo cierra sus pipes.
    let _ = t_out.join();
    let _ = t_err.join();
    Ok(code)
}

/// Ejecuta un script con el `python3` resuelto del PATH (sin Tauri).
pub fn run_script(script: &str, emit: Arc<Emit>) -> Result<i32, String> {
    let python = find_python3().ok_or_else(|| MISSING_PYTHON_MSG.to_string())?;
    run_script_with(&python, script, &config_path(), emit)
}

/// Ejecuta un script con un `python3` explícito (inyectable para tests).
pub fn run_script_with(
    python: &Path,
    script: &str,
    config: &Path,
    emit: Arc<Emit>,
) -> Result<i32, String> {
    let (run_dir, script_path, _helper) = prepare_run_dir(script)?;
    let result = match spawn_python(python, &script_path, &run_dir, config) {
        Ok(child) => run_prepared(child, emit),
        Err(e) => Err(e),
    };
    // Limpieza best-effort del directorio temporal.
    let _ = fs::remove_dir_all(&run_dir);
    result
}

#[cfg(unix)]
fn kill_process_group(pid: u32) {
    // Safety: pid es el pgid del hijo (process_group(0)); -pid mata el grupo.
    unsafe {
        libc::kill(-(pid as i32), libc::SIGKILL);
    }
}

#[cfg(not(unix))]
fn kill_process_group(_pid: u32) {
    // v1 es Linux (AGENTS.md); en otras plataformas stop queda sin efecto.
}

// ---------------------------------------------------------------------------
// Comandos Tauri
// ---------------------------------------------------------------------------

/// Comando Tauri: lanza `python3 -u <script>` y transmite la salida por eventos.
///
/// Devuelve inmediatamente; la ejecución sigue en `spawn_blocking` y la UI
/// recibe `python://start`, `python://output` y `python://exit`.
#[tauri::command]
pub fn run_python_script(
    script: String,
    app: AppHandle,
    state: State<'_, PythonState>,
) -> Result<(), String> {
    // 1. Reservar el slot de ejecución (uno a la vez).
    let running_arc = Arc::clone(&state.running);
    {
        let running = running_arc.lock().map_err(lock_err)?;
        if running.is_some() {
            return Err(ALREADY_RUNNING_MSG.to_string());
        }
    }

    // 2. Resolver python3 y preparar el directorio temporal.
    let python = find_python3().ok_or_else(|| MISSING_PYTHON_MSG.to_string())?;
    let (run_dir, script_path, _helper) = prepare_run_dir(&script)?;

    // 3. Lanzar el subproceso (grupo propio en Unix para poder matarlo entero).
    let config = config_path();
    let mut child = match spawn_python(&python, &script_path, &run_dir, &config) {
        Ok(child) => child,
        Err(e) => {
            let _ = fs::remove_dir_all(&run_dir);
            return Err(e);
        }
    };
    let pid = child.id();

    // 4. Registrar el proceso en el estado global.
    {
        let mut running = running_arc.lock().map_err(lock_err)?;
        *running = Some(Running { pid });
    }
    let _ = app.emit("python://start", StartEvent { pid });

    let stdout = child.stdout.take().expect("stdout pipe configurada");
    let stderr = child.stderr.take().expect("stderr pipe configurada");

    // 5. Espera + lectura en un hilo de bloqueo de Tauri: la UI nunca se bloquea.
    let app_emit = app.clone();
    let app_exit = app.clone();
    let running_arc = Arc::clone(&running_arc);
    tauri::async_runtime::spawn_blocking(move || {
        let emit: Arc<Emit> = Arc::new(move |stream, line| {
            let _ = app_emit.emit(
                "python://output",
                OutputEvent {
                    stream: stream.as_str(),
                    line,
                },
            );
        });
        let emit_out = Arc::clone(&emit);
        let emit_err = Arc::clone(&emit);
        let t_out = thread::spawn(move || pump_lines(stdout, Stream::Stdout, emit_out));
        let t_err = thread::spawn(move || pump_lines(stderr, Stream::Stderr, emit_err));

        let code = child
            .wait()
            .map(|s| s.code().unwrap_or(-1))
            .map_err(|e| format!("error al esperar al proceso python3: {e}"))
            .unwrap_or(-1);
        let _ = t_out.join();
        let _ = t_err.join();

        let _ = app_exit.emit("python://exit", ExitEvent { code });

        // Liberar el slot solo si sigue apuntando a este proceso.
        if let Ok(mut running) = running_arc.lock()
            && running.as_ref().map(|r| r.pid) == Some(pid)
        {
            *running = None;
        }
        let _ = fs::remove_dir_all(&run_dir);
    });

    Ok(())
}

/// Comando Tauri: mata el script en ejecución (grupo de procesos completo).
#[tauri::command]
pub fn stop_python(state: State<'_, PythonState>) -> Result<bool, String> {
    let running = state.running.lock().map_err(lock_err)?;
    match running.as_ref() {
        Some(r) => {
            kill_process_group(r.pid);
            Ok(true)
        }
        None => Ok(false),
    }
}

// ---------------------------------------------------------------------------
// Tests unitarios (núcleo puro; los de integración viven en tests/)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn python3() -> PathBuf {
        find_python3().expect("python3 disponible en el entorno de test")
    }

    /// Eventos recogidos por un `collector` (alias para el tipo de retorno).
    type Collected = Arc<Mutex<Vec<(Stream, String)>>>;

    fn collector() -> (Collected, Arc<Emit>) {
        let events: Collected = Arc::new(Mutex::new(Vec::new()));
        let events_clone = Arc::clone(&events);
        let emit: Arc<Emit> = Arc::new(move |stream: Stream, line: String| {
            events_clone.lock().unwrap().push((stream, line));
        });
        (events, emit)
    }

    #[test]
    fn find_python3_respects_path_override() {
        // PATH vacío / inexistente → None (caso "python3 ausente").
        assert!(find_python3_from(std::ffi::OsStr::new("/no-existe")).is_none());
        // El PATH actual incluye python3 (el entorno de test lo tiene).
        assert!(find_python3().is_some());
    }

    #[test]
    fn config_path_falls_back_to_home() {
        let prev = std::env::var_os("KESTREL_CONFIG");
        // Safety: solo este test toca KESTREL_CONFIG dentro del binario de tests;
        // el resto de tests pasa el config explícitamente a run_script_with.
        unsafe { std::env::remove_var("KESTREL_CONFIG") };
        let p = config_path();
        assert_eq!(
            p,
            PathBuf::from(std::env::var_os("HOME").unwrap())
                .join(".config")
                .join("kestrel")
                .join("connections.json")
        );
        if let Some(v) = prev {
            unsafe { std::env::set_var("KESTREL_CONFIG", v) };
        }
    }

    #[test]
    fn trivial_script_prints_stdout_and_exits_zero() {
        let (events, emit) = collector();
        let code = run_script_with(&python3(), "print('hola')", &config_path(), emit).unwrap();
        assert_eq!(code, 0);
        let events = events.lock().unwrap();
        assert!(
            events
                .iter()
                .any(|(s, l)| *s == Stream::Stdout && l == "hola")
        );
    }

    #[test]
    fn raising_script_goes_to_stderr_with_nonzero_exit() {
        let (events, emit) = collector();
        let code = run_script_with(
            &python3(),
            "raise RuntimeError('boom-kes12')",
            &config_path(),
            emit,
        )
        .unwrap();
        assert_ne!(code, 0);
        let events = events.lock().unwrap();
        assert!(
            events
                .iter()
                .any(|(s, l)| *s == Stream::Stderr && l.contains("boom-kes12"))
        );
    }

    #[test]
    fn kestrel_config_env_reaches_the_child() {
        let (events, emit) = collector();
        let cfg = std::env::temp_dir().join("kestrel-config-env-test.json");
        let script = "import os; print(os.environ['KESTREL_CONFIG'])";
        let code = run_script_with(&python3(), script, &cfg, emit).unwrap();
        assert_eq!(code, 0);
        let events = events.lock().unwrap();
        assert!(events.iter().any(|(_s, l)| *l == cfg.to_string_lossy()));
    }

    #[test]
    fn runaway_output_is_capped_with_notice() {
        let (events, emit) = collector();
        let script = "for i in range(MAX + 5000)".replace("MAX", &MAX_LINES_PER_STREAM.to_string());
        let script = format!("{script}:\n    print('x' * 10)");
        let code = run_script_with(&python3(), &script, &config_path(), emit).unwrap();
        assert_eq!(code, 0);
        let events = events.lock().unwrap();
        let notice_count = events
            .iter()
            .filter(|(s, l)| *s == Stream::Stdout && l == TRUNCATION_NOTICE)
            .count();
        assert_eq!(
            notice_count, 1,
            "el aviso de truncado se emite exactamente una vez"
        );
        let stdout_count = events.iter().filter(|(s, _)| *s == Stream::Stdout).count();
        assert_eq!(
            stdout_count,
            MAX_LINES_PER_STREAM + 1,
            "se emiten MAX líneas + el aviso"
        );
    }

    #[test]
    fn spawn_failure_of_explicit_python_reports_clearly() {
        let err = run_script_with(
            Path::new("/no-existe/python3"),
            "print('x')",
            &config_path(),
            Arc::new(|_stream, _line| {}),
        )
        .unwrap_err();
        assert!(
            err.contains("python3"),
            "el error debe nombrar python3: {err}"
        );
    }

    #[test]
    fn stop_kills_the_whole_process_group() {
        // `stop_python` mata el grupo de procesos (hijos incluidos): lanzamos
        // un python3 que duerme 60s y verificamos que kill_process_group lo
        // termina antes de tiempo (exit por señal, no código 0).
        let python = python3();
        let (run_dir, script_path, _helper) =
            prepare_run_dir("import time; time.sleep(60)").unwrap();
        let mut child = spawn_python(&python, &script_path, &run_dir, &config_path()).unwrap();
        let pid = child.id();
        let waiter = thread::spawn(move || child.wait().expect("wait del hijo"));
        thread::sleep(std::time::Duration::from_millis(600));
        kill_process_group(pid);
        let status = waiter.join().expect("el hijo debe terminar tras el kill");
        assert_ne!(
            status.code(),
            Some(0),
            "el proceso debe morir por la señal del kill, no salir normalmente"
        );
        let _ = fs::remove_dir_all(&run_dir);
    }
}
