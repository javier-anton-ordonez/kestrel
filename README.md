# Kestrel 🦅

**Kestrel** — a fast Rust desktop app to visualize, query and manage databases, inspired by web/desktop database clients like [DB Pro](https://www.dbpro.app/).

> Estado: fase inicial. El trabajo se organiza en [`backlog.json`](backlog.json) (**tracker JSON, única fuente de verdad**) y las ideas/propuestas de producto en [`IDEAS.md`](IDEAS.md).

## Stack

- **Core:** Rust (edition 2024).
- **UI:** Tauri 2 (webview) + **Svelte** (TypeScript frontend).
- **Bases de datos v1:** SQLite, MySQL, MariaDB, Redis.
- **Python:** scripts "serverless" ejecutados como subproceso `python3`.
- **SO v1:** Linux.
- Decisiones técnicas registradas en [`docs/adr-001-stack.md`](docs/adr-001-stack.md).

## Desarrollo

Requisitos: Rust + Node/npm, y dependencias de sistema de Tauri en Linux
(`webkit2gtk-4.1`, `gtk+-3.0`, `libayatana-appindicator`, `librsvg-2.0`, `patchelf`).

```sh
npm install                 # frontend
cargo build                 # compilar (workspace Rust; app en src-tauri/)
cargo run                   # ejecutar (Rust app)
cargo test                  # tests
cargo clippy --all-targets --all-features -- -D warnings
cargo fmt --check
npm run build               # build frontend (vite)
npm run check:ts            # tsc --noEmit
npm run check               # svelte-check
npm run tauri dev           # ventana Tauri en dev (vite + app)
```

> **Desarrollo vs. producción (importante):** `npm run tauri dev` arranca el servidor de desarrollo de Vite (`http://localhost:1420`) y abre la ventana. Ese `localhost` es **solo de desarrollo** y corre en tu máquina. La app final es **un monolito offline**: `npm run tauri build` empaqueta el frontend dentro del binario (se sirve vía protocolo local `tauri://`, sin servidor ni internet); el resultado está en `src-tauri/target/release/bundle/`.
>
> Si abres la ventana *en modo dev* sin el servidor de Vite (p. ej. ejecutando el binario de debug directamente), verás un error de conexión a `localhost:1420` — es el comportamiento esperado de Tauri en desarrollo. Para eso ejecuta siempre `npm run tauri dev`.

> El paquete Rust vive en `src-tauri/` (nombre `kestrel`), el frontend Svelte
> en la raíz del repo (`src/`, Vite). `Cargo.toml` en la raíz es el workspace.

## Tests live (MySQL / MariaDB)

`cargo test` no necesita ningún servidor: las cinco suites live de MySQL llevan
`#[ignore]`, así que la corrida normal las cuenta como *ignored* y un baseline
verde nunca significa "la cobertura live pasó". Para ejecutarlas de verdad hay
que pedirlo explícitamente con `-- --ignored`, y entonces **sin servidor es un
fallo**, no un skip. Receta completa y contrastada en
[`docs/adr-002-connectors.md`](docs/adr-002-connectors.md) §4.

```sh
# MySQL 8.4.11 en 127.0.0.1:3307
docker run -d --name kestrel-mysql-test \
  -e MYSQL_ROOT_PASSWORD=kestrel -e MYSQL_DATABASE=kestrel_test \
  -e MYSQL_USER=kestrel -e MYSQL_PASSWORD=kestrel \
  -p 3307:3306 mysql:8

# MariaDB 11.4 en 127.0.0.1:3308 (mismos 14 tests, otro motor)
docker run -d --name kestrel-mariadb-test \
  -e MARIADB_ROOT_PASSWORD=kestrel -e MARIADB_DATABASE=kestrel_test \
  -e MARIADB_USER=kestrel -e MARIADB_PASSWORD=kestrel \
  -p 3308:3306 mariadb:11.4

# `docker run -d` vuelve antes de que el servidor acepte conexiones (10-20 s):
docker logs kestrel-mysql-test 2>&1 | grep -m1 "ready for connections"
docker logs kestrel-mariadb-test 2>&1 | grep -m1 "ready for connections"

# Redis 7.4 en 127.0.0.1:6379, para el test de conexión de Redis
docker run -d --name kestrel-redis-test -p 6379:6379 redis:7-alpine

# Las cinco suites live (14 tests) — MySQL:
KESTREL_TEST_MYSQL_URL=mysql://kestrel:kestrel@127.0.0.1:3307/kestrel_test \
  cargo test --test connector_mysql_live --test schema_mysql_live \
             --test data_grid_mysql_live --test data_grid_mysql_ordering_facts \
             --test row_editing_mysql_live -- --ignored

# Las mismas contra MariaDB: cambia el puerto del DSN a 3308
KESTREL_TEST_MYSQL_URL=mysql://kestrel:kestrel@127.0.0.1:3308/kestrel_test \
  cargo test --test connector_mysql_live --test schema_mysql_live \
             --test data_grid_mysql_live --test data_grid_mysql_ordering_facts \
             --test row_editing_mysql_live -- --ignored
```

`tests/connections_e2e.rs` corre en dos tramos: sus tres tests que no necesitan
servidor (dos puertos cerrados a propósito y el CRUD de `ConfigStore`) salen en un
`cargo test` normal, y los tres que sí necesitan motor se piden con `-- --ignored`,
con el mismo DSN por variable de entorno (`KESTREL_TEST_MYSQL_URL`,
`KESTREL_TEST_REDIS_URL`) y el mismo criterio: sin servidor es un fallo.

La salida de esa corrida (los `test result: ok. ... N passed` de cada suite) es la
evidencia que se pega en el informe del ticket.

## Harness multiagente

Copia adaptada del harness de `Emprende` **sin Linear**: el backlog vive en el repo (`backlog.json`) y los agentes son `pm`, `desarrollador`, `tester`, `reviewer`, `git-manager` y `meta`. Detalles en [`AGENTS.md`](AGENTS.md).