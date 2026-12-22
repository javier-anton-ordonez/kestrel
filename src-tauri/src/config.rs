//! Local connection configuration store — KES-3.
//!
//! Implements the pm-fixed CONTRACT (locked in `backlog.json` 2026-09-23):
//!
//! ```text
//! file: ~/.config/kestrel/connections.json            (Linux v1)
//! shape: {"version":1,"connections":[
//!   {"id":"<uuid>","name":"<string>","engine":"sqlite|mysql|mariadb|redis",
//!    "host":"","port":null,"username":null,"password":null,
//!    "database":null,"path":null,"passwordStored":false}]}
//! ```
//!
//! Rules that follow from the CONTRACT:
//! - `sqlite` uses `path`; the other engines use host/port/username/password/database.
//! - Passwords are **plaintext** until a credential-vault method is chosen
//!   (KES-13): with a method active the password is stripped on save, filled
//!   back on read, and `passwordStored` records that a secret exists so a
//!   locked vault is still visible to the UI. Rationale in
//!   `docs/adr-016-credential-vault.md`.
//! - Consumers (e.g. KES-12) read this file directly or receive a DSN via env;
//!   they must not invent a parallel format.
//!
//! Robustness: a missing **or corrupt** file starts the app with an empty store
//! (never a crash); writes are atomic-ish (temp file + rename) so a crash in the
//! middle cannot leave a truncated `connections.json` behind.
//!
//! KES-45 extends the same file with a `recents` list (connection ids, most
//! recent first, at most [`MAX_RECENTS`]), so the home's Recents row survives a
//! restart. The key is `serde(default)`: a file written before KES-45 loads
//! unchanged and starts with no recents. Rationale in
//! `docs/adr-010-recents-store.md`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use serde::{Deserialize, Serialize};
use tauri::State;
use uuid::Uuid;

use crate::db::{ConnectionConfig as DbConnectionConfig, ConnectorError, connect as db_connect};
use crate::vault::{Vault, VaultError, VaultState, mask_password};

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
    /// True when the password lives in the credential vault (KES-13) rather
    /// than in this file: the flag survives a locked vault, so the UI can tell
    /// "no password" apart from "a password exists but is locked away".
    #[serde(default)]
    pub password_stored: bool,
}

/// Number of recently opened connections the store keeps. Opening one moves it
/// to the front; the tail beyond this cap is dropped.
const MAX_RECENTS: usize = 5;

/// Top-level file shape. A future v2 format would bump `version` and add a
/// migration here; unknown versions are treated as empty (see [`ConfigStore`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionsFile {
    pub version: u32,
    #[serde(default)]
    pub connections: Vec<ConnectionEntry>,
    /// Ids of the recently opened connections, most recent first, at most
    /// [`MAX_RECENTS`] and never repeated. Absent in a file written before
    /// KES-45 (defaults to empty).
    #[serde(default)]
    pub recents: Vec<String>,
}

impl Default for ConnectionsFile {
    fn default() -> Self {
        Self {
            version: 1,
            connections: Vec::new(),
            recents: Vec::new(),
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

    /// Remove a connection by id, and the recent entry it owned. Idempotent:
    /// deleting an unknown id is Ok (the UI can refresh without treating a
    /// stale row as an error).
    pub fn delete(&self, id: &str) -> Result<(), String> {
        let mut file = self.load_file()?;
        file.connections.retain(|c| c.id != id);
        file.recents.retain(|recent| recent != id);
        self.write_file(&file)
    }

    /// The recently opened connections, most-recent-first. An id that no longer
    /// matches a saved connection is skipped, so a hand-edited or foreign id
    /// can never reach the UI. Read-only: resolving never rewrites the file.
    pub fn list_recents(&self) -> Result<Vec<ConnectionEntry>, String> {
        let file = self.load_file()?;
        Ok(resolve_recents(&file))
    }

    /// Move `id` to the front of the recent list and persist it: any earlier
    /// occurrence is removed first (no repeats) and the tail is capped at
    /// [`MAX_RECENTS`]. An id with no saved connection is rejected, so a stored
    /// recent never dangles. Resolves with the list as it now stands.
    pub fn touch_recent(&self, id: &str) -> Result<Vec<ConnectionEntry>, String> {
        let mut file = self.load_file()?;
        if !file.connections.iter().any(|conn| conn.id == id) {
            return Err(format!("no saved connection with id {id}"));
        }
        file.recents.retain(|recent| recent != id);
        file.recents.insert(0, id.to_string());
        file.recents.truncate(MAX_RECENTS);
        self.write_file(&file)?;
        Ok(resolve_recents(&file))
    }

    /// Move every plaintext password in `connections.json` into the vault and
    /// flag the entries as stored, in a single write at the end. Refused while
    /// no method is chosen (there would be nowhere to move them) and
    /// idempotent: a second run finds no plaintext and writes nothing, so
    /// declining or repeating the migration can never corrupt the file.
    pub fn migrate_plaintext(&self, vault: &Vault) -> Result<usize, VaultError> {
        if vault.method().is_none() {
            return Err(VaultError::MethodUnavailable);
        }
        let mut file = self.load_file().map_err(VaultError::Io)?;
        let mut migrated = 0;
        for entry in file.connections.iter_mut() {
            if let Some(password) = entry.password.take() {
                vault.store(&entry.id, &password)?;
                entry.password_stored = true;
                migrated += 1;
            }
        }
        if migrated > 0 {
            self.write_file(&file).map_err(VaultError::Io)?;
        }
        Ok(migrated)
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

/// Resolve the stored recent ids against the saved connections, keeping the
/// stored order and dropping every id without a matching connection.
fn resolve_recents(file: &ConnectionsFile) -> Vec<ConnectionEntry> {
    file.recents
        .iter()
        .filter_map(|id| file.connections.iter().find(|conn| conn.id == *id).cloned())
        .collect()
}

/// Map a connector error into a short, user-facing message. The engine label
/// is kept as a prefix; driver messages ("Connection refused", access-denied,
/// "unable to open database file") are already readable and pass through.
/// Shared by `run_connection_test` (KES-3) and `db::schema::load_schema`
/// (KES-4) so both commands produce the same error style.
pub(crate) fn friendly_error(entry: &ConnectionEntry, err: ConnectorError) -> String {
    let label = entry.engine.as_str();
    let raw = match err {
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
    };
    mask_password(&raw, entry.password.as_deref().unwrap_or(""))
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

/// Save through the vault: the password is parked in the active method
/// *before* the entry reaches `connections.json`, so no write ever carries
/// plaintext once a method exists. An emptied password field clears a stored
/// secret; a field the UI could not reveal (locked vault) keeps it. With no
/// method chosen the entry travels untouched, exactly as before KES-13.
/// Shared by the `save_connection` command and the unit tests.
pub fn save_with_vault(
    store: &ConfigStore,
    vault: &Vault,
    mut config: ConnectionEntry,
) -> Result<ConnectionEntry, VaultError> {
    if config.id.trim().is_empty() {
        config.id = new_id();
    }
    config.validate().map_err(VaultError::Io)?;
    let persisted_flag = store
        .list()
        .map_err(VaultError::Io)?
        .iter()
        .find(|entry| entry.id == config.id)
        .map(|entry| entry.password_stored)
        .unwrap_or(false);
    if vault.method().is_none() {
        config.password_stored = false;
    } else if config.password.is_some() {
        vault.park(&mut config)?;
    } else if config.password_stored {
        config.password_stored = persisted_flag;
    } else if persisted_flag {
        vault.remove(&config.id)?;
    }
    store.upsert(config).map_err(VaultError::Io)
}

/// Delete the connection first from the vault and then from the store, so a
/// failure can never leave a secret behind with nothing pointing at it.
pub fn delete_with_vault(store: &ConfigStore, vault: &Vault, id: &str) -> Result<(), VaultError> {
    vault.remove(id)?;
    store.delete(id).map_err(VaultError::Io)
}

/// List all saved connections, with every stored password revealed from the
/// vault. Runs on the blocking pool: revealing can talk to the keychain, and
/// a session that prompts for access must not freeze the UI.
#[tauri::command]
pub async fn list_connections(
    store: State<'_, ConfigStore>,
    vault: State<'_, VaultState>,
) -> Result<Vec<ConnectionEntry>, String> {
    let store = store.inner().clone();
    let vault = vault.handle();
    tauri::async_runtime::spawn_blocking(move || {
        let mut entries = store.list()?;
        vault.reveal(&mut entries);
        Ok(entries)
    })
    .await
    .map_err(|err| format!("list task failed: {err}"))?
}

/// Save (create or update by id) a connection. Returns the persisted entry.
#[tauri::command]
pub async fn save_connection(
    store: State<'_, ConfigStore>,
    vault: State<'_, VaultState>,
    config: ConnectionEntry,
) -> Result<ConnectionEntry, VaultError> {
    let store = store.inner().clone();
    let vault = vault.handle();
    tauri::async_runtime::spawn_blocking(move || save_with_vault(&store, &vault, config))
        .await
        .map_err(|err| VaultError::Io(err.to_string()))?
}

/// Delete a connection by id. Idempotent.
#[tauri::command]
pub async fn delete_connection(
    store: State<'_, ConfigStore>,
    vault: State<'_, VaultState>,
    id: String,
) -> Result<(), VaultError> {
    let store = store.inner().clone();
    let vault = vault.handle();
    tauri::async_runtime::spawn_blocking(move || delete_with_vault(&store, &vault, &id))
        .await
        .map_err(|err| VaultError::Io(err.to_string()))?
}

/// The recently opened connections, most-recent-first (bounded, pruned),
/// revealed from the vault like [`list_connections`] so a recent card can be
/// opened directly.
#[tauri::command]
pub async fn list_recents(
    store: State<'_, ConfigStore>,
    vault: State<'_, VaultState>,
) -> Result<Vec<ConnectionEntry>, String> {
    let store = store.inner().clone();
    let vault = vault.handle();
    tauri::async_runtime::spawn_blocking(move || {
        let mut entries = store.list_recents()?;
        vault.reveal(&mut entries);
        Ok(entries)
    })
    .await
    .map_err(|err| format!("list task failed: {err}"))?
}

/// Mark a saved connection as just opened: it moves to the front of Recents.
/// Resolves with the new list so the home updates without a second call.
#[tauri::command]
pub async fn touch_recent(
    store: State<'_, ConfigStore>,
    vault: State<'_, VaultState>,
    id: String,
) -> Result<Vec<ConnectionEntry>, String> {
    let store = store.inner().clone();
    let vault = vault.handle();
    tauri::async_runtime::spawn_blocking(move || {
        let mut entries = store.touch_recent(&id)?;
        vault.reveal(&mut entries);
        Ok(entries)
    })
    .await
    .map_err(|err| format!("recent task failed: {err}"))?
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
            Some(_) => {
                return Err(ImportError::Schema("database must be a string".to_string()));
            }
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
        password_stored: false,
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
/// any error. The password is parked in the vault before the single write, so
/// an import can never leave plaintext behind once a method exists. Shared by
/// [`import_connection_file`] and the unit tests.
fn import_entry(
    store: &ConfigStore,
    vault: Option<&Vault>,
    mut entry: ConnectionEntry,
) -> Result<ConnectionEntry, ImportError> {
    if entry.id.trim().is_empty() {
        entry.id = new_id();
    }
    let existing = store
        .list()
        .map_err(|err| ImportError::Save(format!("cannot list saved connections: {err}")))?;
    check_duplicate(&existing, &entry)?;
    if let Some(vault) = vault {
        vault
            .park(&mut entry)
            .map_err(|err| ImportError::Save(err.to_string()))?;
    }
    store
        .upsert(entry)
        .map_err(|err| ImportError::Save(format!("cannot save the connection: {err}")))
}

/// Read an import file and save the connection it describes, exactly the
/// sequence the `import_connection` command runs.
fn import_connection_file(
    store: &ConfigStore,
    path: &str,
    vault: Option<&Vault>,
) -> Result<ConnectionEntry, ImportError> {
    let raw =
        std::fs::read_to_string(path).map_err(|err| ImportError::Read(format!("{path}: {err}")))?;
    let entry = parse_connection_json(&raw)?;
    import_entry(store, vault, entry)
}

/// Import a connection from a JSON file the user picked through the native
/// dialog plugin. Reads the file in Rust, parses and validates it per engine,
/// rejects duplicates against the saved store and saves via the same upsert
/// path as `save_connection`; the persisted entry (fresh uuid) is returned.
#[tauri::command]
pub async fn import_connection(
    store: State<'_, ConfigStore>,
    vault: State<'_, VaultState>,
    path: String,
) -> Result<ConnectionEntry, VaultError> {
    let store = store.inner().clone();
    let vault = vault.handle();
    tauri::async_runtime::spawn_blocking(move || {
        import_connection_file(&store, &path, Some(&vault))
            .map_err(|err| VaultError::Io(err.to_string()))
    })
    .await
    .map_err(|err| VaultError::Io(err.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::VaultMethod;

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
            password_stored: false,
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
            password_stored: false,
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
    fn recents_move_to_front_dedupe_and_cap() {
        let (store, dir) = temp_store("recents-order");
        let mut ids = Vec::new();
        for name in ["one", "two", "three", "four", "five", "six"] {
            let saved = store
                .upsert(sqlite_entry(name, &format!("/tmp/{name}.db")))
                .expect("seed");
            ids.push(saved.id);
        }

        for id in &ids {
            store.touch_recent(id).expect("touch");
        }

        let recents = store.list_recents().expect("list recents");
        assert_eq!(recents.len(), MAX_RECENTS, "the list is capped");
        assert_eq!(
            recents.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            vec!["six", "five", "four", "three", "two"],
            "most-recent-first, oldest dropped past the cap"
        );

        store.touch_recent(&ids[4]).expect("re-touch an older id");
        let recents = store.list_recents().expect("list recents");
        assert_eq!(
            recents.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            vec!["five", "six", "four", "three", "two"],
            "a re-touched id moves to the front"
        );
        assert_eq!(
            recents.iter().filter(|c| c.id == ids[4]).count(),
            1,
            "a re-touched id is not repeated"
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn recents_prune_deleted_and_unknown_ids() {
        let (store, dir) = temp_store("recents-prune");
        let alpha = store
            .upsert(sqlite_entry("alpha", "/tmp/alpha.db"))
            .expect("alpha");
        let beta = store
            .upsert(sqlite_entry("beta", "/tmp/beta.db"))
            .expect("beta");
        store.touch_recent(&alpha.id).expect("touch alpha");
        store.touch_recent(&beta.id).expect("touch beta");

        store.delete(&alpha.id).expect("delete alpha");
        let recents = store.list_recents().expect("list recents");
        assert_eq!(recents.len(), 1);
        assert_eq!(recents[0].id, beta.id, "the deleted connection is gone");

        let file = store.config_file();
        let mut raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).expect("read")).expect("parse");
        assert_eq!(
            raw["recents"],
            serde_json::json!([beta.id.clone()]),
            "delete dropped the id from the stored list"
        );

        raw["recents"] = serde_json::json!(["ghost", beta.id.clone()]);
        std::fs::write(&file, raw.to_string()).expect("write a dangling id");
        let recents = store.list_recents().expect("list recents");
        assert_eq!(
            recents.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            vec!["beta"],
            "an id with no saved connection is skipped"
        );

        let after: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).expect("read")).expect("parse");
        assert_eq!(
            after["recents"],
            serde_json::json!(["ghost", beta.id.clone()]),
            "resolving is read-only: the dangling id is still in the file"
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn recents_store_written_before_the_key_still_loads() {
        let (store, dir) = temp_store("recents-backcompat");
        std::fs::write(
            store.config_file(),
            r#"{"version":1,"connections":[{"id":"c1","name":"legacy","engine":"sqlite","host":"","port":null,"username":null,"password":null,"database":null,"path":"/tmp/legacy.db"}]}"#,
        )
        .expect("write a store without a recents key");

        assert_eq!(
            store.list().expect("list").len(),
            1,
            "connections still load"
        );
        assert_eq!(
            store.list_recents().expect("list recents"),
            Vec::<ConnectionEntry>::new(),
            "an absent recents key means no recents"
        );

        let recents = store
            .touch_recent("c1")
            .expect("touching a legacy connection works");
        assert_eq!(recents.len(), 1);
        assert_eq!(recents[0].name, "legacy");

        let raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(store.config_file()).expect("read"))
                .expect("parse");
        assert_eq!(
            raw["connections"].as_array().expect("array").len(),
            1,
            "the next save keeps the connections"
        );
        assert_eq!(raw["recents"], serde_json::json!(["c1"]));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn touch_unknown_id_leaves_the_store_untouched() {
        let (store, dir) = temp_store("recents-unknown");
        store
            .upsert(sqlite_entry("alpha", "/tmp/alpha.db"))
            .expect("seed");
        let before = std::fs::read_to_string(store.config_file()).expect("read");

        let err = store.touch_recent("missing").expect_err("unknown id");
        assert!(err.contains("missing"), "the error names the id: {err}");
        assert!(store.list_recents().expect("list recents").is_empty());
        assert_eq!(
            std::fs::read_to_string(store.config_file()).expect("read"),
            before,
            "a rejected touch rewrites nothing"
        );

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
                "database",
                "engine",
                "host",
                "id",
                "name",
                "password",
                "passwordStored",
                "path",
                "port",
                "username"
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

    #[test]
    fn parse_sqlite_connection() {
        let entry =
            parse_connection_json(r#"{"engine":"sqlite","name":"local","path":"/tmp/app.db"}"#)
                .expect("sqlite import parses");
        assert_eq!(entry.engine, EngineKind::Sqlite);
        assert_eq!(entry.name, "local");
        assert_eq!(entry.path.as_deref(), Some("/tmp/app.db"));
        assert_eq!(entry.host, "");
        assert_eq!(entry.port, None);
    }

    #[test]
    fn parse_mysql_and_mariadb_connections() {
        let mysql = parse_connection_json(
            r#"{"engine":"mysql","name":"prod","host":"db.internal","port":3307,"username":"root","password":"secret","database":"app"}"#,
        )
        .expect("mysql import parses");
        assert_eq!(mysql.engine, EngineKind::MySql);
        assert_eq!(mysql.host, "db.internal");
        assert_eq!(mysql.port, Some(3307));
        assert_eq!(mysql.username.as_deref(), Some("root"));
        assert_eq!(mysql.password.as_deref(), Some("secret"));
        assert_eq!(mysql.database.as_deref(), Some("app"));

        let mariadb = parse_connection_json(
            r#"{"engine":"mariadb","name":"m","host":"h","username":"u","database":"d"}"#,
        )
        .expect("mariadb import parses");
        assert_eq!(mariadb.engine, EngineKind::MariaDb);
        assert_eq!(
            mariadb.port, None,
            "absent port stays None; the default applies at connect"
        );
    }

    #[test]
    fn parse_redis_connection_accepts_index_as_string_or_number() {
        let redis = parse_connection_json(
            r#"{"engine":"redis","name":"cache","host":"127.0.0.1","password":"pw","database":"2"}"#,
        )
        .expect("redis import parses");
        assert_eq!(redis.engine, EngineKind::Redis);
        assert_eq!(redis.password.as_deref(), Some("pw"));
        assert_eq!(redis.database.as_deref(), Some("2"));

        let numeric = parse_connection_json(
            r#"{"engine":"redis","name":"cache2","host":"127.0.0.1","database":3}"#,
        )
        .expect("numeric index parses");
        assert_eq!(numeric.database.as_deref(), Some("3"));
    }

    #[test]
    fn parse_rejects_unknown_engines() {
        for input in [
            r#"{"engine":"postgres","name":"p","host":"h"}"#,
            r#"{"engine":"MySQL","name":"p","host":"h"}"#,
            r#"{"engine":"","name":"p","host":"h"}"#,
        ] {
            let err = parse_connection_json(input).expect_err("engine must be one of the four");
            assert!(matches!(err, ImportError::Schema(_)), "got {err:?}");
            assert!(err.to_string().contains("unsupported engine"), "got {err}");
        }
    }

    #[test]
    fn parse_rejects_invalid_ports() {
        for port in ["0", "65536", "\"3306\"", "3306.5"] {
            let input = format!(r#"{{"engine":"mysql","name":"p","host":"h","port":{port}}}"#);
            let err = parse_connection_json(&input).expect_err("invalid port must fail");
            assert!(matches!(err, ImportError::Schema(_)), "got {err:?}");
            assert!(err.to_string().contains("port"), "got {err}");
        }
    }

    #[test]
    fn parse_rejects_blank_required_fields() {
        let sqlite_no_path = r#"{"engine":"sqlite","name":"n"}"#;
        let err = parse_connection_json(sqlite_no_path).expect_err("sqlite needs a path");
        assert!(err.to_string().contains("path"), "got {err}");

        let sqlite_blank_path = r#"{"engine":"sqlite","name":"n","path":"  "}"#;
        assert!(parse_connection_json(sqlite_blank_path).is_err());

        let mysql_no_host = r#"{"engine":"mysql","name":"n"}"#;
        let err = parse_connection_json(mysql_no_host).expect_err("mysql needs a host");
        assert!(err.to_string().contains("host"), "got {err}");

        let redis_no_host = r#"{"engine":"redis","name":"n"}"#;
        let err = parse_connection_json(redis_no_host).expect_err("redis needs a host");
        assert!(err.to_string().contains("host"), "got {err}");

        let no_name = r#"{"engine":"sqlite","path":"/tmp/a.db"}"#;
        assert!(parse_connection_json(no_name).is_err());

        let blank_name = r#"{"engine":"mysql","name":"  ","host":"h"}"#;
        assert!(parse_connection_json(blank_name).is_err());
    }

    #[test]
    fn parse_rejects_bad_redis_indexes() {
        let err =
            parse_connection_json(r#"{"engine":"redis","name":"n","host":"h","database":"abc"}"#)
                .expect_err("index must be an integer");
        assert!(matches!(err, ImportError::Schema(_)), "got {err:?}");
        assert!(err.to_string().contains("integer"), "got {err}");

        let err =
            parse_connection_json(r#"{"engine":"redis","name":"n","host":"h","database":true}"#)
                .expect_err("boolean index is not a string or number");
        assert!(matches!(err, ImportError::Schema(_)), "got {err:?}");
    }

    #[test]
    fn parse_trims_text_fields_like_the_form() {
        let entry = parse_connection_json(
            r#"{"engine":"mysql","name":"  shop  ","host":"  db.local  ","username":"  root  ","password":"  ","database":"  app  "}"#,
        )
        .expect("whitespace is normalized");
        assert_eq!(entry.name, "shop");
        assert_eq!(entry.host, "db.local");
        assert_eq!(entry.username.as_deref(), Some("root"));
        assert_eq!(
            entry.password, None,
            "whitespace-only password becomes unset"
        );
        assert_eq!(entry.database.as_deref(), Some("app"));
    }

    #[test]
    fn parse_ignores_unknown_keys() {
        let entry = parse_connection_json(
            r#"{"engine":"sqlite","name":"n","path":"/tmp/a.db","id":"do-not-use","version":2,"color":"blue"}"#,
        )
        .expect("extra keys are ignored");
        assert_eq!(entry.id, "", "the file can never dictate the stored id");
    }

    #[test]
    fn parse_rejects_malformed_json() {
        let err = parse_connection_json(r#"{ this is not json"#).expect_err("malformed");
        assert!(matches!(err, ImportError::Parse(_)), "got {err:?}");
        assert!(err.to_string().contains("not valid JSON"), "got {err}");
    }

    #[test]
    fn parse_rejects_non_string_text_fields() {
        let err = parse_connection_json(r#"{"engine":"mysql","name":42,"host":"h"}"#)
            .expect_err("name must be a string");
        assert!(matches!(err, ImportError::Parse(_)), "got {err:?}");
    }

    #[test]
    fn duplicate_by_name_is_rejected_first() {
        let existing = vec![mysql_entry("shop")];
        let candidate = ConnectionEntry {
            path: Some("/other.db".to_string()),
            ..mysql_entry("shop")
        };
        let err = check_duplicate(&existing, &candidate).expect_err("name collides");
        assert!(err.to_string().contains("shop"), "got {err}");
    }

    #[test]
    fn duplicate_sqlite_path_is_rejected() {
        let existing = vec![sqlite_entry("a", "/tmp/same.db")];
        let candidate = sqlite_entry("b", "/tmp/same.db");
        let err = check_duplicate(&existing, &candidate).expect_err("path collides");
        assert!(err.to_string().contains("/tmp/same.db"), "got {err}");

        let different = sqlite_entry("b", "/tmp/other.db");
        assert!(check_duplicate(&existing, &different).is_ok());
    }

    #[test]
    fn duplicate_mysql_server_target_is_rejected() {
        let existing = vec![ConnectionEntry {
            host: "db.local".to_string(),
            port: None,
            database: Some("app".to_string()),
            ..entry("a", EngineKind::MySql)
        }];
        let same_target = ConnectionEntry {
            host: "db.local".to_string(),
            port: Some(3306),
            database: Some("app".to_string()),
            ..entry("b", EngineKind::MariaDb)
        };
        let err = check_duplicate(&existing, &same_target).expect_err("host+port+db collides");
        assert!(err.to_string().contains("db.local:3306/app"), "got {err}");

        let other_db = ConnectionEntry {
            host: "db.local".to_string(),
            database: Some("other".to_string()),
            ..entry("b", EngineKind::MySql)
        };
        assert!(check_duplicate(&existing, &other_db).is_ok());
    }

    #[test]
    fn duplicate_redis_server_target_is_rejected() {
        let existing = vec![ConnectionEntry {
            host: "cache.local".to_string(),
            port: None,
            database: None,
            ..entry("a", EngineKind::Redis)
        }];
        let same_index = ConnectionEntry {
            host: "cache.local".to_string(),
            port: Some(6379),
            database: Some("0".to_string()),
            ..entry("b", EngineKind::Redis)
        };
        let err = check_duplicate(&existing, &same_index).expect_err("host+port+index collides");
        assert!(err.to_string().contains("cache.local:6379"), "got {err}");

        let other_index = ConnectionEntry {
            host: "cache.local".to_string(),
            database: Some("2".to_string()),
            ..entry("b", EngineKind::Redis)
        };
        assert!(check_duplicate(&existing, &other_index).is_ok());
    }

    #[test]
    fn import_connection_file_saves_and_lists_the_entry() {
        let (store, dir) = temp_store("import-e2e");
        let file = dir.join("conn.json");
        std::fs::write(
            &file,
            r#"{"engine":"sqlite","name":"imported","path":"/tmp/imported.db"}"#,
        )
        .expect("write import file");

        let saved =
            import_connection_file(&store, file.to_str().unwrap(), None).expect("import ok");
        assert!(!saved.id.is_empty(), "the store generated a fresh uuid");
        assert_eq!(saved.name, "imported");
        assert_eq!(store.list().expect("list").len(), 1);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn import_connection_file_unreadable_path_fails_cleanly() {
        let (store, dir) = temp_store("import-unreadable");
        let missing = dir.join("missing.json");
        let err = import_connection_file(&store, missing.to_str().unwrap(), None)
            .expect_err("missing file");
        assert!(matches!(err, ImportError::Read(_)), "got {err:?}");
        assert!(err.to_string().contains("missing.json"), "got {err}");
        assert_eq!(store.list().expect("list").len(), 0, "nothing was saved");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn import_duplicate_leaves_the_store_untouched() {
        let (store, dir) = temp_store("import-dup");
        store.upsert(mysql_entry("shop")).expect("seed");
        let file = dir.join("dup.json");
        std::fs::write(
            &file,
            r#"{"engine":"mysql","name":"shop","host":"other","database":"other"}"#,
        )
        .expect("write import file");

        let err = import_connection_file(&store, file.to_str().unwrap(), None)
            .expect_err("duplicate name");
        assert!(matches!(err, ImportError::Duplicate(_)), "got {err:?}");
        assert_eq!(
            store.list().expect("list").len(),
            1,
            "the duplicate was not saved"
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn connections_json_stores_the_password_in_clear_before_the_vault() {
        let dir = crate::test_env::TempDir::new("kes13-plaintext");
        let store = ConfigStore::new(dir.path().to_path_buf());
        let mut saved = mysql_entry("prod");
        saved.password = Some("s3cr3t-in-clear".to_string());
        store.upsert(saved).expect("save");

        let raw = std::fs::read_to_string(store.config_file()).expect("read");
        assert!(
            raw.contains("s3cr3t-in-clear"),
            "the plaintext KES-13 removes: {raw}"
        );
    }

    fn kes13_vault(dir: &crate::test_env::TempDir) -> Vault {
        let vault = Vault::new(dir.path().to_path_buf());
        vault
            .set_master_password("correct horse battery")
            .expect("master password");
        vault
            .set_method(VaultMethod::MasterPassword, &[])
            .expect("method");
        vault
    }

    #[test]
    fn save_through_the_vault_leaves_no_plaintext_in_connections_json() {
        let dir = crate::test_env::TempDir::new("kes13-save-vault");
        let store = ConfigStore::new(dir.path().to_path_buf());
        let vault = kes13_vault(&dir);
        let mut saved = mysql_entry("prod");
        saved.password = Some("s3cr3t".to_string());

        let persisted = save_with_vault(&store, &vault, saved).expect("save");
        assert_eq!(persisted.password, None);
        assert!(persisted.password_stored);

        let raw = std::fs::read_to_string(store.config_file()).expect("read");
        assert!(!raw.contains("s3cr3t"), "plaintext in {raw}");
        assert_eq!(
            vault.get(&persisted.id).expect("get").as_deref(),
            Some("s3cr3t")
        );
    }

    #[test]
    fn saving_while_the_vault_is_locked_keeps_the_stored_secret() {
        let dir = crate::test_env::TempDir::new("kes13-locked-save");
        let store = ConfigStore::new(dir.path().to_path_buf());
        let vault = kes13_vault(&dir);
        let mut saved = mysql_entry("prod");
        saved.password = Some("s3cr3t".to_string());
        let persisted = save_with_vault(&store, &vault, saved).expect("save");

        vault.lock();
        let mut reopened = persisted.clone();
        reopened.password = None;
        let kept = save_with_vault(&store, &vault, reopened).expect("save while locked");
        assert!(kept.password_stored);
        assert_eq!(kept.password, None);

        vault.unlock("correct horse battery").expect("unlock");
        assert_eq!(vault.get(&kept.id).expect("get").as_deref(), Some("s3cr3t"));
    }

    #[test]
    fn clearing_the_password_field_forgets_the_stored_secret() {
        let dir = crate::test_env::TempDir::new("kes13-clear");
        let store = ConfigStore::new(dir.path().to_path_buf());
        let vault = kes13_vault(&dir);
        let mut saved = mysql_entry("prod");
        saved.password = Some("s3cr3t".to_string());
        let persisted = save_with_vault(&store, &vault, saved).expect("save");

        let mut cleared = persisted.clone();
        cleared.password = None;
        cleared.password_stored = false;
        let after = save_with_vault(&store, &vault, cleared).expect("clear");
        assert!(!after.password_stored);
        assert_eq!(vault.get(&after.id).expect("get"), None);

        let raw = std::fs::read_to_string(store.config_file()).expect("read");
        assert!(!raw.contains("s3cr3t"), "plaintext in {raw}");
    }

    #[test]
    fn import_through_the_vault_leaves_no_plaintext() {
        let dir = crate::test_env::TempDir::new("kes13-import-vault");
        let store = ConfigStore::new(dir.path().to_path_buf());
        let vault = kes13_vault(&dir);
        let file = dir.path().join("import.json");
        std::fs::write(
            &file,
            r#"{"engine":"mysql","name":"imported","host":"127.0.0.1","password":"imported-secret"}"#,
        )
        .expect("write import file");

        let saved =
            import_connection_file(&store, file.to_str().unwrap(), Some(&vault)).expect("import");
        assert_eq!(saved.password, None);
        assert!(saved.password_stored);

        let raw = std::fs::read_to_string(store.config_file()).expect("read");
        assert!(!raw.contains("imported-secret"), "plaintext in {raw}");
        assert_eq!(
            vault.get(&saved.id).expect("get").as_deref(),
            Some("imported-secret")
        );
    }
}
