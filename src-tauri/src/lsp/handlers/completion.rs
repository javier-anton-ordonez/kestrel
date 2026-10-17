use tower_lsp::lsp_types::{CompletionList, CompletionParams, CompletionResponse};

pub async fn completion(
    _params: CompletionParams,
) -> tower_lsp::jsonrpc::Result<CompletionResponse> {
    Ok(CompletionResponse::List(CompletionList {
        is_incomplete: true,
        items: vec![],
    }))
}
