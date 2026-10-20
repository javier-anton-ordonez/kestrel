//! Test-only helpers for process env access and temporary directories (KES-17,
//! KES-51).
//!
//! `std::env` is **process-global**: a test that mutates `HOME` /
//! `XDG_CONFIG_HOME` / `KESTREL_CONFIG_DIR` without restoring them pollutes
//! every other test under `cargo test`'s default parallel runner. That was the
//! merge finding fixed in KES-17: `config::tests::config_dir_resolution`
//! removed `HOME` and never restored it, so
//! `python::tests::config_path_falls_back_to_home` (which reads `HOME`)
//! panicked deterministically after it ran.
//!
//! Tests that touch the environment must capture an [`EnvGuard`] at the start;
//! it restores whatever they mutated when it goes out of scope — also on
//! `panic!` (RAII drop). Two tests mutating env *simultaneously* could still
//! interfere; the strict fix would be serializing env-mutating tests with a
//! global Mutex (future hint). The guard alone removes the failure class fixed
//! here: residual contamination left behind after a test finishes.
//!
//! [`TempDir`] is the same idea for files: a test that builds a directory tree
//! (a fake `PATH`, an override file, a seed database) owns a [`TempDir`] instead
//! of a path, so `remove_dir_all` runs on the way out whether the assertions
//! passed or panicked. A `remove_file` at the end of a test — the pattern the
//! LSP schema test used — cleans only the file and only when nothing failed.

/// RAII guard: captures the current value of the given env vars and restores
/// them on `Drop`.
pub(crate) struct EnvGuard {
    saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
}

impl EnvGuard {
    /// Captures the current state of `vars` so it can be restored later.
    pub(crate) fn capture(vars: &[&'static str]) -> Self {
        let saved = vars
            .iter()
            .map(|var| (*var, std::env::var_os(var)))
            .collect();
        Self { saved }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (var, value) in &self.saved {
            // SAFETY: test-only helper. Rust 2024 marks set_var/remove_var
            // unsafe because the environment is process-global and other
            // threads may read it concurrently. In tests this is the accepted
            // pattern; EnvGuard is not a serialization primitive (a global
            // Mutex around env-mutating tests would be the strict fix) but
            // guarantees the property that matters here: **leak-free across
            // tests** — the captured state is restored on scope exit (also on
            // panic) instead of leaking for the rest of the process, which is
            // what broke the KES-12/KES-17 merge.
            match value {
                Some(v) => unsafe { std::env::set_var(var, v) },
                None => unsafe { std::env::remove_var(var) },
            }
        }
    }
}

/// RAII directory under the system temp dir: created by [`TempDir::new`] with
/// `kestrel-<tag>-<pid>-<n>` as the name, removed on `Drop` — including when the
/// test panics, which is the case a plain `remove_file` at the end of a test
/// never covers.
pub(crate) struct TempDir {
    path: std::path::PathBuf,
}

impl TempDir {
    /// Create a fresh directory for `tag`, replacing a leftover of a previous
    /// run that had the same tag and pid. The counter at the end of the name is
    /// what keeps two directories of the same tag inside one run on different
    /// paths: without it the second `new` would delete the first one's tree.
    pub(crate) fn new(tag: &str) -> Self {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let count = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kestrel-{tag}-{}-{count}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    pub(crate) fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::TempDir;

    #[test]
    fn two_directories_of_one_tag_get_distinct_paths() {
        let first = TempDir::new("test-env-tag");
        let second = TempDir::new("test-env-tag");

        assert_ne!(first.path(), second.path());
        assert!(
            first.path().is_dir() && second.path().is_dir(),
            "both directories exist: {:?} {:?}",
            first.path(),
            second.path()
        );
        let prefix = format!("kestrel-test-env-tag-{}", std::process::id());
        assert!(
            first
                .path()
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(&prefix)),
            "the name keeps the prefix {prefix}: {:?}",
            first.path()
        );
    }
}
