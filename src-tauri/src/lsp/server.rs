//! The `LanguageServer` implementation and the service it is built into — KES-51.
//!
//! The standard LSP methods are the trait's; the one extension this server
//! defines is the `kestrel/connectionChanged` notification (payload:
//! [`ConnectionChangedParams`]), which binds the editor to a connection and
//! starts loading its schema. [`service`] registers both — the trait methods
//! through `LspService::build`, the extension through `custom_method`.
//!
//! Who owns the transport and the process lifecycle (stdio or loopback, lazy
//! start, kill on app exit) is a later step of KES-51; this module only builds
//! the service and keeps it transport-agnostic.

use std::sync::Arc;

use tower_lsp::lsp_types::*;
use tower_lsp::{Client, ClientSocket, LanguageServer, LspService};

use super::handlers::completion::completion;
use super::schema::refresh_schema;
use super::state::{ActiveConnection, ConnectionChangedParams, LspState};

pub struct Backend {
    pub client: Client,
    pub state: Arc<LspState>,
}

impl Backend {
    /// Bind the editor to the connection the frontend just opened and load its
    /// schema off the message loop.
    ///
    /// The load is a detached task: introspection talks to a server and must not
    /// stall completion (or a second notification) while it runs. The version
    /// handed to `refresh_schema` is what makes a late result harmlessly
    /// discarded when the user has already switched connection.
    async fn connection_changed(&self, params: ConnectionChangedParams) {
        let key = params.key();
        let engine = params.connection.engine;
        let Some(version) = self.state.set_active_connection(ActiveConnection {
            key: key.clone(),
            engine,
        }) else {
            return;
        };
        let state = self.state.clone();
        let entry = params.connection;
        tauri::async_runtime::spawn(async move {
            refresh_schema(&state, key, version, entry).await;
        });
    }
}

/// Build the LSP service with the `kestrel/connectionChanged` notification
/// registered alongside the standard methods, plus the socket the transport
/// writes server-to-client messages through.
pub fn service(state: Arc<LspState>) -> (LspService<Backend>, ClientSocket) {
    LspService::build(move |client| Backend { client, state })
        .custom_method("kestrel/connectionChanged", Backend::connection_changed)
        .finish()
}

#[tower_lsp::async_trait]
impl LanguageServer for Backend {
    async fn initialize(
        &self,
        _params: InitializeParams,
    ) -> tower_lsp::jsonrpc::Result<InitializeResult> {
        Ok(InitializeResult {
            capabilities: ServerCapabilities {
                text_document_sync: Some(TextDocumentSyncCapability::Kind(
                    TextDocumentSyncKind::INCREMENTAL,
                )),
                completion_provider: Some(CompletionOptions {
                    resolve_provider: Some(false),
                    trigger_characters: Some(vec![".".to_string(), " ".to_string()]),
                    work_done_progress_options: WorkDoneProgressOptions {
                        work_done_progress: None,
                    },
                    all_commit_characters: None,
                    ..Default::default()
                }),
                ..Default::default()
            },
            server_info: Some(ServerInfo {
                name: "kestrel-lsp".to_string(),
                version: Some("0.1.0".to_string()),
            }),
        })
    }

    async fn initialized(&self, _params: InitializedParams) {
        let _ = self
            .client
            .log_message(MessageType::INFO, "LSP server initialized")
            .await;
    }

    async fn shutdown(&self) -> tower_lsp::jsonrpc::Result<()> {
        Ok(())
    }

    async fn did_open(&self, params: DidOpenTextDocumentParams) {
        let uri = params.text_document.uri.to_string();
        self.state.set_document(&uri, params.text_document.text);
        let _ = self
            .client
            .log_message(MessageType::INFO, "document opened")
            .await;
    }

    async fn did_change(&self, params: DidChangeTextDocumentParams) {
        let uri = params.text_document.uri.to_string();
        if let Some(change) = params.content_changes.first() {
            self.state.set_document(&uri, change.text.clone());
        }
        let _ = self
            .client
            .log_message(MessageType::INFO, "document changed")
            .await;
    }

    async fn completion(
        &self,
        params: CompletionParams,
    ) -> tower_lsp::jsonrpc::Result<Option<CompletionResponse>> {
        Ok(Some(completion(&self.state, params).await?))
    }
}
