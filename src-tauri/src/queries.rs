//! Saved queries and folders, stored as real files per connection — KES-9.
//!
//! The store is a *file tree*, not a JSON blob, because the boss asked for a file
//! explorer of the queries saved in a database (2026-09-26) and because a user who
//! has saved queries wants to back them up, diff them or edit them with another
//! tool:
//!
//! ```text
//! <kestrel_config_dir()>/queries/
//!   store.json                  {"version":1}
//!   8f3e…-uuid/                 one directory per connection id
//!     reports/
//!       daily.sql
//!       nightly.py
//! ```
//!
//! How it differs from `connections.json`, deliberately:
//! - An unknown `version` **fails** here. There, an unknown version resets the
//!   store, which is acceptable because a connection config is retyped in a
//!   minute; here a reset would silently hide real user content, so the store
//!   refuses to serve and says so (see [`QueryStore::version`]).
//! - Writes are per-file and atomic (temp file + rename), so a crash mid-write
//!   can lose one query and never truncates one.
//!
//! Every path that arrives from the UI is a user-chosen name, so it is validated
//! component by component in [`resolve`]: no `..`, no separator, no NUL, and no
//! symlink anywhere along the way. Reading a saved query must never be able to
//! leave its connection's directory.

use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use serde::{Deserialize, Serialize};
use tauri::State;
use uuid::Uuid;

/// On-disk format version. Bump only with a migration here.
const STORE_VERSION: u32 = 1;

/// Extensions a saved query may have, each bound to a workspace.
const QUERY_EXTENSIONS: [&str; 2] = ["sql", "py"];

/// Refuse absurd trees rather than enumerating them forever: a rename/move loop
/// or a runaway client must not be able to hang the app.
const MAX_DEPTH: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueryNodeKind {
    Folder,
    Query,
}

/// One folder or saved query, always relative to its connection's root and always
/// with `/` separators, so the frontend never has to know what the OS uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryNode {
    pub name: String,
    pub path: String,
    pub kind: QueryNodeKind,
    /// `Some("sql")`/`Some("py")` for a query, `None` for a folder.
    pub extension: Option<String>,
    pub size_bytes: Option<u64>,
    pub modified_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreFile {
    pub version: u32,
}

impl Default for StoreFile {
    fn default() -> Self {
        Self {
            version: STORE_VERSION,
        }
    }
}

/// A query's text, with the path it was read from so the editor can name it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryContent {
    pub path: String,
    pub content: String,
}

/// A read-only name check shared by the store and the frontend, so a name refused
/// in the UI is the same name the store refuses.
pub fn validate_name(name: &str) -> Result<(), String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("a name is required".to_string());
    }
    if trimmed == "." || trimmed == ".." {
        return Err(format!("{trimmed:?} is not a usable name"));
    }
    if trimmed.len() > 120 {
        return Err("names are limited to 120 characters".to_string());
    }
    if trimmed
        .chars()
        .any(|c| c == '/' || c == '\\' || c == '\0' || c.is_control())
    {
        return Err("a name cannot contain /, \\ or control characters".to_string());
    }
    Ok(())
}

/// Validate a query file name: the name plus an extension this store serves.
pub fn validate_query_name(name: &str) -> Result<(), String> {
    validate_name(name)?;
    let extension = std::path::Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    match extension {
        Some(ext) if QUERY_EXTENSIONS.contains(&ext.as_str()) => Ok(()),
        Some(ext) => Err(format!("a saved query ends in .sql or .py, not .{ext}")),
        None => Err("a saved query ends in .sql or .py".to_string()),
    }
}

/// Join a parent directory and a child name into a relative `/` path.
fn join_relative(parent: &str, name: &str) -> String {
    let parent = parent.trim_matches('/');
    if parent.is_empty() {
        name.to_string()
    } else {
        format!("{parent}/{name}")
    }
}

fn split_relative(path: &str) -> Vec<&str> {
    path.split('/').filter(|part| !part.is_empty()).collect()
}

/// Turn a UI-supplied relative path into a real one under `root`, or refuse.
///
/// This is the security boundary of the store: a query name is chosen by the
/// user and becomes a path component, so `..`, a separator inside a component or
/// a symlink pointing outside the root would let one connection read (or write,
/// or delete) another's files, or any file on the disk. Every component is
/// checked, and so is every ancestor, because the last component alone is not
/// enough — an intermediate directory can be a link out of the tree.
fn resolve(root: &Path, relative: &str, must_exist: bool) -> Result<PathBuf, String> {
    let parts = split_relative(relative);
    if parts.len() > MAX_DEPTH {
        return Err(format!(
            "paths deeper than {MAX_DEPTH} levels are not served"
        ));
    }
    let mut current = root.to_path_buf();
    for (index, part) in parts.iter().enumerate() {
        if *part == "." || *part == ".." {
            return Err(format!("{relative:?} is not a path inside the store"));
        }
        current.push(part);
        // A component that does not exist cannot be a symlink; only the ones
        // being created (the last, for a write) legitimately miss.
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(format!("{relative:?} goes through a link"));
            }
            Ok(_) => {}
            Err(_) if must_exist => {
                return Err(format!("no saved query at {relative:?}"));
            }
            Err(_) => {}
        }
        let _ = index;
    }
    Ok(current)
}

/// The `queries/` directory of the Kestrel config dir.
pub fn queries_dir() -> PathBuf {
    crate::config::kestrel_config_dir().join("queries")
}

#[derive(Debug, Clone)]
pub struct QueryStore {
    root: PathBuf,
}

impl QueryStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn store_file(&self) -> PathBuf {
        self.root.join("store.json")
    }

    /// A connection's directory, created on demand.
    pub fn connection_root(&self, connection_id: &str) -> Result<PathBuf, String> {
        validate_name(connection_id)?;
        let dir = self.root.join(connection_id);
        std::fs::create_dir_all(&dir)
            .map_err(|err| format!("cannot create {}: {err}", dir.display()))?;
        Ok(dir)
    }

    /// Check the on-disk version, writing `store.json` the first time.
    ///
    /// An unknown version is refused rather than reset: the store holds the user's
    /// own files, and silently serving them as if they were empty — or rewriting
    /// them — would lose work that exists nowhere else.
    pub fn ensure_version(&self) -> Result<u32, String> {
        let path = self.store_file();
        match std::fs::read(&path) {
            Ok(raw) => match serde_json::from_slice::<StoreFile>(&raw) {
                Ok(file) if file.version == STORE_VERSION => Ok(file.version),
                Ok(file) => Err(format!(
                    "{} was written by another Kestrel format (version {}, this build reads {STORE_VERSION}); the saved queries were left untouched",
                    path.display(),
                    file.version
                )),
                Err(_) => Err(format!(
                    "{} is not readable as a query store; the saved queries were left untouched",
                    path.display()
                )),
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                std::fs::create_dir_all(&self.root)
                    .map_err(|err| format!("cannot create {}: {err}", self.root.display()))?;
                let envelope = serde_json::to_vec_pretty(&StoreFile::default())
                    .map_err(|err| format!("cannot serialize the store version: {err}"))?;
                write_atomically(&self.root, &path, &envelope)?;
                Ok(STORE_VERSION)
            }
            Err(err) => Err(format!("cannot read {}: {err}", path.display())),
        }
    }

    /// Every folder and query under a connection, as a flat list of relative
    /// paths. Flat because the nesting is a presentation concern the frontend
    /// owns, and it is where the tree logic can be tested without a disk.
    pub fn list(&self, connection_id: &str) -> Result<Vec<QueryNode>, String> {
        self.ensure_version()?;
        let root = self.connection_root(connection_id)?;
        let mut nodes = Vec::new();
        walk(&root, "", 0, &mut nodes)?;
        Ok(nodes)
    }

    /// The text of a saved query.
    pub fn read(&self, connection_id: &str, path: &str) -> Result<QueryContent, String> {
        self.ensure_version()?;
        let root = self.connection_root(connection_id)?;
        let full = resolve(&root, path, true)?;
        let content = std::fs::read_to_string(&full)
            .map_err(|err| format!("cannot read {}: {err}", full.display()))?;
        Ok(QueryContent {
            path: path.to_string(),
            content,
        })
    }

    /// Write a query's text. Creates the file when it is new, replaces it when it
    /// is not, and never truncates: the text lands in a temp file next to the
    /// target and is renamed over it.
    ///
    /// The folder must already exist. A save into a folder nobody created is a
    /// caller bug, and making the folder here would hide it behind a tree the UI
    /// never listed.
    pub fn save(
        &self,
        connection_id: &str,
        path: &str,
        content: &str,
    ) -> Result<QueryNode, String> {
        self.ensure_version()?;
        let root = self.connection_root(connection_id)?;
        let parts = split_relative(path);
        let Some((name, parents)) = parts.split_last() else {
            return Err("a saved query needs a name".to_string());
        };
        validate_query_name(name)?;
        let dir = resolve(&root, &parents.join("/"), true)?;
        let full = dir.join(name);
        write_atomically(&dir, &full, content.as_bytes())?;
        node_of(&full, path)
    }

    /// Create an empty folder or an empty query.
    pub fn create(
        &self,
        connection_id: &str,
        parent: &str,
        name: &str,
        kind: QueryNodeKind,
    ) -> Result<QueryNode, String> {
        self.ensure_version()?;
        let root = self.connection_root(connection_id)?;
        let name = name.trim();
        match kind {
            QueryNodeKind::Folder => validate_name(name)?,
            QueryNodeKind::Query => validate_query_name(name)?,
        }
        let dir = resolve(&root, parent, false)?;
        std::fs::create_dir_all(&dir)
            .map_err(|err| format!("cannot create {}: {err}", dir.display()))?;
        let full = dir.join(name);
        if full.exists() {
            return Err(format!("{name:?} already exists here"));
        }
        match kind {
            QueryNodeKind::Folder => std::fs::create_dir(&full)
                .map_err(|err| format!("cannot create folder {}: {err}", full.display()))?,
            QueryNodeKind::Query => write_atomically(&dir, &full, b"")?,
        }
        node_of(&full, &join_relative(parent, name))
    }

    /// Rename a folder or a query in place, keeping it where it is.
    pub fn rename(&self, connection_id: &str, path: &str, name: &str) -> Result<QueryNode, String> {
        self.ensure_version()?;
        let root = self.connection_root(connection_id)?;
        let name = name.trim();
        let full = resolve(&root, path, true)?;
        let is_query = full.is_file();
        if is_query {
            validate_query_name(name)?;
        } else {
            validate_name(name)?;
        }
        let parent = full
            .parent()
            .ok_or_else(|| format!("{path:?} has no parent directory"))?;
        let target = parent.join(name);
        if target == full {
            return node_of(&full, path);
        }
        if target.exists() {
            return Err(format!("{name:?} already exists here"));
        }
        std::fs::rename(&full, &target)
            .map_err(|err| format!("cannot rename {}: {err}", full.display()))?;
        let relative = join_relative(
            split_relative(path)
                .iter()
                .take(split_relative(path).len().saturating_sub(1))
                .copied()
                .collect::<Vec<&str>>()
                .join("/")
                .as_str(),
            name,
        );
        node_of(&target, &relative)
    }

    /// Move a folder or a query under another folder of the same connection.
    pub fn move_to(
        &self,
        connection_id: &str,
        path: &str,
        new_parent: &str,
    ) -> Result<QueryNode, String> {
        self.ensure_version()?;
        let root = self.connection_root(connection_id)?;
        let full = resolve(&root, path, true)?;
        let target_dir = resolve(&root, new_parent, false)?;
        let name = full
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("{path:?} has no name"))?;
        if full.is_dir() && is_inside(&full, &target_dir) {
            return Err("a folder cannot be moved into itself".to_string());
        }
        std::fs::create_dir_all(&target_dir)
            .map_err(|err| format!("cannot create {}: {err}", target_dir.display()))?;
        let target = target_dir.join(name);
        if target == full {
            return node_of(&full, path);
        }
        if target.exists() {
            return Err(format!("{name:?} already exists in that folder"));
        }
        std::fs::rename(&full, &target)
            .map_err(|err| format!("cannot move {}: {err}", full.display()))?;
        node_of(&target, &join_relative(new_parent, name))
    }

    /// Delete a query, or a folder with everything inside it.
    pub fn delete(&self, connection_id: &str, path: &str) -> Result<(), String> {
        self.ensure_version()?;
        let root = self.connection_root(connection_id)?;
        let full = resolve(&root, path, true)?;
        if full == root {
            return Err("the connection root cannot be deleted".to_string());
        }
        if full.is_dir() {
            std::fs::remove_dir_all(&full)
                .map_err(|err| format!("cannot delete folder {}: {err}", full.display()))
        } else {
            std::fs::remove_file(&full)
                .map_err(|err| format!("cannot delete {}: {err}", full.display()))
        }
    }
}

/// Whether `candidate` is `ancestor` or lives under it, compared on canonical
/// paths so a rename loop cannot be smuggled in with `..` or a link.
fn is_inside(ancestor: &Path, candidate: &Path) -> bool {
    let normalize = |path: &Path| {
        std::fs::canonicalize(path).unwrap_or_else(|_| {
            path.components()
                .filter_map(|part| match part {
                    Component::CurDir => None,
                    other => Some(other.as_os_str().to_owned()),
                })
                .collect()
        })
    };
    normalize(candidate).starts_with(normalize(ancestor))
}

/// Atomic-ish write: temp file in the same directory, then rename over the
/// target. A crash mid-write can leave a stray `.tmp` and never truncates the
/// query the user had.
fn write_atomically(dir: &Path, path: &Path, bytes: &[u8]) -> Result<(), String> {
    static TMP_SEQ: AtomicU32 = AtomicU32::new(0);
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".kestrel-{}-{seq}.tmp", std::process::id()));
    std::fs::write(&tmp, bytes).map_err(|err| format!("cannot write {}: {err}", tmp.display()))?;
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("cannot replace {}: {err}", path.display()));
    }
    Ok(())
}

/// The [`QueryNode`] of one path, or a node with no size if the metadata could
/// not be read: a query whose stat failed is still worth showing.
fn node_of(full: &Path, relative: &str) -> Result<QueryNode, String> {
    let name = full
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("{relative:?} has no usable name"))?
        .to_string();
    let is_file = full.is_file();
    let meta = std::fs::metadata(full).ok();
    let modified_ms = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64);
    Ok(QueryNode {
        name,
        path: relative.to_string(),
        kind: if is_file {
            QueryNodeKind::Query
        } else {
            QueryNodeKind::Folder
        },
        extension: if is_file {
            full.extension()
                .and_then(|ext| ext.to_str())
                .map(str::to_ascii_lowercase)
        } else {
            None
        },
        size_bytes: if is_file {
            meta.as_ref().map(|m| m.len())
        } else {
            None
        },
        modified_ms,
    })
}

/// Recursively collect a directory into the flat node list.
fn walk(dir: &Path, prefix: &str, depth: usize, out: &mut Vec<QueryNode>) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err(format!(
            "folders deeper than {MAX_DEPTH} levels are not listed"
        ));
    }
    let entries =
        std::fs::read_dir(dir).map_err(|err| format!("cannot read {}: {err}", dir.display()))?;
    for entry in entries {
        let entry =
            entry.map_err(|err| format!("cannot read an entry of {}: {err}", dir.display()))?;
        let name = match entry.file_name().into_string() {
            Ok(name) => name,
            // A name this machine's filesystem cannot express as UTF-8 has no
            // display form here; skipping it beats refusing to open the tree.
            Err(_) => continue,
        };
        if name.starts_with(".kestrel-") {
            continue;
        }
        let path = join_relative(prefix, &name);
        let full = dir.join(&name);
        // A link inside the store is not content the app owns, and following it
        // would make `read` escape the tree that `resolve` just guarded.
        if entry
            .file_type()
            .map_err(|err| format!("cannot stat {}: {err}", full.display()))?
            .is_symlink()
        {
            continue;
        }
        if full.is_dir() {
            out.push(node_of(&full, &path)?);
            walk(&full, &path, depth + 1, out)?;
        } else if full.is_file() {
            out.push(node_of(&full, &path)?);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Tauri commands — registered in `lib.rs`.
// ---------------------------------------------------------------------------

/// Every folder and saved query of a connection, as flat relative paths.
#[tauri::command]
pub fn list_queries(
    store: State<'_, QueryStore>,
    connection_id: String,
) -> Result<Vec<QueryNode>, String> {
    store.list(&connection_id)
}

/// The text of one saved query.
#[tauri::command]
pub fn read_query(
    store: State<'_, QueryStore>,
    connection_id: String,
    path: String,
) -> Result<QueryContent, String> {
    store.read(&connection_id, &path)
}

/// Write a query's text, creating it when it is new.
#[tauri::command]
pub fn save_query(
    store: State<'_, QueryStore>,
    connection_id: String,
    path: String,
    content: String,
) -> Result<QueryNode, String> {
    store.save(&connection_id, &path, &content)
}

/// Create an empty folder or an empty query.
#[tauri::command]
pub fn create_query_node(
    store: State<'_, QueryStore>,
    connection_id: String,
    parent: String,
    name: String,
    kind: QueryNodeKind,
) -> Result<QueryNode, String> {
    store.create(&connection_id, &parent, &name, kind)
}

/// Rename a folder or a query where it is.
#[tauri::command]
pub fn rename_query_node(
    store: State<'_, QueryStore>,
    connection_id: String,
    path: String,
    name: String,
) -> Result<QueryNode, String> {
    store.rename(&connection_id, &path, &name)
}

/// Move a folder or a query under another folder.
#[tauri::command]
pub fn move_query_node(
    store: State<'_, QueryStore>,
    connection_id: String,
    path: String,
    new_parent: String,
) -> Result<QueryNode, String> {
    store.move_to(&connection_id, &path, &new_parent)
}

/// Delete a query, or a folder with its contents.
#[tauri::command]
pub fn delete_query_node(
    store: State<'_, QueryStore>,
    connection_id: String,
    path: String,
) -> Result<(), String> {
    store.delete(&connection_id, &path)
}

/// A connection id for a store that has never seen it, for tests and diagnostics.
pub fn unused_new_id() -> String {
    Uuid::new_v4().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(tag: &str) -> (QueryStore, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("kestrel-queries-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        (QueryStore::new(dir.clone()), dir)
    }

    fn conn(tag: &str) -> String {
        format!("conn-{tag}-{}", uuid::Uuid::new_v4())
    }

    #[test]
    fn an_empty_connection_lists_nothing_and_gets_its_version() {
        let (store, dir) = temp_store("empty");
        assert_eq!(store.list(&conn("a")).expect("list"), Vec::new());
        assert_eq!(store.ensure_version().expect("version"), STORE_VERSION);
        let raw = std::fs::read_to_string(dir.join("store.json")).expect("store.json written");
        assert!(raw.contains(&STORE_VERSION.to_string()), "got {raw}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn queries_and_folders_round_trip_through_the_store() {
        let (store, dir) = temp_store("crud");
        let c = conn("crud");

        store
            .create(&c, "", "reports", QueryNodeKind::Folder)
            .expect("folder");
        let saved = store
            .save(&c, "reports/daily.sql", "SELECT 1;\n")
            .expect("save");
        assert_eq!(saved.name, "daily.sql");
        assert_eq!(saved.extension.as_deref(), Some("sql"));
        assert_eq!(saved.kind, QueryNodeKind::Query);
        assert!(saved.size_bytes.is_some_and(|n| n > 0));

        store
            .create(&c, "reports", "nightly.py", QueryNodeKind::Query)
            .expect("empty query file");

        let nodes = store.list(&c).expect("list");
        // The store hands back whatever order the filesystem lists a directory
        // in, which is not an order it owns; what this checks is which nodes
        // come back, not in what sequence.
        let mut paths: Vec<&str> = nodes.iter().map(|n| n.path.as_str()).collect();
        paths.sort_unstable();
        assert_eq!(
            paths,
            vec!["reports", "reports/daily.sql", "reports/nightly.py"]
        );

        assert_eq!(
            store.read(&c, "reports/daily.sql").expect("read").content,
            "SELECT 1;\n"
        );

        // Rename keeps it in place; the content follows.
        store
            .rename(&c, "reports/daily.sql", "everyday.sql")
            .expect("rename");
        assert!(
            store.read(&c, "reports/daily.sql").is_err(),
            "old name gone"
        );
        assert_eq!(
            store
                .read(&c, "reports/everyday.sql")
                .expect("read")
                .content,
            "SELECT 1;\n"
        );

        // Move between folders.
        store
            .create(&c, "", "archive", QueryNodeKind::Folder)
            .expect("archive");
        let moved = store
            .move_to(&c, "reports/everyday.sql", "archive")
            .expect("move");
        assert_eq!(moved.path, "archive/everyday.sql");

        // Delete the query, then the folder that still holds one.
        store
            .delete(&c, "archive/everyday.sql")
            .expect("delete query");
        store.delete(&c, "reports").expect("delete folder");
        let paths: Vec<String> = store
            .list(&c)
            .expect("list")
            .into_iter()
            .map(|n| n.path)
            .collect();
        assert_eq!(paths, vec!["archive".to_string()]);

        // A fresh store over the same dir sees the same tree.
        assert_eq!(
            QueryStore::new(dir.clone()).list(&c).expect("reload").len(),
            1
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn names_and_paths_cannot_escape_the_store() {
        let (store, dir) = temp_store("escape");
        let c = conn("escape");
        store.save(&c, "a.sql", "x").expect("save");

        // A name that is a path, not a name.
        for bad in ["../escape.sql", "..", ".", "a\0b.sql", "back\\slash.sql"] {
            assert!(
                store.save(&c, bad, "x").is_err(),
                "save must refuse {bad:?}"
            );
            assert!(
                store.create(&c, "", bad, QueryNodeKind::Query).is_err(),
                "create must refuse {bad:?}"
            );
        }
        // A path into a folder nobody created is refused too, so a save cannot
        // quietly build a tree the explorer never listed.
        assert!(store.save(&c, "sub/dir.sql", "x").is_err());
        store
            .create(&c, "", "sub", QueryNodeKind::Folder)
            .expect("create folder");
        assert!(
            store.save(&c, "sub/dir.sql", "x").is_ok(),
            "into an existing folder"
        );
        // Reading or deleting through a traversal is refused too.
        assert!(store.read(&c, "../outside.sql").is_err());
        assert!(store.delete(&c, "../outside.sql").is_err());
        assert!(store.read(&c, "").is_err());

        // And nothing was created outside.
        assert!(!dir.join("outside.sql").exists());

        // Wrong extension for a query, right one for a folder.
        assert!(
            store
                .create(&c, "", "notes.txt", QueryNodeKind::Query)
                .is_err()
        );
        assert!(
            store
                .create(&c, "", "notes.txt", QueryNodeKind::Folder)
                .is_ok()
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_symlink_out_of_the_store_is_refused_and_not_listed() {
        let (store, dir) = temp_store("symlink");
        let c = conn("symlink");
        store.save(&c, "real.sql", "secret").expect("save");
        let outside = dir.join("outside.sql");
        std::fs::write(&outside, "not yours").expect("write outside");
        let link = store.connection_root(&c).expect("root").join("link.sql");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &link).expect("symlink");

        // Not listed…
        let paths: Vec<String> = store
            .list(&c)
            .expect("list")
            .into_iter()
            .map(|n| n.path)
            .collect();
        assert_eq!(paths, vec!["real.sql".to_string()]);
        // …and not readable.
        assert!(store.read(&c, "link.sql").is_err());

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_unknown_version_is_refused_and_leaves_the_queries_alone() {
        let (store, dir) = temp_store("version");
        let c = conn("version");
        store.save(&c, "keep.sql", "mine").expect("save");
        std::fs::write(store.store_file(), r#"{"version":99}"#).expect("write future version");

        let err = store.list(&c).expect_err("must refuse");
        assert!(err.contains("version 99"), "names the version: {err}");
        assert!(
            err.contains("left untouched"),
            "says nothing was lost: {err}"
        );
        // The query is still on disk, untouched.
        std::fs::remove_file(store.store_file()).expect("remove marker");
        assert_eq!(store.read(&c, "keep.sql").expect("read").content, "mine");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_folder_cannot_be_moved_into_itself() {
        let (store, dir) = temp_store("loop");
        let c = conn("loop");
        store
            .create(&c, "", "outer", QueryNodeKind::Folder)
            .expect("outer");
        store
            .create(&c, "outer", "inner", QueryNodeKind::Folder)
            .expect("inner");
        assert!(store.move_to(&c, "outer", "outer/inner").is_err());
        assert!(store.move_to(&c, "outer", "outer").is_err());
        // Moving it to the root is a no-op, not an error.
        assert_eq!(store.move_to(&c, "outer", "").expect("noop").path, "outer");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_name_already_used_is_refused_instead_of_overwritten() {
        let (store, dir) = temp_store("dup");
        let c = conn("dup");
        store.save(&c, "one.sql", "first").expect("save");
        store.save(&c, "two.sql", "second").expect("save");
        store.create(&c, "", "a", QueryNodeKind::Folder).expect("a");
        store.create(&c, "", "b", QueryNodeKind::Folder).expect("b");
        store.save(&c, "a/one.sql", "in a").expect("save a");

        // Rename onto a name already used in the same folder.
        assert!(store.rename(&c, "two.sql", "one.sql").is_err());
        // Move onto a name already used in the target folder.
        assert!(store.move_to(&c, "one.sql", "a").is_err());
        // Moving a query to the folder it is already in changes nothing, which is
        // what a drop on its own folder means; it is not an error.
        assert_eq!(
            store.move_to(&c, "two.sql", "").expect("noop").path,
            "two.sql"
        );
        assert_eq!(
            store.move_to(&c, "two.sql", "b").expect("move").path,
            "b/two.sql"
        );

        // Neither refusal destroyed the file it would have overwritten.
        assert_eq!(store.read(&c, "one.sql").expect("read").content, "first");
        assert_eq!(store.read(&c, "a/one.sql").expect("read").content, "in a");
        assert_eq!(store.read(&c, "b/two.sql").expect("read").content, "second");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn validation_names_the_rule_it_refuses() {
        assert!(validate_query_name("a.sql").is_ok());
        assert!(validate_query_name("a.py").is_ok());
        assert!(validate_query_name("A.SQL").is_ok(), "case is normalised");
        assert!(validate_query_name("a.txt").unwrap_err().contains(".sql"));
        assert!(validate_query_name("noext").unwrap_err().contains(".sql"));
        assert!(validate_name("  ").unwrap_err().contains("required"));
        assert!(
            validate_name("..")
                .unwrap_err()
                .contains("not a usable name")
        );
        assert!(validate_name(&"x".repeat(200)).unwrap_err().contains("120"));
    }
}
