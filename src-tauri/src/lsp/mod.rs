//! Kestrel as an LSP client, plus Kestrel's own completion source — KES-51.
//!
//! Kestrel is a **client**: external language servers (Python first) are looked
//! up on the PATH, started as children and spoken to over JSON-RPC 2.0 framed
//! with `Content-Length`. What Kestrel can answer better than any generic server
//! — the schema of the active connection — it answers itself, without a server.
//!
//! Layout, and where each concern lives:
//!
//! - [`framing`]: the `Content-Length` encoder/decoder, pure functions over
//!   bytes, no I/O.
//! - [`client`]: the transport and the lifecycle — it starts one external server
//!   as a child, speaks JSON-RPC 2.0 with it over three stdio pipes on std
//!   threads, answers the requests a server makes of a client, and kills the
//!   child's process group so nothing is left behind. One client, one server.
//! - [`discovery`]: finding a server for a language on the PATH, in a documented
//!   order, over a PATH passed in.
//! - [`lsp_conf`]: the user's override file, `<config dir>/lsp.json`
//!   (`version: 1`, an unknown version is refused and says so).
//! - [`state`]: the open documents and the schema slot (active connection plus
//!   the versioned table/column cache).
//! - [`schema`]: loading that cache from the active connection through the
//!   existing `get_schema` command — introspection is not reimplemented here.
//! - [`completion`]: the pure, testable half of SQL completion (what is being
//!   completed, which relations are in scope, what to offer).
//! - [`kestrel_api`]: the other source of Kestrel's own — the Python API of the
//!   `kestrel` helper and of the `db` global the script runner injects.
//! - [`bridge`]: the Tauri bridge — the six commands and the two events
//!   (`lsp://status`, `lsp://diagnostics`) of ADR-014 §10, plus the managed state.
//!   Its core takes an injected event sink and no `AppHandle`, so the whole
//!   contract is testable with no app running; only the command layer is Tauri's.
//! - [`utils`]: the SQL keyword vocabulary.
//! - [`sqls_config`]: the generated `sqls.yml` the SQL server reads for the
//!   active connection (KES-97).
//!
//! The contract — framing, discovery order, the override, the lifecycle, the
//! honesty rule and the v1 scope — is `docs/adr-014-lsp-client.md`.

pub mod bridge;
pub mod client;
pub mod completion;
pub mod discovery;
pub mod framing;
pub mod kestrel_api;
pub mod lsp_conf;
pub mod schema;
pub mod sqls_config;
pub mod state;
pub mod utils;
