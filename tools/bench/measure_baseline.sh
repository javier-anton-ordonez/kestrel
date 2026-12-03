#!/bin/bash
# KES-21 baseline report: environment, dataset and bench_kes21 percentiles.
set -e

REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUTPUT_DIR="${OUTPUT_DIR:-/tmp/kestrel_bench_results}"
TIMESTAMP=$(date +%Y%m%d_%H%M%S)
REPORT="$OUTPUT_DIR/kes21_baseline_$TIMESTAMP.md"
RUNS="${RUNS:-30}"
WARMUP="${WARMUP:-1}"
SQLITE_DB="${SQLITE_DB:-$REPO_ROOT/target/bench_1m.sqlite}"

mkdir -p "$OUTPUT_DIR"

echo "# KES-21 Baseline Performance Report" > "$REPORT"
echo "Date: $(date -Iseconds)" >> "$REPORT"
echo "" >> "$REPORT"

echo "## Environment" >> "$REPORT"
echo "- Hostname: $(hostname)" >> "$REPORT"
echo "- OS: $(uname -a)" >> "$REPORT"
echo "- CPU: $(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2 | xargs)" >> "$REPORT"
echo "- Cores: $(nproc)" >> "$REPORT"
echo "- Memory: $(free -h | grep Mem | awk '{print $2}')" >> "$REPORT"
echo "- Rustc: $(rustc --version 2>&1 || echo 'N/A')" >> "$REPORT"
echo "- Cargo: $(cargo --version 2>&1 || echo 'N/A')" >> "$REPORT"
echo "- Node: $(node --version 2>&1 || echo 'N/A')" >> "$REPORT"
echo "- SQLite (system): $(sqlite3 --version 2>&1 | head -1 || echo 'N/A')" >> "$REPORT"
echo "" >> "$REPORT"

if [ ! -f "$SQLITE_DB" ]; then
    echo "Generating $SQLITE_DB with 1M rows..."
    sqlite3 "$SQLITE_DB" < "$REPO_ROOT/scripts/bench_gen_sqlite_1m.sql"
fi

echo "## Test Database" >> "$REPORT"
echo "- File: $SQLITE_DB" >> "$REPORT"
echo "- Size: $(du -h "$SQLITE_DB" | cut -f1)" >> "$REPORT"
if [ "$(sqlite3 "$SQLITE_DB" "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='bench_users';" 2>/dev/null)" = "1" ]; then
    echo "- Rows: $(sqlite3 "$SQLITE_DB" "SELECT COUNT(*) FROM bench_users;")" >> "$REPORT"
    echo "- Indexes:" >> "$REPORT"
    sqlite3 "$SQLITE_DB" ".indexes bench_users" | sed 's/^/  - /' >> "$REPORT"
else
    echo "ERROR: $SQLITE_DB has no bench_users table." >&2
    echo "Generate it with: sqlite3 $SQLITE_DB < scripts/bench_gen_sqlite_1m.sql" >&2
    exit 1
fi
echo "" >> "$REPORT"

echo "## Benchmark (bench_kes21: $RUNS runs per scenario, $WARMUP warm-up round(s))" >> "$REPORT"
echo "Percentiles: nearest-rank over ascending samples (index ceil(q*n)-1)." >> "$REPORT"
echo "CPU%: process CPU time of the scenario loop divided by its wall time." >> "$REPORT"
echo "" >> "$REPORT"

(cd "$REPO_ROOT" && TMPDIR="$REPO_ROOT/target/tmp" cargo run --example bench_kes21 -- --runs "$RUNS" --warmup "$WARMUP" --db "$SQLITE_DB") >> "$REPORT" 2>&1

echo "" >> "$REPORT"
echo "Method, both phases and historical context: docs/benchmarks/kes-21-performance.md" >> "$REPORT"

echo "Report written to: $REPORT"
cat "$REPORT"
