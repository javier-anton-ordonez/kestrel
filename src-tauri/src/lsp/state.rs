//! State shared by the LSP client and Kestrel's own source — KES-51.
//!
//! Two things live here:
//!
//! - `documents`: the text of every open document, keyed by URI. It is what
//!   Kestrel's own completion reads to know what is being typed, and the text a
//!   running server is kept in sync with (full text on every change, ADR-014).
//!   The editor writes it from the buffer it displays; the transport never
//!   changes it.
//! - the schema slot: which connection is active and the table/column cache
//!   extracted from it. The cache is keyed by `(connection id, catalog, schema)`
//!   and stamped with the `version` it was loaded for, so a load that finishes
//!   after the user already switched connection is dropped instead of
//!   overwriting a newer cache.
//!
//! Invalidation is deliberately coarse in this step: a connection change (a
//! different key) clears the cache and starts a new version, while an explicit
//! refresh starts a new version and keeps the cache the editor already had.
//! DDL detection is future work; the version guard is what makes adding it safe.

use std::collections::HashMap;
use std::sync::Mutex;

use serde::Deserialize;

use crate::config::{ConnectionEntry, EngineKind};
use crate::db::schema::SchemaObjectKind;

/// One column of a cached table/view. Only the two fields completion needs are
/// kept: the schema explorer already owns the full `SchemaColumn` model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedColumn {
    pub name: String,
    pub data_type: String,
}

/// One cached table or view, with its columns in engine order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedObject {
    pub name: String,
    pub kind: SchemaObjectKind,
    pub columns: Vec<CachedColumn>,
}

/// Identity of the schema the cache belongs to.
///
/// The v1 connectors expose a single catalog/schema level (`information_schema`
/// for MySQL/MariaDB, the database file for SQLite), so `catalog` carries the
/// database name or file path and `schema` stays empty unless the frontend
/// sends one. The pair is part of the key so a later sub-schema selector does
/// not silently reuse another schema's cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionKey {
    pub id: String,
    pub catalog: String,
    pub schema: String,
}

/// The connection the editor is currently bound to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveConnection {
    pub key: ConnectionKey,
    pub engine: EngineKind,
}

/// The tables/views of one connection, as loaded at a given version.
#[derive(Debug, Clone)]
pub struct SchemaCache {
    pub key: ConnectionKey,
    pub version: u64,
    pub objects: Vec<CachedObject>,
}

/// What completion needs from the slot: the cache (when ready), whether a load
/// is still in flight and the engine that picks the SQL dialect.
#[derive(Debug, Clone, Default)]
pub struct SchemaSnapshot {
    pub cache: Option<SchemaCache>,
    pub loading: bool,
    pub engine: Option<EngineKind>,
}

#[derive(Debug, Default)]
struct SchemaSlot {
    active: Option<ActiveConnection>,
    version: u64,
    loading: bool,
    cache: Option<SchemaCache>,
}

/// Which connection the editor is bound to, and the catalog/schema that bind
/// selects.
///
/// The frontend sends the same [`ConnectionEntry`] it already holds for the
/// `get_schema` command, so the backend can introspect the active connection
/// with that command unchanged. `catalog`/`schema` override the defaults
/// derived from the entry ([`ConnectionBinding::key`]).
///
/// Binding is a Tauri command/event of its own — never a protocol
/// notification: a language server has no say in which connection Kestrel is
/// open to.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionBinding {
    pub connection: ConnectionEntry,
    #[serde(default)]
    pub catalog: Option<String>,
    #[serde(default)]
    pub schema: Option<String>,
}

impl ConnectionBinding {
    /// The cache key this notification selects: the entry's database (or file
    /// path for SQLite) as catalog, plus an explicit schema override when one
    /// was sent.
    pub fn key(&self) -> ConnectionKey {
        let catalog = self
            .catalog
            .clone()
            .unwrap_or_else(|| match self.connection.engine {
                EngineKind::Sqlite => self.connection.path.clone().unwrap_or_default(),
                EngineKind::MySql | EngineKind::MariaDb | EngineKind::Redis => {
                    self.connection.database.clone().unwrap_or_default()
                }
            });
        ConnectionKey {
            id: self.connection.id.clone(),
            catalog,
            schema: self.schema.clone().unwrap_or_default(),
        }
    }
}

pub struct LspState {
    pub documents: Mutex<HashMap<String, String>>,
    schema: Mutex<SchemaSlot>,
}

impl Default for LspState {
    fn default() -> Self {
        Self {
            documents: Mutex::new(HashMap::new()),
            schema: Mutex::new(SchemaSlot::default()),
        }
    }
}

impl LspState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn document(&self, uri: &str) -> Option<String> {
        self.documents
            .lock()
            .expect("poisoned lock")
            .get(uri)
            .cloned()
    }

    pub fn set_document(&self, uri: &str, text: String) {
        self.documents
            .lock()
            .expect("poisoned lock")
            .insert(uri.to_string(), text);
    }

    /// Bind the editor to `connection`.
    ///
    /// Returns `Some(version)` when the key changed and the caller should load
    /// the schema for that version; `None` when the same key was already active
    /// (the cache stays valid, so a re-selection is not a reason to re-introspect).
    pub fn set_active_connection(&self, connection: ActiveConnection) -> Option<u64> {
        let mut slot = self.schema.lock().expect("poisoned lock");
        if slot.active.as_ref() == Some(&connection) {
            return None;
        }
        slot.active = Some(connection);
        slot.version += 1;
        slot.loading = true;
        slot.cache = None;
        Some(slot.version)
    }

    /// Unbind the editor: the slot is left with no active connection and no
    /// cache.
    ///
    /// Returns `false` when there was nothing bound, so the caller does not
    /// report a change that did not happen. The version is bumped, so a load
    /// already in flight is dropped when it arrives instead of resurrecting the
    /// cache of the connection the user just left.
    pub fn clear_active_connection(&self) -> bool {
        let mut slot = self.schema.lock().expect("poisoned lock");
        if slot.active.is_none() {
            return false;
        }
        slot.active = None;
        slot.version += 1;
        slot.loading = false;
        slot.cache = None;
        true
    }

    /// Start a new version for an explicit refresh. `None` when no connection is
    /// active: there is nothing to reload and the caller must not report a load
    /// that will never finish.
    ///
    /// The cache already held stays in place until the new one arrives — a
    /// refresh that fails must not cost the editor the schema it was already
    /// using (only a connection change invalidates by key).
    pub fn begin_schema_refresh(&self) -> Option<u64> {
        let mut slot = self.schema.lock().expect("poisoned lock");
        slot.active.as_ref()?;
        slot.version += 1;
        slot.loading = true;
        Some(slot.version)
    }

    /// Store a load result. Returns `false` (and stores nothing) when the cache
    /// belongs to an outdated version or to a connection that is no longer
    /// active — the guard that makes an out-of-order async load harmless.
    pub fn store_schema(&self, cache: SchemaCache) -> bool {
        let mut slot = self.schema.lock().expect("poisoned lock");
        let current_key = slot.active.as_ref().map(|active| &active.key);
        if slot.version != cache.version || current_key != Some(&cache.key) {
            return false;
        }
        slot.loading = false;
        slot.cache = Some(cache);
        true
    }

    /// Report a failed load for `version`. An outdated failure is ignored;
    /// otherwise the slot stops reporting "loading" and keeps whatever cache
    /// survived (a refresh that failed must not throw away a usable one).
    pub fn schema_load_failed(&self, version: u64) -> bool {
        let mut slot = self.schema.lock().expect("poisoned lock");
        if slot.version != version {
            return false;
        }
        slot.loading = false;
        true
    }

    pub fn schema_snapshot(&self) -> SchemaSnapshot {
        let slot = self.schema.lock().expect("poisoned lock");
        SchemaSnapshot {
            cache: slot.cache.clone(),
            loading: slot.loading,
            engine: slot.active.as_ref().map(|active| active.engine),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn active(id: &str, catalog: &str) -> ActiveConnection {
        ActiveConnection {
            key: ConnectionKey {
                id: id.to_string(),
                catalog: catalog.to_string(),
                schema: String::new(),
            },
            engine: EngineKind::Sqlite,
        }
    }

    fn cache(key: &ActiveConnection, version: u64, table: &str) -> SchemaCache {
        SchemaCache {
            key: key.key.clone(),
            version,
            objects: vec![CachedObject {
                name: table.to_string(),
                kind: SchemaObjectKind::Table,
                columns: vec![CachedColumn {
                    name: "id".to_string(),
                    data_type: "INTEGER".to_string(),
                }],
            }],
        }
    }

    #[test]
    fn reselecting_the_same_connection_keeps_the_cache_and_the_version() {
        let state = LspState::new();
        let connection = active("c1", "main");
        let version = state
            .set_active_connection(connection.clone())
            .expect("first bind invalidates");
        assert!(state.store_schema(cache(&connection, version, "users")));

        assert_eq!(state.set_active_connection(connection.clone()), None);
        let snapshot = state.schema_snapshot();
        assert!(!snapshot.loading);
        assert_eq!(snapshot.cache.expect("cache kept").version, version);
    }

    #[test]
    fn switching_connection_drops_the_cache_and_starts_a_new_version() {
        let state = LspState::new();
        let first = active("c1", "main");
        let first_version = state
            .set_active_connection(first.clone())
            .expect("first bind invalidates");
        assert!(state.store_schema(cache(&first, first_version, "users")));

        let second_version = state
            .set_active_connection(active("c2", "main"))
            .expect("other connection invalidates");
        assert!(second_version > first_version);
        let snapshot = state.schema_snapshot();
        assert!(snapshot.loading);
        assert!(snapshot.cache.is_none());
    }

    #[test]
    fn a_load_from_a_replaced_connection_is_discarded() {
        let state = LspState::new();
        let stale = active("c1", "main");
        let stale_version = state
            .set_active_connection(stale.clone())
            .expect("first bind invalidates");
        let live_version = state
            .set_active_connection(active("c2", "main"))
            .expect("other connection invalidates");

        assert!(!state.store_schema(cache(&stale, stale_version, "users")));
        assert!(!state.schema_load_failed(stale_version));
        assert!(state.schema_snapshot().loading);
        assert!(state.store_schema(cache(&active("c2", "main"), live_version, "orders")));
        assert_eq!(
            state.schema_snapshot().cache.expect("fresh cache").objects[0]
                .name
                .as_str(),
            "orders"
        );
    }

    #[test]
    fn a_failed_refresh_keeps_the_previous_cache_and_stops_loading() {
        let state = LspState::new();
        let connection = active("c1", "main");
        let version = state
            .set_active_connection(connection.clone())
            .expect("first bind invalidates");
        assert!(state.store_schema(cache(&connection, version, "users")));

        let refresh = state.begin_schema_refresh().expect("active connection");
        assert!(state.schema_snapshot().loading);
        assert!(state.schema_load_failed(refresh));
        let snapshot = state.schema_snapshot();
        assert!(!snapshot.loading);
        assert_eq!(
            snapshot.cache.expect("cache survives").objects[0].name,
            "users"
        );
    }

    #[test]
    fn a_refresh_without_a_connection_is_not_started() {
        let state = LspState::new();
        assert_eq!(state.begin_schema_refresh(), None);
        assert!(!state.schema_snapshot().loading);
    }

    #[test]
    fn clearing_the_active_connection_drops_the_cache_and_the_engine() {
        let state = LspState::new();
        assert!(!state.clear_active_connection());

        let connection = active("c1", "main");
        let version = state
            .set_active_connection(connection.clone())
            .expect("first bind invalidates");
        assert!(state.store_schema(cache(&connection, version, "users")));

        assert!(state.clear_active_connection());
        let snapshot = state.schema_snapshot();
        assert!(snapshot.engine.is_none());
        assert!(snapshot.cache.is_none());
        assert!(!snapshot.loading);

        assert!(!state.store_schema(cache(&connection, version, "users")));
        assert_eq!(state.begin_schema_refresh(), None);
        assert!(!state.clear_active_connection());
    }

    #[test]
    fn the_document_of_a_uri_is_kept_and_replaced_as_it_is_edited() {
        let state = LspState::new();
        assert_eq!(state.document("file:///a.sql"), None);

        state.set_document("file:///a.sql", "SELECT ".to_string());
        state.set_document("file:///b.py", "import kestrel".to_string());
        assert_eq!(state.document("file:///a.sql").as_deref(), Some("SELECT "));
        assert_eq!(
            state.document("file:///b.py").as_deref(),
            Some("import kestrel")
        );

        state.set_document("file:///a.sql", "SELECT 1".to_string());
        assert_eq!(state.document("file:///a.sql").as_deref(), Some("SELECT 1"));
        assert_eq!(
            state.document("file:///b.py").as_deref(),
            Some("import kestrel")
        );
    }

    #[test]
    fn binding_key_falls_back_to_the_entry_database_or_path() {
        let mysql = ConnectionBinding {
            connection: ConnectionEntry {
                id: "c1".to_string(),
                name: "local".to_string(),
                engine: EngineKind::MySql,
                host: "127.0.0.1".to_string(),
                port: None,
                username: None,
                password: None,
                password_stored: false,
                database: Some("shop".to_string()),
                path: None,
            },
            catalog: None,
            schema: Some("sub".to_string()),
        };
        assert_eq!(
            mysql.key(),
            ConnectionKey {
                id: "c1".to_string(),
                catalog: "shop".to_string(),
                schema: "sub".to_string(),
            }
        );

        let sqlite = ConnectionBinding {
            connection: ConnectionEntry {
                id: "c2".to_string(),
                name: "file".to_string(),
                engine: EngineKind::Sqlite,
                host: String::new(),
                port: None,
                username: None,
                password: None,
                password_stored: false,
                database: None,
                path: Some("/tmp/kestrel.db".to_string()),
            },
            catalog: None,
            schema: None,
        };
        assert_eq!(sqlite.key().catalog, "/tmp/kestrel.db");
        assert_eq!(sqlite.key().schema, "");
    }
}
