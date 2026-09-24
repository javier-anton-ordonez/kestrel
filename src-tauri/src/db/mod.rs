//! Database access layer for Kestrel v1 (SQLite, MySQL/MariaDB, Redis).
//!
//! This module owns the single `Connector` abstraction every engine implements,
//! plus the concrete connectors in sibling modules. Design decisions (crates,
//! sync vs async, mapping rules) are recorded in `docs/adr-002-connectors.md`.

pub mod connector;
pub mod mysql;
pub mod redis;
pub mod schema;
pub mod sqlite;

pub use connector::{
    Cell, ConnectionConfig, Connector, ConnectorError, ConnectorMetadata, QueryResult, connect,
};
pub use schema::{
    SchemaColumn, SchemaForeignKey, SchemaIndex, SchemaObject, SchemaObjectKind, SchemaTree,
};
