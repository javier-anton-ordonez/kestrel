//! Live guard for the engine facts the bytewise ordering contract rests on
//! (see `docs/adr-006-virtualized-data-grid.md` §1). The other
//! `data_grid_mysql_live` tests exercise the connector; this one pins the
//! engine assumptions that decide the shape of the ORDER BY builder, so a
//! future engine or connector change cannot invalidate that contract unnoticed.
//!
//! Verified live on MySQL 8.4.11 and MariaDB 11.4.13.
//!
//! Set `KESTREL_TEST_MYSQL_URL` to run; otherwise the test reports SKIP and
//! passes. Only its own `kes5_facts_*` objects are created and dropped.

use std::collections::BTreeSet;

use kestrel_lib::db::{ConnectionConfig, Connector, connect};

const MYSQL_URL_ENV: &str = "KESTREL_TEST_MYSQL_URL";
const SOURCE_TABLE: &str = "kes5_facts_src";
const SOURCE_VIEW: &str = "kes5_facts_v";
/// The odd result name whose bytewise term must be load-bearing.
const ODD_NAME: &str = "a b";
const ROWS: u64 = 1_000;
const HALF: u32 = 500;

fn url_to_config(url: &str) -> Option<ConnectionConfig> {
    let rest = url.strip_prefix("mysql://")?;
    let (auth, hostport_db) = rest.split_once('@').unwrap_or(("", rest));
    let hostport_db = hostport_db.strip_suffix('/').unwrap_or(hostport_db);
    let (hostport, database) = hostport_db.split_once('/')?;
    let (host, port) = match hostport.rsplit_once(':') {
        Some((host, port)) => (host.to_string(), port.parse().ok()?),
        None => (hostport.to_string(), 3306),
    };
    let (user, password) = match auth.split_once(':') {
        Some((user, password)) => (user.to_string(), password.to_string()),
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

fn live_connector() -> Option<Box<dyn Connector>> {
    let Ok(url) = std::env::var(MYSQL_URL_ENV) else {
        eprintln!("SKIPPED: {MYSQL_URL_ENV} not set (no live MySQL/MariaDB)");
        return None;
    };
    let Some(config) = url_to_config(&url) else {
        eprintln!("SKIPPED: cannot parse {MYSQL_URL_ENV}");
        return None;
    };
    match connect(config) {
        Ok(connector) => Some(connector),
        Err(err) => {
            eprintln!("SKIPPED: MySQL/MariaDB not reachable: {err}");
            None
        }
    }
}

fn backtick(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}

/// A derived table of 0..9, so the fixture needs no sequence or recursive CTE.
fn digits_table() -> String {
    (0..10)
        .map(|digit| format!("SELECT {digit} AS n"))
        .collect::<Vec<_>>()
        .join(" UNION ALL ")
}

fn first_value(connector: &mut Box<dyn Connector>, sql: &str) -> String {
    connector
        .execute(sql)
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
        .rows[0][0]
        .display()
}

fn distinct_values(connector: &mut Box<dyn Connector>, sql: &str) -> BTreeSet<String> {
    connector
        .execute(sql)
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
        .rows
        .iter()
        .map(|row| row[0].display())
        .collect()
}

#[test]
fn engine_collation_and_duplicate_name_facts_hold() {
    let Some(mut connector) = live_connector() else {
        return;
    };
    println!(
        "engine: {}",
        first_value(&mut connector, "SELECT VERSION() AS v")
    );

    // If this collation stopped ignoring case or trailing spaces, the case- and
    // pad-space bytewise tests would pass for the wrong reason.
    assert_eq!(
        first_value(
            &mut connector,
            "SELECT 'ab' = 'ab ' COLLATE utf8mb4_general_ci AS e, \
                    'AB' = 'ab' COLLATE utf8mb4_general_ci AS e2",
        ),
        "1",
        "utf8mb4_general_ci must ignore a trailing space"
    );

    // The duplicate-name skip in `binary_term` is unreachable through a browsable
    // object, so the claim that it is defensive rests on the engines refusing to
    // build one in the first place.
    for statement in [
        "CREATE TABLE kes5_facts_dup (x INT, x INT)",
        "CREATE TABLE kes5_facts_dup2 (a INT, b INT, a INT)",
        "CREATE VIEW kes5_facts_dup_v AS SELECT 1 AS x, 2 AS x",
        "SELECT * FROM (SELECT 1 AS x, 2 AS x) AS d",
        "SELECT * FROM (SELECT 1 AS `a b`, 2 AS `a b`) AS d",
    ] {
        let error = connector
            .execute(statement)
            .expect_err("a duplicate result name must be rejected");
        assert!(
            error.to_string().contains("1060"),
            "{statement}: expected ERROR 1060, got {error}"
        );
    }

    // A plain projection can still report a duplicate name, which is the only
    // way the skip can be reached at all.
    let duplicate = connector
        .execute("SELECT 1 AS x, 2 AS x")
        .expect("a plain projection may report a duplicate name");
    assert_eq!(duplicate.columns, vec!["x", "x"]);

    // ADR-006 and the `binary_term` doc claim MySQL/MariaDB answer a quoted
    // reference to a duplicated name in ORDER BY with ERROR 1052. Neither engine
    // does: both resolve it to the first match, so the skip is conservative
    // rather than forced. If an engine ever starts refusing it, that doc claim
    // becomes true and this assertion is the canary that says so.
    connector
        .execute("SELECT 1 AS x, 2 AS x ORDER BY `x`")
        .unwrap_or_else(|error| panic!("quoted duplicate reference in ORDER BY: {error}"));

    connector
        .execute(&format!("DROP VIEW IF EXISTS {SOURCE_VIEW}"))
        .expect("drop old view");
    connector
        .execute(&format!("DROP TABLE IF EXISTS {SOURCE_TABLE}"))
        .expect("drop old source");
    let column = backtick(ODD_NAME);
    connector
        .execute(&format!(
            "CREATE TABLE {SOURCE_TABLE} ({column} VARCHAR(64) COLLATE utf8mb4_general_ci NOT NULL)"
        ))
        .expect("create source table");
    // Interleaved insertion order is what makes a non-bytewise page visible: any
    // order the engine reports for values the collation calls equal is storage
    // order, and interleaved storage cannot look bytewise sorted.
    let digits = digits_table();
    connector
        .execute(&format!(
            "INSERT INTO {SOURCE_TABLE} ({column}) \
             SELECT IF(c.n % 2 = 0, 'item', 'ITEM') \
             FROM ({digits}) AS a CROSS JOIN ({digits}) AS b CROSS JOIN ({digits}) AS c \
             LIMIT {ROWS}"
        ))
        .expect("seed alternating case");
    connector
        .execute(&format!(
            "CREATE VIEW {SOURCE_VIEW} AS SELECT {column} FROM {SOURCE_TABLE}"
        ))
        .expect("create single-column view");

    let logical_only = |offset: u64| {
        format!("SELECT {column} FROM {SOURCE_VIEW} ORDER BY 1 ASC LIMIT {HALF} OFFSET {offset}")
    };
    let with_binary = |offset: u64| {
        format!(
            "SELECT {column} FROM {SOURCE_VIEW} ORDER BY 1 ASC, \
                    CAST({column} AS BINARY) ASC LIMIT {HALF} OFFSET {offset}"
        )
    };

    assert_eq!(
        (
            distinct_values(&mut connector, &logical_only(0)).len(),
            distinct_values(&mut connector, &logical_only(u64::from(HALF))).len(),
        ),
        (2, 2),
        "without the bytewise term both pages mix cases, so the bytewise term is \
         what makes the split deterministic for an odd result name"
    );
    assert_eq!(
        distinct_values(&mut connector, &with_binary(0)),
        BTreeSet::from(["ITEM".to_string()]),
    );
    assert_eq!(
        distinct_values(&mut connector, &with_binary(u64::from(HALF))),
        BTreeSet::from(["item".to_string()]),
    );

    connector
        .execute(&format!("DROP VIEW IF EXISTS {SOURCE_VIEW}"))
        .expect("drop view");
    connector
        .execute(&format!("DROP TABLE IF EXISTS {SOURCE_TABLE}"))
        .expect("drop source table");
}
