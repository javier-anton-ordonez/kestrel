//! The common `Connector` trait and shared result types.
//!
//! Rationale for the trait shape lives in `docs/adr-002-connectors.md`. The
//! short version:
//!
//! - **Sync by design.** All v1 engines are blocked on cheap blocking drivers
//!   (`rusqlite`, `mysql`, `redis-rs` sync). Tauri commands can offload blocking
//!   work with `spawn_blocking` when the UI lands; streaming large result sets
//!   is deferred to the data-grid ticket (KES-5) and intentionally not built here.
//! - **One trait, per-engine semantics.** `list_objects` means *tables* for SQL
//!   engines and *keys* for Redis; `execute` is SQL for SQL engines and an
//!   arbitrary Redis command for Redis. Results are typed (`Cell`,
//!   `QueryResult`, `ConnectorMetadata`) — no string soup.

use std::path::PathBuf;

use crate::db::schema::{SchemaTree, unsupported_schema};
use crate::db::{mysql::MySqlConnector, redis::RedisConnector, sqlite::SqliteConnector};

/// A single cell value, engine-agnostic and explicitly typed.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl Cell {
    /// Human-readable form, used by the spike example logs.
    pub fn display(&self) -> String {
        match self {
            Cell::Null => "NULL".to_string(),
            Cell::Integer(i) => i.to_string(),
            Cell::Real(f) => f.to_string(),
            Cell::Text(s) => s.clone(),
            Cell::Blob(bytes) => format!("<blob: {} bytes>", bytes.len()),
        }
    }
}

/// Typed result of [`Connector::execute`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct QueryResult {
    /// Column names; empty for DML/DDL statements and for single-value Redis replies.
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
    /// Rows affected by DML/DDL statements (0 for read-only queries).
    pub affected_rows: u64,
}

/// Connection-level metadata reported by [`Connector::metadata`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ConnectorMetadata {
    /// Stable engine id ("sqlite", "mysql", "redis").
    pub engine: &'static str,
    /// Engine version as reported by the server, when available.
    pub version: Option<String>,
    /// Current database/schema name (SQL) or logical DB index (Redis).
    pub database: Option<String>,
    /// Number of tables (SQL engines) or keys (Redis) at the moment of the call.
    pub object_count: usize,
}

/// Every failure mode surfaced by the connectors. Each engine maps its own error
/// into the corresponding variant via `#[from]`.
#[derive(Debug, thiserror::Error)]
pub enum ConnectorError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("MySQL/MariaDB error: {0}")]
    MySql(#[from] mysql::Error),
    #[error("Redis error: {0}")]
    Redis(#[from] redis::RedisError),
    #[error("connector error: {0}")]
    Other(String),
}

/// Minimal connector surface shared by SQLite, MySQL/MariaDB and Redis (v1).
///
/// Implementors are `Send` so a `Box<dyn Connector>` can cross threads
/// (e.g. inside `tauri::async_runtime::spawn_blocking` later on).
pub trait Connector: Send {
    /// Stable engine id ("sqlite", "mysql", "redis").
    fn engine_name(&self) -> &'static str;

    /// Metadata about the live connection (version, database, object count).
    fn metadata(&mut self) -> Result<ConnectorMetadata, ConnectorError>;

    /// List top-level objects: tables (SQL engines) or keys (Redis, via SCAN).
    fn list_objects(&mut self) -> Result<Vec<String>, ConnectorError>;

    /// Execute a query/command and return typed results.
    fn execute(&mut self, query: &str) -> Result<QueryResult, ConnectorError>;

    /// Introspect the database schema — KES-4 (see `docs/adr-004`).
    ///
    /// SQL engines return the full tree (tables/views → columns, PK, FKs,
    /// indexes). Engines without a schema (Redis) keep this default, which
    /// fails with a clear "not supported" message the UI maps to a friendly
    /// placeholder (the Redis browser is KES-11).
    fn schema(&mut self) -> Result<SchemaTree, ConnectorError> {
        Err(unsupported_schema(self.engine_name()))
    }
}

/// Connection parameters for the v1 engines. The connection form (KES-3) will
/// build this from user input; for now it feeds the spike example.
#[derive(Debug, Clone, PartialEq)]
pub enum ConnectionConfig {
    Sqlite {
        /// Path to the database file; `:memory:` is allowed for tests.
        path: PathBuf,
    },
    MySql {
        host: String,
        port: u16,
        user: String,
        password: String,
        /// Database/schema name; required by MySQL.
        database: String,
    },
    Redis {
        host: String,
        port: u16,
        password: Option<String>,
        /// Logical Redis DB index (0..16 by default configuration).
        db_index: i64,
    },
}

/// Open a connector from its config. Single entry point for the rest of the app
/// and for the spike example, so every engine travels the trait path.
pub fn connect(config: ConnectionConfig) -> Result<Box<dyn Connector>, ConnectorError> {
    match config {
        ConnectionConfig::Sqlite { path } => Ok(Box::new(SqliteConnector::connect(path)?)),
        ConnectionConfig::MySql {
            host,
            port,
            user,
            password,
            database,
        } => Ok(Box::new(MySqlConnector::connect(
            &host, port, &user, &password, &database,
        )?)),
        ConnectionConfig::Redis {
            host,
            port,
            password,
            db_index,
        } => Ok(Box::new(RedisConnector::connect(
            &host,
            port,
            password.as_deref(),
            db_index,
        )?)),
    }
}
