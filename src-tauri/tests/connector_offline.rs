//! Error-path tests for the MySQL/MariaDB and Redis connectors **without a
//! live server**: connecting to a closed localhost port must map the driver
//! error into `ConnectorError` (no panic, no hang). This exercises the real
//! `MySqlConnector::connect` / `RedisConnector::connect` code paths and the
//! `connect` factory dispatch on machines where the daemons are not running
//! (current dev machine: `mariadb`/`mysql`/`redis-server` all inactive and no
//! CLIs installed).
//!
//! Live end-to-end verification of these engines requires a running server and
//! is out of scope for CI here — see `docs/adr-002-connectors.md` §4.

use std::net::TcpListener;

use kestrel_lib::db::{ConnectionConfig, ConnectorError, connect};

/// A localhost port with (almost certainly) no listener: bind an ephemeral
/// port, then release it, so the next connect gets `ECONNREFUSED`.
fn closed_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    let port = listener.local_addr().expect("local addr").port();
    drop(listener);
    port
}

#[test]
fn mysql_refused_connection_maps_to_connector_error() {
    // `connect` returns `Ok(Box<dyn Connector>)`, which is not `Debug`, so a
    // `match` is used instead of `expect_err`.
    let result = connect(ConnectionConfig::MySql {
        host: "127.0.0.1".to_string(),
        port: closed_port(),
        user: "root".to_string(),
        password: String::new(),
        database: "test".to_string(),
    });
    let err = match result {
        Ok(_) => panic!("connection to a closed port must fail"),
        Err(err) => err,
    };

    assert!(
        matches!(err, ConnectorError::MySql(_)),
        "unexpected error variant for MySQL: {err}"
    );
    let display = err.to_string().to_lowercase();
    assert!(
        display.contains("refused"),
        "error should be a connection refusal, got: {err}"
    );
}

#[test]
fn redis_refused_connection_maps_to_connector_error() {
    let result = connect(ConnectionConfig::Redis {
        host: "127.0.0.1".to_string(),
        port: closed_port(),
        password: None,
        db_index: 0,
    });
    let err = match result {
        Ok(_) => panic!("connection to a closed port must fail"),
        Err(err) => err,
    };

    assert!(
        matches!(err, ConnectorError::Redis(_)),
        "unexpected error variant for Redis: {err}"
    );
    let display = err.to_string().to_lowercase();
    assert!(
        display.contains("refused"),
        "error should be a connection refusal, got: {err}"
    );
}
