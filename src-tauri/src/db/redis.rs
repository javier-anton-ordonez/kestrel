//! Redis connector — sync `redis@1.7`.
//!
//! See `docs/adr-002-connectors.md` for the crate decision and
//! `docs/adr-011-redis-workspace.md` for the key browser and CLI contract. Key
//! listing uses **SCAN** (cursor based) — never KEYS, which blocks the server —
//! and is bounded to one page; the paginated browser lives in
//! [`super::redis_browser`].
//!
//! [`parse_command`] is the CLI's argument splitter: quotes group a token that
//! contains spaces and a backslash escapes the next character. It replaces the
//! `split_whitespace` the spike shipped with.

use redis::{Client, Connection, Value as RedisValue};

use super::connector::{
    Cell, Connector, ConnectorError, ConnectorMetadata, QueryResult, QueryWindow,
};
use super::redis_browser::REDIS_PAGE_DEFAULT;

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
        let conn = open_connection(host, port, password, db_index)?;
        Ok(Self { conn, db_index })
    }
}

/// Open a blocking connection to one logical database.
///
/// Shared with [`super::redis_browser`] so the browser and the trait path build
/// the URL the same way and support the same credentials.
pub(crate) fn open_connection(
    host: &str,
    port: u16,
    password: Option<&str>,
    db_index: i64,
) -> Result<Connection, ConnectorError> {
    let url = build_url(host, port, password, db_index);
    let client = Client::open(url.as_str())?;
    Ok(client.get_connection()?)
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

/// Split one Redis command line into its arguments.
///
/// The rules are the ones a person typing a command expects:
///
/// - unquoted whitespace separates arguments;
/// - `'…'` and `"…"` group an argument that contains spaces;
/// - a backslash escapes the next character outside quotes and inside `"…"`,
///   so `\ ` is a space and `\"` is a quote; inside `'…'` only `\'` is special,
///   because a single-quoted argument is meant to be literal;
/// - an empty line (or one holding only whitespace) is an error, because the
///   CLI must not send it;
/// - an unterminated quote or a dangling backslash is an error.
///
/// It is a pure function — no connection, no I/O — so the argument rules are
/// unit tested without a server.
pub fn parse_command(line: &str) -> Result<Vec<String>, ConnectorError> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut has_token = false;
    let mut chars = line.chars().peekable();

    while let Some(character) = chars.next() {
        match character {
            ' ' | '\t' | '\r' | '\n' => {
                if has_token {
                    tokens.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            '\\' => {
                let escaped = chars.next().ok_or_else(dangling_backslash)?;
                current.push(escaped);
                has_token = true;
            }
            '\'' => {
                read_single_quoted(&mut chars, &mut current)?;
                has_token = true;
            }
            '"' => {
                read_double_quoted(&mut chars, &mut current)?;
                has_token = true;
            }
            other => {
                current.push(other);
                has_token = true;
            }
        }
    }

    if has_token {
        tokens.push(current);
    }
    if tokens.is_empty() {
        return Err(ConnectorError::Other("empty Redis command".to_string()));
    }
    Ok(tokens)
}

fn read_single_quoted(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    current: &mut String,
) -> Result<(), ConnectorError> {
    loop {
        match chars.next() {
            Some('\\') if chars.peek() == Some(&'\'') => {
                chars.next();
                current.push('\'');
            }
            Some('\'') => return Ok(()),
            Some(other) => current.push(other),
            None => return Err(unterminated("a single quote")),
        }
    }
}

fn read_double_quoted(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    current: &mut String,
) -> Result<(), ConnectorError> {
    loop {
        match chars.next() {
            Some('\\') => {
                let escaped = chars.next().ok_or_else(dangling_backslash)?;
                current.push(escaped);
            }
            Some('"') => return Ok(()),
            Some(other) => current.push(other),
            None => return Err(unterminated("a double quote")),
        }
    }
}

fn dangling_backslash() -> ConnectorError {
    ConnectorError::Other("Redis command ends with a dangling backslash".to_string())
}

fn unterminated(what: &str) -> ConnectorError {
    ConnectorError::Other(format!("Redis command has an unterminated {what}"))
}

/// Whether the command line may report a successor page.
///
/// The pager re-sends the raw command with the next offset, so `has_more` on a
/// mutating command would turn the next page click into a second write — a
/// second `LPOP`, a second `SET`. The set is an **allow list**: anything
/// unknown, module-specific or ambiguous reports no successor, so a next arrow
/// can only ever appear on a read. Ambiguous commands are decided by their
/// arguments — `SORT` reads only without `STORE`, `GEORADIUS` only without
/// `STORE` or `STOREDIST` — and `SPOP` never paginates, count or not: it
/// removes elements either way.
fn may_report_a_successor(tokens: &[String]) -> bool {
    match tokens[0].to_ascii_uppercase().as_str() {
        "SORT" => !has_argument(tokens, "STORE"),
        "GEORADIUS" => !has_argument(tokens, "STORE") && !has_argument(tokens, "STOREDIST"),
        command => READ_COMMANDS.contains(&command),
    }
}

fn has_argument(tokens: &[String], expected: &str) -> bool {
    tokens[1..]
        .iter()
        .any(|token| token.eq_ignore_ascii_case(expected))
}

const READ_COMMANDS: &[&str] = &[
    "BITCOUNT",
    "BITFIELD_RO",
    "BITPOS",
    "COMMAND",
    "DBSIZE",
    "DUMP",
    "ECHO",
    "EVAL_RO",
    "EVALSHA_RO",
    "EXISTS",
    "EXPIRETIME",
    "FCALL_RO",
    "GEODIST",
    "GEOHASH",
    "GEOPOS",
    "GEOSEARCH",
    "GEORADIUS_RO",
    "GET",
    "GETBIT",
    "GETRANGE",
    "HGET",
    "HGETALL",
    "HEXISTS",
    "HKEYS",
    "HLEN",
    "HMGET",
    "HRANDFIELD",
    "HSCAN",
    "HSTRLEN",
    "HVALS",
    "INFO",
    "KEYS",
    "LASTSAVE",
    "LCS",
    "LINDEX",
    "LLEN",
    "LPOS",
    "LRANGE",
    "MGET",
    "OBJECT",
    "PEXPIRETIME",
    "PFCOUNT",
    "PING",
    "PTTL",
    "RANDOMKEY",
    "ROLE",
    "SCAN",
    "SCARD",
    "SDIFF",
    "SINTER",
    "SISMEMBER",
    "SMEMBERS",
    "SMISMEMBER",
    "SORT_RO",
    "SRANDMEMBER",
    "SSCAN",
    "STRLEN",
    "SUNION",
    "TIME",
    "TTL",
    "TYPE",
    "XINFO",
    "XLEN",
    "XPENDING",
    "XRANGE",
    "XREAD",
    "XREVRANGE",
    "ZCARD",
    "ZCOUNT",
    "ZDIFF",
    "ZINTER",
    "ZINTERCARD",
    "ZLEXCOUNT",
    "ZMSCORE",
    "ZRANDMEMBER",
    "ZRANGE",
    "ZRANGEBYSCORE",
    "ZRANGEBYREV",
    "ZRANK",
    "ZREVRANGE",
    "ZREVRANGEBYSCORE",
    "ZREVRANGEBYREV",
    "ZREVRANK",
    "ZSCAN",
    "ZSCORE",
    "ZUNION",
];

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
        let (keys, _) =
            super::redis_browser::scan_batch(&mut self.conn, 0, None, None, REDIS_PAGE_DEFAULT)?;
        Ok(keys
            .into_iter()
            .take(REDIS_PAGE_DEFAULT as usize)
            .map(|key| String::from_utf8_lossy(&key).into_owned())
            .collect())
    }

    fn execute_window(
        &mut self,
        command: &str,
        offset: u64,
        limit: u64,
    ) -> Result<QueryWindow, ConnectorError> {
        let tokens = parse_command(command)?;
        let paginated = may_report_a_successor(&tokens);
        let mut cmd = redis::Cmd::new();
        for token in &tokens {
            cmd.arg(token);
        }
        let reply: RedisValue = cmd.query(&mut self.conn)?;
        let mut window = query_result_from_reply(reply, offset, limit)?;
        if !paginated {
            window.has_more = false;
        }
        Ok(window)
    }
}

/// Project one reply into the shared result shape, windowed to
/// `[offset, offset + limit)` rows.
///
/// Two cases carry a decision the UI depends on:
///
/// - a **server error** is an error, never a value: the CLI shows `-ERR …` in
///   the error channel, not as a cell the user could mistake for data;
/// - a **nil reply** is an empty list with the `result` column, so it renders
///   as "returned no rows" — distinct from a scalar reply, which has one row.
///   `QueryResult::default()` would instead render as "affected 0 rows".
fn query_result_from_reply(
    reply: RedisValue,
    offset: u64,
    limit: u64,
) -> Result<QueryWindow, ConnectorError> {
    let single = |cell| -> Result<QueryWindow, ConnectorError> {
        Ok(QueryWindow {
            result: QueryResult {
                columns: vec!["result".to_string()],
                rows: if offset == 0 {
                    vec![vec![cell]]
                } else {
                    Vec::new()
                },
                affected_rows: 0,
            },
            has_more: false,
        })
    };
    match reply {
        RedisValue::Nil => Ok(QueryWindow {
            result: QueryResult {
                columns: vec!["result".to_string()],
                rows: Vec::new(),
                affected_rows: 0,
            },
            has_more: false,
        }),
        RedisValue::Array(items) | RedisValue::Set(items) => rows_from_items(items, offset, limit),
        RedisValue::Push { data, .. } => rows_from_items(data, offset, limit),
        RedisValue::Attribute { data, .. } => query_result_from_reply(*data, offset, limit),
        RedisValue::ServerError(err) => Err(ConnectorError::Redis(err.into())),
        other => single(cell_from_value(other)),
    }
}

fn rows_from_items(
    items: Vec<RedisValue>,
    offset: u64,
    limit: u64,
) -> Result<QueryWindow, ConnectorError> {
    let end = offset.saturating_add(limit);
    let mut rows = Vec::new();
    let mut has_more = false;
    for (position, item) in items.into_iter().enumerate() {
        if let RedisValue::ServerError(err) = item {
            return Err(ConnectorError::Redis(err.into()));
        }
        let index = position as u64;
        if index >= offset && index < end {
            rows.push(vec![cell_from_value(item)]);
        } else if index >= end {
            has_more = true;
        }
    }
    Ok(QueryWindow {
        result: QueryResult {
            columns: vec!["result".to_string()],
            rows,
            affected_rows: 0,
        },
        has_more,
    })
}

/// Display one nested reply value. A top-level `ServerError` never reaches here:
/// the projection intercepts it and reports an error instead. `Value` is
/// `#[non_exhaustive]`, so an unknown RESP variant falls back to its debug form
/// rather than being dropped.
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
        RedisValue::Array(items) | RedisValue::Set(items) => {
            Cell::Text(format!("[{}]", joined(&items)))
        }
        RedisValue::Push { data, .. } => Cell::Text(format!("[{}]", joined(&data))),
        RedisValue::Map(pairs) => Cell::Text(format!("{pairs:?}")),
        other => Cell::Text(format!("{other:?}")),
    }
}

fn joined(items: &[RedisValue]) -> String {
    items
        .iter()
        .map(|item| cell_from_value(item.clone()).display())
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(line: &str) -> Vec<String> {
        parse_command(line).expect("a valid command line")
    }

    #[test]
    fn a_plain_command_splits_on_whitespace() {
        assert_eq!(parsed("SET key value"), vec!["SET", "key", "value"]);
        assert_eq!(parsed("  GET   key  "), vec!["GET", "key"]);
        assert_eq!(parsed("PING"), vec!["PING"]);
    }

    #[test]
    fn double_quotes_group_a_token_and_a_backslash_escapes_inside_them() {
        assert_eq!(
            parsed("SET key \"hello world\""),
            vec!["SET", "key", "hello world"]
        );
        assert_eq!(parsed("SET key \"a\\\"b\""), vec!["SET", "key", "a\"b"]);
        assert_eq!(parsed("SET key \"a\\\\b\""), vec!["SET", "key", "a\\b"]);
    }

    #[test]
    fn single_quotes_are_literal_except_for_an_escaped_quote() {
        assert_eq!(
            parsed("SET key 'hello world'"),
            vec!["SET", "key", "hello world"]
        );
        assert_eq!(parsed("SET key 'a\\'b'"), vec!["SET", "key", "a'b"]);
    }

    #[test]
    fn a_backslash_before_a_non_quote_stays_literal_inside_single_quotes() {
        assert_eq!(parsed("SET key 'a\\nb'"), vec!["SET", "key", "a\\nb"]);
    }

    #[test]
    fn a_backslash_outside_quotes_escapes_the_next_character() {
        assert_eq!(parsed("SET my\\ key value"), vec!["SET", "my key", "value"]);
        assert_eq!(parsed("GET a\\\"b"), vec!["GET", "a\"b"]);
    }

    #[test]
    fn an_empty_or_blank_line_is_refused() {
        for line in ["", "   ", "\t\n"] {
            assert!(parse_command(line).is_err(), "{line:?} must not be sent");
        }
    }

    #[test]
    fn unbalanced_quotes_and_a_dangling_backslash_are_refused() {
        for line in ["SET key \"oops", "SET key 'oops", "SET key oops\\"] {
            let err = parse_command(line).expect_err("malformed input");
            assert!(
                err.to_string().contains("Redis command"),
                "readable error expected, got: {err}"
            );
        }
    }

    #[test]
    fn an_empty_group_with_a_quoted_token_survives() {
        assert_eq!(parsed("SET key \"\""), vec!["SET", "key", ""]);
    }

    #[test]
    fn a_scalar_reply_has_one_row_and_a_nil_reply_has_none() {
        let scalar = query_result_from_reply(RedisValue::Int(7), 0, u64::MAX).expect("scalar");
        assert_eq!(scalar.result.columns, vec!["result".to_string()]);
        assert_eq!(scalar.result.rows, vec![vec![Cell::Integer(7)]]);
        assert!(!scalar.has_more, "a scalar is a single row");

        let nil = query_result_from_reply(RedisValue::Nil, 0, u64::MAX).expect("nil");
        assert_eq!(nil.result.columns, vec!["result".to_string()]);
        assert!(nil.result.rows.is_empty(), "nil renders as an empty list");
    }

    #[test]
    fn a_list_reply_has_one_row_per_element() {
        let reply = RedisValue::Array(vec![
            RedisValue::BulkString(b"a".to_vec()),
            RedisValue::BulkString(b"b".to_vec()),
        ]);
        let window = query_result_from_reply(reply, 0, u64::MAX).expect("list");
        assert_eq!(window.result.rows.len(), 2);
        assert_eq!(window.result.rows[0], vec![Cell::Text("a".to_string())]);
    }

    #[test]
    fn a_server_error_is_an_error_and_never_a_value() {
        let reply = redis::parse_redis_value(b"-ERR unknown command\r\n").expect("parse a reply");
        let result = query_result_from_reply(reply, 0, u64::MAX);
        assert!(result.is_err(), "a server error must not become a cell");
    }

    #[test]
    fn a_window_keeps_only_its_block_and_reports_the_next_one() {
        let reply = RedisValue::Array(vec![
            RedisValue::Int(1),
            RedisValue::Int(2),
            RedisValue::Int(3),
        ]);
        let window = query_result_from_reply(reply, 1, 1).expect("window");
        assert_eq!(
            window.result.rows,
            vec![vec![Cell::Integer(2)]],
            "the block holds exactly the rows of [offset, offset + limit)"
        );
        assert!(window.has_more, "a third row follows the block");
    }

    #[test]
    fn a_window_past_the_last_item_is_empty_with_no_successor() {
        let reply = RedisValue::Array(vec![RedisValue::Int(1)]);
        let window = query_result_from_reply(reply, 5, 1000).expect("window");
        assert!(window.result.rows.is_empty());
        assert!(
            !window.has_more,
            "nothing follows an offset the reply never reached"
        );
    }

    #[test]
    fn a_window_that_ends_on_the_last_item_has_no_successor() {
        let reply = RedisValue::Array(vec![RedisValue::Int(1), RedisValue::Int(2)]);
        let window = query_result_from_reply(reply, 0, 2).expect("window");
        assert_eq!(window.result.rows.len(), 2);
        assert!(!window.has_more, "the reply ends with this block");
    }

    #[test]
    fn only_a_read_command_may_report_a_successor() {
        for line in [
            "GET key",
            "LRANGE queue 0 -1",
            "SMEMBERS tags",
            "SCAN 0 MATCH * COUNT 1000",
        ] {
            assert!(
                may_report_a_successor(&parsed(line)),
                "a read must keep its pager: {line}"
            );
        }
        for line in [
            "LPOP queue 1500",
            "RPOP queue",
            "SPOP tags 3",
            "SET key value",
            "DEL key",
            "EXPIRE key 60",
            "LPUSH queue a b c",
            "ZRANGESTORE out src 0 -1",
            "EVAL \"return redis.call('DEL', KEYS[1])\" 1 key",
        ] {
            assert!(
                !may_report_a_successor(&parsed(line)),
                "a write must never re-run on a page click: {line}"
            );
        }
    }

    #[test]
    fn an_unknown_command_never_reports_a_successor() {
        for line in [
            "MYMODULE FLUSH everything",
            "FCALL writer 0",
            "XADD log * f v",
        ] {
            assert!(
                !may_report_a_successor(&parsed(line)),
                "outside the allow list there is no pager: {line}"
            );
        }
    }

    #[test]
    fn sort_reads_only_without_store_and_georadius_only_without_store() {
        assert!(may_report_a_successor(&parsed("SORT mylist BY weight_*")));
        assert!(!may_report_a_successor(&parsed(
            "SORT mylist BY weight_* STORE out"
        )));
        assert!(!may_report_a_successor(&parsed("sort mylist store out")));
        assert!(may_report_a_successor(&parsed(
            "GEORADIUS places 13.3 52.5 10 km"
        )));
        assert!(!may_report_a_successor(&parsed(
            "GEORADIUS places 13.3 52.5 10 km STORE dest"
        )));
    }
}
