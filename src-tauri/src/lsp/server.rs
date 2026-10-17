use std::sync::Arc;

use tower_lsp::lsp_types::*;
use tower_lsp::{Client, LanguageServer};

use super::handlers::completion::completion;
use super::state::LspState;

pub struct Backend {
    pub client: Client,
    pub state: Arc<LspState>,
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
        let state = self.state.clone();
        let uri = params.text_document.uri.to_string();
        let text = params.text_document.text.clone();
        {
            let mut docs = state.documents.lock().expect("poisoned lock");
            docs.insert(uri, text);
        }
        let _ = self
            .client
            .log_message(MessageType::INFO, "document opened")
            .await;
    }

    async fn did_change(&self, params: DidChangeTextDocumentParams) {
        let state = self.state.clone();
        let uri = params.text_document.uri.to_string();
        if let Some(change) = params.content_changes.first() {
            let text = change.text.clone();
            {
                let mut docs = state.documents.lock().expect("poisoned lock");
                docs.insert(uri, text);
            }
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
        Ok(Some(completion(params).await?))
    }
}
