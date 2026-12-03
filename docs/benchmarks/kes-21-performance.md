# KES-21 - Optimización final de rendimiento

## Objetivo
Auditoría y optimización end-to-end con benchmark reproducible. Medir antes/después con datos cuantificables.

## Hardware/entorno (bloque canónico)

Todas las mediciones de este documento que no estén rotuladas como históricas
se ejecutaron en esta máquina el **2026-12-03**:

- SO/kernel: Linux Black `7.3.5-2-cachyos` x86_64 `#1 SMP PREEMPT_DYNAMIC` (Fri 20 Nov 2026)
- CPU: Intel Core i5-10310U @ 1.70 GHz (8 hilos)
- RAM: 15 Gi (`free -h`)
- Disco: NVMe SSD WDC PC SN730, btrfs en `/home`
- Rust: rustc 1.100.0 (0ef1bc386 2026-11-09) (Arch Linux rust 1:1.100.0-1)
- Node: v26.13.1
- SQLite del bench: `rusqlite` 0.40.2 con SQLite bundled **3.53.2**
- Perfil de compilación: **dev** (`opt-level 0`), es decir `cargo run --example bench_kes21` sin `--release`. Las cifras históricas del 2026-10-29 también son de perfil dev, así que son comparables entre sí. El binario distribuido se compila con `--release` y **no está medido** aquí (limitación explícita).

Las mediciones de otra máquina — AMD Ryzen 7 5800X, 32 GiB, kernel 6.16.8,
rustc 1.90, dataset `bench_items`, 2026-10-26 — viven rotuladas como
históricas en `docs/perf/kes21-baseline.md` y **no** se mezclan con las de
este documento.

## Metodología

- Harness: `src-tauri/examples/bench_kes21.rs`, que llama a los conectores
  reales (`connect`, `load_schema`, `table_page`) — sin mocks.
- Cuatro escenarios: `connect` (config + abrir conexión), `schema`
  (introspección completa), `first_page` (1000 filas sin orden) y
  `first_page_sorted_idx` (1000 filas `ORDER BY email`, columna con índice).
  El límite de 1000 filas es el de producción (`MAX_TABLE_PAGE_SIZE`).
- `--runs N` muestrea cada escenario N veces (por defecto 30, ≥30 en todas
  las cifras de este documento) tras `--warmup` rondas sin cronometrar.
- **Percentiles: nearest-rank** sobre las muestras ordenadas de menor a
  mayor: rango `ceil(q·n)` (1-based), índice 0-based `ceil(q·n)-1`. Con
  n=30, p50 = muestra 15 y p95 = muestra 29. Se reportan también
  min/max/mean.
- **CPU**: `clock_gettime(CLOCK_PROCESS_CPUTIME_ID)` antes y después del
  bucle de cada escenario → `cpu_s`; `cpu% = cpu_s / tiempo de pared del
  bucle`. ~100 % significa un núcleo saturado (el bucle es monohilo); los
  ~105 % de `connect` salen de la granularidad de los relojes en un bucle
  de sub-milisegundo.
- **Memoria**: `VmRSS` (RSS al terminar el bucle) y `VmHWM` (pico del
  proceso) leídos de `/proc/self/status`, en kB.
- **Modo warm (canónico)**: 1 ronda de warm-up + 30 muestras en el mismo
  proceso. **Modo cold-ish**: proceso nuevo con `--warmup 0`, sin ronda de
  warm-up; la muestra 1 de cada escenario es la más fría. LIMITACIÓN: no es
  un arranque tras reinicio ni con `drop_caches`; la caché de página del
  kernel puede estar tibia por corridas anteriores.
- Cada muestra de `first_page`/`first_page_sorted_idx` abre una conexión
  nueva **sin cronometrar** (como la app: un comando Tauri = una conexión)
  y cronometra solo `table_page`, que por tanto incluye el meta-cache frío
  de esa conexión.
- Las corridas usaron `TMPDIR=target/tmp` (en este equipo `/tmp` es tmpfs,
  RAM).

## Dataset SQLite 1M filas

- Ruta de la medición canónica: `/home/javier/Documentos/bench_1m.db`
  (112.209.920 bytes, fuera del repo, nunca se commitea).
- Generado con `scripts/bench_gen_sqlite_1m.sql`: tabla `bench_users`,
  **1.000.000 filas**, 6 columnas (`id` PK, `email`, `first_name`,
  `last_name`, `age`, `created_at`), índices `idx_bench_users_email` y
  `idx_bench_users_age`, `ANALYZE` ejecutado. Verificado el 2026-12-03:
  `SELECT COUNT(*) FROM bench_users` → `1000000`.
- Dataset alternativo `bench_items` (8 columnas, 4 índices, ~169 MB):
  `tools/bench/gen_sqlite_1m.sh`. Es el del baseline histórico
  (`docs/perf/kes21-baseline.md`); `bench_kes21` no corre contra él.

## Procedimiento para reproducir los percentiles (p50/p95)

```bash
# 1) Dataset: generarlo si falta y verificarlo siempre
sqlite3 target/bench_1m.sqlite < scripts/bench_gen_sqlite_1m.sql
sqlite3 target/bench_1m.sqlite "SELECT COUNT(*) FROM bench_users;"   # → 1000000

# 2) Fase warm (canónica): 1 ronda de warm-up + 30 muestras en un proceso
TMPDIR="$PWD/target/tmp" cargo run --example bench_kes21 -- \
  --runs 30 --warmup 1 --db target/bench_1m.sqlite

# 3) Fase cold-ish: proceso nuevo sin warm-up
TMPDIR="$PWD/target/tmp" cargo run --example bench_kes21 -- \
  --runs 30 --warmup 0 --db target/bench_1m.sqlite

# 4) Leer la salida: una fila por escenario con las columnas
#    min p50 p95 max mean cpu_s cpu% rss_kb peak_kb
#    (el percentil sale calculado en el propio harness; método: nearest-rank)
```

Alternativa envolvente (informe de entorno + dataset + bench en un solo
archivo Markdown): `./tools/bench/measure_baseline.sh` — acepta `RUNS`,
`WARMUP`, `SQLITE_DB` y `OUTPUT_DIR`, genera el dataset si falta y escribe
el informe en `$OUTPUT_DIR` (por defecto `/tmp/kestrel_bench_results`).

En máquinas con poca memoria, acotar cada corrida de cargo (p. ej.
`systemd-run --user --scope -p MemoryMax=4G -p MemorySwapMax=2G …`).

## Resultados (2026-12-03, warm, 30 corridas por escenario)

Entorno y dataset del bloque canónico de arriba.

| Escenario | min | p50 | p95 | max | mean | CPU (s / %) | RSS / pico (kB) |
|---|---|---|---|---|---|---|---|
| connect | 34.7µs | **35.9µs** | **49.4µs** | 77.3µs | 38.3µs | 0.0012 / 105.0 % | 11912 / 11912 |
| schema | 462.1µs | **477.1µs** | **941.7µs** | 1.21ms | 551.9µs | 0.0165 / 99.6 % | 11912 / 11912 |
| first_page (1000 filas) | 4.69ms | **5.62ms** | **7.66ms** | 8.39ms | 5.82ms | 0.1797 / 99.3 % | 11916 / 11956 |
| first_page_sorted_idx (email) | 5.20ms | **5.59ms** | **7.84ms** | 12.62ms | 6.04ms | 0.1795 / 96.0 % | 11916 / 12000 |

### Fase cold-ish (2026-12-03, proceso nuevo, `--warmup 0`, 30 corridas)

| Escenario | min | p50 | p95 | max | mean | CPU (s / %) | RSS / pico (kB) |
|---|---|---|---|---|---|---|---|
| connect | 32.2µs | 32.7µs | 77.8µs | 201.8µs | 41.3µs | 0.0014 / 105.6 % | 8432 / 8432 |
| schema | 426.1µs | 469.7µs | 567.8µs | 621.9µs | 482.2µs | 0.0144 / 99.7 % | 9156 / 9156 |
| first_page (1000 filas) | 4.58ms | 4.98ms | 7.40ms | 7.52ms | 5.32ms | 0.1635 / 99.3 % | 11920 / 12076 |
| first_page_sorted_idx (email) | 5.13ms | 5.32ms | 6.80ms | 6.81ms | 5.57ms | 0.1715 / 99.4 % | 11920 / 12076 |

### Lectura de las cifras

- `first_page` p50 **5.62 ms** / p95 **7.66 ms** con COUNT(*) + SELECT sobre
  1M de filas; ordenar por el índice añade ruido pero no coste sistemático
  (p50 5.59 ms).
- El proceso es monohilo durante el escenario: CPU ≈ 100 % de un núcleo.
- **Memoria acotada**: el RSS arranca en ~8.4 MB (cold-ish) y se estanca en
  ~11.9 MB; pico 12.1 MB — ni crecimiento por fila ni fuga (AC5).
- Reproducido sobre un dataset regenerado desde cero
  (`target/bench_1m.sqlite`, generado por `measure_baseline.sh`): first_page
  p50 5.17 ms / p95 7.08 ms, mismo rango que la medición canónica.
- Frente a las cifras del 2026-10-29 (misma máquina, mismo perfil, 3
  corridas): sin regresión — `first_page` en el mismo rango (5.57-6.51 ms)
  y `schema` mejor (477µs p50 vs 571-607µs).

## Resultados históricos (2026-10-29, misma máquina, 3 corridas, solo p50)

Histórico, superado por la medición del 2026-12-03 de arriba; se conserva
como antes/después intermedio de la optimización de introspección.

| Medición | Resultado | Notas |
|---|---|---|
| connect[0-2] | ~41-81µs | Muy rápido |
| schema[0-2] | ~571-607µs | 1 tabla, 6 columnas. PRAGMA-based (una pasada PRAGMA table_info) |
| first_page[0-2] (sin orden) | ~5.57-6.51ms | 1000 filas, COUNT(*) + SELECT * + LIMIT/OFFSET |
| first_page_sorted_idx[0-2] (email, idx) | ~5.96-6.09ms | Con índice en columna ordenada |

Evidencia de la optimización: con la regresión del meta-cache la primera
pagina subía a ~17-23 ms; tras corregirla volvió al rango ~5-7 ms.

## Notas
- El grid ya limita a 1000 filas y usa spawn_blocking
- UI virtualizada (ADR-006)
- Schema cargado vía get_schema con spawn_blocking

## Hallazgos iniciales (2026-10-29, pre-optimización)
1. **Introspección SQLite**: `introspect_objects` llama por cada tabla a `introspect_primary_key`, `introspect_columns`, `introspect_foreign_keys`, `introspect_indexes`. `introspect_primary_key` y `introspect_columns` ambos ejecutan `PRAGMA table_info` por separado (duplicado). `introspect_foreign_keys` puede llamar a `introspect_primary_key` para FKs implícitas. Con muchas tablas esto se multiplica.
2. **table_page SQLite**: ejecuta COUNT(*) separado, luego hace `SELECT * FROM table LIMIT 0` para obtener columnas, luego carga PK/índices, luego query final. Hay varias llamadas PRAGMA.
3. **COUNT(*)**: en tablas grandes puede ser costoso. SQLite puede usar índice para COUNT(*) en algunos casos, pero no siempre óptimo.

## Auditoría end-to-end (2026-10-29)

### SQLite (medido, 1M filas)
- Dataset: `/home/javier/Documentos/bench_1m.db`, generado con `scripts/bench_gen_sqlite_1m.sql` (tabla `bench_users`, 1.000.000 filas, índices `email`/`age`, `ANALYZE`).
- Benchmark: `src-tauri/examples/bench_kes21.rs` (usa `load_schema` + `connect` + `table_page` reales).
- Medición (3 corridas, warmup previo): connect ~41-81µs, schema ~571-607µs, first page sin orden ~5.57-6.51ms, first page ordenada por índice ~5.96-6.09ms. **Actualizada el 2026-12-03 con p50/p95/CPU/RSS en la sección *Resultados*.**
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

## Limitaciones vigentes (2026-12-03)
- **MySQL/MariaDB y Redis**: sin contenedores live en el entorno → sin p50/p95 live (AC4). El "segundo caso grande" del AC1 no aplica por el mismo motivo.
- **Perfil release no medido**: las cifras son de perfil dev; el binario distribuido (`--release`) no está medido.
- **Cold real no medido**: la fase cold-ish es un proceso nuevo, pero la caché de página del kernel puede estar tibia (sin reboot ni `drop_caches`).
- Las mediciones de otra máquina siguen siendo históricas (`docs/perf/kes21-baseline.md`).

## Gates
### 2026-10-29
- `cargo test --lib` 222/0
- `cargo clippy --all-targets --all-features -- -D warnings` verde
- `cargo fmt --check` verde
- `npm test` 447/0
- `npm run build` verde
- `npm run check:ts` verde

### 2026-12-03 (cierre)
- `cargo fmt --check` verde
- `cargo build` verde
- `cargo test` 321/0, 26 ignorados (live MySQL/Redis)
- `cargo clippy --all-targets --all-features -- -D warnings` verde
- `npm test` 465/465
- `npm run build` verde
- `npm run check:ts` verde
- `npm run check` 0 errores / 0 avisos
