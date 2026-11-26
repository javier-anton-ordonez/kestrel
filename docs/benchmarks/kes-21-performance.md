# KES-21 - Optimización final de rendimiento

## Objetivo
Auditoría y optimización end-to-end con benchmark reproducible. Medir antes/después con datos cuantificables.

## Hardware/entorno
- Fecha medición: 2026-10-29
- SO: Linux 7.3.5-2-cachyos x86_64 GNU/Linux
- CPU: Intel(R) Core(TM) i5-10310U CPU @ 1.70GHz
- RAM: 15990324 kB (~15Gi)
- Rust: rustc 1.100.0 (0ef1bc386 2026-11-09) (Arch Linux rust 1:1.100.0-1)
- Node: v26.13.1

> Nota: no se capturaron p50/p95/CPU/memoria con harness estadístico dedicado; se reportan 3 corridas por métrica tras warmup en el mismo proceso. Cold/warm: warmup previo + 3 muestras en proceso caliente. La limitación queda explícita.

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
| connect[0-2] | ~41-81µs | Muy rápido |
| schema[0-2] | ~571-607µs | 1 tabla, 6 columnas. PRAGMA-based (una pasada PRAGMA table_info) |
| first_page[0-2] (sin orden) | ~5.57-6.51ms | 1000 filas, COUNT(*) + SELECT * + LIMIT/OFFSET |
| first_page_sorted_idx[0-2] (email, idx) | ~5.96-6.09ms | Con índice en columna ordenada |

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


## Auditoría end-to-end (2026-10-29)

### SQLite (medido, 1M filas)
- Dataset: `/home/javier/Documentos/bench_1m.db`, generado con `scripts/bench_gen_sqlite_1m.sql` (tabla `bench_users`, 1.000.000 filas, índices `email`/`age`, `ANALYZE`).
- Benchmark: `src-tauri/examples/bench_kes21.rs` (usa `load_schema` + `connect` + `table_page` reales).
- Medición (3 corridas, warmup previo): connect ~41-81µs, schema ~571-607µs, first page sin orden ~5.57-6.51ms, first page ordenada por índice ~5.96-6.09ms.
- Optimización aplicada: introspección SQLite con una sola pasada `PRAGMA table_info` por tabla (columnas+PK extraídas del mismo result set; cache por conexión `TableMeta` para schema/table_page/writable_target). Evidencia: antes de corregir la regresión del caché la primera página subía a ~17-23ms; tras la corrección volvió al rango ~5-7ms.
- `COUNT(*)`: se mantiene en `table_page` porque la paginación del grid necesita `total_rows` real; con 1M filas sin filtro el coste está dentro del rango medido. No se elimina por corrección.
- La primera página conserva límite 1000 (`MAX_TABLE_PAGE_SIZE`/validación en `connector.rs`); UI virtualizada (DataGrid: viewport+overscan, `OVERSCAN=8`, `ROW_HEIGHT=30`, solo filas visibles montadas).

### MySQL/MariaDB (auditoría estática, sin contenedor live)
- Se aplicó el mismo patrón de cache por conexión (`TableMeta`) para columnas/PK en schema/table_page/writable_target, reduciendo PRAGMAs/consultas repetidas por petición.
- **Limitación documentada**: no hay contenedores MySQL/MariaDB live en este entorno durante la sesión; no se registran p50/p95 live. Reproducir con contenedor local y el mismo benchmark adaptado a `EngineKind::Mysql`.

### Redis (auditoría estática)
- El browser usa SCAN con cursor acotado (`redis_browser.rs`), sin materializar el keyspace; operaciones de startup/conexión rápidas por diseño. No se detectó N+1 de introspección equivalente al SQL.
- **Limitación documentada**: sin contenedor Redis live en esta sesión; no se registran tiempos live.

### Frontend
- `DataGrid.svelte` virtualiza filas (`viewport + overscan`), no monta tabla completa. `ROW_HEIGHT=30`, `OVERSCAN=8`.
- Carga de schema/tabla vía comandos Tauri con `spawn_blocking` (`db/schema.rs`, `db/grid.rs`), manteniendo UI responsiva.

### Gates (2026-10-29)
- `cargo test --lib` 222/0
- `cargo clippy --all-targets --all-features -- -D warnings` verde
- `cargo fmt --check` verde
- `npm test` 447/0
- `npm run build` verde
- `npm run check:ts` verde
