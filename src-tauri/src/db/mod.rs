//! Database access layer for Kestrel v1 (SQLite, MySQL/MariaDB, Redis).
//!
//! This module owns the single `Connector` abstraction every engine implements,
//! plus the concrete connectors in sibling modules. Design decisions (crates,
//! sync vs async, mapping rules) are recorded in `docs/adr-002-connectors.md`.

pub mod connector;
pub mod grid;
pub mod mysql;
pub mod query;
pub mod redis;
pub mod schema;
pub mod sqlite;
pub mod write;

pub use connector::{
    Cell, ConnectionConfig, Connector, ConnectorError, ConnectorMetadata, MAX_TABLE_FILTER_CHARS,
    MAX_TABLE_PAGE_SIZE, QueryResult, TableCell, TableFilter, TablePage, TablePageRequest,
    TableSort, connect,
};
pub use query::{QueryFailure, QueryRun, QuerySet, run_query_script};
pub use schema::{
    SchemaColumn, SchemaForeignKey, SchemaIndex, SchemaObject, SchemaObjectKind, SchemaTree,
};
pub use write::{
    DeleteRowsRequest, EditValue, InsertRowRequest, UpdateRowRequest, delete_rows, insert_row,
    update_row,
};
