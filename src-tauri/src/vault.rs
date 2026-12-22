//! Credential vault — KES-13.
//!
//! Two storage methods for connection passwords, chosen by the user and judged
//! honestly against what the session actually offers:
//!
//! - **System keychain** (`keyring` over the freedesktop Secret Service): the
//!   secret never touches disk and the desktop session guards it. Availability
//!   is probed, never assumed — a session without a Secret Service is offered
//!   only the master password, never a dead option.
//! - **Master password**: `credentials.enc` in the config directory, mode 0600,
//!   sealed with AES-256-GCM under a key derived from the master password with
//!   Argon2id. Locked until [`Vault::unlock`]; there is no recovery path.
//!
//! `vault.json` holds the method name and nothing else. Once a method exists,
//! `connections.json` stops holding passwords: [`Vault::park`] strips them on
//! save, [`Vault::reveal`] hands them back on read, and
//! [`ConfigStore::migrate_plaintext`] moves whatever was written before.
//! Primitives, file layout and the out-of-scope notes live in
//! `docs/adr-016-credential-vault.md`.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use serde::{Serialize, Serializer};
use tauri::State;
use zeroize::Zeroizing;

use crate::config::{ConfigStore, ConnectionEntry};

const PREF_FILE: &str = "vault.json";
const STORE_FILE: &str = "credentials.enc";
const KEYRING_SERVICE: &str = "dev.kestrel.desktop";
const PROBE_ACCOUNT: &str = "__kestrel_probe__";

const MAGIC: &[u8; 8] = b"KSTLVLT1";
const FORMAT_VERSION: u8 = 1;
const KDF_ARGON2ID: u8 = 1;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
const KEY_LEN: usize = 32;
const CHECK_LEN: usize = 32;
const OUT_LEN: usize = KEY_LEN + CHECK_LEN;
const HEADER_LEN: usize = 12 + SALT_LEN + CHECK_LEN + NONCE_LEN;
const TAG_LEN: usize = 16;
const ARGON2_M_KIB: u32 = 19_456;
const ARGON2_T_COST: u32 = 2;
const ARGON2_LANES: u32 = 1;
const MIN_MASTER_LEN: usize = 8;

/// Where the passwords are kept. Serialized as the kebab-case name that
/// `vault.json` and the frontend both speak (`keychain`, `master-password`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum VaultMethod {
    Keychain,
    MasterPassword,
}

impl VaultMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            VaultMethod::Keychain => "keychain",
            VaultMethod::MasterPassword => "master-password",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "keychain" => Some(VaultMethod::Keychain),
            "master-password" => Some(VaultMethod::MasterPassword),
            _ => None,
        }
    }
}

/// Everything that can go wrong in the vault, with a stable `code` so the UI
/// can tell a wrong password from a damaged file from a missing keychain.
/// Serialized as `{"code": …, "message": …}` for the frontend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultError {
    Locked,
    WrongPassword,
    Corrupt,
    MethodUnavailable,
    KeychainUnavailable,
    Keychain(String),
    Io(String),
    MasterNotSet,
    MasterAlreadySet,
    InvalidMasterPassword,
}

impl VaultError {
    pub fn code(&self) -> &'static str {
        match self {
            VaultError::Locked => "locked",
            VaultError::WrongPassword => "wrong-password",
            VaultError::Corrupt => "corrupt",
            VaultError::MethodUnavailable => "method-unavailable",
            VaultError::KeychainUnavailable => "keychain-unavailable",
            VaultError::Keychain(_) => "keychain",
            VaultError::Io(_) => "io",
            VaultError::MasterNotSet => "master-not-set",
            VaultError::MasterAlreadySet => "master-already-set",
            VaultError::InvalidMasterPassword => "invalid-master-password",
        }
    }
}

impl std::fmt::Display for VaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VaultError::Locked => write!(
                f,
                "the credential vault is locked — unlock it with the master password"
            ),
            VaultError::WrongPassword => write!(f, "wrong master password"),
            VaultError::Corrupt => {
                write!(f, "the credential store is damaged and cannot be opened")
            }
            VaultError::MethodUnavailable => {
                write!(f, "that storage method is not available on this machine")
            }
            VaultError::KeychainUnavailable => {
                write!(f, "no system keychain is available in this session")
            }
            VaultError::Keychain(msg) => write!(f, "system keychain: {msg}"),
            VaultError::Io(msg) => write!(f, "{msg}"),
            VaultError::MasterNotSet => write!(f, "no master password has been set yet"),
            VaultError::MasterAlreadySet => write!(
                f,
                "a master password already exists — unlock the vault to use it"
            ),
            VaultError::InvalidMasterPassword => write!(
                f,
                "the master password must be at least {MIN_MASTER_LEN} characters"
            ),
        }
    }
}

impl std::error::Error for VaultError {}

impl Serialize for VaultError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        use serde::ser::SerializeStruct;
        let mut state = serializer.serialize_struct("VaultError", 2)?;
        state.serialize_field("code", self.code())?;
        state.serialize_field("message", &self.to_string())?;
        state.end()
    }
}

/// Replace every occurrence of `secret` in `text` with `***`. Used by the
/// connector error funnel so no driver message can echo a password back to
/// the UI or the log.
pub fn mask_password(text: &str, secret: &str) -> String {
    if secret.is_empty() {
        return text.to_string();
    }
    text.replace(secret, "***")
}

/// The storage backend behind [`VaultMethod::Keychain`]. A trait so tests run
/// against a double and the live Secret Service is exercised by an `#[ignore]`
/// test instead of by every unit test.
pub trait Keychain: Send + Sync {
    fn probe(&self) -> bool;
    fn get(&self, id: &str) -> Result<Option<String>, String>;
    fn set(&self, id: &str, secret: &str) -> Result<(), String>;
    fn remove(&self, id: &str) -> Result<(), String>;
}

struct SystemKeychain;

impl SystemKeychain {
    fn entry(&self, id: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(KEYRING_SERVICE, id).map_err(|err| err.to_string())
    }
}

impl Keychain for SystemKeychain {
    /// Non-invasive: a roundtrip the session either allows or refuses, so a
    /// machine without a Secret Service never advertises the option.
    fn probe(&self) -> bool {
        match self.entry(PROBE_ACCOUNT) {
            Ok(entry) => matches!(entry.get_password(), Ok(_) | Err(keyring::Error::NoEntry)),
            Err(_) => false,
        }
    }

    fn get(&self, id: &str) -> Result<Option<String>, String> {
        match self.entry(id)?.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(err.to_string()),
        }
    }

    fn set(&self, id: &str, secret: &str) -> Result<(), String> {
        self.entry(id)?
            .set_password(secret)
            .map_err(|err| err.to_string())
    }

    fn remove(&self, id: &str) -> Result<(), String> {
        match self.entry(id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(err.to_string()),
        }
    }
}

struct VaultInner {
    method: Option<VaultMethod>,
    master: Option<Zeroizing<[u8; OUT_LEN]>>,
    key: Option<Zeroizing<[u8; KEY_LEN]>>,
    check: Option<[u8; CHECK_LEN]>,
    salt: Option<[u8; SALT_LEN]>,
    secrets: HashMap<String, String>,
    file_present: bool,
}

/// Owns both storage methods and the preference that picks between them. The
/// config directory is the same one `connections.json` lives in, so a whole
/// Kestrel setup moves as one directory.
pub struct Vault {
    dir: PathBuf,
    keychain: Box<dyn Keychain>,
    state: RwLock<VaultInner>,
}

impl Vault {
    pub fn new(dir: PathBuf) -> Self {
        Self::with_keychain(dir, Box::new(SystemKeychain))
    }

    pub fn with_keychain(dir: PathBuf, keychain: Box<dyn Keychain>) -> Self {
        let file_present = dir.join(STORE_FILE).exists();
        let mut method = load_pref(&dir);
        if file_present && method.is_none() {
            method = Some(VaultMethod::MasterPassword);
        }
        let inner = VaultInner {
            method,
            master: None,
            key: None,
            check: None,
            salt: None,
            secrets: HashMap::new(),
            file_present,
        };
        Self {
            dir,
            keychain,
            state: RwLock::new(inner),
        }
    }

    pub fn method(&self) -> Option<VaultMethod> {
        self.state.read().expect("poisoned lock").method
    }

    pub fn available_methods(&self) -> Vec<VaultMethod> {
        let mut methods = Vec::new();
        if self.keychain.probe() {
            methods.push(VaultMethod::Keychain);
        }
        methods.push(VaultMethod::MasterPassword);
        methods
    }

    pub fn is_locked(&self) -> bool {
        let inner = self.state.read().expect("poisoned lock");
        inner.method == Some(VaultMethod::MasterPassword) && inner.key.is_none()
    }

    pub fn master_set(&self) -> bool {
        let inner = self.state.read().expect("poisoned lock");
        inner.key.is_some() || inner.file_present
    }

    pub fn keychain_available(&self) -> bool {
        self.keychain.probe()
    }

    /// Fill `password` from the vault for every entry that has a stored
    /// secret. Silent while locked: the caller checks [`Vault::is_locked`].
    pub fn reveal(&self, entries: &mut [ConnectionEntry]) {
        for entry in entries.iter_mut() {
            if let Ok(Some(secret)) = self.get(&entry.id) {
                entry.password = Some(secret);
            }
        }
    }

    /// Take the password out of an entry before it reaches `connections.json`
    /// and park it in the active method. No method chosen → plaintext mode,
    /// the entry travels untouched.
    pub fn park(&self, entry: &mut ConnectionEntry) -> Result<(), VaultError> {
        if self.method().is_none() {
            return Ok(());
        }
        if let Some(secret) = entry.password.take() {
            self.store(&entry.id, &secret)?;
            entry.password_stored = true;
        }
        Ok(())
    }

    pub fn get(&self, id: &str) -> Result<Option<String>, VaultError> {
        let inner = self.state.read().expect("poisoned lock");
        match inner.method {
            None => Ok(None),
            Some(VaultMethod::Keychain) => self.keychain.get(id).map_err(VaultError::Keychain),
            Some(VaultMethod::MasterPassword) => {
                if inner.key.is_none() {
                    return Err(VaultError::Locked);
                }
                Ok(inner.secrets.get(id).cloned())
            }
        }
    }

    pub fn store(&self, id: &str, secret: &str) -> Result<(), VaultError> {
        let mut inner = self.state.write().expect("poisoned lock");
        match inner.method {
            None => Ok(()),
            Some(VaultMethod::Keychain) => {
                self.keychain.set(id, secret).map_err(VaultError::Keychain)
            }
            Some(VaultMethod::MasterPassword) => {
                if inner.key.is_none() {
                    return Err(VaultError::Locked);
                }
                inner.secrets.insert(id.to_string(), secret.to_string());
                self.write_store(&inner)
            }
        }
    }

    pub fn remove(&self, id: &str) -> Result<(), VaultError> {
        let mut inner = self.state.write().expect("poisoned lock");
        match inner.method {
            None => Ok(()),
            Some(VaultMethod::Keychain) => self.keychain.remove(id).map_err(VaultError::Keychain),
            Some(VaultMethod::MasterPassword) => {
                if inner.key.is_none() {
                    return Err(VaultError::Locked);
                }
                if inner.secrets.remove(id).is_some() {
                    self.write_store(&inner)?;
                }
                Ok(())
            }
        }
    }

    /// Drop the derived key and every secret from memory. The store file
    /// stays; the next [`Vault::unlock`] reads it back.
    pub fn lock(&self) {
        let mut inner = self.state.write().expect("poisoned lock");
        inner.key = None;
        inner.master = None;
        inner.secrets.clear();
    }

    /// Open the master-password store. A wrong password fails the stored
    /// check value (`WrongPassword`); a damaged or foreign file fails the
    /// header or the AEAD tag (`Corrupt`).
    pub fn unlock(&self, password: &str) -> Result<(), VaultError> {
        let mut inner = self.state.write().expect("poisoned lock");
        if inner.method != Some(VaultMethod::MasterPassword) {
            return Err(VaultError::MethodUnavailable);
        }
        let raw = std::fs::read(self.store_path()).map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                VaultError::Corrupt
            } else {
                VaultError::Io(err.to_string())
            }
        })?;
        let header = read_header(&raw)?;
        let derived = derive_key(password, &header.salt)?;
        if derived[KEY_LEN..] != header.check[..] {
            return Err(VaultError::WrongPassword);
        }
        let payload = open(
            &derived[..KEY_LEN],
            &header.nonce,
            &raw[..HEADER_LEN],
            &raw[HEADER_LEN..],
        )?;
        let secrets: HashMap<String, String> =
            serde_json::from_slice(&payload).map_err(|_| VaultError::Corrupt)?;
        let mut key = [0u8; KEY_LEN];
        key.copy_from_slice(&derived[..KEY_LEN]);
        inner.master = Some(Zeroizing::new(derived));
        inner.key = Some(Zeroizing::new(key));
        inner.check = Some(header.check);
        inner.salt = Some(header.salt);
        inner.secrets = secrets;
        Ok(())
    }

    /// Seal a fresh master password into `credentials.enc`. Refused while a
    /// store already exists, so an existing vault can never be overwritten
    /// without being unlocked first.
    pub fn set_master_password(&self, password: &str) -> Result<(), VaultError> {
        if password.chars().count() < MIN_MASTER_LEN {
            return Err(VaultError::InvalidMasterPassword);
        }
        let mut inner = self.state.write().expect("poisoned lock");
        if inner.file_present && inner.method != Some(VaultMethod::Keychain) {
            return Err(VaultError::MasterAlreadySet);
        }
        let salt = random_bytes::<SALT_LEN>()?;
        let derived = derive_key(password, &salt)?;
        let mut key = [0u8; KEY_LEN];
        key.copy_from_slice(&derived[..KEY_LEN]);
        let mut check = [0u8; CHECK_LEN];
        check.copy_from_slice(&derived[KEY_LEN..]);
        inner.master = Some(Zeroizing::new(derived));
        inner.salt = Some(salt);
        inner.key = Some(Zeroizing::new(key));
        inner.check = Some(check);
        self.write_store(&inner)?;
        inner.file_present = true;
        Ok(())
    }

    /// Move every secret named by `ids` from the current method to `target`
    /// and persist the preference. Two phases — read everything, then write
    /// everything — so a failure mid-way leaves the old method intact. A
    /// keychain that answers "unavailable" cannot be read: the switch then
    /// goes ahead without what it held, because refusing would leave a vault
    /// no command can touch, and `vault_status` reports the dead keychain
    /// before the user reaches this call.
    pub fn set_method(&self, target: VaultMethod, ids: &[String]) -> Result<(), VaultError> {
        let mut inner = self.state.write().expect("poisoned lock");
        if inner.method == Some(target) {
            return Ok(());
        }
        let current = inner.method;
        if current == Some(VaultMethod::MasterPassword) && !ids.is_empty() && inner.key.is_none() {
            return Err(VaultError::Locked);
        }
        let keychain_alive = current == Some(VaultMethod::Keychain) && self.keychain.probe();
        let current_readable = match current {
            None => false,
            Some(VaultMethod::Keychain) => keychain_alive,
            Some(VaultMethod::MasterPassword) => true,
        };
        let mut moved: Vec<(String, String)> = Vec::new();
        if current_readable {
            for id in ids {
                let secret = match current {
                    Some(VaultMethod::Keychain) => {
                        self.keychain.get(id).map_err(VaultError::Keychain)?
                    }
                    _ => inner.secrets.get(id).cloned(),
                };
                if let Some(secret) = secret {
                    moved.push((id.clone(), secret));
                }
            }
        }
        match target {
            VaultMethod::Keychain => {
                if !self.keychain.probe() {
                    return Err(VaultError::MethodUnavailable);
                }
                for (id, secret) in &moved {
                    self.keychain
                        .set(id, secret)
                        .map_err(VaultError::Keychain)?;
                }
            }
            VaultMethod::MasterPassword => {
                if inner.key.is_none() {
                    return Err(if inner.method == Some(VaultMethod::MasterPassword) {
                        VaultError::Locked
                    } else {
                        VaultError::MasterNotSet
                    });
                }
                for (id, secret) in &moved {
                    inner.secrets.insert(id.clone(), secret.clone());
                }
                self.write_store(&inner)?;
            }
        }
        match current {
            Some(VaultMethod::MasterPassword) => {
                for id in ids {
                    inner.secrets.remove(id);
                }
                self.write_store(&inner)?;
            }
            Some(VaultMethod::Keychain) if keychain_alive => {
                for id in ids {
                    self.keychain.remove(id).map_err(VaultError::Keychain)?;
                }
            }
            Some(VaultMethod::Keychain) | None => {}
        }
        write_pref(&self.dir, target)?;
        inner.method = Some(target);
        Ok(())
    }

    fn store_path(&self) -> PathBuf {
        self.dir.join(STORE_FILE)
    }

    fn write_store(&self, inner: &VaultInner) -> Result<(), VaultError> {
        let key = inner.key.as_ref().ok_or(VaultError::Locked)?;
        let salt = inner.salt.ok_or(VaultError::Corrupt)?;
        let check = inner.check.ok_or(VaultError::Corrupt)?;
        let payload =
            serde_json::to_vec(&inner.secrets).map_err(|err| VaultError::Io(err.to_string()))?;
        let nonce = random_bytes::<NONCE_LEN>()?;
        let header = build_header(&salt, &check, &nonce);
        let ciphertext = seal(key.as_slice(), &nonce, &header, &payload)?;
        let mut file = Vec::with_capacity(header.len() + ciphertext.len());
        file.extend_from_slice(&header);
        file.extend_from_slice(&ciphertext);
        write_private(&self.dir, STORE_FILE, &file)
    }
}

/// Tauri-managed handle: the vault lives for the whole session and travels
/// into the blocking pool behind the commands that need it.
#[derive(Clone)]
pub struct VaultState {
    vault: Arc<Vault>,
}

impl VaultState {
    pub fn new(config_dir: PathBuf) -> Self {
        Self {
            vault: Arc::new(Vault::new(config_dir)),
        }
    }

    pub fn handle(&self) -> Arc<Vault> {
        Arc::clone(&self.vault)
    }
}

/// What the UI needs to render the unlock flow: the active method, whether it
/// is locked, whether a master password exists, which connections still hold
/// a plaintext password, and which ones hold a secret in the vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultStatus {
    pub method: Option<String>,
    pub locked: bool,
    pub master_set: bool,
    pub pending_migration: usize,
    pub stored_ids: Vec<String>,
    pub error: Option<String>,
}

impl VaultStatus {
    pub fn build(entries: &[ConnectionEntry], vault: &Vault) -> Self {
        let mut stored_ids = Vec::new();
        for entry in entries {
            if matches!(vault.get(&entry.id), Ok(Some(_))) {
                stored_ids.push(entry.id.clone());
            }
        }
        let active = vault.method();
        let method = active.map(|method| method.as_str().to_string());
        let unreachable = entries
            .iter()
            .any(|entry| entry.password_stored && entry.password.is_none());
        let error = match active {
            Some(VaultMethod::Keychain) if !vault.keychain_available() => {
                Some(VaultError::KeychainUnavailable.to_string())
            }
            None if unreachable && !vault.keychain_available() => {
                Some(VaultError::KeychainUnavailable.to_string())
            }
            _ => None,
        };
        Self {
            method,
            locked: vault.is_locked(),
            master_set: vault.master_set(),
            pending_migration: entries
                .iter()
                .filter(|entry| entry.password.is_some())
                .count(),
            stored_ids,
            error,
        }
    }
}

/// The keychain probe talks to the Secret Service, and a first access by a
/// new application can take as long as the desktop takes to answer — tens of
/// seconds measured here — so every command that can probe runs on the
/// blocking pool instead of the UI thread.
#[tauri::command]
pub async fn vault_status(
    store: State<'_, ConfigStore>,
    vault: State<'_, VaultState>,
) -> Result<VaultStatus, VaultError> {
    let store = store.inner().clone();
    let vault = vault.handle();
    tauri::async_runtime::spawn_blocking(move || {
        let entries = store.list().map_err(VaultError::Io)?;
        Ok(VaultStatus::build(&entries, &vault))
    })
    .await
    .map_err(|err| VaultError::Io(err.to_string()))?
}

#[tauri::command]
pub async fn vault_available_methods(
    vault: State<'_, VaultState>,
) -> Result<Vec<String>, VaultError> {
    let vault = vault.handle();
    tauri::async_runtime::spawn_blocking(move || {
        Ok(vault
            .available_methods()
            .iter()
            .map(|method| method.as_str().to_string())
            .collect())
    })
    .await
    .map_err(|err| VaultError::Io(err.to_string()))?
}

#[tauri::command]
pub async fn vault_unlock(
    vault: State<'_, VaultState>,
    password: String,
) -> Result<(), VaultError> {
    let vault = vault.handle();
    tauri::async_runtime::spawn_blocking(move || vault.unlock(&password))
        .await
        .map_err(|err| VaultError::Io(err.to_string()))?
}

#[tauri::command]
pub async fn vault_lock(vault: State<'_, VaultState>) -> Result<(), VaultError> {
    let vault = vault.handle();
    tauri::async_runtime::spawn_blocking(move || {
        vault.lock();
        Ok(())
    })
    .await
    .map_err(|err| VaultError::Io(err.to_string()))?
}

#[tauri::command]
pub async fn vault_set_master_password(
    vault: State<'_, VaultState>,
    password: String,
) -> Result<(), VaultError> {
    let vault = vault.handle();
    tauri::async_runtime::spawn_blocking(move || vault.set_master_password(&password))
        .await
        .map_err(|err| VaultError::Io(err.to_string()))?
}

#[tauri::command]
pub async fn vault_set_method(
    store: State<'_, ConfigStore>,
    vault: State<'_, VaultState>,
    method: String,
    master_password: Option<String>,
) -> Result<(), VaultError> {
    let target = VaultMethod::parse(&method).ok_or(VaultError::MethodUnavailable)?;
    let entries = store.list().map_err(VaultError::Io)?;
    let ids: Vec<String> = entries
        .iter()
        .filter(|entry| entry.password_stored)
        .map(|entry| entry.id.clone())
        .collect();
    let vault = vault.handle();
    tauri::async_runtime::spawn_blocking(move || {
        if target == VaultMethod::MasterPassword
            && let Some(password) = master_password
        {
            vault.set_master_password(&password)?;
        }
        vault.set_method(target, &ids)
    })
    .await
    .map_err(|err| VaultError::Io(err.to_string()))?
}

#[tauri::command]
pub async fn vault_migrate(
    store: State<'_, ConfigStore>,
    vault: State<'_, VaultState>,
) -> Result<usize, VaultError> {
    let store = store.inner().clone();
    let vault = vault.handle();
    tauri::async_runtime::spawn_blocking(move || store.migrate_plaintext(&vault))
        .await
        .map_err(|err| VaultError::Io(err.to_string()))?
}

fn load_pref(dir: &Path) -> Option<VaultMethod> {
    let raw = std::fs::read_to_string(dir.join(PREF_FILE)).ok()?;
    let value: serde_json::Value = serde_json::from_str(&raw).ok()?;
    VaultMethod::parse(value.get("method")?.as_str()?)
}

fn write_pref(dir: &Path, method: VaultMethod) -> Result<(), VaultError> {
    let value = serde_json::json!({ "version": 1, "method": method.as_str() });
    let bytes = serde_json::to_vec_pretty(&value).map_err(|err| VaultError::Io(err.to_string()))?;
    write_private(dir, PREF_FILE, &bytes)
}

fn random_bytes<const N: usize>() -> Result<[u8; N], VaultError> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes)
        .map_err(|err| VaultError::Io(format!("no random source: {err}")))?;
    Ok(bytes)
}

fn derive_key(password: &str, salt: &[u8; SALT_LEN]) -> Result<[u8; OUT_LEN], VaultError> {
    let params = Params::new(ARGON2_M_KIB, ARGON2_T_COST, ARGON2_LANES, Some(OUT_LEN))
        .map_err(|err| VaultError::Io(err.to_string()))?;
    let kdf = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = [0u8; OUT_LEN];
    kdf.hash_password_into(password.as_bytes(), salt, &mut out)
        .map_err(|err| VaultError::Io(err.to_string()))?;
    Ok(out)
}

fn build_header(
    salt: &[u8; SALT_LEN],
    check: &[u8; CHECK_LEN],
    nonce: &[u8; NONCE_LEN],
) -> [u8; HEADER_LEN] {
    let mut header = [0u8; HEADER_LEN];
    header[0..8].copy_from_slice(MAGIC);
    header[8] = FORMAT_VERSION;
    header[9] = KDF_ARGON2ID;
    header[10] = OUT_LEN as u8;
    header[11] = SALT_LEN as u8;
    header[12..12 + SALT_LEN].copy_from_slice(salt);
    header[12 + SALT_LEN..12 + SALT_LEN + CHECK_LEN].copy_from_slice(check);
    header[12 + SALT_LEN + CHECK_LEN..].copy_from_slice(nonce);
    header
}

struct StoreHeader {
    salt: [u8; SALT_LEN],
    check: [u8; CHECK_LEN],
    nonce: [u8; NONCE_LEN],
}

fn read_header(raw: &[u8]) -> Result<StoreHeader, VaultError> {
    if raw.len() < HEADER_LEN + TAG_LEN || raw[0..8] != MAGIC[..] {
        return Err(VaultError::Corrupt);
    }
    if raw[8] != FORMAT_VERSION || raw[9] != KDF_ARGON2ID {
        return Err(VaultError::Corrupt);
    }
    if raw[10] as usize != OUT_LEN || raw[11] as usize != SALT_LEN {
        return Err(VaultError::Corrupt);
    }
    let mut salt = [0u8; SALT_LEN];
    salt.copy_from_slice(&raw[12..12 + SALT_LEN]);
    let mut check = [0u8; CHECK_LEN];
    check.copy_from_slice(&raw[12 + SALT_LEN..12 + SALT_LEN + CHECK_LEN]);
    let mut nonce = [0u8; NONCE_LEN];
    nonce.copy_from_slice(&raw[12 + SALT_LEN + CHECK_LEN..HEADER_LEN]);
    Ok(StoreHeader { salt, check, nonce })
}

fn seal(
    key: &[u8],
    nonce: &[u8; NONCE_LEN],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, VaultError> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|err| VaultError::Io(err.to_string()))?;
    cipher
        .encrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|err| VaultError::Io(err.to_string()))
}

fn open(
    key: &[u8],
    nonce: &[u8; NONCE_LEN],
    aad: &[u8],
    ciphertext: &[u8],
) -> Result<Vec<u8>, VaultError> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|err| VaultError::Io(err.to_string()))?;
    cipher
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| VaultError::Corrupt)
}

/// Write a vault file atomically (temp + rename) and private (0600): the
/// secret store must never be world-readable, not even for the moment it
/// exists under its final name.
fn write_private(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), VaultError> {
    std::fs::create_dir_all(dir)
        .map_err(|err| VaultError::Io(format!("cannot create {}: {err}", dir.display())))?;
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&tmp)
        .map_err(|err| VaultError::Io(format!("cannot write {}: {err}", tmp.display())))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))
            .map_err(|err| VaultError::Io(format!("cannot lock down {}: {err}", tmp.display())))?;
    }
    file.write_all(bytes)
        .map_err(|err| VaultError::Io(format!("cannot write {}: {err}", tmp.display())))?;
    file.sync_all()
        .map_err(|err| VaultError::Io(format!("cannot flush {}: {err}", tmp.display())))?;
    drop(file);
    std::fs::rename(&tmp, dir.join(name))
        .map_err(|err| VaultError::Io(format!("cannot replace {name}: {err}")))?;
    Ok(())
}

#[cfg(test)]
#[derive(Clone)]
pub(crate) struct FakeKeychain {
    available: bool,
    entries: Arc<RwLock<HashMap<String, String>>>,
}

#[cfg(test)]
impl FakeKeychain {
    pub(crate) fn available() -> Self {
        Self {
            available: true,
            entries: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub(crate) fn unavailable() -> Self {
        Self {
            available: false,
            entries: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub(crate) fn contains(&self, id: &str) -> bool {
        self.entries.read().expect("poisoned lock").contains_key(id)
    }
}

#[cfg(test)]
impl Keychain for FakeKeychain {
    fn probe(&self) -> bool {
        self.available
    }

    fn get(&self, id: &str) -> Result<Option<String>, String> {
        if !self.available {
            return Err("keychain unavailable".to_string());
        }
        Ok(self.entries.read().expect("poisoned lock").get(id).cloned())
    }

    fn set(&self, id: &str, secret: &str) -> Result<(), String> {
        if !self.available {
            return Err("keychain unavailable".to_string());
        }
        self.entries
            .write()
            .expect("poisoned lock")
            .insert(id.to_string(), secret.to_string());
        Ok(())
    }

    fn remove(&self, id: &str) -> Result<(), String> {
        if !self.available {
            return Err("keychain unavailable".to_string());
        }
        self.entries.write().expect("poisoned lock").remove(id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ConfigStore, ConnectionEntry, EngineKind};
    use crate::test_env::TempDir;

    fn connection(id: &str, password: Option<&str>) -> ConnectionEntry {
        ConnectionEntry {
            id: id.to_string(),
            name: format!("conn-{id}"),
            engine: EngineKind::MySql,
            host: "127.0.0.1".to_string(),
            port: Some(3306),
            username: Some("root".to_string()),
            password: password.map(str::to_string),
            password_stored: false,
            database: Some("app".to_string()),
            path: None,
        }
    }

    fn master_vault(dir: &TempDir) -> Vault {
        let vault = Vault::new(dir.path().to_path_buf());
        vault
            .set_master_password("correct horse battery")
            .expect("master password");
        vault
            .set_method(VaultMethod::MasterPassword, &[])
            .expect("method");
        vault
    }

    fn plaintext_count(entries: &[ConnectionEntry]) -> usize {
        entries
            .iter()
            .filter(|entry| entry.password.is_some())
            .count()
    }

    #[test]
    fn vault_master_password_roundtrip_survives_a_lock() {
        let dir = TempDir::new("vault-roundtrip");
        let vault = master_vault(&dir);
        assert!(!vault.is_locked());
        vault.store("conn-1", "s3cr3t").expect("store");
        assert_eq!(vault.get("conn-1").expect("get").as_deref(), Some("s3cr3t"));
        vault.lock();
        assert!(vault.is_locked());
        assert_eq!(vault.get("conn-1").expect_err("locked"), VaultError::Locked);
        vault.unlock("correct horse battery").expect("unlock");
        assert!(!vault.is_locked());
        assert_eq!(vault.get("conn-1").expect("get").as_deref(), Some("s3cr3t"));
    }

    #[test]
    fn vault_wrong_password_is_reported_as_wrong_password() {
        let dir = TempDir::new("vault-wrong-password");
        let vault = master_vault(&dir);
        vault.store("conn-1", "s3cr3t").expect("store");
        vault.lock();
        let err = vault.unlock("not the password").expect_err("must fail");
        assert_eq!(err, VaultError::WrongPassword);
        assert_eq!(err.code(), "wrong-password");
        assert!(vault.is_locked());
    }

    #[test]
    fn vault_damaged_store_is_reported_as_corrupt() {
        let dir = TempDir::new("vault-corrupt");
        std::fs::write(dir.path().join("credentials.enc"), b"not a vault file").expect("write");
        let vault = Vault::new(dir.path().to_path_buf());
        let err = vault.unlock("anything").expect_err("must fail");
        assert_eq!(err, VaultError::Corrupt);
        assert_eq!(err.code(), "corrupt");
    }

    #[test]
    fn vault_without_a_keychain_offers_only_the_master_password() {
        let dir = TempDir::new("vault-no-keychain");
        let vault = Vault::with_keychain(
            dir.path().to_path_buf(),
            Box::new(FakeKeychain::unavailable()),
        );
        assert_eq!(vault.available_methods(), vec![VaultMethod::MasterPassword]);
        let err = vault
            .set_method(VaultMethod::Keychain, &[])
            .expect_err("must fail");
        assert_eq!(err, VaultError::MethodUnavailable);
        assert_eq!(err.code(), "method-unavailable");
    }

    #[test]
    fn vault_keychain_double_roundtrip() {
        let dir = TempDir::new("vault-keychain-double");
        let double = FakeKeychain::available();
        let vault = Vault::with_keychain(dir.path().to_path_buf(), Box::new(double.clone()));
        vault
            .set_method(VaultMethod::Keychain, &[])
            .expect("method");
        assert!(!vault.is_locked());
        vault.store("conn-1", "s3cr3t").expect("store");
        assert_eq!(vault.get("conn-1").expect("get").as_deref(), Some("s3cr3t"));
        assert!(double.contains("conn-1"));
        vault.remove("conn-1").expect("remove");
        assert!(!double.contains("conn-1"));
        assert_eq!(vault.get("conn-1").expect("get"), None);
    }

    #[test]
    fn vault_preference_file_holds_only_the_method_name() {
        let dir = TempDir::new("vault-preference");
        let vault = master_vault(&dir);
        assert_eq!(vault.method(), Some(VaultMethod::MasterPassword));
        let raw = std::fs::read_to_string(dir.path().join("vault.json")).expect("preference file");
        let parsed: serde_json::Value = serde_json::from_str(&raw).expect("json");
        let object = parsed.as_object().expect("object");
        let mut keys: Vec<&String> = object.keys().collect();
        keys.sort();
        assert_eq!(keys, vec!["method", "version"]);
        assert_eq!(object["method"], "master-password");
        assert!(!raw.contains("correct horse"));
    }

    #[test]
    fn vault_never_writes_the_secret_in_clear() {
        let dir = TempDir::new("vault-no-plaintext");
        let vault = master_vault(&dir);
        vault.store("conn-1", "sup3r-s3cret").expect("store");
        for name in ["credentials.enc", "vault.json"] {
            let raw = std::fs::read(dir.path().join(name)).expect("read");
            assert!(
                !String::from_utf8_lossy(&raw).contains("sup3r-s3cret"),
                "{name} holds the secret in clear"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn vault_store_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("vault-private");
        let vault = master_vault(&dir);
        vault.store("conn-1", "s3cr3t").expect("store");
        for name in ["credentials.enc", "vault.json"] {
            let mode = std::fs::metadata(dir.path().join(name))
                .expect("metadata")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "{name} is not 0600");
        }
    }

    #[test]
    fn vault_store_writes_a_fresh_nonce_on_every_write() {
        let dir = TempDir::new("vault-nonce");
        let vault = master_vault(&dir);
        vault.store("conn-1", "first").expect("store");
        let first = std::fs::read(vault.store_path()).expect("read");
        vault.store("conn-1", "second").expect("store");
        let second = std::fs::read(vault.store_path()).expect("read");
        let first_header = read_header(&first).expect("first header");
        let second_header = read_header(&second).expect("second header");
        assert_ne!(
            first_header.nonce, second_header.nonce,
            "two store writes reused the same nonce"
        );
        assert_ne!(first, second, "two store writes produced identical bytes");
    }

    #[test]
    fn vault_park_strips_the_password_only_when_a_method_is_set() {
        let dir = TempDir::new("vault-park");
        let vault = master_vault(&dir);
        let mut entry = connection("conn-1", Some("s3cr3t"));
        vault.park(&mut entry).expect("park");
        assert_eq!(entry.password, None);
        assert!(entry.password_stored);
        assert_eq!(vault.get("conn-1").expect("get").as_deref(), Some("s3cr3t"));

        let plain_dir = TempDir::new("vault-park-plain");
        let plain = Vault::new(plain_dir.path().to_path_buf());
        assert_eq!(plain.method(), None);
        let mut plaintext_entry = connection("conn-2", Some("en-claro"));
        plain.park(&mut plaintext_entry).expect("park");
        assert_eq!(plaintext_entry.password.as_deref(), Some("en-claro"));
        assert!(!plaintext_entry.password_stored);
    }

    #[test]
    fn vault_reveal_fills_the_password_and_stays_silent_while_locked() {
        let dir = TempDir::new("vault-reveal");
        let vault = master_vault(&dir);
        vault.store("conn-1", "s3cr3t").expect("store");
        let mut entries = vec![connection("conn-1", None), connection("conn-2", None)];
        vault.reveal(&mut entries);
        assert_eq!(entries[0].password.as_deref(), Some("s3cr3t"));
        assert_eq!(entries[1].password, None);
        vault.lock();
        let mut locked_entries = vec![connection("conn-1", None)];
        vault.reveal(&mut locked_entries);
        assert_eq!(locked_entries[0].password, None);
    }

    #[test]
    fn vault_status_reports_method_locked_and_pending_migration() {
        let dir = TempDir::new("vault-status");
        let vault = master_vault(&dir);
        vault.store("conn-1", "s3cr3t").expect("store");
        let entries = vec![
            connection("conn-1", None),
            connection("conn-2", Some("en-claro")),
        ];
        let status = VaultStatus::build(&entries, &vault);
        assert_eq!(status.method.as_deref(), Some("master-password"));
        assert!(!status.locked);
        assert!(status.master_set);
        assert_eq!(status.pending_migration, 1);
        assert_eq!(status.stored_ids, vec!["conn-1".to_string()]);
        assert_eq!(status.error, None);
        vault.lock();
        let locked = VaultStatus::build(&entries, &vault);
        assert!(locked.locked);
        assert!(locked.stored_ids.is_empty());
    }

    #[test]
    fn vault_migration_moves_every_password_and_is_idempotent() {
        let dir = TempDir::new("vault-migrate");
        let store = ConfigStore::new(dir.path().to_path_buf());
        store
            .upsert(connection("conn-1", Some("pw-one")))
            .expect("save");
        store
            .upsert(connection("conn-2", Some("pw-two")))
            .expect("save");
        let vault = master_vault(&dir);
        assert_eq!(plaintext_count(&store.list().expect("list")), 2);
        assert_eq!(store.migrate_plaintext(&vault).expect("migrate"), 2);
        let raw = std::fs::read_to_string(store.config_file()).expect("read");
        assert!(!raw.contains("pw-one"), "pw-one left in connections.json");
        assert!(!raw.contains("pw-two"), "pw-two left in connections.json");
        assert_eq!(vault.get("conn-1").expect("get").as_deref(), Some("pw-one"));
        assert_eq!(vault.get("conn-2").expect("get").as_deref(), Some("pw-two"));
        assert_eq!(store.migrate_plaintext(&vault).expect("second run"), 0);
        assert_eq!(plaintext_count(&store.list().expect("list")), 0);
    }

    #[test]
    fn vault_migration_cancelled_leaves_connections_json_intact() {
        let dir = TempDir::new("vault-migrate-cancel");
        let store = ConfigStore::new(dir.path().to_path_buf());
        store
            .upsert(connection("conn-1", Some("pw-one")))
            .expect("save");
        let before = std::fs::read(store.config_file()).expect("read");
        let vault = Vault::new(dir.path().to_path_buf());
        let err = store.migrate_plaintext(&vault).expect_err("no method");
        assert_eq!(err, VaultError::MethodUnavailable);
        let after = std::fs::read(store.config_file()).expect("read");
        assert_eq!(before, after, "a refused migration rewrote the file");
        assert!(String::from_utf8_lossy(&after).contains("pw-one"));
        assert_eq!(plaintext_count(&store.list().expect("list")), 1);
    }

    #[test]
    fn vault_migration_second_run_leaves_connections_json_untouched() {
        let dir = TempDir::new("vault-migrate-untouched");
        let store = ConfigStore::new(dir.path().to_path_buf());
        store
            .upsert(connection("conn-1", Some("pw-one")))
            .expect("save");
        let vault = master_vault(&dir);
        assert_eq!(store.migrate_plaintext(&vault).expect("first run"), 1);
        let path = store.config_file();
        let before = std::fs::read(&path).expect("read");
        let stamp = std::time::SystemTime::UNIX_EPOCH;
        std::fs::File::options()
            .write(true)
            .open(&path)
            .expect("open")
            .set_modified(stamp)
            .expect("stamp");
        assert_eq!(store.migrate_plaintext(&vault).expect("second run"), 0);
        let after = std::fs::read(&path).expect("read");
        assert_eq!(before, after, "the second run rewrote connections.json");
        let mtime = std::fs::metadata(&path)
            .expect("metadata")
            .modified()
            .expect("mtime");
        assert_eq!(mtime, stamp, "the second run touched connections.json");
    }

    #[test]
    fn vault_switching_method_moves_the_stored_secrets() {
        let dir = TempDir::new("vault-switch");
        let double = FakeKeychain::available();
        let vault = Vault::with_keychain(dir.path().to_path_buf(), Box::new(double.clone()));
        vault
            .set_method(VaultMethod::Keychain, &[])
            .expect("method");
        vault.store("conn-1", "s3cr3t").expect("store");
        vault
            .set_master_password("master password")
            .expect("master");
        vault
            .set_method(VaultMethod::MasterPassword, &["conn-1".to_string()])
            .expect("switch");
        assert_eq!(vault.method(), Some(VaultMethod::MasterPassword));
        assert_eq!(vault.get("conn-1").expect("get").as_deref(), Some("s3cr3t"));
        assert!(!double.contains("conn-1"));
        assert!(!vault.is_locked());
    }

    #[test]
    fn vault_status_reports_a_dead_keychain_while_it_is_the_method() {
        let dir = TempDir::new("vault-dead-keychain");
        std::fs::write(
            dir.path().join("vault.json"),
            r#"{"version":1,"method":"keychain"}"#,
        )
        .expect("preference");
        let vault = Vault::with_keychain(
            dir.path().to_path_buf(),
            Box::new(FakeKeychain::unavailable()),
        );
        assert_eq!(vault.method(), Some(VaultMethod::Keychain));
        let status = VaultStatus::build(&[], &vault);
        assert_eq!(
            status.error.as_deref(),
            Some("no system keychain is available in this session")
        );

        vault
            .set_master_password("master password")
            .expect("master");
        vault
            .set_method(VaultMethod::MasterPassword, &["conn-1".to_string()])
            .expect("switch away from the dead keychain");
        assert_eq!(vault.method(), Some(VaultMethod::MasterPassword));
        assert_eq!(vault.get("conn-1").expect("get"), None);
    }

    #[test]
    fn vault_mask_password_hides_the_secret_in_messages() {
        assert_eq!(
            mask_password("login failed for s3cr3t", "s3cr3t"),
            "login failed for ***"
        );
        assert_eq!(
            mask_password("nothing to hide", "s3cr3t"),
            "nothing to hide"
        );
        assert_eq!(mask_password("s3cr3t", ""), "s3cr3t");
    }

    #[test]
    #[ignore = "needs a live Secret Service session (gnome-keyring/kwallet)"]
    fn vault_real_keychain_roundtrip() {
        let dir = TempDir::new("vault-live-keychain");
        let vault = Vault::new(dir.path().to_path_buf());
        vault
            .set_method(VaultMethod::Keychain, &[])
            .expect("keychain available");
        vault
            .store("kes13-live-probe", "live-value")
            .expect("store");
        assert_eq!(
            vault.get("kes13-live-probe").expect("get").as_deref(),
            Some("live-value")
        );
        vault.remove("kes13-live-probe").expect("remove");
        assert_eq!(vault.get("kes13-live-probe").expect("get"), None);
    }
}
