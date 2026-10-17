//! Schema extraction for the LSP cache — KES-51.
//!
//! Introspection itself is not reimplemented: [`refresh_schema`] calls the
//! existing `get_schema` command (`db::schema`), which already offloads the
//! `information_schema`/PRAGMA round-trips to a blocking thread and owns every
//! per-engine rule (SQLite `table_info`, MySQL `information_schema`, Redis "not
//! supported"). The LSP therefore caches exactly the tree the schema explorer
//! shows, and an engine change has one place to happen.
//!
//! What this module adds is the versioning contract: the caller passes the
//! version the load was started for, and the slot in `state` decides whether the
//! result is still the newest one.

use crate::config::ConnectionEntry;
use crate::db::schema::{SchemaTree, get_schema};

use super::state::{CachedColumn, CachedObject, ConnectionKey, LspState, SchemaCache};

/// Project a [`SchemaTree`] onto the columns completion needs.
pub fn cache_from_tree(key: ConnectionKey, version: u64, tree: &SchemaTree) -> SchemaCache {
    let objects = tree
        .objects
        .iter()
        .map(|object| CachedObject {
            name: object.name.clone(),
            kind: object.kind,
            columns: object
                .columns
                .iter()
                .map(|column| CachedColumn {
                    name: column.name.clone(),
                    data_type: column.data_type.clone(),
                })
                .collect(),
        })
        .collect();
    SchemaCache {
        key,
        version,
        objects,
    }
}

/// Load the schema of `entry` and publish it for `version`.
///
/// Runs on the current task; `get_schema` is the one that moves the blocking
/// driver work off the async executor. A failed load (Redis, unreachable
/// server) is reported to the slot so completion stops claiming to be waiting,
/// and never panics: the worst case is a cache that stays empty.
pub async fn refresh_schema(
    state: &LspState,
    key: ConnectionKey,
    version: u64,
    entry: ConnectionEntry,
) {
    match get_schema(entry).await {
        Ok(tree) => {
            state.store_schema(cache_from_tree(key, version, &tree));
        }
        Err(_) => {
            state.schema_load_failed(version);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::EngineKind;
    use crate::db::schema::{SchemaColumn, SchemaObject, SchemaObjectKind};
    use crate::lsp::state::ActiveConnection;

    fn tree() -> SchemaTree {
        SchemaTree {
            database: "shop".to_string(),
            objects: vec![
                SchemaObject {
                    name: "users".to_string(),
                    kind: SchemaObjectKind::Table,
                    columns: vec![
                        SchemaColumn {
                            name: "id".to_string(),
                            data_type: "INTEGER".to_string(),
                            nullable: false,
                            binary: false,
                        },
                        SchemaColumn {
                            name: "email".to_string(),
                            data_type: "TEXT".to_string(),
                            nullable: true,
                            binary: false,
                        },
                    ],
                    primary_key: vec!["id".to_string()],
                    foreign_keys: Vec::new(),
                    indexes: Vec::new(),
                },
                SchemaObject {
                    name: "active_users".to_string(),
                    kind: SchemaObjectKind::View,
                    columns: vec![SchemaColumn {
                        name: "id".to_string(),
                        data_type: "INTEGER".to_string(),
                        nullable: true,
                        binary: false,
                    }],
                    primary_key: Vec::new(),
                    foreign_keys: Vec::new(),
                    indexes: Vec::new(),
                },
            ],
        }
    }

    fn key() -> ConnectionKey {
        ConnectionKey {
            id: "c1".to_string(),
            catalog: "shop".to_string(),
            schema: String::new(),
        }
    }

    #[test]
    fn the_cache_keeps_names_kinds_and_column_types() {
        let cache = cache_from_tree(key(), 7, &tree());
        assert_eq!(cache.version, 7);
        assert_eq!(cache.key.catalog, "shop");
        assert_eq!(cache.objects.len(), 2);
        assert_eq!(cache.objects[0].kind, SchemaObjectKind::Table);
        assert_eq!(cache.objects[1].kind, SchemaObjectKind::View);
        assert_eq!(
            cache.objects[0].columns,
            vec![
                CachedColumn {
                    name: "id".to_string(),
                    data_type: "INTEGER".to_string(),
                },
                CachedColumn {
                    name: "email".to_string(),
                    data_type: "TEXT".to_string(),
                },
            ]
        );
    }

    #[test]
    fn a_real_connection_fills_the_slot_through_the_get_schema_command() {
        let dir = std::env::temp_dir().join(format!("kestrel-lsp-schema-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let path = dir.join("kestrel-lsp.db");
        let _ = std::fs::remove_file(&path);
        let seed = rusqlite::Connection::open(&path).expect("open seed database");
        seed.execute_batch("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT);")
            .expect("seed database");
        drop(seed);

        let entry = ConnectionEntry {
            id: "lsp-schema-test".to_string(),
            name: "lsp schema test".to_string(),
            engine: EngineKind::Sqlite,
            host: String::new(),
            port: None,
            username: None,
            password: None,
            database: None,
            path: Some(path.display().to_string()),
        };
        let key = ConnectionKey {
            id: entry.id.clone(),
            catalog: path.display().to_string(),
            schema: String::new(),
        };
        let state = LspState::new();
        let version = state
            .set_active_connection(ActiveConnection {
                key: key.clone(),
                engine: EngineKind::Sqlite,
            })
            .expect("binding a connection starts a version");

        tauri::async_runtime::block_on(refresh_schema(&state, key, version, entry));

        let snapshot = state.schema_snapshot();
        assert!(!snapshot.loading);
        let cache = snapshot.cache.expect("schema loaded");
        assert_eq!(cache.version, version);
        assert_eq!(cache.objects.len(), 1);
        assert_eq!(cache.objects[0].name, "items");
        assert_eq!(cache.objects[0].columns[0].name, "id");
    }
}
