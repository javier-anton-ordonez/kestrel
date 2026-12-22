//! The generated `sqls.yml` for the active connection — KES-97
//! (`docs/adr-015-sql-lsp.md`).
//!
//! `sqls` keeps its **own** connection to the database, configured through a
//! file Kestrel writes for it: `driver: sqlite3` plus the file path for SQLite,
//! `driver: mysql` plus a go-sql-driver DSN for MySQL/MariaDB, and nothing at
//! all for Redis, which has no SQL server.
//!
//! The file is a **second copy of a credential** (the DSN carries the password
//! that already sits in `connections.json`), so:
//!
//! - it is written with mode `0600` — the permissions are set before the body
//!   is written, so a pre-existing file never holds the new DSN while still
//!   readable by others;
//! - it is regenerated on every bind of a connection, which makes the active
//!   connection the only one the file can describe;
//! - it is deleted when the bridge stops every session (`LspBridge::stop_all`,
//!   which is the app's closing hook and the path a connection change takes).
//!
//! `path_in`/`generate_in`/`remove_in` take the directory as a parameter so the
//! tests point them at a temporary tree instead of mutating the process-wide
//! config-dir resolution.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::config::{ConnectionEntry, EngineKind};

/// The file's name inside the Kestrel config dir.
pub const FILE_NAME: &str = "sqls.yml";

/// The same file inside `dir`.
pub fn path_in(dir: &Path) -> PathBuf {
    dir.join(FILE_NAME)
}

/// What `sqls` reads as its `-config` file for `entry`.
///
/// `Ok(None)` when the engine has no SQL server to configure (Redis),
/// `Ok(Some(yaml))` otherwise, and `Err` naming the field an engine needs but
/// the entry does not carry — a connection that cannot name its database.
pub fn render(entry: &ConnectionEntry) -> Result<Option<String>, String> {
    match entry.engine {
        EngineKind::Sqlite => {
            let path = entry.path.as_deref().map(str::trim).unwrap_or("");
            if path.is_empty() {
                return Err("SQLite connections need a database path".to_string());
            }
            Ok(Some(body("sqlite3", path)))
        }
        EngineKind::MySql | EngineKind::MariaDb => {
            if entry.host.trim().is_empty() {
                return Err(format!("{} connections need a host", entry.engine.as_str()));
            }
            Ok(Some(body("mysql", &mysql_dsn(entry))))
        }
        EngineKind::Redis => Ok(None),
    }
}

/// Write the file for `entry` with `0600` and return where it landed.
///
/// `Ok(None)` means the engine needs no file. A file already there is
/// overwritten, so what the file describes is always the connection active now.
/// The directory itself is created when it is missing — best effort: the write
/// below reports the real error if it still cannot land.
pub fn generate_in(dir: &Path, entry: &ConnectionEntry) -> Result<Option<PathBuf>, String> {
    let Some(body) = render(entry)? else {
        return Ok(None);
    };
    let _ = std::fs::create_dir_all(dir);
    let path = path_in(dir);
    write_private(&path, body.as_bytes())?;
    Ok(Some(path))
}

/// [`generate_in`] over the resolved Kestrel config dir — what the bridge calls.
pub fn generate(entry: &ConnectionEntry) -> Result<Option<PathBuf>, String> {
    generate_in(&crate::config::kestrel_config_dir(), entry)
}

/// [`remove_in`] over the resolved Kestrel config dir — best effort: the file
/// is a credential, so it goes when the connection or the app does, and a file
/// that is not there is the normal case.
pub fn remove() {
    remove_in(&crate::config::kestrel_config_dir());
}

/// Best-effort delete of the file inside `dir`.
pub fn remove_in(dir: &Path) {
    let _ = std::fs::remove_file(path_in(dir));
}

fn body(driver: &str, data_source_name: &str) -> String {
    format!(
        "connections:\n  - alias: kestrel\n    driver: {driver}\n    dataSourceName: {}\n",
        quote(data_source_name)
    )
}

fn mysql_dsn(entry: &ConnectionEntry) -> String {
    let host = entry.host.trim();
    let port = entry.port.unwrap_or(3306);
    let address = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let user = entry.username.as_deref().unwrap_or("");
    let password = entry.password.as_deref().unwrap_or("");
    let database = entry.database.as_deref().unwrap_or("");
    format!("{user}:{password}@tcp({address})/{database}")
}

/// A double-quoted YAML scalar, so a path or password with a quote, a backslash
/// or a newline still parses as the one string it is.
fn quote(value: &str) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('"');
    for char in value.chars() {
        match char {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|err| format!("cannot write {}: {err}", path.display()))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .map_err(|err| format!("cannot protect {}: {err}", path.display()))?;
    file.write_all(bytes)
        .map_err(|err| format!("cannot write {}: {err}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_env::TempDir;

    fn entry(engine: EngineKind) -> ConnectionEntry {
        ConnectionEntry {
            id: "c1".to_string(),
            name: "sqls config test".to_string(),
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

    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .expect("el fichero existe")
            .permissions()
            .mode()
            & 0o777
    }

    #[test]
    fn sqlite_carries_the_database_file_as_the_data_source() {
        let mut connection = entry(EngineKind::Sqlite);
        connection.path = Some("/home/me/shop.db".to_string());

        let body = render(&connection).expect("sqlite renders").expect("file");
        assert_eq!(
            body,
            "connections:\n  - alias: kestrel\n    driver: sqlite3\n    dataSourceName: \"/home/me/shop.db\"\n"
        );
    }

    #[test]
    fn mysql_and_mariadb_share_the_go_sql_driver_dsn() {
        let mut connection = entry(EngineKind::MySql);
        connection.host = "127.0.0.1".to_string();
        connection.port = Some(3307);
        connection.username = Some("kestrel".to_string());
        connection.password = Some("secret".to_string());
        connection.database = Some("shop".to_string());

        let mysql = render(&connection).expect("mysql renders").expect("file");
        assert!(
            mysql.contains("driver: mysql"),
            "el driver de sqls para MySQL/MariaDB es mysql: {mysql}"
        );
        assert!(
            mysql.contains("dataSourceName: \"kestrel:secret@tcp(127.0.0.1:3307)/shop\""),
            "{mysql}"
        );

        connection.engine = EngineKind::MariaDb;
        assert_eq!(
            render(&connection),
            Ok(Some(mysql)),
            "MariaDB habla el mismo protocolo y el mismo DSN"
        );
    }

    #[test]
    fn an_ipv6_host_goes_into_the_address_brackets_the_driver_expects() {
        let mut connection = entry(EngineKind::MySql);
        connection.host = "::1".to_string();
        connection.username = Some("root".to_string());

        let body = render(&connection).expect("renders").expect("file");
        assert!(body.contains("root:@tcp([::1]:3306)/"), "{body}");
    }

    #[test]
    fn redis_needs_no_file_and_an_incomplete_entry_is_reported() {
        assert_eq!(render(&entry(EngineKind::Redis)), Ok(None));

        let err = render(&entry(EngineKind::Sqlite)).expect_err("sin ruta");
        assert!(err.contains("database path"), "{err}");

        let err = render(&entry(EngineKind::MySql)).expect_err("sin host");
        assert!(err.contains("host"), "{err}");
    }

    #[test]
    fn a_password_with_yaml_metacharacters_stays_one_string() {
        let mut connection = entry(EngineKind::MySql);
        connection.host = "db.local".to_string();
        connection.username = Some("user".to_string());
        connection.password = Some("pa\"ss\\word\n".to_string());

        let body = render(&connection).expect("renders").expect("file");
        assert!(
            body.contains("dataSourceName: \"user:pa\\\"ss\\\\word\\n@tcp(db.local:3306)/\""),
            "{body}"
        );
    }

    #[test]
    fn the_generated_file_is_owner_only_and_the_active_connection_overwrites_it() {
        let dir = TempDir::new("sqls-config-write");
        let mut first = entry(EngineKind::Sqlite);
        first.path = Some("/tmp/one.db".to_string());
        let path = generate_in(dir.path(), &first)
            .expect("escribe")
            .expect("sqlite necesita fichero");
        assert_eq!(path, path_in(dir.path()));
        assert_eq!(mode(&path), 0o600);
        assert!(
            std::fs::read_to_string(&path)
                .expect("lectura")
                .contains("/tmp/one.db")
        );

        let mut second = entry(EngineKind::Sqlite);
        second.path = Some("/tmp/two.db".to_string());
        generate_in(dir.path(), &second).expect("regenera");
        let body = std::fs::read_to_string(&path).expect("lectura");
        assert!(body.contains("/tmp/two.db"), "{body}");
        assert!(!body.contains("/tmp/one.db"), "{body}");
        assert_eq!(mode(&path), 0o600);
    }

    #[test]
    fn generating_into_a_missing_config_dir_creates_it_owner_only() {
        let root = TempDir::new("sqls-config-mkdir");
        let dir = root.path().join("nested").join("config");
        assert!(!dir.exists(), "el dir de config aun no existe");

        let mut connection = entry(EngineKind::Sqlite);
        connection.path = Some("/tmp/shop.db".to_string());
        let path = generate_in(&dir, &connection)
            .expect("escribe aunque el dir falte")
            .expect("sqlite necesita fichero");

        assert!(dir.is_dir(), "el dir de config se crea");
        assert_eq!(path, path_in(&dir));
        assert_eq!(mode(&path), 0o600);
        assert!(
            std::fs::read_to_string(&path)
                .expect("lectura")
                .contains("/tmp/shop.db")
        );
    }

    #[test]
    fn regenerating_over_a_world_readable_leftover_restores_owner_only_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("sqls-config-reprotect");
        let path = path_in(dir.path());
        std::fs::write(&path, "connections: []\n").expect("el fichero previo se escribe");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644))
            .expect("permisos laxos");
        assert_eq!(mode(&path), 0o644);

        let mut connection = entry(EngineKind::Sqlite);
        connection.path = Some("/tmp/shop.db".to_string());
        generate_in(dir.path(), &connection).expect("regenera");

        assert_eq!(
            mode(&path),
            0o600,
            "regenerar sobre un 0644 ajeno vuelve a cerrar el fichero al dueno"
        );
    }

    #[test]
    fn redis_writes_nothing_and_remove_takes_the_file_away() {
        let dir = TempDir::new("sqls-config-remove");
        assert_eq!(
            generate_in(dir.path(), &entry(EngineKind::Redis)).expect("sin errores"),
            None
        );
        assert!(!path_in(dir.path()).exists());

        let mut connection = entry(EngineKind::Sqlite);
        connection.path = Some("/tmp/shop.db".to_string());
        generate_in(dir.path(), &connection).expect("escribe");
        assert!(path_in(dir.path()).exists());

        remove_in(dir.path());
        assert!(!path_in(dir.path()).exists());
        remove_in(dir.path());
    }
}
