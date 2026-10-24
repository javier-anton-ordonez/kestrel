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
//! - `run_python_script` (comando Tauri) escribe el script del usuario **tal
//!   cual**, un launcher fijo ([`LAUNCHER`]) y el helper `kestrel.py` en un
//!   directorio temporal, lanza `python3 -u launcher.py` en un **nuevo grupo de
//!   procesos** (Unix) y mueve toda la espera/lectura a
//!   `tauri::async_runtime::spawn_blocking`: la UI nunca se bloquea.
//! - El launcher monta el contexto —el módulo `kestrel` y la conexión activa
//!   como `db`— y ejecuta el script con `runpy`. El texto del usuario nunca
//!   entra en el código Python que se ejecuta, así que no hay nada que
//!   interpolar ni escapar, y `script.py` conserva los números de línea que el
//!   traceback necesita para señalar el error (KES-18).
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
//! - `KESTREL_CONFIG` → ruta al config de conexiones (contrato KES-3). El
//!   runner la resuelve SIEMPRE a través de `config::kestrel_config_dir()`
//!   (`KESTREL_CONFIG_DIR` → `XDG_CONFIG_HOME` → `HOME`; fuente única, KES-3 /
//!   KES-17) y se la pasa al hijo tal cual: `KESTREL_CONFIG` es **salida**
//!   hacia el subproceso, no un override de entrada para el runner. `kestrel.py`
//!   la usa como override de su fallback standalone (ver `kestrel.py`).
//! - `PYTHONPATH` → directorio temporal donde se escriben el helper
//!   `kestrel.py` (embebido en el binario vía `include_str!`) y `launcher.py`.
//! - `KESTREL_SCRIPT` → ruta de `script.py`: qué archivo ejecuta el launcher.
//! - `KESTREL_CONNECTION_ID` → id de la conexión a montar como `db`; se
//!   suprime cuando no hay conexión activa, y entonces el script falla al
//!   usar `db` con `NameError` (KES-18).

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

use crate::config::ConnectionEntry;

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
pub(crate) struct OutputEvent {
    pub stream: &'static str,
    pub line: String,
}

/// Evento de arranque (payload de `python://start`).
#[derive(Debug, Clone, Serialize)]
pub(crate) struct StartEvent {
    pub pid: u32,
}

/// Evento final (payload de `python://exit`).
#[derive(Debug, Clone, Serialize)]
pub(crate) struct ExitEvent {
    pub code: i32,
}

/// Ruta del config de conexiones (contrato KES-3).
///
/// Fuente única: delega en `config::kestrel_config_dir()` (KES-3), que honra
/// `KESTREL_CONFIG_DIR` → `XDG_CONFIG_HOME` → `HOME`. python.rs **no**
/// reimplementa la resolución (fix KES-17: el resolver propio ignoraba XDG y
/// podía divergir del path que usa la app). El path resuelto se pasa al hijo
/// vía la env `KESTREL_CONFIG` en [`spawn_python`] — esa env es *salida* hacia
/// el subproceso, no un override de entrada para el runner.
pub(crate) fn config_path() -> PathBuf {
    crate::config::kestrel_config_dir().join("connections.json")
}

/// Cerrojo único del `PATH` del proceso bajo `cargo test`.
///
/// `PATH` es global al proceso y el runner de cargo es paralelo, así que fijarlo
/// en un test y leerlo en otro sin el mismo cerrojo hacía fallar la suite: los
/// tests de `crate::lsp::bridge` fijaban un `PATH` falso bajo su propio mutex y
/// un lector de `python3` leía el `PATH` real sin pasar por ninguna guardia
/// (KES-51, defecto de baseline intermitente). La regla es que **leer y fijar
/// comparten este mutex**: un test que fija `PATH` impide que otro lo lea a
/// medias.
///
/// El módulo no lleva `#[cfg(test)]` porque [`PathGuard`] —que vive en la lib de
/// producción— toma su cerrojo; quien no compila bajo `cfg(test)` es el
/// [`lock_path`] público de más abajo y, con él, el único intento de producción
/// de tomarlo. Un binario de integración de `tests/` enlaza la lib **sin**
/// `cfg(test)`, así que ahí ese `lock_path` no existe y el lector debe tomar la
/// guardia que sí se exporta, [`PathGuard`] —cuyo `_serial` es este mismo mutex.
pub(crate) mod path_serial {
    use std::sync::Mutex;

    pub static PATH_LOCK: Mutex<()> = Mutex::new(());

    /// Toma [`PATH_LOCK`], sobrevive a un cerrojo envenenado.
    ///
    /// Un test que paniquea mientras sostiene el cerrojo lo envenena; recuperar
    /// el guard interior es aquí lo correcto, porque el dato protegido es el
    /// `PATH` —que [`super::PathGuard`] ya restauró al salir— y no una
    /// invariante que el panic pueda haber roto.
    pub fn lock_path() -> std::sync::MutexGuard<'static, ()> {
        PATH_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

pub use path_serial::PATH_LOCK;

/// El `PATH` que un hilo se ha instalado a sí mismo.
///
/// Un [`PathGuard`] instala el `PATH` falso del test **en el proceso** —para
/// que lo vean también los hijos— y además lo anota en el hilo que lo
/// instaló. La anotación es lo que deja que ese mismo hilo lea el `PATH` sin
/// tomar el cerrojo que el propio guard sostiene: el cerrojo no es reentrante,
/// así que un lector que lo tomara dentro del ámbito del guard se colgaría.
/// Un hilo distinto del que instaló el guard no tiene anotación: lee el
/// `PATH` del proceso tomándolo el cerrojo, y espera a que el guard se
/// suelte — que es la invariante de KES-51.
#[derive(Clone)]
enum OwnPath {
    /// El hilo no instaló ningún `PATH`: el lector lee el del proceso.
    Inherit,
    /// El hilo se instaló un `PATH`; `None` es "no hay `PATH`".
    Installed(Option<std::ffi::OsString>),
}

thread_local! {
    static OWN_PATH: std::cell::RefCell<OwnPath> =
        const { std::cell::RefCell::new(OwnPath::Inherit) };
}

/// El `PATH` instalado por este hilo, si lo hay.
fn own_path() -> OwnPath {
    OWN_PATH.with(|cell| cell.borrow().clone())
}

/// Anota el `PATH` instalado por este hilo y devuelve el que había antes.
fn install_own_path(path: Option<std::ffi::OsString>) -> OwnPath {
    OWN_PATH.with(|cell| std::mem::replace(&mut *cell.borrow_mut(), OwnPath::Installed(path)))
}

/// Devuelve al hilo la anotación que tenía antes de que el guard la tocara.
fn restore_own_path(previous: OwnPath) {
    OWN_PATH.with(|cell| *cell.borrow_mut() = previous);
}

/// Toma el cerrojo del `PATH` del proceso; solo existe bajo `cargo test`.
///
/// Es la puerta que un test **interno** de la lib usa para leer el `PATH` bajo
/// el mismo cerrojo que [`PathGuard`]. Un test de `tests/` no puede llamarla
/// —en ese binario la lib no compila `cfg(test)`— y en su lugar sostiene un
/// [`PathGuard`].
#[cfg(test)]
pub fn lock_path() -> std::sync::MutexGuard<'static, ()> {
    path_serial::lock_path()
}

/// Fija el `PATH` del proceso y lo restaura al salir del ámbito.
///
/// Existe porque una mutación manual —`set_var` seguido de un `set_var` de
/// restauración al final del cuerpo del test— deja el `PATH` apuntando a un
/// directorio temporal para **todo el resto del proceso** en cuanto algo
/// paniquea entre las dos líneas, y a partir de ahí cualquier test que resuelva
/// `python3` falla en cascada. El `Drop` restaura el valor capturado también en
/// el camino del panic, que es el que una restauración manual no cubre.
///
/// El guard sostiene el cerrojo del `PATH` mientras vive, de modo que fijar y
/// leer quedan serializados. En un binario de integración es la herramienta
/// **única**, porque ahí el `#[cfg(test)]` de [`lock_path`] no compila y
/// [`find_python3`] no se serializa solo: su helper `python3()` resuelve el
/// camino sosteniendo un `PathGuard`. En el binario de test de la lib, en
/// cambio, [`find_python3`] ya toma ese cerrojo, así que un `PathGuard` a la vez
/// se autobloquea —el `Mutex` no es reentrante—.
///
/// Para que el hilo que instala el `PATH` falso pueda **leerlo** sin tomar el
/// cerrojo que el propio guard sostiene, el guard anota el valor en ese hilo
/// ([`OwnPath`]): ese hilo lee su propia anotación y ningún otro la ve. Un
/// hilo ajeno no tiene anotación y lee el `PATH` del proceso tomándolo el
/// cerrojo, con lo que espera a que el guard se suelte.
///
/// Vive en la lib, y no en `#[cfg(test)]`, precisamente porque `tests/*.rs` la
/// necesita en un binario que no compila los tests de la lib.
pub struct PathGuard {
    _serial: std::sync::MutexGuard<'static, ()>,
    saved: Option<std::ffi::OsString>,
    own: OwnPath,
}

impl PathGuard {
    /// Fija `PATH` a `value` bajo el cerrojo, capturando el valor anterior.
    pub fn set(value: &std::ffi::OsStr) -> Self {
        let serial = path_serial::lock_path();
        let saved = read_path();
        // SAFETY: el guard sostiene el cerrojo del PATH desde aquí hasta su
        // Drop, y todo lector del PATH en tests pasa por ese mismo cerrojo.
        unsafe { std::env::set_var("PATH", value) };
        let own = install_own_path(Some(value.to_os_string()));
        Self {
            _serial: serial,
            saved,
            own,
        }
    }

    /// Quita `PATH` del entorno bajo el cerrojo, lo que mide el caso "python3
    /// ausente" con independencia del `PATH` real de la máquina.
    pub fn unset() -> Self {
        let serial = path_serial::lock_path();
        let saved = read_path();
        // SAFETY: ver `set`.
        unsafe { std::env::remove_var("PATH") };
        let own = install_own_path(None);
        Self {
            _serial: serial,
            saved,
            own,
        }
    }

    /// Fija `PATH` al `value` de `var`, o lo quita cuando `var` no está, bajo el
    /// cerrojo, capturando el valor anterior.
    ///
    /// El caso "sin `PATH`" no se puede cubrir con [`Self::set`] —una env var no
    /// tiene un valor OsStr que diga "ausente"— y es el que mide el
    /// `LspStatusState::NoServer` en un binario de integración, donde el `PATH`
    /// real de la máquina podría contener un `pylsp` instalado.
    pub fn env(var: &str) -> Self {
        match std::env::var_os(var) {
            Some(value) => Self::set(value.as_os_str()),
            None => Self::unset(),
        }
    }
}

impl Drop for PathGuard {
    fn drop(&mut self) {
        // SAFETY: ver `set`; el cerrojo que serializa la escritura sigue vivo
        // hasta después de este bloque, porque el campo se suelta al final.
        match self.saved.take() {
            Some(value) => unsafe { std::env::set_var("PATH", value) },
            None => unsafe { std::env::remove_var("PATH") },
        }
        restore_own_path(std::mem::replace(&mut self.own, OwnPath::Inherit));
    }
}

/// El `PATH` del proceso leído del ambiente: el **único** punto de la lib que
/// lo lee.
///
/// Vive aparte de [`path_env`] porque lo leen tres cosas con Cerrojos
/// distintos: el propio [`path_env`] —que además toma el cerrojo—, el guard,
/// que lo lee para guardar el valor anterior, y el test de KES-51, que lo lee
/// con el cerrojo ya tomado: un lector que tomara el cerrojo dentro de ese
/// ámbito se colgaría, porque el `Mutex` no es reentrante.
fn read_path() -> Option<std::ffi::OsString> {
    std::env::var_os("PATH")
}

/// El `PATH` del proceso: **el único punto de lectura** de toda la lib.
///
/// La invariante de KES-51 (y su cierre en KES-55) es que **todo** lector del
/// `PATH` del proceso pasa por aquí: [`find_python3`] y el plan de
/// `crate::lsp::bridge` no tocan el ambiente por su cuenta, así que no hay una
/// segunda forma de leerlo que pudiera saltarse el cerrojo.
///
/// Hay dos maneras de responder, y ninguna se salta el cerrojo:
///
/// - Si el hilo se instaló un `PATH` con un [`PathGuard`], la respuesta es esa
///   anotación ([`OwnPath`]). El hilo ya sostiene el cerrojo —el guard lo
///   tomó— y el `Mutex` no es reentrante: volver a tomarlo dentro del ámbito
///   del guard sería un autobloqueo.
/// - Si no, la respuesta es el `PATH` del proceso. En el binario de test de la
///   lib la lectura **toma el cerrojo**, con lo que un lector espera a que el
///   guard que fijó el `PATH` se suelte y nunca lo ve a medias. En el binario
///   de producción el `#[cfg(test)]` no compila y la lectura no adquiere
///   cerrojo alguno: la app lee su `PATH` real sin coste ni dependencia de
///   tests.
///
/// Un binario de integración enlaza la lib sin `cfg(test)`, así que ahí la
/// lectura del `PATH` del proceso **no** se serializa sola: el llamador debe
/// resolverla sosteniendo un [`PathGuard`] —el helper `python3()` de cada
/// `tests/*.rs` lo devuelve junto al camino para que el orden no se pueda
/// olvidar—. Queda fuera de la serialización, por tanto, un lector de otro
/// hilo que lea el `PATH` del proceso sin anotación propia mientras otro
/// hilo sostiene un guard. En los tres binarios de integración afectados
/// (`lsp_bridge`, `lsp_client`, `python_runner`) ninguna aserción depende de
/// esa lectura: las que dependen del `PATH` las hace el propio hilo que
/// instala el guard, y las demás no lo miran. El hueco, por tanto, no puede
/// voltear ninguna.
pub fn path_env() -> Option<std::ffi::OsString> {
    if let OwnPath::Installed(path) = own_path() {
        return path;
    }
    #[cfg(test)]
    let _serial = lock_path();
    read_path()
}

/// Busca el ejecutable `python3` en el `PATH` actual, leído por [`path_env`].
pub fn find_python3() -> Option<PathBuf> {
    find_python3_from(path_env()?.as_ref())
}

/// Busca `python3` en un PATH dado (inyectable para tests).
pub(crate) fn find_python3_from(path_env: &std::ffi::OsStr) -> Option<PathBuf> {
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

// Núcleo puro (sin Tauri) — testeable en unit/integration tests

fn unique_run_dir() -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("kestrel-py-{}-{nanos}-{n}", std::process::id()))
}

/// Launcher que se ejecuta en lugar del script del usuario: monta `kestrel` y
/// la conexión activa como `db`, y lanza el script con `runpy`.
///
/// No es una plantilla porque no tiene nada que parametrizar —el script y la
/// conexión viajan por `KESTREL_SCRIPT` y `KESTREL_CONNECTION_ID`—, y ser una
/// const hace imposible que lo escrito se desincronice de lo ejecutado. El
/// texto del usuario nunca entra en el código Python que se ejecuta: no hay
/// nada que interpolar ni que escapar, y `run_path` compila `script.py` tal
/// cual, de modo que un traceback señala su fichero y su línea reales.
///
/// `db` solo se inyecta si hay conexión: sin ella el script falla con
/// `NameError: name 'db' is not defined`, que dice lo que falta, en vez de un
/// `AttributeError` sobre `None`.
pub(crate) const LAUNCHER: &str = r#"
import os
import runpy

import kestrel

_globals = {"kestrel": kestrel}
_connection_id = os.environ.get("KESTREL_CONNECTION_ID")
if _connection_id:
    _globals["db"] = kestrel.connect(kestrel.find_connection(_connection_id))

runpy.run_path(os.environ["KESTREL_SCRIPT"], init_globals=_globals, run_name="__main__")
"#;

/// Los tres ficheros de una ejecución, todos en el mismo directorio temporal
/// (el que va en `PYTHONPATH`, de modo que el launcher importe el helper de al
/// lado).
pub(crate) struct PreparedRun {
    pub dir: PathBuf,
    pub script_path: PathBuf,
    pub launcher_path: PathBuf,
}

/// Escribe `script.py` (verbatim), `launcher.py` y `kestrel.py` en un directorio
/// temporal nuevo.
pub(crate) fn prepare_run_dir(script: &str) -> Result<PreparedRun, String> {
    let dir = unique_run_dir();
    fs::create_dir_all(&dir)
        .map_err(|e| format!("no se pudo crear el directorio temporal: {e}"))?;
    let script_path = write_run_file(&dir, "script.py", script, "el script temporal")?;
    let launcher_path = write_run_file(&dir, "launcher.py", LAUNCHER, "el launcher")?;
    write_run_file(
        &dir,
        "kestrel.py",
        include_str!("python/kestrel.py"),
        "el helper kestrel.py",
    )?;
    Ok(PreparedRun {
        dir,
        script_path,
        launcher_path,
    })
}

fn write_run_file(dir: &Path, name: &str, contents: &str, what: &str) -> Result<PathBuf, String> {
    let path = dir.join(name);
    fs::write(&path, contents).map_err(|e| format!("no se pudo escribir {what}: {e}"))?;
    Ok(path)
}

/// Lanza `python3 -u launcher.py` con el contexto de la ejecución en el entorno.
///
/// `connection_id` es el de la conexión activa: se exporta como
/// `KESTREL_CONNECTION_ID` y, si falta o está vacío, se **suprime** del entorno
/// del hijo para que un valor heredado no pueda montar una conexión fantasma.
pub(crate) fn spawn_python(
    python: &Path,
    run: &PreparedRun,
    config: &Path,
    connection_id: Option<&str>,
) -> Result<Child, String> {
    let mut cmd = Command::new(python);
    cmd.arg("-u")
        .arg(&run.launcher_path)
        .env("KESTREL_CONFIG", config)
        .env("KESTREL_SCRIPT", &run.script_path)
        .env("PYTHONPATH", &run.dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match connection_id.filter(|id| !id.trim().is_empty()) {
        Some(id) => {
            cmd.env("KESTREL_CONNECTION_ID", id);
        }
        None => {
            cmd.env_remove("KESTREL_CONNECTION_ID");
        }
    }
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
pub fn run_script(
    script: &str,
    connection_id: Option<&str>,
    emit: Arc<Emit>,
) -> Result<i32, String> {
    let python = find_python3().ok_or_else(|| MISSING_PYTHON_MSG.to_string())?;
    run_script_with(&python, script, &config_path(), connection_id, emit)
}

/// Ejecuta un script con un `python3` explícito (inyectable para tests).
///
/// `connection_id` es la conexión a montar como `db`; `None` deja el script sin
/// contexto.
pub fn run_script_with(
    python: &Path,
    script: &str,
    config: &Path,
    connection_id: Option<&str>,
    emit: Arc<Emit>,
) -> Result<i32, String> {
    let run = prepare_run_dir(script)?;
    let result = spawn_python(python, &run, config, connection_id)
        .and_then(|child| run_prepared(child, emit));
    let _ = fs::remove_dir_all(&run.dir);
    result
}

/// Comando Tauri: lanza `python3 -u launcher.py` y transmite la salida por
/// eventos.
///
/// Devuelve inmediatamente; la ejecución sigue en `spawn_blocking` y la UI
/// recibe `python://start`, `python://output` y `python://exit`.
///
/// `connection` es la conexión activa de la UI y se monta como `db` antes de
/// ejecutar el script (KES-18): quien cambia de conexión en el visor cambia lo
/// que viaja en esta llamada, no un fichero. Es opcional también en el IPC —
/// si el payload no trae la clave, llega como `None` y el script corre sin `db`
/// (y falla con `NameError` si lo usa).
#[tauri::command]
pub fn run_python_script(
    script: String,
    connection: Option<ConnectionEntry>,
    app: AppHandle,
    state: State<'_, PythonState>,
) -> Result<(), String> {
    let running_arc = Arc::clone(&state.running);
    {
        let running = running_arc.lock().map_err(lock_err)?;
        if running.is_some() {
            return Err(ALREADY_RUNNING_MSG.to_string());
        }
    }

    let python = find_python3().ok_or_else(|| MISSING_PYTHON_MSG.to_string())?;
    let run = prepare_run_dir(&script)?;
    let connection_id = connection.map(|entry| entry.id);

    let mut child = match spawn_python(&python, &run, &config_path(), connection_id.as_deref()) {
        Ok(child) => child,
        Err(e) => {
            let _ = fs::remove_dir_all(&run.dir);
            return Err(e);
        }
    };
    let pid = child.id();

    {
        let mut running = running_arc.lock().map_err(lock_err)?;
        *running = Some(Running { pid });
    }
    let _ = app.emit("python://start", StartEvent { pid });

    let stdout = child.stdout.take().expect("stdout pipe configurada");
    let stderr = child.stderr.take().expect("stderr pipe configurada");

    let app_emit = app.clone();
    let app_exit = app.clone();
    let run_dir = run.dir;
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
            crate::child::kill_process_group(r.pid);
            Ok(true)
        }
        None => Ok(false),
    }
}

// Tests unitarios (núcleo puro; los de integración viven en tests/)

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
        assert!(find_python3_from(std::ffi::OsStr::new("/no-existe")).is_none());
        assert!(find_python3().is_some());
    }

    /// El defecto de KES-51: un test fijaba `PATH` y el lector de `find_python3`
    /// no esperaba, así que la suite paralela era roja intermitente. No hay
    /// forma determinista de forzar el interleaving desde un test (el scheduler
    /// decide), así que se cubren las dos propiedades que lo hacían posible:
    /// el guard restaura también si el cuerpo paniquea, y leer y fijar `PATH`
    /// comparten el mismo cerrojo, de modo que no pueden intercalarse.
    ///
    /// La restauración se mide contra el valor que el **propio test** capturó
    /// bajo el cerrojo justo antes de fijarlo, no contra una lectura a pelo del
    /// ambiente: en el runner paralelo otro test de la lib puede estar
    /// sosteniendo su [`PathGuard::unset`] —los de `crate::lsp::bridge` lo
    /// hacen durante todo su cuerpo— y un snapshot sin cerrojo convierte esa
    /// ventana ajena en un rojo intermitente de este test, que es lo que
    /// medía el defecto de KES-51 en su segunda forma.
    ///
    /// El valor fijado se comprueba leyendo el `PATH` **dentro** del ámbito del
    /// guard, pero sin volver a tomar el cerrojo: el guard lo sostiene él mismo
    /// mientras vive y el `Mutex` no es reentrante, así que un `lock_path()`
    /// anidado sería un autobloqueo. Esa lectura la serializa el propio guard,
    /// y pasa por [`read_path`], el único punto del módulo que lee el `PATH` del
    /// ambiente.
    #[test]
    fn path_guard_restores_on_panic_and_shares_the_reader_lock() {
        let temp = crate::test_env::TempDir::new("path-guard-panic");
        let before = {
            let held = lock_path();
            let before = read_path();
            drop(held);
            before
        };
        let result = std::panic::catch_unwind(|| {
            let _path = PathGuard::set(temp.path().as_os_str());
            assert_eq!(
                read_path().as_deref(),
                Some(temp.path().as_os_str()),
                "el guard fija el PATH del test mientras vive"
            );
            panic!("el cuerpo paniquea con el PATH ya fijado");
        });
        assert!(result.is_err(), "el cuerpo del test tenía que paniquear");
        {
            let held = lock_path();
            assert_eq!(
                read_path(),
                before,
                "el PATH vuelve al valor que el test capturó antes de fijarlo, aunque el cuerpo paniquee"
            );
            drop(held);
        }

        let held = lock_path();
        let (tx, rx) = std::sync::mpsc::channel::<Option<PathBuf>>();
        let waiter = std::thread::spawn(move || {
            let _ = tx.send(find_python3());
        });
        assert!(
            rx.recv_timeout(std::time::Duration::from_millis(100))
                .is_err(),
            "find_python3 no puede resolver mientras otro sostiene el cerrojo del PATH"
        );
        drop(held);
        let found = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("una vez suelto el cerrojo, find_python3 resuelve");
        waiter.join().expect("el lector no paniquea");
        assert!(found.is_some(), "y resuelve el python3 real del entorno");
    }

    /// `config_path()` delega en la resolución de KES-3 (`kestrel_config_dir`)
    /// y añade el nombre de fichero del contrato; no tiene lógica propia.
    #[test]
    fn config_path_falls_back_to_home() {
        // Guard RAII (KES-17): fija y restaura el entorno de forma
        // paralelo-safe. Antes, `config::tests::config_dir_resolution` dejaba
        // HOME borrado a nivel de proceso y este test (que leía el HOME
        // ambiente) paniqueba bajo el runner paralelo de cargo test. Ahora el
        // test ni siquiera depende del HOME ambiente: fija el suyo.
        let _guard =
            crate::test_env::EnvGuard::capture(&["KESTREL_CONFIG_DIR", "XDG_CONFIG_HOME", "HOME"]);
        // SAFETY: el guard restaura las tres variables al salir del test.
        unsafe {
            std::env::remove_var("KESTREL_CONFIG_DIR");
            std::env::remove_var("XDG_CONFIG_HOME");
            std::env::set_var("HOME", "/tmp/kestrel-py-home");
        }
        assert_eq!(
            config_path(),
            PathBuf::from("/tmp/kestrel-py-home")
                .join(".config")
                .join("kestrel")
                .join("connections.json")
        );

        // XDG gana a HOME (resolución idéntica a config::kestrel_config_dir).
        unsafe {
            std::env::set_var("XDG_CONFIG_HOME", "/tmp/kestrel-py-xdg");
        }
        assert_eq!(
            config_path(),
            PathBuf::from("/tmp/kestrel-py-xdg")
                .join("kestrel")
                .join("connections.json")
        );

        // El override KESTREL_CONFIG_DIR también se aplica (mismo resolver).
        unsafe {
            std::env::remove_var("XDG_CONFIG_HOME");
            std::env::set_var("KESTREL_CONFIG_DIR", "/tmp/kestrel-py-override");
        }
        assert_eq!(
            config_path(),
            PathBuf::from("/tmp/kestrel-py-override").join("connections.json")
        );
        // `_guard` restaura HOME/XDG_CONFIG_HOME/KESTREL_CONFIG_DIR al salir.
    }

    /// El fallback *standalone* de `kestrel.py` (sin `KESTREL_CONFIG`)
    /// reproduce el orden de resolución de `config::kestrel_config_dir`
    /// (KESTREL_CONFIG_DIR → XDG_CONFIG_HOME → HOME; KES-17). El env se fija
    /// solo en el proceso hijo (`Command::env`/`env_remove`), así que este
    /// test es paralelo-safe sin tocar el entorno del proceso de tests.
    #[test]
    fn kestrel_py_default_config_mirrors_kestrel_resolution() {
        let run = prepare_run_dir("").unwrap();
        let python = python3();
        let default_config = |override_dir: Option<&str>, xdg: Option<&str>| -> String {
            let mut cmd = Command::new(&python);
            cmd.arg("-c")
                .arg("import kestrel; print(kestrel.config_path())")
                .env("PYTHONPATH", &run.dir)
                .env("HOME", "/tmp/kestrel-py-default-home")
                .env_remove("KESTREL_CONFIG");
            match override_dir {
                Some(dir) => {
                    cmd.env("KESTREL_CONFIG_DIR", dir);
                }
                None => {
                    cmd.env_remove("KESTREL_CONFIG_DIR");
                }
            }
            match xdg {
                Some(dir) => {
                    cmd.env("XDG_CONFIG_HOME", dir);
                }
                None => {
                    cmd.env_remove("XDG_CONFIG_HOME");
                }
            }
            let out = cmd.output().expect("python3 -c kestrel.config_path");
            assert!(out.status.success(), "kestrel.config_path debe imprimir");
            String::from_utf8(out.stdout)
                .expect("stdout utf-8")
                .trim()
                .to_string()
        };

        // Sin XDG ni override → HOME/.config/kestrel/connections.json.
        assert_eq!(
            default_config(None, None),
            "/tmp/kestrel-py-default-home/.config/kestrel/connections.json"
        );
        // XDG gana a HOME — el fallback ya no ignora XDG (hallazgo KES-17).
        assert_eq!(
            default_config(None, Some("/tmp/kestrel-py-xdg")),
            "/tmp/kestrel-py-xdg/kestrel/connections.json"
        );
        // KESTREL_CONFIG_DIR gana a todo, igual que el resolver Rust.
        assert_eq!(
            default_config(
                Some("/tmp/kestrel-py-override"),
                Some("/tmp/kestrel-py-xdg")
            ),
            "/tmp/kestrel-py-override/connections.json"
        );

        let _ = fs::remove_dir_all(&run.dir);
    }

    #[test]
    fn trivial_script_prints_stdout_and_exits_zero() {
        let (events, emit) = collector();
        let code =
            run_script_with(&python3(), "print('hola')", &config_path(), None, emit).unwrap();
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
            None,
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
        let code = run_script_with(&python3(), script, &cfg, None, emit).unwrap();
        assert_eq!(code, 0);
        let events = events.lock().unwrap();
        assert!(events.iter().any(|(_s, l)| *l == cfg.to_string_lossy()));
    }

    #[test]
    fn runaway_output_is_capped_with_notice() {
        let (events, emit) = collector();
        let script = "for i in range(MAX + 5000)".replace("MAX", &MAX_LINES_PER_STREAM.to_string());
        let script = format!("{script}:\n    print('x' * 10)");
        let code = run_script_with(&python3(), &script, &config_path(), None, emit).unwrap();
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
            None,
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
        let run = prepare_run_dir("import time; time.sleep(60)").unwrap();
        let mut child = spawn_python(&python, &run, &config_path(), None).unwrap();
        let pid = child.id();
        let waiter = thread::spawn(move || child.wait().expect("wait del hijo"));
        thread::sleep(std::time::Duration::from_millis(600));
        crate::child::kill_process_group(pid);
        let status = waiter.join().expect("el hijo debe terminar tras el kill");
        assert_ne!(
            status.code(),
            Some(0),
            "el proceso debe morir por la señal del kill, no salir normalmente"
        );
        let _ = fs::remove_dir_all(&run.dir);
    }
}
