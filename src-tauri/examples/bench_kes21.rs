use kestrel_lib::config::{ConnectionEntry, EngineKind};
use kestrel_lib::db::schema::load_schema;
use kestrel_lib::db::{TablePageRequest, connect};
use std::time::Instant;

fn main() {
    let path = "/home/javier/Documentos/bench_1m.db";
    println!("=== KES-21 BENCHMARK (SQLite 1M rows) ===");
    println!("DB: {}", path);

    let entry = ConnectionEntry {
        id: "bench".to_string(),
        name: "bench".to_string(),
        engine: EngineKind::Sqlite,
        host: String::new(),
        port: None,
        username: None,
        password: None,
        database: Some(path.to_string()),
        path: Some(path.to_string()),
    };

    // Warm up
    let _ = load_schema(&entry);
    let db_config = entry.to_db_config().unwrap();
    let mut c = connect(db_config.clone()).unwrap();
    let _ = c.table_page(&TablePageRequest {
        table: "bench_users".to_string(),
        offset: 0,
        limit: 1000,
        sort: None,
        filters: vec![],
    });

    println!("\n--- MEASUREMENTS ---");

    // Measure connection
    for i in 0..3 {
        let t0 = Instant::now();
        let db_config2 = entry.to_db_config().unwrap();
        let _c = connect(db_config2).unwrap();
        println!("connect[{}]: {:?}", i, t0.elapsed());
    }

    // Measure schema load
    for i in 0..3 {
        let t0 = Instant::now();
        let tree = load_schema(&entry).unwrap();
        println!(
            "schema[{}]: {:?} ({} objects, {} cols)",
            i,
            t0.elapsed(),
            tree.objects.len(),
            tree.objects.first().map(|o| o.columns.len()).unwrap_or(0)
        );
    }

    // Measure first page
    for i in 0..3 {
        let db_config2 = entry.to_db_config().unwrap();
        let mut c2 = connect(db_config2).unwrap();
        let t0 = Instant::now();
        let page = c2
            .table_page(&TablePageRequest {
                table: "bench_users".to_string(),
                offset: 0,
                limit: 1000,
                sort: None,
                filters: vec![],
            })
            .unwrap();
        println!(
            "first_page[{}]: {:?} ({} rows, {} cols, total={})",
            i,
            t0.elapsed(),
            page.rows.len(),
            page.columns.len(),
            page.total_rows
        );
    }

    // Measure with sort by indexed column
    for i in 0..3 {
        let db_config2 = entry.to_db_config().unwrap();
        let mut c2 = connect(db_config2).unwrap();
        let t0 = Instant::now();
        let page = c2
            .table_page(&TablePageRequest {
                table: "bench_users".to_string(),
                offset: 0,
                limit: 1000,
                sort: Some(kestrel_lib::db::TableSort {
                    column: "email".to_string(),
                    ascending: true,
                }),
                filters: vec![],
            })
            .unwrap();
        println!(
            "first_page_sorted_idx[{}]: {:?} ({} rows, total={})",
            i,
            t0.elapsed(),
            page.rows.len(),
            page.total_rows
        );
    }
}
