# Harness changelog

Record of changes to AGENTS.md, `.opencode/agents/*` and harness config. Maintained by the `meta` agent.

## 2026-09-23 — v4: uniform informative-command (read-only) shell allowlist for all 6 agents

- **Permissions** (requested by user: "dales permisos a los agentes para comandos informativos"): every agent frontmatter — pm, desarrollador, tester, reviewer, git-manager, meta — now carries the same read-only diagnostic `shell` allowlist: `ls`, `cat`, `echo`, `pwd`, `which`, `find`, `grep`, `rg`, `head`, `tail`, `wc`, `date`, `uname`, `true`, `ps`, `ss`, `systemctl status|is-active|is-enabled`, read-only `git status|branch|diff|log|show`, and toolchain `--version` probes (`cargo`, `rustc`, `node`, `npm`, `python3`, `sqlite3`, `mysql`, `redis-server`, `git`). The `shell`/`read` fallback stays `ask` (never `deny`); `edit: deny` kept for reviewer/git-manager. No state-mutating commands, no blanket `bash -c`/`sh -c` grants.
- **Why uniform**: one documented list keeps permissions auditable and avoids role-dependent surprises when any agent runs diagnostics. Role-specific extras preserved: `gl *` (reviewer, git-manager), `git *`/`gh *` (git-manager), `git *` (meta). Pattern semantics verified against https://opencode.ai/v2/docs/permissions (a `shell` pattern ending in ` *` also matches the bare command, so `cargo --version *` covers bare `cargo --version`).
- **AGENTS.md**: added the informative-command policy bullet under "V2 permission gotchas" (list, read-only rule, role extras, mention of the ` *` matching rule).
- Before this change: pm/desarrollador/tester had only `ls`/`echo`/`cat`; reviewer had `git status|branch|diff|log|show`, `gl`, `grep`, `rg`, `ls`, `echo`, `cat`; git-manager had `git *`, `gh *`, `gl *`, `ls`, `echo`, `cat`; meta had `git *`, `cat`, `ls`, `echo`, `find`, `which`.

## 2026-09-23 — v3: agent frontmatter YAML fix + `ls`/`echo`/`cat` permissions

- **Frontmatter YAML fix (registration bug)**: `description:` values containing `: ` (colon+space) in `desarrollador.md` and `reviewer.md` were parsed by YAML as mappings, so both agents failed to register and were not spawnable subagents despite the files existing. Both values are now double-quoted; verified all 6 agent frontmatters parse with `yaml.safe_load`.
- **Permissions**: per user request, all 6 agents (pm, desarrollador, tester, reviewer, git-manager, meta) were granted `shell` allow rules for exactly `ls`, `echo`, `cat` (reviewer already had `cat`, meta already had `ls`/`cat` — only the missing ones were added). Existing permission structures kept intact: reviewer/git-manager stay read-only (`edit: deny`), `shell`/`read` fallbacks remain `ask` (never `deny` — per the known-good V2 patterns).
- **AGENTS.md**: added a bullet under "V2 permission gotchas" documenting the YAML `: ` quoting rule to prevent regression.
- **Why**: (a) fixing registration makes `desarrollador` and `reviewer` actually runnable as subagents; (b) the user asked to let every agent use the basic inspection commands `ls`/`echo`/`cat` without permission prompts.

## 2026-09-23 — v2: tracker migration BACKLOG.md → backlog.json

- **BACKLOG.md deleted** and replaced by `backlog.json` at repo root (JSON tracker, Spanish fields, `_meta` block with schema rules). Single source of truth for work.
- Ticket prefix `DBV-N` → `KES-N`. Task fields: `id`, `nombre`, `descripcion`, `estado`, `prioridad`, `fecha_inicio`, `fecha_fin`, `commit`, `criterios_aceptacion`. States `Todo`/`Doing`/`Review`/`Done`; `pm` owns creating entries and writing descriptions/acceptance criteria; any agent may change `estado`; the executor fills dates and `commit`.
- AGENTS.md and all agent prompts (pm, desarrollador, tester, reviewer, git-manager, meta) updated to reference `backlog.json`/`KES-N`, including branch convention `feat/kes-N-...` and commit examples.
- Also synced: AGENTS.md §Stack to ADR-001 (Tauri 2 + Svelte; DB v1 = SQLite/MySQL/MariaDB/Redis; Python as external `python3`; SO v1 Linux) and product name `dbvisualizer` → **Kestrel** across agent prompts.
- Why: user decision 2026-09-23 — move the tracker to structured JSON (machine-mergeable, per-task dates and commit hashes) as the project grows.

## 2026-09-23 — v1: harness creation (copied & adapted from Emprende)

- Harness copied from the Emprende project and adapted for **dbvisualizer**, a Rust application to visualize, query and manage databases (inspired by https://www.dbpro.app/).
- **No external issue tracker**: no tracker-manager agent, no tracker permission rules, no tracker mentions anywhere. Work tracking lives in the repo: `BACKLOG.md` is the single source of truth (tickets `DBV-N` with explicit acceptance criteria), owned by `pm`.
- Agents created: `pm` (primary, owner of BACKLOG.md), `desarrollador`, `tester`, `reviewer`, `git-manager` and `meta` (harness maintainer). V2 permission frontmatter kept from the Emprende harness — known-good patterns: `effect: ask` (not `deny`) for `shell`/`read` fallbacks; `edit: deny` + read-only shell allows for `reviewer`/`git-manager`; diagnostic shell allows for `meta`.
- **Rust + databases specific**: toolchain baseline `cargo build` / `cargo run` / `cargo test` / `cargo clippy --all-targets --all-features -- -D warnings` / `cargo fmt --check`; DB crate context (`sqlx`, `tokio-postgres`, `rusqlite`, `mysql*`) with decisions recorded in `docs/`; UI approach undecided (Tauri vs egui vs web) per `IDEAS.md`.
- **Git remote: not configured yet** (user to decide); `git-manager` works locally and hands GitHub issue triage to `pm` for `BACKLOG.md` once a remote exists.
- Auto-maintenance: mode `propose` (meta asks approval before editing); `meta` is the only agent authorized to edit the harness.