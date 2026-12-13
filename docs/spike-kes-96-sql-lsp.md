# Spike KES-96 — LSP real de SQL para la seccion de completado

**Fecha:** 2026-12-12 · **Rama:** `spike/kes-96-sql-lsp` · **Estado:** spike completado — **elegido: `sqls`** · **Integracion:** KES-97

## Peticion y alcance

Peticion del usuario 2026-12-12 (verbatim): *"en el kes-91 sigue fallando, usemos un lsp real de sql para esta seccion que ya sepamos que funcione en vez de uno inventado por nosotros"*.

Este spike **elige con evidencia** un LSP real de SQL y lo prueba en esta maquina. **No implementa integracion de produccion** (eso es KES-97) y **no borra `src/lib/sqlLanguage.ts`**: sigue siendo el fallback que cubre KES-73/91/93/56. Cero cambios en `src/lib/*` ni `src-tauri/src/*`.

Contexto relevante: KES-51 / ADR-014 ya construyo el cliente LSP del backend (framing, discovery, child process stdio, comandos Tauri `lsp_open`/`lsp_completion`, fusion de ofertas en el popup via `src/lib/lspCompletion.ts`). El discovery actual para SQL (`src-tauri/src/lsp/discovery.rs`) apunta a `sql-language-server up --method stdio`, pero **en esta maquina no hay ningun LSP SQL instalado**, asi que el editor cae siempre al modulo propio y el ranking de KES-91 sigue a la vista del usuario.

## Candidatos evaluados

Criterios: funciona offline en runtime, cobertura MySQL/MariaDB y SQLite (motores SQL de Kestrel v1; Redis queda fuera), licencia, como se integra (proceso hijo stdio desde Rust vs WASM), coste de instalacion en esta maquina, actividad/mantenimiento, y evidencia de una prueba real de completado aqui.

| Candidato | Offline runtime | MySQL/MariaDB + SQLite | Licencia | Integracion | Coste de instalacion (esta maquina) | Actividad | Evidencia real de completado |
|---|---|---|---|---|---|---|---|
| **`sqls`** (Go, [sqls-server/sqls](https://github.com/sqls-server/sqls)) | Si — proceso local, la unica red es la conexion a la BD que el usuario configure (local en la spike) | Si — drivers `mysql` (go-sql-driver/mysql, protocolo que MariaDB habla), `sqlite3`, ademas postgresql/mssql/h2/vertica | MIT | Proceso hijo stdio desde el backend Rust (patron ADR-014). Sin WASM: servidor Go, no libreria | `go install github.com/sqls-server/sqls@latest` (Go 1.27.4 ya instalado) → binario unico de **43.7 MB** en `~/go/bin/sqls`; ~1 min compilado capado. Para release existe `.goreleaser.yml` | **v0.2.48** (2026-07-15), ultimo commit 2026-08-20, 1.4k stars | **Si** — transcript abajo: tablas, columnas en `WHERE` y en la lista del `SELECT` (el caso KES-91), con filtrado por prefijo |
| `sql-language-server` (npm/TS, [joe-re/sql-language-server](https://github.com/joe-re/sql-language-server)) | Si — proceso local | Si — `mysql`, `postgres`, `sqlite3` (via `node:sqlite`, solo lectura) | MIT | Mismo patron: proceso hijo stdio (`up --method stdio`); ya es el candidato que hoy tiene `discovery.rs` | **Roto en instalacion limpia**: `npm i` trae el 1.7.1 (2024-11-14) con `^3.15.3` flotando a `vscode-languageserver-protocol@3.18.7`, que ya no exporta la subruta que el binario require (`ERR_PACKAGE_PATH_NOT_EXPORTED`); hubo que fijar `vscode-languageserver-protocol@3.16.0` + reconstruir el modulo nativo `sqlite3` (695 paquetes) | Repo muy activo (commits 2026-09-28, rewrite del parser con completado por contexto de cursor), **pero sin publicar**: ultimo npm 1.7.1 (2024-11), ultima Release de GitHub v1.7.0 (2023-08-13) sin assets (el tag v1.7.1 existe, 2024-11-14, pero sin Release asociada) | **Parcial** — responde, pero solo palabras clave genericas y tablas: **sin columnas** en `WHERE` ni en la lista del `SELECT`. El fix esta commiteado en `release` (2026-09-27) pero no sale en ninguna version instalable de hoy |
| `sqlfluff` (Python, linter) | Si | Dialectos `mysql`/`mariadb`/`sqlite` para **parseo/lint**, no para completado | MIT | N/A — **no es un LSP**: `sqlfluff lint/fix` no habla LSP ni ofrece `textDocument/completion` (cero apariciones de "lsp" en su changelog); la extension VS Code es de lint | `pip install sqlfluff` (no instalado aqui) | Muy activo (4.6.0, 2026-12-03) | Descartado: no hay servidor de completado que probar |
| `mysql-language-server` (npm) | Si | Solo MySQL | beta | Web extension | `npm i mysql-language-server` → `0.0.1-beta.3` | **Abandonada**: ultima publicacion 2023-02-28, beta | Descartado: sin publicacion desde 2023 y orientado a web extension, no a proceso hijo |
| Ecosistema MariaDB/MySQL / `postgres_lsp` | — | No existe LSP oficial de MySQL/MariaDB (el unico npm es la beta anterior); `postgres_lsp` (Rust) es solo PostgreSQL | — | — | — | — | Descartados por cobertura: Kestrel v1 necesita MySQL/MariaDB **y** SQLite |

## Elegido: `sqls` — justificacion

1. **Es el unico candidato que responde completado real y util aqui**: despues de `FROM` ofrece las tablas; en `WHERE` ofrece las columnas de la tabla referenciada; y —lo que KES-91 no consigue a mano— **en la lista del `SELECT` ofrece las columnas de `users`** (caso `SELECT  FROM users`), con filtrado por prefijo (`WHERE ag` → `age`). Transcript completo en [`spike-kes-96-evidence/transcript.md`](./spike-kes-96-evidence/transcript.md).
2. **Offline de verdad**: la sesion de la spike (initialize → didOpen → completion) corrio contra un fichero SQLite local sin ningun acceso a red; la red solo hizo falta al instalar.
3. **Cobertura de los dos motores SQL de v1**: driver `mysql` (el mismo protocolo que MariaDB) y `sqlite3`; el resto de drivers son extra. *Salvedad:* esta maquina no tiene servidor MySQL/MariaDB, asi que la prueba en vivo con MariaDB queda para KES-97 (test con docker, como ya hace el repo con otros conectores).
4. **Licencia MIT**, binario unico sin dependencias de runtime (frente a las 695 dependencias npm del rival y su instalacion rota).
5. **Actividad sostenida** (v0.2.48 en julio 2026, commit en agosto 2026) y ya es exactamente el tipo de servidor que el backend de Kestrel sabe manejar.
6. `sql-language-server` pierde por dos motivos: su artefacto instalable de hoy (1.7.1) **no da columnas** en los puntos que fallan, y su instalacion limpia **esta rota** por rot de dependencias; el codigo que lo arreglara esta sin publicar.

## Como encajaria la integracion (KES-97)

- **Proceso hijo stdio en el backend** (no WASM): los dos candidatos son servidores de proceso, no librerias; portarlos a WASM no aporta y romperia el patron de ADR-014. `src-tauri/src/lsp/` (framing, client, state, bridge) ya gestiona arranque, caida y limpieza; el discovery de SQL solo tiene que resolver `sqls` (hoy resuelve `sql-language-server`): binario `sqls` en el `PATH`/ruta configurada, con `-config <config dir>/sqls.yml`.
- **Configuracion**: Kestrel genera el `sqls.yml` desde la conexion activa que ya conoce — `driver: sqlite3` + ruta del fichero para SQLite, `driver: mysql` + `user:pass@tcp(host:port)/db` (DSN go-sql-driver) para MySQL/MariaDB. Sin conexion configurada, sqls degrada a nada y el fallback manda.
- **Contrato del popup intacto**: las ofertas del servidor entran por `serverCompletions()` (labels, `kind` → keyword/member/helper, `detail`) y se fusionan con `mergeCompletions()` (fuero de `sqlLanguage.ts`, ranking y cap) — es el flujo que ya esta cableado en `CodeEditor.svelte`. Fantasma, Tab/Enter/Escape, indent y KES-56/73/91/93/95 no se tocan: este spike no cambio una linea de produccion, y los gates de abajo lo confirman.
- **Degradacion**: sin binario, `discovery` devuelve `None` → `LspStatus` `noServer`/`gone` → el editor sigue con `language.completionAt` (modulo propio) sin error visible; el mecanismo ya existe desde KES-51.
- **Notas de adaptador para KES-97**: sqls envia columnas con `kind` 5 (hoy pintadas como `member`) y tablas con `kind` 7 (`helper`); (nota: el `insertText` con sugerencia de alias `users AS use` viene de sql-language-server, no de sqls; el adaptador lo ignora e inserta el `label`, que es lo correcto); el `documentation` markdown de sqls no se consume hoy (podria nutrir el hover). Ningun cambio es obligatorio para arrancar.
- **Redis queda fuera**: su completado sigue siendo el modulo propio; `Language::Sql` es el unico que resuelve `sqls`.
- **Distribucion**: hoy `go install`; para release, binario precompilado via goreleaser (43.7 MB) — decision de empaquetado para KES-97/PM.

## Evidencia

- [`spike-kes-96-evidence/transcript.md`](./spike-kes-96-evidence/transcript.md) — comandos y salida reales: instalaciones, fixture SQLite, 4 sesiones LSP de `sqls` y 2 de `sql-language-server`.
- [`spike-kes-96-evidence/probe.ts`](./spike-kes-96-evidence/probe.ts) — PoC minimo: cliente stdio generico (initialize/didOpen/completion) que importa **el adaptador de produccion** (`serverCompletions` de `src/lib/lspCompletion.ts`) y traduce la respuesta del LSP al formato de ofertas del popup. No es codigo de produccion y queda fuera de `src/` (ningun gate lo compila).

## Gates (2026-12-12, rama `spike/kes-96-sql-lsp`)

Cada gate en su cgroup capado y en serie, `free -h` antes (8.4 GB disponibles minimos):

| Gate | Resultado |
|---|---|
| `npm test` | **553/553 pass**, 0 fail (12.1 s) |
| `npm run build` | **verde** — `✓ built in 2.12s` |
| `npm run check:ts` | **verde** — `tsc --noEmit` sin errores |
| `npm run check` | **verde** — `svelte-check found 0 errors and 0 warnings` |
| `cargo fmt --check` | **verde** — exit 0 (sin cambios Rust; el resto de la baseline cargo la corre el tester en KES-97) |

## Decision

**Elegido `sqls`** (MIT, Go, hijo stdio, MySQL/MariaDB + SQLite, offline, probado aqui con completado real sobre `SELECT ... FROM ... WHERE ...` y sobre la lista del `SELECT`). `sql-language-server` queda como plan B si apareciera un motivo para preferir Node, pero su version instalable de hoy no cubre los casos que fallan. Si KES-97 acepta, la decision se promueve a `docs/adr-015-sql-lsp.md` siguiendo la convencion de los ADR en ingles.
