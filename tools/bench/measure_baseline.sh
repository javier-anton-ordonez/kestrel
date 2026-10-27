#!/bin/bash
# KES-21 baseline measurement script
# Records hardware, engine info, and measures connection/schema/first page times

set -e

OUTPUT_DIR="${OUTPUT_DIR:-/tmp/kestrel_bench_results}"
TIMESTAMP=$(date +%Y%m%d_%H%M%S)
REPORT="$OUTPUT_DIR/kes21_baseline_$TIMESTAMP.md"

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

echo "## Test Database" >> "$REPORT"
DB="${SQLITE_DB:-/tmp/kestrel_bench_1m.sqlite}"
if [ -f "$DB" ]; then
    echo "- File: $DB" >> "$REPORT"
    echo "- Size: $(du -h "$DB" | cut -f1)" >> "$REPORT"
    echo "- Rows: $(sqlite3 "$DB" "SELECT COUNT(*) FROM bench_items;" 2>&1 || echo 'N/A')" >> "$REPORT"
    echo "- Indexes:" >> "$REPORT"
    sqlite3 "$DB" ".indexes bench_items" | sed 's/^/  - /' >> "$REPORT"
else
    echo "- File: $DB (NOT FOUND - run gen_sqlite_1m.sh first)" >> "$REPORT"
fi
echo "" >> "$REPORT"

echo "## Measurement Notes" >> "$REPORT"
echo "Measurements to be recorded manually or via instrumentation:" >> "$REPORT"
echo "- Time to connection (open connector)" >> "$REPORT"
echo "- Time to schema/introspection" >> "$REPORT" 
echo "- Time to first page visible (get_table_page for first page)" >> "$REPORT"
echo "- p50/p95 across multiple runs" >> "$REPORT"
echo "- CPU/Memory during load" >> "$REPORT"
echo "" >> "$REPORT"

echo "Report written to: $REPORT"
cat "$REPORT"
