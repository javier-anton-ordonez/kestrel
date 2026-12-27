# AGENTS.md

## Repository rules

- **English for the harness**: agents and technical harness documentation communicate in English (saves tokens and keeps coherence). The product/domain language may stay in Spanish; only agent communication and harness technical docs are in English.

## Code style — comments

**Zero comments in the body of code.** No comment is written inside a function body or mid-code — not to explain a line, not to narrate a change, not to mark a section. If the code cannot be understood, the fix is to rewrite it: rename, extract, split, delete. Commenting confusing code hides the problem instead of solving it; a comment is paid for by every future reader, including the ones who skip it.

- **The only inline comment admitted is a TODO** that records genuinely pending work, has no ticket yet, and names the ticket it belongs to (e.g. `// TODO: wire the KES-N key browser, then drop MAX_KEYS_LISTED.`). Everything else inline — restating the code, change narration, ticket banners, section dividers, commented-out code — is out.
- **No commented-out code.** Delete it — `git log` remembers it. A parked dead block hides the behaviour that is actually live.
- **No change narration, ticket banners or decorative rules.** No `// KES-5: ...` headers, no `/* ---- section ---- */` or `// ----` dividers. Ticket traceability belongs in the **commit message** and `backlog.json`, never in the source. Do not add more, and remove it in code you touch. It is a small, bounded debt, not a sweep — measured **statically** with `git grep` over the `main` tree (`94a1a79`; every figure here is a grep census, none is a runtime tally): **168** lines mention a ticket id under `src/`, `src-tauri/src/` and `src-tauri/tests/` (`git grep -E 'KES-[0-9]+'`) — **115** are `//!`/`///` docs, **16** are plain inline `//` banners and **37** are string data / UI copy. Of the **16** banners (`git grep -E '^\s*//[^/!].*KES-[0-9]+'`): **4** sit in function bodies (`config.rs:1343`, `python.rs:779` & `:868`, `test_env.rs:53`) and **12** are file-header lines in **8** files, which the rule protects (`QueryExplorer.svelte:2`, `:3`, `:9`, `QueryWorkspace.svelte:3`, `VaultDialog.svelte:2`, `vaultFlow.ts:1`, `connectionFilter.test.ts:1`, `recentsFlow.test.ts:1`, `lspSqlFlow.test.ts:1` & `:4`, `schemaTreeCopy.test.ts:2`–`:3`). Decorative dividers, same census: **1** `// ----` pair (`queries.rs:701`/`:703`) and **9** `/* ==== */` section blocks in `src/app.css`. The earlier anchors were accurate for their own commits (`337394e`: 77 ticket-id lines — 50 docs / 8 banners / 19 string copy — **2** divider pairs, `config.rs` holding one of them, and 10 `app.css` blocks; `89bafba`: 87 ticket-id lines — 54 docs / 10 banners / 23 string copy — **1** divider pair and 9 `app.css` blocks), and each figure here was re-measured at its own anchor rather than inherited; none of this is a sweep target.

**This does not forbid documentation**, which is expected wherever it carries information the code cannot state about itself:

- The file-header block: the documentation comment at the top of a file saying what the file owns — e.g. `DataGrid.svelte`'s header, which explains the race between a background read and an in-flight write.
- ADRs and design notes in `docs/` (`adr-001-stack.md` … `adr-007-import-export.md`).
- Module-level docs (`//!`) saying what a module owns and pointing to its ADR — e.g. `db/redis.rs`, `db/connector.rs`.
- `///` doc comments on public items and contracts — e.g. the KES-3 config contract in `config.rs`, or why the `Connector` trait requires `Send` (`db/connector.rs`, rationale in `adr-002-connectors.md`).
- Security notes where a wrong implementation is a vulnerability (credential handling, path traversal, `SCAN` never `KEYS` because `KEYS` blocks the Redis server).

Good / bad:

```rust
// Bad: an inline comment in the body. The rule admits only a TODO here; this
// reason belongs in the file header, a //! module doc or an ADR instead.
fn list_keys(conn: &Conn, pattern: &str) -> Result<Vec<String>> {
    // SCAN is cursor-based and incremental; KEYS would block the server for the
    // whole keyspace, so the listing is bounded by MAX_KEYS_LISTED instead.
    …
}

// Good: the only inline comment the rule allows — pending work naming its ticket.
fn list_keys(conn: &Conn, pattern: &str) -> Result<Vec<String>> {
    // TODO: wire the KES-N key browser, then drop MAX_KEYS_LISTED.
    …
}
```

`cargo clippy` / `cargo fmt` are the floor, not the ceiling: green tooling does not excuse a comment that adds nothing.

*Footnote — a separate failure, KES-19.* A CSS comment placed between `</script>` and the markup rendered as literal text in the UI (hotfix **KES-19**, commit `91fa717`). Recorded because it is **not** the failure the rule above is about: nothing there was expensive to read — a comment sat in a position the build did not expect, so the bundler emitted it into the DOM as text. That is a placement/delivery hazard specific to comments inside injected `<style>`/`<script>` blocks, and it is worth knowing when you write one there. The rule above is about reading and maintenance, and rests on the noise and the stale banners, not on this incident.

## Work tracking — backlog.json (in-repo, no external tracker)

All work in this repository is tracked **in the repo** in [`backlog.json`](backlog.json) at the repo root. There is **no external issue tracker** wired in; GitHub Issues will only be adopted if the user later configures a remote.

- `backlog.json` is the **single source of truth**. Tickets use the `KES-N` prefix. Task fields: `id`, `nombre`, `descripcion`, `estado`, `prioridad`, `fecha_inicio`, `fecha_fin`, `commit`, `criterios_aceptacion`. Dates are ISO 8601 (`YYYY-MM-DD`); `commit` holds the hash of the commit/push that closes the task. The `_meta` block records the schema rules. Fields/content are in Spanish (product domain language — that is repo data, not harness docs).
- States: `Todo` / `Doing` / `Review` / `Done`. Flow: `Todo` → (desarrollador) → `Doing` → `Review` (reviewer) → `Done`; `tester` verifies acceptance criteria before `Done`.
- The `pm` owns creating entries and writing `descripcion`/`criterios_aceptacion`; **any agent may change `estado`**; `fecha_inicio`, `fecha_fin` and `commit` are filled by whoever executes the task.

**Mandatory rules:**

- Do not create a parallel tracker: if a task is not in `backlog.json`, it is not work yet — ask the `pm` to add it.
- Before a task starts, its entry must have explicit acceptance criteria (the `pm` ensures this).
- **Next ticket — the `pm` takes the most important first**: order by priority, highest first (`P0` > `P1` > `P2`, and `P3` if a ticket carries it); on a tie in priority, take the **oldest** ticket (lowest `KES-N` / earliest `fecha_inicio`). An explicit instruction from the user overrides this rule.
- **Merge instead of create**: when the user brings something new that belongs in the backlog, the `pm` does **not** create a new ticket by default. First look among the **open** tickets for one that is similar or does similar things and **edit it** (widening `descripcion` / `criterios_aceptacion`); if no open ticket fits, look at the **closed** ones — if a similar one exists, **reopen it** (set `estado` back to `Todo`) and adjust its task text; only **create a new ticket** when **no** existing ticket (open or closed) is similar. Similarity is the `pm`'s judgement, and the user's explicit instruction always wins.

## Execution requirements

- **OpenCode account (free, no card)**: harness subagents require an OpenCode session (`/connect` → OpenCode). Without an account, the free tier of Console blocks child sessions with `OpenCode's free tier can only be used from within OpenCode` and no subagent (pm, desarrollador, tester, …) starts. The `*-free` models allow subagents at no cost.
- **Optional — GitHub Copilot** (`/connect` → GitHub Copilot, Free/Pro plan): provides classic models (e.g. `github-copilot/gpt-4.1`, registered in `opencode.json`) usable as the main session model (not as a subagent model).
- **Heavy jobs run capped and one at a time — an uncapped build takes the whole session down**: systemd-oomd killed this session three times on 2026-10-16, each time with a cargo/node build left unbounded (`12:07:28`→`12:07:29`: **52** procs, 11.7G memory + 11.2G swap peak; `12:40:55`→`12:40:56`: **64** procs, 11.6G + 10.6G; `12:47:26`→`12:47:27`: **68** procs, 12.4G + 9.7G — from the `systemd-oomd` journal of that day). So every cargo/clippy/node job runs inside its own cgroup — `systemd-run --user --scope -p MemoryMax=4G -p MemorySwapMax=2G <cmd>` for cargo/clippy, the same shape with `-p MemoryMax=2G -p MemorySwapMax=0` for node — never a bare `cargo test`. Check `free -h` first and do not start below ~2.5 GB available. **One heavy child at a time**: never chain (`cargo test && npm test`), never two agents building at once; the full baseline runs **once per ticket**, owned by the `tester` gate, and if no Rust file changed you do **not** re-run cargo — you name who ran it green and at which commit. `/tmp` is tmpfs (RAM-backed), so keep build spill off it: `TMPDIR="$PWD/target/tmp"`. **The owner's line — cap the terminal, not a command**: `systemd-run --user --scope -p MemoryMax=8G -p MemorySwapMax=4G --unit=opencode-capped kitty`, then run `opencode` inside that window (sessions are persisted, so `opencode -c` re-attaches the last one, `-s <id>` a specific one — nothing is lost). It caps the **whole window scope** — kitty, its shell, opencode and every build they spawn (verified: the background `opencode serve --service` that runs the tools lives in the owner's `kitty-32959-0.scope`, which today carries `MemoryMax=infinity`) — so a runaway build dies *inside* the terminal and the opencode session survives, instead of `systemd-oomd` killing all **52**–**68** processes of the scope as on 2026-10-16. Plainly, both halves: the memory cap is what kills the runaway (it OOM-kills within the cgroup: a probe capped at 100M and pushed past it dies as `The kernel OOM killer killed some processes in this unit`, exit 137), and the swap cap is what stops the box grinding through swap instead of dying cleanly — 8G + 4G = 12G sits above one capped cargo (4G + 2G) and below the ~27G where `oomd` fires (90 % of 15G RAM + 15G swap). What it does *not* cover: a scope the owner did not start in that window, and any single command's overshoot below 12G. Agents keep bounding one command instead — `systemd-run --user --scope -p MemoryMax=4G -p MemorySwapMax=2G sh -c 'TMPDIR="$PWD/target/tmp" cargo test 2>&1 | tail -40'` — that is one *command*, not the scope, so it bounds a single run the way the rule asks and nothing about the terminal holding it. Honest limit: this caps the blast radius (*the kernel kills the capped job, not your session*), it is not a sandbox, and it cannot enforce "one at a time" across agents — that part is discipline.

## Multi-agent harness

Agents live in `.opencode/agents/`. Roles:

- **pm** (main orchestrator, `primary`): plans, prioritizes, decides which agent does what and when, unblocks loops. Owner of `backlog.json` (creates entries, writes descriptions and acceptance criteria).
- **desarrollador**: implements Rust and Svelte/TS code, creates the branch and commits for its own ticket.
- **tester**: writes/runs tests and verifies acceptance criteria.
- **reviewer**: read-only gate (diff, security, quality). Never edits code.
- **git-manager**: repo mechanics (branches, push, PRs) and GitHub issue triage handed to `pm` for `backlog.json`.
- **meta**: harness maintainer. **Only** authorized to edit `AGENTS.md`, `.opencode/agents/*` and harness config.

**Dead subagent → resume from its stop point, or relaunch from scratch.** When a subagent dies mid-task — credit limit (`Free usage limit reached`), crash, lost session, any cause — the relaunching agent (normally `pm`) must **not estimate** where it left off on its own. Pick the branch by how clear the history of the run is:

- **Clear history of the stop point** — a partial report, or verifiable traces, stating which gates it ran and with what numbers, what it restored, and what it was doing when it died: **continue from that exact pending step.**
  - **Paste that history into a new prompt**: what was already done with its results, what was restored, and the step it died on. Never a bare "continue where you left off" — the pasted history is what makes the resume safe, not the old session.
  - **Verify the repo against the history first**: `git status` / `git log`, and that everything it claimed to restore is actually restored (revert present, scratch files gone, branch state as claimed). Where the repo contradicts the history, that point is unknown → treat it under the from-scratch branch below.
  - Resume exactly at the pending step; do not redo the steps the history shows as done.
- **No clear history of what it left** — no usable partial report, or one that cannot be matched to repo state: **relaunch from scratch.**
  - **Discard the partial report** (if one exists): it is an interrupted run, not a verified resume point, and treating it as one skips steps silently.
  - **Write a new, complete prompt from the beginning**: same as a fresh spawn — ticket id, acceptance criteria, baseline commands — never a "continue from step N" prompt.
  - **Verify repo evidence first**: if the task could have left traces (commits, files, branches), check them with `git status` / `git log` before relaunching so the fresh run doesn't duplicate work — but trust only what is actually in the repo. No evidenced progress in the repo = assume zero progress, no exceptions.

Any GitHub→backlog intake (only if a remote is configured later) is unidirectional and goes through `pm` — never into a third-party tracker.

**`.opencode/agents/<role>.md` is the single source of truth for a role.** Do not duplicate a role as an OpenCode *skill*: `.agents/skills/` and `.claude/skills/` are auto-discovered project sources (the ID comes from the path, not the frontmatter `name`), so a copy there is loaded and advertised to the model as a second, parallel definition of that role — and it rots silently, since nothing derives it from the agent. A skill is for reusable *task* knowledge (how to cut a release, how to run a migration), not for re-describing a role that already has an agent. If a duplicate of an existing role shows up, that is drift: report it to `meta` (or `@meta`) instead of editing it.

## Stack — Rust + Svelte/TS + databases

- **Language**: Rust. Toolchain baseline (must stay green on every task):
  - `cargo build`
  - `cargo run`
  - `cargo test`
  - `cargo clippy --all-targets --all-features -- -D warnings`
  - `cargo fmt --check`
- **Frontend baseline** (Svelte/TS — same rule: green on every task that touches `src/`):
  - `npm test` — unit tests of the pure modules (`node --test`, no browser, no DOM). Needs **Node ≥ 22.18** (native TS type stripping; `package.json` pins no `engines`, so an older Node breaks the suite).
  - `npm run build` — `vite build`.
  - `npm run check:ts` — `tsc --noEmit` over `src/**/*.ts`.
  - `npm run check` — `svelte-check`; the **only** gate that type-checks `.svelte` components, because `tsc` cannot parse them. A ticket that requires only `check:ts` leaves the components unchecked.
  - A ticket touching `src/` must list the frontend baseline in its `criterios_aceptacion` (that text belongs to the `pm`). If it doesn't, ask the `pm` to add it — a green cargo-only run is not "baseline verde".
- **Frontend tests**: testable logic lives in a plain module next to its test (`src/lib/gridState.ts` + `src/lib/gridState.test.ts` — the KES-5 precedent), using `node:test` + `node:assert`. Components stay thin: anything verifiable without a webview belongs in a module, not in a `.svelte` file.
  - **Gotcha — the `test` glob must be quoted and recursive**: `node --test "src/**/*.test.ts"`. npm runs scripts through `sh`, where an unquoted `**` collapses to a single level, and a non-recursive glob (`src/lib/*.test.ts`) makes subdirectory tests disappear *silently* — a green run that proves nothing. After adding a test file, check that the reported test count went up; if it didn't, the runner isn't picking the file up.
- **Test loop vs baseline gate — dev machines are slow**: while working, run only the tests the change can break; the full suite runs **once at the end**, and the baseline lists above stay exactly what must be green. Rust: `cargo test --lib <filter>` (the lib's unit tests — **143** today, counted statically as `#[test]`/`#[tokio::test]` attributes under `src-tauri/src` with `git grep -c -E '#\[(tokio::)?test\]'`, not a runtime tally) or `cargo test --test <file> <filter>`. The trap: a bare `cargo test <filter>` saves nothing, because cargo still builds and links **every** test executable of the workspace — **19** today (the lib `kestrel_lib`, `src/main.rs` and the **17** files under `src-tauri/tests/`, counted from the tree), and that linking is what drags the machine. Run it capped and alone (see the capped heavy-job rule above). Frontend: `node --conditions=browser --test src/lib/<file>.test.ts`; `--conditions=browser` is **required** (without it Svelte resolves its server build and component tests fail), and `npm test -- <file>` does **not** narrow the run — it appends to the script's quoted glob. The full `npm test` is ~6 s (its **28** `*.test.ts` files hold **323** `test(`/`it(` call sites, counted **statically** with `git grep -E '^\s*(test|it)\(' main -- src`; that is a call-site count, not the runtime tally node prints), so it is the Rust side that needs this. Commands run from the repo root: it is a cargo workspace (`members`/`default-members` = `src-tauri`) and the lockfile is the **root** `Cargo.lock`, so a root lockfile change is normal, not drift.
- **UI**: Tauri 2 (webview) + Svelte frontend (TypeScript) — decided in `docs/adr-001-stack.md`; record further decisions in `docs/`.
- **Database access in v1**: `rusqlite` (SQLite, bundled), `mysql` (MySQL/MariaDB), `redis` (Redis) — chosen in the KES-2 spike, rationale in `docs/adr-002-connectors.md`. PostgreSQL/MSSQL/MongoDB/ClickHouse are out of v1.
- **Python**: external `python3` subprocess for "serverless" scripts (no `pyo3` embedding in v1).
- **SO v1**: Linux (crate `kestrel`, renamed from `dbvisualizer` in KES-1).
- **Git remote: configured** — `origin` → `https://github.com/javier-anton-ordonez/kestrel.git` (public, default branch `main`; verified 2026-12-27). `git-manager` pushes branches and opens PRs with `gh`; nothing goes to `main` without review.

## Harness self-maintenance

- **No agent edits `AGENTS.md`, `.opencode/agents/*` or harness config except `meta`.** If an agent detects drift (stale toolchain commands, MCP tool renames, new remote, outdated conventions), it reports it or invokes `@meta`.
- `meta` verifies against real sources before any change (git remote, cargo/rustc, MCP list, config); never guesses.
- The **mode** is read from `.opencode/selfupdate.json` (`mode` key):
  - `propose` (current): `meta` presents the change to the user and waits for approval.
  - `auto`: `meta` applies changes itself and records each change in `.opencode/CHANGELOG.md` (date, what, why), then summarizes.
- Any session may ask to "update the harness / AGENTS.md" and `meta` will audit and propose changes.

## OpenCode config

- `opencode.json` (project): registers extra models from the `github-copilot` provider (`gpt-4.1`, `gpt-4o`, `gpt-4o-mini`) for use as the main session model. Subagents use `opencode/*-free` models; config-registered models do not resolve as subagent models. The same file also carries the project-wide `permissions` array (see the Shell permission model below).
- Gotcha: `opencode mcp add` writes an invalid format (`mcp.servers.*`); the correct shape is `mcp.<name> = { type, url, enabled }`.

### V2 permission gotchas (from the Emprende harness, still relevant)

- **`effect: deny` on `shell` (or `read`) breaks subagent spawning** with the misleading error `OpenCode's free tier can only be used from within OpenCode`. Use `effect: ask` instead of `deny` for `shell`/`read` in a subagent's frontmatter. `deny` on `edit`/`execute`/`subagent` is fine.
- **Agent frontmatter `description:` values containing `: ` (colon+space) must be quoted** — YAML parses them as a mapping and the agent fails to register (it stays invisible/spawn-blocked even though the file exists). Quote the value: `description: "..."`.
- **MCP tools are reached through the `execute` runtime** in V2 (Code Mode catalog, e.g. `tools["<server>"]["<tool>"]`). An agent that must use an MCP server needs `execute: allow` — `execute: deny` removes the channel to MCP tools.
- **The background service caches the tool catalog at startup.** After auth/config changes (e.g. `/connect`, `/mcps`), restart it (`opencode service restart` or `/service restart` in the TUI) so sessions/subagents see fresh MCP tools. `opencode run --standalone` spawns a fresh server and is a reliable way to test.
- **Shell permission model — allow-default + narrow deny list** (v5, requested by user 2026-09-24). Non-destructive commands run without prompting; destructive ones are blocked or prompt once. The model lives in `opencode.json` → `permissions` (applies to every agent and the main session), **not** in agent frontmatters:
  - First rule `shell "*" → allow` pins the project default. Rules combine in order, **last match wins**; evaluation order: base policy → user-global config → project `opencode.json` → agent frontmatter. The explicit project allow also wins over any user-global `* → ask`.
  - Then a **deny list** (the safety net) for destructive/state-mutating commands: privilege escalation (`sudo`, `su`, `pkexec`, `doas`), ownership/perms (`chown`, `chmod` — with `chmod +x *` carve-out), file teardown (`rm`, `rmdir`, `unlink`, `mv`, `mvdir`, `dd`), disk ops (`mkfs*`, `fdisk`, `parted`), power (`shutdown`, `reboot`, `poweroff`, `halt`), user/system mutation (`crontab`, `passwd`), systemd mutation (`systemctl start|stop|restart|reload|enable|disable|mask|unmask|kill|poweroff|reboot|halt|suspend|hibernate|kexec|isolate|set-default|emergency|rescue`), sysv services (`service * start|stop|restart|reload|force-reload`), docker destruction (`docker rm|rmi|stop|kill|volume rm`, `docker * prune *`, `docker compose down`, `docker-compose down`), git destruction (`git reset --hard`, `git clean` — with `git clean -n*` / `--dry-run*` carve-outs —, `git checkout -B`, `git push --force|-f|--force-with-lease`, `git branch -D`, `git stash drop|clear`), package teardown (`cargo clean|uninstall`, `npm uninstall|remove|rm`, `pip|pip3|python -m pip|python3 -m pip uninstall`), and redirections to system dirs (`* > /etc|/usr|/var|/root/*`, `* >> …`, `tee * <dir>/*`).
  - **`ask` rules (prompt once; "Allow always" saves a project-scoped allow)**: `docker run` (containers are used for DB tests, but mounts/privileged mode make it prompt), the `kill -9`/SIGKILL family (SIGKILL could kill the OpenCode background service; TERM/INT stay allowed), `git push --delete`/`-d` (deletes remote branches — git-manager's cleanup once a remote exists). Saved approvals **never** override a configured `deny`.
  - **Escalation**: a workflow that genuinely needs a denied command is reported (to PM/user) and `meta` adds a precise carve-out placed after the corresponding deny. Pattern-level `deny` does **not** break subagent spawning — only a top-level `shell: deny` / `read: deny` effect in a frontmatter does (never add that).
  - **`rm` carve-out for throwaway scratch files** (escalation from tester + desarrollador, 2026-09-26; extended to the frontend by the reviewer, 2026-09-28): agents may delete their own probe files with `rm src-tauri/tests/qa_*`, `rm src-tauri/tests/zz_*`, `rm src/lib/zz_*`, `rm src/lib/qa_*` and `rm /tmp/opencode/*` (no flags). The `src/lib/` rules also cover nested probe files at any depth (`src/lib/components/zz_x.ts`, `src/lib/components/python/zz_x.ts`) — pass the **concrete path**, not a shell glob, so it is not left to zsh to expand. Anything else — `rm -f`, `rm -rf`, `rmdir`, `unlink`, or `rm` on any other path (e.g. a real `src/lib/gridState.ts`) — stays denied and must be escalated or asked of the human. Naming a scratch file `qa_*` / `zz_*` is the convention that keeps it self-cleanable.
  - **Limitations** (the deny list is an accident/autopilot safety net, **not** a security sandbox): any agent with `edit` + `execute` can script arbitrary host commands (`bash script.sh` is allowed), and `shell` runs with the host user's filesystem/process/network authority. Redirection denies are best-effort (they only match if the shell scanner produces the full compound text; `~` is not expanded in shell resources). Informative commands need no rules anymore — the default covers them.
  - Matching note: a `shell` pattern ending in ` *` also matches the bare command (V2 matching rule, see https://opencode.ai/v2/docs/permissions).