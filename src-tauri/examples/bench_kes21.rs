//! KES-21 end-to-end benchmark for the SQLite connector.
//!
//! Runs four scenarios against a SQLite file of at least one million rows —
//! connection open, schema introspection, first page (1000 rows) and first
//! page sorted by an indexed column — `--runs` times each (default 30) after
//! `--warmup` untimed rounds (default 1; `--warmup 0` in a fresh process
//! measures the cold-ish phase). Wall time is measured per operation and the
//! report shows nearest-rank percentiles over the ascending-sorted samples
//! (index `ceil(q*n)-1`), plus min/max/mean. Each scenario loop also records
//! process CPU time (`CLOCK_PROCESS_CPUTIME_ID`) and RSS/peak RSS read from
//! `/proc/self/status` (`VmRSS`/`VmHWM`), so CPU % is CPU time divided by the
//! loop's wall time. Dataset facts (row/column count) are fetched after the
//! measurement so they never pollute the samples.
//!
//! ```text
//! cargo run --example bench_kes21 -- [--runs N] [--warmup N] [--db PATH]
//! ```

use kestrel_lib::config::{ConnectionEntry, EngineKind};
use kestrel_lib::db::schema::load_schema;
use kestrel_lib::db::{TablePageRequest, TableSort, connect};
use std::time::{Duration, Instant};

const DEFAULT_DB: &str = "/home/javier/Documentos/bench_1m.db";
const DEFAULT_RUNS: usize = 30;
const DEFAULT_WARMUP: usize = 1;
const TABLE: &str = "bench_users";
const SORT_COLUMN: &str = "email";
const PAGE_LIMIT: u32 = 1000;

struct Options {
    db: String,
    runs: usize,
    warmup: usize,
}

fn parse_args() -> Result<Options, String> {
    let mut options = Options {
        db: DEFAULT_DB.to_string(),
        runs: DEFAULT_RUNS,
        warmup: DEFAULT_WARMUP,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--runs" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--runs needs a value".to_string())?;
                options.runs = value
                    .parse()
                    .map_err(|_| format!("--runs needs a positive integer, got {value}"))?;
            }
            "--warmup" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--warmup needs a value".to_string())?;
                options.warmup = value
                    .parse()
                    .map_err(|_| format!("--warmup needs a non-negative integer, got {value}"))?;
            }
            "--db" => {
                let value = args.next().ok_or_else(|| "--db needs a path".to_string())?;
                options.db = value;
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    if options.runs == 0 {
        return Err("--runs must be at least 1".to_string());
    }
    Ok(options)
}

struct Usage {
    cpu: Duration,
    rss_kb: u64,
    peak_kb: u64,
}

fn process_cpu_time() -> Duration {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    let rc = unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut ts) };
    if rc != 0 {
        return Duration::ZERO;
    }
    Duration::new(ts.tv_sec as u64, ts.tv_nsec as u32)
}

fn status_kb(field: &str) -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            status
                .lines()
                .find(|line| line.starts_with(field))
                .and_then(|line| {
                    line.split_whitespace()
                        .nth(1)
                        .and_then(|value| value.parse().ok())
                })
        })
        .unwrap_or(0)
}

fn current_usage() -> Usage {
    Usage {
        cpu: process_cpu_time(),
        rss_kb: status_kb("VmRSS"),
        peak_kb: status_kb("VmHWM"),
    }
}

struct Scenario {
    name: &'static str,
    samples: Vec<Duration>,
    loop_wall: Duration,
    cpu: Duration,
    rss_kb: u64,
    peak_kb: u64,
}

fn measure<F>(name: &'static str, runs: usize, mut timed_operation: F) -> Scenario
where
    F: FnMut() -> Duration,
{
    let before = current_usage();
    let loop_started = Instant::now();
    let mut samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        samples.push(timed_operation());
    }
    let loop_wall = loop_started.elapsed();
    let after = current_usage();
    Scenario {
        name,
        samples,
        loop_wall,
        cpu: after.cpu.saturating_sub(before.cpu),
        rss_kb: after.rss_kb,
        peak_kb: after.peak_kb,
    }
}

fn percentile(sorted: &[Duration], quantile: f64) -> Duration {
    let rank = (quantile * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

fn format_duration(sample: Duration) -> String {
    let micros = sample.as_secs_f64() * 1_000_000.0;
    if micros < 1_000.0 {
        format!("{micros:.1}µs")
    } else if micros < 1_000_000.0 {
        format!("{:.2}ms", micros / 1_000.0)
    } else {
        format!("{:.3}s", micros / 1_000_000.0)
    }
}

fn page_request(sort: Option<TableSort>) -> TablePageRequest {
    TablePageRequest {
        table: TABLE.to_string(),
        offset: 0,
        limit: PAGE_LIMIT,
        sort,
        filters: vec![],
    }
}

fn print_report(scenarios: &[Scenario]) {
    println!(
        "\n--- MEASUREMENTS ({} runs each) ---",
        scenarios[0].samples.len()
    );
    println!(
        "{:<22} {:>10} {:>10} {:>10} {:>10} {:>10} {:>8} {:>7} {:>8} {:>9}",
        "scenario", "min", "p50", "p95", "max", "mean", "cpu_s", "cpu%", "rss_kb", "peak_kb"
    );
    for scenario in scenarios {
        let mut sorted = scenario.samples.clone();
        sorted.sort();
        let total: Duration = scenario.samples.iter().sum();
        let mean = total / scenario.samples.len() as u32;
        let cpu_seconds = scenario.cpu.as_secs_f64();
        let cpu_percent = cpu_seconds / scenario.loop_wall.as_secs_f64() * 100.0;
        println!(
            "{:<22} {:>10} {:>10} {:>10} {:>10} {:>10} {:>8.4} {:>6.1}% {:>8} {:>9}",
            scenario.name,
            format_duration(sorted[0]),
            format_duration(percentile(&sorted, 0.50)),
            format_duration(percentile(&sorted, 0.95)),
            format_duration(sorted[sorted.len() - 1]),
            format_duration(mean),
            cpu_seconds,
            cpu_percent,
            scenario.rss_kb,
            scenario.peak_kb
        );
    }
}

fn main() {
    let options = match parse_args() {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            eprintln!(
                "usage: cargo run --example bench_kes21 -- [--runs N] [--warmup N] [--db PATH]"
            );
            std::process::exit(2);
        }
    };

    let entry = ConnectionEntry {
        id: "bench".to_string(),
        name: "bench".to_string(),
        engine: EngineKind::Sqlite,
        host: String::new(),
        port: None,
        username: None,
        password: None,
        password_stored: false,
        database: Some(options.db.clone()),
        path: Some(options.db.clone()),
    };

    for _ in 0..options.warmup {
        let db_config = entry.to_db_config().expect("bench db config");
        let mut warm_connection = connect(db_config).expect("warm-up connect");
        let _ = load_schema(&entry).expect("warm-up schema");
        let _ = warm_connection
            .table_page(&page_request(None))
            .expect("warm-up page");
    }
    let db_bytes = std::fs::metadata(&options.db)
        .map(|meta| meta.len())
        .unwrap_or(0);

    println!("=== KES-21 BENCHMARK (SQLite) ===");
    println!("db: {} ({} bytes)", options.db, db_bytes);
    println!("table: {TABLE}, page limit: {PAGE_LIMIT}");
    println!(
        "runs per scenario: {}, warm-up rounds: {}",
        options.runs, options.warmup
    );
    println!("percentile method: nearest-rank over ascending samples, index ceil(q*n)-1");

    let connect_scenario = measure("connect", options.runs, || {
        let config = entry.to_db_config().expect("db config");
        let started = Instant::now();
        let _ = connect(config).expect("connect");
        started.elapsed()
    });

    let schema_scenario = measure("schema", options.runs, || {
        let started = Instant::now();
        let _ = load_schema(&entry).expect("schema");
        started.elapsed()
    });

    let first_page_scenario = measure("first_page", options.runs, || {
        let config = entry.to_db_config().expect("db config");
        let mut connector = connect(config).expect("connect");
        let started = Instant::now();
        let _ = connector
            .table_page(&page_request(None))
            .expect("first page");
        started.elapsed()
    });

    let sorted_page_scenario = measure("first_page_sorted_idx", options.runs, || {
        let config = entry.to_db_config().expect("db config");
        let mut connector = connect(config).expect("connect");
        let started = Instant::now();
        let _ = connector
            .table_page(&page_request(Some(TableSort {
                column: SORT_COLUMN.to_string(),
                ascending: true,
            })))
            .expect("sorted first page");
        started.elapsed()
    });

    let facts_config = entry.to_db_config().expect("bench db config");
    let mut facts_connection = connect(facts_config).expect("dataset facts connect");
    let facts_page = facts_connection
        .table_page(&page_request(None))
        .expect("dataset facts page");
    println!(
        "\ndataset: {TABLE} — {} rows, {} columns, {db_bytes} bytes",
        facts_page.total_rows,
        facts_page.columns.len()
    );

    print_report(&[
        connect_scenario,
        schema_scenario,
        first_page_scenario,
        sorted_page_scenario,
    ]);
}
