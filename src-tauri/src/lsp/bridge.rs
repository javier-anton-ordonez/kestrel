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
//!   so the whole contract — lazy start, the honesty rule (a failed start is
//!   remembered per language), one start in flight per language, the session
//!   generations that drop a stale `Exited`, the merged completion and the
//!   lifecycle of the child — is unit- and integration-testable with no app
//!   running.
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
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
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
use super::sqls_config;
use super::state::{ActiveConnection, ConnectionBinding, LspState, SchemaSnapshot};
use super::{completion, kestrel_api};
use crate::config::ConnectionEntry;

/// How the status line should paint the language server of a language.
///
/// `Running` is a live session — carrying the refusal of the last request as
/// its `reason` when the server rejected one without dying (KES-104) —, `Stopped`
/// a server that is on the machine but was not started yet (Kestrel starts
/// lazily) or was ended, `Gone` one that died or failed to start (a request the
/// server refused is never a reason to paint it), and `NoServer` the normal case
/// of nothing to start at all.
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
/// types, §7 of the ADR). The merge is the frontend's (§6).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LspReply {
    pub status: LspStatus,
    pub own: Vec<lsp_types::CompletionItem>,
    pub server: Vec<Value>,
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
    generation: u64,
}

impl Session {
    /// What to say about a session that is up or that has already gone.
    fn described(&self) -> LspStatus {
        self.described_with(None)
    }

    /// What to say about a session, plus the refusal of its last request when
    /// the server rejected one: the session's own state holds, so a live child
    /// reports `Running` with the refusal as its note and only a dead one
    /// reports `Gone` — a refused request is not a death (KES-104).
    fn described_with(&self, refusal: Option<String>) -> LspStatus {
        match self.client.status() {
            ClientStatus::Running => LspStatus {
                state: LspStatusState::Running,
                server: self.server.clone(),
                reason: refusal,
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

/// A start the bridge handed a generation and is waiting on: the generation
/// tells which server finishes the handshake of which start, and the name is
/// what the status line shows while the server is still coming up.
struct Starting {
    generation: u64,
    server: String,
}

/// A start that failed, remembered per language: `status` and `completion` keep
/// answering `Gone` with this reason until the user ends it explicitly, because
/// the editor sends `open` on every typing pause and retrying behind its back is
/// what ADR-014 §7 forbids.
struct FailedStart {
    server: Option<String>,
    reason: String,
}

impl FailedStart {
    fn status(&self) -> LspStatus {
        LspStatus {
            state: LspStatusState::Gone,
            server: self.server.clone(),
            reason: Some(self.reason.clone()),
        }
    }
}

/// What the bridge holds for one language: at any moment at most one of a live
/// (or dead) session, a start in flight and a remembered failure — never two of
/// them, which is what keeps the single-flight and the persistence honest.
struct Slot {
    starting: Option<Starting>,
    session: Option<Session>,
    failure: Option<FailedStart>,
}

/// What a SQL server launch can take from the generated `sqls.yml`: the file of
/// the active connection, the reason there is none, or nothing to configure.
///
/// The file is a second copy of the connection's credential, so it exists only
/// while the connection it describes is bound: [`LspBridge::bind`] writes it,
/// and [`LspBridge::stop_all`] — a connection change and the app's closing hook
/// — takes it away with everything else it ends (`sqls_config`, KES-97,
/// `docs/adr-015-sql-lsp.md`).
#[derive(Debug, Clone)]
enum SqlsConfig {
    Missing,
    Ready(PathBuf),
    Unusable(String),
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
/// One slot per language — holding the live session, the start in flight or the
/// remembered failure — started on the first `open` and never before (lazy
/// start, §7); the documents Kestrel holds and the schema slot are shared
/// with the completion source through [`LspState`].
pub struct LspBridge {
    state: Arc<LspState>,
    slots: Arc<Mutex<HashMap<Language, Slot>>>,
    sqls: Mutex<SqlsConfig>,
    sink: EventSink,
    start_options: StartOptions,
    /// Where every new start takes its generation from: one bridge-wide counter,
    /// bumped on each `Starting` installed, so a generation names exactly one
    /// start and never repeats. The guards of `open` and of `drain` compare
    /// against it, and a constant would make them compare `1 == 1` and let a
    /// stale start or a stale `Exited` win over the session that replaced it.
    generations: Arc<AtomicU64>,
}

impl LspBridge {
    /// A bridge whose events go to `sink` and whose state is its own.
    pub fn new(sink: EventSink) -> Self {
        Self::with_start_options(sink, StartOptions::default())
    }

    /// A bridge whose handshake and request deadlines are told: what the tests
    /// use to keep their runs short; production takes [`StartOptions::default`].
    pub fn with_start_options(sink: EventSink, start_options: StartOptions) -> Self {
        Self {
            state: Arc::new(LspState::new()),
            slots: Arc::new(Mutex::new(HashMap::new())),
            sqls: Mutex::new(SqlsConfig::Missing),
            sink,
            start_options,
            generations: Arc::new(AtomicU64::new(0)),
        }
    }

    /// A bridge whose events go nowhere: what a test that only looks at the
    /// returned values uses.
    pub fn silent() -> Self {
        Self::new(Arc::new(|_| {}))
    }

    /// Where the language server of `language` is: live, dead, coming up, failed
    /// to start or not started.
    ///
    /// Starts nothing — the status is asked for by the status line, and an app
    /// that spawns processes nobody asked for is a bug (§7). A start in flight
    /// answers `Running` with the server that is coming up, and a start that
    /// failed keeps answering `Gone` with its reason until the user ends it
    /// explicitly (`stop` or a rebind).
    pub fn status(&self, language: Language) -> LspStatus {
        let slots = self.slots.lock().expect("poisoned lock");
        if let Some(slot) = slots.get(&language) {
            if let Some(session) = &slot.session {
                return session.described();
            }
            if let Some(starting) = &slot.starting {
                return LspStatus {
                    state: LspStatusState::Running,
                    server: Some(starting.server.clone()),
                    reason: None,
                };
            }
            if let Some(failure) = &slot.failure {
                return failure.status();
            }
        }
        self.plan(language).status()
    }

    /// Open (or re-open) `uri` in the server of `language` and answer where it is.
    ///
    /// Starts the server when there is none, which is the lazy start of §7, and
    /// at most one start per language flies at a time: while one is in flight
    /// this answers with the server that is coming up instead of spawning a
    /// second one. A start that fails is remembered per language and kept
    /// answering `Gone` with its reason until the user ends it explicitly
    /// (`stop` or a rebind); this call does not end it and does not retry, since
    /// the editor sends it on every typing pause and retrying behind its back is
    /// what §7 forbids. The text always reaches a live server: on a first sight
    /// of the document as `didOpen`, and as a full `didChange` afterwards (§7).
    pub fn open(&self, language: Language, uri: &str, text: &str) -> LspStatus {
        let plan = self.plan(language);
        let (launch, server, generation) = {
            let mut slots = self.slots.lock().expect("poisoned lock");
            if let Some(slot) = slots.get(&language) {
                if let Some(session) = &slot.session {
                    if session.client.is_running() {
                        drop(slots);
                        self.sync_document(language, uri, text);
                        return self.status(language);
                    }
                    return session.described();
                }
                if let Some(starting) = &slot.starting {
                    return LspStatus {
                        state: LspStatusState::Running,
                        server: Some(starting.server.clone()),
                        reason: None,
                    };
                }
                if let Some(failure) = &slot.failure {
                    return failure.status();
                }
            }
            let (launch, server) = match (plan.launch.clone(), plan.server.clone()) {
                (Some(launch), Some(server)) => (launch, server),
                _ => return plan.status(),
            };
            let generation = self.generations.fetch_add(1, Ordering::Relaxed) + 1;
            slots.insert(
                language,
                Slot {
                    starting: Some(Starting {
                        generation,
                        server: server.clone(),
                    }),
                    session: None,
                    failure: None,
                },
            );
            (launch, server, generation)
        };
        match LspClient::start(&launch, self.start_options.clone()) {
            Ok((client, events)) => {
                let rejected = {
                    let mut slots = self.slots.lock().expect("poisoned lock");
                    match slots.get_mut(&language) {
                        Some(slot)
                            if slot
                                .starting
                                .as_ref()
                                .is_some_and(|starting| starting.generation == generation) =>
                        {
                            slot.starting = None;
                            slot.session = Some(Session {
                                client,
                                server: Some(server.clone()),
                                note: plan.note.clone(),
                                documents: Vec::new(),
                                generation,
                            });
                            None
                        }
                        _ => Some(client),
                    }
                };
                if let Some(client) = rejected {
                    let _ = client.shutdown();
                    return LspStatus {
                        state: LspStatusState::Stopped,
                        server: Some(server),
                        reason: None,
                    };
                }
                self.drain(language, Some(server.clone()), generation, events);
                self.sync_document(language, uri, text);
                let status = LspStatus {
                    state: LspStatusState::Running,
                    server: Some(server),
                    reason: None,
                };
                self.emit(BridgeEvent::Status {
                    language,
                    status: status.clone(),
                });
                status
            }
            Err(err) => {
                let reason = err.to_string();
                let remembered = {
                    let mut slots = self.slots.lock().expect("poisoned lock");
                    match slots.get_mut(&language) {
                        Some(slot)
                            if slot
                                .starting
                                .as_ref()
                                .is_some_and(|starting| starting.generation == generation) =>
                        {
                            slot.starting = None;
                            slot.failure = Some(FailedStart {
                                server: Some(server.clone()),
                                reason: reason.clone(),
                            });
                            true
                        }
                        _ => false,
                    }
                };
                let status = LspStatus {
                    state: LspStatusState::Gone,
                    server: Some(server),
                    reason: Some(reason),
                };
                if remembered {
                    self.emit(BridgeEvent::Status {
                        language,
                        status: status.clone(),
                    });
                }
                status
            }
        }
    }

    /// The completion items for a position, from both sources.
    ///
    /// Kestrel's own source answers always — SQL from the schema cache, Python
    /// from the `kestrel` helper and the `db` global — so the editor keeps
    /// completing with no server installed (§5, §8). The server is asked only when
    /// there is one, and a server that refuses or goes quiet leaves its list
    /// empty instead of failing the call; the status that comes back with that
    /// empty list is the session's own — `Running` carrying the refusal as its
    /// note while the child lives — so one rejected request never reports a live
    /// session as `gone` (KES-104).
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
        let own = match language {
            Language::Sql => {
                let offset = completion::offset_at(text, line, character);
                completion::completions(text, offset, &snapshot).items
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
                Ok(value) => server = normalize_completion(&value),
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
        }
    }

    /// Tell the server `uri` is closed and forget everything Kestrel held for it.
    ///
    /// The `didClose` goes to a live server only — a session that has already
    /// died has nobody to tell — but forgetting is unconditional: the uri leaves
    /// the session's document list and the text map whether or not the server
    /// was there to hear it, so nothing of the closed document is kept behind.
    /// This is the same rule [`Self::stop`] applies to the documents of the
    /// session it ends.
    pub fn close(&self, language: Language, uri: &str) {
        if let Some(client) = self.live_client(language) {
            let _ = client.notify(
                "textDocument/didClose",
                json!({ "textDocument": { "uri": uri } }),
            );
        }
        self.forget_uri(language, uri);
        self.forget_text(uri);
    }

    /// End the session of `language`, if there is one, and report it as stopped.
    ///
    /// Every document the session had open is closed to the server — a server
    /// holding a document nobody edits is a leak the user should not have to find
    /// — and then the child is asked to leave and killed if it does not (§7). A
    /// session that has already died gets no `didClose` (there is nobody to tell),
    /// but its documents are dropped all the same. Ending the language also
    /// clears its remembered failure, so the next `open` may try again; a session
    /// that raced this stop and is already open again keeps its own `Running` on
    /// the line — the newer session speaks for itself.
    pub fn stop(&self, language: Language) {
        let removed = {
            let mut slots = self.slots.lock().expect("poisoned lock");
            slots.remove(&language)
        };
        if let Some(session) = removed.as_ref().and_then(|slot| slot.session.as_ref()) {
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
        }
        let reopened = self
            .slots
            .lock()
            .expect("poisoned lock")
            .get(&language)
            .is_some_and(|slot| slot.session.is_some());
        if reopened {
            return;
        }
        let status = match removed.as_ref().and_then(|slot| slot.session.as_ref()) {
            Some(session) => LspStatus {
                state: LspStatusState::Stopped,
                server: session.server.clone(),
                reason: session.note.clone(),
            },
            None => self.status(language),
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
        let version = self.state.set_active_connection(active);
        let entry = binding.connection;
        let Some(version) = version else {
            self.install_sqls(&entry);
            return;
        };
        self.stop_all();
        self.install_sqls(&entry);
        let state = Arc::clone(&self.state);
        tauri::async_runtime::spawn(async move {
            schema::refresh_schema(&state, key, version, entry).await;
        });
    }

    /// Put `sqls`' config file on disk for `entry` and remember what a launch
    /// can take from it.
    ///
    /// The file is rewritten on every bind, so what it describes — including the
    /// credential inside it — is always the connection active now, and it is
    /// removed first so an engine with no SQL server (Redis) or an entry that
    /// cannot be rendered leaves no credential of the previous connection
    /// behind. The file and the state change while holding the `sqls` lock —
    /// [`Self::stop_all`] takes it the same way — so a plan never reads a
    /// `Ready` for a file that is already gone, and no other lock is held
    /// underneath it (the order everywhere is slots → sqls, never the reverse).
    fn install_sqls(&self, entry: &ConnectionEntry) {
        let mut installed = self.sqls.lock().expect("poisoned lock");
        sqls_config::remove();
        *installed = match sqls_config::generate(entry) {
            Ok(Some(path)) => SqlsConfig::Ready(path),
            Ok(None) => SqlsConfig::Missing,
            Err(reason) => SqlsConfig::Unusable(reason),
        };
    }

    /// What the completion source reads: the cache, whether it is still loading
    /// and the engine of the active connection.
    pub fn schema_snapshot(&self) -> SchemaSnapshot {
        self.state.schema_snapshot()
    }

    /// The live client of `language`, cloned so the caller talks to the server
    /// with no lock held.
    fn live_client(&self, language: Language) -> Option<LspClient> {
        let slots = self.slots.lock().expect("poisoned lock");
        slots
            .get(&language)
            .and_then(|slot| slot.session.as_ref())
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

    fn remember_uri(&self, language: Language, uri: &str) {
        if let Some(session) = self
            .slots
            .lock()
            .expect("poisoned lock")
            .get_mut(&language)
            .and_then(|slot| slot.session.as_mut())
            && !session.documents.iter().any(|known| known == uri)
        {
            session.documents.push(uri.to_string());
        }
    }

    fn forget_uri(&self, language: Language, uri: &str) {
        if let Some(session) = self
            .slots
            .lock()
            .expect("poisoned lock")
            .get_mut(&language)
            .and_then(|slot| slot.session.as_mut())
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

    /// Stop every session of the bridge, exactly once per language, each one
    /// reported as `Stopped`.
    ///
    /// This is the call the app's closing hook makes (`lib.rs`), and it is also
    /// what a connection change runs: a child never outlives the connection it
    /// served, nor the app (§7). It asks nothing of the sessions — not whether
    /// they look alive, not what their status says — because each one goes
    /// through [`Self::stop`], whose `shutdown` kills the process group whether
    /// the server still answers or already died; a session that only *looks*
    /// gone and left descendants in its group is picked up by the same call
    /// (`client::LspClient::shutdown`). A remembered failure goes with the
    /// sessions: the connection that follows, or the app that follows, is a new
    /// reason to try the server again.
    ///
    /// The generated `sqls.yml` goes with them: the credential it holds belongs
    /// to the connection these sessions served, so the next `bind` writes the
    /// file of the connection that follows and the app that follows leaves no
    /// copy on disk at all (KES-97). The file goes and the state is reset under
    /// the same `sqls` lock [`Self::install_sqls`] holds, so file and state
    /// cannot be left disagreeing by a bind racing this call.
    pub fn stop_all(&self) {
        let languages: Vec<Language> = self
            .slots
            .lock()
            .expect("poisoned lock")
            .keys()
            .copied()
            .collect();
        for language in languages {
            self.stop(language);
        }
        let mut config = self.sqls.lock().expect("poisoned lock");
        sqls_config::remove();
        *config = SqlsConfig::Missing;
    }

    /// A status of a call that failed while a session exists: the session speaks
    /// for itself — `Running` with the call's refusal as its note while the
    /// child still answers, `Gone` with the death's own reason once it does not
    /// — because `Gone` is reserved for a real death and a refused request is
    /// not one (KES-104). With no session left to describe, the status of the
    /// language answers instead.
    fn degraded(&self, language: Language, reason: String) -> LspStatus {
        let reported = {
            let slots = self.slots.lock().expect("poisoned lock");
            slots
                .get(&language)
                .and_then(|slot| slot.session.as_ref())
                .map(|session| session.described_with(Some(reason)))
        };
        match reported {
            Some(status) => status,
            None => self.status(language),
        }
    }

    /// Consume the server's events for as long as the session lives, republishing
    /// them on the sink. The thread ends when the client is dropped and the
    /// channel closes with it. An `Exited` only speaks for the session whose
    /// generation is still the current one: the death of a session that was
    /// stopped or replaced is not news, and painting it would put `gone` over the
    /// `stopped` (or over the `running` of the session that took its place).
    fn drain(
        &self,
        language: Language,
        server: Option<String>,
        generation: u64,
        events: EventStream,
    ) {
        let sink = Arc::clone(&self.sink);
        let slots = Arc::clone(&self.slots);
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
                        let current = slots
                            .lock()
                            .expect("poisoned lock")
                            .get(&language)
                            .and_then(|slot| slot.session.as_ref())
                            .is_some_and(|session| session.generation == generation);
                        if current {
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
            }
        });
    }

    fn emit(&self, event: BridgeEvent) {
        (self.sink)(event);
    }

    /// What to run for `language`: the user's override first, PATH discovery after it.
    ///
    /// The override wins when it names a server for the language. A file that is
    /// there but unusable is not silence — its complaint travels in `note` and is
    /// shown by the status line (§8) — and discovery still answers, so a broken
    /// override does not cost the user the server they do have.
    ///
    /// The SQL server carries one more condition on top of being found: the
    /// generated `sqls.yml` of the active connection ([`SqlsConfig`]). `sqls`
    /// keeps its own database connection, so without that file there is nothing
    /// it could complete against and nothing is launched — an engine with no SQL
    /// server (Redis), no connection bound yet, or an entry that cannot name its
    /// database all land there, and the editor keeps answering from Kestrel's
    /// own source.
    ///
    /// The plan **reads** the environment and never writes it: the override file
    /// is read, the PATH is read through [`crate::python::path_env`], and no
    /// variable is touched. The only lock on that way is the shared PATH lock,
    /// which the PATH accessor takes under `cargo test` (KES-55).
    fn plan(&self, language: Language) -> Plan {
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
        let Some(mut command) = discovery::discover(language, &process_path()) else {
            return Plan {
                launch: None,
                server: None,
                note,
            };
        };
        if language == Language::Sql {
            match self.sqls.lock().expect("poisoned lock").clone() {
                SqlsConfig::Ready(path) => {
                    command.args.push("-config".to_string());
                    command.args.push(path.display().to_string());
                }
                SqlsConfig::Unusable(reason) => {
                    return Plan {
                        launch: None,
                        server: None,
                        note: Some(with_note(reason, &note)),
                    };
                }
                SqlsConfig::Missing => {
                    return Plan {
                        launch: None,
                        server: None,
                        note,
                    };
                }
            }
        }
        Plan {
            launch: Some(ServerLaunch::from(&command)),
            server: Some(command.program.display().to_string()),
            note,
        }
    }
}

/// The process PATH as discovery wants it: the single accessor
/// [`crate::python::path_env`], which takes the shared lock under `cargo test`
/// (KES-51/KES-55) so no reader of the PATH can see one half set.
///
/// The conversion keeps the answer `std::env::var("PATH").unwrap_or_default()`
/// gave before: a PATH that is absent or not valid UTF-8 is the empty string,
/// which discovery reads as "nothing to look in".
fn process_path() -> String {
    crate::python::path_env()
        .and_then(|path| path.into_string().ok())
        .unwrap_or_default()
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

/// The items of whatever shape the server answered with: an array, a
/// `CompletionList` (flattened to its `items`), or `null` for an empty answer.
/// A shape Kestrel does not know is no items, never a panic — the server's list
/// is a bonus on top of Kestrel's own, and losing it must not lose the popup.
fn normalize_completion(value: &Value) -> Vec<Value> {
    match value {
        Value::Array(items) => items.clone(),
        Value::Object(object) => object
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        _ => Vec::new(),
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
    /// is global to the process and the test run is parallel, so two of them
    /// setting their own values would make each read the other's
    /// (`crate::test_env` records this hazard); every test that mutates it holds
    /// this for its whole body. `PATH` is no longer covered here: it moved to
    /// [`crate::python::PathGuard`], whose lock the module that *reads* `PATH`
    /// also takes, which is what the private mutex here could not do.
    ///
    /// It is private to this module on purpose: the production path
    /// (`status()` → `plan()`) cannot take it, so a test that holds it and
    /// waits for another thread can only be waiting for the PATH lock.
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
                password_stored: false,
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

    /// El `python3` del entorno de test, resuelto bajo el cerrojo del `PATH`.
    ///
    /// Es el único camino a `crate::python::find_python3` de este fichero. Aquí
    /// el cerrojo no se toma a mano: este es el binario de test de la lib, donde
    /// [`crate::python::find_python3`] ya lo toma él mismo —su `#[cfg(test)]`—, y
    /// volver a tomarlo con un [`crate::python::PathGuard`] sería un autobloqueo,
    /// porque el `Mutex` no es reentrante. En `tests/*.rs`, en cambio, la lib se
    /// enlaza sin `cfg(test)` y el helper sí devuelve el guard.
    fn python3() -> std::path::PathBuf {
        crate::python::find_python3().expect("python3 disponible en el entorno de test")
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
        let _env = EnvGuard::capture(&["KESTREL_CONFIG_DIR"]);
        let _path = crate::python::PathGuard::set(path.path().as_os_str());
        unsafe {
            std::env::set_var("KESTREL_CONFIG_DIR", config.path());
        }

        let plan = LspBridge::silent().plan(Language::Python);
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
        let _env = EnvGuard::capture(&["KESTREL_CONFIG_DIR"]);
        let _path = crate::python::PathGuard::set(path.path().as_os_str());
        unsafe {
            std::env::set_var("KESTREL_CONFIG_DIR", config.path());
        }

        let plan = LspBridge::silent().plan(Language::Python);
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
        let _env = EnvGuard::capture(&["KESTREL_CONFIG_DIR"]);
        let _path = crate::python::PathGuard::set(path.path().as_os_str());
        unsafe {
            std::env::set_var("KESTREL_CONFIG_DIR", config.path());
        }

        let plan = LspBridge::silent().plan(Language::Python);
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
        let _env = EnvGuard::capture(&["KESTREL_CONFIG_DIR"]);
        let _path = crate::python::PathGuard::unset();
        unsafe {
            std::env::set_var("KESTREL_CONFIG_DIR", config.path());
        }
        let bridge = LspBridge::silent();

        for language in [Language::Python, Language::Sql] {
            let status = bridge.status(language);
            assert_eq!(status.state, LspStatusState::NoServer);
            assert_eq!(status.server, None);
            assert_eq!(status.reason, None);
        }
        assert!(bridge.slots.lock().expect("poisoned lock").is_empty());
    }

    /// KES-55: the PATH read by `plan()` goes through the same shared lock as
    /// `crate::python::find_python3`, so the KES-51 invariant holds (every
    /// reader of the process PATH waits for the one that sets it).
    ///
    /// There is no deterministic way to force the real interleaving — the
    /// scheduler decides — so the test covers the property that is
    /// deterministic: with the PATH lock held by this thread, `status()` of a
    /// language with no session (which resolves its plan via discovery) cannot
    /// finish while the lock is held. Before the fix the reader did
    /// `std::env::var("PATH")` directly and returned at once; with the fix it
    /// waits on the shared PATH lock.
    ///
    /// The production path (`status()` -> `plan()`) does not take the private
    /// `ENV` mutex, so the only lock it can be blocked on is the PATH lock.
    #[test]
    fn a_status_that_needs_discovery_waits_for_the_path_lock() {
        let config = TempDir::new("lsp-bridge-path-lock");
        let _serial = serial_env();
        let _env = EnvGuard::capture(&["KESTREL_CONFIG_DIR"]);
        unsafe {
            std::env::set_var("KESTREL_CONFIG_DIR", config.path());
        }

        fn status_of_python_in_another_thread() -> std::sync::mpsc::Receiver<LspStatusState> {
            let (tx, rx) = std::sync::mpsc::channel::<LspStatusState>();
            std::thread::spawn(move || {
                let _ = tx.send(LspBridge::silent().status(Language::Python).state);
            });
            rx
        }

        let held = crate::python::lock_path();
        let rx = status_of_python_in_another_thread();
        assert!(
            rx.recv_timeout(std::time::Duration::from_millis(100))
                .is_err(),
            "status() plan cannot read PATH while another holds the shared lock"
        );
        drop(held);
        let state = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("once the PATH lock is released, status() plan resolves");
        assert!(
            matches!(state, LspStatusState::NoServer | LspStatusState::Stopped),
            "without a session and no server on PATH, discovery answers nothing to start: {state:?}"
        );
    }

    #[test]
    fn process_path_treats_absent_or_non_utf8_path_as_empty() {
        let config = TempDir::new("lsp-bridge-path-utf8");
        let _serial = serial_env();
        let _env = EnvGuard::capture(&["KESTREL_CONFIG_DIR"]);
        unsafe {
            std::env::set_var("KESTREL_CONFIG_DIR", config.path());
        }

        {
            let _path = crate::python::PathGuard::unset();
            let bridge = LspBridge::silent();
            for language in [Language::Python, Language::Sql] {
                let status = bridge.status(language);
                assert_eq!(status.state, LspStatusState::NoServer);
            }
        }

        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let _path =
                crate::python::PathGuard::set(std::ffi::OsStr::from_bytes(b"/tmp/kestrel-\xff"));
            let bridge = LspBridge::silent();
            for language in [Language::Python, Language::Sql] {
                let status = bridge.status(language);
                assert_eq!(status.state, LspStatusState::NoServer);
            }
        }
    }

    #[test]
    fn completion_without_a_server_still_answers_from_kestrel() {
        let bridge = LspBridge::silent();

        let sql = bridge.completion(Language::Sql, "file:///q.sql", "SELECT * FROM ", 0, 14);
        assert!(sql.server.is_empty());
        assert!(
            sql.own.iter().any(|item| item.label == "select"),
            "el vocabulario SQL responde sin conexión ni servidor"
        );

        let python = bridge.completion(Language::Python, "file:///s.py", "db.", 0, 3);
        assert!(python.server.is_empty());
        assert!(
            python.own.iter().any(|item| item.label == "query"),
            "los métodos del objeto de conexión responden sin servidor"
        );
    }

    #[test]
    fn unbinding_clears_the_active_connection() {
        let dir = TempDir::new("lsp-bridge-unbind");
        let config = TempDir::new("lsp-bridge-unbind-config");
        let _serial = serial_env();
        let _env = EnvGuard::capture(&["KESTREL_CONFIG_DIR"]);
        unsafe {
            std::env::set_var("KESTREL_CONFIG_DIR", config.path());
        }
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

    fn redis_binding(id: &str) -> ConnectionBinding {
        ConnectionBinding {
            connection: ConnectionEntry {
                id: id.to_string(),
                name: "lsp bridge redis test".to_string(),
                engine: EngineKind::Redis,
                host: "127.0.0.1".to_string(),
                port: Some(6379),
                username: None,
                password: None,
                password_stored: false,
                database: None,
                path: None,
            },
            catalog: None,
            schema: None,
        }
    }

    fn mode(path: &std::path::Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .expect("el fichero existe")
            .permissions()
            .mode()
            & 0o777
    }

    #[test]
    fn sql_launch_carries_the_generated_config_of_the_active_connection() {
        let config = TempDir::new("lsp-bridge-sqls");
        let path = TempDir::new("lsp-bridge-sqls-path");
        let db = TempDir::new("lsp-bridge-sqls-db");
        write_executable(&path.path().join("sqls"));
        let _serial = serial_env();
        let _env = EnvGuard::capture(&["KESTREL_CONFIG_DIR"]);
        let _path = crate::python::PathGuard::set(path.path().as_os_str());
        unsafe {
            std::env::set_var("KESTREL_CONFIG_DIR", config.path());
        }
        let bridge = LspBridge::silent();

        assert_eq!(
            bridge.status(Language::Sql).state,
            LspStatusState::NoServer,
            "sin conexión atada no hay sqls que lanzar: no hay nada que completar"
        );

        let database = db.path().join("shop.db");
        bridge.bind(Some(sqlite_binding(
            "kes97-sqls",
            &database.display().to_string(),
        )));

        let file = sqls_config::path_in(config.path());
        let body = std::fs::read_to_string(&file).expect("sqls.yml se genera al atar");
        assert!(body.contains("driver: sqlite3"), "{body}");
        assert!(body.contains(&database.display().to_string()), "{body}");
        assert_eq!(mode(&file), 0o600, "la credencial es del dueño");

        let plan = bridge.plan(Language::Sql);
        let launch = plan.launch.expect("con la conexión atada, sqls se lanza");
        assert_eq!(launch.program, path.path().join("sqls"));
        assert_eq!(
            launch.args,
            vec![
                std::ffi::OsString::from("-config"),
                std::ffi::OsString::from(file.display().to_string()),
            ],
            "el -config lo construye plan(), no el override (KES-97)"
        );
        assert_eq!(bridge.status(Language::Sql).state, LspStatusState::Stopped);

        bridge.bind(None);
        assert!(
            !file.exists(),
            "al desatar la conexión se borra el fichero con la credencial"
        );
        assert_eq!(bridge.status(Language::Sql).state, LspStatusState::NoServer);
    }

    #[test]
    fn redis_keeps_the_sql_server_out_and_takes_the_previous_config_with_it() {
        let config = TempDir::new("lsp-bridge-sqls-redis");
        let path = TempDir::new("lsp-bridge-sqls-redis-path");
        let db = TempDir::new("lsp-bridge-sqls-redis-db");
        write_executable(&path.path().join("sqls"));
        let _serial = serial_env();
        let _env = EnvGuard::capture(&["KESTREL_CONFIG_DIR"]);
        let _path = crate::python::PathGuard::set(path.path().as_os_str());
        unsafe {
            std::env::set_var("KESTREL_CONFIG_DIR", config.path());
        }
        let bridge = LspBridge::silent();
        let file = sqls_config::path_in(config.path());

        bridge.bind(Some(sqlite_binding(
            "kes97-before-redis",
            &db.path().join("shop.db").display().to_string(),
        )));
        assert!(file.exists());

        bridge.bind(Some(redis_binding("kes97-redis")));
        assert!(
            !file.exists(),
            "Redis no tiene servidor SQL: la credencial de la conexión anterior no se queda"
        );
        assert_eq!(bridge.status(Language::Sql).state, LspStatusState::NoServer);
        bridge.bind(None);
    }

    #[test]
    fn a_connection_that_cannot_name_its_database_reports_it_instead_of_launching() {
        let config = TempDir::new("lsp-bridge-sqls-unusable");
        let path = TempDir::new("lsp-bridge-sqls-unusable-path");
        write_executable(&path.path().join("sqls"));
        let _serial = serial_env();
        let _env = EnvGuard::capture(&["KESTREL_CONFIG_DIR"]);
        let _path = crate::python::PathGuard::set(path.path().as_os_str());
        unsafe {
            std::env::set_var("KESTREL_CONFIG_DIR", config.path());
        }
        let bridge = LspBridge::silent();

        bridge.bind(Some(sqlite_binding("kes97-unusable", "")));
        let plan = bridge.plan(Language::Sql);
        assert!(plan.launch.is_none(), "sin fichero no hay lanzamiento");
        let note = plan.note.expect("lo que falta se explica");
        assert!(note.contains("database path"), "{note}");
        assert!(!sqls_config::path_in(config.path()).exists());
        bridge.bind(None);
    }

    #[test]
    fn stop_all_takes_the_config_file_off_the_disk_without_a_rebind_around_it() {
        let config = TempDir::new("lsp-bridge-stop-all-file");
        let _serial = serial_env();
        let _env = EnvGuard::capture(&["KESTREL_CONFIG_DIR"]);
        unsafe {
            std::env::set_var("KESTREL_CONFIG_DIR", config.path());
        }
        let bridge = LspBridge::silent();
        let file = sqls_config::path_in(config.path());
        std::fs::write(
            &file,
            "connections:\n  - alias: kestrel\n    driver: sqlite3\n",
        )
        .expect("el sqls.yml esta en disco");

        bridge.stop_all();

        assert!(
            !file.exists(),
            "stop_all solo se lleva el sqls.yml: sin bind(None) de por medio"
        );
    }

    #[test]
    fn a_failed_start_is_remembered_until_the_user_ends_it() {
        let config = TempDir::new("lsp-bridge-failed-start");
        write_override(
            &config,
            r#"{"version":1,"servers":{"python":{"program":"/no/such/kestrel-lsp","args":[]}}}"#,
        );
        let _serial = serial_env();
        let _env = EnvGuard::capture(&["KESTREL_CONFIG_DIR"]);
        let _path = crate::python::PathGuard::unset();
        unsafe {
            std::env::set_var("KESTREL_CONFIG_DIR", config.path());
        }
        let bridge = LspBridge::silent();
        let uri = "file:///tmp/kes51-failed.py";

        let first = bridge.open(Language::Python, uri, "import os\n");
        assert_eq!(first.state, LspStatusState::Gone);
        let reason = first.reason.expect("el arranque fallido se explica");
        assert!(reason.contains("kestrel-lsp"), "{reason}");

        let repeated = bridge.open(Language::Python, uri, "import os\n");
        assert_eq!(repeated.state, LspStatusState::Gone);
        assert_eq!(
            repeated.reason.as_deref(),
            Some(reason.as_str()),
            "lsp_open no reintenta a espaldas del editor"
        );

        let status = bridge.status(Language::Python);
        assert_eq!(status.state, LspStatusState::Gone);
        assert_eq!(status.reason.as_deref(), Some(reason.as_str()));

        let reply = bridge.completion(Language::Python, uri, "import os\n", 1, 0);
        assert_eq!(reply.status.state, LspStatusState::Gone);
        assert_eq!(reply.status.reason.as_deref(), Some(reason.as_str()));
        assert!(
            !reply.own.is_empty(),
            "la fuente propia de Kestrel sigue respondiendo con el arranque caído"
        );

        bridge.stop(Language::Python);
        assert_eq!(
            bridge.status(Language::Python).state,
            LspStatusState::Stopped,
            "lsp_stop limpia el fallo recordado"
        );
    }

    #[test]
    fn a_rebind_clears_the_remembered_failure() {
        let config = TempDir::new("lsp-bridge-rebind-failure");
        let dir = TempDir::new("lsp-bridge-rebind-failure-db");
        write_override(
            &config,
            r#"{"version":1,"servers":{"python":{"program":"/no/such/kestrel-lsp","args":[]}}}"#,
        );
        let _serial = serial_env();
        let _env = EnvGuard::capture(&["KESTREL_CONFIG_DIR"]);
        let _path = crate::python::PathGuard::unset();
        unsafe {
            std::env::set_var("KESTREL_CONFIG_DIR", config.path());
        }
        let bridge = LspBridge::silent();
        let uri = "file:///tmp/kes51-rebind.py";

        let first = bridge.open(Language::Python, uri, "import os\n");
        assert_eq!(first.state, LspStatusState::Gone);

        bridge.bind(Some(sqlite_binding(
            "c1",
            &dir.path().join("kestrel.db").display().to_string(),
        )));
        assert_eq!(
            bridge.status(Language::Python).state,
            LspStatusState::Stopped,
            "lsp_bind con otra conexión limpia el fallo recordado"
        );

        let again = bridge.open(Language::Python, uri, "import os\n");
        assert_eq!(
            again.state,
            LspStatusState::Gone,
            "tras limpiar, el siguiente open vuelve a intentarlo (y vuelve a fallar)"
        );
        bridge.stop(Language::Python);
    }

    #[test]
    fn closing_a_document_forgets_its_uri_even_with_the_session_dead() {
        let _serial = serial_env();
        let dir = TempDir::new("lsp-bridge-close-dead");
        let pidfile = dir.path().join("orphan.pid");
        let reportfile = dir.path().join("orphan.report.json");
        let program = python3();
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("fake_lsp_server.py");
        let launch = ServerLaunch::new(
            program,
            vec![
                fixture.into_os_string(),
                "orphan".into(),
                pidfile.clone().into_os_string(),
                reportfile.into_os_string(),
            ],
        );
        let (client, _events) =
            LspClient::start(&launch, StartOptions::default()).expect("el servidor arranca");
        let uri = "file:///tmp/kes51-close-dead.py";
        let bridge = LspBridge::silent();
        bridge.slots.lock().expect("poisoned lock").insert(
            Language::Python,
            Slot {
                starting: None,
                session: Some(Session {
                    client: client.clone(),
                    server: Some(launch.program.display().to_string()),
                    note: None,
                    documents: vec![uri.to_string()],
                    generation: 1,
                }),
                failure: None,
            },
        );

        client
            .did_open(uri, "python", "import os\n")
            .expect("el didOpen que el fixture muere por atender");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while client.is_running() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(
            !client.is_running(),
            "el fixture se murió solo en el didOpen"
        );

        bridge.close(Language::Python, uri);
        let slots = bridge.slots.lock().expect("poisoned lock");
        let documents = &slots
            .get(&Language::Python)
            .expect("la sesión muerta sigue en su slot")
            .session
            .as_ref()
            .expect("la sesión sigue instalada hasta que la cierre el usuario")
            .documents;
        assert!(
            documents.is_empty(),
            "el uri no se queda en la sesión muerta: {documents:?}"
        );
        drop(slots);
        bridge.stop(Language::Python);
    }
}
