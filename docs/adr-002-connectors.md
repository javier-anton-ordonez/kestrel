# ADR-002 — Conectores v1 y capa de abstraccion (spike KES-2)

- **Fecha:** 2026-09-23
- **Estado:** Aceptado (revisado y aprobado en KES-2; los 3 motores verificados en vivo el 2026-09-23 via contenedores docker: MySQL 8.4.11 y Redis 7.4.11, sin instalar nada en el host)
- **Decisor:** desarrollador (validado por reviewer/tester en KES-2)
- **Relacionado:** [ADR-001](./adr-001-stack.md) §3 (motores v1) y §7 (crates TBD)

> **Follow-up note (KES-5):** the original spike deferred unbounded result streaming. KES-5
> implements bounded server-side pages instead; see [ADR-006](./adr-006-virtualized-data-grid.md).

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

### 4. Verificacion en esta maquina (recipe vigente)

Los motores se verifican en vivo contra contenedores docker locales. Este es el
recipe que funciona hoy y que usa el harness de tests:

| Motor | Contenedor | Imagen | Endpoint | Credenciales | BD |
|---|---|---|---|---|---|
| MySQL | `kestrel-mysql-test` | `mysql:8` (8.4.11) | 127.0.0.1:**3307** | `kestrel` / `kestrel` | `kestrel_test` |
| MariaDB | `kestrel-mariadb-test` | `mariadb:11.4` (11.4.13) | 127.0.0.1:**3308** | `kestrel` / `kestrel` | `kestrel_test` |
| SQLite | — (embebido, crate `rusqlite` bundled) | — | n/a | — | fichero |
| Redis | `kestrel-redis-test` | `redis:7-alpine` (7.4.11) | 127.0.0.1:**6379** | — | 0 |

```bash
# MySQL 8.4 (imagen ya presente en el host)
docker run -d --name kestrel-mysql-test \
  -e MYSQL_ROOT_PASSWORD=kestrel -e MYSQL_DATABASE=kestrel_test \
  -e MYSQL_USER=kestrel -e MYSQL_PASSWORD=kestrel \
  -p 3307:3306 mysql:8

# MariaDB 11.4 (imagen ya presente en el host)
docker run -d --name kestrel-mariadb-test \
  -e MARIADB_ROOT_PASSWORD=kestrel -e MARIADB_DATABASE=kestrel_test \
  -e MARIADB_USER=kestrel -e MARIADB_PASSWORD=kestrel \
  -p 3308:3306 mariadb:11.4

# Redis 7.4 (imagen ya presente en el host). Sin password: los tests se conectan
# como el usuario por defecto, que es lo que hace el conector.
docker run -d --name kestrel-redis-test -p 6379:6379 redis:7-alpine

# `docker run -d` vuelve antes de que el servidor acepte conexiones (10-20 s en
# mysql:8): sin esta espera los tests live fallan con "connection refused".
docker logs kestrel-mysql-test 2>&1 | grep -m1 "ready for connections"
docker logs kestrel-mariadb-test 2>&1 | grep -m1 "ready for connections"
```

**Variable de entorno.** Siete ficheros de test leen una sola variable,
`KESTREL_TEST_MYSQL_URL`: las cinco suites live (`connector_mysql_live`,
`schema_mysql_live`, `data_grid_mysql_live`, `data_grid_mysql_ordering_facts` y
`row_editing_mysql_live`), `connections_e2e` (mas abajo) y `sqls_mysql_live`
(KES-101). El mismo DSN sirve para MySQL y para MariaDB, porque el test habla
el protocolo comun. `sqls_mysql_live` ademas exige `sqls` en el `PATH` — la
instalacion pineada de `docs/adr-015-sql-lsp.md` § Packaging:

```bash
# sqls contra el MySQL vivo (KES-101) — 1 test
PATH=$PATH:$HOME/go/bin \
KESTREL_TEST_MYSQL_URL=mysql://kestrel:kestrel@127.0.0.1:3307/kestrel_test \
  cargo test --test sqls_mysql_live -- --ignored
```

**Los tests live son `#[ignore]`** (igual que los de `connections_e2e`). Un
`cargo test` normal no los ejecuta y los cuenta como *ignored*, nunca como
*passed*: un baseline verde no puede querer decir "la cobertura live paso".
Correrlos exige el `-- --ignored` explicito, y entonces un DSN ausente o un
motor parado **es un fallo** — el helper `live_connector` de cada suite aborta
con el comando para levantar el contenedor, no con un SKIP.

```bash
# MySQL 8.4.11 — 19 tests (2 + 2 + 5 + 1 + 9)
KESTREL_TEST_MYSQL_URL=mysql://kestrel:kestrel@127.0.0.1:3307/kestrel_test \
  cargo test --test connector_mysql_live --test schema_mysql_live \
             --test data_grid_mysql_live --test data_grid_mysql_ordering_facts \
             --test row_editing_mysql_live -- --ignored

# MariaDB 11.4.13 — los mismos 19 tests
KESTREL_TEST_MYSQL_URL=mysql://kestrel:kestrel@127.0.0.1:3308/kestrel_test \
  cargo test --test connector_mysql_live --test schema_mysql_live \
             --test data_grid_mysql_live --test data_grid_mysql_ordering_facts \
             --test row_editing_mysql_live -- --ignored
```

La salida de esa corrida se pega tal cual en el informe del ticket: es la
unica evidencia de que la cobertura live paso de verdad. Verificada el
2026-10-03 (KES-30) contra `mysql:8` 8.4.11 en 3307 y `mariadb:11.4` en 3308:
las cinco suites en verde, 14 passed, exit 0 en ambos motores.

`tests/connections_e2e.rs` se ejecuta en **dos** tramos. Tres de sus seis tests
no necesitan servidor y salen en un `cargo test` normal, sin ninguna variable
definida: `e2e_mysql_wrong_port_fails_with_clear_message` y
`e2e_redis_wrong_port_fails_with_clear_message` apuntan a un puerto cerrado a
proposito (3399/6399), y `e2e_config_store_workflow_like_ui` solo ejercita
`ConfigStore` en un directorio temporal. Los otros tres si exigen un motor y
estan `#[ignore]`: `e2e_mysql_live_connect_reports_version` y
`e2e_mysql_live_through_db_layer` (MySQL) y `e2e_redis_live_connect_reports_version`
(Redis).

Los DSN vienen del entorno —`KESTREL_TEST_MYSQL_URL` y `KESTREL_TEST_REDIS_URL`,
los mismos nombres que usan las cinco suites live— y no de un puerto cableado en
el test: asi que el test verifica el servidor que se levanto, no el que el
fichero de test suppose. Un `KESTREL_TEST_MYSQL_URL` ausente es un **fallo** con
la receta de arriba, no un skip.

```bash
# Redis 7.4.11 — 1 test (el unico que ejercita el conector de Redis en todo el repo)
KESTREL_TEST_REDIS_URL=redis://127.0.0.1:6379/0 \
  cargo test --test connections_e2e -- --ignored

# Los tres tests live de la suite, con MySQL o con MariaDB
KESTREL_TEST_MYSQL_URL=mysql://kestrel:kestrel@127.0.0.1:3307/kestrel_test \
KESTREL_TEST_REDIS_URL=redis://127.0.0.1:6379/0 \
  cargo test --test connections_e2e -- --ignored
```

Verificado el 2026-10-04 (KES-34): `3 passed; 0 failed; 3 ignored` sin ninguna
variable, y `3 passed; 0 failed` con los motores vivos —las tres veces, contra
`mysql:8` en 3307, `mariadb:11.4` en 3308 y `redis:7-alpine` en 6379. Antes de
este cambio esa suite daba `3 passed; 3 failed` con los contenedores levantados:
sus DSN apuntaban a 3306 y a un contenedor `kestrel-mysql` que ninguna receta
crea.

El example `spike_connectors` usa otras dos variables, `KESTREL_SPIKE_MYSQL_URL`
y `KESTREL_SPIKE_REDIS_URL`; con la primera apuntando al mismo DSN de MySQL y la
segunda a `redis://127.0.0.1:6379/0` el `SUMMARY` sale
`sqlite=verified mysql=verified redis=verified` (exit 0).

- **Sin seeding manual**: cada test live crea sus propias tablas y vistas con un
  prefijo propio y las dropea al terminar, asi que basta con que la BD exista.
- **Un DSN sin definir o inalcanzable no rompe el baseline, pero tampoco lo
  valida**: los tests live llevan `#[ignore]`, asi que un `cargo test` normal
  los cuenta como *ignored* y el baseline sigue verde; si se pide la suite live
  con `-- --ignored` y no hay motor, eso **falla**. Antes (hasta KES-30,
  2026-10-03) imprimian SKIP por stderr y contaban como *passed*: por eso dos
  tests live de KES-6 llevaban tiempo sin ejecutarse, y no podian pasar, sin que
  el verde lo delatara. El example `spike_connectors` si se salta los daemons que
  no esten en marcha; solo SQLite es *required-verified*.
- **Cuidado con los nombres copiados de una sesion vieja**: un contenedor parado
  sigue ocupando su nombre y hace fallar el `docker run` (p. ej. un
  `kestrel-mysql-kes15` parado de KES-15, o el `kestrel-mysql-test` de una
  sesion anterior), y un DSN antiguo como `root:secret@127.0.0.1:3306/mydb` no
  corresponde a estos contenedores. Verifica `docker ps` y la variable antes de
  fiarte de un nombre o un DSN de otro ADR; si el contenedor parado ya es el de
  esta receta, `docker start kestrel-mysql-test` lo revive sin recrearlo.
- El test de error-path (`tests/connector_offline.rs`, puerto cerrado ->
  `ConnectorError` para MySQL/Redis) sigue siendo parte del baseline y no
  necesita servidor.

Clave de uso (sin cambios): Kestrel es un **cliente** — los protocolos (MySQL,
Redis, SQLite) estan compilados dentro de la app. **No hace falta instalar
servidores ni CLIs en la maquina** para conectarse a una BD que corra en un
contenedor docker, en otra maquina o en la nube. La verificacion original del
2026-09-23 (MySQL 8.4.11 y Redis 7.4.11, con `mysql:8` en el 3306) sigue siendo
valida como historico; lo que cambio despues fue el puerto y las credenciales
para poder correr MySQL y MariaDB a la vez.

### 4.1 Regression KES-15 — ERR de sentencias posteriores en batch multi-set

- Bug: en `MySqlConnector::execute`, un ERR packet de una sentencia posterior
  (sin columnas) caia en la rama `columns.is_empty()`: `affected_rows()` se
  ponía a 0 (el estado `Errored` no tiene OK packet) y el drop-drain del
  `ResultSet` (`while self.next().is_some() {}` del crate) consumia y
  descartaba el `Some(Err)` final — `execute` devolvia `Ok` silencioso.
- Fix: los sets sin columnas se drenan **explícitamente** (`for item in
  result_set { item?; }`), propagando el `Err` pendiente como
  `ConnectorError::MySql`; el `affected_rows` se lee **antes** del drenado
  (mientras el estado es aun el OK packet) para que un error posterior no lo
  anule.
- Test: `tests/connector_mysql_live.rs` (motor live requerido; `#[ignore]`, o
  sea que se corre con `-- --ignored` y sin motor falla). Cubre:
  (1) `INSERT; SELECT * FROM missing` -> Err, nunca Ok con affected_rows=0;
  (2) `SELECT 1; SELECT * FROM missing` -> Err (no Ok con primer set y error
  silencioso); (3) `INSERT; SELECT` -> Ok conservando el `affected_rows` del DML
  previo; (4) conexion usable tras un batch fallido.
- Verificado live el 2026-09-24 contra `mysql:8` dockerizado (ver §4).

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