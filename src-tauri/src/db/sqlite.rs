//! SQLite connector — `rusqlite@0.40` with the `bundled` feature (no system
//! library dependency, deterministic SQLite version across machines).
//!
//! See `docs/adr-002-connectors.md` for the crate decision.
//!
//! Multi-row deletes are one `BEGIN IMMEDIATE` transaction (the atomic-delete
//! rule in `write.rs`): the write lock is taken when the transaction starts and
//! held until the commit, so another writer cannot interleave between the
//! uniqueness check and the delete it guards.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, types::ValueRef};

use super::connector::{
    Cell, Connector, ConnectorError, ConnectorMetadata, QueryResult, QueryWindow, SqlDialect,
    TablePage, TablePageRequest, bounded_table_offset, table_filter_clause, table_order_clause,
    table_page_from_query, validate_table_page_request,
};
use super::schema::{
    SchemaColumn, SchemaForeignKey, SchemaIndex, SchemaObject, SchemaObjectKind, SchemaTree,
};
use super::write::{
    BindValue, DeleteRowsRequest, InsertRowRequest, UpdateRowRequest, WritePlan, WriteTarget,
    delete_all_or_nothing, plan_delete, plan_insert, plan_update, writable_target,
};

#[allow(clippy::type_complexity)]
type PragmaTableInfoRow = (i64, String, String, i64, Option<String>, i64);

/// Refuse a keyless anchor that names more than one row. Two rows with the
/// same values are indistinguishable in the grid, so a write anchored on them
/// would hit both.
fn require_unique_row(conn: &Connection, plan: &WritePlan) -> Result<(), ConnectorError> {
    let Some(check) = &plan.unique_row_check else {
        return Ok(());
    };
    let mut stmt = conn.prepare(&check.sql)?;
    let mut matches = stmt.query(rusqlite::params_from_iter(bound_values(&check.values)))?;
    let mut seen = 0;
    while matches.next()?.is_some() {
        seen += 1;
        if seen > 1 {
            break;
        }
    }
    if seen > 1 {
        return Err(ConnectorError::Other(
            "those column values match more than one row, so the write is not anchored \
             to a single row"
                .to_string(),
        ));
    }
    Ok(())
}

#[derive(Clone)]
struct TableMeta {
    primary_key: Vec<String>,
    columns: Vec<SchemaColumn>,
}

/// A live connection to a SQLite database file (or `:memory:`).
pub struct SqliteConnector {
    conn: Connection,
    path: PathBuf,
    table_meta: RefCell<HashMap<String, TableMeta>>,
}

impl SqliteConnector {
    pub fn connect(path: impl AsRef<Path>) -> Result<Self, ConnectorError> {
        let path = path.as_ref();
        let conn = Connection::open(path)?;
        // Per connection and off unless asked for, so a write that violates a
        // foreign key is refused by the engine instead of silently orphaning the
        // row that points at it. Whether that is enforced is the difference
        // between a DELETE the user can undo and one they cannot.
        conn.execute_batch("PRAGMA foreign_keys = ON")?;
        Ok(Self {
            conn,
            path: path.to_path_buf(),
            table_meta: RefCell::new(HashMap::new()),
        })
    }
}

impl Connector for SqliteConnector {
    fn engine_name(&self) -> &'static str {
        "sqlite"
    }

    fn metadata(&mut self) -> Result<ConnectorMetadata, ConnectorError> {
        let version: String = self
            .conn
            .query_row("SELECT sqlite_version()", [], |row| row.get(0))?;
        let object_count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
            [],
            |row| row.get(0),
        )?;
        Ok(ConnectorMetadata {
            engine: self.engine_name(),
            version: Some(version),
            database: Some(self.path.display().to_string()),
            object_count: object_count as usize,
        })
    }

    fn list_objects(&mut self) -> Result<Vec<String>, ConnectorError> {
        let mut stmt = self.conn.prepare(
            "SELECT name FROM sqlite_master \
             WHERE type = 'table' AND name NOT LIKE 'sqlite_%' \
             ORDER BY name",
        )?;
        let names = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(names)
    }

    fn execute_window(
        &mut self,
        query: &str,
        offset: u64,
        limit: u64,
    ) -> Result<QueryWindow, ConnectorError> {
        let mut stmt = self.conn.prepare(query)?;
        if stmt.column_count() == 0 {
            // DML/DDL: no result columns, only an affected-row count.
            let affected = stmt.execute([])?;
            self.table_meta.borrow_mut().clear();
            return Ok(QueryWindow {
                result: QueryResult {
                    columns: Vec::new(),
                    rows: Vec::new(),
                    affected_rows: affected as u64,
                },
                has_more: false,
            });
        }

        let columns: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
        let readonly = stmt.readonly();
        let end = offset.saturating_add(limit);
        let mut rows_iter = stmt.query([])?;
        let mut rows: Vec<Vec<Cell>> = Vec::new();
        let mut index = 0u64;
        let mut has_more = false;
        // rusqlite 0.40 `Rows` is a fallible *streaming* iterator: rows borrow
        // the statement, so we use a `while let` loop instead of `for`.
        while let Some(row) = rows_iter.next()? {
            if index >= offset && index < end {
                let mut cells = Vec::with_capacity(columns.len());
                for column in 0..columns.len() {
                    cells.push(cell_from_value_ref(row.get_ref(column)?));
                }
                rows.push(cells);
            } else if index >= end {
                has_more = true;
                if readonly {
                    break;
                }
            }
            index += 1;
        }

        Ok(QueryWindow {
            result: QueryResult {
                columns,
                rows,
                affected_rows: 0,
            },
            has_more,
        })
    }

    /// Count filtered rows, then execute one bounded page. Identifiers
    /// use SQLite's `"..."` escaping; the filter values remain bind parameters.
    fn table_page(&mut self, request: &TablePageRequest) -> Result<TablePage, ConnectorError> {
        let (limit, requested_offset) = validate_table_page_request(request)?;
        let dialect = SqlDialect::Sqlite;
        let table = dialect.quote(&request.table);
        let filter = table_filter_clause(
            dialect,
            &request.filters,
            &self.cached_columns(&request.table)?,
        )?;

        let count_query = format!("SELECT COUNT(*) FROM {table}{}", filter.where_clause);
        let count = self.conn.query_row(
            &count_query,
            rusqlite::params_from_iter(bound_values(&filter.values)),
            |row| row.get::<_, i64>(0),
        )?;
        let total_rows = u64::try_from(count).map_err(|_| {
            ConnectorError::Other("SQLite returned a negative row count".to_string())
        })?;
        let offset = bounded_table_offset(requested_offset, total_rows, limit);

        // Views do not expose reliable key metadata. Read the actual `SELECT
        // *` result metadata (rather than assuming schema metadata describes
        // every visible column), then build one shared order contract from
        // result positions. The contract ends with a `CAST("column" AS BLOB)`
        // term per result column, because a `NOCASE` (or otherwise
        // case-insensitive) column collation would otherwise treat visibly
        // different values as equal. Those terms quote the name SQLite itself
        // reported for the position, which is what makes a real column called
        // `foo:1` — next to SQLite's own `name:1` disambiguation labels —
        // keep its tie-break.
        let columns = self
            .execute_page_query(&format!("SELECT * FROM {table} LIMIT 0"), &[])?
            .columns;
        let primary_key = self.cached_primary_key(&request.table)?;
        let unique_keys: Vec<Vec<String>> = self
            .introspect_indexes(&request.table)?
            .into_iter()
            .filter(|index| index.unique)
            .map(|index| index.columns)
            .collect();

        let mut page_query = format!("SELECT * FROM {table}{}", filter.where_clause);
        page_query.push_str(&table_order_clause(
            dialect,
            &columns,
            &primary_key,
            &unique_keys,
            request.sort.as_ref(),
        )?);
        // `limit` and the validated/clamped `offset` are integers, never user
        // text, so interpolating them here is safe and keeps `execute` generic.
        page_query.push_str(&format!(" LIMIT {limit} OFFSET {offset}"));

        let result = self.execute_page_query(&page_query, &filter.values)?;
        Ok(table_page_from_query(result, total_rows, offset, limit))
    }

    /// Schema tree via PRAGMA introspection — see `docs/adr-004-schema-introspection.md` §SQLite.
    /// `sqlite_master` yields tables AND views (ordered); each object is then
    /// introspected with `table_info` (columns + PK), `foreign_key_list` and
    /// `index_list`/`index_info`.
    fn schema(&mut self) -> Result<SchemaTree, ConnectorError> {
        self.table_meta.borrow_mut().clear();
        let objects = self.introspect_objects()?;
        Ok(SchemaTree {
            database: self.path.display().to_string(),
            objects,
        })
    }

    fn insert_row(&mut self, request: &InsertRowRequest) -> Result<u64, ConnectorError> {
        let target = self.writable_target(&request.table)?;
        let plan = plan_insert(SqlDialect::Sqlite, &request.table, &target, &request.values)?;
        self.run_write(&plan)
    }

    fn update_row(&mut self, request: &UpdateRowRequest) -> Result<u64, ConnectorError> {
        let target = self.writable_target(&request.table)?;
        let plan = plan_update(SqlDialect::Sqlite, &request.table, &target, request)?;
        require_unique_row(&self.conn, &plan)?;
        self.run_write(&plan)
    }

    fn delete_rows(&mut self, request: &DeleteRowsRequest) -> Result<u64, ConnectorError> {
        let target = self.writable_target(&request.table)?;
        if request.anchors.is_empty() {
            return Err(ConnectorError::Other(
                "no row was named for deletion".to_string(),
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut affected = 0;
        for anchor in &request.anchors {
            let plan = plan_delete(SqlDialect::Sqlite, &request.table, &target, anchor)
                .map_err(delete_all_or_nothing)?;
            require_unique_row(&tx, &plan).map_err(delete_all_or_nothing)?;
            affected += tx
                .execute(
                    &plan.sql,
                    rusqlite::params_from_iter(bound_values(&plan.values)),
                )
                .map_err(ConnectorError::from)
                .map_err(delete_all_or_nothing)? as u64;
        }
        tx.commit()
            .map_err(ConnectorError::from)
            .map_err(delete_all_or_nothing)?;
        Ok(affected)
    }
}

impl SqliteConnector {
    fn load_table_meta(&self, table: &str) -> Result<TableMeta, ConnectorError> {
        let pragma_info = self.pragmatable_info(table)?;
        let primary_key: Vec<String> = {
            let mut pk_list: Vec<(i64, String)> = pragma_info
                .iter()
                .filter(|(_, _, _, _, _, pk)| *pk > 0)
                .map(|(_, _, name, _, _, pk)| (*pk, name.clone()))
                .collect();
            pk_list.sort_by_key(|(pk, _)| *pk);
            pk_list.into_iter().map(|(_, name)| name).collect()
        };
        let mut columns: Vec<SchemaColumn> = pragma_info
            .into_iter()
            .map(|(_, data_type, name, notnull, _, _)| SchemaColumn {
                binary: crate::db::type_family::is_opaque_type(&data_type),
                name,
                data_type,
                nullable: notnull == 0,
            })
            .collect();
        for column in &mut columns {
            if primary_key.contains(&column.name) {
                column.nullable = false;
            }
        }
        Ok(TableMeta {
            primary_key,
            columns,
        })
    }

    fn cached_columns(&self, table: &str) -> Result<Vec<SchemaColumn>, ConnectorError> {
        if let Some(meta) = self.table_meta.borrow().get(table) {
            return Ok(meta.columns.clone());
        }
        let meta = self.load_table_meta(table)?;
        let cols = meta.columns.clone();
        self.table_meta.borrow_mut().insert(table.to_string(), meta);
        Ok(cols)
    }

    fn cached_primary_key(&self, table: &str) -> Result<Vec<String>, ConnectorError> {
        if let Some(meta) = self.table_meta.borrow().get(table) {
            return Ok(meta.primary_key.clone());
        }
        let meta = self.load_table_meta(table)?;
        let pk = meta.primary_key.clone();
        self.table_meta.borrow_mut().insert(table.to_string(), meta);
        Ok(pk)
    }

    /// Resolve what a write may target. A view never gets this far: the caller is
    /// refused before any statement is built.
    fn writable_target(&self, table: &str) -> Result<WriteTarget, ConnectorError> {
        let kind = self.object_kind(table)?;
        let columns = self.cached_columns(table)?;
        let primary_key = self.cached_primary_key(table)?;
        writable_target(table, kind, columns, primary_key)
    }

    /// `sqlite_master.type` for one name. The name is bound, not interpolated.
    fn object_kind(&self, table: &str) -> Result<Option<SchemaObjectKind>, ConnectorError> {
        // `optional` rather than a bare `query_row`: a name that is not in the
        // catalog is an answer ("no such object"), not a driver error.
        let kind: Option<String> = self
            .conn
            .query_row(
                "SELECT type FROM sqlite_master WHERE name = ?1",
                [table],
                |row| row.get(0),
            )
            .optional()?;
        Ok(match kind.as_deref() {
            Some("table") => Some(SchemaObjectKind::Table),
            Some("view") => Some(SchemaObjectKind::View),
            _ => None,
        })
    }

    /// Bind and run one planned write, propagating the engine's own message.
    fn run_write(&self, plan: &WritePlan) -> Result<u64, ConnectorError> {
        let affected = self.conn.execute(
            &plan.sql,
            rusqlite::params_from_iter(bound_values(&plan.values)),
        )?;
        Ok(affected as u64)
    }

    /// Execute one table-grid SELECT with the values it binds, in placeholder
    /// order (empty when the page is unfiltered). Only the requested page is
    /// materialized in memory.
    fn execute_page_query(
        &self,
        query: &str,
        binds: &[BindValue],
    ) -> Result<QueryResult, ConnectorError> {
        let mut stmt = self.conn.prepare(query)?;
        let columns: Vec<String> = stmt
            .column_names()
            .iter()
            .map(|name| name.to_string())
            .collect();
        let mut rows_iter = stmt.query(rusqlite::params_from_iter(bound_values(binds)))?;
        let mut rows = Vec::new();
        while let Some(row) = rows_iter.next()? {
            let mut cells = Vec::with_capacity(columns.len());
            for index in 0..columns.len() {
                cells.push(cell_from_value_ref(row.get_ref(index)?));
            }
            rows.push(cells);
        }
        Ok(QueryResult {
            columns,
            rows,
            affected_rows: 0,
        })
    }

    /// All tables/views plus their per-object detail.
    fn introspect_objects(&self) -> Result<Vec<SchemaObject>, ConnectorError> {
        let names: Vec<(String, String)> = {
            let mut stmt = self.conn.prepare(
                "SELECT name, type FROM sqlite_master \
                 WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' \
                 ORDER BY name",
            )?;
            stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<_>>()?
        };

        let mut objects = Vec::with_capacity(names.len());
        for (name, obj_type) in names {
            let pragma_info = self.pragmatable_info(&name)?;
            let primary_key: Vec<String> = {
                let mut pk_list: Vec<(i64, String)> = pragma_info
                    .iter()
                    .filter(|(_, _, _, _, _, pk)| *pk > 0)
                    .map(|(_, _, name, _, _, pk)| (*pk, name.clone()))
                    .collect();
                pk_list.sort_by_key(|(pk, _)| *pk);
                pk_list.into_iter().map(|(_, name)| name).collect()
            };
            let mut columns: Vec<SchemaColumn> = pragma_info
                .iter()
                .map(|(_, data_type, name, notnull, _, _)| SchemaColumn {
                    binary: crate::db::type_family::is_opaque_type(data_type),
                    name: name.clone(),
                    data_type: data_type.clone(),
                    nullable: *notnull == 0,
                })
                .collect();
            // PRAGMA reports notnull=0 for INTEGER PRIMARY KEY columns, but a
            // PK member can never be NULL (rowid alias / PK enforcement) —
            // mark them non-nullable so the tree matches what MySQL reports
            // for PK columns (IS_NULLABLE='NO').
            for column in &mut columns {
                if primary_key.contains(&column.name) {
                    column.nullable = false;
                }
            }
            self.table_meta.borrow_mut().insert(
                name.clone(),
                TableMeta {
                    primary_key: primary_key.clone(),
                    columns: columns.clone(),
                },
            );
            objects.push(SchemaObject {
                name: name.clone(),
                kind: if obj_type == "view" {
                    SchemaObjectKind::View
                } else {
                    SchemaObjectKind::Table
                },
                columns,
                primary_key: primary_key.clone(),
                foreign_keys: self.introspect_foreign_keys_cached(&name, &primary_key)?,
                indexes: self.introspect_indexes(&name)?,
            });
        }
        Ok(objects)
    }

    /// Cached PRAGMA table_info result (cid, data_type, name, notnull, dflt_value, pk)
    fn pragmatable_info(&self, table: &str) -> Result<Vec<PragmaTableInfoRow>, ConnectorError> {
        let mut stmt = self
            .conn
            .prepare(&format!("PRAGMA table_info({})", quoted(table)))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, i64>(5)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// `PRAGMA table_info`: name, type, notnull (nullable = not notnull).
    #[allow(dead_code)]
    fn introspect_columns(&self, table: &str) -> Result<Vec<SchemaColumn>, ConnectorError> {
        let pragma_info = self.pragmatable_info(table)?;
        Ok(pragma_info
            .into_iter()
            .map(|(_, data_type, name, notnull, _, _)| SchemaColumn {
                binary: crate::db::type_family::is_opaque_type(&data_type),
                name,
                data_type,
                nullable: notnull == 0,
            })
            .collect())
    }

    /// Primary-key columns from `PRAGMA table_info`'s `pk` ordinal (column 5);
    /// ordinals > 0 mark PK members, and their value is the 1-based position
    /// inside the key (composite PKs are therefore ordered naturally).
    fn introspect_primary_key(&self, table: &str) -> Result<Vec<String>, ConnectorError> {
        let pragma_info = self.pragmatable_info(table)?;
        let mut pk: Vec<(i64, String)> = pragma_info
            .into_iter()
            .filter(|(_, _, _, _, _, ordinal)| *ordinal > 0)
            .map(|(_, _, name, _, _, ordinal)| (ordinal, name))
            .collect();
        pk.sort_by_key(|(ordinal, _)| *ordinal);
        Ok(pk.into_iter().map(|(_, name)| name).collect())
    }

    /// `PRAGMA foreign_key_list`: id (constraint group), table, from, to.
    /// SQLite FKs are unnamed, so `name` stays `None`; a missing `to` column
    /// (implicit reference) resolves to the referenced table's primary key.
    #[allow(dead_code)]
    fn introspect_foreign_keys(
        &self,
        table: &str,
    ) -> Result<Vec<SchemaForeignKey>, ConnectorError> {
        self.introspect_foreign_keys_cached(table, &self.introspect_primary_key(table)?)
    }

    fn introspect_foreign_keys_cached(
        &self,
        table: &str,
        _own_pk: &[String],
    ) -> Result<Vec<SchemaForeignKey>, ConnectorError> {
        let mut stmt = self
            .conn
            .prepare(&format!("PRAGMA foreign_key_list({})", quoted(table)))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        // Sort by (id, seq) so composite constraints keep their pair order.
        let mut rows = rows;
        rows.sort_by_key(|(id, seq, _, _, _)| (*id, *seq));

        let mut foreign_keys = Vec::with_capacity(rows.len());
        for (_, _, referenced_table, column, referenced_column) in rows {
            let referenced_column = match referenced_column {
                Some(column) => column,
                None => self
                    .introspect_primary_key(&referenced_table)?
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| "?".to_string()),
            };
            foreign_keys.push(SchemaForeignKey {
                name: None,
                column,
                referenced_table,
                referenced_column,
            });
        }
        Ok(foreign_keys)
    }

    /// `PRAGMA index_list` + `index_info`: user indexes only (`origin` 'u' =
    /// UNIQUE constraint, 'c' = CREATE INDEX — the 'pk' auto-index is skipped,
    /// the PK is exposed separately).
    fn introspect_indexes(&self, table: &str) -> Result<Vec<SchemaIndex>, ConnectorError> {
        let indexes: Vec<(String, i64, String)> = {
            let mut stmt = self
                .conn
                .prepare(&format!("PRAGMA index_list({})", quoted(table)))?;
            stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?
        };

        let mut out = Vec::new();
        for (name, unique, origin) in indexes {
            if origin == "pk" {
                continue;
            }
            let columns = self.introspect_index_columns(&name)?;
            out.push(SchemaIndex {
                name,
                columns,
                unique: unique != 0,
            });
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    /// Column names of one index (`PRAGMA index_info`); expression indexes
    /// report no column name and are shown as "(expression)".
    fn introspect_index_columns(&self, index: &str) -> Result<Vec<String>, ConnectorError> {
        let mut stmt = self
            .conn
            .prepare(&format!("PRAGMA index_info({})", quoted(index)))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, Option<String>>(2))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .map(|name| name.unwrap_or_else(|| "(expression)".to_string()))
            .collect())
    }
}

/// Quote a schema-object name for use in a PRAGMA target position
/// (`PRAGMA table_info("name")`). PRAGMA targets are identifiers, not bind
/// parameters; the names come from `sqlite_master` itself, but quoting keeps
/// the SQL syntactically valid for embedded quotes.
fn quoted(name: &str) -> String {
    SqlDialect::Sqlite.quote(name)
}

/// Bind values in the order the statement's `?` placeholders expect them.
fn bound_values(values: &[BindValue]) -> Vec<rusqlite::types::Value> {
    values
        .iter()
        .map(|value| match value {
            BindValue::Null => rusqlite::types::Value::Null,
            BindValue::Integer(value) => rusqlite::types::Value::Integer(*value),
            BindValue::Real(value) => rusqlite::types::Value::Real(*value),
            BindValue::Text(value) => rusqlite::types::Value::Text(value.clone()),
        })
        .collect()
}

fn cell_from_value_ref(value: ValueRef<'_>) -> Cell {
    match value {
        ValueRef::Null => Cell::Null,
        ValueRef::Integer(i) => Cell::Integer(i),
        ValueRef::Real(f) => Cell::Real(f),
        ValueRef::Text(bytes) => Cell::Text(String::from_utf8_lossy(bytes).into_owned()),
        ValueRef::Blob(bytes) => Cell::Blob(bytes.to_vec()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Creates a throwaway DB file with a small schema, then exercises the
    /// connector through the `dyn Connector` trait path.
    #[test]
    fn connects_and_lists_tables_via_trait() {
        let dir = std::env::temp_dir().join(format!("kestrel-sqlite-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let db_path = dir.join("spike.db");
        let _ = std::fs::remove_file(&db_path);

        // Seed the schema directly so the test does not depend on the connector.
        {
            let seeded = Connection::open(&db_path).expect("open seed connection");
            seeded
                .execute_batch(
                    "CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
                     CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INTEGER NOT NULL);
                     CREATE VIEW active_customers AS SELECT id, name FROM customers;",
                )
                .expect("create schema");
            seeded
                .execute("INSERT INTO customers (name) VALUES ('Ada'), ('Grace')", [])
                .expect("insert rows");
        }

        let mut connector = SqliteConnector::connect(&db_path).expect("connect");
        let connector: &mut dyn Connector = &mut connector;

        let tables = connector.list_objects().expect("list tables");
        // sqlite_% internal tables and views are excluded on purpose.
        assert_eq!(tables, vec!["customers", "orders"]);

        let meta = connector.metadata().expect("metadata");
        assert_eq!(meta.engine, "sqlite");
        assert!(meta.version.is_some());
        assert_eq!(meta.object_count, 2);

        let result = connector
            .execute("SELECT id, name FROM customers ORDER BY id")
            .expect("select");
        assert_eq!(result.columns, vec!["id", "name"]);
        assert_eq!(result.rows.len(), 2);
        assert_eq!(
            result.rows[0],
            vec![Cell::Integer(1), Cell::Text("Ada".to_string())]
        );
        assert_eq!(
            result.rows[1],
            vec![Cell::Integer(2), Cell::Text("Grace".to_string())]
        );

        let updated = connector
            .execute("UPDATE customers SET name = 'A.' WHERE id = 1")
            .expect("update");
        assert_eq!(updated.affected_rows, 1);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn memory_database_round_trip() {
        let mut connector = SqliteConnector::connect(":memory:").expect("connect memory");
        connector
            .execute("CREATE TABLE t (n INTEGER)")
            .expect("create table");
        connector
            .execute("INSERT INTO t (n) VALUES (10), (20)")
            .expect("insert");
        let objects = connector.list_objects().expect("list objects");
        assert_eq!(objects, vec!["t"]);
        let result = connector
            .execute("SELECT n FROM t ORDER BY n")
            .expect("select");
        assert_eq!(result.rows.len(), 2);
        assert_eq!(result.rows[0], vec![Cell::Integer(10)]);
    }

    /// The schema tree exposes tables AND views with columns (name/type/nullable),
    /// primary keys, foreign keys and indexes.
    #[test]
    fn schema_introspection_lists_tables_views_columns_pk_fk_indexes() {
        let conn = Connection::open_in_memory().expect("open memory");
        conn.execute_batch(
            "CREATE TABLE customers (
                 id INTEGER PRIMARY KEY,
                 name TEXT NOT NULL,
                 email TEXT
             );
             CREATE TABLE orders (
                 id INTEGER PRIMARY KEY,
                 customer_id INTEGER NOT NULL,
                 status TEXT DEFAULT 'new',
                 FOREIGN KEY (customer_id) REFERENCES customers (id)
             );
             CREATE UNIQUE INDEX idx_customers_email ON customers (email);
             CREATE INDEX idx_orders_status ON orders (status);
             CREATE VIEW active_customers AS SELECT id, name FROM customers;",
        )
        .expect("create schema");
        let mut connector = SqliteConnector {
            conn,
            path: ":memory:".into(),
            table_meta: RefCell::new(HashMap::new()),
        };

        let tree = connector.schema().expect("introspect");
        assert_eq!(tree.database, ":memory:");
        let names: Vec<&str> = tree.objects.iter().map(|o| o.name.as_str()).collect();
        // Tables and views, sorted; sqlite_% internals excluded.
        assert_eq!(names, vec!["active_customers", "customers", "orders"]);

        let customers = &tree.objects[1];
        assert_eq!(customers.kind, SchemaObjectKind::Table);
        assert_eq!(
            customers.columns,
            vec![
                SchemaColumn {
                    name: "id".to_string(),
                    data_type: "INTEGER".to_string(),
                    nullable: false,
                    binary: false,
                },
                SchemaColumn {
                    name: "name".to_string(),
                    data_type: "TEXT".to_string(),
                    nullable: false,
                    binary: false,
                },
                SchemaColumn {
                    name: "email".to_string(),
                    data_type: "TEXT".to_string(),
                    nullable: true,
                    binary: false,
                },
            ]
        );
        assert_eq!(customers.primary_key, vec!["id"]);
        assert!(customers.foreign_keys.is_empty());
        // UNIQUE constraint index (origin 'u') surfaces with unique=true;
        // the integer-PK auto-index (origin 'pk') is excluded.
        assert_eq!(customers.indexes.len(), 1);
        assert_eq!(customers.indexes[0].name, "idx_customers_email");
        assert_eq!(customers.indexes[0].columns, vec!["email"]);
        assert!(customers.indexes[0].unique);

        let orders = &tree.objects[2];
        assert_eq!(orders.primary_key, vec!["id"]);
        // SQLite FKs are unnamed: name=None, pair resolved via PRAGMA.
        assert_eq!(
            orders.foreign_keys,
            vec![SchemaForeignKey {
                name: None,
                column: "customer_id".to_string(),
                referenced_table: "customers".to_string(),
                referenced_column: "id".to_string(),
            }]
        );
        assert_eq!(orders.indexes.len(), 1);
        assert_eq!(orders.indexes[0].name, "idx_orders_status");
        assert!(!orders.indexes[0].unique);

        // Views keep their columns; no PK/FKs/indexes.
        let view = &tree.objects[0];
        assert_eq!(view.kind, SchemaObjectKind::View);
        assert_eq!(view.columns.len(), 2);
        assert_eq!(view.columns[0].name, "id");
        assert!(view.primary_key.is_empty());
        assert!(view.foreign_keys.is_empty());
        assert!(view.indexes.is_empty());
    }

    /// Composite primary keys and FKs with an implicit referenced column
    /// (no `REFERENCES t (col)` target) stay readable.
    #[test]
    fn schema_introspection_composite_pk_and_implicit_fk_target() {
        let conn = Connection::open_in_memory().expect("open memory");
        conn.execute_batch(
            "CREATE TABLE memberships (
                 user_id INTEGER NOT NULL,
                 team_id INTEGER NOT NULL,
                 role TEXT,
                 PRIMARY KEY (user_id, team_id)
             );
             CREATE TABLE payers (
                 id INTEGER PRIMARY KEY,
                 membership_user INTEGER NOT NULL,
                 membership_team INTEGER NOT NULL,
                 FOREIGN KEY (membership_user, membership_team)
                     REFERENCES memberships (user_id, team_id)
             );
             CREATE TABLE notes (
                 id INTEGER PRIMARY KEY,
                 owner_id INTEGER NOT NULL REFERENCES payers
             );",
        )
        .expect("create schema");
        let mut connector = SqliteConnector {
            conn,
            path: ":memory:".into(),
            table_meta: RefCell::new(HashMap::new()),
        };

        let tree = connector.schema().expect("introspect");
        let memberships = tree
            .objects
            .iter()
            .find(|o| o.name == "memberships")
            .expect("memberships");
        assert_eq!(memberships.primary_key, vec!["user_id", "team_id"]);

        let payers = tree
            .objects
            .iter()
            .find(|o| o.name == "payers")
            .expect("payers");
        // Composite FK: one entry per column pair, in declared order.
        assert_eq!(
            payers.foreign_keys,
            vec![
                SchemaForeignKey {
                    name: None,
                    column: "membership_user".to_string(),
                    referenced_table: "memberships".to_string(),
                    referenced_column: "user_id".to_string(),
                },
                SchemaForeignKey {
                    name: None,
                    column: "membership_team".to_string(),
                    referenced_table: "memberships".to_string(),
                    referenced_column: "team_id".to_string(),
                },
            ]
        );

        // Implicit target: `REFERENCES payers` resolves to payers's PK (id).
        let notes = tree
            .objects
            .iter()
            .find(|o| o.name == "notes")
            .expect("notes");
        assert_eq!(
            notes.foreign_keys,
            vec![SchemaForeignKey {
                name: None,
                column: "owner_id".to_string(),
                referenced_table: "payers".to_string(),
                referenced_column: "id".to_string(),
            }]
        );
    }
}
