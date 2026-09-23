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

## Harness multiagente

Copia adaptada del harness de `Emprende` **sin Linear**: el backlog vive en el repo (`backlog.json`) y los agentes son `pm`, `desarrollador`, `tester`, `reviewer`, `git-manager` y `meta`. Detalles en [`AGENTS.md`](AGENTS.md).