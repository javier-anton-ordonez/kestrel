# KES-21 Performance Baseline and Audit

> **Historical record from a different machine.** Measured 2026-10-26 on an
> AMD Ryzen 7 5800X (32 GiB, kernel 6.16.8-arch1-1, rustc 1.90) against the
> `bench_items` dataset — neither the machine nor the dataset of the canonical
> KES-21 run (2026-12-03, `bench_users`, p50/p95/CPU/RSS), which lives in
> `docs/benchmarks/kes-21-performance.md`. Kept as the record of the
> pre-optimization audit; its numbers are not comparable with that canonical
> table and do not belong to it.

## Environment
- Date: 2026-10-26T10:59:00+02:00
- OS: Linux 6.16.8-arch1-1 x86_64
- CPU: AMD Ryzen 7 5800X 8-Core Processor
- Cores: 16
- Memory: 32Gi
- Rustc: rustc 1.90.0 (1159e78c4 2025-09-14)
- Cargo: cargo 1.90.0 (840b83a10 2025-07-30)
- Node: v22.20.0
- SQLite (system): 3.50.4 2025-07-30

## Test Data
- SQLite 1M rows DB: /tmp/kestrel_bench_1m.sqlite
- Size: 169M
- Rows: 1000000
- Schema: bench_items (id PK, uuid, name, email, status, score, created_at, category_id) with indexes on status, category_id, created_at and partial unique index on email

## Baseline Measurements (Rust API level)

### SQLite (direct connector API)
| Metric | Time (ms) | Notes |
|--------|-----------|-------|
| Connection open | ~0 | rusqlite bundled, local file |
| Schema introspection (get_schema) | ~0 | Single table schema - very fast |
| First page load (get_table_page offset=0, limit=500, no sort/filters) | ~5-9 ms (p50 ~5-6) | COUNT(*) + SELECT with LIMIT 0 for metadata + SELECT with LIMIT/OFFSET |
| First page with sort by id (indexed PK) | ~8 ms | ORDER BY adds tie-breakers via shared order clause |
| First page filtered by indexed column (status='active') | ~73 ms | COUNT(*) with WHERE on indexed column still takes time on 1M rows |
| First page filtered + sorted | ~63 ms | Similar cost |

### MySQL/MariaDB
TBD - requires live containers (per ADR-002 §4). Not available in current environment.

### Redis
TBD - requires live containers (per ADR-002 §4). Not available in current environment.

## Observations
- Opening connection and schema introspection are fast for simple schemas
- Unfiltered first page load is reasonably fast (~5-9ms)
- Filtering on an indexed column with COUNT(*) still takes ~70ms on 1M row table - this is the main cost
- The code does COUNT(*) on every page load even for unfiltered queries in the general case
- spawn_blocking is used correctly in Tauri commands (get_schema, get_table_page)
- Grid is virtualized on frontend (DataGrid mounts only viewport + overscan)
- Table pages are bounded to MAX_TABLE_PAGE_SIZE (1000) in validation

## Bottlenecks Identified (pre-optimization)
1. **COUNT(*) performance on large filtered tables** - doing a full count scan even with indexes can be expensive; for 250k rows matching filter took ~70ms
2. **Schema introspection does N+1 queries per object** - in SQLite, for each table it does separate PRAGMA calls for pk/columns/fk/indexes; also can do extra work
3. **Multiple introspection calls in table_page** - grid.rs/sqlite.rs does introspect_columns for filters, then SELECT * LIMIT 0 to get columns, then introspects PK and indexes separately
4. **No connection pooling/caching** - each Tauri command opens a new connection via load_table_page/load_schema

## Detailed Measurements

### Cold start (new process each time)
| Run | Connection (ms) | Schema (ms) | First page (ms) |
|-----|-----------------|-------------|-----------------|
| 1   | 0               | 0           | 7               |
| 2   | 0               | 0           | 6               |
| 3   | 0               | 0           | 5               |
| 4   | 0               | 0           | 5               |
| 5   | 0               | 0           | 5               |

**p50 (first page): ~5ms, range: 5-7ms**

### Filtered query performance
| Query type | Time (ms) | Total rows |
|------------|-----------|------------|
| Filter on indexed column (status='active'), no sort | ~73 | 250000 |
| Filter on indexed column + sort by id | ~63 | 250000 |
| Sort by indexed PK only (no filter) | ~8 | 1000000 |
| Sort by non-indexed column (category_id has index but not covering in same way?) | ~12 | 1000000 |

## Top 3 Bottlenecks (with quantified data)

### 1. COUNT(*) for filtered queries on large result sets
- **Impact:** ~70ms for filtering 250k/1M rows even with covering index
- **Cause:** In both SQLite and MySQL, `COUNT(*)` with WHERE clause does an index scan to count matching rows. While faster than full table scan, it's still expensive on large tables.
- **Evidence:** `EXPLAIN QUERY PLAN` shows "SEARCH USING COVERING INDEX idx_bench_items_status" for the count - it's doing work to enumerate/count all matches.
- **Potential optimization:** For some cases we could estimate or cache counts, but correctness is critical. Or use SQL_CALC_FOUND_ROWS in MySQL? Or note that the requirement says "no materializar tabla completa" - COUNT(*) is necessary for pagination UI. Could be optimized with different strategies, but need to be careful.

### 2. Multiple introspection queries per table_page request
- **Impact:** Adds overhead per request (especially on slow connections)
- **Cause:** In `sqlite.rs::table_page()`:
  1. Line ~151: calls `introspect_columns()` for filter validation
  2. Line ~176-178: does `SELECT * FROM table LIMIT 0` to get column names via `execute_page_query()`
  3. Line ~178: calls `introspect_primary_key()`
  4. Line ~179-185: calls `introspect_indexes()`
- Similar pattern in MySQL. Also schema introspection does separate PRAGMA/information_schema queries per object.
- **Potential optimization:** Cache schema metadata, combine introspection queries, or reuse information. (SQLite schema introspection: unified PRAGMA table_info + per-connection cache added in this branch)

### 3. Opening new database connections for every request
- **Impact:** Connection setup overhead, especially for remote DBs (MySQL) and repeated operations
- **Cause:** Every Tauri command (get_schema, get_table_page, etc.) opens a fresh connection via `db_connect()` -> creates new connector instance. No connection pooling.
- **Evidence:** `load_schema` and `load_table_page` both do `db_connect(db_config)` each time.
- **Potential optimization:** Implement connection pooling/caching in the backend. But need to be thread-safe and handle connection lifecycle properly. Also Tauri commands run in async context with spawn_blocking for sync work.

## Recommendations
All three bottlenecks are real but require careful implementation to avoid breaking changes. COUNT(*) optimization is tricky without sacrificing correctness. Connection pooling could help a lot for interactive use but adds complexity. Schema introspection caching could help.
