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
/// `kestrel-<tag>-<pid>` as the name, removed on `Drop` — including when the
/// test panics, which is the case a plain `remove_file` at the end of a test
/// never covers.
pub(crate) struct TempDir {
    path: std::path::PathBuf,
}

impl TempDir {
    /// Create a fresh directory for `tag`, replacing a leftover of a previous
    /// run that had the same tag and pid.
    pub(crate) fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!("kestrel-{tag}-{}", std::process::id()));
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
