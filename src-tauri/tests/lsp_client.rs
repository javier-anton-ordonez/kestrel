//! Integration tests del cliente LSP de Kestrel (KES-51, paso 4).
//!
//! Ejercitan el cliente contra un servidor falso (`tests/fixtures/fake_lsp_server.py`)
//! sin red, sin puertos y sin Tauri: el bucle completo (handshake, diagnóstico,
//! completion, apagado y el informe del fixture con las tres peticiones que el
//! servidor hace al cliente), el timeout de arranque contra un servidor mudo, el
//! servidor que muere al instante, el estado tras `shutdown`, el apagado de un
//! servidor que dejó un descendiente vivo — un `sleep` que hereda su grupo, lo que
//! un servidor que bifurca deja detrás —, que solo desaparece si el apagado mata el
//! grupo entero y no solo al hijo directo, y el apagado de un servidor que ya se
//! había muerto por su parte: su descendiente sigue ahí y tiene que recogerlo el
//! mismo `shutdown`.
//!
//! El criterio de huérfanos es el de `docs/adr-014-lsp-client.md` §7: al final de
//! cada caso el proceso del fixture tiene que haber desaparecido de `/proc`, y un
//! zombie no cuenta — un `Z` es exactamente el hijo que nadie recogió.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use kestrel_lib::lsp::client::{
    ClientError, ClientStatus, EventStream, LspClient, ServerEvent, ServerLaunch, StartOptions,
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
        let path = std::env::temp_dir().join(format!("kes51-{}-{}", std::process::id(), count));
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

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("fake_lsp_server.py")
}

/// El `python3` del `PATH` real, resuelto **bajo** el cerrojo compartido del
/// `PATH` y devuelto con él.
///
/// Este binario enlaza la lib sin `cfg(test)`, así que
/// [`kestrel_lib::python::find_python3`] no se serializa sola; el guard viaja
/// junto al camino para que el llamador no pueda soltarlo antes de usarlo
/// (KES-51: un lector del `PATH` fuera del cerrojo que usan los mutadores es
/// rojo intermitente).
fn python3() -> (kestrel_lib::python::PathGuard, PathBuf) {
    let guard = kestrel_lib::python::PathGuard::env("PATH");
    let program =
        kestrel_lib::python::find_python3().expect("python3 disponible en el entorno de test");
    (guard, program)
}

/// El lanzamiento del fixture en un modo, y los dos ficheros que deja.
fn launch(mode: &str, dir: &TempDir) -> (ServerLaunch, PathBuf, PathBuf) {
    let pidfile = dir.path().join(format!("{mode}.pid"));
    let reportfile = dir.path().join(format!("{mode}.report.json"));
    let args = vec![
        fixture().into_os_string(),
        mode.into(),
        pidfile.clone().into_os_string(),
        reportfile.clone().into_os_string(),
    ];
    let (_path_guard, program) = python3();
    (ServerLaunch::new(program, args), pidfile, reportfile)
}

fn options(startup: Duration) -> StartOptions {
    StartOptions {
        startup_timeout: startup,
        ..StartOptions::default()
    }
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

/// Espera a que el cliente deje de estar en marcha: el supervisor ya recogió al
/// hijo, con lo que el estado es `Gone`. Si eso no llega, el aserto dice por qué
/// se quedó esperando.
fn wait_until_gone(client: &LspClient) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while client.is_running() {
        assert!(
            Instant::now() < deadline,
            "el servidor murió por su parte pero el cliente sigue en marcha: {:?}",
            client.status()
        );
        thread::sleep(Duration::from_millis(20));
    }
}

/// Muerto es solo que `/proc/<pid>/stat` no esté: un `Z` sigue contando como
/// huérfano sin recoger, que es justo lo que este criterio persigue.
fn process_is_gone(pid: u32) -> bool {
    process_state(pid).is_none()
}

fn assert_process_is_gone(pid: u32) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if process_is_gone(pid) {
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

/// Espera al diagnóstico del fixture, o falla diciendo qué llegó en su lugar.
fn wait_for_diagnostics(events: &EventStream, needle: &str) -> Vec<serde_json::Value> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match events.recv_timeout(Duration::from_millis(20)) {
            Ok(ServerEvent::Diagnostics { diagnostics, .. }) => {
                if diagnostics.iter().any(|item| item["message"] == needle) {
                    return diagnostics;
                }
            }
            Ok(ServerEvent::Exited { reason }) => {
                panic!("el servidor se fue antes de publicar diagnósticos: {reason}");
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                panic!("el stream de eventos se cerró sin diagnósticos")
            }
        }
        assert!(
            Instant::now() < deadline,
            "no llegó ningún diagnóstico con {needle} dentro del plazo"
        );
    }
}

/// El informe del fixture: las tres comprobaciones que hizo sobre las respuestas
/// del cliente.
fn read_report(reportfile: &Path) -> serde_json::Value {
    let raw = fs::read_to_string(reportfile).expect("el fixture escribió su informe");
    serde_json::from_str(&raw).expect("el informe es JSON")
}

#[test]
fn the_whole_loop_ends_without_a_child() {
    let dir = TempDir::new();
    let (launch, pidfile, reportfile) = launch("normal", &dir);
    let (client, events) =
        LspClient::start(&launch, options(Duration::from_secs(5))).expect("arranque del fixture");
    let pid = wait_for_pid(&pidfile);

    assert!(client.is_running());
    assert_eq!(
        client.capabilities()["completionProvider"]["triggerCharacters"],
        serde_json::json!(["."])
    );
    assert_eq!(
        client.initialize_result()["serverInfo"]["name"],
        serde_json::json!("fake-lsp")
    );

    let uri = "file:///tmp/kes51-normal.py";
    client
        .did_open(uri, "python", "import os\n")
        .expect("didOpen");

    let diagnostics = wait_for_diagnostics(&events, "fake-kes51-diagnostic");
    assert!(
        diagnostics
            .iter()
            .any(|item| item["severity"] == serde_json::json!(2)),
        "el diagnóstico del fixture llega entero: {diagnostics:?}"
    );

    let completion = client.completion(uri, 0, 3).expect("completion");
    assert!(
        completion.to_string().contains("fake_kestrel_item"),
        "la completion del servidor llega cruda: {completion}"
    );

    client.shutdown().expect("shutdown");

    let report = read_report(&reportfile);
    for check in ["configuration", "registerCapability", "unknownMethod"] {
        assert_eq!(
            report[check],
            serde_json::json!("ok"),
            "el fixture informa de las respuestas del cliente: {report}"
        );
    }
    assert_process_is_gone(pid);
}

#[test]
fn a_mute_server_hits_the_startup_timeout() {
    let dir = TempDir::new();
    let (launch, pidfile, _report) = launch("mute", &dir);

    let started = Instant::now();
    let result = LspClient::start(&launch, options(Duration::from_secs(1)));
    let elapsed = started.elapsed();
    let err = match result {
        Err(err) => err,
        Ok(_) => panic!("un servidor mudo no puede arrancar"),
    };

    assert!(
        matches!(err, ClientError::StartTimeout { .. }),
        "se esperaba StartTimeout, llegó: {err}"
    );
    assert!(
        elapsed >= Duration::from_secs(1),
        "el timeout de arranque se respeta: {elapsed:?}"
    );
    assert!(
        elapsed <= Duration::from_secs(3),
        "y acota el arranque: {elapsed:?}"
    );

    let pid = wait_for_pid(&pidfile);
    assert_process_is_gone(pid);
}

#[test]
fn a_server_that_dies_at_once_says_it_is_not_there() {
    let dir = TempDir::new();
    let (launch, pidfile, _report) = launch("die", &dir);

    let result = LspClient::start(&launch, options(Duration::from_secs(5)));
    let err = match result {
        Err(err) => err,
        Ok(_) => panic!("un servidor que muere al instante no puede arrancar"),
    };

    let shown = err.to_string();
    match &err {
        ClientError::StartFailed { reason, stderr } => {
            assert!(!reason.is_empty(), "el fallo dice el motivo");
            assert!(
                stderr.contains("fake-kes51-stderr"),
                "el stderr del hijo llega al error: {stderr}"
            );
            assert!(shown.contains(reason.as_str()), "Display lleva el motivo");
        }
        other => panic!("se esperaba StartFailed, llegó: {other}"),
    }

    let pid = wait_for_pid(&pidfile);
    assert_process_is_gone(pid);
}

#[test]
fn after_shutdown_the_client_reports_it_is_gone() {
    let dir = TempDir::new();
    let (launch, pidfile, _report) = launch("normal", &dir);
    let (client, _events) =
        LspClient::start(&launch, options(Duration::from_secs(5))).expect("arranque del fixture");
    let pid = wait_for_pid(&pidfile);

    let uri = "file:///tmp/kes51-gone.py";
    client
        .did_open(uri, "python", "x = 1\n")
        .expect("didOpen antes del apagado");
    client.shutdown().expect("shutdown");

    assert!(!client.is_running());
    assert!(
        matches!(client.status(), ClientStatus::Gone { .. }),
        "el estado es Gone: {:?}",
        client.status()
    );
    assert!(
        client.completion(uri, 0, 0).is_err(),
        "no se pide completion a un servidor ido"
    );
    assert!(
        client.did_change(uri, "x = 2\n").is_err(),
        "no se manda didChange a un servidor ido"
    );

    assert_process_is_gone(pid);
}

#[test]
fn a_clean_shutdown_takes_the_server_and_its_descendant_with_it() {
    let dir = TempDir::new();
    let (launch, pidfile, reportfile) = launch("descendant", &dir);
    let (client, _events) =
        LspClient::start(&launch, options(Duration::from_secs(5))).expect("arranque del fixture");
    let (pid, descendant) = wait_for_pids(&pidfile);

    assert!(
        !process_is_gone(descendant),
        "el descendiente {descendant} del fixture tiene que estar vivo antes del apagado"
    );

    let uri = "file:///tmp/kes51-descendant.py";
    client
        .did_open(uri, "python", "x = 1\n")
        .expect("didOpen antes del apagado");
    client.shutdown().expect("shutdown");

    assert_process_is_gone(pid);
    assert_process_is_gone(descendant);

    let report = read_report(&reportfile);
    assert_eq!(
        report["configuration"],
        serde_json::json!("ok"),
        "el hijo directo sale por su propio pie, con su informe: {report}"
    );
}

#[test]
fn shutdown_takes_the_group_with_it_when_the_server_already_died_alone() {
    let dir = TempDir::new();
    let (launch, pidfile, _report) = launch("orphan", &dir);
    let (client, _events) =
        LspClient::start(&launch, options(Duration::from_secs(5))).expect("arranque del fixture");
    let (pid, descendant) = wait_for_pids(&pidfile);

    let uri = "file:///tmp/kes51-orphan.py";
    client
        .did_open(uri, "python", "import os\n")
        .expect("didOpen que deja al servidor por su cuenta");
    wait_until_gone(&client);

    assert!(
        !process_is_gone(descendant),
        "el descendiente {descendant} sigue vivo con el servidor ya muerto"
    );
    assert!(
        matches!(
            client.status(),
            ClientStatus::Gone { reason } if reason.contains("exited with code 3")
        ),
        "la razón de la muerte es la del servidor y no otra: {:?}",
        client.status()
    );

    client.shutdown().expect("shutdown");

    assert_process_is_gone(pid);
    assert_process_is_gone(descendant);
}
