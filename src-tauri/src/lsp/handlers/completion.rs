//! `textDocument/completion` — KES-51.
//!
//! Thin by design: it reads the document text and the schema snapshot from the
//! shared state and delegates every decision to the pure [`completion`] module.
//!
//! [`completion`]: crate::lsp::completion
//!
//! `is_incomplete` is `true` while the schema of the active connection is still
//! loading, or when the item cap dropped candidates: in both cases the answer is
//! partial and the client should re-ask rather than treat the list as final. The
//! frontend's builtin completion stays the fallback when no connection is bound
//! (no cache, no LSP): this handler then answers with keywords only.

use tower_lsp::lsp_types::{CompletionList, CompletionParams, CompletionResponse};

use crate::lsp::completion::{completions, offset_at};
use crate::lsp::state::LspState;

pub async fn completion(
    state: &LspState,
    params: CompletionParams,
) -> tower_lsp::jsonrpc::Result<CompletionResponse> {
    let snapshot = state.schema_snapshot();
    let position = params.text_document_position.position;
    let uri = params.text_document_position.text_document.uri.to_string();
    let (items, truncated) = match state.document(&uri) {
        Some(text) => {
            let offset = offset_at(&text, position.line, position.character);
            let outcome = completions(&text, offset, &snapshot);
            (outcome.items, outcome.truncated)
        }
        None => (Vec::new(), false),
    };
    Ok(CompletionResponse::List(CompletionList {
        is_incomplete: truncated || snapshot.loading,
        items,
    }))
}
