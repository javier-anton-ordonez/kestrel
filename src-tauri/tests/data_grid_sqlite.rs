//! Data-grid integration tests on SQLite.
//!
//! These exercise the public connector method used by the Tauri command. The
//! 100,005-row fixture proves that a table page reports the full count while
//! returning only the requested rows, and covers sorting, filtering,
//! pagination, last-page clamping and identifier quoting without a live server.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use kestrel_lib::db::{
    Cell, ColumnFilter, ConnectionConfig, FilterOperator, MAX_TABLE_FILTERS, MAX_TABLE_PAGE_SIZE,
    TableCell, TablePageRequest, TableSort, connect,
};
use rusqlite::Connection;

const ROW_COUNT: i64 = 100_005;

fn temp_db_path(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kestrel-it-grid-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("grid.db");
    let _ = std::fs::remove_file(&path);
    path
}

fn cleanup(path: &Path) {
    std::fs::remove_dir_all(path.parent().expect("temp dir")).ok();
}

fn seed(path: &Path) {
    let conn = Connection::open(path).expect("open seed database");
    conn.execute_batch(
        "CREATE TABLE large_items (
             id INTEGER PRIMARY KEY,
             name TEXT NOT NULL,
             score REAL NOT NULL
         );
         CREATE TABLE \"odd\"\"table\" (\"odd\"\"column\" TEXT NOT NULL);
         INSERT INTO \"odd\"\"table\" VALUES ('safe value');
         CREATE VIEW large_items_view AS
             SELECT id, name, score FROM large_items WHERE id <= 3;",
    )
    .expect("create schema");
    conn.execute(
        "WITH RECURSIVE counter(value) AS (
             VALUES(1)
             UNION ALL
             SELECT value + 1 FROM counter WHERE value < ?1
         )
         INSERT INTO large_items(id, name, score)
         SELECT value, printf('row-%06d', value), value % 1000 FROM counter",
        [ROW_COUNT],
    )
    .expect("seed more than 100k rows");
}

fn page_request(table: &str, offset: u64, limit: u32) -> TablePageRequest {
    TablePageRequest {
        table: table.to_string(),
        offset,
        limit,
        sort: None,
        filters: Vec::new(),
    }
}

fn contains(column: &str, value: &str) -> ColumnFilter {
    ColumnFilter {
        column: column.to_string(),
        operator: FilterOperator::Contains,
        value: Some(value.to_string()),
    }
}

fn integer_cell(cell: &TableCell) -> i64 {
    match cell {
        TableCell::Integer(value) => *value,
        other => panic!("expected an integer cell, got {other:?}"),
    }
}

#[test]
fn opens_100k_rows_but_materializes_only_the_requested_page() {
    let path = temp_db_path("large-page");
    seed(&path);
    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    let mut request = page_request("large_items", 100_000, 10);
    request.sort = Some(TableSort {
        column: "id".to_string(),
        ascending: true,
    });
    let page = connector.table_page(&request).expect("load final page");

    assert_eq!(page.total_rows, ROW_COUNT as u64);
    assert_eq!(page.offset, 100_000);
    assert_eq!(page.limit, 10);
    assert_eq!(page.columns, vec!["id", "name", "score"]);
    assert_eq!(
        page.rows.len(),
        5,
        "only the bounded page crosses the boundary"
    );
    assert_eq!(page.rows.first().unwrap()[0], TableCell::Integer(100_001));
    assert_eq!(page.rows.last().unwrap()[0], TableCell::Integer(100_005));

    // A stale request beyond the end is clamped to the real last page instead
    // of returning an unexplained empty grid.
    let beyond = connector
        .table_page(&page_request("large_items", 999_999, 10))
        .expect("load beyond final page");
    assert_eq!(beyond.offset, 100_000);
    assert_eq!(beyond.rows.len(), 5);

    // Exact interior page boundaries are retained, not approximated by the
    // client's row-number label or a page-size conversion.
    let mut middle = page_request("large_items", 1_000, 1_000);
    middle.sort = Some(TableSort {
        column: "id".to_string(),
        ascending: true,
    });
    let middle = connector
        .table_page(&middle)
        .expect("load an exact interior page");
    assert_eq!(middle.rows.len(), 1_000);
    assert_eq!(middle.rows.first().unwrap()[0], TableCell::Integer(1_001));
    assert_eq!(middle.rows.last().unwrap()[0], TableCell::Integer(2_000));

    cleanup(&path);
}

#[test]
fn sorts_filters_paginates_and_quotes_identifiers() {
    let path = temp_db_path("sort-filter");
    seed(&path);
    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    let mut descending = page_request("large_items", 0, 3);
    descending.sort = Some(TableSort {
        column: "score".to_string(),
        ascending: false,
    });
    let sorted = connector.table_page(&descending).expect("sort descending");
    assert_eq!(sorted.total_rows, ROW_COUNT as u64);
    assert_eq!(
        sorted
            .rows
            .iter()
            .map(|row| row[0].clone())
            .collect::<Vec<_>>(),
        vec![
            TableCell::Integer(999),
            TableCell::Integer(1_999),
            TableCell::Integer(2_999),
        ]
    );

    let mut filtered = page_request("large_items", 0, 25);
    filtered.filters = vec![contains("name", "050000")];
    filtered.sort = Some(TableSort {
        column: "id".to_string(),
        ascending: true,
    });
    let filtered = connector.table_page(&filtered).expect("filter rows");
    assert_eq!(filtered.total_rows, 1);
    assert_eq!(filtered.rows.len(), 1);
    assert_eq!(filtered.rows[0][0], TableCell::Integer(50_000));
    assert_eq!(
        filtered.rows[0][1],
        TableCell::Text("row-050000".to_string())
    );

    // Table and column names are quoted as single identifiers, including the
    // embedded quote; no SQL is built by string-concatenating raw names.
    let mut odd = page_request("odd\"table", 0, 10);
    odd.filters = vec![contains("odd\"column", "safe")];
    let odd = connector.table_page(&odd).expect("quoted identifiers");
    assert_eq!(odd.total_rows, 1);
    assert_eq!(odd.rows[0][0], TableCell::Text("safe value".to_string()));

    // SQL views use the exact same bounded-page path.
    let view = connector
        .table_page(&page_request("large_items_view", 0, 10))
        .expect("query view");
    assert_eq!(view.total_rows, 3);
    assert_eq!(view.rows.len(), 3);

    cleanup(&path);
}

#[test]
fn combines_multiple_typed_filters_with_and_over_one_shared_count() {
    let path = temp_db_path("multi-filter");
    let seed = Connection::open(&path).expect("open multi-filter database");
    seed.execute_batch(
        "CREATE TABLE multi_items (
             id INTEGER PRIMARY KEY,
             name TEXT NOT NULL,
             score REAL,
             note TEXT
         );
         INSERT INTO multi_items(id, name, score, note) VALUES
             (1, 'alpha', 1.5, NULL),
             (2, 'beta', 2.5, 'x'),
             (3, 'gamma', 3.5, NULL),
             (4, 'delta', 4.5, 'y'),
             (5, 'alpha-2', 5.5, NULL);",
    )
    .expect("seed multi-filter rows");
    drop(seed);

    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    // Text contains, integer ordering and a null operator, all ANDed.
    let mut three = page_request("multi_items", 0, 10);
    three.filters = vec![
        contains("name", "alpha"),
        ColumnFilter {
            column: "id".to_string(),
            operator: FilterOperator::Gte,
            value: Some("1".to_string()),
        },
        ColumnFilter {
            column: "note".to_string(),
            operator: FilterOperator::IsNull,
            value: None,
        },
    ];
    let page = connector.table_page(&three).expect("three ANDed filters");
    assert_eq!(page.total_rows, 2);
    assert_eq!(
        page.rows
            .iter()
            .map(|row| integer_cell(&row[0]))
            .collect::<Vec<_>>(),
        vec![1, 5]
    );

    // The page limit does not change the reported total: COUNT is computed from
    // the same filters, over the whole filtered set, independently of the page.
    let mut bounded = three.clone();
    bounded.limit = 1;
    let bounded = connector
        .table_page(&bounded)
        .expect("bounded filtered page");
    assert_eq!(
        bounded.total_rows, 2,
        "the count is the filtered set, not the page"
    );
    assert_eq!(bounded.rows.len(), 1);

    // Two filters of different families with distinct values. Reordering the
    // list must not change the result or the bind order: if the values drifted
    // between placeholders, the LIKE would bind an integer and the comparison a
    // string instead of the reverse.
    let forward = vec![
        ColumnFilter {
            column: "id".to_string(),
            operator: FilterOperator::Gte,
            value: Some("3".to_string()),
        },
        contains("name", "a"),
    ];
    let mut forward_request = page_request("multi_items", 0, 10);
    forward_request.filters = forward.clone();
    let forward_page = connector
        .table_page(&forward_request)
        .expect("forward filters");

    let mut reversed_request = page_request("multi_items", 0, 10);
    let mut reversed = forward.clone();
    reversed.reverse();
    reversed_request.filters = reversed;
    let reversed_page = connector
        .table_page(&reversed_request)
        .expect("reversed filters");
    assert_eq!(forward_page.total_rows, 3, "id >= 3 and name contains a");
    assert_eq!(reversed_page.total_rows, forward_page.total_rows);
    assert_eq!(reversed_page.rows, forward_page.rows);

    // A null operator ignores whatever value an older client happened to send.
    let mut not_null = page_request("multi_items", 0, 10);
    not_null.filters = vec![ColumnFilter {
        column: "note".to_string(),
        operator: FilterOperator::IsNotNull,
        value: Some("a stale value that must be ignored".to_string()),
    }];
    let not_null = connector.table_page(&not_null).expect("isNotNull");
    assert_eq!(
        not_null
            .rows
            .iter()
            .map(|row| integer_cell(&row[0]))
            .collect::<Vec<_>>(),
        vec![2, 4]
    );

    // The server refuses more filters than the contract allows.
    let mut too_many = page_request("multi_items", 0, 10);
    too_many.filters = (0..=MAX_TABLE_FILTERS)
        .map(|_| contains("name", "a"))
        .collect();
    let err = connector
        .table_page(&too_many)
        .expect_err("one filter over the limit");
    assert!(
        err.to_string().contains("at most 5 filters are allowed"),
        "{err}"
    );

    cleanup(&path);
}

#[test]
fn filters_reject_operators_and_values_the_column_cannot_hold() {
    let path = temp_db_path("multi-filter-validation");
    let seed = Connection::open(&path).expect("open validation database");
    seed.execute_batch(
        "CREATE TABLE typed_items (
             id INTEGER PRIMARY KEY,
             name TEXT NOT NULL
         );
         INSERT INTO typed_items(id, name) VALUES (1, 'alpha');",
    )
    .expect("seed typed rows");
    drop(seed);

    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    let mut like_on_integer = page_request("typed_items", 0, 10);
    like_on_integer.filters = vec![contains("id", "a")];
    let err = connector
        .table_page(&like_on_integer)
        .expect_err("contains is text-only");
    assert!(err.to_string().contains("not available"), "{err}");

    let mut order_on_text = page_request("typed_items", 0, 10);
    order_on_text.filters = vec![ColumnFilter {
        column: "name".to_string(),
        operator: FilterOperator::Gt,
        value: Some("a".to_string()),
    }];
    let err = connector
        .table_page(&order_on_text)
        .expect_err("ordering is not available on text");
    assert!(err.to_string().contains("text column"), "{err}");

    let mut bad_integer = page_request("typed_items", 0, 10);
    bad_integer.filters = vec![ColumnFilter {
        column: "id".to_string(),
        operator: FilterOperator::Eq,
        value: Some("abc".to_string()),
    }];
    let err = connector
        .table_page(&bad_integer)
        .expect_err("a non-integer value for an integer column");
    assert!(
        err.to_string()
            .contains("'abc' is not a valid integer for column 'id'"),
        "{err}"
    );

    cleanup(&path);
}

#[test]
fn a_non_finite_real_filter_is_rejected_before_sqlite_silently_matches_nothing() {
    let path = temp_db_path("non-finite-real");
    let seed = Connection::open(&path).expect("open non-finite database");
    seed.execute_batch(
        "CREATE TABLE measures (
             id INTEGER PRIMARY KEY,
             score REAL NOT NULL
         );
         INSERT INTO measures(id, score) VALUES (1, 1.5), (2, 2.5);",
    )
    .expect("seed measures");
    drop(seed);

    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    for value in ["NaN", "inf", "-inf", "Infinity", "1e400"] {
        let mut request = page_request("measures", 0, 10);
        request.filters = vec![ColumnFilter {
            column: "score".to_string(),
            operator: FilterOperator::Eq,
            value: Some(value.to_string()),
        }];
        let err = connector
            .table_page(&request)
            .expect_err("a non-finite real must be an error, not an empty page");
        assert!(
            err.to_string().contains(&format!(
                "'{value}' is not a valid number for column 'score'"
            )),
            "{err}"
        );
    }

    let mut finite = page_request("measures", 0, 10);
    finite.filters = vec![ColumnFilter {
        column: "score".to_string(),
        operator: FilterOperator::Gte,
        value: Some("2.5".to_string()),
    }];
    let page = connector
        .table_page(&finite)
        .expect("a finite real still filters");
    assert_eq!(page.total_rows, 1);
    assert_eq!(page.rows.len(), 1);

    cleanup(&path);
}

#[test]
fn sorts_nulls_and_escapes_filters_and_identifiers_without_execution() {
    let path = temp_db_path("edge-cases");
    let seed_conn = Connection::open(&path).expect("open edge-case database");
    seed_conn
        .execute_batch(
            "CREATE TABLE \"sort\"\"table\" (
                 id INTEGER PRIMARY KEY,
                 rank_value INTEGER,
                 \"sort\"\"column\" TEXT,
                 payload BLOB
             );
             INSERT INTO \"sort\"\"table\" (id, rank_value, \"sort\"\"column\", payload)
             VALUES (1, 2, 'beta', X'CAFE'),
                    (2, 1, NULL, NULL),
                    (3, 3, 'alpha', NULL),
                    (4, 4, 'literal%_done', NULL),
                    (5, 5, 'literalXdone', NULL);",
        )
        .expect("seed edge cases");
    drop(seed_conn);

    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    // Sorting a quoted identifier is valid, and SQLite's NULL ordering is
    // deterministic: NULLs first for ASC, then the remaining values.
    let mut sorted = page_request("sort\"table", 0, 10);
    sorted.sort = Some(TableSort {
        column: "sort\"column".to_string(),
        ascending: true,
    });
    let sorted = connector.table_page(&sorted).expect("sort quoted column");
    assert_eq!(sorted.total_rows, 5);
    assert_eq!(
        sorted
            .rows
            .iter()
            .map(|row| row[2].clone())
            .collect::<Vec<_>>(),
        vec![
            TableCell::Null,
            TableCell::Text("alpha".to_string()),
            TableCell::Text("beta".to_string()),
            TableCell::Text("literal%_done".to_string()),
            TableCell::Text("literalXdone".to_string()),
        ]
    );
    assert_eq!(sorted.rows[2][3], TableCell::Blob { byte_length: 2 });

    // LIKE metacharacters and SQL punctuation are filter data, not executable
    // syntax. Only the row containing the literal sequence is returned.
    let mut literal = page_request("sort\"table", 0, 10);
    literal.filters = vec![contains("sort\"column", "%_")];
    let literal = connector
        .table_page(&literal)
        .expect("literal wildcard filter");
    assert_eq!(literal.total_rows, 1);
    assert_eq!(literal.rows[0][0], TableCell::Integer(4));

    let mut injection_value = page_request("sort\"table", 0, 10);
    injection_value.filters = vec![contains("sort\"column", "' OR 1=1 --")];
    let injection_value = connector
        .table_page(&injection_value)
        .expect("treat SQL punctuation as literal data");
    assert_eq!(injection_value.total_rows, 0);
    assert!(injection_value.rows.is_empty());
    assert_eq!(injection_value.offset, 0);

    // A malicious filter column is refused before any SQL is built: it is not a
    // column of the target, and the injected DDL must never execute.
    let mut injection_identifier = page_request("sort\"table", 0, 10);
    injection_identifier.filters = vec![ColumnFilter {
        column: "rank_value\"; DROP TABLE \"sort\"\"table\"; --".to_string(),
        operator: FilterOperator::Contains,
        value: Some("anything".to_string()),
    }];
    let err = connector
        .table_page(&injection_identifier)
        .expect_err("a filter column must be one of the table's own columns");
    assert!(err.to_string().contains("not a column"), "{err}");
    let still_present = connector
        .table_page(&page_request("sort\"table", 0, 10))
        .expect("quoted table still exists after injection attempt");
    assert_eq!(still_present.total_rows, 5);

    // The requested sort is also kept out of the SQL grammar. Ordering uses
    // result positions after validating the column against the result set.
    let mut malicious_sort = page_request("sort\"table", 0, 10);
    malicious_sort.sort = Some(TableSort {
        column: "id\"; DROP TABLE \"sort\"\"table\"; --".to_string(),
        ascending: true,
    });
    assert!(connector.table_page(&malicious_sort).is_err());
    let still_present_after_sort = connector
        .table_page(&page_request("sort\"table", 0, 10))
        .expect("quoted table still exists after malicious sort");
    assert_eq!(still_present_after_sort.total_rows, 5);

    // Caller-side bounds are enforced before any query is constructed.
    assert!(
        connector
            .table_page(&page_request("sort\"table", 0, 0))
            .is_err()
    );
    assert!(
        connector
            .table_page(&page_request("sort\"table", 0, MAX_TABLE_PAGE_SIZE + 1))
            .is_err()
    );
    assert!(
        connector
            .table_page(&page_request("sort\"table", u64::MAX, 10))
            .is_err()
    );

    cleanup(&path);
}

#[test]
fn pages_view_with_tied_sort_are_stable_and_complete() {
    const VIEW_ROWS: usize = 1_000;
    let path = temp_db_path("stable-view");
    let seed = Connection::open(&path).expect("open stable-view database");
    seed.execute_batch(
        "CREATE TABLE source_rows (
             id INTEGER NOT NULL,
             sort_key INTEGER NOT NULL,
             value TEXT NOT NULL
         );
         WITH RECURSIVE counter(id) AS (
             VALUES(1)
             UNION ALL
             SELECT id + 1 FROM counter WHERE id < 1000
         )
         INSERT INTO source_rows(id, sort_key, value)
         SELECT id, id % 4, printf('value-%04d', id) FROM counter;
         -- The view deliberately has no key metadata and an unstable source
         -- order. The outer page query must impose its own stable order.
         CREATE VIEW unstable_view AS
             SELECT id, sort_key, value FROM source_rows ORDER BY random();",
    )
    .expect("seed unstable view");
    drop(seed);

    let mut first_connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect first page");
    let mut second_connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect second page");
    let mut first_request = page_request("unstable_view", 0, 500);
    first_request.sort = Some(TableSort {
        column: "sort_key".to_string(),
        ascending: true,
    });
    let mut second_request = page_request("unstable_view", 500, 500);
    second_request.sort = first_request.sort.clone();

    let first = first_connector
        .table_page(&first_request)
        .expect("load first stable page");
    let second = second_connector
        .table_page(&second_request)
        .expect("load second stable page");

    assert_eq!(first.total_rows, VIEW_ROWS as u64);
    assert_eq!(second.total_rows, VIEW_ROWS as u64);
    assert_eq!(first.rows.len(), 500);
    assert_eq!(second.rows.len(), 500);

    let first_ids: HashSet<i64> = first.rows.iter().map(|row| integer_cell(&row[0])).collect();
    let second_ids: HashSet<i64> = second
        .rows
        .iter()
        .map(|row| integer_cell(&row[0]))
        .collect();
    assert!(
        first_ids.is_disjoint(&second_ids),
        "stable pages must not repeat an observable row"
    );
    assert_eq!(first_ids.union(&second_ids).count(), VIEW_ROWS);

    for page in [&first, &second] {
        let sort_keys: Vec<i64> = page.rows.iter().map(|row| integer_cell(&row[1])).collect();
        assert!(
            sort_keys.windows(2).all(|pair| pair[0] <= pair[1]),
            "the requested sort must remain the primary ordering"
        );
    }

    cleanup(&path);
}

#[test]
fn pages_unordered_duplicate_alias_view_and_expression_index() {
    const VIEW_ROWS: usize = 12;
    let path = temp_db_path("duplicate-alias-view");
    let seed = Connection::open(&path).expect("open duplicate-alias database");
    seed.execute_batch(
        "CREATE TABLE source_rows (
             id INTEGER NOT NULL,
             sort_key INTEGER NOT NULL,
             value TEXT NOT NULL
         );
         WITH RECURSIVE counter(id) AS (
             VALUES(1)
             UNION ALL
             SELECT id + 1 FROM counter WHERE id < 12
         )
         INSERT INTO source_rows(id, sort_key, value)
         SELECT id, id % 3, printf('value-%02d', id) FROM counter;
         -- An expression index has no ordinary result column name. It must be
         -- ignored by the order builder rather than interpolated as SQL.
         CREATE UNIQUE INDEX source_expression_idx ON source_rows (id + 0);
         CREATE VIEW duplicate_alias_view AS
             SELECT id AS duplicated, sort_key AS duplicated, value AS payload
             FROM source_rows ORDER BY random();",
    )
    .expect("seed duplicate aliases and expression index");
    drop(seed);

    // Two independent connections ensure the fix does not accidentally rely
    // on a connection-local source order.
    let mut first_connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect first page");
    let mut second_connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect second page");

    let first = first_connector
        .table_page(&page_request("duplicate_alias_view", 0, 6))
        .expect("load first duplicate-alias page");
    let second = second_connector
        .table_page(&page_request("duplicate_alias_view", 6, 6))
        .expect("load second duplicate-alias page");
    // SQLite's result metadata disambiguates duplicate aliases for us; the
    // ordering builder itself still uses ordinals rather than these names.
    assert_eq!(first.columns, vec!["duplicated", "duplicated:1", "payload"]);
    assert_eq!(
        second.columns,
        vec!["duplicated", "duplicated:1", "payload"]
    );
    let first_ids: HashSet<i64> = first.rows.iter().map(|row| integer_cell(&row[0])).collect();
    let second_ids: HashSet<i64> = second
        .rows
        .iter()
        .map(|row| integer_cell(&row[0]))
        .collect();
    assert!(first_ids.is_disjoint(&second_ids));
    assert_eq!(first_ids.union(&second_ids).count(), VIEW_ROWS);

    // The same request path is exercised against the underlying table, whose
    // unique index is an expression and therefore cannot be a usable tie-break.
    let table_first = first_connector
        .table_page(&page_request("source_rows", 0, 6))
        .expect("load expression-indexed table page one");
    let table_second = second_connector
        .table_page(&page_request("source_rows", 6, 6))
        .expect("load expression-indexed table page two");
    let table_first_ids: HashSet<i64> = table_first
        .rows
        .iter()
        .map(|row| integer_cell(&row[0]))
        .collect();
    let table_second_ids: HashSet<i64> = table_second
        .rows
        .iter()
        .map(|row| integer_cell(&row[0]))
        .collect();
    assert!(table_first_ids.is_disjoint(&table_second_ids));
    assert_eq!(table_first_ids.union(&table_second_ids).count(), VIEW_ROWS);

    cleanup(&path);
}

#[test]
fn pages_view_with_nocase_sort_break_are_bytewise_stable() {
    const VIEW_ROWS: usize = 1_000;
    const HALF: usize = VIEW_ROWS / 2;
    let path = temp_db_path("nocase-view");
    let seed = Connection::open(&path).expect("open nocase database");
    seed.execute_batch(
        "CREATE TABLE nocase_source (
             id INTEGER NOT NULL,
             label TEXT COLLATE NOCASE NOT NULL
         );
         WITH RECURSIVE counter(id) AS (
             VALUES(1)
             UNION ALL
             SELECT id + 1 FROM counter WHERE id < 1000
         )
         -- Interleaved so the physical row order is not the expected order, and
         -- case-insensitively equal to its neighbour on every single pair.
         INSERT INTO nocase_source(id, label)
         SELECT id, CASE WHEN id % 2 = 0 THEN 'item' ELSE 'ITEM' END FROM counter;
         -- A view has no key metadata, so nothing but the requested sort and the
         -- bytewise tie-break can separate 'item' from 'ITEM' under NOCASE.
         CREATE VIEW nocase_view AS
             SELECT label FROM nocase_source ORDER BY random();",
    )
    .expect("seed nocase view");
    drop(seed);

    let mut first_connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect first page");
    let mut second_connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect second page");

    let mut first_request = page_request("nocase_view", 0, HALF as u32);
    first_request.sort = Some(TableSort {
        column: "label".to_string(),
        ascending: true,
    });
    let mut second_request = page_request("nocase_view", HALF as u64, HALF as u32);
    second_request.sort = first_request.sort.clone();

    let first = first_connector
        .table_page(&first_request)
        .expect("load first nocase page");
    let second = second_connector
        .table_page(&second_request)
        .expect("load second nocase page");

    assert_eq!(first.columns, vec!["label"]);
    assert_eq!(first.total_rows, VIEW_ROWS as u64);
    assert_eq!(first.rows.len(), HALF);
    assert_eq!(second.rows.len(), HALF);
    // NOCASE calls 'item' and 'ITEM' equal, so the raw bytes decide: 'ITEM'
    // (0x49...) sorts before 'item' (0x69...). Without the bytewise tie-break the
    // view's random source order leaks into the page and this split is not
    // reproducible.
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

    // A descending sort keeps its direction on the bytewise term, so it stays
    // the mirror image instead of silently falling back to ascending.
    let mut descending = page_request("nocase_view", 0, HALF as u32);
    descending.sort = Some(TableSort {
        column: "label".to_string(),
        ascending: false,
    });
    let descending = first_connector
        .table_page(&descending)
        .expect("load descending nocase page");
    assert!(
        descending
            .rows
            .iter()
            .all(|row| row[0] == TableCell::Text("item".to_string())),
        "descending page one must hold the bytewise-last value"
    );

    // Repeating the same request reproduces the same page, from a second
    // connection, so the split cannot depend on the connection's scan order.
    let repeated = second_connector
        .table_page(&first_request)
        .expect("repeat first nocase page");
    assert_eq!(repeated.rows, first.rows);

    cleanup(&path);
}

#[test]
fn pages_nocase_columns_with_odd_names_without_failing() {
    let path = temp_db_path("nocase-odd-names");
    let seed = Connection::open(&path).expect("open odd-name database");
    seed.execute_batch(
        // Names that are not plain identifiers: an embedded quote, a space and a
        // full statement. They must be quoted as one identifier in the bytewise
        // tie-break, and must never execute as SQL.
        "CREATE TABLE odd_names (
             id INTEGER NOT NULL,
             \"quoted\"\"name\" TEXT COLLATE NOCASE NOT NULL,
             \"spaced name\" TEXT COLLATE NOCASE NOT NULL
         );
         -- One column per view: the logical contract only reaches the bytewise
         -- term when every ordinal term already ties.
         CREATE VIEW odd_quoted_view AS
             SELECT \"quoted\"\"name\" FROM odd_names ORDER BY random();
         CREATE VIEW odd_spaced_view AS
             SELECT \"spaced name\" FROM odd_names ORDER BY random();
         INSERT INTO odd_names VALUES
             (1, 'Alpha', 'ab'),
             (2, 'ALPHA', 'AB'),
             (3, 'Beta', 'ab'),
             (4, 'BETA', 'AB');",
    )
    .expect("seed odd names");
    drop(seed);

    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");

    for (view, column, expected) in [
        (
            "odd_quoted_view",
            "quoted\"name",
            vec!["ALPHA", "Alpha", "BETA", "Beta"],
        ),
        (
            "odd_spaced_view",
            "spaced name",
            vec!["AB", "AB", "ab", "ab"],
        ),
    ] {
        let mut request = page_request(view, 0, 10);
        request.sort = Some(TableSort {
            column: column.to_string(),
            ascending: true,
        });
        let page = connector
            .table_page(&request)
            .expect("bytewise order of an odd column name");
        let values: Vec<String> = page
            .rows
            .iter()
            .map(|row| match &row[0] {
                TableCell::Text(text) => text.clone(),
                other => panic!("expected a text cell in {view}, got {other:?}"),
            })
            .collect();
        assert_eq!(values, expected, "bytewise order of {view}");
    }

    // The seeded data is still there: the odd name was one quoted identifier.
    let all = connector
        .table_page(&page_request("odd_names", 0, 10))
        .expect("source table still readable");
    assert_eq!(all.total_rows, 4);

    cleanup(&path);
}

#[test]
fn page_response_serializes_extreme_integers_without_precision_loss() {
    let path = temp_db_path("json-cells");
    let seed = Connection::open(&path).expect("open json-cell database");
    seed.execute_batch(
        "CREATE TABLE extremes (
             id INTEGER NOT NULL,
             label TEXT NOT NULL,
             ratio REAL
         );",
    )
    .expect("create extremes table");
    seed.execute(
        "INSERT INTO extremes (id, label, ratio) VALUES
             (9007199254740993, 'two53+1', 0.1),
             (-9223372036854775808, 'i64-min', 1.0),
             (9223372036854775807, 'i64-max', 2.5),
             (7, 'null-ratio', NULL)",
        [],
    )
    .expect("seed extreme values");
    drop(seed);

    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect via factory");
    let mut request = page_request("extremes", 0, 10);
    request.sort = Some(TableSort {
        column: "id".to_string(),
        ascending: true,
    });
    let page = connector
        .table_page(&request)
        .expect("page with extreme values");

    // The Rust model keeps ergonomic typed values: 2^53 + 1 is stored and
    // returned exactly, not rounded through a double.
    let two53 = page
        .rows
        .iter()
        .find(|row| row[1] == TableCell::Text("two53+1".to_string()))
        .expect("two53+1 row");
    assert_eq!(two53[0], TableCell::Integer(9_007_199_254_740_993));

    // ...and the IPC projection is an exact decimal string, so the webview
    // cannot lose precision by parsing it as a double.
    let json = serde_json::to_string(&page).expect("page response must serialize");
    let value: serde_json::Value = serde_json::from_str(&json).expect("response is valid JSON");
    assert_eq!(value["totalRows"], 4);
    let mut by_label: HashMap<&str, serde_json::Value> = HashMap::new();
    for row in value["rows"].as_array().expect("rows array") {
        by_label.insert(row[1]["value"].as_str().expect("text label"), row.clone());
    }
    assert_eq!(by_label["two53+1"][0]["type"], "integer", "{json}");
    assert_eq!(by_label["two53+1"][0]["value"], "9007199254740993");
    assert_eq!(by_label["i64-min"][0]["value"], "-9223372036854775808");
    assert_eq!(by_label["i64-max"][0]["value"], "9223372036854775807");
    assert_eq!(by_label["two53+1"][2]["value"], "0.1");
    assert_eq!(by_label["i64-min"][2]["value"], "1");
    assert_eq!(by_label["i64-max"][2]["value"], "2.5");
    assert_eq!(by_label["null-ratio"][2]["type"], "null");

    // A non-finite real cannot come from a SQLite column (SQLite folds NaN to
    // NULL and rejects infinities), so the NaN/Infinity spelling is covered by
    // the `TableCell` unit tests; the whole page response must still serialize,
    // which is what the `to_string` above asserts.
    assert!(json.contains(r#""type":"null""#), "{json}");

    cleanup(&path);
}

#[test]
fn nullable_unique_index_and_null_sorting_remain_total() {
    let path = temp_db_path("null-ordering");
    let seed = Connection::open(&path).expect("open null-ordering database");
    seed.execute_batch(
        "CREATE TABLE null_rows (
             id INTEGER PRIMARY KEY,
             sort_key INTEGER,
             value TEXT NOT NULL
         );
         INSERT INTO null_rows(id, sort_key, value) VALUES
             (1, NULL, 'a'),
             (2, NULL, 'b'),
             (3, 1, 'c'),
             (4, 1, 'd'),
             (5, 2, 'e');
         CREATE TABLE nullable_unique_rows (
             id INTEGER NOT NULL,
             nullable_key TEXT,
             value TEXT NOT NULL
         );
         CREATE UNIQUE INDEX nullable_key_idx ON nullable_unique_rows(nullable_key);
         INSERT INTO nullable_unique_rows(id, nullable_key, value) VALUES
             (1, NULL, 'a'),
             (2, NULL, 'b'),
             (3, 'x', 'c'),
             (4, 'y', 'd');",
    )
    .expect("seed NULL and nullable-unique cases");
    drop(seed);

    let mut connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect null-ordering db");
    let mut ascending = page_request("null_rows", 0, 10);
    ascending.sort = Some(TableSort {
        column: "sort_key".to_string(),
        ascending: true,
    });
    let ascending = connector
        .table_page(&ascending)
        .expect("sort NULLs ascending");
    assert_eq!(
        ascending
            .rows
            .iter()
            .map(|row| integer_cell(&row[0]))
            .collect::<Vec<_>>(),
        vec![1, 2, 3, 4, 5]
    );
    assert_eq!(ascending.rows[0][1], TableCell::Null);

    let mut descending = page_request("null_rows", 0, 10);
    descending.sort = Some(TableSort {
        column: "sort_key".to_string(),
        ascending: false,
    });
    let descending = connector
        .table_page(&descending)
        .expect("sort NULLs descending");
    assert_eq!(
        descending
            .rows
            .iter()
            .map(|row| integer_cell(&row[0]))
            .collect::<Vec<_>>(),
        vec![5, 3, 4, 1, 2]
    );
    assert_eq!(descending.rows[3][1], TableCell::Null);

    // A nullable UNIQUE index is not a complete key (SQLite permits multiple
    // NULLs), so the remaining displayed columns must still make pages stable.
    let first = connector
        .table_page(&page_request("nullable_unique_rows", 0, 2))
        .expect("load nullable-unique page one");
    let second = connector
        .table_page(&page_request("nullable_unique_rows", 2, 2))
        .expect("load nullable-unique page two");
    let first_ids: HashSet<i64> = first.rows.iter().map(|row| integer_cell(&row[0])).collect();
    let second_ids: HashSet<i64> = second
        .rows
        .iter()
        .map(|row| integer_cell(&row[0]))
        .collect();
    assert!(first_ids.is_disjoint(&second_ids));
    assert_eq!(first_ids.union(&second_ids).count(), 4);
    assert_eq!(first.total_rows, 4);
    assert_eq!(second.total_rows, 4);

    cleanup(&path);
}

#[test]
fn pages_nocase_real_column_with_colon_suffix_is_bytewise_stable() {
    const VIEW_ROWS: usize = 1_000;
    const HALF: usize = VIEW_ROWS / 2;
    let path = temp_db_path("nocase-colon-suffix");
    let seed = Connection::open(&path).expect("open colon-suffix database");
    seed.execute_batch(
        "CREATE TABLE colon_source (
             foo TEXT COLLATE NOCASE NOT NULL,
             \"foo:1\" TEXT COLLATE NOCASE NOT NULL
         );
         WITH RECURSIVE counter(id) AS (
             VALUES(1)
             UNION ALL
             SELECT id + 1 FROM counter WHERE id < 1000
         )
         INSERT INTO colon_source(foo, \"foo:1\")
         SELECT 'same', CASE WHEN id % 2 = 0 THEN 'item' ELSE 'ITEM' END
         FROM counter;
         CREATE VIEW colon_view AS
             SELECT foo, \"foo:1\" FROM colon_source ORDER BY random();",
    )
    .expect("seed real colon-suffixed column");
    drop(seed);

    let mut first_connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect first page");
    let mut second_connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect second page");

    let first = first_connector
        .table_page(&page_request("colon_view", 0, HALF as u32))
        .expect("load first colon-suffix page");
    let second = second_connector
        .table_page(&page_request("colon_view", HALF as u64, HALF as u32))
        .expect("load second colon-suffix page");

    assert_eq!(first.total_rows, VIEW_ROWS as u64);
    assert_eq!(first.rows.len(), HALF);
    assert_eq!(second.rows.len(), HALF);
    assert!(
        first
            .rows
            .iter()
            .all(|row| row[1] == TableCell::Text("ITEM".to_string())),
        "a real `foo:1` identifier must receive its own bytewise tie-break"
    );
    assert!(
        second
            .rows
            .iter()
            .all(|row| row[1] == TableCell::Text("item".to_string())),
        "a real `foo:1` identifier must be ordered by raw bytes, not skipped as an alias"
    );

    cleanup(&path);
}

#[test]
fn pages_duplicate_alias_view_and_hostile_names_stay_ordered_and_safe() {
    const ROWS: usize = 1_000;
    const HALF: usize = ROWS / 2;
    let path = temp_db_path("duplicate-alias-and-hostile");
    let seed = Connection::open(&path).expect("open hostile-name database");
    seed.execute_batch(
        // Legal SQLite identifiers that no plain-identifier whitelist accepts:
        // a non-ASCII name with a space, a reserved word, and a name holding a
        // complete statement. Each is one identifier, never SQL to run.
        "CREATE TABLE kes5_names (
             id INTEGER NOT NULL,
             label TEXT COLLATE NOCASE NOT NULL,
             \"ñandú clave\" TEXT COLLATE NOCASE NOT NULL,
             \"select\" TEXT COLLATE NOCASE NOT NULL,
             \"a\"\"; DROP TABLE kes5_names; --\" TEXT COLLATE NOCASE NOT NULL
         );
         WITH RECURSIVE counter(id) AS (
             VALUES(1)
             UNION ALL
             SELECT id + 1 FROM counter WHERE id < 1000
         )
         INSERT INTO kes5_names
         SELECT id,
                CASE WHEN id % 2 = 0 THEN 'item' ELSE 'ITEM' END,
                CASE WHEN id % 2 = 0 THEN 'ñb' ELSE 'Ñb' END,
                CASE WHEN id % 2 = 0 THEN 'item' ELSE 'ITEM' END,
                CASE WHEN id % 2 = 0 THEN 'item' ELSE 'ITEM' END
         FROM counter;
         -- The same NOCASE column twice and nothing else, so every logical
         -- ordinal term ties and only the bytewise terms can order the pages.
         -- SQLite renames the second position to `label:1`, so the reported
         -- names stay unique and addressable.
         CREATE VIEW duplicate_label_view AS
             SELECT label, label FROM kes5_names ORDER BY random();
         -- One column per view: a view has no key metadata, so the bytewise term
         -- of that single column is the only thing that can separate values the
         -- collation calls equal.
         CREATE VIEW unicode_name_view AS
             SELECT \"ñandú clave\" FROM kes5_names ORDER BY random();
         CREATE VIEW reserved_word_view AS
             SELECT \"select\" FROM kes5_names ORDER BY random();
         CREATE VIEW hostile_name_view AS
             SELECT \"a\"\"; DROP TABLE kes5_names; --\" FROM kes5_names ORDER BY random();",
    )
    .expect("seed duplicate label view and hostile names");
    drop(seed);

    let mut first_connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect first page");
    let mut second_connector =
        connect(ConnectionConfig::Sqlite { path: path.clone() }).expect("connect second page");

    // A genuine duplicate alias still pages, still keeps the reported names the
    // engine produced, and is still ordered by raw bytes on the position the
    // engine can name.
    let first = first_connector
        .table_page(&page_request("duplicate_label_view", 0, HALF as u32))
        .expect("load first duplicate-label page");
    let second = second_connector
        .table_page(&page_request(
            "duplicate_label_view",
            HALF as u64,
            HALF as u32,
        ))
        .expect("load second duplicate-label page");
    assert_eq!(first.columns, vec!["label", "label:1"]);
    assert_eq!(first.total_rows, ROWS as u64);
    assert_eq!(first.rows.len(), HALF);
    assert_eq!(second.rows.len(), HALF);
    assert!(
        first
            .rows
            .iter()
            .all(|row| row[0] == TableCell::Text("ITEM".to_string())),
        "the duplicated column must be bytewise ordered on the position it names"
    );
    assert!(
        second
            .rows
            .iter()
            .all(|row| row[0] == TableCell::Text("item".to_string())),
        "the duplicated column must not drift between offset pages"
    );
    let repeated = second_connector
        .table_page(&page_request("duplicate_label_view", 0, HALF as u32))
        .expect("repeat first duplicate-label page");
    assert_eq!(repeated.rows, first.rows);

    // A non-ASCII name with a space: ascending keeps the bytewise-first value
    // ('Ñb' is 0xC3 0x91, 'ñb' is 0xC3 0xB1) and descending mirrors it.
    let mut unicode_ascending = page_request("unicode_name_view", 0, HALF as u32);
    unicode_ascending.sort = Some(TableSort {
        column: "ñandú clave".to_string(),
        ascending: true,
    });
    let ascending = first_connector
        .table_page(&unicode_ascending)
        .expect("sort by the unicode column name");
    assert_eq!(ascending.rows.len(), HALF);
    assert!(
        ascending
            .rows
            .iter()
            .all(|row| row[0] == TableCell::Text("Ñb".to_string())),
        "a unicode identifier must receive its bytewise tie-break"
    );
    let mut unicode_descending = unicode_ascending.clone();
    unicode_descending.sort = Some(TableSort {
        column: "ñandú clave".to_string(),
        ascending: false,
    });
    let descending = second_connector
        .table_page(&unicode_descending)
        .expect("sort the unicode column descending");
    assert!(
        descending
            .rows
            .iter()
            .all(|row| row[0] == TableCell::Text("ñb".to_string())),
        "a descending unicode identifier must mirror the bytewise order"
    );

    // A reserved word as a column name: quoted, so it is an identifier.
    let mut reserved = page_request("reserved_word_view", 0, HALF as u32);
    reserved.sort = Some(TableSort {
        column: "select".to_string(),
        ascending: true,
    });
    let reserved = first_connector
        .table_page(&reserved)
        .expect("sort by a reserved-word column name");
    assert_eq!(reserved.total_rows, ROWS as u64);
    assert_eq!(reserved.rows.len(), HALF);
    assert!(
        reserved
            .rows
            .iter()
            .all(|row| row[0] == TableCell::Text("ITEM".to_string())),
        "a reserved word must be quoted as an identifier, not parsed as SQL"
    );

    // An injection-shaped stored name is quoted as one identifier: the page
    // loads, it is ordered as data, and the table it names still exists.
    let mut hostile = page_request("hostile_name_view", 0, HALF as u32);
    hostile.sort = Some(TableSort {
        column: "a\"; DROP TABLE kes5_names; --".to_string(),
        ascending: true,
    });
    let hostile = first_connector
        .table_page(&hostile)
        .expect("sort by an injection-shaped column name");
    assert_eq!(hostile.total_rows, ROWS as u64);
    assert_eq!(hostile.rows.len(), HALF);
    assert!(
        hostile
            .rows
            .iter()
            .all(|row| row[0] == TableCell::Text("ITEM".to_string())),
        "an injection-shaped name must be ordered as data"
    );
    let survivor = first_connector
        .execute("SELECT COUNT(*) FROM kes5_names")
        .expect("the stored name must not have executed");
    assert_eq!(survivor.rows[0][0], Cell::Integer(ROWS as i64));
    assert!(
        first_connector
            .list_objects()
            .expect("list objects")
            .iter()
            .any(|object| object == "kes5_names"),
        "the injection-shaped name must not have dropped the table"
    );

    cleanup(&path);
}
