# KES-21 Performance Benchmark

Reproducible benchmark tooling for the KES-21 performance audit. The recorded
results and the full method (percentiles, CPU, memory) live in
`docs/benchmarks/kes-21-performance.md`.

## Prerequisites
- Rust toolchain (cargo)
- SQLite CLI (`sqlite3`) — required to generate and inspect the dataset
- MySQL/MariaDB and Redis only if you extend the bench to those engines (the
  original audit had no live containers; that limitation is documented)
- Node.js is not needed for this benchmark (it belongs to the frontend gates)

## Datasets
- **Canonical — `bench_users`, 1,000,000 rows**: `scripts/bench_gen_sqlite_1m.sql`
  (6 columns, indexes on `email` and `age`, `ANALYZE` run; ~112 MB). This is
  what `bench_kes21` queries — it is hardwired to `bench_users`.
- **Alternative — `bench_items`, 1,000,000 rows**: `tools/bench/gen_sqlite_1m.sh
  [path]` (8 columns, four indexes, ~169 MB). It backs the historical baseline
  in `docs/perf/kes21-baseline.md` (different machine, 2026-10-26);
  `bench_kes21` does **not** run against it.

Neither database belongs in git: `target/` is gitignored and `/tmp` lives
outside the repository.

## Quick Start
```bash
# Full report: environment + dataset + p50/p95/CPU/RSS table.
# Overrides: RUNS=30 WARMUP=1 SQLITE_DB=/path/to/db OUTPUT_DIR=/path
./tools/bench/measure_baseline.sh

# Generate the canonical DB yourself (the script skips this when it exists)
sqlite3 target/bench_1m.sqlite < scripts/bench_gen_sqlite_1m.sql

# Or run the benchmark directly
cargo run --example bench_kes21 -- --runs 30 --warmup 1 --db target/bench_1m.sqlite
```

## Reading the output
- One row per scenario (`connect`, `schema`, `first_page`,
  `first_page_sorted_idx`) with `min p50 p95 max mean cpu_s cpu% rss_kb
  peak_kb`.
- **Percentile method**: nearest-rank over the ascending-sorted samples, index
  `ceil(q*n)-1` (with n=30: p50 is sample 15, p95 is sample 29).
- **Warm vs cold-ish**: `--warmup 1` (default) measures after one untimed
  warm-up round in the same process — the canonical mode. `--warmup 0` in a
  fresh process skips the warm-up, so sample 1 of each scenario is the
  coldest one.
- **cpu_s** is the process CPU time of the scenario loop
  (`CLOCK_PROCESS_CPUTIME_ID`); **cpu%** divides it by the loop's wall time.
  **rss_kb**/**peak_kb** are `VmRSS`/`VmHWM` from `/proc/self/status`.

## Hardware/Environment Recording
Before running benchmarks, record:
- CPU model and cores
- RAM
- Disk type (SSD/HDD)
- OS/kernel
- Rustc/cargo versions
- SQLite version (via rusqlite bundled)

`measure_baseline.sh` writes all of these into its report automatically.

## Reference
Step-by-step reproduction of the recorded percentiles:
`docs/benchmarks/kes-21-performance.md` § *Procedimiento*.
