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
//! `panic!` (RAII drop).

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
            // threads may read it concurrently; in tests this is the accepted
            // pattern (the same claim the pre-KES-17 tests made), with the
            // crucial difference that EnvGuard restores the captured state
            // when the test ends instead of leaking it for the rest of the
            // process.
            match value {
                Some(v) => unsafe { std::env::set_var(var, v) },
                None => unsafe { std::env::remove_var(var) },
            }
        }
    }
}
