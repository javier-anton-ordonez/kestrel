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

```sh
cargo build      # compilar
cargo run        # ejecutar
cargo test       # tests
cargo clippy --all-targets --all-features -- -D warnings
cargo fmt --check
```

## Harness multiagente

Copia adaptada del harness de `Emprende` **sin Linear**: el backlog vive en el repo (`backlog.json`) y los agentes son `pm`, `desarrollador`, `tester`, `reviewer`, `git-manager` y `meta`. Detalles en [`AGENTS.md`](AGENTS.md).