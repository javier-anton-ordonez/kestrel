//! In-process LSP backend — KES-51.
//!
//! Layout, and where each concern lives:
//!
//! - [`state`]: the open documents and the schema slot (active connection plus
//!   the versioned table/column cache).
//! - [`schema`]: loading that cache from the active connection through the
//!   existing `get_schema` command — introspection is not reimplemented here.
//! - [`completion`]: the pure, testable half of completion (what is being
//!   completed, which relations are in scope, what to offer).
//! - [`handlers`]: the thin LSP adapters, and [`server`] the `LanguageServer`
//!   implementation plus the service (and its `kestrel/connectionChanged`
//!   extension) they are registered into.
//! - [`utils`]: the SQL keyword vocabulary.
//!
//! Rationale for the engine choices (tower-lsp, sqlparser) is in
//! `docs/adr-002-connectors.md`; the client contract (commands, events, framing
//! and discovery) is KES-51's own ADR, which lands with the frontend half.

pub mod completion;
pub mod handlers;
pub mod schema;
pub mod server;
pub mod state;
pub mod utils;
