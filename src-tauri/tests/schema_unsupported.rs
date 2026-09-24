//! QA-focused test (KES-4 gate, tester): the non-SQL engine boundary of the
//! schema feature — the one path the KES-4 suites (sqlite + mysql live) do not
//! exercise.
//!
//! `Connector::schema()` has a **default** implementation that fails with a
//! clear "not supported" message; engines without a schema (Redis) keep it and
//! the KES-11 UI matches `UNSUPPORTED_MSG_PREFIX` to offer its placeholder
//! instead of surfacing a generic error. A live Redis is not required: a
//! minimal fake connector inherits the default and we pin the contract shape
//! (prefix + engine name in the message).

use kestrel_lib::db::{
    Connector, ConnectorError, ConnectorMetadata, QueryResult,
    schema::{UNSUPPORTED_MSG_PREFIX, unsupported_schema},
};

/// Minimal connector that inherits `Connector::schema()` (the Redis case).
struct NoSchemaEngine;

impl Connector for NoSchemaEngine {
    fn engine_name(&self) -> &'static str {
        "redis"
    }
    fn metadata(&mut self) -> Result<ConnectorMetadata, ConnectorError> {
        unreachable!("no schema test touches metadata")
    }
    fn list_objects(&mut self) -> Result<Vec<String>, ConnectorError> {
        unreachable!("no schema test touches list_objects")
    }
    fn execute(&mut self, _query: &str) -> Result<QueryResult, ConnectorError> {
        unreachable!("no schema test touches execute")
    }
}

fn other_payload(err: ConnectorError) -> String {
    match err {
        ConnectorError::Other(payload) => payload,
        other => panic!("expected ConnectorError::Other, got: {other}"),
    }
}

#[test]
fn default_schema_fails_with_clear_not_supported_message() {
    let mut engine = NoSchemaEngine;
    let payload = other_payload(
        engine
            .schema()
            .expect_err("default schema() must fail for non-SQL engines"),
    );
    assert!(
        payload.starts_with(UNSUPPORTED_MSG_PREFIX),
        "message must carry the shared prefix the UI matches: {payload}"
    );
    assert!(
        payload.contains("redis"),
        "message must name the failing engine: {payload}"
    );
}

#[test]
fn unsupported_schema_helper_and_default_stay_consistent() {
    // The default trait method and the public helper must produce the same
    // message, so the frontend contract (prefix match) cannot drift apart.
    let mut engine = NoSchemaEngine;
    let from_default = other_payload(engine.schema().expect_err("default must fail"));
    let from_helper = other_payload(unsupported_schema("redis"));
    assert_eq!(
        from_default, from_helper,
        "default schema() and unsupported_schema() must agree"
    );
    assert_eq!(
        from_helper,
        format!("{UNSUPPORTED_MSG_PREFIX} for the redis engine")
    );
}
