//! The LSP client: one external server, one child process, three stdio pipes — KES-51.
//!
//! [`super::framing`] builds and splits the bytes and [`super::discovery`] /
//! [`super::lsp_conf`] decide *what* to run; this module is the transport and the
//! lifecycle: it starts the server, speaks JSON-RPC 2.0 over its stdio, answers
//! the few requests a server makes of a client, and makes sure no child outlives
//! the editor (`docs/adr-014-lsp-client.md` §7 lifecycle, §8 honesty rule).
//!
//! It is deliberately **synchronous and built on std threads** — the same shape as
//! the Python runner (`python::spawn_python`) and for the same reason: this
//! process has no async runtime, the work is one pipe per direction, and a
//! blocking read on a pipe is what a thread is for.
//!
//! What is running once [`LspClient::start`] returns:
//!
//! - a **reader** thread owning the child's `stdout`: it feeds
//!   [`framing::Decoder`] and dispatches every message it completes.
//! - a **writer** thread owning the child's `stdin`, fed by a channel, so sending
//!   never blocks on the pipe; when the server stops reading its input the
//!   channel closes and the sender learns it instead of hanging.
//! - a **stderr** thread keeping the last [`MAX_STDERR_LINES`] lines: a server
//!   that dies on startup says why there, and that is what a failed start shows.
//! - a **supervisor** thread waiting for the child. It is the one that marks the
//!   client gone and reaps the process, so nothing here leaves a zombie and no
//!   waiter hangs on a dead server.
//!
//! All shared state lives behind `Arc<Inner>`: [`LspClient`] is a cheap `Clone`
//! handle, and the server belongs to the handle — not to each copy of it, which is
//! why `Drop` is implemented on `Inner`.
//!
//! Two things the protocol forces on any client:
//!
//! - A server may **ask** the client for things (`workspace/configuration` for
//!   per-document settings, `client/registerCapability` to register something
//!   dynamically). Every request gets an answer: Kestrel has no settings to hand
//!   out and registers nothing, so it answers what the protocol allows and refuses
//!   anything it does not implement with JSON-RPC's `-32601` instead of ignoring
//!   it, which would leave the server waiting forever.
//! - What Kestrel does not understand is never guessed at: a response carrying
//!   neither `result` nor `error`, a message that is not JSON, or a frame the
//!   decoder cannot read ends the session (§8) instead of being papered over.
//!
//! The JSON-RPC payloads are raw [`serde_json::Value`] and URIs are plain
//! `String`: no `lsp_types` type is built, compared or converted here, so what the
//! server sent arrives as it was sent and the caller decides the shape.

use std::{
    collections::{HashMap, VecDeque},
    ffi::OsString,
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock,
        atomic::{AtomicBool, AtomicI64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use thiserror::Error;

use super::{discovery::ServerCommand, framing, lsp_conf::ServerSpec};

/// How long `initialize` has to answer before the start counts as failed.
pub const DEFAULT_STARTUP_TIMEOUT: Duration = Duration::from_secs(10);

/// How long any other request waits for its response.
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

/// How many stderr lines are kept for the status and for a failed start to show.
pub const MAX_STDERR_LINES: usize = 200;

/// How long `shutdown` waits for the reply to `shutdown`, for the child to leave,
/// and — before killing the group — for both of them to give up.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

/// How long a failed start waits for the child's stderr to land in the tail: the
/// child writes it and exits, and the stderr thread may not have been scheduled
/// yet when the failure is detected.
const STDERR_GRACE: Duration = Duration::from_millis(250);

/// `clientInfo.name`, as Kestrel introduces itself.
const CLIENT_NAME: &str = "kestrel";

/// `clientInfo.version`, from the crate's own version.
const CLIENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Bytes of one read from the server's stdout.
const READ_CHUNK: usize = 8192;

/// Step of the two bounded polls (the child leaving, the stderr landing).
const POLL_STEP: Duration = Duration::from_millis(20);

/// JSON-RPC "method not found", the answer to a request Kestrel does not serve.
const METHOD_NOT_FOUND: i64 = -32601;

/// What to run: the resolved program and the arguments that put it in stdio mode.
///
/// This is the one launch shape, built from either [`ServerCommand`] (PATH
/// discovery) or [`ServerSpec`] (the user's override), so the transport never
/// needs to know which of the two decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerLaunch {
    pub program: PathBuf,
    pub args: Vec<OsString>,
}

impl ServerLaunch {
    pub fn new(program: impl Into<PathBuf>, args: Vec<OsString>) -> Self {
        Self {
            program: program.into(),
            args,
        }
    }
}

impl From<&ServerCommand> for ServerLaunch {
    fn from(command: &ServerCommand) -> Self {
        Self::new(
            command.program.clone(),
            command.args.iter().map(OsString::from).collect(),
        )
    }
}

impl From<&ServerSpec> for ServerLaunch {
    fn from(spec: &ServerSpec) -> Self {
        Self::new(
            spec.program.clone(),
            spec.args.iter().map(OsString::from).collect(),
        )
    }
}

/// What a start is told: where the project root is, and how long it is willing to
/// wait.
#[derive(Debug, Clone)]
pub struct StartOptions {
    /// `rootUri` for `initialize`, or `None` when Kestrel has no root to name.
    pub root_uri: Option<String>,
    /// Deadline for the `initialize` handshake.
    pub startup_timeout: Duration,
    /// Deadline for every later request.
    pub request_timeout: Duration,
}

impl Default for StartOptions {
    fn default() -> Self {
        Self {
            root_uri: None,
            startup_timeout: DEFAULT_STARTUP_TIMEOUT,
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
        }
    }
}

/// Where a client is: alive, or gone and why.
#[derive(Debug, Clone, PartialEq)]
pub enum ClientStatus {
    Running,
    Gone { reason: String },
}

/// Something the server said without being asked.
#[derive(Debug, Clone, PartialEq)]
pub enum ServerEvent {
    /// `textDocument/publishDiagnostics`: the raw diagnostic objects.
    Diagnostics {
        uri: String,
        diagnostics: Vec<Value>,
    },
    /// The child is over; nothing more will arrive on this session.
    Exited { reason: String },
}

/// The receiving end of the server's events, handed back by [`LspClient::start`].
pub type EventStream = mpsc::Receiver<ServerEvent>;

/// Everything that can go wrong on the way to a server, with the text the status
/// line needs (ADR-014 §8: the editor says what happened, it never pretends).
#[derive(Debug, Error)]
pub enum ClientError {
    /// The process could not be created at all (no such file, not executable).
    #[error("could not start the language server '{program}': {cause}")]
    Spawn { program: String, cause: String },

    /// The child never answered `initialize` and was killed.
    #[error(
        "the language server did not answer initialize within {timeout:?} and was killed. Server stderr: {stderr}"
    )]
    StartTimeout { timeout: Duration, stderr: String },

    /// The child went away (or refused) before the session was up.
    #[error("the language server failed to start: {reason}. Server stderr: {stderr}")]
    StartFailed { reason: String, stderr: String },

    /// There is no server any more to ask anything of.
    #[error("the language server is gone: {reason}")]
    Gone { reason: String },

    /// The request was written and no response arrived in time.
    #[error("{method} had no answer within {wait:?}")]
    RequestTimeout { method: String, wait: Duration },

    /// The server answered with a JSON-RPC `error`.
    #[error("{method} was refused by the language server (code {code}): {message}")]
    Refused {
        method: String,
        code: i64,
        message: String,
    },

    /// The bytes on the wire broke the protocol, so the session cannot continue.
    #[error("the language server broke the protocol: {reason}")]
    Protocol { reason: String },
}

/// A running language server, from Kestrel's side of the pipes.
///
/// Cheap to clone: every copy talks to the same child and the child ends when the
/// last copy does.
#[derive(Clone)]
pub struct LspClient {
    inner: Arc<Inner>,
}

impl LspClient {
    /// Starts `launch` and completes the `initialize` handshake.
    ///
    /// Returns the client and the stream of server events, or the reason the
    /// session never started. A start that fails this way leaves **no child
    /// behind**: the process group is killed and the process reaped before the
    /// error comes back.
    pub fn start(
        launch: &ServerLaunch,
        options: StartOptions,
    ) -> Result<(LspClient, EventStream), ClientError> {
        let program = launch.program.display().to_string();
        let mut command = Command::new(&launch.program);
        command
            .args(&launch.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command.spawn().map_err(|err| ClientError::Spawn {
            program: program.clone(),
            cause: err.to_string(),
        })?;
        let pid = child.id();
        let (stdout, stdin, stderr) =
            match (child.stdout.take(), child.stdin.take(), child.stderr.take()) {
                (Some(stdout), Some(stdin), Some(stderr)) => (stdout, stdin, stderr),
                _ => {
                    crate::child::kill_process_group(pid);
                    let _ = child.wait();
                    return Err(ClientError::Spawn {
                        program,
                        cause: "the child was created without its stdio pipes".to_string(),
                    });
                }
            };

        let (events, event_stream) = mpsc::channel();
        let (writer, frames) = mpsc::channel();
        let inner = Arc::new(Inner {
            child: Mutex::new(Some(child)),
            pid,
            status: Mutex::new(ClientStatus::Running),
            stderr: Mutex::new(VecDeque::new()),
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicI64::new(0),
            versions: Mutex::new(HashMap::new()),
            initialize_result: OnceLock::new(),
            events,
            writer: Mutex::new(Some(writer)),
            reaped: AtomicBool::new(false),
            request_timeout: options.request_timeout,
        });

        thread::spawn({
            let inner = Arc::clone(&inner);
            move || read_from_server(inner, stdout)
        });
        thread::spawn(move || write_to_server(stdin, frames));
        thread::spawn({
            let inner = Arc::clone(&inner);
            move || drain_stderr(inner, stderr)
        });
        let child = lock(&inner.child).take();
        if let Some(child) = child {
            let inner = Arc::clone(&inner);
            thread::spawn(move || supervise(inner, child));
        }

        let client = LspClient { inner };
        let result = match client.send_request(
            "initialize",
            initialize_params(&options),
            options.startup_timeout,
        ) {
            Ok(result) => result,
            Err(ClientError::RequestTimeout { .. }) => {
                client.kill();
                return Err(ClientError::StartTimeout {
                    timeout: options.startup_timeout,
                    stderr: client.stderr_settled(),
                });
            }
            Err(ClientError::Refused { code, message, .. }) => {
                client.kill();
                return Err(ClientError::StartFailed {
                    reason: format!("the server refused initialize (code {code}): {message}"),
                    stderr: client.stderr_settled(),
                });
            }
            Err(other) => {
                client.kill();
                return Err(ClientError::StartFailed {
                    reason: other.to_string(),
                    stderr: client.stderr_settled(),
                });
            }
        };
        let _ = client.inner.initialize_result.set(result);
        if let Err(err) = client.notify("initialized", json!({})) {
            client.kill();
            return Err(ClientError::StartFailed {
                reason: err.to_string(),
                stderr: client.stderr_settled(),
            });
        }
        Ok((client, event_stream))
    }

    /// Where the server is: `Running` until the child is over, `Gone` for good
    /// after that, with the reason the supervisor recorded.
    pub fn status(&self) -> ClientStatus {
        lock(&self.inner.status).clone()
    }

    /// Whether the server is still alive and able to answer.
    pub fn is_running(&self) -> bool {
        matches!(self.status(), ClientStatus::Running)
    }

    /// The last [`MAX_STDERR_LINES`] lines the child wrote to stderr, joined by
    /// newlines: what a failed start has to show, and the first thing to look at
    /// when a server dies mid-session.
    pub fn stderr_tail(&self) -> String {
        lock(&self.inner.stderr)
            .iter()
            .cloned()
            .collect::<Vec<String>>()
            .join("\n")
    }

    /// The raw result of `initialize`, as the server sent it.
    pub fn initialize_result(&self) -> Value {
        self.inner
            .initialize_result
            .get()
            .cloned()
            .unwrap_or(Value::Null)
    }

    /// `initialize_result()["capabilities"]`, which is what tells whether the
    /// server answers completion, diagnostics or neither.
    pub fn capabilities(&self) -> Value {
        self.initialize_result()
            .get("capabilities")
            .cloned()
            .unwrap_or(Value::Null)
    }

    /// Opens `uri` in the server with its whole text (`textDocument/didOpen`).
    ///
    /// The version the protocol tracks is the client's business: it starts at 1
    /// here and only [`Self::did_change`] moves it, so the caller never has to
    /// carry it.
    pub fn did_open(&self, uri: &str, language_id: &str, text: &str) -> Result<(), ClientError> {
        lock(&self.inner.versions).insert(uri.to_string(), 1);
        self.notify(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": uri,
                    "languageId": language_id,
                    "version": 1,
                    "text": text,
                }
            }),
        )
    }

    /// Sends the whole text of `uri` again (`textDocument/didChange`).
    ///
    /// The change is the full document and not a diff: the editor already has the
    /// text, and an incremental diff is where documents silently get corrupted
    /// (`docs/adr-014-lsp-client.md` §7).
    pub fn did_change(&self, uri: &str, text: &str) -> Result<(), ClientError> {
        let version = {
            let mut versions = lock(&self.inner.versions);
            let version = versions.get(uri).copied().unwrap_or(0) + 1;
            versions.insert(uri.to_string(), version);
            version
        };
        self.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": uri, "version": version },
                "contentChanges": [{ "text": text }],
            }),
        )
    }

    /// Completion at a position, as the server answered it: an array of items or a
    /// `CompletionList`, whichever the server chose. The caller reads it.
    pub fn completion(&self, uri: &str, line: u32, character: u32) -> Result<Value, ClientError> {
        self.request(
            "textDocument/completion",
            json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character },
            }),
        )
    }

    /// One request to the server: the `result` it answered with, or the error this
    /// client can explain. Waits [`StartOptions::request_timeout`].
    pub fn request(&self, method: &str, params: Value) -> Result<Value, ClientError> {
        self.send_request(method, params, self.inner.request_timeout)
    }

    /// One notification: nothing comes back, so the only failure is the server
    /// being gone already.
    pub fn notify(&self, method: &str, params: Value) -> Result<(), ClientError> {
        if !self.is_running() {
            return Err(self.gone_error());
        }
        self.inner
            .write(&json!({ "jsonrpc": "2.0", "method": method, "params": params }))
    }

    /// Ends the session: `shutdown`, `exit`, and the whole process group gone.
    ///
    /// The reply to `shutdown` is not the point — a server that never answers it
    /// still has to die — so it waits boundedly for the child to leave after
    /// `exit` and then kills the group **whatever the child did**: a descendant
    /// the server started (`pylsp` forks helpers) is in the group this process
    /// created and does not end with the direct child, so the kill cannot be made
    /// to depend on `is_running()`. A server that died on its own and is already
    /// gone gets no handshake — nobody is left to ask — but it does get the same
    /// kill, because its descendants are still in that group and this is the call
    /// that has to pick them up.
    pub fn shutdown(&self) -> Result<(), ClientError> {
        if self.is_running() {
            let _ = self.send_request("shutdown", Value::Null, SHUTDOWN_WAIT);
            let _ = self.notify("exit", Value::Null);
            let deadline = Instant::now() + SHUTDOWN_WAIT;
            while self.is_running() && Instant::now() < deadline {
                thread::sleep(POLL_STEP);
            }
        }
        self.inner.kill_group();
        Ok(())
    }

    /// The guarded way to end a session: the group and everything in it, but only
    /// while the supervisor has not reaped the child, because from then on the pid
    /// is no longer Kestrel's and a recycled one would not be hit by mistake.
    ///
    /// `Drop` applies that same rule through `Inner::kill`, and this is also the
    /// public kill for a server that is still running. [`LspClient::shutdown`]
    /// deliberately does not come through here: it kills unconditionally, since
    /// descendants left in the group are exactly what the guard would leave
    /// behind.
    pub fn kill(&self) {
        self.inner.kill();
    }

    fn send_request(
        &self,
        method: &str,
        params: Value,
        wait: Duration,
    ) -> Result<Value, ClientError> {
        if !self.is_running() {
            return Err(self.gone_error());
        }
        let id = self.inner.next_id.fetch_add(1, Ordering::SeqCst);
        let (sender, response) = mpsc::channel();
        lock(&self.inner.pending).insert(id, sender);
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        if let Err(err) = self.inner.write(&message) {
            lock(&self.inner.pending).remove(&id);
            return Err(err);
        }
        match response.recv_timeout(wait) {
            Ok(response) => response_result(method, response),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                lock(&self.inner.pending).remove(&id);
                Err(ClientError::RequestTimeout {
                    method: method.to_string(),
                    wait,
                })
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(self.gone_error()),
        }
    }

    fn gone_error(&self) -> ClientError {
        match self.status() {
            ClientStatus::Gone { reason } => ClientError::Gone { reason },
            ClientStatus::Running => ClientError::Gone {
                reason: "the language server is no longer running".to_string(),
            },
        }
    }

    fn stderr_settled(&self) -> String {
        let deadline = Instant::now() + STDERR_GRACE;
        loop {
            let tail = self.stderr_tail();
            if !tail.is_empty() || Instant::now() >= deadline {
                return tail;
            }
            thread::sleep(POLL_STEP);
        }
    }
}

/// Everything the four threads and the handles share.
struct Inner {
    /// The child, taken exactly once by the supervisor thread.
    child: Mutex<Option<Child>>,
    /// Process id, which is the group id: the child leads its own group.
    pid: u32,
    /// Where the session is: `Running` until it is over for good.
    status: Mutex<ClientStatus>,
    /// Capped tail of the child's stderr.
    stderr: Mutex<VecDeque<String>>,
    /// Requests written and not answered yet, by JSON-RPC id. Clearing it is how
    /// the waiters of a dead server get an error instead of hanging.
    pending: Mutex<HashMap<i64, mpsc::Sender<Value>>>,
    /// Source of the JSON-RPC ids Kestrel sends.
    next_id: AtomicI64,
    /// The version of every open document, which the client owns.
    versions: Mutex<HashMap<String, i64>>,
    /// The raw `initialize` result, kept for [`LspClient::capabilities`].
    initialize_result: OnceLock<Value>,
    /// Where server events go.
    events: mpsc::Sender<ServerEvent>,
    /// Frames to write; `None` once the handle is dropped, which is what tells the
    /// writer thread to leave.
    writer: Mutex<Option<mpsc::Sender<Vec<u8>>>>,
    /// Set by the supervisor once `wait` returned: from then on the pid belongs to
    /// nobody and must not be killed.
    reaped: AtomicBool,
    /// How long a request waits for its response.
    request_timeout: Duration,
}

impl Inner {
    /// Queues one framed message. Fails when the writer thread is gone, which is
    /// the server having stopped reading its input.
    fn write(&self, message: &Value) -> Result<(), ClientError> {
        let writer = lock(&self.writer).clone();
        match writer {
            Some(writer) => match writer.send(framing::encode(&message.to_string())) {
                Ok(()) => Ok(()),
                Err(_) => {
                    let reason = "the language server is no longer reading its input".to_string();
                    self.mark_gone(reason.clone());
                    Err(ClientError::Gone { reason })
                }
            },
            None => Err(ClientError::Gone {
                reason: "the language server handle was dropped".to_string(),
            }),
        }
    }

    /// Records that the session is over, once: the first reason is the true one,
    /// and the waiters on this server are released with an error.
    fn mark_gone(&self, reason: String) {
        {
            let mut status = lock(&self.status);
            if matches!(*status, ClientStatus::Gone { .. }) {
                return;
            }
            *status = ClientStatus::Gone {
                reason: reason.clone(),
            };
        }
        lock(&self.pending).clear();
        let _ = self.events.send(ServerEvent::Exited { reason });
    }

    /// Kills the process group unless the child was already reaped.
    fn kill(&self) {
        if self.reaped.load(Ordering::SeqCst) {
            return;
        }
        self.kill_group();
    }

    /// Kills the process group and marks the session over, reaped child included —
    /// a session already gone keeps the reason it died with.
    ///
    /// The group is killed even when the supervisor already reaped the direct
    /// child, because the group is not the child: a server that leaves normally —
    /// or dies on its own — leaves the descendants it started (`pylsp` forks
    /// helpers) inside the group this process created, and skipping the kill on a
    /// reaped child is how one of them outlives the editor. It is
    /// [`LspClient::shutdown`]'s closing step either way: the server still there
    /// and given its `exit` first, or already gone and reaped. In the second case
    /// the group id outlives its leader, and the window in which it could have
    /// been recycled before the kill is the residual risk written down in
    /// `docs/adr-014-lsp-client.md` §7.
    fn kill_group(&self) {
        crate::child::kill_process_group(self.pid);
        self.mark_gone("the language server was killed".to_string());
    }

    /// Answers one message from the server.
    fn dispatch(&self, text: &str) {
        let Ok(message) = serde_json::from_str::<Value>(text) else {
            self.mark_gone("the language server sent a message that is not JSON".to_string());
            self.kill();
            return;
        };
        let method = message.get("method").and_then(Value::as_str);
        let id = message.get("id").cloned().filter(|id| !id.is_null());
        match (method, id) {
            (Some(method), Some(id)) => self.answer_request(method, id, message.get("params")),
            (None, Some(id)) => self.deliver_response(id, &message),
            (Some(method), None) => self.handle_notification(method, message.get("params")),
            (None, None) => {}
        }
    }

    /// A request from the server to the client: it is answered, always, because a
    /// server waiting on one does not get on with anything else.
    fn answer_request(&self, method: &str, id: Value, params: Option<&Value>) {
        let response = match method {
            "workspace/configuration" => {
                json!({ "jsonrpc": "2.0", "id": id, "result": configuration_result(params) })
            }
            "client/registerCapability" | "client/unregisterCapability" => {
                json!({ "jsonrpc": "2.0", "id": id, "result": Value::Null })
            }
            other => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {
                    "code": METHOD_NOT_FOUND,
                    "message": format!("Kestrel does not implement {other}"),
                }
            }),
        };
        let _ = self.write(&response);
    }

    fn deliver_response(&self, id: Value, message: &Value) {
        let Some(id) = id.as_i64() else {
            return;
        };
        if let Some(waiter) = lock(&self.pending).remove(&id) {
            let _ = waiter.send(message.clone());
        }
    }

    fn handle_notification(&self, method: &str, params: Option<&Value>) {
        if method != "textDocument/publishDiagnostics" {
            return;
        }
        let missing = Value::Null;
        let params = params.unwrap_or(&missing);
        let uri = params
            .get("uri")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let diagnostics = params
            .get("diagnostics")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let _ = self
            .events
            .send(ServerEvent::Diagnostics { uri, diagnostics });
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        let writer = lock(&self.writer).take();
        drop(writer);
        self.kill();
    }
}

/// Reads the child's stdout into the decoder and hands over every message it
/// completes.
fn read_from_server(inner: Arc<Inner>, stdout: ChildStdout) {
    let mut reader = BufReader::new(stdout);
    let mut decoder = framing::Decoder::new();
    let mut chunk = [0u8; READ_CHUNK];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(bytes) => decoder.push(&chunk[..bytes]),
        }
        loop {
            match decoder.next_frame() {
                Ok(Some(message)) => inner.dispatch(&message),
                Ok(None) => break,
                Err(err) => {
                    inner.mark_gone(format!(
                        "the language server sent a frame Kestrel cannot read: {err}"
                    ));
                    inner.kill();
                    return;
                }
            }
        }
    }
}

/// Writes frames to the child's stdin. Leaving drops the channel, which is how
/// the sending side finds out that this server no longer reads.
fn write_to_server(mut stdin: ChildStdin, frames: mpsc::Receiver<Vec<u8>>) {
    while let Ok(frame) = frames.recv() {
        if stdin.write_all(&frame).is_err() || stdin.flush().is_err() {
            return;
        }
    }
}

/// Keeps the tail of the child's stderr, capped at [`MAX_STDERR_LINES`].
fn drain_stderr(inner: Arc<Inner>, stderr: ChildStderr) {
    let mut reader = BufReader::new(stderr);
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {
                let mut tail = lock(&inner.stderr);
                if tail.len() == MAX_STDERR_LINES {
                    tail.pop_front();
                }
                tail.push_back(line.trim_end_matches(['\n', '\r']).to_string());
            }
        }
    }
}

/// Waits for the child and is the one that ends the session: it reaps the process
/// and marks the client gone, so no waiter hangs and no zombie is left.
fn supervise(inner: Arc<Inner>, mut child: Child) {
    let reason = match child.wait() {
        Ok(status) => match status.code() {
            Some(code) => format!("the language server exited with code {code}"),
            None => "the language server was ended by a signal".to_string(),
        },
        Err(err) => format!("the language server could not be waited for: {err}"),
    };
    inner.reaped.store(true, Ordering::SeqCst);
    inner.mark_gone(reason);
}

/// The `initialize` params Kestrel sends: who it is, and what it can answer.
///
/// The capabilities are what this client really implements and no more —
/// completion without snippets, no dynamic registration of synchronization, and
/// `workspace/configuration`, the one server request it serves with content.
/// Claiming a capability it does not implement would make a server send requests
/// the editor silently drops.
fn initialize_params(options: &StartOptions) -> Value {
    json!({
        "processId": std::process::id(),
        "rootUri": options.root_uri,
        "clientInfo": { "name": CLIENT_NAME, "version": CLIENT_VERSION },
        "capabilities": {
            "workspace": { "configuration": true },
            "textDocument": {
                "synchronization": { "dynamicRegistration": false },
                "completion": { "completionItem": { "snippetSupport": false } }
            }
        }
    })
}

/// What Kestrel answers `workspace/configuration` with: one `null` per item asked
/// for. Kestrel has no per-language-section settings to hand out, and an answer of
/// the wrong length makes servers mismatch settings with sections.
fn configuration_result(params: Option<&Value>) -> Value {
    let asked = params
        .and_then(|params| params.get("items"))
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    Value::Array(vec![Value::Null; asked])
}

/// The `result` of a response, its `error` as a [`ClientError::Refused`], or the
/// protocol break of a response that carries neither.
fn response_result(method: &str, response: Value) -> Result<Value, ClientError> {
    if let Some(error) = response.get("error") {
        return Err(ClientError::Refused {
            method: method.to_string(),
            code: error.get("code").and_then(Value::as_i64).unwrap_or(0),
            message: error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("no message")
                .to_string(),
        });
    }
    match response.get("result") {
        Some(result) => Ok(result.clone()),
        None => Err(ClientError::Protocol {
            reason: format!("the response to {method} carries neither result nor error"),
        }),
    }
}

/// A guard that ignores poisoning: a panic in one thread must not turn every
/// later call into a panic of its own (ADR-014 §8).
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_discovered_command_and_an_override_both_become_the_same_launch() {
        let discovered = ServerCommand {
            program: PathBuf::from("/opt/venv/bin/pylsp"),
            args: vec!["-v".to_string()],
        };
        let spec = ServerSpec {
            program: "/opt/venv/bin/pylsp".to_string(),
            args: vec!["-v".to_string()],
        };

        assert_eq!(
            ServerLaunch::from(&discovered),
            ServerLaunch::new(
                PathBuf::from("/opt/venv/bin/pylsp"),
                vec![OsString::from("-v")]
            )
        );
        assert_eq!(ServerLaunch::from(&spec), ServerLaunch::from(&discovered));
    }

    #[test]
    fn initialize_names_kestrel_its_root_and_only_the_capabilities_it_has() {
        let options = StartOptions {
            root_uri: Some("file:///workspace".to_string()),
            ..StartOptions::default()
        };
        let params = initialize_params(&options);

        assert_eq!(params["processId"], json!(std::process::id()));
        assert_eq!(params["rootUri"], json!("file:///workspace"));
        assert_eq!(params["clientInfo"]["name"], json!("kestrel"));
        assert_eq!(
            params["capabilities"]["textDocument"]["completion"]["completionItem"]["snippetSupport"],
            json!(false)
        );
        assert_eq!(
            params["capabilities"]["textDocument"]["synchronization"]["dynamicRegistration"],
            json!(false)
        );
        assert_eq!(
            params["capabilities"]["workspace"]["configuration"],
            json!(true)
        );

        assert_eq!(
            initialize_params(&StartOptions::default())["rootUri"],
            Value::Null
        );
        assert_eq!(
            StartOptions::default().startup_timeout,
            DEFAULT_STARTUP_TIMEOUT
        );
        assert_eq!(
            StartOptions::default().request_timeout,
            DEFAULT_REQUEST_TIMEOUT
        );
    }

    #[test]
    fn configuration_is_answered_with_one_null_per_item_asked() {
        let params = json!({ "items": [{ "section": "python" }, { "section": "editor" }] });

        assert_eq!(configuration_result(Some(&params)), json!([null, null]));
        assert_eq!(configuration_result(None), json!([]));
        assert_eq!(configuration_result(Some(&json!({}))), json!([]));
    }

    #[test]
    fn a_response_is_its_result_its_error_or_a_protocol_break() {
        assert_eq!(
            response_result("initialize", json!({ "id": 1, "result": { "ok": true } })).unwrap(),
            json!({ "ok": true })
        );
        assert_eq!(
            response_result("shutdown", json!({ "id": 2, "result": null })).unwrap(),
            Value::Null
        );
        match response_result(
            "completion",
            json!({ "id": 3, "error": { "code": -32602, "message": "bad position" } }),
        ) {
            Err(ClientError::Refused {
                method,
                code,
                message,
            }) => {
                assert_eq!(method, "completion");
                assert_eq!(code, -32602);
                assert_eq!(message, "bad position");
            }
            other => panic!("expected Refused, got {other:?}"),
        }
        assert!(matches!(
            response_result("completion", json!({ "id": 4 })),
            Err(ClientError::Protocol { .. })
        ));
        assert_eq!(
            ClientError::Gone {
                reason: "server died".to_string()
            }
            .to_string(),
            "the language server is gone: server died"
        );
    }
}
