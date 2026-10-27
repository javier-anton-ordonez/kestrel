BEGIN TRANSACTION;
CREATE TABLE bench_users (
  id INTEGER PRIMARY KEY,
  email TEXT NOT NULL,
  first_name TEXT NOT NULL,
  last_name TEXT NOT NULL,
  age INTEGER,
  created_at TEXT NOT NULL
);
WITH RECURSIVE cnt(x) AS (
  SELECT 1 UNION ALL SELECT x+1 FROM cnt WHERE x < 1000000
)
INSERT INTO bench_users (email, first_name, last_name, age, created_at)
SELECT 
  'user' || x || '@example.com',
  'First' || (x % 1000),
  'Last' || (x % 2000),
  (x % 80) + 18,
  datetime('now', '-' || (x % 365) || ' days')
FROM cnt;
CREATE INDEX idx_bench_users_email ON bench_users(email);
CREATE INDEX idx_bench_users_age ON bench_users(age);
COMMIT;
ANALYZE;
