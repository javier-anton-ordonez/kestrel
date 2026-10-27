# KES-21 Performance Benchmark

This directory contains reproducible benchmark scripts for KES-21 performance audit.

## Prerequisites
- Rust toolchain (cargo) 
- SQLite CLI (`sqlite3`) optional
- Node.js for frontend (if needed)
- Access to MySQL/MariaDB and Redis if testing those engines

## Quick Start
```bash
# Generate SQLite 1M rows database
./tools/bench/gen_sqlite_1m.sh

# Run baseline measurements (requires built binary or uses cargo test/integration)
./tools/bench/measure_baseline.sh
```

## Hardware/Environment Recording
Before running benchmarks, record:
- CPU model and cores
- RAM
- Disk type (SSD/HDD)
- OS/kernel
- Rustc/cargo versions
- SQLite version (via rusqlite bundled)
