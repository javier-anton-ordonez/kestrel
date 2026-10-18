//! The Tauri bridge of the LSP client — KES-51 (`docs/adr-014-lsp-client.md` §10).
//!
//! This is where the pieces built in the previous steps meet the app: the
//! transport of [`super::client`], the documents and the schema slot of
//! [`super::state`], Kestrel's own source ([`super::completion`] and
//! [`super::kestrel_api`]) and the loader of [`super::schema`].
//!
//! Two layers, and the split matters:
//!
//! - [`LspBridge`] is the **core**: no `AppHandle`, no Tauri type in its
//!   signature. It talks to the outside world through an injected [`EventSink`],
//!   so the whole contract — lazy start, the honesty rule, the merged completion
//!   and the lifecycle of the child — is unit- and integration-testable with no
//!   app running.
//! - the six `#[tauri::command]` functions below are the **thin** layer: they map
//!   the language name the frontend sends, call the core and return what it
//!   answered. They add no behaviour.
//!
//! The status the editor paints is an event (`lsp://status`), never a poll, and a
//! server that is absent, that failed to start or that died is reported as such
//! (§8 of the ADR: Kestrel says what happened). Completion answers from the
//! server when there is one and from Kestrel's own source always; the merge of
//! the two lists happens in the frontend (§6), on an equal label the server wins,
//! which is why [`LspReply`] keeps them apart.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread;

use serde::Serialize;
use serde_json::{Value, json};
use tauri::State;

use super::client::{
    ClientStatus, EventStream, LspClient, ServerEvent, ServerLaunch, StartOptions,
};
use super::discovery::{self, Language};
use super::lsp_conf;
use super::schema;
use super::state::{ActiveConnection, ConnectionBinding, LspState, SchemaSnapshot};
use super::{completion, kestrel_api};

/// How the status line should paint the language server of a language.
///
/// `Running` is a live session, `Stopped` a server that is on the machine but was
/// not started yet (Kestrel starts lazily) or was ended, `Gone` one that died or
/// failed to start, and `NoServer` the normal case of nothing to start at all.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum LspStatusState {
    Running,
    Stopped,
    Gone,
    NoServer,
}

/// What the editor's status line shows for one language.
///
/// `server` is the program that would run (or does), `reason` why the state is
/// not `Running`. Both are omitted when there is nothing to say.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LspStatus {
    pub state: LspStatusState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// One completion answer, kept split by source.
///
/// `own` are Kestrel's items (typed, so the frontend can read `label`, `kind` and
/// `detail`), `server` the server's items exactly as it sent them (raw JSON: a
/// foreign vocabulary Kestrel deliberately does not round-trip through its own
/// types, §7 of the ADR). `incomplete` is true when a source said the list is
/// partial — the schema cache still loading, Kestrel's own cap, or the server's
/// `isIncomplete` — so the editor can ask again as the user types. The merge is
/// the frontend's (§6).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LspReply {
    pub status: LspStatus,
    pub own: Vec<lsp_types::CompletionItem>,
    pub server: Vec<Value>,
    pub incomplete: bool,
}

/// What the bridge publishes: a server's diagnostics, or a change of status.
///
/// Serialized camelCase and tagged by `kind`, which is the payload both events
/// carry — the language included, so one listener can serve both editors.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum BridgeEvent {
    Diagnostics {
        language: Language,
        uri: String,
        diagnostics: Vec<Value>,
    },
    Status {
        language: Language,
        status: LspStatus,
    },
}

impl BridgeEvent {
    /// The Tauri event name this is emitted as, following the repo's
    /// `scheme://name` convention (`python://output`, KES-12).
    pub fn name(&self) -> &'static str {
        match self {
            BridgeEvent::Diagnostics { .. } => "lsp://diagnostics",
            BridgeEvent::Status { .. } => "lsp://status",
        }
    }

    /// The payload the frontend receives: the event's own fields, camelCase.
    pub fn payload(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// Where the bridge's events go. Injected so the core stays app-free: production
/// passes a sink that emits on the app handle, the tests one that records.
pub type EventSink = Arc<dyn Fn(BridgeEvent) + Send + Sync>;

/// One language server Kestrel started, plus what its status line needs.
struct Session {
    client: LspClient,
    server: Option<String>,
    note: Option<String>,
    documents: Vec<String>,
}

impl Session {
    /// What to say about a session that is up or that has already gone.
    fn described(&self) -> LspStatus {
        match self.client.status() {
            ClientStatus::Running => LspStatus {
                state: LspStatusState::Running,
                server: self.server.clone(),
                reason: None,
            },
            ClientStatus::Gone { reason } => LspStatus {
                state: LspStatusState::Gone,
                server: self.server.clone(),
                reason: Some(with_note(reason, &self.note)),
            },
        }
    }
}

/// What [`plan`] decided: what to run, how it is named, and whether the user's
/// override was there but unusable.
struct Plan {
    launch: Option<ServerLaunch>,
    server: Option<String>,
    note: Option<String>,
}

impl Plan {
    /// The state of a language with no session: `Stopped` when there is something
    /// to start (lazily, so nothing has been started yet), `NoServer` when there
    /// is not.
    fn status(&self) -> LspStatus {
        match self.launch {
            Some(_) => LspStatus {
                state: LspStatusState::Stopped,
                server: self.server.clone(),
                reason: self.note.clone(),
            },
            None => LspStatus {
                state: LspStatusState::NoServer,
                server: None,
                reason: self.note.clone(),
            },
        }
    }
}

/// The bridge: the six commands of ADR-014 §10 over the core of the LSP steps.
///
/// One session per language, started on the first `open` and never before
/// (lazy start, §7); the documents Kestrel holds and the schema slot are shared
/// with the completion source through [`LspState`].
pub struct LspBridge {
    state: Arc<LspState>,
    sessions: Mutex<HashMap<Language, Session>>,
    sink: EventSink,
}

impl LspBridge {
    /// A bridge whose events go to `sink` and whose state is its own.
    pub fn new(sink: EventSink) -> Self {
        Self {
            state: Arc::new(LspState::new()),
            sessions: Mutex::new(HashMap::new()),
            sink,
        }
    }

    /// A bridge whose events go nowhere: what a test that only looks at the
    /// returned values uses.
    pub fn silent() -> Self {
        Self::new(Arc::new(|_| {}))
    }

    /// Where the language server of `language` is: live, dead or not started.
    ///
    /// Starts nothing — the status is asked for by the status line, and an app
    /// that spawns processes nobody asked for is a bug (§7).
    pub fn status(&self, language: Language) -> LspStatus {
        if let Some(session) = self.sessions.lock().expect("poisoned lock").get(&language) {
            return session.described();
        }
        plan(language).status()
    }

    /// Open (or re-open) `uri` in the server of `language` and answer where it is.
    ///
    /// Starts the server when there is none, which is the lazy start of §7; a
    /// start that fails is reported as such instead of panicking. The text always
    /// reaches a live server: on a first sight of the document as `didOpen`, and
    /// as a full `didChange` afterwards (§7).
    pub fn open(&self, language: Language, uri: &str, text: &str) -> LspStatus {
        if self.live_client(language).is_some() {
            self.sync_document(language, uri, text);
            return self.status(language);
        }
        let plan = plan(language);
        let Some(launch) = plan.launch.clone() else {
            return plan.status();
        };
        self.discard_session(language);
        match LspClient::start(&launch, StartOptions::default()) {
            Ok((client, events)) => {
                self.drain(language, plan.server.clone(), events);
                self.sessions.lock().expect("poisoned lock").insert(
                    language,
                    Session {
                        client,
                        server: plan.server.clone(),
                        note: plan.note.clone(),
                        documents: Vec::new(),
                    },
                );
                self.sync_document(language, uri, text);
                let status = LspStatus {
                    state: LspStatusState::Running,
                    server: plan.server,
                    reason: None,
                };
                self.emit(BridgeEvent::Status {
                    language,
                    status: status.clone(),
                });
                status
            }
            Err(err) => {
                let status = LspStatus {
                    state: LspStatusState::Gone,
                    server: plan.server,
                    reason: Some(err.to_string()),
                };
                self.emit(BridgeEvent::Status {
                    language,
                    status: status.clone(),
                });
                status
            }
        }
    }

    /// The completion items for a position, from both sources.
    ///
    /// Kestrel's own source answers always — SQL from the schema cache, Python
    /// from the `kestrel` helper and the `db` global — so the editor keeps
    /// completing with no server installed (§5, §8). The server is asked only when
    /// there is one, and a server that refuses or goes quiet leaves its list empty
    /// and its state degraded instead of failing the call.
    pub fn completion(
        &self,
        language: Language,
        uri: &str,
        text: &str,
        line: u32,
        character: u32,
    ) -> LspReply {
        self.sync_document(language, uri, text);
        let snapshot = self.state.schema_snapshot();
        let mut incomplete = snapshot.loading;
        let own = match language {
            Language::Sql => {
                let offset = completion::offset_at(text, line, character);
                let items = completion::completions(text, offset, &snapshot);
                incomplete |= items.truncated;
                items.items
            }
            Language::Python => {
                let offset = completion::offset_at(text, line, character);
                kestrel_api::completions(line_prefix(text, offset), snapshot.engine)
            }
        };
        let mut server = Vec::new();
        let mut failure = None;

        if let Some(client) = self.live_client(language) {
            match client.completion(uri, line, character) {
                Ok(value) => {
                    let normalized = normalize_completion(&value);
                    incomplete |= normalized.incomplete;
                    server = normalized.items;
                }
                Err(err) => failure = Some(err.to_string()),
            }
        }

        let status = match failure {
            Some(reason) => self.degraded(language, reason),
            None => self.status(language),
        };
        LspReply {
            status,
            own,
            server,
            incomplete,
        }
    }

    /// Tell the server `uri` is closed and forget its text.
    pub fn close(&self, language: Language, uri: &str) {
        if let Some(client) = self.live_client(language) {
            let _ = client.notify(
                "textDocument/didClose",
                json!({ "textDocument": { "uri": uri } }),
            );
            self.forget_uri(language, uri);
        }
        self.forget_text(uri);
    }

    /// End the session of `language`, if there is one, and report it as stopped.
    ///
    /// Every document the session had open is closed to the server — a server
    /// holding a document nobody edits is a leak the user should not have to find
    /// — and then the child is asked to leave and killed if it does not (§7). A
    /// session that has already died gets no `didClose` (there is nobody to tell),
    /// but its documents are dropped all the same.
    pub fn stop(&self, language: Language) {
        let Some(session) = self
            .sessions
            .lock()
            .expect("poisoned lock")
            .remove(&language)
        else {
            let status = self.status(language);
            self.emit(BridgeEvent::Status { language, status });
            return;
        };
        for uri in &session.documents {
            let _ = session.client.notify(
                "textDocument/didClose",
                json!({ "textDocument": { "uri": uri } }),
            );
            self.forget_text(uri);
        }
        let _ = session.client.shutdown();
        if session.client.is_running() {
            session.client.kill();
        }
        let status = LspStatus {
            state: LspStatusState::Stopped,
            server: session.server.clone(),
            reason: session.note.clone(),
        };
        self.emit(BridgeEvent::Status { language, status });
    }

    /// Bind the editor to a connection, or unbind it with `None`.
    ///
    /// A different key means the schema the servers were told about is no longer
    /// the one under the user's cursor: every session is stopped (the child never
    /// outlives the connection it served, §7) and the cache is reloaded through
    /// the existing `get_schema` command. The same key is not a reason to
    /// re-introspect, and a re-selection keeps the cache and the servers.
    pub fn bind(&self, binding: Option<ConnectionBinding>) {
        let Some(binding) = binding else {
            self.state.clear_active_connection();
            self.stop_all();
            return;
        };
        let key = binding.key();
        let engine = binding.connection.engine;
        let active = ActiveConnection {
            key: key.clone(),
            engine,
        };
        let Some(version) = self.state.set_active_connection(active) else {
            return;
        };
        self.stop_all();
        let state = Arc::clone(&self.state);
        let entry = binding.connection;
        tauri::async_runtime::spawn(async move {
            schema::refresh_schema(&state, key, version, entry).await;
        });
    }

    /// What the completion source reads: the cache, whether it is still loading
    /// and the engine of the active connection.
    pub fn schema_snapshot(&self) -> SchemaSnapshot {
        self.state.schema_snapshot()
    }

    /// The live client of `language`, cloned so the caller talks to the server
    /// with no lock held.
    fn live_client(&self, language: Language) -> Option<LspClient> {
        let sessions = self.sessions.lock().expect("poisoned lock");
        sessions
            .get(&language)
            .filter(|session| session.client.is_running())
            .map(|session| session.client.clone())
    }

    /// Bring a live server up to date with the text of `uri`, opening it the
    /// first time it is seen. Nothing is recorded when the notification fails: the
    /// text Kestrel holds is the text the server was told, or nothing.
    fn sync_document(&self, language: Language, uri: &str, text: &str) {
        let Some(client) = self.live_client(language) else {
            return;
        };
        match self.state.document(uri) {
            None => {
                if client.did_open(uri, language.id(), text).is_ok() {
                    self.state.set_document(uri, text.to_string());
                    self.remember_uri(language, uri);
                }
            }
            Some(known) if known != text => {
                if client.did_change(uri, text).is_ok() {
                    self.state.set_document(uri, text.to_string());
                }
            }
            Some(_) => {}
        }
    }

    /// Drop a session that is no longer alive, forgetting the documents it held:
    /// a server that starts later must be told the whole text as a `didOpen`, not
    /// a `didChange` about a document it never saw.
    fn discard_session(&self, language: Language) {
        let dead = self
            .sessions
            .lock()
            .expect("poisoned lock")
            .remove(&language);
        if let Some(dead) = dead {
            for uri in &dead.documents {
                self.forget_text(uri);
            }
        }
    }

    fn remember_uri(&self, language: Language, uri: &str) {
        if let Some(session) = self
            .sessions
            .lock()
            .expect("poisoned lock")
            .get_mut(&language)
            && !session.documents.iter().any(|known| known == uri)
        {
            session.documents.push(uri.to_string());
        }
    }

    fn forget_uri(&self, language: Language, uri: &str) {
        if let Some(session) = self
            .sessions
            .lock()
            .expect("poisoned lock")
            .get_mut(&language)
        {
            session.documents.retain(|known| known != uri);
        }
    }

    fn forget_text(&self, uri: &str) {
        self.state
            .documents
            .lock()
            .expect("poisoned lock")
            .remove(uri);
    }

    /// Stop every session of the bridge, each one reported as `Stopped`. Used when
    /// the connection changes: the servers were told a schema that is no longer
    /// the one under the user's cursor, and a child never outlives the connection
    /// it served (§7).
    fn stop_all(&self) {
        let languages: Vec<Language> = self
            .sessions
            .lock()
            .expect("poisoned lock")
            .keys()
            .copied()
            .collect();
        for language in languages {
            self.stop(language);
        }
    }

    /// A status of a call that failed while a session exists: the server is named
    /// as the session named it, and the reason is what the call said.
    fn degraded(&self, language: Language, reason: String) -> LspStatus {
        let server = self
            .sessions
            .lock()
            .expect("poisoned lock")
            .get(&language)
            .and_then(|session| session.server.clone());
        LspStatus {
            state: LspStatusState::Gone,
            server,
            reason: Some(reason),
        }
    }

    /// Consume the server's events for as long as the session lives, republishing
    /// them on the sink. The thread ends when the client is dropped and the
    /// channel closes with it.
    fn drain(&self, language: Language, server: Option<String>, events: EventStream) {
        let sink = Arc::clone(&self.sink);
        thread::spawn(move || {
            while let Ok(event) = events.recv() {
                match event {
                    ServerEvent::Diagnostics { uri, diagnostics } => {
                        sink(BridgeEvent::Diagnostics {
                            language,
                            uri,
                            diagnostics,
                        });
                    }
                    ServerEvent::Exited { reason } => {
                        sink(BridgeEvent::Status {
                            language,
                            status: LspStatus {
                                state: LspStatusState::Gone,
                                server: server.clone(),
                                reason: Some(reason),
                            },
                        });
                    }
                }
            }
        });
    }

    fn emit(&self, event: BridgeEvent) {
        (self.sink)(event);
    }
}

/// What to run for `language`: the user's override first, PATH discovery after it.
///
/// The override wins when it names a server for the language. A file that is
/// there but unusable is not silence — its complaint travels in `note` and is
/// shown by the status line (§8) — and discovery still answers, so a broken
/// override does not cost the user the server they do have.
fn plan(language: Language) -> Plan {
    let mut note = None;
    match lsp_conf::read(&lsp_conf::override_path()) {
        Ok(Some(override_file)) => {
            if let Some(spec) = override_file.server_for(language) {
                return Plan {
                    launch: Some(ServerLaunch::from(spec)),
                    server: Some(spec.program.clone()),
                    note: None,
                };
            }
        }
        Ok(None) => {}
        Err(reason) => note = Some(reason),
    }
    match discovery::discover(language, &std::env::var("PATH").unwrap_or_default()) {
        Some(command) => Plan {
            launch: Some(ServerLaunch::from(&command)),
            server: Some(command.program.display().to_string()),
            note,
        },
        None => Plan {
            launch: None,
            server: None,
            note,
        },
    }
}

/// The reason a degraded status line shows: what happened, plus the override's
/// complaint when the file was there but unusable.
fn with_note(reason: String, note: &Option<String>) -> String {
    match note {
        Some(note) => format!("{reason}; {note}"),
        None => reason,
    }
}

/// The line being typed, from its start up to `offset`: what
/// [`kestrel_api::completions`] reads, since it only looks left of the caret.
fn line_prefix(text: &str, offset: usize) -> &str {
    let start = text[..offset]
        .rfind('\n')
        .map(|index| index + 1)
        .unwrap_or(0);
    &text[start..offset]
}

/// A server's completion result, flattened.
struct NormalizedCompletion {
    items: Vec<Value>,
    incomplete: bool,
}

/// The items of whatever shape the server answered with: an array, a
/// `CompletionList` (`items` plus `isIncomplete`), or `null` for an empty answer.
/// A shape Kestrel does not know is no items, never a panic — the server's list is
/// a bonus on top of Kestrel's own, and losing it must not lose the popup.
fn normalize_completion(value: &Value) -> NormalizedCompletion {
    match value {
        Value::Null => NormalizedCompletion {
            items: Vec::new(),
            incomplete: false,
        },
        Value::Array(items) => NormalizedCompletion {
            items: items.clone(),
            incomplete: false,
        },
        Value::Object(object) => NormalizedCompletion {
            incomplete: object
                .get("isIncomplete")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            items: object
                .get("items")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
        },
        _ => NormalizedCompletion {
            items: Vec::new(),
            incomplete: false,
        },
    }
}

/// Map the language name the frontend sends onto the language it names, in the
/// lowercase vocabulary of [`Language::id`], case-insensitively.
fn language_from(name: &str) -> Result<Language, String> {
    [Language::Python, Language::Sql]
        .into_iter()
        .find(|language| language.id().eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("unknown language \"{name}\": Kestrel knows \"python\" and \"sql\""))
}

/// Where the language server of a language is, without starting it.
#[tauri::command]
pub fn lsp_status(language: String, bridge: State<'_, LspBridge>) -> Result<LspStatus, String> {
    Ok(bridge.status(language_from(&language)?))
}

/// Open (or re-open) a document in the language server of its language, starting
/// it when it is not up yet.
#[tauri::command]
pub fn lsp_open(
    language: String,
    uri: String,
    text: String,
    bridge: State<'_, LspBridge>,
) -> Result<LspStatus, String> {
    Ok(bridge.open(language_from(&language)?, &uri, &text))
}

/// The completion items for a position: Kestrel's own, and the server's when
/// there is one.
#[tauri::command]
pub fn lsp_completion(
    language: String,
    uri: String,
    text: String,
    line: u32,
    character: u32,
    bridge: State<'_, LspBridge>,
) -> Result<LspReply, String> {
    Ok(bridge.completion(language_from(&language)?, &uri, &text, line, character))
}

/// Close a document in the language server and forget its text.
#[tauri::command]
pub fn lsp_close(
    language: String,
    uri: String,
    bridge: State<'_, LspBridge>,
) -> Result<(), String> {
    bridge.close(language_from(&language)?, &uri);
    Ok(())
}

/// End the language server of a language, child included.
#[tauri::command]
pub fn lsp_stop(language: String, bridge: State<'_, LspBridge>) -> Result<(), String> {
    bridge.stop(language_from(&language)?);
    Ok(())
}

/// Bind the editor to the active connection, or unbind it with `None`.
#[tauri::command]
pub fn lsp_bind(
    binding: Option<ConnectionBinding>,
    bridge: State<'_, LspBridge>,
) -> Result<(), String> {
    bridge.bind(binding);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ConnectionEntry, EngineKind};
    use crate::test_env::{EnvGuard, TempDir};

    /// Serializes the env-mutating tests of this module. `KESTREL_CONFIG_DIR`
    /// and `PATH` are global to the process and the test run is parallel, so two
    /// of them setting their own values would make each read the other's
    /// (`crate::test_env` records this hazard); every test that mutates the
    /// environment holds this for its whole body.
    static ENV: Mutex<()> = Mutex::new(());

    fn serial_env() -> std::sync::MutexGuard<'static, ()> {
        ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn sqlite_binding(id: &str, path: &str) -> ConnectionBinding {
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
                path: Some(path.to_string()),
            },
            catalog: None,
            schema: None,
        }
    }

    fn write_override(dir: &TempDir, json: &str) {
        std::fs::write(dir.path().join("lsp.json"), json).expect("write lsp.json");
    }

    fn write_executable(path: &std::path::Path) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(path, "#!/bin/sh\n").expect("write fake server");
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .expect("make it executable");
    }

    #[test]
    fn the_language_names_the_frontend_sends_map_ignoring_case() {
        assert_eq!(language_from("python").unwrap(), Language::Python);
        assert_eq!(language_from("SQL").unwrap(), Language::Sql);
        assert_eq!(language_from("PyThOn").unwrap(), Language::Python);

        let err = language_from("ruby").unwrap_err();
        assert!(err.contains("ruby"), "{err}");
        assert!(err.contains("sql"), "{err}");
    }

    #[test]
    fn an_override_wins_over_discovery() {
        let config = TempDir::new("lsp-bridge-override");
        let path = TempDir::new("lsp-bridge-override-path");
        write_executable(&path.path().join("pylsp"));
        write_override(
            &config,
            r#"{"version":1,"servers":{"python":{"program":"/opt/kestrel/pylsp","args":["--stdio"]}}}"#,
        );
        let _serial = serial_env();
        let _env = EnvGuard::capture(&["KESTREL_CONFIG_DIR", "PATH"]);
        unsafe {
            std::env::set_var("KESTREL_CONFIG_DIR", config.path());
            std::env::set_var("PATH", path.path());
        }

        let plan = plan(Language::Python);
        let launch = plan.launch.expect("the override launches");
        assert_eq!(
            launch.program,
            std::path::PathBuf::from("/opt/kestrel/pylsp")
        );
        assert_eq!(plan.server.as_deref(), Some("/opt/kestrel/pylsp"));
        assert_eq!(plan.note, None);
    }

    #[test]
    fn without_an_override_discovery_answers_from_the_path() {
        let config = TempDir::new("lsp-bridge-discovery");
        let path = TempDir::new("lsp-bridge-discovery-path");
        write_executable(&path.path().join("pylsp"));
        let _serial = serial_env();
        let _env = EnvGuard::capture(&["KESTREL_CONFIG_DIR", "PATH"]);
        unsafe {
            std::env::set_var("KESTREL_CONFIG_DIR", config.path());
            std::env::set_var("PATH", path.path());
        }

        let plan = plan(Language::Python);
        assert_eq!(
            plan.launch.expect("discovery launches").program,
            path.path().join("pylsp")
        );
        assert_eq!(plan.note, None);
    }

    #[test]
    fn an_unusable_override_is_reported_and_discovery_takes_over() {
        let config = TempDir::new("lsp-bridge-refused");
        let path = TempDir::new("lsp-bridge-refused-path");
        write_executable(&path.path().join("pylsp"));
        write_override(
            &config,
            r#"{"version":9,"servers":{"python":{"program":"/opt/kestrel/pylsp","args":[]}}}"#,
        );
        let _serial = serial_env();
        let _env = EnvGuard::capture(&["KESTREL_CONFIG_DIR", "PATH"]);
        unsafe {
            std::env::set_var("KESTREL_CONFIG_DIR", config.path());
            std::env::set_var("PATH", path.path());
        }

        let plan = plan(Language::Python);
        assert_eq!(
            plan.launch.expect("discovery launches").program,
            path.path().join("pylsp")
        );
        let note = plan.note.expect("the refusal is reported");
        assert!(note.contains("version 9"), "{note}");
    }

    #[test]
    fn without_a_server_the_status_says_so_and_nothing_starts() {
        let config = TempDir::new("lsp-bridge-nothing");
        let _serial = serial_env();
        let _env = EnvGuard::capture(&["KESTREL_CONFIG_DIR", "PATH"]);
        unsafe {
            std::env::set_var("KESTREL_CONFIG_DIR", config.path());
            std::env::set_var("PATH", "");
        }
        let bridge = LspBridge::silent();

        for language in [Language::Python, Language::Sql] {
            let status = bridge.status(language);
            assert_eq!(status.state, LspStatusState::NoServer);
            assert_eq!(status.server, None);
            assert_eq!(status.reason, None);
        }
        assert!(bridge.sessions.lock().expect("poisoned lock").is_empty());
    }

    #[test]
    fn completion_without_a_server_still_answers_from_kestrel() {
        let bridge = LspBridge::silent();

        let sql = bridge.completion(Language::Sql, "file:///q.sql", "SELECT * FROM ", 0, 14);
        assert!(sql.server.is_empty());
        assert!(!sql.incomplete);
        assert!(
            sql.own.iter().any(|item| item.label == "select"),
            "el vocabulario SQL responde sin conexión ni servidor"
        );

        let python = bridge.completion(Language::Python, "file:///s.py", "db.", 0, 3);
        assert!(python.server.is_empty());
        assert!(!python.incomplete);
        assert!(
            python.own.iter().any(|item| item.label == "query"),
            "los métodos del objeto de conexión responden sin servidor"
        );
    }

    #[test]
    fn unbinding_clears_the_active_connection() {
        let dir = TempDir::new("lsp-bridge-unbind");
        let bridge = LspBridge::silent();

        bridge.bind(Some(sqlite_binding(
            "c1",
            &dir.path().join("kestrel.db").display().to_string(),
        )));
        assert_eq!(bridge.schema_snapshot().engine, Some(EngineKind::Sqlite));

        bridge.bind(None);
        let snapshot = bridge.schema_snapshot();
        assert_eq!(snapshot.engine, None);
        assert!(snapshot.cache.is_none());
        assert!(!snapshot.loading);
    }
}
