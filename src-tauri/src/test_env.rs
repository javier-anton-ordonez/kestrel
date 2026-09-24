//! Test-only helpers for process env access (KES-17).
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
