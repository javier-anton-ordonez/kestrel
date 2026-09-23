//! SQLite connector — `rusqlite@0.40` with the `bundled` feature (no system
//! library dependency, deterministic SQLite version across machines).
//!
//! See `docs/adr-002-connectors.md` for the crate decision.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, types::ValueRef};

use super::connector::{Cell, Connector, ConnectorError, ConnectorMetadata, QueryResult};

/// A live connection to a SQLite database file (or `:memory:`).
pub struct SqliteConnector {
    conn: Connection,
    path: PathBuf,
}

impl SqliteConnector {
    pub fn connect(path: impl AsRef<Path>) -> Result<Self, ConnectorError> {
        let path = path.as_ref();
        let conn = Connection::open(path)?;
        Ok(Self {
            conn,
            path: path.to_path_buf(),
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

    fn execute(&mut self, query: &str) -> Result<QueryResult, ConnectorError> {
        let mut stmt = self.conn.prepare(query)?;
        if stmt.column_count() == 0 {
            // DML/DDL: no result columns, only an affected-row count.
            let affected = stmt.execute([])?;
            return Ok(QueryResult {
                columns: Vec::new(),
                rows: Vec::new(),
                affected_rows: affected as u64,
            });
        }

        let columns: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
        let mut rows_iter = stmt.query([])?;
        let mut rows: Vec<Vec<Cell>> = Vec::new();
        // rusqlite 0.40 `Rows` is a fallible *streaming* iterator: rows borrow
        // the statement, so we use a `while let` loop instead of `for`.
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
}
