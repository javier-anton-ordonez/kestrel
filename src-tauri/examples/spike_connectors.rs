//! KES-2 spike: connect to every v1 engine through the common `Connector` trait
//! and list top-level objects (tables for SQL engines, keys for Redis).
//!
//! Engines that are unreachable are skipped and reported — the spike must not
//! hard-fail because a local daemon is not running. Only SQLite is
//! **required-verified**: the process exits non-zero when SQLite fails;
//! MySQL/Redis skips are reported in the SUMMARY but still exit 0.
//!
//! ```text
//! cargo run --example spike_connectors
//! ```
//!
//! Connection overrides (defaults target localhost):
//! - `KESTREL_SPIKE_MYSQL_URL`   e.g. `mysql://root:secret@127.0.0.1:3306/mydb`
//! - `KESTREL_SPIKE_REDIS_URL`   e.g. `redis://127.0.0.1:6379/0`

use kestrel_lib::db::{Cell, ConnectionConfig, connect};

const MYSQL_URL_ENV: &str = "KESTREL_SPIKE_MYSQL_URL";
const REDIS_URL_ENV: &str = "KESTREL_SPIKE_REDIS_URL";

fn main() {
    let sqlite_ok = run_sqlite();
    let mysql_ok = run_mysql();
    let redis_ok = run_redis();

    println!(
        "SUMMARY: sqlite={} mysql={} redis={} (exit {})",
        if sqlite_ok { "verified" } else { "FAILED" },
        if mysql_ok {
            "verified"
        } else {
            "skipped/not live"
        },
        if redis_ok {
            "verified"
        } else {
            "skipped/not live"
        },
        if sqlite_ok { 0 } else { 1 }
    );
    if !sqlite_ok {
        // SQLite is the only required-verified engine: skipped MySQL/Redis
        // daemons are fine, a failing SQLite spike is not.
        std::process::exit(1);
    }
}

fn run_sqlite() -> bool {
    println!("== SQLite ==");
    let dir = std::env::temp_dir().join(format!("kestrel-spike-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("spike.db");
    let _ = std::fs::remove_file(&path);

    // Build a small DB through the trait path itself (execute + DML).
    let mut connector = match connect(ConnectionConfig::Sqlite { path: path.clone() }) {
        Ok(c) => c,
        Err(err) => {
            println!("FAILED to connect: {err}");
            return false;
        }
    };
    let objects = connector.list_objects().expect("list objects");
    println!("tables immediately after connect: {objects:?}");

    connector
        .execute("CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")
        .expect("create table");
    connector
        .execute("CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INTEGER NOT NULL)")
        .expect("create table");
    let inserted = connector
        .execute("INSERT INTO customers (name) VALUES ('Ada'), ('Grace')")
        .expect("insert");
    println!("inserted rows: {}", inserted.affected_rows);

    let tables = connector.list_objects().expect("list tables");
    println!("tables: {tables:?}");

    let meta = connector.metadata().expect("metadata");
    println!(
        "metadata: engine={} version={:?} database={:?} object_count={}",
        meta.engine, meta.version, meta.database, meta.object_count
    );

    let result = connector
        .execute("SELECT id, name FROM customers ORDER BY id")
        .expect("select");
    println!("select columns: {:?}", result.columns);
    for (index, row) in result.rows.iter().enumerate() {
        let cells: Vec<String> = row.iter().map(Cell::display).collect();
        println!("row {index}: {cells:?}");
    }

    let _ = std::fs::remove_dir_all(&dir);
    println!("OK\n");
    true
}

fn run_mysql() -> bool {
    println!("== MySQL / MariaDB ==");
    let default = "mysql://root@127.0.0.1:3306/mysql".to_string();
    let url = std::env::var(MYSQL_URL_ENV).unwrap_or(default);
    let (host, port, user, password, database) = match parse_mysql_url(&url) {
        Some(parts) => parts,
        None => {
            println!("FAILED to parse {MYSQL_URL_ENV} (expected mysql://user:pass@host:port/db)");
            return false;
        }
    };

    let config = ConnectionConfig::MySql {
        host: host.to_string(),
        port,
        user: user.to_string(),
        password: password.to_string(),
        database: database.to_string(),
    };
    let mut connector = match connect(config) {
        Ok(c) => c,
        Err(err) => {
            println!("not reachable, skipped: {err}");
            return false;
        }
    };

    let tables = connector.list_objects().expect("list tables");
    println!("tables in `{database}`: {tables:?}");
    let meta = connector.metadata().expect("metadata");
    println!(
        "metadata: engine={} version={:?} database={:?} object_count={}",
        meta.engine, meta.version, meta.database, meta.object_count
    );
    println!("OK\n");
    true
}

fn run_redis() -> bool {
    println!("== Redis ==");
    let default = "redis://127.0.0.1:6379/0".to_string();
    let url = std::env::var(REDIS_URL_ENV).unwrap_or(default);
    let (host, port, password, db_index) = match parse_redis_url(&url) {
        Some(parts) => parts,
        None => {
            println!("FAILED to parse {REDIS_URL_ENV} (expected redis://[pass@]host:port/db)");
            return false;
        }
    };

    let config = ConnectionConfig::Redis {
        host: host.to_string(),
        port,
        password,
        db_index,
    };
    let mut connector = match connect(config) {
        Ok(c) => c,
        Err(err) => {
            println!("not reachable, skipped: {err}");
            return false;
        }
    };

    // Write a temporary key (with TTL) so the SCAN listing has something to show.
    connector
        .execute("SET kestrel:spike:probe hello")
        .expect("set probe key");

    let keys = connector.list_objects().expect("list keys via SCAN");
    let probe_keys: Vec<&String> = keys
        .iter()
        .filter(|key| key.starts_with("kestrel:spike:"))
        .collect();
    println!("keys matching kestrel:spike:* : {probe_keys:?}");
    println!("total keys listed via SCAN: {}", keys.len());

    let meta = connector.metadata().expect("metadata");
    println!(
        "metadata: engine={} version={:?} database={:?} object_count={}",
        meta.engine, meta.version, meta.database, meta.object_count
    );

    let ping = connector.execute("PING").expect("ping");
    println!("PING reply: {:?}", ping.rows);

    // Clean up the probe key.
    connector
        .execute("DEL kestrel:spike:probe")
        .expect("delete probe key");
    println!("OK\n");
    true
}

// --- tiny URL parsers (the production connection form in KES-3 will do this properly) ---

type MysqlParts = (String, u16, String, String, String);

fn parse_mysql_url(url: &str) -> Option<MysqlParts> {
    let rest = url.strip_prefix("mysql://")?;
    let (auth, hostport_db) = rest.split_once('@').unwrap_or(("", rest));
    let hostport_db = hostport_db.strip_suffix('/').unwrap_or(hostport_db);
    let (hostport, database) = hostport_db.split_once('/')?;
    let (host, port) = split_host_port(hostport, 3306)?;
    let (user, password) = match auth.split_once(':') {
        Some((u, p)) => (u.to_string(), p.to_string()),
        None => (auth.to_string(), String::new()),
    };
    Some((host, port, user, password, database.to_string()))
}

type RedisParts = (String, u16, Option<String>, i64);

fn parse_redis_url(url: &str) -> Option<RedisParts> {
    let rest = url.strip_prefix("redis://")?;
    let (auth, hostport_db) = rest.split_once('@').unwrap_or(("", rest));
    let hostport_db = hostport_db.strip_suffix('/').unwrap_or(hostport_db);
    let (hostport, db) = hostport_db.split_once('/').unwrap_or((hostport_db, "0"));
    let (host, port) = split_host_port(hostport, 6379)?;
    let db_index: i64 = db.parse().ok()?;
    let password = if auth.is_empty() {
        None
    } else {
        Some(auth.to_string())
    };
    Some((host, port, password, db_index))
}

fn split_host_port(hostport: &str, default_port: u16) -> Option<(String, u16)> {
    let (host, port) = match hostport.rsplit_once(':') {
        Some(pair) => pair,
        None => (hostport, ""),
    };
    let port: u16 = if port.is_empty() {
        default_port
    } else {
        port.parse().ok()?
    };
    let host = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_string();
    Some((host, port))
}
