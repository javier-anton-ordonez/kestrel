# Kestrel 🦅

**Kestrel** — a fast Rust desktop app to visualize, query and manage databases, inspired by web/desktop database clients like [DB Pro](https://www.dbpro.app/).

> Status: early stage. Work is tracked in [`backlog.json`](backlog.json) (a JSON tracker and the single source of truth) and product ideas in [`IDEAS.md`](IDEAS.md). The repo is **not public yet**: there is no git remote and the pending steps are in [`docs/publication-plan.md`](docs/publication-plan.md).

## Stack

- **Core:** Rust (edition 2024).
- **UI:** Tauri 2 (webview) + **Svelte** (TypeScript frontend).
- **Databases v1:** SQLite, MySQL, MariaDB, Redis.
- **Python:** "serverless" scripts executed as a `python3` subprocess.
- **OS v1:** Linux.
- Technical decisions are recorded in [`docs/adr-001-stack.md`](docs/adr-001-stack.md).

## Build and run

Requirements: Rust + Node/npm, plus Tauri's system dependencies on Linux
(`webkit2gtk-4.1`, `gtk+-3.0`, `libayatana-appindicator`, `librsvg-2.0`, `patchelf`).

```sh
npm install                 # frontend
cargo build                 # compile (Rust workspace; app in src-tauri/)
cargo run                   # run (Rust app)
cargo test                  # tests
cargo clippy --all-targets --all-features -- -D warnings
cargo fmt --check
npm test                    # frontend unit tests (pure modules, node --test)
npm run build               # build frontend (vite)
npm run check:ts            # tsc --noEmit
npm run check               # svelte-check
npm run tauri dev           # Tauri window in dev mode (vite + app)
```

> **Development vs. production:** `npm run tauri dev` starts Vite on
> `http://localhost:1420` and opens the window; that `localhost` is **dev only**
> and runs on your machine. The final app is an **offline monolith**:
> `npm run tauri build` (or `cargo build --release --features custom-protocol`)
> embeds the frontend into the binary, served via the local `tauri://` protocol
> with no server and no internet.
>
> If you open the window *in dev mode* without the Vite server (e.g. running the
> debug binary directly), you will see a connection error to `localhost:1420` —
> that is the expected Tauri dev behaviour. Use `npm run tauri dev` instead.

> The Rust package lives in `src-tauri/` (crate `kestrel`) and the Svelte
> frontend at the repo root (`src/`, Vite). The root `Cargo.toml` is the
> workspace.

Node **≥ 22.18** is required by the test runner (native TS type stripping).

## Live tests (MySQL / MariaDB)

`cargo test` needs no server: the five live MySQL suites carry `#[ignore]`, so a
normal run counts them as *ignored* and a green baseline never means "the live
coverage passed". To actually run them, ask for them explicitly with
`-- --ignored`, and then **without a server it is a failure, not a skip**. The
full, verified recipe is in
[`docs/adr-002-connectors.md`](docs/adr-002-connectors.md) §4.

```sh
# MySQL 8.4.11 on 127.0.0.1:3307
docker run -d --name kestrel-mysql-test \
  -e MYSQL_ROOT_PASSWORD=kestrel -e MYSQL_DATABASE=kestrel_test \
  -e MYSQL_USER=kestrel -e MYSQL_PASSWORD=kestrel \
  -p 3307:3306 mysql:8

# MariaDB 11.4 on 127.0.0.1:3308 (same 15 tests, another engine)
docker run -d --name kestrel-mariadb-test \
  -e MARIADB_ROOT_PASSWORD=kestrel -e MARIADB_DATABASE=kestrel_test \
  -e MARIADB_USER=kestrel -e MARIADB_PASSWORD=kestrel \
  -p 3308:3306 mariadb:11.4

# `docker run -d` returns before the server accepts connections (10-20 s):
docker logs kestrel-mysql-test 2>&1 | grep -m1 "ready for connections"
docker logs kestrel-mariadb-test 2>&1 | grep -m1 "ready for connections"

# Redis 7.4 on 127.0.0.1:6379, for the Redis connection test
docker run -d --name kestrel-redis-test -p 6379:6379 redis:7-alpine

# The five live suites (15 tests) — MySQL:
KESTREL_TEST_MYSQL_URL=mysql://kestrel:kestrel@127.0.0.1:3307/kestrel_test \
  cargo test --test connector_mysql_live --test schema_mysql_live \
             --test data_grid_mysql_live --test data_grid_mysql_ordering_facts \
             --test row_editing_mysql_live -- --ignored

# Same against MariaDB: change the DSN port to 3308
KESTREL_TEST_MYSQL_URL=mysql://kestrel:kestrel@127.0.0.1:3308/kestrel_test \
  cargo test --test connector_mysql_live --test schema_mysql_live \
             --test data_grid_mysql_live --test data_grid_mysql_ordering_facts \
             --test row_editing_mysql_live -- --ignored
```

`tests/connections_e2e.rs` runs in two parts: its three tests that need no
server (two deliberately closed ports and a `ConfigStore` CRUD) run in a normal
`cargo test`, and the three that do need an engine are requested with
`-- --ignored`, with the same environment-variable DSN (`KESTREL_TEST_MYSQL_URL`,
`KESTREL_TEST_REDIS_URL`) and the same rule: without a server it is a failure.

## Multi-agent harness

A copy of the `Emprende` harness **without Linear**: work lives in
[`backlog.json`](backlog.json) and the agents are `pm`, `desarrollador`,
`tester`, `reviewer`, `git-manager` and `meta`. Details in [`AGENTS.md`](AGENTS.md).