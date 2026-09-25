//! KES-5 data-grid integration tests on SQLite.
//!
//! These exercise the public connector method used by the Tauri command. The
//! 100,005-row fixture proves that a table page reports the full count while
//! returning only the requested rows, and covers sorting, filtering,
//! pagination, last-page clamping and identifier quoting without a live server.

use std::path::{Path, PathBuf};

use kestrel_lib::db::{
    ConnectionConfig, TableCell, TableFilter, TablePageRequest, TableSort, connect,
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
