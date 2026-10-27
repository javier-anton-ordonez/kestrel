#!/bin/bash
# Generate SQLite database with 1,000,000 rows for KES-21 benchmarking
# Reproducible schema with indexes for realistic performance testing

set -e

DB_FILE="${1:-/tmp/kestrel_bench_1m.sqlite}"
echo "Generating $DB_FILE with 1M rows..."

sqlite3 "$DB_FILE" << 'SQL'
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA cache_size = -64000;
PRAGMA temp_store = MEMORY;

CREATE TABLE bench_items (
    id INTEGER PRIMARY KEY,
    uuid TEXT NOT NULL,
    name TEXT NOT NULL,
    email TEXT,
    status TEXT NOT NULL DEFAULT 'active',
    score REAL,
    created_at TEXT NOT NULL,
    category_id INTEGER
);

CREATE INDEX idx_bench_items_status ON bench_items(status);
CREATE INDEX idx_bench_items_category ON bench_items(category_id);
CREATE INDEX idx_bench_items_created ON bench_items(created_at);
CREATE UNIQUE INDEX idx_bench_items_email ON bench_items(email) WHERE email IS NOT NULL;

WITH RECURSIVE cnt(x) AS (
  SELECT 1
  UNION ALL
  SELECT x+1 FROM cnt WHERE x < 1000000
)
INSERT INTO bench_items (id, uuid, name, email, status, score, created_at, category_id)
SELECT 
    x,
    lower(hex(randomblob(16))),
    'Item ' || x,
    CASE WHEN x % 3 = 0 THEN 'user' || x || '@example.com' ELSE NULL END,
    CASE x % 4 
        WHEN 0 THEN 'active'
        WHEN 1 THEN 'pending' 
        WHEN 2 THEN 'inactive'
        ELSE 'archived'
    END,
    (random() % 10000) / 100.0,
    datetime('2020-01-01', '+' || (x % 2000) || ' days'),
    (x % 100) + 1
FROM cnt;
SQL

echo "Done. Database size: $(du -h "$DB_FILE" | cut -f1)"
echo "Row count: $(sqlite3 "$DB_FILE" "SELECT COUNT(*) FROM bench_items;")"
