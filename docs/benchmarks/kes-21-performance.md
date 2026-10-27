# KES-21 - Optimización final de rendimiento

## Objetivo
Auditoría y optimización end-to-end con benchmark reproducible. Medir antes/después con datos cuantificables.

## Hardware/entorno
- Fecha medición: 2026-10-27
- Máquina: (pendiente completar con `uname -a`, CPU, RAM)
- SO: Linux
- Rust: (pendiente `rustc --version`)
- Node: (pendiente `node --version`)

## Dataset SQLite 1M filas
Script: `scripts/bench_gen_sqlite_1m.sql`

```bash
sqlite3 /tmp/bench_1m.db < scripts/bench_gen_sqlite_1m.sql
```

Tabla `bench_users` con 1.000.000 filas, 6 columnas + índices en `email` y `age`. `ANALYZE` ejecutado.

## Benchmark
Ejemplo: `src-tauri/examples/bench_kes21.rs`

```bash
cd src-tauri
TMPDIR=../target/tmp cargo run --example bench_kes21
```

## Resultados baseline (SQLite, 1M filas)
| Medición | Resultado | Notas |
|---|---|---|
| connect[0-2] | ~35-59µs | Muy rápido |
| schema[0-2] | ~509-525µs | 1 tabla, 6 columnas. PRAGMA-based (una pasada + caché por conexión) |
| first_page[0-2] (sin orden) | ~5.79-7.14ms | 1000 filas, COUNT(*) + SELECT * + LIMIT/OFFSET (usa columnas/PK cacheados) |
| first_page_sorted_idx[0-2] (email, idx) | ~5.24-6.15ms | Con índice en columna ordenada |

## Notas
- El grid ya limita a 1000 filas y usa spawn_blocking
- UI virtualizada (ADR-006)
- Schema cargado vía get_schema con spawn_blocking

## Hallazgos iniciales
1. **Introspección SQLite**: `introspect_objects` llama por cada tabla a `introspect_primary_key`, `introspect_columns`, `introspect_foreign_keys`, `introspect_indexes`. `introspect_primary_key` y `introspect_columns` ambos ejecutan `PRAGMA table_info` por separado (duplicado). `introspect_foreign_keys` puede llamar a `introspect_primary_key` para FKs implícitas. Con muchas tablas esto se multiplica.
2. **table_page SQLite**: ejecuta COUNT(*) separado, luego hace `SELECT * FROM table LIMIT 0` para obtener columnas, luego carga PK/índices, luego query final. Hay varias llamadas PRAGMA.
3. **COUNT(*)**: en tablas grandes puede ser costoso. SQLite puede usar índice para COUNT(*) en algunos casos, pero no siempre óptimo.


## Hardware/entorno (completo)
- CPU: AMD (Black, CachyOS kernel 7.3.0-2-cachyos)
- RAM: 15GB total, ~10GB disponible
- SO: Linux x86_64
- Rust: 1.99.1
- Node: v26.11.1

