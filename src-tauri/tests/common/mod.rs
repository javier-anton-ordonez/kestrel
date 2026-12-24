//! Shared plumbing of the six live MySQL/MariaDB suites — connector, data
//! grid, ordering facts, row editing, schema and sqls: the env var and
//! container recipe a run needs, the `ConnectionConfig` parsed from it, and the
//! `#[ignore]` reason every live test carries. Each suite compiles as its own
//! crate, so without this module every copy lives apart — the parser had
//! already grown three variants that way. Container recipes:
//! `docs/adr-002-connectors.md` §4.

use kestrel_lib::db::{ConnectionConfig, Connector, connect};

/// The env var the live suites read their server from. One DSN serves both
/// containers of `docs/adr-002-connectors.md` §4: MySQL on 3307, MariaDB on 3308.
pub const MYSQL_URL_ENV: &str = "KESTREL_TEST_MYSQL_URL";

const START_MYSQL: &str = "\
docker run -d --name kestrel-mysql-test \
  -e MYSQL_ROOT_PASSWORD=kestrel -e MYSQL_DATABASE=kestrel_test \
  -e MYSQL_USER=kestrel -e MYSQL_PASSWORD=kestrel \
  -p 3307:3306 mysql:8";

/// The DSN `MYSQL_URL_ENV` must carry for `START_MYSQL`, echoed by the panic
/// that tells a run how to export it.
pub const MYSQL_DSN: &str = "mysql://kestrel:kestrel@127.0.0.1:3307/kestrel_test";

/// The one `#[ignore]` reason of the live suites. It is a macro because an
/// attribute value must be a literal, so the text is written exactly once.
macro_rules! requires_live_mysql {
    () => {
        "requires a live MySQL/MariaDB (KESTREL_TEST_MYSQL_URL)"
    };
}

/// Parse `mysql://user:pass@host:port/db` (same shape as the spike example).
/// Returns `None` on malformed input.
pub fn url_to_config(url: &str) -> Option<ConnectionConfig> {
    let rest = url.strip_prefix("mysql://")?;
    let (auth, hostport_db) = rest.split_once('@').unwrap_or(("", rest));
    let hostport_db = hostport_db.strip_suffix('/').unwrap_or(hostport_db);
    let (hostport, database) = hostport_db.split_once('/')?;
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse().ok()?),
        None => (hostport.to_string(), 3306),
    };
    let (user, password) = match auth.split_once(':') {
        Some((u, p)) => (u.to_string(), p.to_string()),
        None => (auth.to_string(), String::new()),
    };
    Some(ConnectionConfig::MySql {
        host,
        port,
        user,
        password,
        database: database.to_string(),
    })
}

/// These DSNs end up in panic messages and, from there, in pasted bug reports,
/// so a panic may echo the endpoint but never the credentials.
fn redact_password(url: &str) -> String {
    match url.rsplit_once('@') {
        Some((_, endpoint)) => format!("mysql://***@{endpoint}"),
        None => "no @ in it".to_string(),
    }
}

/// The config the live URL parses to, or the panic that says which container to
/// start and which DSN to export. A malformed DSN panics with the endpoint
/// redacted, because these messages end up pasted into bug reports.
pub fn live_config() -> ConnectionConfig {
    let Ok(url) = std::env::var(MYSQL_URL_ENV) else {
        panic!(
            "{MYSQL_URL_ENV} is not set: this suite needs a live server.\n\
             {START_MYSQL}\n\
             export {MYSQL_URL_ENV}={MYSQL_DSN}\n\
             MariaDB: same, on port 3308. Exact command: docs/adr-002-connectors.md §4"
        );
    };
    url_to_config(&url).unwrap_or_else(|| {
        panic!(
            "cannot parse {MYSQL_URL_ENV} ({}): expected mysql://user:pass@host:port/db",
            redact_password(&url)
        )
    })
}

/// Only reachable from `#[ignore]`d tests, so a missing engine must fail the run
/// the caller explicitly asked for instead of quietly counting as a pass.
pub fn live_connector() -> Box<dyn Connector> {
    connect(live_config()).unwrap_or_else(|err| {
        panic!(
            "MySQL/MariaDB at {MYSQL_URL_ENV} is unreachable: {err}\n\
             (a DSN without a port defaults to 3306; the containers of ADR-002 §4 are 3307 and 3308)"
        )
    })
}
