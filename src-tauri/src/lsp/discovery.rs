//! Language server discovery on the PATH — KES-51.
//!
//! The order is fixed and documented (`docs/adr-014-lsp-client.md`): the first
//! candidate of the language that is an executable file on the PATH wins, and
//! the candidate order is what decides — `pylsp` anywhere beats
//! `pyright-langserver` in an earlier directory. When nothing is found there is
//! no server for that language, which is the normal case the editor reports as
//! such and never papers over.
//!
//! The PATH is a parameter, not the environment: the caller reads the process
//! PATH and passes it in, so discovery itself has no hidden input and the tests
//! run against a directory they built, not against whatever the machine has
//! installed.

use std::path::{Path, PathBuf};

/// Separator of the PATH on the platform v1 targets (Linux, ADR-001).
const PATH_SEPARATOR: char = ':';

/// One server to look for: the binary name and the arguments that put it in
/// stdio mode.
struct Candidate {
    program: &'static str,
    args: &'static [&'static str],
}

const PYLSP: Candidate = Candidate {
    program: "pylsp",
    args: &[],
};

const PYRIGHT: Candidate = Candidate {
    program: "pyright-langserver",
    args: &["--stdio"],
};

const SQL_LANGUAGE_SERVER: Candidate = Candidate {
    program: "sql-language-server",
    args: &["up", "--method", "stdio"],
};

/// The languages Kestrel looks an external server up for.
///
/// The serialized form is the same lowercase key [`Language::id`] returns, so
/// the events the bridge emits (`lsp://status`, `lsp://diagnostics`) carry the
/// language in the vocabulary of the override file and the status line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    Python,
    Sql,
}

impl Language {
    /// The key this language has in the user's override file and in the status
    /// line: lowercase, stable, part of the override contract in ADR-014.
    pub fn id(self) -> &'static str {
        match self {
            Language::Python => "python",
            Language::Sql => "sql",
        }
    }

    fn candidates(self) -> &'static [Candidate] {
        match self {
            Language::Python => &[PYLSP, PYRIGHT],
            Language::Sql => &[SQL_LANGUAGE_SERVER],
        }
    }
}

/// A launch to run: the resolved binary and the arguments that make it speak
/// the protocol over its stdio instead of starting a service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerCommand {
    pub program: PathBuf,
    pub args: Vec<&'static str>,
}

/// The first candidate of `language` present on `path`, or `None` when there is
/// none — the answer the editor's status line reports honestly.
///
/// `path` is a PATH value: entries separated by [`PATH_SEPARATOR`]. An empty
/// entry is skipped rather than resolved to the working directory, so what
/// Kestrel starts does not depend on where the app was launched from.
pub fn discover(language: Language, path: &str) -> Option<ServerCommand> {
    let directories: Vec<&Path> = path
        .split(PATH_SEPARATOR)
        .filter(|entry| !entry.is_empty())
        .map(Path::new)
        .collect();
    for candidate in language.candidates() {
        for directory in &directories {
            let program = directory.join(candidate.program);
            if is_executable_file(&program) {
                return Some(ServerCommand {
                    program,
                    args: candidate.args.to_vec(),
                });
            }
        }
    }
    None
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    metadata.is_file() && is_executable(&metadata)
}

#[cfg(unix)]
fn is_executable(metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_metadata: &std::fs::Metadata) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::test_env::TempDir;

    fn put(dir: &Path, name: &str, mode: u32) {
        let path = dir.join(name);
        std::fs::write(&path, "#!/bin/sh\nexit 0\n").expect("write stub");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("chmod stub");
    }

    fn path_of(dirs: &[&Path]) -> String {
        dirs.iter()
            .map(|dir| dir.display().to_string())
            .collect::<Vec<_>>()
            .join(&PATH_SEPARATOR.to_string())
    }

    #[test]
    fn pylsp_is_the_first_choice_for_python() {
        let dir = TempDir::new("lsp-discovery-pylsp");
        put(dir.path(), "pylsp", 0o755);
        put(dir.path(), "pyright-langserver", 0o755);

        let command = discover(Language::Python, &path_of(&[dir.path()])).expect("found");
        assert_eq!(command.program, dir.path().join("pylsp"));
        assert_eq!(command.args, Vec::<&str>::new());
    }

    #[test]
    fn pyright_is_the_fallback_and_carries_its_stdio_argument() {
        let dir = TempDir::new("lsp-discovery-pyright");
        put(dir.path(), "pyright-langserver", 0o755);

        let command = discover(Language::Python, &path_of(&[dir.path()])).expect("found");
        assert_eq!(command.program, dir.path().join("pyright-langserver"));
        assert_eq!(command.args, vec!["--stdio"]);
    }

    #[test]
    fn the_candidate_order_beats_the_directory_order() {
        let dir = TempDir::new("lsp-discovery-order");
        let first = dir.path().join("a");
        let second = dir.path().join("b");
        std::fs::create_dir_all(&first).expect("dir a");
        std::fs::create_dir_all(&second).expect("dir b");
        put(&first, "pyright-langserver", 0o755);
        put(&second, "pylsp", 0o755);

        let command = discover(Language::Python, &path_of(&[&first, &second])).expect("found");
        assert_eq!(command.program, second.join("pylsp"));
    }

    #[test]
    fn a_file_that_is_not_executable_is_not_a_server() {
        let dir = TempDir::new("lsp-discovery-perms");
        put(dir.path(), "pylsp", 0o644);

        assert_eq!(discover(Language::Python, &path_of(&[dir.path()])), None);

        put(dir.path(), "pyright-langserver", 0o755);
        let command = discover(Language::Python, &path_of(&[dir.path()])).expect("found");
        assert_eq!(command.program, dir.path().join("pyright-langserver"));
    }

    #[test]
    fn a_directory_named_like_a_server_is_not_a_server() {
        let dir = TempDir::new("lsp-discovery-dir");
        std::fs::create_dir(dir.path().join("pylsp")).expect("directory named pylsp");

        assert_eq!(discover(Language::Python, &path_of(&[dir.path()])), None);
    }

    #[test]
    fn without_any_candidate_there_is_no_server() {
        let dir = TempDir::new("lsp-discovery-empty");
        assert_eq!(discover(Language::Python, &path_of(&[dir.path()])), None);
        assert_eq!(discover(Language::Python, ""), None);
    }

    #[test]
    fn sql_looks_for_sql_language_server_in_stdio_mode() {
        let dir = TempDir::new("lsp-discovery-sql");
        put(dir.path(), "sql-language-server", 0o755);

        let command = discover(Language::Sql, &path_of(&[dir.path()])).expect("found");
        assert_eq!(command.program, dir.path().join("sql-language-server"));
        assert_eq!(command.args, vec!["up", "--method", "stdio"]);
    }

    #[test]
    fn an_empty_path_entry_is_skipped_and_the_next_directory_is_used() {
        let dir = TempDir::new("lsp-discovery-empty-entry");
        put(dir.path(), "pylsp", 0o755);
        let path = format!(
            "{}{}{}",
            PATH_SEPARATOR,
            dir.path().display(),
            PATH_SEPARATOR
        );

        let command = discover(Language::Python, &path).expect("found");
        assert_eq!(command.program, dir.path().join("pylsp"));
    }
}
