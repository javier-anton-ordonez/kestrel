//! KES-5 data-grid integration tests on SQLite.
//!
//! These exercise the public connector method used by the Tauri command. The
//! 100,005-row fixture proves that a table page reports the full count while
//! returning only the requested rows, and covers sorting, filtering,
//! pagination, last-page clamping and identifier quoting without a live server.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use kestrel_lib::db::{
    ConnectionConfig, MAX_TABLE_PAGE_SIZE, TableCell, TableFilter, TablePageRequest, TableSort,
    connect,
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
        filter: None,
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
    filtered.filter = Some(TableFilter {
        column: "name".to_string(),
        query: "050000".to_string(),
    });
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
    odd.filter = Some(TableFilter {
        column: "odd\"column".to_string(),
        query: "safe".to_string(),
    });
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
    literal.filter = Some(TableFilter {
        column: "sort\"column".to_string(),
        query: "%_".to_string(),
    });
    let literal = connector
        .table_page(&literal)
        .expect("literal wildcard filter");
    assert_eq!(literal.total_rows, 1);
    assert_eq!(literal.rows[0][0], TableCell::Integer(4));

    let mut injection_value = page_request("sort\"table", 0, 10);
    injection_value.filter = Some(TableFilter {
        column: "sort\"column".to_string(),
        query: "' OR 1=1 --".to_string(),
    });
    let injection_value = connector
        .table_page(&injection_value)
        .expect("treat SQL punctuation as literal data");
    assert_eq!(injection_value.total_rows, 0);
    assert!(injection_value.rows.is_empty());
    assert_eq!(injection_value.offset, 0);

    // A malicious identifier is quoted as one identifier. SQLite's legacy
    // double-quoted-string fallback may treat an unknown identifier as text,
    // but the injected DDL must never execute.
    let mut injection_identifier = page_request("sort\"table", 0, 10);
    injection_identifier.filter = Some(TableFilter {
        column: "rank_value\"; DROP TABLE \"sort\"\"table\"; --".to_string(),
        query: "anything".to_string(),
    });
    let injection_identifier = connector
        .table_page(&injection_identifier)
        .expect("malicious identifier remains a single quoted identifier");
    assert_eq!(injection_identifier.total_rows, 0);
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
