# ADR-002 — Conectores v1 y capa de abstraccion (spike KES-2)

- **Fecha:** 2026-09-23
- **Estado:** Aceptado (revisado y aprobado en KES-2; los 3 motores verificados en vivo el 2026-09-23 via contenedores docker: MySQL 8.4.11 y Redis 7.4.11, sin instalar nada en el host)
- **Decisor:** desarrollador (validado por reviewer/tester en KES-2)
- **Relacionado:** [ADR-001](./adr-001-stack.md) §3 (motores v1) y §7 (crates TBD)

## Contexto

Kestrel necesita acceder a SQLite, MySQL/MariaDB y Redis (v1) con una API comun
(listar tablas/keys, metadata, ejecutar query). Los candidatos eran:

- SQLite: `rusqlite` vs `sqlx`.
- MySQL/MariaDB: `mysql` (sync) vs `mysql_async` vs `sqlx`.
- Redis: `redis-rs` (sync y async).

Se pedia elegir crates, probarlos con una PoC y registrar el rational. Fuera de
alcance: PostgreSQL/MSSQL/MongoDB/ClickHouse (v2), cifrado de credenciales
(KES-13), streaming de resultados (KES-5).

## Decisiones

### 1. Runtime: **sync para v1**

- Se elige un trait `Connector` **bloqueante** (`fn ... -> Result<...>`), no async.
- Rationale:
  - Todos los drivers elegidos son sync-first; un trait async obligaria a meter
    un runtime y a abstracciones de pooling prematuras en un spike.
  - Tauri 2 usa tokio en su runtime interno: las tareas bloqueantes se
    descargaran con `tauri::async_runtime::spawn_blocking` cuando llegue la UI
    (KES-5). El trait es `Send`, asi que `Box<dyn Connector>` puede cruzar hilos.
  - El streaming de result sets grandes se decide en KES-5 (data grid >100k
    filas); aqui solo se deja anotado que el trait actual devuelve `QueryResult`
    completo en memoria (aceptable para spike).
- Consecuencia: si KES-5 requiere streaming real, se evaluara sqlx async o un
  trait de filas a demanda, sin reescribir los conectores si se puede.

### 2. Crates elegidos (versiones finales)

| Motor | Crate | Version | Features |
|---|---|---|---|
| SQLite | `rusqlite` | 0.40.2 | `bundled` (SQLite embebido, sin dependencia del sistema) |
| MySQL/MariaDB | `mysql` (sync) | 28.0.2 | `default-features = false`, `buffer-pool`, `minimal-rust` |
| Redis | `redis-rs` | 1.7.0 | default (sync; `num-bigint` para respuestas >i64) |
| Errores | `thiserror` | 2.0.20 | — |

#### rusqlite vs sqlx (SQLite)
- `rusqlite` es sync, directo, sin runtime; `sqlx` tira de tokio y de
  `sqlx-core`/`sqlx-sqlite` con feature-gates mas pesados.
- Para v1 sync (decision 1) `rusqlite` es la opcion natural y es el wrapper
  canonico sobre libsqlite3.
- `bundled` evita variaciones de version del libsqlite3 del SO (portabilidad del
  binario de escritorio); coste: compilacion de SQLite en build time.

#### mysql vs mysql_async (MySQL/MariaDB)
- `mysql` (sync) es el cliente no-async del mismo autor (blackbeam), al dia con
  el protocolo (28.0.2). `mysql_async` es tokio-based y encaja con la
  decision async, que descartamos para v1.
- `sqlx` tambien soporta MySQL, pero arrastra el mismo coste de runtime que en
  SQLite sin ventaja para v1 sync.
- Features: sin `derive` (no usamos FromRow macro); `minimal-rust` activa el
  backend `rust_backend` de flate2 (zlib puro en Rust, sin dep del sistema) —
  `mysql_common` requiere un backend de flate2 si se desactivan los defaults.

#### redis-rs (Redis)
- `redis-rs` 1.7 ofrece sync (`Connection`) y async (`MultiplexedConnection`)
  con las mismas `Cmd`/`Commands`; los defaults son sync-compatibles (los
  features async van por opt-in: `aio`, `tokio-comp`, ...).
- Listado de keys con **SCAN** (cursor) via `scan_match`/`Iter` — nunca KEYS
  (bloquea el servidor). Cap temporal de 100k keys en `list_objects`; el browser
  de KES-11 paginara con cursores explicitos.

### 3. Forma del trait (mappings por motor)

```rust
pub trait Connector: Send {
    fn engine_name(&self) -> &'static str;
    fn metadata(&mut self) -> Result<ConnectorMetadata, ConnectorError>;   // version, database, object_count
    fn list_objects(&mut self) -> Result<Vec<String>, ConnectorError>;     // SQL: tablas | Redis: keys (SCAN)
    fn execute(&mut self, query: &str) -> Result<QueryResult, ConnectorError>;
}
```

- `QueryResult { columns: Vec<String>, rows: Vec<Vec<Cell>>, affected_rows: u64 }`,
  `Cell { Null, Integer(i64), Real(f64), Text(String), Blob(Vec<u8>) }` — resultados
  tipados, sin String soup.
- `ConnectionConfig` (enum por motor) + `db::connect(config) -> Box<dyn Connector>`:
  punto de entrada unico que la UI de KES-3 usara.
- SQLite: `sqlite_master` (type='table', excluye `sqlite_%` y vistas); metadata vía
  `sqlite_version()`; execute = prepare → column_count==0 ? DML/DDL : columnas.
- MySQL: `information_schema.tables WHERE schema = DATABASE()`; metadata vía
  `VERSION()` y COUNT(*); execute con `query_iter` (multi-result-set: conserva el
  primer set con columnas y el ultimo affected_rows).
- Redis: `execute` ejecuta cualquier comando (parseo v1 por whitespace, sin
  soporte de comillas — el CLI de KES-11 traera parser real); `metadata` via
  DBSIZE + INFO server; `list_objects` via SCAN.

### 4. Verificacion en esta maquina (2026-09-23)

Probe realizado antes de codificar; tras el review de KES-2 se anade el test de
error-path (`tests/connector_offline.rs`) al baseline:

| Motor | Entorno | Endpoint | Cliente | Resultado |
|---|---|---|---|---|
| SQLite | local (archivo) | n/a | embebido (`rusqlite` bundled) | **VERIFICADO LIVE** (test unit + example) |
| MariaDB/MySQL | contenedor docker `mysql:8` | 127.0.0.1:3306 | embebido (crate `mysql`, TCP) | **VERIFICADO LIVE** (MySQL 8.4.11, example spike) |
| Redis | contenedor docker `redis:7` | 127.0.0.1:6379 | embebido (crate `redis-rs`, TCP) | **VERIFICADO LIVE** (Redis 7.4.11, example spike SCAN) |

- Clave de uso: Kestrel es un **cliente** — los protocolos (MySQL, Redis, SQLite)
  estan compilados dentro de la app. **No hace falta instalar servidores ni CLIs
  en la maquina** para conectarse a una BD que corra en un contenedor docker,
  en otra maquina o en la nube. La verificacion en vivo se hizo contra
  contenedores docker locales (imagenes ya presentes en el host, sin descargas).
- El test de error-path (`tests/connector_offline.rs`, puerto cerrado ->
  `ConnectorError` para MySQL/Redis) sigue siendo parte del baseline.
- El example `spike_connectors` es el health check: SQLite es el unico motor
  **required-verified** (exit != 0 solo si SQLite falla); los daemons
  MySQL/Redis que no esten en marcha se saltan y reportan con exit 0.
- Comandos exactos para verificar en vivo cuando haya motores en marcha
  (desde `src-tauri/`):

  ```bash
  # SQLite (siempre disponible, sin servidor): exit 0 esperado.
  cargo run --example spike_connectors

  # MariaDB/MySQL en marcha (ajustar credenciales/BD): exit 0 esperado con
  # `mysql=verified` en el SUMMARY.
  KESTREL_SPIKE_MYSQL_URL=mysql://root:secret@127.0.0.1:3306/mydb \
    cargo run --example spike_connectors

  # Redis en marcha: exit 0 esperado con `redis=verified` en el SUMMARY.
  KESTREL_SPIKE_REDIS_URL=redis://127.0.0.1:6379/0 \
    cargo run --example spike_connectors

  # Test de error-path sin servidor (parte del baseline):
  cargo test --test connector_offline
  ```

## Consecuencias

- Los 3 motores v1 quedan **verificados en vivo** (2026-09-23) contra contenedores
  docker (`mysql:8` MySQL 8.4.11 y `redis:7` Redis 7.4.11), reutilizando imagenes
  ya presentes en el host; el example `spike_connectors` con las URLs de env de §4
  es el health check repetible. La verificacion demuestra que el app conecta a
  motores dockerizados **sin instalar servidores ni CLIs en el host**.
- El ejemplo tambien verifica la lista de tablas SQL (information_schema) y keys
  Redis (SCAN): `SUMMARY: sqlite=verified mysql=verified redis=verified (exit 0)`.
- La capa de errores (`ConnectorError`) mapea cada crate con `#[from]`; no hay
  encryptacion de credenciales aqui (KES-13).
- Este ADR cierra la decision abierta en ADR-001 §7.