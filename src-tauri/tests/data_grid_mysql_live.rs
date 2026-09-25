//! Optional live coverage for the KES-5 table-grid path on MySQL/MariaDB.
//!
//! Set `KESTREL_TEST_MYSQL_URL` to run; otherwise the test reports SKIP and
//! the no-server baseline remains green. See `docs/adr-002-connectors.md` §4 for
//! the local docker recipe. The large-table (>100k) guarantee is covered by the
//! embedded SQLite integration test; this test pins MySQL/MariaDB SQL syntax,
//! bound filters, sorting and pagination.

use kestrel_lib::db::{
    ConnectionConfig, Connector, TableCell, TableFilter, TablePageRequest, TableSort, connect,
};

fn display(cell: &TableCell) -> String {
    match cell {
        TableCell::Null => "NULL".to_string(),
        TableCell::Integer(value) => value.to_string(),
        TableCell::Real(value) => value.to_string(),
        TableCell::Text(value) => value.clone(),
        TableCell::Blob { byte_length } => format!("<blob: {byte_length} bytes>"),
    }
}

const MYSQL_URL_ENV: &str = "KESTREL_TEST_MYSQL_URL";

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

#[test]
fn mysql_table_page_sorts_filters_and_paginates() {
    let Some(mut connector) = live_connector() else {
        return;
    };
    let table = "kes5_grid_t";
    connector
        .execute(&format!("DROP TABLE IF EXISTS {table}"))
        .expect("drop old table");
    connector
        .execute(&format!(
            "CREATE TABLE {table} (
                 id INT PRIMARY KEY,
                 name VARCHAR(255) NOT NULL
             )"
        ))
        .expect("create table");
    connector
        .execute(&format!(
            "INSERT INTO {table} (id, name) VALUES
                 (1, 'Alpha'),
                 (2, '100%_done'),
                 (3, 'Beta'),
                 (4, '100Xdone'),
                 (5, 'Zulu')"
        ))
        .expect("seed rows");

    let request = TablePageRequest {
        table: table.to_string(),
        offset: 2,
        limit: 2,
        sort: Some(TableSort {
            column: "name".to_string(),
            ascending: true,
        }),
        filter: None,
    };
    let page = connector.table_page(&request).expect("sorted page");
    assert_eq!(page.total_rows, 5);
    assert_eq!(page.offset, 2);
    assert_eq!(page.columns, vec!["id", "name"]);
    assert_eq!(page.rows.len(), 2);
    assert_eq!(display(&page.rows[0][0]), "1");
    assert_eq!(display(&page.rows[1][0]), "3");

    // `%` and `_` are escaped as literal user input, not SQL wildcards.
    let filtered_request = TablePageRequest {
        table: table.to_string(),
        offset: 0,
        limit: 10,
        sort: None,
        filter: Some(TableFilter {
            column: "name".to_string(),
            query: "%_".to_string(),
        }),
    };
    let filtered = connector
        .table_page(&filtered_request)
        .expect("bound filter");
    assert_eq!(filtered.total_rows, 1);
    assert_eq!(display(&filtered.rows[0][0]), "2");
    assert_eq!(
        filtered.rows[0][1],
        TableCell::Text("100%_done".to_string())
    );

    connector
        .execute(&format!("DROP TABLE IF EXISTS {table}"))
        .expect("drop table");
}
