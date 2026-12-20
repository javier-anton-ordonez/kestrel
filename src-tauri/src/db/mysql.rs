//! MySQL / MariaDB connector — sync `mysql@28`.
//!
//! See `docs/adr-002-connectors.md` for the crate decision (sync `mysql` over
//! `mysql_async`: v1 is blocking by design; the tokio-based client adds a
//! runtime dependency we do not need yet).
//!
//! Multi-row deletes are one transaction (the atomic-delete rule in
//! `write.rs`): the engine rolls the whole request back on the first refused
//! row, and the check that a keyless anchor names one row runs inside that
//! same transaction — as a locking read (`FOR UPDATE`), so a concurrent INSERT
//! of a second matching row cannot slip between the check and the delete. The
//! driver refuses transaction-control statements through the prepared-statement
//! protocol (ERROR 1295), so `START TRANSACTION` and `COMMIT` go through
//! `query_drop` — the text protocol — while every write stays a prepared
//! statement.

use std::cell::RefCell;
use std::collections::HashMap;

use mysql::consts::CapabilityFlags;
use mysql::params;
use mysql::prelude::*;
use mysql::{Conn, OptsBuilder, Value};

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

#[derive(Clone)]
struct TableMeta {
    primary_key: Vec<String>,
    columns: Vec<SchemaColumn>,
}

/// Refuse a keyless anchor that names more than one row.
///
/// The proof runs as a locking read (`FOR UPDATE`), so inside the delete's
/// transaction it holds the record and gap locks that stop a concurrent INSERT
/// from adding a second matching row before the write — the read a consistent
/// snapshot would give could not see that insert, and "unique" would stop
/// meaning "one row".
fn require_unique_row(conn: &mut Conn, plan: &WritePlan) -> Result<(), ConnectorError> {
    let Some(check) = &plan.unique_row_check else {
        return Ok(());
    };
    let sql = format!("{} FOR UPDATE", check.sql);
    let rows: Vec<u8> = conn.exec(sql.as_str(), bound_values(&check.values))?;
    if rows.len() > 1 {
        return Err(ConnectorError::Other(
            "those column values match more than one row, so the write is not anchored \
             to a single row"
                .to_string(),
        ));
    }
    Ok(())
}

/// A live MySQL/MariaDB connection to one database/schema.
pub struct MySqlConnector {
    conn: Conn,
    database: String,
    table_meta: RefCell<HashMap<String, TableMeta>>,
}

impl MySqlConnector {
    /// Execute one table-grid SELECT with the values it binds, in placeholder
    /// order. They are sent through the prepared-statement binary protocol and
    /// never interpolated.
    fn execute_page_query(
        &mut self,
        query: &str,
        binds: &[BindValue],
    ) -> Result<QueryResult, ConnectorError> {
        let mut result = self.conn.exec_iter(query, bound_values(binds))?;
        let Some(result_set) = result.iter() else {
            return Ok(QueryResult::default());
        };
        let columns: Vec<String> = result_set
            .columns()
            .as_ref()
            .iter()
            .map(|column| column.name_str().into_owned())
            .collect();
        let mut rows = Vec::new();
        for row in result_set {
            let row = row?;
            rows.push(
                (0..columns.len())
                    .map(|index| cell_from_value(row.as_ref(index).cloned().unwrap_or(Value::NULL)))
                    .collect(),
            );
        }
        Ok(QueryResult {
            columns,
            rows,
            affected_rows: 0,
        })
    }

    /// Opens a connection whose `UPDATE` reports **rows matched**, not rows
    /// **changed**. That is the contract every write path in this connector relies
    /// on, and `CLIENT_FOUND_ROWS` is what buys it: without the flag the server
    /// counts a row as affected only when the new value differs from the old, so
    /// writing `1.50` into a `DOUBLE` holding `1.5` saves correctly and still
    /// answers 0 — which the UI has to render as a failed write.
    ///
    /// Only `UPDATE` changes meaning: `INSERT` and `DELETE` were already
    /// matched-counted, and SQLite (which counts matched rows natively) is the
    /// reference behaviour this restores.
    pub fn connect(
        host: &str,
        port: u16,
        user: &str,
        password: &str,
        database: &str,
    ) -> Result<Self, ConnectorError> {
        let opts = OptsBuilder::new()
            .ip_or_hostname(Some(host))
            .tcp_port(port)
            .user(Some(user))
            .pass(Some(password))
            .db_name(Some(database))
            .additional_capabilities(CapabilityFlags::CLIENT_FOUND_ROWS);
        let conn = Conn::new(opts)?;
        Ok(Self {
            conn,
            database: database.to_string(),
            table_meta: RefCell::new(HashMap::new()),
        })
    }
}

impl Connector for MySqlConnector {
    fn engine_name(&self) -> &'static str {
        "mysql"
    }

    fn metadata(&mut self) -> Result<ConnectorMetadata, ConnectorError> {
        let version: Option<String> = self.conn.query_first("SELECT VERSION()")?;
        let object_count: Option<u64> = self.conn.query_first(
            "SELECT COUNT(*) FROM information_schema.TABLES \
             WHERE TABLE_SCHEMA = DATABASE()",
        )?;
        Ok(ConnectorMetadata {
            engine: self.engine_name(),
            version,
            database: Some(self.database.clone()),
            object_count: object_count.unwrap_or_default() as usize,
        })
    }

    fn list_objects(&mut self) -> Result<Vec<String>, ConnectorError> {
        let tables: Vec<String> = self.conn.query_map(
            "SELECT TABLE_NAME FROM information_schema.TABLES \
             WHERE TABLE_SCHEMA = DATABASE() \
             ORDER BY TABLE_NAME",
            |name: String| name,
        )?;
        Ok(tables)
    }

    fn execute_window(
        &mut self,
        query: &str,
        offset: u64,
        limit: u64,
    ) -> Result<QueryWindow, ConnectorError> {
        self.table_meta.borrow_mut().clear();
        let mut result = self.conn.query_iter(query)?;
        let mut columns: Vec<String> = Vec::new();
        let mut rows: Vec<Vec<Cell>> = Vec::new();
        let mut affected_rows = 0u64;
        let end = offset.saturating_add(limit);
        let mut has_more = false;

        // Iterate result sets: a statement can emit several (multi-statements,
        // stored procedures). The FIRST result set that carries columns becomes
        // the query result — its columns and rows are kept. Every set after
        // that is drained only for side effects (and, when it has no columns,
        // for the DML affected-rows count); multi-set fan-out is a later
        // concern.
        //
        // An ERR packet from a LATER statement of the batch arrives as a result
        // set with no columns whose row stream yields `Some(Err(..))` (the
        // crate holds it in its `Errored` state, surfaced through `next()`).
        // Such sets are therefore drained EXPLICITLY — never through
        // `ResultSet`'s `Drop`, whose `while self.next().is_some() {}` consumes
        // and discards that final `Some(Err)`, turning a failed batch into a
        // silent `Ok`. The affected count is read BEFORE the drain (while the
        // state is still the OK packet) so a later error cannot zero it.
        let mut first_set_taken = false;
        while let Some(result_set) = result.iter() {
            if result_set.columns().as_ref().is_empty() {
                let last_affected = result_set.affected_rows();
                for item in result_set {
                    item?;
                }
                affected_rows = last_affected;
                continue;
            }
            if first_set_taken {
                // Later column-bearing sets (e.g. `SELECT 1; SELECT 2`) are
                // consumed for side effects but never overwrite the columns
                // and rows captured from the first set.
                for row in result_set {
                    row?;
                }
                continue;
            }
            first_set_taken = true;
            columns = result_set
                .columns()
                .as_ref()
                .iter()
                .map(|c| c.name_str().into_owned())
                .collect();
            for (position, item) in result_set.into_iter().enumerate() {
                let index = position as u64;
                let row = item?;
                if index >= offset && index < end {
                    let mut cells = Vec::with_capacity(columns.len());
                    for column in 0..columns.len() {
                        cells.push(cell_from_value(
                            row.as_ref(column).cloned().unwrap_or(Value::NULL),
                        ));
                    }
                    rows.push(cells);
                } else if index >= end {
                    has_more = true;
                }
            }
        }

        Ok(QueryWindow {
            result: QueryResult {
                columns,
                rows,
                affected_rows,
            },
            has_more,
        })
    }

    /// Count filtered rows, then execute one bounded page. MySQL and
    /// MariaDB use backtick-quoted identifiers; the filter stays parameterized.
    fn table_page(&mut self, request: &TablePageRequest) -> Result<TablePage, ConnectorError> {
        let (limit, requested_offset) = validate_table_page_request(request)?;
        let dialect = SqlDialect::MySql;
        let table = dialect.quote(&request.table);
        let filter = table_filter_clause(
            dialect,
            &request.filters,
            &self.cached_columns(&request.table)?,
        )?;

        let count_query = format!("SELECT COUNT(*) FROM {table}{}", filter.where_clause);
        let count: u64 = self
            .conn
            .exec_first::<u64, _, _>(&count_query, bound_values(&filter.values))?
            .ok_or_else(|| ConnectorError::Other("COUNT(*) returned no row".to_string()))?;
        let offset = bounded_table_offset(requested_offset, count, limit);

        // A view normally has no primary/unique metadata. Read the actual
        // `SELECT *` result metadata (rather than assuming schema metadata
        // describes every visible column), then build the shared order contract
        // from result positions, so a view alias is never trusted as an
        // identifier. The contract ends with a `CAST(`column` AS BINARY)` term
        // per result column, because the default `utf8mb4_*_ci` collations
        // (PAD SPACE and case/accent-insensitive) would otherwise treat visibly
        // different values as equal. Those terms backtick-quote the name
        // MySQL/MariaDB itself reported, doubling any backtick inside it, which
        // keeps every legal name — with spaces, unicode, a reserved word or
        // expression text — resolvable and inert.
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
        // These two values are validated/clamped integers rather than text.
        page_query.push_str(&format!(" LIMIT {limit} OFFSET {offset}"));

        let result = self.execute_page_query(&page_query, &filter.values)?;
        Ok(table_page_from_query(result, count, offset, limit))
    }

    /// Schema tree via `information_schema` — see
    /// `docs/adr-004-schema-introspection.md` §MySQL/MariaDB. The schema name
    /// is bound as a parameter (it comes from the saved connection, so it is
    /// never interpolated into SQL).
    fn schema(&mut self) -> Result<SchemaTree, ConnectorError> {
        self.table_meta.borrow_mut().clear();
        let objects = self.introspect_objects()?;
        Ok(SchemaTree {
            database: self.database.clone(),
            objects,
        })
    }

    fn insert_row(&mut self, request: &InsertRowRequest) -> Result<u64, ConnectorError> {
        let target = self.writable_target(&request.table)?;
        let plan = plan_insert(SqlDialect::MySql, &request.table, &target, &request.values)?;
        self.run_write(&plan)
    }

    fn update_row(&mut self, request: &UpdateRowRequest) -> Result<u64, ConnectorError> {
        let target = self.writable_target(&request.table)?;
        let plan = plan_update(SqlDialect::MySql, &request.table, &target, request)?;
        require_unique_row(&mut self.conn, &plan)?;
        self.run_write(&plan)
    }

    fn delete_rows(&mut self, request: &DeleteRowsRequest) -> Result<u64, ConnectorError> {
        let target = self.writable_target(&request.table)?;
        if request.anchors.is_empty() {
            return Err(ConnectorError::Other(
                "no row was named for deletion".to_string(),
            ));
        }
        self.conn
            .query_drop("START TRANSACTION")
            .map_err(ConnectorError::from)
            .map_err(delete_all_or_nothing)?;
        let outcome: Result<u64, ConnectorError> = (|| {
            let mut affected = 0;
            for anchor in &request.anchors {
                let plan = plan_delete(SqlDialect::MySql, &request.table, &target, anchor)?;
                require_unique_row(&mut self.conn, &plan)?;
                affected += self.run_write(&plan)?;
            }
            Ok(affected)
        })();
        match outcome {
            Ok(affected) => {
                self.conn
                    .query_drop("COMMIT")
                    .map_err(ConnectorError::from)
                    .map_err(delete_all_or_nothing)?;
                Ok(affected)
            }
            Err(err) => {
                let _ = self.conn.query_drop("ROLLBACK");
                Err(delete_all_or_nothing(err))
            }
        }
    }
}

impl MySqlConnector {
    fn load_table_meta(&mut self, table: &str) -> Result<TableMeta, ConnectorError> {
        let columns = self.introspect_columns(table)?;
        let primary_key = self.introspect_primary_key(table)?;
        Ok(TableMeta {
            primary_key,
            columns,
        })
    }

    fn cached_primary_key(&mut self, table: &str) -> Result<Vec<String>, ConnectorError> {
        if let Some(meta) = self.table_meta.borrow().get(table) {
            return Ok(meta.primary_key.clone());
        }
        let meta = self.load_table_meta(table)?;
        let pk = meta.primary_key.clone();
        self.table_meta.borrow_mut().insert(table.to_string(), meta);
        Ok(pk)
    }

    fn cached_columns(&mut self, table: &str) -> Result<Vec<SchemaColumn>, ConnectorError> {
        if let Some(meta) = self.table_meta.borrow().get(table) {
            return Ok(meta.columns.clone());
        }
        let meta = self.load_table_meta(table)?;
        let cols = meta.columns.clone();
        self.table_meta.borrow_mut().insert(table.to_string(), meta);
        Ok(cols)
    }

    /// Resolve what a write may target. A view is refused before any statement is
    /// built, so the caller never gets an engine error for a read-only object.
    fn writable_target(&mut self, table: &str) -> Result<WriteTarget, ConnectorError> {
        let kind = self.object_kind(table)?;
        let columns = self.cached_columns(table)?;
        let primary_key = self.cached_primary_key(table)?;
        writable_target(table, kind, columns, primary_key)
    }

    /// `information_schema.TABLES.TABLE_TYPE` for one name, bound as a parameter.
    fn object_kind(&mut self, table: &str) -> Result<Option<SchemaObjectKind>, ConnectorError> {
        let table_type: Option<String> = self.conn.exec_first(
            "SELECT TABLE_TYPE FROM information_schema.TABLES \
             WHERE TABLE_SCHEMA = :schema AND TABLE_NAME = :table",
            params! { "schema" => self.database.as_str(), "table" => table },
        )?;
        Ok(match table_type.as_deref() {
            Some(value) if value.eq_ignore_ascii_case("VIEW") => Some(SchemaObjectKind::View),
            Some(_) => Some(SchemaObjectKind::Table),
            None => None,
        })
    }

    /// Bind and run one planned write, propagating the engine's own message.
    fn run_write(&mut self, plan: &WritePlan) -> Result<u64, ConnectorError> {
        // The OK packet is read into the result's metadata before it is returned,
        // so the affected count survives without iterating the empty result set.
        let result = self
            .conn
            .exec_iter(plan.sql.as_str(), bound_values(&plan.values))?;
        Ok(result.affected_rows())
    }

    /// All tables/views (of the connected schema) plus their per-object
    /// detail. `TABLE_TYPE` is 'BASE TABLE' or 'VIEW'.
    fn introspect_objects(&mut self) -> Result<Vec<SchemaObject>, ConnectorError> {
        let names: Vec<(String, String)> = self.conn.exec_map(
            "SELECT TABLE_NAME, TABLE_TYPE FROM information_schema.TABLES \
             WHERE TABLE_SCHEMA = :schema ORDER BY TABLE_NAME",
            params! { "schema" => self.database.as_str() },
            |row: (String, String)| row,
        )?;

        let mut objects = Vec::with_capacity(names.len());
        for (name, table_type) in names {
            let columns = self.introspect_columns(&name)?;
            let primary_key = self.introspect_primary_key(&name)?;
            self.table_meta.borrow_mut().insert(
                name.clone(),
                TableMeta {
                    primary_key: primary_key.clone(),
                    columns: columns.clone(),
                },
            );
            objects.push(SchemaObject {
                name: name.clone(),
                kind: if table_type.eq_ignore_ascii_case("VIEW") {
                    SchemaObjectKind::View
                } else {
                    SchemaObjectKind::Table
                },
                columns,
                primary_key: primary_key.clone(),
                foreign_keys: self.introspect_foreign_keys(&name)?,
                indexes: self.introspect_indexes(&name)?,
            });
        }
        Ok(objects)
    }

    /// `COLUMNS`: name, full type (`COLUMN_TYPE`, e.g. `varchar(255)`) and
    /// nullability, in ordinal position order.
    fn introspect_columns(&mut self, table: &str) -> Result<Vec<SchemaColumn>, ConnectorError> {
        let rows: Vec<(String, String, String)> = self.conn.exec_map(
            "SELECT COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE \
             FROM information_schema.COLUMNS \
             WHERE TABLE_SCHEMA = :schema AND TABLE_NAME = :table \
             ORDER BY ORDINAL_POSITION",
            params! { "schema" => self.database.as_str(), "table" => table },
            |row: (String, String, String)| row,
        )?;
        Ok(rows
            .into_iter()
            .map(|(name, data_type, is_nullable)| SchemaColumn {
                binary: crate::db::type_family::is_opaque_type(&data_type),
                name,
                data_type,
                nullable: is_nullable.eq_ignore_ascii_case("YES"),
            })
            .collect())
    }

    /// PK columns via `KEY_COLUMN_USAGE` (constraint 'PRIMARY'), in key order.
    fn introspect_primary_key(&mut self, table: &str) -> Result<Vec<String>, ConnectorError> {
        Ok(self.conn.exec_map(
            "SELECT COLUMN_NAME FROM information_schema.KEY_COLUMN_USAGE \
             WHERE TABLE_SCHEMA = :schema AND TABLE_NAME = :table AND CONSTRAINT_NAME = 'PRIMARY' \
             ORDER BY ORDINAL_POSITION",
            params! { "schema" => self.database.as_str(), "table" => table },
            |row: String| row,
        )?)
    }

    /// FKs via `KEY_COLUMN_USAGE` (rows with a referenced table). Each
    /// column pair keeps the constraint name; composite FKs surface as one
    /// entry per pair, sharing the name (see the ADR).
    fn introspect_foreign_keys(
        &mut self,
        table: &str,
    ) -> Result<Vec<SchemaForeignKey>, ConnectorError> {
        let rows: Vec<(String, String, String, Option<String>)> = self.conn.exec_map(
            "SELECT CONSTRAINT_NAME, COLUMN_NAME, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME \
             FROM information_schema.KEY_COLUMN_USAGE \
             WHERE TABLE_SCHEMA = :schema AND TABLE_NAME = :table AND REFERENCED_TABLE_NAME IS NOT NULL \
             ORDER BY CONSTRAINT_NAME, ORDINAL_POSITION",
            params! { "schema" => self.database.as_str(), "table" => table },
            |row: (String, String, String, Option<String>)| row,
        )?;
        Ok(rows
            .into_iter()
            .map(
                |(name, column, referenced_table, referenced_column)| SchemaForeignKey {
                    name: Some(name),
                    column,
                    referenced_table,
                    referenced_column: referenced_column.unwrap_or_else(|| "?".to_string()),
                },
            )
            .collect())
    }

    /// Indexes via `STATISTICS` (PRIMARY excluded — exposed separately).
    /// Rows come ordered by (INDEX_NAME, SEQ_IN_INDEX) and are grouped here
    /// so each index carries its column list. Functional index parts have no
    /// `COLUMN_NAME`; the same expression marker used by SQLite lets the grid
    /// safely fall back to the displayed columns.
    fn introspect_indexes(&mut self, table: &str) -> Result<Vec<SchemaIndex>, ConnectorError> {
        let rows: Vec<(String, i64, Option<String>)> = self.conn.exec_map(
            "SELECT INDEX_NAME, NON_UNIQUE, COLUMN_NAME \
             FROM information_schema.STATISTICS \
             WHERE TABLE_SCHEMA = :schema AND TABLE_NAME = :table AND INDEX_NAME <> 'PRIMARY' \
             ORDER BY INDEX_NAME, SEQ_IN_INDEX",
            params! { "schema" => self.database.as_str(), "table" => table },
            |row: (String, i64, Option<String>)| row,
        )?;

        let mut grouped: Vec<(String, bool, Vec<String>)> = Vec::new();
        for (name, non_unique, column) in rows {
            let column = column.unwrap_or_else(|| "(expression)".to_string());
            match grouped.last_mut() {
                Some((last_name, _, columns)) if *last_name == name => columns.push(column),
                _ => grouped.push((name, non_unique == 0, vec![column])),
            }
        }
        Ok(grouped
            .into_iter()
            .map(|(name, unique, columns)| SchemaIndex {
                name,
                columns,
                unique,
            })
            .collect())
    }
}

/// Bind values in the order the statement's `?` placeholders expect them.
///
/// `Value::Double` rather than the `Float` the column may declare: the binding
/// type is what the wire protocol sends, and a double carries every `f64` the
/// grid can have reported, `NaN` included.
fn bound_values(values: &[BindValue]) -> Vec<Value> {
    values
        .iter()
        .map(|value| match value {
            BindValue::Null => Value::NULL,
            BindValue::Integer(value) => Value::Int(*value),
            BindValue::Real(value) => Value::Double(*value),
            BindValue::Text(value) => Value::Bytes(value.clone().into_bytes()),
        })
        .collect()
}

fn cell_from_value(value: Value) -> Cell {
    match value {
        Value::NULL => Cell::Null,
        Value::Bytes(bytes) => match String::from_utf8(bytes) {
            Ok(text) => Cell::Text(text),
            Err(err) => Cell::Blob(err.into_bytes()),
        },
        Value::Int(i) => Cell::Integer(i),
        Value::UInt(u) => match i64::try_from(u) {
            Ok(i) => Cell::Integer(i),
            // u64 values beyond i64 range are kept as text to avoid lossy casts.
            Err(_) => Cell::Text(u.to_string()),
        },
        Value::Float(f) => Cell::Real(f64::from(f)),
        Value::Double(d) => Cell::Real(d),
        Value::Date(year, month, day, hour, minute, second, micros) => {
            let base = format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}");
            Cell::Text(if micros == 0 {
                base
            } else {
                format!("{base}.{micros:06}")
            })
        }
        Value::Time(negative, days, hours, minutes, seconds, micros) => {
            let sign = if negative { "-" } else { "" };
            let total_hours = u64::from(days) * 24 + u64::from(hours);
            let base = format!("{sign}{total_hours:02}:{minutes:02}:{seconds:02}");
            Cell::Text(if micros == 0 {
                base
            } else {
                format!("{base}.{micros:06}")
            })
        }
    }
}
