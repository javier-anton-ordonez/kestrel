//! MySQL / MariaDB connector — sync `mysql@28`.
//!
//! See `docs/adr-002-connectors.md` for the crate decision (sync `mysql` over
//! `mysql_async`: v1 is blocking by design; the tokio-based client adds a
//! runtime dependency we do not need yet).

use mysql::prelude::*;
use mysql::{Conn, OptsBuilder, Value};

use super::connector::{Cell, Connector, ConnectorError, ConnectorMetadata, QueryResult};

/// A live MySQL/MariaDB connection to one database/schema.
pub struct MySqlConnector {
    conn: Conn,
    database: String,
}

impl MySqlConnector {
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
            .db_name(Some(database));
        let conn = Conn::new(opts)?;
        Ok(Self {
            conn,
            database: database.to_string(),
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

    fn execute(&mut self, query: &str) -> Result<QueryResult, ConnectorError> {
        let mut result = self.conn.query_iter(query)?;
        let mut columns: Vec<String> = Vec::new();
        let mut rows: Vec<Vec<Cell>> = Vec::new();
        let mut affected_rows = 0u64;

        // Iterate result sets: a statement can emit several (multi-statements,
        // stored procedures). The FIRST result set that carries columns becomes
        // the query result — its columns and rows are kept. Every set after
        // that is drained only for side effects (and, when it has no columns,
        // for the DML affected-rows count); multi-set fan-out is a later
        // concern (KES-7).
        //
        // An ERR packet from a LATER statement of the batch arrives as a result
        // set with no columns whose row stream yields `Some(Err(..))` (the
        // crate holds it in its `Errored` state, surfaced through `next()`).
        // Such sets are therefore drained EXPLICITLY — never through
        // `ResultSet`'s `Drop`, whose `while self.next().is_some() {}` consumes
        // and discards that final `Some(Err)`, turning a failed batch into a
        // silent `Ok`. The affected count is read BEFORE the drain (while the
        // state is still the OK packet) so a later error cannot zero it
        // (KES-15).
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
            for row in result_set {
                let row = row?;
                let mut cells = Vec::with_capacity(columns.len());
                for index in 0..columns.len() {
                    cells.push(cell_from_value(
                        row.as_ref(index).cloned().unwrap_or(Value::NULL),
                    ));
                }
                rows.push(cells);
            }
        }

        Ok(QueryResult {
            columns,
            rows,
            affected_rows,
        })
    }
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
