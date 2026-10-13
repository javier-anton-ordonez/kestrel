//! Redis key browser: paginated SCAN listing, per-type value inspection and
//! per-type editing, exposed to the workspace as three Tauri commands.
//!
//! The contract is `docs/adr-011-redis-workspace.md`. The short version:
//!
//! - **The keyspace is never materialized.** `scan_keys` walks SCAN one bounded
//!   page at a time (100 keys by default, 500 at most) and hands back an opaque
//!   cursor; `TYPE`/`TTL` are resolved per key of the page. There is no `KEYS`
//!   call anywhere — it would block the server for the whole keyspace.
//! - **Values are typed, not strings.** A payload that is not valid UTF-8 is a
//!   [`RedisScalar::Binary`] with its byte length and a hex preview, never text
//!   converted with loss. A nil reply of an existing key is
//!   [`RedisScalar::Nil`], and a key that expired is [`RedisValueView::Missing`];
//!   the two are different answers.
//! - **Writes are pessimistic and anchored.** Every edit re-checks the key's
//!   real type and re-reads the element it edits; a value that changed under the
//!   user's feet is refused with a message instead of applied in silence, and the
//!   server is re-read after the write.
//!
//! A collection's *element name* (hash field, set member, zset member) is
//! projected losslessly — it is the address an edit uses. A collection's
//! *payload* (hash value, list item, …) is projected with
//! [`MAX_BINARY_PREVIEW_BYTES`], because it is shown, not addressed.

use redis::{Connection, Value as RedisValue};
use serde::{Deserialize, Serialize};

use crate::config::{ConnectionEntry, friendly_error};
use crate::db::connector::{ConnectionConfig, ConnectorError, real_cell_text};

/// Keys a `scan_keys`/`inspect_key` page holds when the request names no limit.
pub const REDIS_PAGE_DEFAULT: u32 = 100;

/// Hard cap on one page, mirroring `MAX_TABLE_PAGE_SIZE` for the SQL grid.
pub const REDIS_PAGE_MAX: u32 = 500;

/// Bytes of a binary payload shown as hex before the preview is truncated.
const MAX_BINARY_PREVIEW_BYTES: usize = 256;

/// A Redis payload — a key, a field name, a member or a value — projected for
/// the webview.
///
/// `Text` is a valid UTF-8 string. `Binary` keeps the byte length and a hex
/// preview, capped at [`MAX_BINARY_PREVIEW_BYTES`]; a truncated binary is a
/// display value and refuses to be turned back into bytes, so it can never be
/// used as a write address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RedisScalar {
    Nil,
    Text {
        text: String,
    },
    Binary {
        #[serde(rename = "byteLength")]
        byte_length: usize,
        hex: String,
        truncated: bool,
    },
}

impl RedisScalar {
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text { text: text.into() }
    }

    /// Project raw bytes, optionally capping the hex preview.
    pub fn from_bytes(bytes: &[u8], cap: Option<usize>) -> Self {
        match std::str::from_utf8(bytes) {
            Ok(text) => Self::Text {
                text: text.to_string(),
            },
            Err(_) => {
                let limit = cap.unwrap_or(bytes.len()).min(bytes.len());
                Self::Binary {
                    byte_length: bytes.len(),
                    hex: encode_hex(&bytes[..limit]),
                    truncated: limit < bytes.len(),
                }
            }
        }
    }

    /// The bytes this scalar addresses, or `None` for a nil value or a truncated
    /// binary preview — neither can be sent back as a write target.
    pub fn to_bytes(&self) -> Option<Vec<u8>> {
        match self {
            Self::Nil => None,
            Self::Text { text } => Some(text.as_bytes().to_vec()),
            Self::Binary { hex, truncated, .. } => {
                if *truncated {
                    None
                } else {
                    decode_hex(hex)
                }
            }
        }
    }

    fn label(&self) -> String {
        match self {
            Self::Nil => "nil".to_string(),
            Self::Text { text } => format!("\"{text}\""),
            Self::Binary { byte_length, .. } => format!("<binary: {byte_length} bytes>"),
        }
    }
}

/// One bounded `scan_keys` request.
///
/// `cursor` is opaque to the caller: `null` starts at the beginning, anything
/// else is the `nextCursor` of the previous page.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisScanRequest {
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
    /// `MATCH` pattern; empty means every key.
    #[serde(default, rename = "match")]
    pub pattern: Option<String>,
    /// Server-side `TYPE` filter (Redis ≥ 6); empty means every type.
    #[serde(default, rename = "type")]
    pub key_type: Option<String>,
}

/// One row of the key list: the key, its type and its TTL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisScanKey {
    pub key: RedisScalar,
    /// Redis's own type name: `string`, `hash`, `list`, `set`, `zset`,
    /// `stream` or `none`.
    #[serde(rename = "type")]
    pub kind: String,
    /// Seconds to live: `-1` never expires, `-2` the key is gone.
    pub ttl: i64,
}

/// One bounded page of the key list plus the cursor that continues it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisScanPage {
    pub keys: Vec<RedisScanKey>,
    pub next_cursor: Option<String>,
    pub done: bool,
}

/// One bounded `inspect_key` request for a single key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisInspectRequest {
    pub key: RedisScalar,
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
}

/// One field/value pair of a hash or a stream entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisField {
    pub field: RedisScalar,
    pub value: RedisScalar,
}

/// One list item, addressed by its 0-based position.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisListItem {
    pub index: u64,
    pub value: RedisScalar,
}

/// One sorted-set member with its score, formattdd by the server as text so a
/// non-finite score can cross the JSON bridge (serde refuses `inf`/`nan`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisScoredMember {
    pub member: RedisScalar,
    pub score: String,
}

/// One stream entry: its ID and its fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisStreamEntry {
    pub id: String,
    pub fields: Vec<RedisField>,
}

/// The typed value of one key, tagged by its kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RedisValueView {
    /// The key does not exist (deleted or expired).
    Missing,
    Scalar {
        value: RedisScalar,
    },
    Hash {
        entries: Vec<RedisField>,
        total: u64,
    },
    List {
        items: Vec<RedisListItem>,
        total: u64,
    },
    Set {
        members: Vec<RedisScalar>,
        total: u64,
    },
    #[serde(rename = "zset")]
    ZSet {
        members: Vec<RedisScoredMember>,
        total: u64,
    },
    Stream {
        entries: Vec<RedisStreamEntry>,
        total: u64,
    },
}

/// One bounded page of a key's value, with its TTL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisInspectPage {
    /// Seconds to live: `-1` never expires, `-2` the key is gone.
    pub ttl: i64,
    pub view: RedisValueView,
    pub next_cursor: Option<String>,
    pub done: bool,
}

/// One edit the workspace asks for, tagged by action.
///
/// `anchor` is the value the user was looking at when they decided to write. A
/// `Some` anchor is compared byte-for-byte against the server's current value
/// and a mismatch refuses the write; a `None` anchor means "this must not exist
/// yet", so an overwrite is never silent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum RedisEditAction {
    SetString {
        #[serde(default)]
        anchor: Option<RedisScalar>,
        value: String,
    },
    SetField {
        field: RedisScalar,
        value: String,
        #[serde(default)]
        anchor: Option<RedisScalar>,
    },
    DeleteField {
        field: RedisScalar,
        anchor: RedisScalar,
    },
    SetListItem {
        index: u64,
        value: String,
        anchor: RedisScalar,
    },
    AppendItem {
        value: String,
    },
    RemoveListItem {
        index: u64,
        anchor: RedisScalar,
    },
    AddMember {
        member: RedisScalar,
        #[serde(default)]
        score: Option<String>,
    },
    RemoveMember {
        member: RedisScalar,
        #[serde(default)]
        anchor: Option<RedisScalar>,
    },
    Expire {
        seconds: u64,
    },
    Persist,
    Delete,
}

/// One `edit_key` request: the key and the action to apply to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisEditRequest {
    pub key: RedisScalar,
    pub action: RedisEditAction,
}

/// The result of one edit: the affected count the server reported and the
/// re-read page, so the UI never shows an optimistic value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedisEditResult {
    pub affected: i64,
    pub page: RedisInspectPage,
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn decode_hex(hex: &str) -> Option<Vec<u8>> {
    if !hex.len().is_multiple_of(2) {
        return None;
    }
    let bytes = hex.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let mut index = 0;
    while index < bytes.len() {
        let high = hex_digit(bytes[index])?;
        let low = hex_digit(bytes[index + 1])?;
        out.push((high << 4) | low);
        index += 2;
    }
    Some(out)
}

/// A key or collection-element name: projected losslessly so an edit can address
/// it again.
fn key_scalar(bytes: &[u8]) -> RedisScalar {
    RedisScalar::from_bytes(bytes, None)
}

/// A payload shown to the user: projected with the hex preview cap.
fn value_scalar(bytes: &[u8]) -> RedisScalar {
    RedisScalar::from_bytes(bytes, Some(MAX_BINARY_PREVIEW_BYTES))
}

fn scalar_of_reply(reply: RedisValue) -> RedisScalar {
    match reply {
        RedisValue::Nil => RedisScalar::Nil,
        RedisValue::BulkString(bytes) => value_scalar(&bytes),
        RedisValue::SimpleString(text) | RedisValue::VerbatimString { text, .. } => {
            RedisScalar::text(text)
        }
        RedisValue::Okay => RedisScalar::text("OK"),
        RedisValue::Int(value) => RedisScalar::text(value.to_string()),
        RedisValue::Double(value) => RedisScalar::text(real_cell_text(value)),
        RedisValue::Boolean(value) => RedisScalar::text(value.to_string()),
        RedisValue::BigNumber(value) => RedisScalar::text(value.to_string()),
        other => RedisScalar::text(format!("{other:?}")),
    }
}

/// Pair a flat `[field, value, …]` list — the shape `HSCAN` and a stream entry
/// both return — into typed pairs, ignoring a trailing odd element.
fn fields_of(flat: Vec<Vec<u8>>) -> Vec<RedisField> {
    flat.chunks(2)
        .filter(|pair| pair.len() == 2)
        .map(|pair| RedisField {
            field: key_scalar(&pair[0]),
            value: value_scalar(&pair[1]),
        })
        .collect()
}

/// Pair a flat `[member, score, …]` list from `ZRANGE … WITHSCORES`.
fn scored_members(flat: Vec<Vec<u8>>) -> Vec<RedisScoredMember> {
    flat.chunks(2)
        .filter(|pair| pair.len() == 2)
        .map(|pair| RedisScoredMember {
            member: key_scalar(&pair[0]),
            score: String::from_utf8_lossy(&pair[1]).into_owned(),
        })
        .collect()
}

/// Project `XRANGE`'s nested reply: one `[id, [field, value, …]]` per entry.
fn stream_entries(reply: RedisValue) -> Result<Vec<RedisStreamEntry>, ConnectorError> {
    let RedisValue::Array(entries) = reply else {
        return Err(unexpected("XRANGE"));
    };
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        let RedisValue::Array(mut parts) = entry else {
            return Err(unexpected("an XRANGE entry"));
        };
        if parts.len() != 2 {
            return Err(unexpected("an XRANGE entry"));
        }
        let values = parts.pop().expect("two parts");
        let id =
            String::from_utf8_lossy(&value_bytes(parts.pop().expect("two parts"))?).into_owned();
        let RedisValue::Array(field_values) = values else {
            return Err(unexpected("XRANGE fields"));
        };
        let flat = field_values
            .into_iter()
            .map(value_bytes)
            .collect::<Result<Vec<_>, _>>()?;
        out.push(RedisStreamEntry {
            id,
            fields: fields_of(flat),
        });
    }
    Ok(out)
}

fn value_bytes(value: RedisValue) -> Result<Vec<u8>, ConnectorError> {
    match value {
        RedisValue::BulkString(bytes) => Ok(bytes),
        RedisValue::Nil => Ok(Vec::new()),
        RedisValue::SimpleString(text) | RedisValue::VerbatimString { text, .. } => {
            Ok(text.into_bytes())
        }
        RedisValue::Int(value) => Ok(value.to_string().into_bytes()),
        other => Err(unexpected(&format!("a reply element {other:?}"))),
    }
}

fn bytes_of_list(reply: RedisValue) -> Result<Vec<Vec<u8>>, ConnectorError> {
    let RedisValue::Array(items) = reply else {
        return Err(unexpected("an array reply"));
    };
    items.into_iter().map(value_bytes).collect()
}

fn parse_scan_reply(reply: RedisValue) -> Result<(Vec<Vec<u8>>, u64), ConnectorError> {
    let RedisValue::Array(mut parts) = reply else {
        return Err(unexpected("a SCAN reply"));
    };
    if parts.len() != 2 {
        return Err(unexpected("a SCAN reply"));
    }
    let keys = bytes_of_list(parts.pop().expect("two parts"))?;
    let cursor = match parts.pop().expect("two parts") {
        RedisValue::BulkString(bytes) => String::from_utf8_lossy(&bytes)
            .parse::<u64>()
            .map_err(|_| unexpected("a SCAN cursor"))?,
        RedisValue::Int(value) => value.max(0) as u64,
        _ => return Err(unexpected("a SCAN cursor")),
    };
    Ok((keys, cursor))
}

fn unexpected(what: &str) -> ConnectorError {
    ConnectorError::Other(format!("unexpected Redis reply, expected {what}"))
}

fn negative(message: impl Into<String>) -> ConnectorError {
    ConnectorError::Other(message.into())
}

/// The opaque SCAN cursor: `"<scan>:<skip>"`, where `skip` is how many keys of
/// that scan's batch a resumed page must discard.
pub fn parse_cursor(cursor: Option<&str>) -> Result<(u64, usize), ConnectorError> {
    let Some(raw) = cursor else {
        return Ok((0, 0));
    };
    let (scan, skip) = raw
        .split_once(':')
        .ok_or_else(|| negative(format!("invalid Redis cursor '{raw}'")))?;
    let scan = scan
        .parse::<u64>()
        .map_err(|_| negative(format!("invalid Redis cursor '{raw}'")))?;
    let skip = skip
        .parse::<usize>()
        .map_err(|_| negative(format!("invalid Redis cursor '{raw}'")))?;
    Ok((scan, skip))
}

pub fn encode_cursor(scan: u64, skip: usize) -> String {
    format!("{scan}:{skip}")
}

fn resolve_limit(limit: Option<u32>) -> u32 {
    limit.unwrap_or(REDIS_PAGE_DEFAULT).clamp(1, REDIS_PAGE_MAX)
}

/// Walk SCAN batches until one bounded page is full, or the scan is exhausted.
///
/// A batch can hold more keys than the page still needs. The remainder is not
/// lost: the returned cursor names the same scan and how many of its keys were
/// consumed, so the next page re-issues that SCAN and skips them. Redis's SCAN
/// makes no promise that a re-issued cursor returns the same batch under
/// concurrent mutation; a key written during the walk may be seen twice or
/// missed, which the ADR records as the standing caveat of cursor listing.
fn paginate<F>(
    cursor: (u64, usize),
    limit: usize,
    mut batch: F,
) -> Result<(Vec<Vec<u8>>, Option<String>), ConnectorError>
where
    F: FnMut(u64) -> Result<(Vec<Vec<u8>>, u64), ConnectorError>,
{
    let (mut scan, mut skip) = cursor;
    let mut page: Vec<Vec<u8>> = Vec::with_capacity(limit);
    loop {
        let (items, next) = batch(scan)?;
        let skipped = skip.min(items.len());
        let mut iter = items.into_iter().skip(skipped).peekable();
        let mut consumed = skipped;
        while page.len() < limit {
            match iter.next() {
                Some(item) => {
                    page.push(item);
                    consumed += 1;
                }
                None => break,
            }
        }
        let leftovers = iter.next().is_some();
        if page.len() == limit {
            if leftovers {
                return Ok((page, Some(encode_cursor(scan, consumed))));
            }
            return Ok((page, (next != 0).then(|| encode_cursor(next, 0))));
        }
        if next == 0 {
            return Ok((page, None));
        }
        scan = next;
        skip = 0;
    }
}

fn open(entry: &ConnectionEntry) -> Result<Connection, ConnectorError> {
    match entry.to_db_config().map_err(ConnectorError::Other)? {
        ConnectionConfig::Redis {
            host,
            port,
            password,
            db_index,
        } => crate::db::redis::open_connection(&host, port, password.as_deref(), db_index),
        _ => Err(negative(format!(
            "{} is not a Redis connection",
            entry.engine.as_str()
        ))),
    }
}

pub(crate) fn scan_batch(
    conn: &mut Connection,
    scan: u64,
    pattern: Option<&str>,
    key_type: Option<&str>,
    count: u32,
) -> Result<(Vec<Vec<u8>>, u64), ConnectorError> {
    let mut command = redis::cmd("SCAN");
    command.arg(scan);
    if let Some(pattern) = pattern {
        command.arg("MATCH").arg(pattern);
    }
    if let Some(key_type) = key_type {
        command.arg("TYPE").arg(key_type);
    }
    command.arg("COUNT").arg(count);
    parse_scan_reply(command.query(conn)?)
}

/// `TYPE` and `TTL` for every key of a page, in one pipeline round trip.
fn key_metas(
    conn: &mut Connection,
    keys: &[Vec<u8>],
) -> Result<Vec<(String, i64)>, ConnectorError> {
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let mut pipeline = redis::pipe();
    for key in keys {
        pipeline.cmd("TYPE").arg(key.as_slice());
        pipeline.cmd("TTL").arg(key.as_slice());
    }
    let replies: Vec<RedisValue> = pipeline.query(conn)?;
    let mut metas = Vec::with_capacity(keys.len());
    let mut replies = replies.into_iter();
    for _ in keys {
        let kind = match replies.next() {
            Some(RedisValue::SimpleString(text)) => text,
            Some(RedisValue::BulkString(bytes)) => String::from_utf8_lossy(&bytes).into_owned(),
            _ => return Err(unexpected("a TYPE reply")),
        };
        let ttl = match replies.next() {
            Some(RedisValue::Int(value)) => value,
            _ => return Err(unexpected("a TTL reply")),
        };
        metas.push((kind, ttl));
    }
    Ok(metas)
}

pub fn load_scan_page(
    entry: &ConnectionEntry,
    request: &RedisScanRequest,
) -> Result<RedisScanPage, String> {
    let mut conn = open(entry).map_err(|err| command_error(entry, err))?;
    scan_page(&mut conn, request).map_err(|err| command_error(entry, err))
}

fn scan_page(
    conn: &mut Connection,
    request: &RedisScanRequest,
) -> Result<RedisScanPage, ConnectorError> {
    let limit = resolve_limit(request.limit);
    let start = parse_cursor(request.cursor.as_deref())?;
    let pattern = request.pattern.as_deref().filter(|value| !value.is_empty());
    let key_type = request
        .key_type
        .as_deref()
        .filter(|value| !value.is_empty());
    let (keys, next_cursor) = paginate(start, limit as usize, |scan| {
        scan_batch(conn, scan, pattern, key_type, limit)
    })?;
    let metas = key_metas(conn, &keys)?;
    let keys = keys
        .into_iter()
        .zip(metas)
        .map(|(key, (kind, ttl))| RedisScanKey {
            key: key_scalar(&key),
            kind,
            ttl,
        })
        .collect();
    Ok(RedisScanPage {
        keys,
        done: next_cursor.is_none(),
        next_cursor,
    })
}

pub fn load_inspect_page(
    entry: &ConnectionEntry,
    request: &RedisInspectRequest,
) -> Result<RedisInspectPage, String> {
    let mut conn = open(entry).map_err(|err| command_error(entry, err))?;
    let key = request.key.to_bytes().ok_or_else(|| {
        "the key cannot be addressed (it is nil or a truncated binary)".to_string()
    })?;
    inspect_page(
        &mut conn,
        &key,
        request.cursor.as_deref(),
        resolve_limit(request.limit),
    )
    .map_err(|err| command_error(entry, err))
}

fn inspect_page(
    conn: &mut Connection,
    key: &[u8],
    cursor: Option<&str>,
    limit: u32,
) -> Result<RedisInspectPage, ConnectorError> {
    let ttl: i64 = redis::cmd("TTL").arg(key).query(conn)?;
    let kind: String = redis::cmd("TYPE").arg(key).query(conn)?;
    match kind.as_str() {
        "none" => Ok(missing_page(ttl)),
        "string" => {
            let reply: RedisValue = redis::cmd("GET").arg(key).query(conn)?;
            Ok(RedisInspectPage {
                ttl,
                view: RedisValueView::Scalar {
                    value: scalar_of_reply(reply),
                },
                next_cursor: None,
                done: true,
            })
        }
        "hash" => inspect_hash(conn, key, ttl, cursor, limit),
        "list" => inspect_list(conn, key, ttl, cursor, limit),
        "set" => inspect_set(conn, key, ttl, cursor, limit),
        "zset" => inspect_zset(conn, key, ttl, cursor, limit),
        "stream" => inspect_stream(conn, key, ttl, cursor, limit),
        other => Err(negative(format!("unsupported Redis key type '{other}'"))),
    }
}

fn missing_page(ttl: i64) -> RedisInspectPage {
    RedisInspectPage {
        ttl,
        view: RedisValueView::Missing,
        next_cursor: None,
        done: true,
    }
}

fn marked_cursor(cursor: Option<&str>, marker: &str) -> Result<String, ConnectorError> {
    match cursor {
        None => Ok("0".to_string()),
        Some(raw) => {
            let (found, value) = raw
                .split_once(':')
                .ok_or_else(|| negative(format!("invalid Redis cursor '{raw}'")))?;
            if found != marker {
                return Err(negative(format!("invalid Redis cursor '{raw}'")));
            }
            Ok(value.to_string())
        }
    }
}

fn inspect_hash(
    conn: &mut Connection,
    key: &[u8],
    ttl: i64,
    cursor: Option<&str>,
    limit: u32,
) -> Result<RedisInspectPage, ConnectorError> {
    let total: u64 = redis::cmd("HLEN").arg(key).query(conn)?;
    let scan = marked_cursor(cursor, "h")?
        .parse::<u64>()
        .map_err(|_| negative("invalid Redis cursor for a hash"))?;
    let (flat, next) = parse_scan_reply(
        redis::cmd("HSCAN")
            .arg(key)
            .arg(scan)
            .arg("COUNT")
            .arg(limit)
            .query(conn)?,
    )?;
    Ok(page_with_scan_cursor(
        ttl,
        "h",
        next,
        RedisValueView::Hash {
            entries: fields_of(flat),
            total,
        },
    ))
}

fn inspect_set(
    conn: &mut Connection,
    key: &[u8],
    ttl: i64,
    cursor: Option<&str>,
    limit: u32,
) -> Result<RedisInspectPage, ConnectorError> {
    let total: u64 = redis::cmd("SCARD").arg(key).query(conn)?;
    let scan = marked_cursor(cursor, "s")?
        .parse::<u64>()
        .map_err(|_| negative("invalid Redis cursor for a set"))?;
    let (flat, next) = parse_scan_reply(
        redis::cmd("SSCAN")
            .arg(key)
            .arg(scan)
            .arg("COUNT")
            .arg(limit)
            .query(conn)?,
    )?;
    Ok(page_with_scan_cursor(
        ttl,
        "s",
        next,
        RedisValueView::Set {
            members: flat.iter().map(|member| key_scalar(member)).collect(),
            total,
        },
    ))
}

fn page_with_scan_cursor(
    ttl: i64,
    marker: &str,
    next: u64,
    view: RedisValueView,
) -> RedisInspectPage {
    let next_cursor = (next != 0).then(|| format!("{marker}:{next}"));
    RedisInspectPage {
        ttl,
        view,
        done: next_cursor.is_none(),
        next_cursor,
    }
}

fn offset_cursor(cursor: Option<&str>, marker: &str) -> Result<u64, ConnectorError> {
    marked_cursor(cursor, marker)?
        .parse::<u64>()
        .map_err(|_| negative(format!("invalid Redis cursor for a {marker}")))
}

fn inspect_list(
    conn: &mut Connection,
    key: &[u8],
    ttl: i64,
    cursor: Option<&str>,
    limit: u32,
) -> Result<RedisInspectPage, ConnectorError> {
    let total: u64 = redis::cmd("LLEN").arg(key).query(conn)?;
    let start = offset_cursor(cursor, "l")?;
    let items = if start >= total {
        Vec::new()
    } else {
        let stop = (start + u64::from(limit) - 1).min(total - 1);
        bytes_of_list(
            redis::cmd("LRANGE")
                .arg(key)
                .arg(start)
                .arg(stop)
                .query(conn)?,
        )?
    };
    let items = items
        .into_iter()
        .enumerate()
        .map(|(offset, bytes)| RedisListItem {
            index: start + offset as u64,
            value: value_scalar(&bytes),
        })
        .collect();
    let next = start + u64::from(limit);
    Ok(offset_page(
        ttl,
        "l",
        next,
        total,
        RedisValueView::List { items, total },
    ))
}

fn inspect_zset(
    conn: &mut Connection,
    key: &[u8],
    ttl: i64,
    cursor: Option<&str>,
    limit: u32,
) -> Result<RedisInspectPage, ConnectorError> {
    let total: u64 = redis::cmd("ZCARD").arg(key).query(conn)?;
    let start = offset_cursor(cursor, "z")?;
    let members = if start >= total {
        Vec::new()
    } else {
        let stop = (start + u64::from(limit) - 1).min(total - 1);
        scored_members(bytes_of_list(
            redis::cmd("ZRANGE")
                .arg(key)
                .arg(start)
                .arg(stop)
                .arg("WITHSCORES")
                .query(conn)?,
        )?)
    };
    let next = start + u64::from(limit);
    Ok(offset_page(
        ttl,
        "z",
        next,
        total,
        RedisValueView::ZSet { members, total },
    ))
}

fn offset_page(
    ttl: i64,
    marker: &str,
    next: u64,
    total: u64,
    view: RedisValueView,
) -> RedisInspectPage {
    let next_cursor = (next < total).then(|| format!("{marker}:{next}"));
    RedisInspectPage {
        ttl,
        view,
        done: next_cursor.is_none(),
        next_cursor,
    }
}

fn inspect_stream(
    conn: &mut Connection,
    key: &[u8],
    ttl: i64,
    cursor: Option<&str>,
    limit: u32,
) -> Result<RedisInspectPage, ConnectorError> {
    let total: u64 = redis::cmd("XLEN").arg(key).query(conn)?;
    let start = match cursor {
        None => "-".to_string(),
        Some(raw) => {
            let (marker, id) = raw
                .split_once(':')
                .ok_or_else(|| negative(format!("invalid Redis cursor '{raw}'")))?;
            if marker != "x" {
                return Err(negative(format!("invalid Redis cursor '{raw}'")));
            }
            format!("({id}")
        }
    };
    let entries = stream_entries(
        redis::cmd("XRANGE")
            .arg(key)
            .arg(&start)
            .arg("+")
            .arg("COUNT")
            .arg(limit)
            .query(conn)?,
    )?;
    let next_cursor = (entries.len() == limit as usize)
        .then(|| entries.last().map(|entry| format!("x:{}", entry.id)))
        .flatten();
    Ok(RedisInspectPage {
        ttl,
        view: RedisValueView::Stream { entries, total },
        done: next_cursor.is_none(),
        next_cursor,
    })
}

pub fn load_edit_page(
    entry: &ConnectionEntry,
    request: &RedisEditRequest,
) -> Result<RedisEditResult, String> {
    let mut conn = open(entry).map_err(|err| command_error(entry, err))?;
    let key = request.key.to_bytes().ok_or_else(|| {
        "the key cannot be addressed (it is nil or a truncated binary)".to_string()
    })?;
    let affected =
        apply_edit(&mut conn, &key, &request.action).map_err(|err| command_error(entry, err))?;
    let page = inspect_page(&mut conn, &key, None, REDIS_PAGE_DEFAULT)
        .map_err(|err| command_error(entry, err))?;
    Ok(RedisEditResult { affected, page })
}

fn kind_of(conn: &mut Connection, key: &[u8]) -> Result<String, ConnectorError> {
    Ok(redis::cmd("TYPE").arg(key).query(conn)?)
}

fn scalar_bytes(scalar: &RedisScalar, what: &str) -> Result<Vec<u8>, ConnectorError> {
    scalar.to_bytes().ok_or_else(|| {
        negative(format!(
            "{what} cannot be addressed (nil or a truncated binary)"
        ))
    })
}

fn anchor_error(expected: &RedisScalar, found: &RedisScalar) -> ConnectorError {
    negative(format!(
        "the value changed on the server (was {}, now {}); nothing was written",
        expected.label(),
        found.label()
    ))
}

fn apply_edit(
    conn: &mut Connection,
    key: &[u8],
    action: &RedisEditAction,
) -> Result<i64, ConnectorError> {
    match action {
        RedisEditAction::SetString { anchor, value } => {
            let kind = kind_of(conn, key)?;
            if kind != "none" && kind != "string" {
                return Err(negative(format!("the key holds a {kind}, not a string")));
            }
            match anchor {
                Some(expected) => {
                    let current: RedisValue = redis::cmd("GET").arg(key).query(conn)?;
                    let found = scalar_of_reply(current);
                    if &found != expected {
                        return Err(anchor_error(expected, &found));
                    }
                }
                None if kind != "none" => {
                    return Err(negative("the key already exists; refresh and edit it"));
                }
                None => {}
            }
            let _: () = redis::cmd("SET")
                .arg(key)
                .arg(value.as_bytes())
                .query(conn)?;
            Ok(1)
        }
        RedisEditAction::SetField {
            field,
            value,
            anchor,
        } => {
            let kind = kind_of(conn, key)?;
            if kind != "none" && kind != "hash" {
                return Err(negative(format!("the key holds a {kind}, not a hash")));
            }
            let field_bytes = scalar_bytes(field, "the field")?;
            match anchor {
                Some(expected) => {
                    let current: RedisValue =
                        redis::cmd("HGET").arg(key).arg(&field_bytes).query(conn)?;
                    let found = scalar_of_reply(current);
                    if &found != expected {
                        return Err(anchor_error(expected, &found));
                    }
                }
                None => {
                    let exists: i64 = redis::cmd("HEXISTS")
                        .arg(key)
                        .arg(&field_bytes)
                        .query(conn)?;
                    if exists != 0 {
                        return Err(negative("the field already exists; refresh and edit it"));
                    }
                }
            }
            let _: i64 = redis::cmd("HSET")
                .arg(key)
                .arg(&field_bytes)
                .arg(value.as_bytes())
                .query(conn)?;
            Ok(1)
        }
        RedisEditAction::DeleteField { field, anchor } => {
            let kind = kind_of(conn, key)?;
            if kind != "hash" {
                return Err(negative(format!("the key holds a {kind}, not a hash")));
            }
            let field_bytes = scalar_bytes(field, "the field")?;
            let current: RedisValue = redis::cmd("HGET").arg(key).arg(&field_bytes).query(conn)?;
            let found = scalar_of_reply(current);
            if &found != anchor {
                return Err(anchor_error(anchor, &found));
            }
            let removed: i64 = redis::cmd("HDEL").arg(key).arg(&field_bytes).query(conn)?;
            Ok(removed)
        }
        RedisEditAction::SetListItem {
            index,
            value,
            anchor,
        } => {
            let kind = kind_of(conn, key)?;
            if kind != "list" {
                return Err(negative(format!("the key holds a {kind}, not a list")));
            }
            let current: RedisValue = redis::cmd("LINDEX").arg(key).arg(index).query(conn)?;
            let found = scalar_of_reply(current);
            if &found != anchor {
                return Err(anchor_error(anchor, &found));
            }
            redis::cmd("LSET")
                .arg(key)
                .arg(index)
                .arg(value.as_bytes())
                .query::<()>(conn)?;
            Ok(1)
        }
        RedisEditAction::AppendItem { value } => {
            let kind = kind_of(conn, key)?;
            if kind != "none" && kind != "list" {
                return Err(negative(format!("the key holds a {kind}, not a list")));
            }
            let length: i64 = redis::cmd("RPUSH")
                .arg(key)
                .arg(value.as_bytes())
                .query(conn)?;
            Ok(length)
        }
        RedisEditAction::RemoveListItem { index, anchor } => {
            let kind = kind_of(conn, key)?;
            if kind != "list" {
                return Err(negative(format!("the key holds a {kind}, not a list")));
            }
            let current: RedisValue = redis::cmd("LINDEX").arg(key).arg(index).query(conn)?;
            let found = scalar_of_reply(current);
            if &found != anchor {
                return Err(anchor_error(anchor, &found));
            }
            let value = scalar_bytes(anchor, "the list item")?;
            let position: Option<u64> = redis::cmd("LPOS").arg(key).arg(&value).query(conn)?;
            if position != Some(*index) {
                return Err(negative(format!(
                    "position {index} cannot be removed: the same value appears elsewhere, and LREM would remove the wrong one"
                )));
            }
            let removed: i64 = redis::cmd("LREM").arg(key).arg(1).arg(&value).query(conn)?;
            Ok(removed)
        }
        RedisEditAction::AddMember { member, score } => {
            let kind = kind_of(conn, key)?;
            let member_bytes = scalar_bytes(member, "the member")?;
            match (kind.as_str(), score) {
                ("zset" | "none", Some(score)) => {
                    let parsed = score
                        .trim()
                        .parse::<f64>()
                        .map_err(|_| negative(format!("'{score}' is not a valid score")))?;
                    if !parsed.is_finite() {
                        return Err(negative(format!("'{score}' is not a valid score")));
                    }
                    let added: i64 = redis::cmd("ZADD")
                        .arg(key)
                        .arg(score.as_str())
                        .arg(&member_bytes)
                        .query(conn)?;
                    Ok(added)
                }
                ("zset", None) => Err(negative("a sorted-set member needs a score")),
                ("set", None) | ("none", None) => {
                    let added: i64 = redis::cmd("SADD").arg(key).arg(&member_bytes).query(conn)?;
                    Ok(added)
                }
                ("set", Some(_)) => Err(negative("a set member has no score")),
                _ => Err(negative(format!(
                    "the key holds a {kind}, not a set or a sorted set"
                ))),
            }
        }
        RedisEditAction::RemoveMember { member, anchor } => {
            let kind = kind_of(conn, key)?;
            let member_bytes = scalar_bytes(member, "the member")?;
            match kind.as_str() {
                "set" => {
                    let removed: i64 =
                        redis::cmd("SREM").arg(key).arg(&member_bytes).query(conn)?;
                    Ok(removed)
                }
                "zset" => {
                    let current: Option<String> = redis::cmd("ZSCORE")
                        .arg(key)
                        .arg(&member_bytes)
                        .query(conn)?;
                    if let Some(expected) = anchor {
                        let found = match &current {
                            Some(score) => RedisScalar::text(score.clone()),
                            None => RedisScalar::Nil,
                        };
                        if &found != expected {
                            return Err(anchor_error(expected, &found));
                        }
                    }
                    let removed: i64 =
                        redis::cmd("ZREM").arg(key).arg(&member_bytes).query(conn)?;
                    Ok(removed)
                }
                _ => Err(negative(format!(
                    "the key holds a {kind}, not a set or a sorted set"
                ))),
            }
        }
        RedisEditAction::Expire { seconds } => {
            if *seconds == 0 {
                return Err(negative("the TTL must be at least one second"));
            }
            let applied: i64 = redis::cmd("EXPIRE").arg(key).arg(*seconds).query(conn)?;
            Ok(applied)
        }
        RedisEditAction::Persist => {
            let applied: i64 = redis::cmd("PERSIST").arg(key).query(conn)?;
            Ok(applied)
        }
        RedisEditAction::Delete => {
            let removed: i64 = redis::cmd("DEL").arg(key).query(conn)?;
            Ok(removed)
        }
    }
}

/// Map a domain error to its own message and a driver error to the labelled
/// form, so a validation or anchor message never gains a misleading engine
/// prefix.
fn command_error(entry: &ConnectionEntry, err: ConnectorError) -> String {
    match err {
        ConnectorError::Other(message) => message,
        other => friendly_error(entry, other),
    }
}

/// One bounded page of the key list; `cursor` continues a previous page.
#[tauri::command]
pub async fn scan_keys(
    config: ConnectionEntry,
    request: RedisScanRequest,
) -> Result<RedisScanPage, String> {
    tauri::async_runtime::spawn_blocking(move || load_scan_page(&config, &request))
        .await
        .map_err(|err| format!("redis scan task failed: {err}"))?
}

/// One bounded page of a single key's value, typed by its kind.
#[tauri::command]
pub async fn inspect_key(
    config: ConnectionEntry,
    request: RedisInspectRequest,
) -> Result<RedisInspectPage, String> {
    tauri::async_runtime::spawn_blocking(move || load_inspect_page(&config, &request))
        .await
        .map_err(|err| format!("redis inspect task failed: {err}"))?
}

/// Apply one edit and return the server's affected count plus the re-read page.
#[tauri::command]
pub async fn edit_key(
    config: ConnectionEntry,
    request: RedisEditRequest,
) -> Result<RedisEditResult, String> {
    tauri::async_runtime::spawn_blocking(move || load_edit_page(&config, &request))
        .await
        .map_err(|err| format!("redis edit task failed: {err}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(text: &str) -> Vec<u8> {
        text.as_bytes().to_vec()
    }

    #[test]
    fn a_utf8_payload_is_text_and_a_non_utf8_one_is_binary() {
        assert_eq!(
            value_scalar(b"hello"),
            RedisScalar::Text {
                text: "hello".to_string()
            }
        );
        let binary = value_scalar(&[0xff, 0x00, 0xfe]);
        assert_eq!(
            binary,
            RedisScalar::Binary {
                byte_length: 3,
                hex: "ff00fe".to_string(),
                truncated: false,
            }
        );
    }

    #[test]
    fn a_binary_value_round_trips_through_its_hex_until_the_preview_caps_it() {
        let raw = [0xffu8, 0x01, 0x80];
        let scalar = value_scalar(&raw);
        assert_eq!(scalar.to_bytes(), Some(raw.to_vec()));

        let long = vec![0xffu8; MAX_BINARY_PREVIEW_BYTES + 10];
        let capped = value_scalar(&long);
        let RedisScalar::Binary {
            byte_length,
            hex,
            truncated,
        } = &capped
        else {
            panic!("a long non-utf8 payload is binary");
        };
        assert_eq!(*byte_length, long.len());
        assert_eq!(hex.len(), MAX_BINARY_PREVIEW_BYTES * 2);
        assert!(*truncated);
        assert_eq!(
            capped.to_bytes(),
            None,
            "a truncated preview must not be usable as a write address"
        );
    }

    #[test]
    fn a_key_is_projected_losslessly_even_when_binary() {
        let raw = vec![0xffu8; MAX_BINARY_PREVIEW_BYTES + 10];
        let scalar = key_scalar(&raw);
        assert_eq!(
            scalar.to_bytes(),
            Some(raw),
            "a key must survive the round trip so it can be inspected and edited"
        );
    }

    #[test]
    fn nil_is_not_text_and_is_not_missing() {
        assert_eq!(scalar_of_reply(RedisValue::Nil), RedisScalar::Nil);
        assert_eq!(missing_page(-2).view, RedisValueView::Missing);
    }

    #[test]
    fn hash_fields_pair_the_flat_scan_reply() {
        let flat = vec![bytes("f1"), bytes("v1"), bytes("f2"), bytes("v2")];
        assert_eq!(
            fields_of(flat),
            vec![
                RedisField {
                    field: RedisScalar::text("f1"),
                    value: RedisScalar::text("v1"),
                },
                RedisField {
                    field: RedisScalar::text("f2"),
                    value: RedisScalar::text("v2"),
                },
            ]
        );
    }

    #[test]
    fn an_odd_flat_scan_reply_drops_its_unpaired_trailing_element() {
        assert_eq!(fields_of(vec![bytes("f1")]), vec![]);
    }

    #[test]
    fn a_zset_keeps_the_score_the_server_formatted() {
        let flat = vec![bytes("alpha"), bytes("1.5"), bytes("beta"), bytes("inf")];
        assert_eq!(
            scored_members(flat),
            vec![
                RedisScoredMember {
                    member: RedisScalar::text("alpha"),
                    score: "1.5".to_string(),
                },
                RedisScoredMember {
                    member: RedisScalar::text("beta"),
                    score: "inf".to_string(),
                },
            ]
        );
    }

    #[test]
    fn stream_entries_read_the_nested_reply() {
        let reply = RedisValue::Array(vec![RedisValue::Array(vec![
            RedisValue::BulkString(bytes("1-0")),
            RedisValue::Array(vec![
                RedisValue::BulkString(bytes("field")),
                RedisValue::BulkString(bytes("value")),
            ]),
        ])]);
        assert_eq!(
            stream_entries(reply).expect("a stream page"),
            vec![RedisStreamEntry {
                id: "1-0".to_string(),
                fields: vec![RedisField {
                    field: RedisScalar::text("field"),
                    value: RedisScalar::text("value"),
                }],
            }]
        );
    }

    #[test]
    fn a_scan_reply_yields_its_cursor_and_keys() {
        let reply = RedisValue::Array(vec![
            RedisValue::BulkString(bytes("42")),
            RedisValue::Array(vec![
                RedisValue::BulkString(bytes("a")),
                RedisValue::BulkString(bytes("b")),
            ]),
        ]);
        let (keys, cursor) = parse_scan_reply(reply).expect("a scan reply");
        assert_eq!(keys, vec![bytes("a"), bytes("b")]);
        assert_eq!(cursor, 42);
    }

    #[test]
    fn the_cursor_codec_round_trips() {
        assert_eq!(parse_cursor(None).unwrap(), (0, 0));
        assert_eq!(parse_cursor(Some("17:3")).unwrap(), (17, 3));
        assert!(parse_cursor(Some("nope")).is_err());
        assert_eq!(parse_cursor(Some(&encode_cursor(9, 4))).unwrap(), (9, 4));
    }

    #[test]
    fn a_page_of_one_batch_that_overshoots_resumes_with_its_skip() {
        let batches = |scan: u64| -> Result<(Vec<Vec<u8>>, u64), ConnectorError> {
            Ok(match scan {
                0 => (vec![bytes("a"), bytes("b"), bytes("c"), bytes("d")], 7),
                7 => (vec![bytes("e"), bytes("f"), bytes("g")], 0),
                _ => (Vec::new(), 0),
            })
        };

        let (page, next) = paginate((0, 0), 3, batches).expect("first page");
        assert_eq!(page, vec![bytes("a"), bytes("b"), bytes("c")]);
        assert_eq!(
            parse_cursor(next.as_deref()).unwrap(),
            (0, 3),
            "the resume re-scans the same batch and skips what the page took"
        );

        let (page, next) = paginate((0, 3), 3, batches).expect("second page");
        assert_eq!(page, vec![bytes("d"), bytes("e"), bytes("f")]);
        assert_eq!(
            parse_cursor(next.as_deref()).unwrap(),
            (7, 2),
            "the second batch overshot too, so the skip moves with it"
        );

        let (page, next) = paginate((7, 2), 3, batches).expect("third page");
        assert_eq!(page, vec![bytes("g")]);
        assert!(next.is_none(), "the scan is exhausted");

        let (page, next) = paginate((0, 0), 10, batches).expect("one page past the end");
        assert_eq!(page.len(), 7);
        assert!(next.is_none());
    }

    #[test]
    fn pagination_never_repeats_a_key_or_loses_one() {
        let batches = |scan: u64| -> Result<(Vec<Vec<u8>>, u64), ConnectorError> {
            Ok(match scan {
                0 => (vec![bytes("a"), bytes("b"), bytes("c")], 1),
                1 => (vec![bytes("d"), bytes("e")], 2),
                2 => (vec![bytes("f")], 0),
                _ => (Vec::new(), 0),
            })
        };

        let mut seen: Vec<Vec<u8>> = Vec::new();
        let mut cursor = (0, 0);
        loop {
            let (mut page, next) = paginate(cursor, 2, batches).expect("a page");
            seen.append(&mut page);
            match next {
                Some(raw) => cursor = parse_cursor(Some(&raw)).unwrap(),
                None => break,
            }
        }
        assert_eq!(
            seen,
            vec![
                bytes("a"),
                bytes("b"),
                bytes("c"),
                bytes("d"),
                bytes("e"),
                bytes("f"),
            ],
            "every key is seen once, in batch order, with no repeat across pages"
        );
    }

    #[test]
    fn an_empty_scan_reports_done_immediately() {
        let batches =
            |_scan: u64| -> Result<(Vec<Vec<u8>>, u64), ConnectorError> { Ok((Vec::new(), 0)) };
        let (page, next) = paginate((0, 0), 100, batches).expect("an empty page");
        assert!(page.is_empty());
        assert!(next.is_none());
    }

    #[test]
    fn the_limit_is_bounded_by_the_backend() {
        assert_eq!(resolve_limit(None), REDIS_PAGE_DEFAULT);
        assert_eq!(resolve_limit(Some(0)), 1);
        assert_eq!(resolve_limit(Some(250)), 250);
        assert_eq!(resolve_limit(Some(u32::MAX)), REDIS_PAGE_MAX);
    }

    #[test]
    fn the_scan_request_is_serialized_with_the_documented_names() {
        let request = RedisScanRequest {
            cursor: Some("0:0".to_string()),
            limit: Some(50),
            pattern: Some("user:*".to_string()),
            key_type: Some("hash".to_string()),
        };
        let json = serde_json::to_string(&request).unwrap();
        assert!(json.contains(r#""match":"user:*""#), "{json}");
        assert!(json.contains(r#""type":"hash""#), "{json}");
        assert!(json.contains(r#""cursor":"0:0""#), "{json}");
        assert!(json.contains(r#""limit":50"#), "{json}");

        let empty: RedisScanRequest = serde_json::from_str("{}").expect("all fields default");
        assert_eq!(empty, RedisScanRequest::default());
    }

    #[test]
    fn a_zset_view_serializes_its_kind_as_zset() {
        let view = RedisValueView::ZSet {
            members: Vec::new(),
            total: 0,
        };
        let value = serde_json::to_value(view).unwrap();
        assert_eq!(value["kind"], "zset");
    }

    #[test]
    fn an_edit_action_carries_its_tag_and_anchor() {
        let action = RedisEditAction::SetField {
            field: RedisScalar::text("f"),
            value: "v".to_string(),
            anchor: Some(RedisScalar::text("old")),
        };
        let value = serde_json::to_value(&action).unwrap();
        assert_eq!(value["action"], "setField");
        assert_eq!(value["anchor"]["kind"], "text");

        let decoded: RedisEditAction =
            serde_json::from_str(r#"{"action":"persist"}"#).expect("a unit action");
        assert_eq!(decoded, RedisEditAction::Persist);
    }
}
