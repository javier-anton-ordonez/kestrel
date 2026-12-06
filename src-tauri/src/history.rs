//! Per-connection history of executed queries — KES-8.
//!
//! Every run that goes through the `run_query` command is recorded here, so one
//! hook covers both workspaces that run queries (the SQL editor and the Redis
//! CLI). The store is a single file next to the other config-dir stores:
//!
//! ```text
//! <kestrel_config_dir()>/history.json
//! {"version":1,"entries":[{"id":"<uuid>","connectionId":"<uuid>",
//!   "sql":"<text>","ranAtMs":1764864000000,"ok":true,"runs":1}]}
//! ```
//!
//! Rules, and why they hold:
//!
//! - **Entries are newest first and capped per connection**
//!   ([`MAX_ENTRIES_PER_CONNECTION`]): the panel lists them by hand, and a
//!   bounded file is what keeps a rewrite after every run cheap.
//! - **A repeated statement collapses onto one row**: every entry of the
//!   same connection holding the exact same text — including duplicates an
//!   older file may already contain — merges into the newest of them: the
//!   survivor keeps its id, takes a fresh instant, the latest outcome and
//!   the sum of every copy's `runs` plus one, and moves to the front of the
//!   list. So the panel shows one row per statement with a count of its
//!   executions, whatever ran in between. The list is per connection, so
//!   another connection's runs never take part in a collapse.
//! - **Recording is best-effort**: a history write that fails is logged and the
//!   run's result is still returned. The results are what the user asked for;
//!   bookkeeping must never cost them.
//! - **A run that never reached the engine is still recorded** (as `ok:false`):
//!   "the connection was refused" is a fallo the user will want to see again.
//! - **A missing, corrupt or future-versioned file starts empty**, the way
//!   `connections.json` does and unlike the saved-queries store: history is
//!   derived data that re-accumulates, so a reset costs nothing typed.
//!
//! The tests build the store over a temp dir and drive one of them through
//! `KESTREL_CONFIG_DIR`, the config-dir override of `config.rs` — no test ever
//! touches the real `~/.config/kestrel`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::State;
use uuid::Uuid;

/// On-disk format version. Bump only with a migration here.
const STORE_VERSION: u32 = 1;

/// Runs kept per connection: the panel lists them by hand, and a bounded file
/// is what keeps a rewrite after every run cheap.
const MAX_ENTRIES_PER_CONNECTION: usize = 100;

/// One recorded execution: what ran, on which connection, when, and whether it
/// ended in an error. `ok` is false both for a failing statement and for a run
/// that never reached the engine (connection refused). `runs` is the total
/// number of executions of this statement on this connection, this one
/// included; a file written before the field existed reads as one run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: String,
    pub connection_id: String,
    pub sql: String,
    pub ran_at_ms: u64,
    pub ok: bool,
    #[serde(default = "one_run")]
    pub runs: u32,
}

/// The count an entry read from a file written before `runs` existed.
fn one_run() -> u32 {
    1
}

/// The file shape: `{"version":1,"entries":[…]}`, newest first.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryFile {
    version: u32,
    entries: Vec<HistoryEntry>,
}

impl Default for HistoryFile {
    fn default() -> Self {
        Self {
            version: STORE_VERSION,
            entries: Vec::new(),
        }
    }
}

/// Owns `history.json` under the Kestrel config dir. Cheap to clone-construct;
/// managed by Tauri as app state from `kestrel_config_dir()`.
#[derive(Debug, Clone)]
pub struct HistoryStore {
    dir: PathBuf,
}

impl HistoryStore {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// The `history.json` file path for this store.
    pub fn history_file(&self) -> PathBuf {
        self.dir.join("history.json")
    }

    /// The runs of one connection, newest first.
    pub fn list(&self, connection_id: &str) -> Result<Vec<HistoryEntry>, String> {
        Ok(self
            .load_file()?
            .entries
            .into_iter()
            .filter(|entry| entry.connection_id == connection_id)
            .collect())
    }

    /// Record one executed run under its connection, newest first.
    ///
    /// A run whose text is blank is not an execution and is ignored. When
    /// entries of the same connection hold the exact same text, they all
    /// collapse into the newest of them — which keeps its id, takes a fresh
    /// instant, the latest outcome and every copy's `runs` summed plus one —
    /// and that survivor moves to the front of the list. Otherwise a new
    /// entry with `runs` 1 leads the list. The connection's list then keeps
    /// at most [`MAX_ENTRIES_PER_CONNECTION`] runs, the oldest falling off.
    pub fn record(&self, connection_id: &str, sql: &str, ok: bool) -> Result<(), String> {
        if sql.trim().is_empty() {
            return Ok(());
        }
        let mut file = self.load_file()?;
        let ran_at_ms = now_ms();
        let matches: Vec<usize> = file
            .entries
            .iter()
            .enumerate()
            .filter(|(_, existing)| existing.connection_id == connection_id && existing.sql == sql)
            .map(|(index, _)| index)
            .collect();
        match matches.first().copied() {
            Some(newest_index) => {
                let mut merged = 0u32;
                for &index in matches.iter().skip(1).rev() {
                    merged += file.entries.remove(index).runs;
                }
                let mut survivor = file.entries.remove(newest_index);
                survivor.ran_at_ms = ran_at_ms;
                survivor.ok = ok;
                survivor.runs += merged + 1;
                file.entries.insert(0, survivor);
            }
            None => file.entries.insert(
                0,
                HistoryEntry {
                    id: Uuid::new_v4().to_string(),
                    connection_id: connection_id.to_string(),
                    sql: sql.to_string(),
                    ran_at_ms,
                    ok,
                    runs: 1,
                },
            ),
        }
        let mut kept = 0usize;
        file.entries.retain(|entry| {
            if entry.connection_id != connection_id {
                return true;
            }
            kept += 1;
            kept <= MAX_ENTRIES_PER_CONNECTION
        });
        self.write_file(&file)
    }

    /// Remove one entry by id, resolving with it; `None` when it is already
    /// gone, which makes a repeated removal a no-op instead of an error.
    pub fn remove(&self, entry_id: &str) -> Result<Option<HistoryEntry>, String> {
        let mut file = self.load_file()?;
        let Some(index) = file.entries.iter().position(|entry| entry.id == entry_id) else {
            return Ok(None);
        };
        let removed = file.entries.remove(index);
        self.write_file(&file)?;
        Ok(Some(removed))
    }

    /// Load the file, never crashing on bad content: a missing file is an
    /// empty history, and a corrupt one or an unknown `version` resets to
    /// empty (history is derived data — see the module docs for why that is
    /// the right policy here and not for saved queries). Real I/O errors are
    /// surfaced.
    fn load_file(&self) -> Result<HistoryFile, String> {
        let path = self.history_file();
        let raw = match std::fs::read(&path) {
            Ok(raw) => raw,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(HistoryFile::default());
            }
            Err(err) => return Err(format!("cannot read {}: {err}", path.display())),
        };
        match serde_json::from_slice::<HistoryFile>(&raw) {
            Ok(file) if file.version == STORE_VERSION => Ok(file),
            Ok(_) => {
                eprintln!(
                    "[kestrel] ignored {}: unsupported history version (resetting to v1)",
                    path.display()
                );
                Ok(HistoryFile::default())
            }
            Err(_) => {
                eprintln!(
                    "[kestrel] ignored {}: corrupt JSON (starting with an empty history)",
                    path.display()
                );
                Ok(HistoryFile::default())
            }
        }
    }

    /// Atomic-ish write: serialize to a temp file in the same directory, then
    /// rename over the target (atomic on the same filesystem on Linux). A crash
    /// mid-write can leave a stray `.tmp` file but never a truncated history.
    fn write_file(&self, file: &HistoryFile) -> Result<(), String> {
        static TMP_SEQ: AtomicU32 = AtomicU32::new(0);
        let path = self.history_file();
        let dir = path
            .parent()
            .ok_or_else(|| format!("history path {} has no parent directory", path.display()))?;
        std::fs::create_dir_all(dir)
            .map_err(|err| format!("cannot create history dir {}: {err}", dir.display()))?;
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(
            ".{}.{}.{seq}.tmp",
            path.file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("history"),
            std::process::id()
        ));
        let contents = serde_json::to_string_pretty(file)
            .map_err(|err| format!("cannot serialize history: {err}"))?;
        std::fs::write(&tmp, contents)
            .map_err(|err| format!("cannot write {}: {err}", tmp.display()))?;
        std::fs::rename(&tmp, &path)
            .map_err(|err| format!("cannot replace {}: {err}", path.display()))
    }
}

/// Milliseconds since the Unix epoch, the unit `ran_at_ms` is stored in.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

/// The runs of one connection, newest first, as the panel lists them.
#[tauri::command]
pub fn list_history(
    store: State<'_, HistoryStore>,
    connection_id: String,
) -> Result<Vec<HistoryEntry>, String> {
    store.list(&connection_id)
}

/// Remove one history entry by id. Idempotent.
#[tauri::command]
pub fn delete_history_entry(
    store: State<'_, HistoryStore>,
    entry_id: String,
) -> Result<(), String> {
    store.remove(&entry_id).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_env::{EnvGuard, TempDir};

    fn store_for(tag: &str) -> (HistoryStore, TempDir) {
        let dir = TempDir::new(tag);
        (HistoryStore::new(dir.path().to_path_buf()), dir)
    }

    /// Every run keeps its text, connection, instant and outcome.
    #[test]
    fn a_recorded_run_keeps_text_connection_instant_and_outcome() {
        let (store, _dir) = store_for("history-record");
        store.record("conn-a", "SELECT 1", true).expect("ok run");
        store
            .record("conn-a", "SELECT * FROM missing", false)
            .expect("failed run");

        let listed = store.list("conn-a").expect("list");
        assert_eq!(listed.len(), 2);

        let failed = &listed[0];
        assert_eq!(failed.sql, "SELECT * FROM missing");
        assert_eq!(failed.connection_id, "conn-a");
        assert!(!failed.ok);
        assert!(failed.ran_at_ms > 0, "the instant is recorded");
        assert!(!failed.id.is_empty(), "each entry has an id");
        assert_eq!(failed.runs, 1, "a first execution counts one run");

        assert_eq!(listed[1].sql, "SELECT 1");
        assert!(listed[1].ok);
        assert_eq!(listed[1].runs, 1);
    }

    /// The list is per connection and newest first.
    #[test]
    fn list_answers_only_the_asked_connection_newest_first() {
        let (store, _dir) = store_for("history-list");
        store.record("conn-a", "SELECT 1", true).expect("first");
        store
            .record("conn-b", "GET key", true)
            .expect("other connection");
        store.record("conn-a", "SELECT 2", true).expect("second");

        let a = store.list("conn-a").expect("list a");
        let texts: Vec<&str> = a.iter().map(|entry| entry.sql.as_str()).collect();
        assert_eq!(texts, vec!["SELECT 2", "SELECT 1"]);

        let b = store.list("conn-b").expect("list b");
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].connection_id, "conn-b");

        assert!(store.list("conn-c").expect("unknown connection").is_empty());
    }

    /// The cap drops the oldest runs of the connection that overflows, and only
    /// that connection.
    #[test]
    fn the_cap_keeps_the_newest_runs_of_each_connection() {
        let (store, _dir) = store_for("history-cap");
        for index in 0..(MAX_ENTRIES_PER_CONNECTION + 5) {
            store
                .record("conn-a", &format!("SELECT {index}"), true)
                .expect("record");
        }
        store
            .record("conn-b", "PING", true)
            .expect("other connection");

        let a = store.list("conn-a").expect("list a");
        assert_eq!(a.len(), MAX_ENTRIES_PER_CONNECTION);
        assert_eq!(
            a[0].sql,
            format!("SELECT {}", MAX_ENTRIES_PER_CONNECTION + 4)
        );
        assert!(
            a.iter().all(|entry| entry.sql != "SELECT 0"),
            "the oldest run fell off the cap"
        );

        assert_eq!(store.list("conn-b").expect("list b").len(), 1);
    }

    /// The same text anywhere in the connection's history collapses onto that
    /// entry: the old row disappears, the survivor moves to the top keeping
    /// its id, the rest of the list keeps its order, and the count is the
    /// total of executions including this one.
    #[test]
    fn the_same_text_collapses_in_any_position_and_moves_to_the_top() {
        let (store, _dir) = store_for("history-dedup");
        store.record("conn-a", "SELECT 1", true).expect("first");
        let first = store.list("conn-a").expect("list");
        let original_id = first[0].id.clone();
        let first_at = first[0].ran_at_ms;

        store.record("conn-a", "SELECT 2", true).expect("different");
        store
            .record("conn-a", "SELECT 1", false)
            .expect("first again");

        let listed = store.list("conn-a").expect("list");
        assert_eq!(listed.len(), 2, "the duplicate collapses wherever it sits");
        let texts: Vec<&str> = listed.iter().map(|entry| entry.sql.as_str()).collect();
        assert_eq!(texts, vec!["SELECT 1", "SELECT 2"]);
        assert_eq!(listed[0].id, original_id, "the survivor keeps its id");
        assert_eq!(listed[0].runs, 2, "the count totals every execution");
        assert!(!listed[0].ok, "the latest outcome wins");
        assert!(listed[0].ran_at_ms >= first_at, "the instant moves forward");
        assert_eq!(listed[1].runs, 1, "the other entry is untouched");
    }

    /// Every execution of the same statement adds to its count, the newest
    /// outcome included.
    #[test]
    fn the_runs_count_accumulates_every_execution() {
        let (store, _dir) = store_for("history-count");
        store.record("conn-a", "SELECT 1", true).expect("first");
        store.record("conn-a", "SELECT 1", true).expect("second");
        store.record("conn-a", "SELECT 1", false).expect("third");

        let listed = store.list("conn-a").expect("list");
        assert_eq!(listed.len(), 1, "three executions are one row");
        assert_eq!(listed[0].runs, 3, "the count totals every execution");
        assert!(!listed[0].ok, "the latest outcome wins");
    }

    /// A file written by the previous release can already hold the same
    /// statement twice — the boss's A, B, A. Recording A collapses every
    /// copy onto the newest one: one SELECT 1 row with the total of all of
    /// them plus this run, the other statement keeping its place and its
    /// own count.
    #[test]
    fn a_legacy_file_with_duplicate_rows_collapses_them_all_into_one_counted_row() {
        let (store, _dir) = store_for("history-legacy-dupes");
        std::fs::write(
            store.history_file(),
            r#"{"version":1,"entries":[
                {"id":"a-new","connectionId":"conn-a","sql":"SELECT 1","ranAtMs":1700000000002,"ok":true},
                {"id":"b","connectionId":"conn-a","sql":"SELECT 2","ranAtMs":1700000000001,"ok":true},
                {"id":"a-old","connectionId":"conn-a","sql":"SELECT 1","ranAtMs":1700000000000,"ok":false}
            ]}"#,
        )
        .expect("seed file");

        store.record("conn-a", "SELECT 1", true).expect("record");

        let listed = store.list("conn-a").expect("list");
        assert_eq!(
            listed.len(),
            2,
            "both SELECT 1 copies collapsed into one row"
        );
        let texts: Vec<&str> = listed.iter().map(|entry| entry.sql.as_str()).collect();
        assert_eq!(
            texts,
            vec!["SELECT 1", "SELECT 2"],
            "the other statement keeps its place"
        );
        assert_eq!(listed[0].id, "a-new", "the newest copy is the survivor");
        assert_eq!(
            listed[0].runs, 3,
            "both legacy runs (1 + 1, the serde default) plus this one"
        );
        assert!(listed[0].ok, "the latest outcome wins");
        assert_eq!(
            listed[1].id, "b",
            "the untouched statement keeps its own row"
        );
        assert_eq!(listed[1].runs, 1, "and its own count");
    }

    /// Duplicates that already carry counts merge into their total plus this
    /// run, and only they: the neighbouring statement's count is untouched.
    #[test]
    fn duplicate_rows_that_already_count_merge_into_their_total_plus_one() {
        let (store, _dir) = store_for("history-merge-counts");
        std::fs::write(
            store.history_file(),
            r#"{"version":1,"entries":[
                {"id":"a-new","connectionId":"conn-a","sql":"SELECT 1","ranAtMs":1700000000002,"ok":true,"runs":2},
                {"id":"b","connectionId":"conn-a","sql":"SELECT 2","ranAtMs":1700000000001,"ok":true,"runs":5},
                {"id":"a-old","connectionId":"conn-a","sql":"SELECT 1","ranAtMs":1700000000000,"ok":true,"runs":3}
            ]}"#,
        )
        .expect("seed file");

        store.record("conn-a", "SELECT 1", false).expect("record");

        let listed = store.list("conn-a").expect("list");
        assert_eq!(listed.len(), 2, "the two counted copies merged into one");
        assert_eq!(listed[0].id, "a-new");
        assert_eq!(listed[0].runs, 6, "2 + 3 + this run");
        assert!(!listed[0].ok, "the latest outcome wins");
        assert_eq!(listed[1].id, "b");
        assert_eq!(listed[1].runs, 5, "the neighbouring count is untouched");
    }

    /// A file written before the field existed reads as one run per entry,
    /// the next execution of that statement counts two, and the file version
    /// stays 1.
    #[test]
    fn an_old_file_without_runs_reads_as_one_and_the_next_run_counts_two() {
        let (store, _dir) = store_for("history-old-file");
        std::fs::write(
            store.history_file(),
            r#"{"version":1,"entries":[{"id":"old","connectionId":"conn-a","sql":"SELECT 1","ranAtMs":1700000000000,"ok":true}]}"#,
        )
        .expect("seed file");

        let listed = store.list("conn-a").expect("list");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].runs, 1, "a file without runs reads as one run");

        store.record("conn-a", "SELECT 1", true).expect("record");
        let after = store.list("conn-a").expect("list");
        assert_eq!(after.len(), 1, "the old entry collapses, not duplicates");
        assert_eq!(after[0].runs, 2, "the next execution increments the count");

        let raw = std::fs::read_to_string(store.history_file()).expect("read back");
        let file: serde_json::Value = serde_json::from_str(&raw).expect("json");
        assert_eq!(file["version"], 1, "the file version stays 1");
    }

    /// The cap runs after the collapse: a collision never grows the list, and
    /// a new run past the top still drops the oldest row.
    #[test]
    fn the_cap_still_applies_after_a_collision_collapses() {
        let (store, _dir) = store_for("history-cap-dedup");
        for index in 0..MAX_ENTRIES_PER_CONNECTION {
            store
                .record("conn-a", &format!("SELECT {index}"), true)
                .expect("record");
        }
        store
            .record("conn-a", "SELECT 0", true)
            .expect("collapse the oldest");

        let collapsed = store.list("conn-a").expect("list");
        assert_eq!(
            collapsed.len(),
            MAX_ENTRIES_PER_CONNECTION,
            "the collapse does not grow the list"
        );
        assert_eq!(collapsed[0].sql, "SELECT 0");
        assert_eq!(collapsed[0].runs, 2);

        store
            .record("conn-a", "SELECT new", true)
            .expect("overflow");
        let capped = store.list("conn-a").expect("list");
        assert_eq!(
            capped.len(),
            MAX_ENTRIES_PER_CONNECTION,
            "the cap applies after the collapse"
        );
        assert_eq!(capped[0].sql, "SELECT new");
        assert_eq!(
            capped[1].sql, "SELECT 0",
            "the collapsed entry survived near the top"
        );
        assert!(
            capped.iter().all(|entry| entry.sql != "SELECT 1"),
            "the oldest row fell off the cap"
        );
    }

    /// Two connections running the same text keep their own counts and their
    /// own outcomes; a run on one never collapses or bumps the other's entry.
    #[test]
    fn each_connection_counts_its_own_executions_separately() {
        let (store, _dir) = store_for("history-per-conn");
        store.record("conn-a", "SELECT 1", true).expect("a first");
        store.record("conn-b", "SELECT 1", true).expect("b first");
        store.record("conn-a", "SELECT 1", true).expect("a second");
        store.record("conn-b", "SELECT 1", false).expect("b second");

        let a = store.list("conn-a").expect("list a");
        assert_eq!(a.len(), 1, "conn-a collapses its own duplicate");
        assert_eq!(a[0].runs, 2, "conn-a counts only its own executions");
        assert!(a[0].ok, "conn-b's outcome never lands on conn-a");

        let b = store.list("conn-b").expect("list b");
        assert_eq!(b.len(), 1, "conn-b collapses its own duplicate");
        assert_eq!(b[0].runs, 2, "conn-b counts only its own executions");
        assert!(!b[0].ok);
        assert_ne!(a[0].id, b[0].id, "the two are separate entries");
    }

    /// Removing takes exactly that entry out and is idempotent.
    #[test]
    fn remove_takes_one_entry_out_and_stays_idempotent() {
        let (store, _dir) = store_for("history-remove");
        store.record("conn-a", "SELECT 1", true).expect("first");
        store.record("conn-a", "SELECT 2", false).expect("second");
        let entries = store.list("conn-a").expect("list");
        assert_eq!(entries.len(), 2);

        let removed = store
            .remove(&entries[0].id)
            .expect("remove")
            .expect("an entry to remove");
        assert_eq!(removed.sql, "SELECT 2");
        assert_eq!(store.list("conn-a").expect("after").len(), 1);

        assert!(store.remove(&entries[0].id).expect("idempotent").is_none());
        assert!(store.remove("no-such-id").expect("unknown").is_none());
        assert_eq!(store.list("conn-a").expect("final").len(), 1);
    }

    /// An empty run is not a query execution and never becomes an entry.
    #[test]
    fn a_blank_run_is_not_recorded() {
        let (store, _dir) = store_for("history-blank");
        store.record("conn-a", "", true).expect("empty text");
        store
            .record("conn-a", "   \n\t ", false)
            .expect("whitespace only");
        assert!(store.list("conn-a").expect("list").is_empty());
    }

    /// The store lives under `kestrel_config_dir()`, so the test drives it
    /// through `KESTREL_CONFIG_DIR` — the override of `config.rs` — keeping the
    /// variable set only for the resolution itself and restoring it before any
    /// file is touched. A fresh store over the same dir reads back what the
    /// first one wrote, which is what closing and reopening the app does.
    #[test]
    fn the_store_reads_and_writes_history_json_under_the_config_dir_override() {
        let dir = TempDir::new("history-override");
        let resolved = {
            let _guard = EnvGuard::capture(&["KESTREL_CONFIG_DIR"]);
            unsafe {
                std::env::set_var("KESTREL_CONFIG_DIR", dir.path());
            }
            let path = crate::config::kestrel_config_dir();
            drop(_guard);
            path
        };

        let store = HistoryStore::new(resolved.clone());
        assert_eq!(store.history_file(), dir.path().join("history.json"));

        std::fs::write(
            store.history_file(),
            r#"{"version":1,"entries":[{"id":"e1","connectionId":"conn-a","sql":"SELECT 1","ranAtMs":1700000000000,"ok":false}]}"#,
        )
        .expect("seed file");
        let listed = store.list("conn-a").expect("list");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "e1");
        assert_eq!(listed[0].sql, "SELECT 1");
        assert_eq!(listed[0].ran_at_ms, 1700000000000);
        assert!(!listed[0].ok);
        assert!(store.list("conn-b").expect("other connection").is_empty());

        store.record("conn-a", "SELECT 2", true).expect("record");
        let next_session = HistoryStore::new(resolved);
        let all = next_session.list("conn-a").expect("reload");
        assert_eq!(
            all.len(),
            2,
            "the second session reads what the first wrote"
        );
        assert!(all[0].ok);
        assert_eq!(all[0].sql, "SELECT 2");
    }

    /// A corrupt or future-versioned file reads as empty instead of crashing,
    /// and the store keeps working over it.
    #[test]
    fn a_corrupt_or_future_file_starts_empty_and_still_records() {
        let (store, _dir) = store_for("history-corrupt");
        std::fs::write(store.history_file(), b"not json at all").expect("corrupt seed");
        assert!(
            store
                .list("conn-a")
                .expect("corrupt reads as empty")
                .is_empty()
        );

        store.record("conn-a", "SELECT 1", true).expect("record");
        assert_eq!(store.list("conn-a").expect("list").len(), 1);

        std::fs::write(store.history_file(), br#"{"version":99,"entries":[]}"#)
            .expect("future seed");
        assert!(
            store
                .list("conn-a")
                .expect("future reads as empty")
                .is_empty()
        );
    }
}
