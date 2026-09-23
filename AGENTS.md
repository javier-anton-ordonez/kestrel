# AGENTS.md

## Repository rules

- **English for the harness**: agents and technical harness documentation communicate in English (saves tokens and keeps coherence). The product/domain language may stay in Spanish; only agent communication and harness technical docs are in English.

## Work tracking — backlog.json (in-repo, no external tracker)

All work in this repository is tracked **in the repo** in [`backlog.json`](backlog.json) at the repo root. There is **no external issue tracker** wired in; GitHub Issues will only be adopted if the user later configures a remote.

- `backlog.json` is the **single source of truth**. Tickets use the `KES-N` prefix. Task fields: `id`, `nombre`, `descripcion`, `estado`, `prioridad`, `fecha_inicio`, `fecha_fin`, `commit`, `criterios_aceptacion`. Dates are ISO 8601 (`YYYY-MM-DD`); `commit` holds the hash of the commit/push that closes the task. The `_meta` block records the schema rules. Fields/content are in Spanish (product domain language — that is repo data, not harness docs).
- States: `Todo` / `Doing` / `Review` / `Done`. Flow: `Todo` → (desarrollador) → `Doing` → `Review` (reviewer) → `Done`; `tester` verifies acceptance criteria before `Done`.
- The `pm` owns creating entries and writing `descripcion`/`criterios_aceptacion`; **any agent may change `estado`**; `fecha_inicio`, `fecha_fin` and `commit` are filled by whoever executes the task.

**Mandatory rules:**

- Do not create a parallel tracker: if a task is not in `backlog.json`, it is not work yet — ask the `pm` to add it.
- Before a task starts, its entry must have explicit acceptance criteria (the `pm` ensures this).

## Execution requirements

- **OpenCode account (free, no card)**: harness subagents require an OpenCode session (`/connect` → OpenCode). Without an account, the free tier of Console blocks child sessions with `OpenCode's free tier can only be used from within OpenCode` and no subagent (pm, desarrollador, tester, …) starts. The `*-free` models allow subagents at no cost.
- **Optional — GitHub Copilot** (`/connect` → GitHub Copilot, Free/Pro plan): provides classic models (e.g. `github-copilot/gpt-4.1`, registered in `opencode.json`) usable as the main session model (not as a subagent model).

## Multi-agent harness

Agents live in `.opencode/agents/`. Roles:

- **pm** (main orchestrator, `primary`): plans, prioritizes, decides which agent does what and when, unblocks loops. Owner of `backlog.json` (creates entries, writes descriptions and acceptance criteria).
- **desarrollador**: implements Rust code, creates the branch and commits for its own ticket.
- **tester**: writes/runs tests and verifies acceptance criteria.
- **reviewer**: read-only gate (diff, security, quality). Never edits code.
- **git-manager**: repo mechanics (branches, push, PRs) and GitHub issue triage handed to `pm` for `backlog.json`.
- **meta**: harness maintainer. **Only** authorized to edit `AGENTS.md`, `.opencode/agents/*` and harness config.

Any GitHub→backlog intake (only if a remote is configured later) is unidirectional and goes through `pm` — never into a third-party tracker.

## Stack — Rust + databases

- **Language**: Rust. Toolchain baseline (must stay green on every task):
  - `cargo build`
  - `cargo run`
  - `cargo test`
  - `cargo clippy --all-targets --all-features -- -D warnings`
  - `cargo fmt --check`
- **UI**: Tauri 2 (webview) + Svelte frontend (TypeScript) — decided in `docs/adr-001-stack.md`; record further decisions in `docs/`.
- **Database access in v1**: `rusqlite`/`sqlx` (SQLite), `mysql`/`mysql_async` (MySQL/MariaDB), `redis-rs` (Redis) — exact crates TBD in KES-2 (ADR-002). PostgreSQL/MSSQL/MongoDB/ClickHouse are out of v1.
- **Python**: external `python3` subprocess for "serverless" scripts (no `pyo3` embedding in v1).
- **SO v1**: Linux. Crate rename `dbvisualizer` → `kestrel` tracked in KES-1.
- **Git remote: NOT configured yet** for this repo (the user will decide). Do not assume a remote exists; `git-manager` works locally until then.

## Harness self-maintenance

- **No agent edits `AGENTS.md`, `.opencode/agents/*` or harness config except `meta`.** If an agent detects drift (stale toolchain commands, MCP tool renames, new remote, outdated conventions), it reports it or invokes `@meta`.
- `meta` verifies against real sources before any change (git remote, cargo/rustc, MCP list, config); never guesses.
- The **mode** is read from `.opencode/selfupdate.json` (`mode` key):
  - `propose` (current): `meta` presents the change to the user and waits for approval.
  - `auto`: `meta` applies changes itself and records each change in `.opencode/CHANGELOG.md` (date, what, why), then summarizes.
- Any session may ask to "update the harness / AGENTS.md" and `meta` will audit and propose changes.

## OpenCode config

- `opencode.json` (project): registers extra models from the `github-copilot` provider (`gpt-4.1`, `gpt-4o`, `gpt-4o-mini`) for use as the main session model. Subagents use `opencode/*-free` models; config-registered models do not resolve as subagent models.
- Gotcha: `opencode mcp add` writes an invalid format (`mcp.servers.*`); the correct shape is `mcp.<name> = { type, url, enabled }`.

### V2 permission gotchas (from the Emprende harness, still relevant)

- **`effect: deny` on `shell` (or `read`) breaks subagent spawning** with the misleading error `OpenCode's free tier can only be used from within OpenCode`. Use `effect: ask` instead of `deny` for `shell`/`read` in a subagent's frontmatter. `deny` on `edit`/`execute`/`subagent` is fine.
- **Agent frontmatter `description:` values containing `: ` (colon+space) must be quoted** — YAML parses them as a mapping and the agent fails to register (it stays invisible/spawn-blocked even though the file exists). Quote the value: `description: "..."`.
- **MCP tools are reached through the `execute` runtime** in V2 (Code Mode catalog, e.g. `tools["<server>"]["<tool>"]`). An agent that must use an MCP server needs `execute: allow` — `execute: deny` removes the channel to MCP tools.
- **The background service caches the tool catalog at startup.** After auth/config changes (e.g. `/connect`, `/mcps`), restart it (`opencode service restart` or `/service restart` in the TUI) so sessions/subagents see fresh MCP tools. `opencode run --standalone` spawns a fresh server and is a reliable way to test.
- **Informative-command allowlist (all agents)**: every agent frontmatter grants the same read-only diagnostic `shell` allowlist — `ls`, `cat`, `echo`, `pwd`, `which`, `find`, `grep`, `rg`, `head`, `tail`, `wc`, `date`, `uname`, `true`, `ps`, `ss`, `systemctl status|is-active|is-enabled`, read-only `git status|branch|diff|log|show`, and toolchain `--version` probes (`cargo`, `rustc`, `node`, `npm`, `python3`, `sqlite3`, `mysql`, `redis-server`, `git`). Everything else falls back to `ask`. Keep the list read-only — never add state-mutating commands; if an agent needs an extra diagnostic command, add it to its role extras (e.g. `gl *` for reviewer/git-manager, `git *`/`gh *` for git-manager, `git *` for meta). Note: a `shell` pattern ending in ` *` also matches the bare command (V2 matching rule, see https://opencode.ai/v2/docs/permissions).