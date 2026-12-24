//! Live regression tests for the MySQL/MariaDB connector — **KES-15**.
//!
//! These cover the multi-statement batch bug where an ERR packet from a LATER
//! statement fell into the `columns.is_empty()` branch (zeroing `affected_rows`)
//! and the `ResultSet` drop-drain swallowed the final `Some(Err)`, so
//! `execute` returned a silent `Ok` instead of `ConnectorError::MySql`.
//!
//! They are `#[ignore]`d and opt-in — `cargo test` reports them as ignored, so a
//! green baseline never stands for "the live coverage ran":
//!
//! ```sh
//! cargo test --test connector_mysql_live -- --ignored
//! ```
//!
//! `KESTREL_TEST_MYSQL_URL` must point at a reachable MySQL/MariaDB; without one
//! the run fails instead of skipping. Container recipe:
//! `docs/adr-002-connectors.md` §4.
//!
//! Note: tests run in parallel by default; every test uses its OWN table name
//! so concurrent `DROP TABLE`/`CREATE TABLE` cannot race across tests.

#[macro_use]
mod common;

use common::live_connector;
use kestrel_lib::db::ConnectorError;

/// Prepare the repro table for one test (drop leftovers, create fresh).
fn prepare_table(connector: &mut dyn kestrel_lib::db::Connector, table: &str) {
    connector
        .execute(&format!("DROP TABLE IF EXISTS {table}"))
        .expect("drop");
    connector
        .execute(&format!("CREATE TABLE {table} (id INT)"))
        .expect("create");
}

/// An ERR packet in ANY later statement of a batch must propagate as
/// `ConnectorError::MySql` — never a silent `Ok`.
#[test]
#[ignore = requires_live_mysql!()]
fn later_statement_error_propagates_as_connector_error() {
    let mut connector = live_connector();
    let table = "kes15_err_t";
    let missing = "kes15_err_missing";
    prepare_table(connector.as_mut(), table);

    // Repro from the ticket: DML first, then a failing SELECT (no columns in
    // the error set). Before the fix this returned
    // `Ok { columns: [], rows: [], affected_rows: 0 }`.
    let a = connector.execute(&format!(
        "INSERT INTO {table} VALUES (1); SELECT * FROM {missing}"
    ));
    match a {
        Err(ConnectorError::MySql(err)) => {
            assert!(
                err.to_string().contains(missing),
                "error should name the missing table, got: {err}"
            );
        }
        other => panic!(
            "batch with a later failing statement must be Err(ConnectorError::MySql), got {other:?}"
        ),
    }

    // Second repro: a healthy first set followed by a failed one. Before the
    // fix this returned Ok with the first set and a silent error.
    let b = connector.execute(&format!("SELECT 1; SELECT * FROM {missing}"));
    match b {
        Err(ConnectorError::MySql(err)) => {
            assert!(
                err.to_string().contains(missing),
                "error should name the missing table, got: {err}"
            );
        }
        other => panic!(
            "batch with a later failing statement must be Err(ConnectorError::MySql), got {other:?}"
        ),
    }
}

/// `affected_rows` reflects the DMLs BEFORE a later set — a subsequent error or
/// result set must not zero it.
#[test]
#[ignore = requires_live_mysql!()]
fn dml_affected_rows_survives_later_result_set() {
    let mut connector = live_connector();
    let table = "kes15_rows_t";
    let missing = "kes15_rows_missing";
    prepare_table(connector.as_mut(), table);

    // `INSERT; SELECT` — the INSERT's affected count must survive the later
    // column-bearing set (ADR-002: keep first set with columns + last
    // affected_rows).
    let result = connector
        .execute(&format!(
            "INSERT INTO {table} VALUES (1); SELECT * FROM {table}"
        ))
        .expect("INSERT; SELECT batch must succeed");
    assert_eq!(result.columns, vec!["id".to_string()]);
    assert_eq!(result.rows.len(), 1, "one row must be visible");
    assert_eq!(
        result.affected_rows, 1,
        "affected_rows must reflect the prior INSERT, got {}",
        result.affected_rows
    );

    // And a batch that fails AFTER the DML reports the error (not an Ok with
    // zeroed affected_rows), leaving the connection usable for a follow-up.
    // The error is expected to name the MISSING table: the first statement
    // (the INSERT) is the one that must have landed before the failure.
    let failed = connector.execute(&format!(
        "INSERT INTO {table} VALUES (2); SELECT * FROM {missing}"
    ));
    match failed {
        Err(ConnectorError::MySql(err)) => {
            assert!(
                err.to_string().contains(missing),
                "error should name the missing table, got: {err}"
            );
        }
        other => panic!("DML-then-error batch must surface the error, got {other:?}"),
    }

    // Connection must stay usable and both inserts must have landed.
    let after = connector
        .execute(&format!("SELECT COUNT(*) FROM {table}"))
        .expect("connection must stay usable after a failed batch");
    // COUNT(*): the mysql crate hands it over as a string-typed protocol value,
    // so compare the display form (engine-agnostic) rather than a Cell variant.
    assert_eq!(
        after.rows[0][0].display(),
        "2",
        "both inserts must have landed before the error, got {:?}",
        after.rows
    );
}
