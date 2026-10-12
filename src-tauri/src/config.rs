//! Local connection configuration store — KES-3.
//!
//! Implements the pm-fixed CONTRACT (locked in `backlog.json` 2026-09-23):
//!
//! ```text
//! file: ~/.config/kestrel/connections.json            (Linux v1)
//! shape: {"version":1,"connections":[
//!   {"id":"<uuid>","name":"<string>","engine":"sqlite|mysql|mariadb|redis",
//!    "host":"","port":null,"username":null,"password":null,
//!    "database":null,"path":null}]}
//! ```
//!
//! Rules that follow from the CONTRACT:
//! - `sqlite` uses `path`; the other engines use host/port/username/password/database.
//! - Passwords are **plaintext** in v1 (KES-13 defers encryption, user decision 2026-09-23).
//! - Consumers (e.g. KES-12) read this file directly or receive a DSN via env;
//!   they must not invent a parallel format.
//!
//! Robustness: a missing **or corrupt** file starts the app with an empty store
//! (never a crash); writes are atomic-ish (temp file + rename) so a crash in the
//! middle cannot leave a truncated `connections.json` behind.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use serde::{Deserialize, Serialize};
use tauri::State;
use uuid::Uuid;

use crate::db::{ConnectionConfig as DbConnectionConfig, ConnectorError, connect as db_connect};

/// Supported engines in v1 (SQLite local, MySQL/MariaDB + Redis servers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EngineKind {
    Sqlite,
    MySql,
    MariaDb,
    Redis,
}

impl EngineKind {
    /// Stable string id, identical to the JSON `engine` field and to the
    /// connector `engine_name()` values ("mariadb" maps to the MySQL connector
    /// but keeps its own label so the UI/cards can tell them apart).
    pub fn as_str(self) -> &'static str {
        match self {
            EngineKind::Sqlite => "sqlite",
            EngineKind::MySql => "mysql",
            EngineKind::MariaDb => "mariadb",
            EngineKind::Redis => "redis",
        }
    }
}

/// One saved connection, byte-for-byte the CONTRACT object shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionEntry {
    pub id: String,
    pub name: String,
    pub engine: EngineKind,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub database: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
}

/// Top-level file shape. A future v2 format would bump `version` and add a
/// migration here; unknown versions are treated as empty (see [`ConfigStore`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionsFile {
    pub version: u32,
    #[serde(default)]
    pub connections: Vec<ConnectionEntry>,
}

impl Default for ConnectionsFile {
    fn default() -> Self {
        Self {
            version: 1,
            connections: Vec::new(),
        }
    }
}

impl ConnectionEntry {
    /// Structural validation for the engine's required fields (no network I/O).
    /// Shared by `save_connection` (never store garbage) and by
    /// [`ConnectionEntry::to_db_config`] (never attempt a meaningless connect).
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("connection name is required".to_string());
        }
        match self.engine {
            EngineKind::Sqlite => {
                if self
                    .path
                    .as_deref()
                    .map(str::trim)
                    .is_none_or(str::is_empty)
                {
                    return Err("SQLite connections need a database path".to_string());
                }
            }
            EngineKind::MySql | EngineKind::MariaDb => {
                if self.host.trim().is_empty() {
                    return Err(format!("{} connections need a host", self.engine.as_str()));
                }
            }
            EngineKind::Redis => {
                if self.host.trim().is_empty() {
                    return Err("redis connections need a host".to_string());
                }
                if let Some(db) = self.database.as_deref().filter(|db| !db.trim().is_empty())
                    && db.trim().parse::<i64>().is_err()
                {
                    return Err(
                        "redis database must be an integer (the logical DB index)".to_string()
                    );
                }
            }
        }
        Ok(())
    }

    /// Build the low-level connector config, applying engine defaults:
    /// - MySQL/MariaDB default port 3306, empty user/password/database allowed
    ///   (the server decides; anonymous users and schemaless connects are legal).
    /// - Redis default port 6379, `database` is the logical DB index (default 0).
    pub fn to_db_config(&self) -> Result<DbConnectionConfig, String> {
        self.validate()?;
        match self.engine {
            EngineKind::Sqlite => Ok(DbConnectionConfig::Sqlite {
                path: PathBuf::from(self.path.as_deref().expect("validated: path present")),
            }),
            EngineKind::MySql | EngineKind::MariaDb => Ok(DbConnectionConfig::MySql {
                host: self.host.trim().to_string(),
                port: self.port.unwrap_or(3306),
                user: self.username.as_deref().unwrap_or("").to_string(),
                password: self.password.as_deref().unwrap_or("").to_string(),
                database: self.database.as_deref().unwrap_or("").to_string(),
            }),
            EngineKind::Redis => Ok(DbConnectionConfig::Redis {
                host: self.host.trim().to_string(),
                port: self.port.unwrap_or(6379),
                password: self.password.clone(),
                db_index: self
                    .database
                    .as_deref()
                    .map(|db| db.trim().parse::<i64>())
                    .transpose()
                    .map_err(|_| {
                        "redis database must be an integer (the logical DB index)".to_string()
                    })?
                    .unwrap_or(0),
            }),
        }
    }
}

/// User-facing result of a successful `test_connection`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionTestInfo {
    /// Engine label of the entry ("sqlite" | "mysql" | "mariadb" | "redis").
    pub engine: String,
    pub version: Option<String>,
    pub database: Option<String>,
    pub object_count: usize,
}

/// Resolve the Kestrel config directory (Linux v1).
///
/// The CONTRACT pins `~/.config/kestrel/connections.json`. Resolution order:
/// 1. `$KESTREL_CONFIG_DIR` — override for diagnostics/tests/E2E.
/// 2. `$XDG_CONFIG_HOME/kestrel` — XDG Base Directory when set.
/// 3. `$HOME/.config/kestrel` — the CONTRACT default.
/// 4. Fallback `<system temp dir>/kestrel` — documented: only reachable when
///    both XDG and HOME are unset (headless sandboxes); the app keeps working
///    but data does not survive a reboot there.
///
/// Deliberately *not* `tauri::Manager::app_config_dir()`: that resolves to
/// `~/.config/dev.kestrel.desktop` (bundle identifier) while the CONTRACT
/// requires exactly `~/.config/kestrel/`.
pub fn kestrel_config_dir() -> PathBuf {
    if let Some(over) = std::env::var_os("KESTREL_CONFIG_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(over);
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(xdg).join("kestrel");
    }
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(home).join(".config").join("kestrel");
    }
    std::env::temp_dir().join("kestrel")
}

/// Owns the `connections.json` file. Cheap to clone-construct; managed by Tauri
/// as app state and constructed directly with a temp dir in tests.
#[derive(Debug, Clone)]
pub struct ConfigStore {
    dir: PathBuf,
}

impl ConfigStore {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// The `connections.json` file path for this store.
    pub fn config_file(&self) -> PathBuf {
        self.dir.join("connections.json")
    }

    /// All saved connections, in file order. Missing or corrupt file → empty
    /// (see [`ConfigStore::load_file`]).
    pub fn list(&self) -> Result<Vec<ConnectionEntry>, String> {
        self.load_file().map(|file| file.connections)
    }

    /// Insert or update a connection.
    ///
    /// - `id` empty → a new v4 UUID is generated and the entry appended.
    /// - `id` matching an existing entry → that entry is replaced in place.
    /// - `id` set but unknown → appended as-is (keeps the provided id).
    ///
    /// Returns the entry as persisted (with the final id) so the UI can keep
    /// its row in sync after a create.
    pub fn upsert(&self, mut entry: ConnectionEntry) -> Result<ConnectionEntry, String> {
        entry.validate()?;
        let mut file = self.load_file()?;
        if entry.id.trim().is_empty() {
            entry.id = new_id();
        }
        match file.connections.iter_mut().find(|c| c.id == entry.id) {
            Some(existing) => *existing = entry.clone(),
            None => file.connections.push(entry.clone()),
        }
        self.write_file(&file)?;
        Ok(entry)
    }

    /// Remove a connection by id. Idempotent: deleting an unknown id is Ok
    /// (the UI can refresh without treating a stale row as an error).
    pub fn delete(&self, id: &str) -> Result<(), String> {
        let mut file = self.load_file()?;
        file.connections.retain(|c| c.id != id);
        self.write_file(&file)
    }

    /// Load the file, never crashing on bad content:
    /// - file missing → empty store;
    /// - JSON parse error **or unknown `version`** → empty store (corrupt or
    ///   written by a future Kestrel; both are reset on the next save);
    /// - real I/O errors (permissions, directory conflicts) are surfaced.
    fn load_file(&self) -> Result<ConnectionsFile, String> {
        let path = self.config_file();
        let raw = match std::fs::read(&path) {
            Ok(raw) => raw,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(ConnectionsFile::default());
            }
            Err(err) => return Err(format!("cannot read {}: {err}", path.display())),
        };
        match serde_json::from_slice::<ConnectionsFile>(&raw) {
            Ok(file) if file.version == 1 => Ok(file),
            Ok(_) => {
                eprintln!(
                    "[kestrel] ignored {}: unsupported config version (resetting to v1)",
                    path.display()
                );
                Ok(ConnectionsFile::default())
            }
            Err(_) => {
                eprintln!(
                    "[kestrel] ignored {}: corrupt JSON (starting with an empty store)",
                    path.display()
                );
                Ok(ConnectionsFile::default())
            }
        }
    }

    /// Atomic-ish write: serialize to a temp file in the same directory, then
    /// rename over the target (atomic on the same filesystem on Linux). A crash
    /// mid-write can leave a stray `.tmp` file but never a truncated config.
    fn write_file(&self, file: &ConnectionsFile) -> Result<(), String> {
        static TMP_SEQ: AtomicU32 = AtomicU32::new(0);
        let path = self.config_file();
        let dir = path
            .parent()
            .ok_or_else(|| format!("config path {} has no parent directory", path.display()))?;
        std::fs::create_dir_all(dir)
            .map_err(|err| format!("cannot create config dir {}: {err}", dir.display()))?;
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(
            ".{}.{}.{seq}.tmp",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("config"),
            std::process::id()
        ));
        let contents = serde_json::to_string_pretty(file)
            .map_err(|err| format!("cannot serialize config: {err}"))?;
        std::fs::write(&tmp, contents)
            .map_err(|err| format!("cannot write {}: {err}", tmp.display()))?;
        std::fs::rename(&tmp, &path)
            .map_err(|err| format!("cannot replace {}: {err}", path.display()))
    }
}

/// Generate a UUID v4 for new connections.
///
/// Decision (KES-3): use the `uuid` crate over a hand-rolled id. Rationale:
/// the CONTRACT literally specifies `"<uuid>"`, `uuid::Uuid::new_v4()` is
/// audited/standard, and its only dependency (`getrandom`) is already in the
/// tree via `tauri` — so this adds **zero new transitive dependencies**.
fn new_id() -> String {
    Uuid::new_v4().to_string()
}

/// Map a connector error into a short, user-facing message. The engine label
/// is kept as a prefix; driver messages ("Connection refused", access-denied,
/// "unable to open database file") are already readable and pass through.
/// Shared by `run_connection_test` (KES-3) and `db::schema::load_schema`
/// (KES-4) so both commands produce the same error style.
pub(crate) fn friendly_error(entry: &ConnectionEntry, err: ConnectorError) -> String {
    let label = entry.engine.as_str();
    match err {
        ConnectorError::Sqlite(e) => {
            let path = entry
                .path
                .as_deref()
                .map(|p| format!(" (path: {p})"))
                .unwrap_or_default();
            format!("{label}: {e}{path}")
        }
        ConnectorError::MySql(e) => format!("{label}: {e}"),
        ConnectorError::Redis(e) => format!("{label}: {e}"),
        ConnectorError::Other(msg) => format!("{label}: {msg}"),
    }
}

/// Open a connector for `entry` and ask it for metadata. Pure logic (no Tauri)
/// so unit tests and E2E tests exercise the exact path the command runs.
pub fn run_connection_test(entry: &ConnectionEntry) -> Result<ConnectionTestInfo, String> {
    let db_config = entry.to_db_config()?;
    let mut connector = db_connect(db_config).map_err(|err| friendly_error(entry, err))?;
    let meta = connector
        .metadata()
        .map_err(|err| friendly_error(entry, err))?;
    Ok(ConnectionTestInfo {
        // Use the *entry* engine label ("mariadb" stays "mariadb" even though
        // the connector reports "mysql", matching what the user configured).
        engine: entry.engine.as_str().to_string(),
        version: meta.version,
        database: meta.database,
        object_count: meta.object_count,
    })
}

// ---------------------------------------------------------------------------
// Tauri commands — registered in `lib.rs`.
// ---------------------------------------------------------------------------

/// List all saved connections.
#[tauri::command]
pub fn list_connections(store: State<'_, ConfigStore>) -> Result<Vec<ConnectionEntry>, String> {
    store.list()
}

/// Save (create or update by id) a connection. Returns the persisted entry.
#[tauri::command]
pub fn save_connection(
    store: State<'_, ConfigStore>,
    config: ConnectionEntry,
) -> Result<ConnectionEntry, String> {
    store.upsert(config)
}

/// Delete a connection by id. Idempotent.
#[tauri::command]
pub fn delete_connection(store: State<'_, ConfigStore>, id: String) -> Result<(), String> {
    store.delete(&id)
}

/// Test a connection against its engine and return metadata (engine version,
/// database, object count). Runs on a blocking thread pool so the UI never
/// freezes on a slow/unreachable server.
#[tauri::command]
pub async fn test_connection(config: ConnectionEntry) -> Result<ConnectionTestInfo, String> {
    tauri::async_runtime::spawn_blocking(move || run_connection_test(&config))
        .await
        .map_err(|err| format!("connection test task failed: {err}"))?
}

/// Why importing a connection file failed, by stage. `Display` is the message
/// the UI shows unchanged, so the command and the unit tests share one wording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportError {
    Read(String),
    Parse(String),
    Schema(String),
    Duplicate(String),
    Save(String),
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImportError::Read(msg) => write!(f, "cannot read import file: {msg}"),
            ImportError::Parse(msg) => write!(f, "import file is not valid JSON: {msg}"),
            ImportError::Schema(msg) | ImportError::Duplicate(msg) | ImportError::Save(msg) => {
                write!(f, "{msg}")
            }
        }
    }
}

/// The import file's fields, all optional: the required ones are enforced per
/// engine after deserialization, so a missing field reports exactly what is
/// missing instead of a generic serde error. Unknown keys are ignored
/// (forward compatibility), including `id` — an import is always a NEW
/// connection, the store generates the uuid (see ADR-009).
#[derive(Deserialize)]
struct ImportPayload {
    engine: String,
    name: Option<String>,
    host: Option<String>,
    port: Option<serde_json::Value>,
    username: Option<String>,
    password: Option<String>,
    database: Option<serde_json::Value>,
    path: Option<String>,
}

/// Parse one connection from the JSON text of an import file.
///
/// The file mirrors the ConnectionForm CONTRACT, engine-driven: sqlite →
/// name + path; mysql/mariadb → name + host + port + username + password +
/// database; redis → name + host + port + password + database (the logical
/// index). Text fields are trimmed like the form trims them; a blank optional
/// field becomes unset, an absent port means the engine default (3306/6379)
/// at connect time, and the redis index defaults to 0. Validation reuses
/// [`ConnectionEntry::validate`], so the import accepts exactly what
/// `save_connection` accepts.
fn parse_connection_json(input: &str) -> Result<ConnectionEntry, ImportError> {
    let payload: ImportPayload =
        serde_json::from_str(input).map_err(|err| ImportError::Parse(err.to_string()))?;
    let engine = match payload.engine.trim() {
        "sqlite" => EngineKind::Sqlite,
        "mysql" => EngineKind::MySql,
        "mariadb" => EngineKind::MariaDb,
        "redis" => EngineKind::Redis,
        other => {
            return Err(ImportError::Schema(format!(
                "unsupported engine \"{other}\" (expected sqlite, mysql, mariadb or redis)"
            )));
        }
    };
    let port = match payload.port {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::Number(number)) => match number.as_u64() {
            Some(valid) if (1..=65535).contains(&valid) => Some(valid as u16),
            _ => return Err(ImportError::Schema(invalid_port_message())),
        },
        Some(_) => return Err(ImportError::Schema(invalid_port_message())),
    };
    let database = match engine {
        EngineKind::Redis => match payload.database {
            None | Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::String(value)) => trim_to_option(&value),
            Some(serde_json::Value::Number(number)) => Some(number.to_string()),
            Some(_) => {
                return Err(ImportError::Schema(
                    "redis database must be a string or an integer index".to_string(),
                ));
            }
        },
        _ => match payload.database {
            None | Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::String(value)) => trim_to_option(&value),
            Some(_) => return Err(ImportError::Schema("database must be a string".to_string())),
        },
    };
    let entry = ConnectionEntry {
        id: String::new(),
        name: payload
            .name
            .as_deref()
            .map(str::trim)
            .unwrap_or_default()
            .to_string(),
        engine,
        host: payload
            .host
            .as_deref()
            .map(str::trim)
            .unwrap_or_default()
            .to_string(),
        port,
        username: payload.username.as_deref().and_then(trim_to_option),
        password: payload.password.as_deref().and_then(trim_to_option),
        database,
        path: payload.path.as_deref().and_then(trim_to_option),
    };
    entry.validate().map_err(ImportError::Schema)?;
    Ok(entry)
}

fn invalid_port_message() -> String {
    "port must be an integer between 1 and 65535".to_string()
}

/// Trim like ConnectionForm's `toTrimmed`: whitespace-only optional text
/// becomes unset, everything else keeps its trimmed value.
fn trim_to_option(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// The redis logical index a database field connects to: absent/blank means 0,
/// mirroring [`ConnectionEntry::to_db_config`].
fn redis_index(database: Option<&str>) -> i64 {
    database
        .map(str::trim)
        .and_then(|db| db.parse().ok())
        .unwrap_or(0)
}

/// Reject an import that would collide with a saved connection: same name,
/// same sqlite path, or the same server target (host + effective port +
/// database/index, with the engine's default port and redis index 0 applied
/// exactly like `to_db_config` applies them at connect time).
fn check_duplicate(
    existing: &[ConnectionEntry],
    candidate: &ConnectionEntry,
) -> Result<(), ImportError> {
    if existing.iter().any(|conn| conn.name == candidate.name) {
        return Err(ImportError::Duplicate(format!(
            "a connection named \"{}\" already exists",
            candidate.name
        )));
    }
    match candidate.engine {
        EngineKind::Sqlite => {
            let path = candidate.path.as_deref().unwrap_or("").trim();
            if existing
                .iter()
                .any(|conn| conn.engine == EngineKind::Sqlite && conn.path.as_deref() == Some(path))
            {
                return Err(ImportError::Duplicate(format!(
                    "a sqlite connection for \"{path}\" already exists"
                )));
            }
        }
        EngineKind::MySql | EngineKind::MariaDb => {
            let port = candidate.port.unwrap_or(3306);
            let database = candidate.database.as_deref().unwrap_or("");
            if existing.iter().any(|conn| {
                matches!(conn.engine, EngineKind::MySql | EngineKind::MariaDb)
                    && conn.host == candidate.host
                    && conn.port.unwrap_or(3306) == port
                    && conn.database.as_deref().unwrap_or("") == database
            }) {
                return Err(ImportError::Duplicate(format!(
                    "a {} connection to {} already exists",
                    candidate.engine.as_str(),
                    server_target(&candidate.host, port, database)
                )));
            }
        }
        EngineKind::Redis => {
            let port = candidate.port.unwrap_or(6379);
            let index = redis_index(candidate.database.as_deref());
            if existing.iter().any(|conn| {
                conn.engine == EngineKind::Redis
                    && conn.host == candidate.host
                    && conn.port.unwrap_or(6379) == port
                    && redis_index(conn.database.as_deref()) == index
            }) {
                return Err(ImportError::Duplicate(format!(
                    "a redis connection to {} already exists",
                    server_target(&candidate.host, port, &index.to_string())
                )));
            }
        }
    }
    Ok(())
}

fn server_target(host: &str, port: u16, database: &str) -> String {
    if database.is_empty() {
        format!("{host}:{port}")
    } else {
        format!("{host}:{port}/{database}")
    }
}

/// Save a parsed import after the duplicate check; the store is untouched on
/// any error. Shared by [`import_connection_file`] and the unit tests.
fn import_entry(
    store: &ConfigStore,
    entry: ConnectionEntry,
) -> Result<ConnectionEntry, ImportError> {
    let existing = store
        .list()
        .map_err(|err| ImportError::Save(format!("cannot list saved connections: {err}")))?;
    check_duplicate(&existing, &entry)?;
    store
        .upsert(entry)
        .map_err(|err| ImportError::Save(format!("cannot save the connection: {err}")))
}

/// Read an import file and save the connection it describes, exactly the
/// sequence the `import_connection` command runs.
fn import_connection_file(store: &ConfigStore, path: &str) -> Result<ConnectionEntry, ImportError> {
    let raw =
        std::fs::read_to_string(path).map_err(|err| ImportError::Read(format!("{path}: {err}")))?;
    let entry = parse_connection_json(&raw)?;
    import_entry(store, entry)
}

/// Import a connection from a JSON file the user picked through the native
/// dialog plugin. Reads the file in Rust, parses and validates it per engine,
/// rejects duplicates against the saved store and saves via the same upsert
/// path as `save_connection`; the persisted entry (fresh uuid) is returned.
#[tauri::command]
pub fn import_connection(
    store: State<'_, ConfigStore>,
    path: String,
) -> Result<ConnectionEntry, String> {
    import_connection_file(store.inner(), &path).map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(tag: &str) -> (ConfigStore, PathBuf) {
        let dir = std::env::temp_dir().join(format!("kestrel-config-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        (ConfigStore::new(dir.clone()), dir)
    }

    fn entry(name: &str, engine: EngineKind) -> ConnectionEntry {
        ConnectionEntry {
            id: String::new(),
            name: name.to_string(),
            engine,
            host: String::new(),
            port: None,
            username: None,
            password: None,
            database: None,
            path: None,
        }
    }

    fn mysql_entry(name: &str) -> ConnectionEntry {
        ConnectionEntry {
            host: "127.0.0.1".to_string(),
            port: None,
            username: Some("kestrel".to_string()),
            password: Some("kestrel".to_string()),
            database: Some("kestrel_test".to_string()),
            ..entry(name, EngineKind::MySql)
        }
    }

    fn sqlite_entry(name: &str, path: &str) -> ConnectionEntry {
        ConnectionEntry {
            path: Some(path.to_string()),
            ..entry(name, EngineKind::Sqlite)
        }
    }

    #[test]
    fn crud_round_trip_on_temp_dir() {
        let (store, dir) = temp_store("crud");

        assert_eq!(
            store.list().expect("empty list"),
            Vec::<ConnectionEntry>::new()
        );

        // Create: id is generated.
        let saved_a = store.upsert(mysql_entry("alpha")).expect("upsert alpha");
        assert!(
            !saved_a.id.is_empty(),
            "id must be generated for new entries"
        );
        let id_a = saved_a.id.clone();

        let saved_b = store
            .upsert(sqlite_entry("beta", "/tmp/beta.db"))
            .expect("upsert beta");
        assert_ne!(saved_a.id, saved_b.id, "ids must be unique");

        assert_eq!(store.list().expect("list").len(), 2);

        // Update by id: same id, same count, changed fields.
        let mut updated = saved_a.clone();
        updated.name = "alpha-2".to_string();
        updated.port = Some(3307);
        updated.database = Some("other_db".to_string());
        let saved = store.upsert(updated).expect("upsert update");
        assert_eq!(saved.id, id_a);
        let list = store.list().expect("list");
        assert_eq!(list.len(), 2, "update must not grow the list");
        assert_eq!(list[0].name, "alpha-2");
        assert_eq!(list[0].port, Some(3307));

        // Delete + idempotent re-delete.
        store.delete(&saved_b.id).expect("delete beta");
        assert_eq!(store.list().expect("list").len(), 1);
        store.delete(&saved_b.id).expect("idempotent delete");
        assert_eq!(store.list().expect("list").len(), 1);

        // Persistence: a fresh store over the same dir sees the same data.
        let reloaded = ConfigStore::new(dir.clone());
        assert_eq!(reloaded.list().expect("reload").len(), 1);
        assert_eq!(reloaded.list().expect("reload")[0].name, "alpha-2");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn missing_file_starts_empty_and_first_save_writes_contract_shape() {
        let (store, dir) = temp_store("missing");
        assert_eq!(store.list().expect("empty"), Vec::<ConnectionEntry>::new());

        let saved = store
            .upsert(mysql_entry("svc"))
            .expect("upsert on fresh store");
        let raw = std::fs::read_to_string(store.config_file()).expect("file written");

        // Re-parse as a generic JSON tree and pin the CONTRACT field names.
        let value: serde_json::Value = serde_json::from_str(&raw).expect("valid JSON");
        assert_eq!(value["version"], 1);
        let conn = &value["connections"][0];
        assert_eq!(conn["id"], saved.id);
        assert_eq!(conn["name"], "svc");
        assert_eq!(conn["engine"], "mysql");
        assert_eq!(conn["host"], "127.0.0.1");
        assert!(conn["port"].is_null());
        assert_eq!(conn["username"], "kestrel");
        assert_eq!(conn["password"], "kestrel");
        assert_eq!(conn["database"], "kestrel_test");
        assert!(conn["path"].is_null());
        // Exactly the CONTRACT keys, no extras (order is a BTreeMap artifact of
        // serde_json::Value — compare as sorted sets).
        let mut keys: Vec<&str> = conn
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec![
                "database", "engine", "host", "id", "name", "password", "path", "port", "username"
            ]
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn corrupt_file_recovers_to_empty_without_crashing() {
        let (store, dir) = temp_store("corrupt");
        std::fs::write(store.config_file(), b"{ this is not valid json !!").expect("write garbage");

        assert_eq!(
            store.list().expect("recover"),
            Vec::<ConnectionEntry>::new()
        );

        // The next save replaces the garbage file with valid JSON.
        store
            .upsert(sqlite_entry("ok", "/tmp/whatever.db"))
            .expect("save after corrupt");
        let file: ConnectionsFile =
            serde_json::from_str(&std::fs::read_to_string(store.config_file()).expect("read"))
                .expect("file repaired");
        assert_eq!(file.version, 1);
        assert_eq!(file.connections.len(), 1);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn unknown_version_is_treated_as_empty() {
        let (store, dir) = temp_store("version");
        std::fs::write(
            store.config_file(),
            r#"{"version":99,"connections":[{"id":"x","name":"n","engine":"sqlite"}]}"#,
        )
        .expect("write future-version file");

        assert_eq!(
            store.list().expect("future version is empty"),
            Vec::<ConnectionEntry>::new()
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn engine_specific_field_validation() {
        // sqlite: path required.
        let no_path = entry("sqlite-no-path", EngineKind::Sqlite);
        assert!(no_path.validate().unwrap_err().contains("path"));

        // mysql/mariadb: host required.
        let no_host = entry("mysql-no-host", EngineKind::MySql);
        assert!(no_host.validate().unwrap_err().contains("host"));
        let no_host = entry("mariadb-no-host", EngineKind::MariaDb);
        assert!(no_host.validate().unwrap_err().contains("host"));

        // redis: host required + database must be an integer index.
        let no_host = entry("redis-no-host", EngineKind::Redis);
        assert!(no_host.validate().unwrap_err().contains("host"));
        let bad_db = ConnectionEntry {
            host: "127.0.0.1".to_string(),
            database: Some("not-a-number".to_string()),
            ..entry("redis-bad-db", EngineKind::Redis)
        };
        assert!(bad_db.validate().unwrap_err().contains("integer"));

        // name required.
        assert!(
            entry("  ", EngineKind::Sqlite)
                .validate()
                .unwrap_err()
                .contains("name")
        );

        // Valid entries pass.
        assert!(mysql_entry("ok").validate().is_ok());
        assert!(sqlite_entry("ok", "/tmp/a.db").validate().is_ok());
        let redis_ok = ConnectionEntry {
            host: "127.0.0.1".to_string(),
            database: Some("3".to_string()),
            ..entry("redis-ok", EngineKind::Redis)
        };
        assert!(redis_ok.validate().is_ok());
    }

    #[test]
    fn to_db_config_applies_engine_defaults() {
        // mysql default port 3306.
        let mysql = mysql_entry("defaults");
        let config = mysql.to_db_config().expect("mysql config");
        assert!(matches!(
            config,
            DbConnectionConfig::MySql { port: 3306, .. }
        ));

        // redis default port 6379, database "2" → db_index 2, None → 0.
        let redis = ConnectionEntry {
            host: "127.0.0.1".to_string(),
            database: Some("2".to_string()),
            ..entry("redis", EngineKind::Redis)
        };
        assert!(matches!(
            redis.to_db_config().expect("redis config"),
            DbConnectionConfig::Redis {
                port: 6379,
                db_index: 2,
                ..
            }
        ));
        let redis_no_db = ConnectionEntry {
            host: "127.0.0.1".to_string(),
            ..entry("redis", EngineKind::Redis)
        };
        assert!(matches!(
            redis_no_db.to_db_config().expect("redis config"),
            DbConnectionConfig::Redis { db_index: 0, .. }
        ));

        // sqlite path passthrough.
        let sqlite = sqlite_entry("sqlite", "/tmp/x.db");
        assert!(matches!(
            sqlite.to_db_config().expect("sqlite config"),
            DbConnectionConfig::Sqlite { path } if path == *"/tmp/x.db"
        ));
    }

    /// `run_connection_test` on a real (temp) SQLite file: Ok + version, and
    /// the entry engine label is preserved.
    #[test]
    fn test_connection_sqlite_file_ok() {
        // Distinct dir name from the db::sqlite tests (`kestrel-sqlite-test-*`)
        // so parallel runs don't delete each other's probe files.
        let dir = std::env::temp_dir().join(format!(
            "kestrel-config-sqlite-probe-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let db_path = dir.join("probe.db");
        let _ = std::fs::remove_file(&db_path);

        let result = run_connection_test(&sqlite_entry("probe", db_path.to_str().unwrap()))
            .expect("sqlite connects");
        assert_eq!(result.engine, "sqlite");
        assert!(
            result
                .version
                .as_deref()
                .is_some_and(|v| v.starts_with('3')),
            "sqlite_version expected 3.x, got {:?}",
            result.version
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    /// `run_connection_test` failure paths stay readable and never panic.
    #[test]
    fn test_connection_failure_messages_are_clear() {
        // sqlite: nonexistent parent dir.
        let bad = sqlite_entry("bad", "/nonexistent-kestrel/x/y/probe.db");
        let err = run_connection_test(&bad).expect_err("missing path must fail");
        assert!(err.contains("sqlite"), "engine label present: {err}");
        assert!(err.contains("x/y/probe.db"), "path context present: {err}");

        // mysql: closed localhost port → "refused" readable message.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let closed_port = listener.local_addr().expect("addr").port();
        drop(listener);
        let mysql_bad = ConnectionEntry {
            port: Some(closed_port),
            ..mysql_entry("bad-mysql")
        };
        let err = run_connection_test(&mysql_bad).expect_err("closed port must fail");
        assert!(err.contains("mysql"), "engine label present: {err}");
        assert!(
            err.to_lowercase().contains("refused"),
            "expected connection refusal, got: {err}"
        );

        // redis: same closed-port approach.
        let redis_bad = ConnectionEntry {
            port: Some(closed_port),
            host: "127.0.0.1".to_string(),
            ..entry("bad-redis", EngineKind::Redis)
        };
        let err = run_connection_test(&redis_bad).expect_err("closed port must fail");
        assert!(err.contains("redis"), "engine label present: {err}");
        assert!(
            err.to_lowercase().contains("refused"),
            "expected connection refusal, got: {err}"
        );
    }

    /// The config directory resolver follows XDG/HOME and respects the override.
    #[test]
    fn config_dir_resolution() {
        // Guard RAII (KES-17): restaura HOME/XDG_CONFIG_HOME/KESTREL_CONFIG_DIR
        // al salir del test, aunque falle — paralelo-safe con el resto de tests
        // del binario (antes dejaba HOME borrado y python::config_path_falls_
        // back_to_home paniqueba bajo el runner paralelo de cargo test).
        let _guard =
            crate::test_env::EnvGuard::capture(&["KESTREL_CONFIG_DIR", "XDG_CONFIG_HOME", "HOME"]);
        let override_dir = std::env::temp_dir().join("kestrel-cfg-override");
        // SAFETY: el guard restaura las tres variables al salir del test.
        unsafe {
            std::env::set_var("KESTREL_CONFIG_DIR", &override_dir);
        }
        assert_eq!(kestrel_config_dir(), override_dir);
        unsafe {
            std::env::remove_var("KESTREL_CONFIG_DIR");
        }

        // XDG takes precedence over HOME when both are set.
        unsafe {
            std::env::set_var("XDG_CONFIG_HOME", "/tmp/kestrel-xdg");
            std::env::set_var("HOME", "/tmp/kestrel-home");
        }
        assert_eq!(
            kestrel_config_dir(),
            PathBuf::from("/tmp/kestrel-xdg").join("kestrel")
        );
        unsafe {
            std::env::remove_var("XDG_CONFIG_HOME");
        }

        // Without XDG → HOME/.config/kestrel.
        assert_eq!(
            kestrel_config_dir(),
            PathBuf::from("/tmp/kestrel-home")
                .join(".config")
                .join("kestrel")
        );
        unsafe {
            std::env::remove_var("HOME");
        }
        // `_guard` restaura el entorno original al salir (incluido HOME).
    }
}
