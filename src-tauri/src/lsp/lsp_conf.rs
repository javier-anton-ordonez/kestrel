//! The user's language-server override — KES-51.
//!
//! `<kestrel config dir>/lsp.json` (Kestrel's default: `~/.config/kestrel/lsp.json`)
//! lets the user say which server Kestrel must start for a language, instead of
//! the PATH discovery of [`super::discovery`]:
//!
//! ```json
//! {
//!   "version": 1,
//!   "servers": {
//!     "python": { "program": "/home/me/venv/bin/pylsp", "args": [] },
//!     "sql": { "program": "/home/me/bin/sql-language-server", "args": ["up", "--method", "stdio"] }
//!   }
//! }
//! ```
//!
//! The three rules of the file (ADR-014 § override), the same contract the saved
//! queries of KES-9 already follow and deliberately *not* the one
//! `connections.json` follows:
//!
//! - A missing file is the normal case, not an error: there is simply no
//!   override and discovery answers.
//! - An unknown `version` is **refused, naming the version**, and the file is
//!   never rewritten or "reset" — an override is a file the user hand-wrote, so
//!   a silent reset would discard a file that exists nowhere else.
//! - Invalid JSON is an error string the UI can show, never a panic.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::discovery::Language;

/// On-disk format version. Bump only with a migration here.
pub const OVERRIDE_VERSION: u32 = 1;

/// The whole file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LspOverride {
    pub version: u32,
    /// Per language, keyed by [`Language::id`]. A language Kestrel does not
    /// know yet is kept as it is written rather than dropped, so a future
    /// language does not make an existing file unreadable.
    #[serde(default)]
    pub servers: HashMap<String, ServerSpec>,
}

/// One entry of `servers`: the program to run and its arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerSpec {
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
}

impl LspOverride {
    /// The server the user pinned for `language`, if any.
    pub fn server_for(&self, language: Language) -> Option<&ServerSpec> {
        self.servers.get(language.id())
    }
}

/// `<config dir>/lsp.json` — the file [`read`] is called with.
pub fn override_path() -> PathBuf {
    crate::config::kestrel_config_dir().join("lsp.json")
}

/// Read the override at `path`: `Ok(None)` when there is no file (the normal
/// case), `Ok(Some(_))` for a well-formed `version: 1` file, and `Err` with a
/// message for the user otherwise. Nothing is written, ever.
pub fn read(path: &Path) -> Result<Option<LspOverride>, String> {
    match std::fs::read(path) {
        Ok(raw) => parse(path, &raw).map(Some),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("cannot read {}: {err}", path.display())),
    }
}

fn parse(path: &Path, raw: &[u8]) -> Result<LspOverride, String> {
    let parsed: LspOverride = serde_json::from_slice(raw)
        .map_err(|err| format!("{} is not a Kestrel LSP override: {err}", path.display()))?;
    if parsed.version != OVERRIDE_VERSION {
        return Err(format!(
            "{} was written by another Kestrel format (version {}, this build reads version {OVERRIDE_VERSION}); the file was left untouched",
            path.display(),
            parsed.version
        ));
    }
    for (language, spec) in &parsed.servers {
        if spec.program.trim().is_empty() {
            return Err(format!(
                "{} names no program for the \"{language}\" server; the file was left untouched",
                path.display()
            ));
        }
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_env::{EnvGuard, TempDir};

    fn write(dir: &Path, body: &str) -> PathBuf {
        let path = dir.join("lsp.json");
        std::fs::write(&path, body).expect("write override");
        path
    }

    #[test]
    fn no_file_is_the_normal_case_and_not_an_error() {
        let dir = TempDir::new("lsp-conf-missing");
        assert_eq!(read(&dir.path().join("lsp.json")).expect("missing"), None);
    }

    #[test]
    fn a_v1_override_pins_a_server_for_a_language() {
        let dir = TempDir::new("lsp-conf-read");
        let path = write(
            dir.path(),
            r#"{"version":1,"servers":{"python":{"program":"/opt/venv/bin/pylsp","args":["-v"]}}}"#,
        );

        let parsed = read(&path).expect("read").expect("present");
        assert_eq!(parsed.version, OVERRIDE_VERSION);
        let spec = parsed.server_for(Language::Python).expect("python");
        assert_eq!(spec.program, "/opt/venv/bin/pylsp");
        assert_eq!(spec.args, vec!["-v"]);
        assert_eq!(parsed.server_for(Language::Sql), None);
    }

    #[test]
    fn an_unknown_version_is_refused_naming_it_and_never_rewritten() {
        let dir = TempDir::new("lsp-conf-version");
        let raw = r#"{"version":99,"servers":{"python":{"program":"pylsp"}}}"#;
        let path = write(dir.path(), raw);

        let err = read(&path).expect_err("future version");
        assert!(err.contains("version 99"), "names the version: {err}");
        assert_eq!(std::fs::read_to_string(&path).expect("untouched"), raw);
    }

    #[test]
    fn invalid_json_is_a_message_for_the_user_not_a_panic() {
        let dir = TempDir::new("lsp-conf-invalid");
        let path = write(dir.path(), r#"{"version":1,"servers":"#);

        let err = read(&path).expect_err("invalid json");
        assert!(err.contains("lsp.json"), "names the file: {err}");
        assert!(err.contains("not a Kestrel LSP override"), "{err}");
    }

    #[test]
    fn a_file_without_a_version_is_refused() {
        let dir = TempDir::new("lsp-conf-noversion");
        let path = write(dir.path(), r#"{"servers":{"python":{"program":"pylsp"}}}"#);

        let err = read(&path).expect_err("no version declared");
        assert!(err.contains("missing field"), "{err}");
    }

    #[test]
    fn a_language_pinned_to_no_program_is_refused() {
        let dir = TempDir::new("lsp-conf-empty");
        let path = write(
            dir.path(),
            r#"{"version":1,"servers":{"python":{"program":"  "}}}"#,
        );

        let err = read(&path).expect_err("no program");
        assert!(err.contains("\"python\""), "names the language: {err}");
    }

    #[test]
    fn an_override_kestrel_writes_reads_back() {
        let dir = TempDir::new("lsp-conf-roundtrip");
        let written = LspOverride {
            version: OVERRIDE_VERSION,
            servers: HashMap::from([(
                Language::Sql.id().to_string(),
                ServerSpec {
                    program: "/opt/sqls/bin/sql-language-server".to_string(),
                    args: vec![
                        "up".to_string(),
                        "--method".to_string(),
                        "stdio".to_string(),
                    ],
                },
            )]),
        };
        let path = dir.path().join("lsp.json");
        let raw = serde_json::to_string_pretty(&written).expect("serialize");
        std::fs::write(&path, raw).expect("write override");

        assert_eq!(read(&path).expect("read"), Some(written));
    }

    #[test]
    fn a_language_kestrel_does_not_know_yet_is_kept_as_written() {
        let dir = TempDir::new("lsp-conf-unknown");
        let path = write(
            dir.path(),
            r#"{"version":1,"servers":{"rust":{"program":"rust-analyzer","args":[]}}}"#,
        );

        let parsed = read(&path).expect("read").expect("present");
        assert_eq!(parsed.server_for(Language::Sql), None);
        assert_eq!(
            parsed.servers.get("rust").expect("kept").program,
            "rust-analyzer"
        );
    }

    /// `KESTREL_CONFIG_DIR` decides where the override lives, and the test moves
    /// it for its duration: the guard restores the variable when the test ends.
    #[test]
    fn the_override_lives_in_the_kestrel_config_dir() {
        let dir = TempDir::new("lsp-conf-path");
        let _guard = EnvGuard::capture(&["KESTREL_CONFIG_DIR"]);
        unsafe {
            std::env::set_var("KESTREL_CONFIG_DIR", dir.path());
        }
        assert_eq!(override_path(), dir.path().join("lsp.json"));
    }
}
