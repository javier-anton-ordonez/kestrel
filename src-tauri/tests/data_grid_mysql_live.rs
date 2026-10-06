//! Optional live coverage for the table-grid path on MySQL/MariaDB.
//!
//! These tests are `#[ignore]`d and opt-in — `cargo test` reports them as
//! ignored, so a green baseline never stands for "the live coverage ran":
//!
//! ```sh
//! cargo test --test data_grid_mysql_live -- --ignored
//! ```
//!
//! `KESTREL_TEST_MYSQL_URL` must point at a reachable MySQL/MariaDB; without one
//! the run fails instead of skipping. Container recipe:
//! `docs/adr-002-connectors.md` §4.
//!
//! The large-table (>100k) guarantee is covered by the embedded SQLite
//! integration test; this test pins MySQL/MariaDB SQL syntax, bound filters,
//! sorting and pagination, plus the bytewise tie-break that a
//! case-insensitive/PAD SPACE collation needs (`CAST(col AS BINARY)`).

use kestrel_lib::db::{
    ColumnFilter, ConnectionConfig, Connector, FilterOperator, TableCell, TablePageRequest,
    TableSort, connect,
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

const START_MYSQL: &str = "\
docker run -d --name kestrel-mysql-test \
  -e MYSQL_ROOT_PASSWORD=kestrel -e MYSQL_DATABASE=kestrel_test \
  -e MYSQL_USER=kestrel -e MYSQL_PASSWORD=kestrel \
  -p 3307:3306 mysql:8";

const MYSQL_DSN: &str = "mysql://kestrel:kestrel@127.0.0.1:3307/kestrel_test";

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

/// These DSNs end up in panic messages and, from there, in pasted bug reports,
/// so a panic may echo the endpoint but never the credentials.
fn redact_password(url: &str) -> String {
    match url.rsplit_once('@') {
        Some((_, endpoint)) => format!("mysql://***@{endpoint}"),
        None => "no @ in it".to_string(),
    }
}

/// Only reachable from `#[ignore]`d tests, so a missing engine must fail the run
/// the caller explicitly asked for instead of quietly counting as a pass.
fn live_connector() -> Box<dyn Connector> {
    let Ok(url) = std::env::var(MYSQL_URL_ENV) else {
        panic!(
            "{MYSQL_URL_ENV} is not set: this suite needs a live server.\n\
             {START_MYSQL}\n\
             export {MYSQL_URL_ENV}={MYSQL_DSN}\n\
             MariaDB: same, on port 3308. Exact command: docs/adr-002-connectors.md §4"
        );
    };
    let Some(config) = url_to_config(&url) else {
        panic!(
            "cannot parse {MYSQL_URL_ENV} ({}): expected mysql://user:pass@host:port/db",
            redact_password(&url)
        );
    };
    connect(config).unwrap_or_else(|err| {
        panic!(
            "MySQL/MariaDB at {MYSQL_URL_ENV} is unreachable: {err}\n\
             (a DSN without a port defaults to 3306; the containers of ADR-002 §4 are 3307 and 3308)"
        )
    })
}

#[test]
#[ignore = "requires a live MySQL/MariaDB (KESTREL_TEST_MYSQL_URL)"]
fn mysql_table_page_sorts_filters_and_paginates() {
    let mut connector = live_connector();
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
        filters: Vec::new(),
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
        filters: vec![ColumnFilter {
            column: "name".to_string(),
            operator: FilterOperator::Contains,
            value: Some("%_".to_string()),
        }],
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

/// A derived table of 0..9, so a portable row generator can build a fixture
/// without relying on a sequence, a stored procedure or a recursive CTE (which
/// older MariaDB releases reject in `INSERT ... WITH`).
fn digits_table() -> String {
    (0..10)
        .map(|digit| format!("SELECT {digit} AS n"))
        .collect::<Vec<_>>()
        .join(" UNION ALL ")
}

/// Backtick-quote an identifier the way the connector does, by doubling any
/// backtick inside the name. Used to build the fixture DDL, which has to spell
/// the odd names the same way a real database would.
fn backtick(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}

#[test]
#[ignore = "requires a live MySQL/MariaDB (KESTREL_TEST_MYSQL_URL)"]
fn mysql_table_page_orders_case_insensitive_columns_bytewise() {
    const ROWS: u64 = 1_000;
    const HALF: u32 = 500;
    let mut connector = live_connector();
    let table = "kes5_grid_ci";
    connector
        .execute(&format!("DROP TABLE IF EXISTS {table}"))
        .expect("drop old table");
    // No primary key and no unique index: the bytewise tie-break is then the
    // only thing that can separate case-insensitively equal values. The column
    // collation is the engine default `*_ci` family, which is also PAD SPACE.
    connector
        .execute(&format!(
            "CREATE TABLE {table} (
                 label VARCHAR(64) COLLATE utf8mb4_general_ci NOT NULL
             )"
        ))
        .expect("create table");
    let digits = digits_table();
    // The derived tables need no column alias list (`AS a(n)` is a syntax error
    // on MariaDB); each branch already names its column `n`.
    connector
        .execute(&format!(
            "INSERT INTO {table} (label)
             SELECT IF(c.n % 2 = 0, 'item', 'ITEM')
             FROM ({digits}) AS a
             CROSS JOIN ({digits}) AS b
             CROSS JOIN ({digits}) AS c
             LIMIT {ROWS}"
        ))
        .expect("seed mixed-case rows");

    let request = TablePageRequest {
        table: table.to_string(),
        offset: 0,
        limit: HALF,
        sort: Some(TableSort {
            column: "label".to_string(),
            ascending: true,
        }),
        filters: Vec::new(),
    };
    let first = connector
        .table_page(&request)
        .expect("first case-insensitive page");
    let mut second_request = request.clone();
    second_request.offset = u64::from(HALF);
    let second = connector
        .table_page(&second_request)
        .expect("second case-insensitive page");

    assert_eq!(first.total_rows, ROWS);
    assert_eq!(first.rows.len(), HALF as usize);
    assert_eq!(second.rows.len(), HALF as usize);
    // `utf8mb4_general_ci` calls 'item' and 'ITEM' equal, so the raw bytes
    // decide: 'ITEM' (0x49…) sorts before 'item' (0x69…).
    assert!(
        first
            .rows
            .iter()
            .all(|row| row[0] == TableCell::Text("ITEM".to_string())),
        "ascending page one must hold the bytewise-first value"
    );
    assert!(
        second
            .rows
            .iter()
            .all(|row| row[0] == TableCell::Text("item".to_string())),
        "ascending page two must hold the bytewise-last value"
    );

    // A descending sort keeps its direction on the bytewise term.
    let mut descending = request.clone();
    descending.sort = Some(TableSort {
        column: "label".to_string(),
        ascending: false,
    });
    let descending = connector
        .table_page(&descending)
        .expect("descending case-insensitive page");
    assert!(
        descending
            .rows
            .iter()
            .all(|row| row[0] == TableCell::Text("item".to_string())),
        "descending page one must hold the bytewise-last value"
    );

    connector
        .execute(&format!("DROP TABLE IF EXISTS {table}"))
        .expect("drop table");
}

#[test]
#[ignore = "requires a live MySQL/MariaDB (KESTREL_TEST_MYSQL_URL)"]
fn mysql_table_page_orders_pad_space_values_bytewise() {
    let mut connector = live_connector();
    let table = "kes5_grid_pad";
    connector
        .execute(&format!("DROP TABLE IF EXISTS {table}"))
        .expect("drop old table");
    connector
        .execute(&format!(
            "CREATE TABLE {table} (
                 label VARCHAR(64) COLLATE utf8mb4_general_ci NOT NULL
             )"
        ))
        .expect("create table");
    connector
        .execute(&format!(
            "INSERT INTO {table} (label) VALUES ('ab'), ('ab '), ('AB'), ('AB ')"
        ))
        .expect("seed pad-space rows");

    let page = connector
        .table_page(&TablePageRequest {
            table: table.to_string(),
            offset: 0,
            limit: 10,
            sort: Some(TableSort {
                column: "label".to_string(),
                ascending: true,
            }),
            filters: Vec::new(),
        })
        .expect("pad-space page");

    // PAD SPACE ignores the trailing space and the case, so all four values are
    // equal for the logical comparison; the bytewise term keeps the visible
    // order ('AB' < 'AB ' < 'ab' < 'ab ').
    assert_eq!(
        page.rows,
        vec![
            vec![TableCell::Text("AB".to_string())],
            vec![TableCell::Text("AB ".to_string())],
            vec![TableCell::Text("ab".to_string())],
            vec![TableCell::Text("ab ".to_string())],
        ]
    );

    connector
        .execute(&format!("DROP TABLE IF EXISTS {table}"))
        .expect("drop table");
}

#[test]
#[ignore = "requires a live MySQL/MariaDB (KESTREL_TEST_MYSQL_URL)"]
fn mysql_table_page_orders_odd_and_hostile_column_names_bytewise() {
    const ROWS: u64 = 1_000;
    const HALF: u32 = 500;
    let mut connector = live_connector();
    let table = "kes5_grid_names";
    // Every name here is a legal MySQL/MariaDB identifier that a
    // plain-identifier whitelist would reject, and one of them is a full
    // statement. Each column holds case-insensitively equal pairs, so only the
    // bytewise term can order the two pages.
    let hostile = "a`; DROP TABLE `kes5_grid_names`; --";
    let plain_names = [
        "plain".to_string(),
        "a b".to_string(),
        "select".to_string(),
        "id + 0".to_string(),
        "ñandú".to_string(),
        "a`b".to_string(),
        hostile.to_string(),
    ];
    connector
        .execute(&format!("DROP TABLE IF EXISTS {}", backtick(table)))
        .expect("drop old table");
    connector
        .execute(&format!(
            "CREATE TABLE {} ({})",
            backtick(table),
            plain_names
                .iter()
                .map(|name| {
                    format!(
                        "{} VARCHAR(64) COLLATE utf8mb4_general_ci NOT NULL",
                        backtick(name)
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        ))
        .expect("create table with odd column names");
    let digits = digits_table();
    let quoted = plain_names
        .iter()
        .map(|name| backtick(name))
        .collect::<Vec<_>>()
        .join(", ");
    let values = plain_names
        .iter()
        .map(|_| "IF(MOD(c.n, 2) = 0, 'item', 'ITEM')")
        .collect::<Vec<_>>()
        .join(", ");
    connector
        .execute(&format!(
            "INSERT INTO {} ({quoted})
             SELECT {values}
             FROM ({digits}) AS a
             CROSS JOIN ({digits}) AS b
             CROSS JOIN ({digits}) AS c
             LIMIT {ROWS}",
            backtick(table)
        ))
        .expect("seed odd-name rows");

    // Each odd name must be quoted and resolvable as a sort target, and a
    // filter on it is a bound parameter.
    for column in &plain_names {
        let sort = TableSort {
            column: column.clone(),
            ascending: true,
        };
        let page = connector
            .table_page(&TablePageRequest {
                table: table.to_string(),
                offset: 0,
                limit: 10,
                sort: Some(sort),
                filters: Vec::new(),
            })
            .unwrap_or_else(|error| panic!("sort by the column name {column:?}: {error}"));
        assert_eq!(
            page.columns, plain_names,
            "the engine must report every odd name unchanged"
        );
        assert_eq!(page.total_rows, ROWS, "sorting by {column:?} lost rows");
    }

    // One view per name, exposing only that column: a view has no key metadata
    // and a single column means every logical ordinal term ties, so the bytewise
    // term of that one odd name is the only thing that can split the pages. This
    // is what fails when a name is skipped instead of quoted.
    //
    // A view whose columns share a name is rejected by the engine
    // (`ERROR 1060`), so the duplicated-name case is unreachable here; the
    // SQLite integration test covers the disambiguated `name:1` label instead.
    for (index, column) in plain_names.iter().enumerate() {
        let view = format!("kes5_grid_v{index}");
        connector
            .execute(&format!("DROP VIEW IF EXISTS {}", backtick(&view)))
            .expect("drop old view");
        connector
            .execute(&format!(
                "CREATE VIEW {} AS SELECT {} AS {} FROM {}",
                backtick(&view),
                backtick(column),
                backtick(column),
                backtick(table)
            ))
            .unwrap_or_else(|error| panic!("create a view over {column:?}: {error}"));
        let first = connector
            .table_page(&TablePageRequest {
                table: view.clone(),
                offset: 0,
                limit: HALF,
                sort: None,
                filters: Vec::new(),
            })
            .unwrap_or_else(|error| panic!("first page of {column:?}: {error}"));
        assert_eq!(
            first.columns,
            vec![column.clone()],
            "the view must expose only {column:?}"
        );
        assert_eq!(first.total_rows, ROWS);
        assert!(
            first
                .rows
                .iter()
                .all(|row| row[0] == TableCell::Text("ITEM".to_string())),
            "ascending page one of {column:?} must hold the bytewise-first value"
        );
        let second = connector
            .table_page(&TablePageRequest {
                table: view.clone(),
                offset: u64::from(HALF),
                limit: HALF,
                sort: None,
                filters: Vec::new(),
            })
            .unwrap_or_else(|error| panic!("second page of {column:?}: {error}"));
        assert!(
            second
                .rows
                .iter()
                .all(|row| row[0] == TableCell::Text("item".to_string())),
            "ascending page two of {column:?} must hold the bytewise-last value"
        );
        // The same view sorted descending mirrors the bytewise order.
        let descending = connector
            .table_page(&TablePageRequest {
                table: view.clone(),
                offset: 0,
                limit: HALF,
                sort: Some(TableSort {
                    column: column.clone(),
                    ascending: false,
                }),
                filters: Vec::new(),
            })
            .unwrap_or_else(|error| panic!("descending page of {column:?}: {error}"));
        assert!(
            descending
                .rows
                .iter()
                .all(|row| row[0] == TableCell::Text("item".to_string())),
            "descending page one of {column:?} must hold the bytewise-last value"
        );
        let filtered = connector
            .table_page(&TablePageRequest {
                table: view.clone(),
                offset: 0,
                limit: 10,
                sort: None,
                filters: vec![ColumnFilter {
                    column: column.clone(),
                    operator: FilterOperator::Contains,
                    value: Some("item".to_string()),
                }],
            })
            .unwrap_or_else(|error| panic!("filter by {column:?}: {error}"));
        assert_eq!(
            filtered.total_rows, ROWS,
            "filtering on {column:?} must bind, not interpolate"
        );
        connector
            .execute(&format!("DROP VIEW IF EXISTS {}", backtick(&view)))
            .expect("drop view");
    }

    // A filter on an odd name is a bound parameter, and the stored name stays
    // inert: the table is still there afterwards.
    let filtered = connector
        .table_page(&TablePageRequest {
            table: table.to_string(),
            offset: 0,
            limit: 10,
            sort: None,
            filters: vec![ColumnFilter {
                column: hostile.to_string(),
                operator: FilterOperator::Contains,
                value: Some("item".to_string()),
            }],
        })
        .expect("filter by the injection-shaped name");
    assert_eq!(filtered.total_rows, ROWS);
    let survivor = connector
        .execute(&format!("SELECT COUNT(*) FROM {}", backtick(table)))
        .expect("the stored name must not have executed");
    assert_eq!(survivor.rows[0][0].display(), ROWS.to_string());

    connector
        .execute(&format!("DROP TABLE IF EXISTS {}", backtick(table)))
        .expect("drop table");
}

#[test]
#[ignore = "requires a live MySQL/MariaDB (KESTREL_TEST_MYSQL_URL)"]
fn mysql_table_page_orders_view_expression_column_bytewise() {
    // A view can expose a column built from an unaliased expression, which the
    // result metadata reports as the expression text. That name is a legal
    // identifier of the view, so it must still receive its bytewise term.
    let mut connector = live_connector();
    let source = "kes5_grid_expr_src";
    let view = "kes5_grid_expr_view";
    connector
        .execute(&format!("DROP VIEW IF EXISTS `{view}`"))
        .expect("drop old view");
    connector
        .execute(&format!("DROP TABLE IF EXISTS `{source}`"))
        .expect("drop old source");
    connector
        .execute(&format!(
            "CREATE TABLE `{source}` (
                 label VARCHAR(64) COLLATE utf8mb4_general_ci NOT NULL
             )"
        ))
        .expect("create source table");
    let digits = digits_table();
    connector
        .execute(&format!(
            "INSERT INTO `{source}` (label)
             SELECT IF(c.n % 2 = 0, 'item', 'ITEM')
             FROM ({digits}) AS a
             CROSS JOIN ({digits}) AS b
             CROSS JOIN ({digits}) AS c
             LIMIT 1000"
        ))
        .expect("seed source rows");
    connector
        .execute(&format!(
            "CREATE VIEW `{view}` AS SELECT label, CONCAT(label) FROM `{source}`"
        ))
        .expect("create view with an expression column");

    let page = connector
        .table_page(&TablePageRequest {
            table: view.to_string(),
            offset: 0,
            limit: 500,
            sort: Some(TableSort {
                column: "label".to_string(),
                ascending: true,
            }),
            filters: Vec::new(),
        })
        .expect("page the expression view");
    assert_eq!(page.total_rows, 1_000);
    assert_eq!(page.rows.len(), 500);
    assert!(
        page.rows
            .iter()
            .all(|row| row[0] == TableCell::Text("ITEM".to_string())),
        "a view must be ordered by raw bytes"
    );
    // The expression column is reported as its expression text and is
    // addressable, so it can be sorted on like any other column.
    let expression_name = page
        .columns
        .get(1)
        .expect("the view must expose the expression column")
        .clone();
    let expression = connector
        .table_page(&TablePageRequest {
            table: view.to_string(),
            offset: 0,
            limit: 500,
            sort: Some(TableSort {
                column: expression_name.clone(),
                ascending: true,
            }),
            filters: Vec::new(),
        })
        .unwrap_or_else(|error| {
            panic!("sort by the expression column {expression_name:?}: {error}")
        });
    assert_eq!(expression.total_rows, 1_000);
    assert_eq!(expression.rows.len(), 500);

    connector
        .execute(&format!("DROP VIEW IF EXISTS `{view}`"))
        .expect("drop view");
    connector
        .execute(&format!("DROP TABLE IF EXISTS `{source}`"))
        .expect("drop source table");
}
