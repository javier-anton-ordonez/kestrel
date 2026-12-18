# ADR-015 — `sqls` as Kestrel's SQL language server (KES-97)

**Status:** accepted (chosen with evidence by the KES-96 spike, integrated by KES-97)
**Date:** 2026-12-13 (§ Packaging added by KES-101, 2026-12-17)
**Ticket:** KES-97 — client side of [ADR-014](./adr-014-lsp-client.md); spike: [spike-kes-96-sql-lsp.md](./spike-kes-96-sql-lsp.md); packaging and the live MySQL suite: KES-101

## Context

KES-96 evaluated SQL language servers against the case KES-91 could not solve by
hand (columns in a `SELECT` list, columns in `WHERE` of the referenced table) and
chose **`sqls`** (MIT, Go, v0.2.48): the only candidate that answers real,
useful completion on this machine for both v1 SQL engines (MySQL/MariaDB via the
go-sql-driver protocol, SQLite via `sqlite3`), offline at runtime, as a stdio
child process — exactly the shape ADR-014's client already manages. The rejected
rival (`sql-language-server`) ships an installed artifact that returns no
columns at the failing positions and whose clean install is broken by dependency
rot.

Integrating it raises three questions the spike left to KES-97:

1. **Configuration.** `sqls` completes against *its own* database connection, so
   it must be told which connection Kestrel is bound to. Its config file
   (`sqls.yml`) carries a **DSN with the password** — a second on-disk copy of a
   credential that already lives in `connections.json`.
2. **Degradation.** A server with its own DB connection can fail in ways the
   Python server cannot: its binary may be absent, its process may die, and its
   database may be down while the process is perfectly healthy. None of that may
   cost the user the popup.
3. **Who speaks in the popup.** ADR-014 fused server + Kestrel's own list
   (`mergeCompletions`, server first). With a SQL server that actually knows the
   schema, the nvim model applies: while the server is alive *it* is the offer.

## Decision

### 1. `sqls` is the SQL candidate, resolved on the PATH

`discovery.rs` resolves `sqls` for `Language::Sql` (the `sql-language-server`
candidate is gone). The discovery contract is unchanged: PATH is a parameter,
the first executable candidate wins, nothing found is `NoServer` — reported,
never papered over.

### 2. The `-config` argument is built at plan time, never in `lsp.json`

`ServerCommand.args` is `Vec<String>` (owned, not `&'static str`) because the
argument only exists once a connection is bound. `LspBridge::plan` appends
`-config <config dir>/sqls.yml` to the discovered command for SQL. The user's
override file (`lsp.json`, ADR-014 §4) still wins when it names a server, and
Kestrel never writes `-config` into it: the override is the user's file, and the
generated config is Kestrel's — two files, two owners.

### 3. The generated `sqls.yml` is a credential with a bound lifecycle

`lsp::sqls_config` renders the file from the active `ConnectionEntry`:
`driver: sqlite3` + file path for SQLite, `driver: mysql` +
`user:pass@tcp(host:port)/db` (go-sql-driver DSN) for MySQL/MariaDB, quoted as
one YAML scalar so metacharacters in a password survive. Redis renders nothing —
it has no SQL server.

Because the DSN is a second copy of the password:

- it is written **`0600`**, permissions applied before the body, so a
  pre-existing file never holds the new DSN while readable by others;
- it is **regenerated on every bind**, so the file always describes the
  connection active now;
- it is **deleted on unbind and in `stop_all`** — the connection change and the
  app's closing hook (`lib.rs` `ExitRequested`) — so leaving the connection or
  the app takes the credential off the disk;
- a **crash or a `SIGKILL`** skips both of those deletions — the closing hook
  never runs — so the file stays on disk, still `0600`, holding one credential
  for a connection that is no longer bound, until the next `bind` regenerates or
  removes it. The weaker copy is the other one: `connections.json` is written
  through the umask (`0644`), readable by every account on the machine.

The rationale lives in the `sqls_config` module header.

### 4. Degradation: no config, no launch; anything else, the fallback answers

**On the discovery path**, `plan` launches `sqls` **only** when the generated
config is ready: no bound connection, Redis, or an entry that cannot name its
database all plan `NoServer`, and the editor keeps answering from Kestrel's own
source. The user's override (`lsp.json`, §2) is not on that path: when it names
a server, `plan` returns it as it stands, so the override can launch `sqls`
**without `-config`** — Kestrel writes neither the override nor its arguments,
and a launch without Kestrel's config is the user's own file speaking. Once the
server is running, a dead binary or a dead process surfaces as `Gone` on the
status line (ADR-014 §7/§8, already implemented), and a healthy `sqls` whose own
database is down answers an empty list or an error, which the bridge turns into
`server: []` — never a failing call. In every one of those states the popup falls
back to `sqlLanguage.ts` with no visible error.

### 5. The popup is a layer over the server while it is alive (nvim model)

New `popupOffers` in `src/lib/lspCompletion.ts`: while `LspStatus` is `running`
and the server answered with items, its list **is** the offer — in its order,
capped by the popup's `POPUP_MAX`, with neither Kestrel's own list nor the
keyword floor mixed in. The moment the status is not `running`, or the server
answered nothing, the two sources that were the whole list before it existed
take over (`mergeCompletions` with `server: []`). Labels, ghost, Tab/Enter/
Escape and the indent contract are untouched; the proprietary ranking
(KES-73/91/93/56) is what the fallback path keeps serving.

## Packaging

**Decision: a pinned `go install`, never an artifact inside Kestrel's binary.**
`sqls` reaches the user's machine through the Go toolchain, at install time —
not at app runtime, and not bundled in the release:

```sh
go install github.com/sqls-server/sqls@v0.2.48
```

- **Pinned version `v0.2.48`** — the version the KES-96 spike verified
  end to end. `@latest` is not a version: two installs a year apart must speak
  the same protocol, or a "green" integration run proves nothing about what the
  user has.
- **License MIT** ([sqls-server/sqls](https://github.com/sqls-server/sqls)):
  MIT is what would license the rejected bundling (b) — shipping `sqls` inside
  the release redistributes MIT-licensed code. The chosen path only *names* a
  repository to `go install` from, and naming a repository needs no license.
- **Verified on this machine** (KES-101, 2026-12-17): with Go 1.27.4,
  `go install github.com/sqls-server/sqls@v0.2.48` exits 0 and produces the
  43,732,360-byte binary at `~/go/bin/sqls`, which reports
  `sqls version Version:0.2.48, Revision:HEAD` — the same binary the
  `#[ignore]`d live suite drives (`tests/sqls_mysql_live.rs`).
- **Runtime stays offline:** once installed, the only socket `sqls` opens is
  the connection to the user's own database (§1 discovery finds it on the
  `PATH`; a shell without `~/go/bin` needs the `PATH=$PATH:$HOME/go/bin` line
  the live test's header documents).

Alternatives rejected:

- **(a) Download pinned + checksum at first run:** needs a hosting channel
  (this repo has no configured remote yet), a network call from the app on
  first use, and a checksum-distribution story to keep that download honest —
  three moving parts to replace a toolchain the target audience already has.
  Revisit only if a non-Go audience appears.
- **(b) Release script bundling the binary next to the bundle:** 43.7 MB per
  platform/arch built by CI that does not exist yet (no remote, no pipeline),
  roughly doubling the bundle for a helper process — and a bundled copy goes
  stale the moment the pinned version moves, silently diverging from §1.
- **Embedding the binary inside Kestrel's:** rejected by the ticket — Kestrel
  stays a single Rust binary that discovers `sqls` on the `PATH` (§1), with no
  Go toolchain output unpacked from inside it.

## Consequences

- Redis is untouched: no config, no server, its completion stays Kestrel's own.
- `sql-language-server` is no longer a discovery candidate; it remains only as
  a possible future plan B (see the spike).
- The popup now shows *only* the server's offers when it is alive, so the
  fusion test of ADR-014 was re-pointed at the new contract (server alone while
  alive; fusion is the fallback).
- `tests/lsp_sqls.rs` runs the real `sqls` when it is on the PATH (skips with a
  message when it is not): generated config → `initialize` → `didOpen` →
  `completion` returning a table with `kind` 7. No network.
- KES-101 closed the two items this ADR left open: `tests/sqls_mysql_live.rs`
  drives the whole path against the real MySQL of ADR-002 §4 (`#[ignore]`d and
  opt-in, so the baseline never counts it as passed), its dead-DSN twin in
  `tests/lsp_sqls.rs` pins the database-down degradation deterministically, and
  § Packaging decides how `sqls` reaches a release: pinned `go install`, no
  bundled artifact.
