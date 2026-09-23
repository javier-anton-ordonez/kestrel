//! Redis connector — sync `redis@1.7`.
//!
//! See `docs/adr-002-connectors.md` for the crate decision. Key listing uses
//! **SCAN** (cursor based) — never KEYS, which blocks the server.

use redis::{Client, Commands, Connection, Value as RedisValue};

use super::connector::{Cell, Connector, ConnectorError, ConnectorMetadata, QueryResult};

/// Spike cap for `list_objects`; the production key browser (KES-11) will
/// paginate with explicit cursors instead of collecting everything.
const MAX_KEYS_LISTED: usize = 100_000;

/// A live Redis connection to one logical database.
pub struct RedisConnector {
    conn: Connection,
    db_index: i64,
}

impl RedisConnector {
    pub fn connect(
        host: &str,
        port: u16,
        password: Option<&str>,
        db_index: i64,
    ) -> Result<Self, ConnectorError> {
        let url = build_url(host, port, password, db_index);
        let client = Client::open(url.as_str())?;
        let conn = client.get_connection()?;
        Ok(Self { conn, db_index })
    }
}

/// `redis://[password@]host:port/db_index`
///
/// Note: the password is interpolated raw; credentials with reserved URL
/// characters would need percent-encoding (KES-3 connection form will handle it).
fn build_url(host: &str, port: u16, password: Option<&str>, db_index: i64) -> String {
    let auth = password
        .filter(|p| !p.is_empty())
        .map(|p| format!("{p}@"))
        .unwrap_or_default();
    format!("redis://{auth}{host}:{port}/{db_index}")
}

impl Connector for RedisConnector {
    fn engine_name(&self) -> &'static str {
        "redis"
    }

    fn metadata(&mut self) -> Result<ConnectorMetadata, ConnectorError> {
        let key_count: u64 = redis::cmd("DBSIZE").query(&mut self.conn)?;
        let info: String = redis::cmd("INFO").arg("server").query(&mut self.conn)?;
        let version = info
            .lines()
            .find(|line| line.starts_with("redis_version:"))
            .map(|line| line.trim_start_matches("redis_version:").trim().to_string());
        Ok(ConnectorMetadata {
            engine: self.engine_name(),
            version,
            database: Some(self.db_index.to_string()),
            object_count: key_count as usize,
        })
    }

    fn list_objects(&mut self) -> Result<Vec<String>, ConnectorError> {
        // `scan_match("*")` issues SCAN under the hood (cursor-based, non-blocking).
        let iter = self.conn.scan_match::<&str, String>("*")?;
        let mut keys = Vec::new();
        for item in iter.take(MAX_KEYS_LISTED) {
            keys.push(item?);
        }
        Ok(keys)
    }

    fn execute(&mut self, command: &str) -> Result<QueryResult, ConnectorError> {
        // Minimal v1 parsing: whitespace-separated tokens. Quoted arguments are
        // not supported yet — the Redis CLI (KES-11) will bring a real parser.
        let mut tokens = command.split_whitespace();
        let name = tokens
            .next()
            .ok_or_else(|| ConnectorError::Other("empty Redis command".to_string()))?;
        let mut cmd = redis::Cmd::new();
        cmd.arg(name);
        for token in tokens {
            cmd.arg(token);
        }
        let reply: RedisValue = cmd.query(&mut self.conn)?;
        Ok(query_result_from_reply(reply))
    }
}

fn query_result_from_reply(reply: RedisValue) -> QueryResult {
    let single = |cell| QueryResult {
        columns: vec!["result".to_string()],
        rows: vec![vec![cell]],
        affected_rows: 0,
    };
    match reply {
        RedisValue::Nil => QueryResult::default(),
        RedisValue::Int(i) => single(Cell::Integer(i)),
        RedisValue::BulkString(bytes) => single(cell_from_value(RedisValue::BulkString(bytes))),
        RedisValue::SimpleString(text) => single(Cell::Text(text)),
        RedisValue::Okay => single(Cell::Text("OK".to_string())),
        RedisValue::Double(d) => single(Cell::Real(d)),
        RedisValue::Boolean(b) => single(Cell::Text(b.to_string())),
        RedisValue::BigNumber(big) => single(Cell::Text(big.to_string())),
        RedisValue::VerbatimString { text, .. } => single(Cell::Text(text)),
        // Nested structures: one row per element under a single "result" column.
        RedisValue::Array(items) | RedisValue::Set(items) => {
            let rows = items
                .into_iter()
                .map(|item| vec![cell_from_value(item)])
                .collect();
            QueryResult {
                columns: vec!["result".to_string()],
                rows,
                affected_rows: 0,
            }
        }
        RedisValue::Push { data, .. } => {
            let rows = data
                .into_iter()
                .map(|item| vec![cell_from_value(item)])
                .collect();
            QueryResult {
                columns: vec!["result".to_string()],
                rows,
                affected_rows: 0,
            }
        }
        // Key/value pairs (e.g. HGETALL) keep their structure as text for now.
        RedisValue::Map(pairs) => single(Cell::Text(format!("{pairs:?}"))),
        RedisValue::ServerError(err) => single(Cell::Text(err.to_string())),
        RedisValue::Attribute { data, .. } => query_result_from_reply(*data),
        // `Value` is #[non_exhaustive]; keep future RESP types displayable.
        other => single(Cell::Text(format!("{other:?}"))),
    }
}

fn cell_from_value(value: RedisValue) -> Cell {
    match value {
        RedisValue::Nil => Cell::Null,
        RedisValue::Int(i) => Cell::Integer(i),
        RedisValue::BulkString(bytes) => match String::from_utf8(bytes) {
            Ok(text) => Cell::Text(text),
            Err(err) => Cell::Blob(err.into_bytes()),
        },
        RedisValue::SimpleString(text) => Cell::Text(text),
        RedisValue::Okay => Cell::Text("OK".to_string()),
        RedisValue::Double(d) => Cell::Real(d),
        RedisValue::Boolean(b) => Cell::Text(b.to_string()),
        RedisValue::BigNumber(big) => Cell::Text(big.to_string()),
        RedisValue::VerbatimString { text, .. } => Cell::Text(text),
        RedisValue::Array(items) | RedisValue::Set(items) => Cell::Text(format!(
            "[{}]",
            items
                .into_iter()
                .map(|item| cell_from_value(item).display())
                .collect::<Vec<_>>()
                .join(", ")
        )),
        RedisValue::Push { data, .. } => Cell::Text(format!(
            "[{}]",
            data.into_iter()
                .map(|item| cell_from_value(item).display())
                .collect::<Vec<_>>()
                .join(", ")
        )),
        RedisValue::Map(pairs) => Cell::Text(format!("{pairs:?}")),
        RedisValue::ServerError(err) => Cell::Text(err.to_string()),
        RedisValue::Attribute { data, .. } => cell_from_value(*data),
        // `Value` is #[non_exhaustive]; keep future RESP types displayable.
        other => Cell::Text(format!("{other:?}")),
    }
}
