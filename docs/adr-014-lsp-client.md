# ADR-014 — Kestrel as an LSP client, and its own completion source (KES-51)

**Status:** accepted (KES-51, step 3 of the re-framed ticket; the frontend half lands in the step that follows)
**Date:** 2026-10-17
**Ticket:** KES-51 — the editor core this sits behind is [ADR-013](./adr-013-editor-vim-core.md); the manual pass is KES-48

## Context

The boss asked (2026-10-04) that the SQL and Python editors talk to a real
language server instead of only the keyword completion of KES-7/KES-18, and on
2026-10-17 fixed the direction in one sentence: "COmbina la opcion 1 que me has
dado pero muy importante las cosas propias de la libreria que veo que te has
montado de keskel que se vea en python para autocompletar".

Read plainly, that is **two sources**, not one:

- an **external server**, for what Kestrel cannot give itself — above all, Python
  diagnostics and types;
- **Kestrel's own source**, for what no generic server can know — the schema of
  the connection being edited, and the `kestrel` helper API the Python runner
  embeds in every script.

The machine this is built on has no language server installed, and that is not an
edge case to be handled later: it is the state the app is in on a clean system,
so "there is no server" has to be a first-class answer rather than a silent
fallback.

Constraints that shape what follows:

- The UI is Tauri 2 + Svelte (ADR-001) and the editors' core is a pure module
  (ADR-013), so anything the editor *decides* has to be testable without a
  webview.
- Spawning a child process with a bounded lifetime is already the house pattern:
  the Python runner (KES-12, ADR-003) launches `python3` and kills its process
  group, and the editor's LSP child follows the same rules.
- Config lives in one resolved directory (`config::kestrel_config_dir()`, KES-3 /
  KES-17); a second resolution of the same thing is the drift KES-17 already paid
  for.

## Decision

### 1. Kestrel is the client; the server is a child process Kestrel starts

Kestrel speaks JSON-RPC 2.0 over the stdio of an external server it launches:
`initialize` → `initialized` → `textDocument/didOpen` / `didChange` →
`shutdown` / `exit`. The protocol types come from `lsp-types` (0.95) as a direct
dependency of Kestrel, because they are now the *client's* own types;
`sqlparser` stays for Kestrel's own SQL analysis. `tower-lsp` — a server
framework, and what steps 1-2 wrongly built — is gone.

The Rust side of the client is a set of small, separately testable modules under
`src-tauri/src/lsp/`: `framing` (§2), `discovery` (§3), `lsp_conf` (§4), `state`
and `schema` and `completion` and `utils` (Kestrel's own source, §5). No module
of this step opens a process or registers a Tauri command: the transport and the
lifecycle are the next step's, and this one is pure enough to be tested without a
server, a webview or a network.

### 2. Framing is a pair of pure functions

One message per frame: a `Content-Length` header, the blank line the protocol
spells `\r\n\r\n`, and a UTF-8 JSON body.

- `framing::encode(&str) -> Vec<u8>` builds the bytes to write.
- `framing::Decoder` keeps the partial frame between reads (`push` then
  `next_frame`),
  so a message split across two `read`s — the normal case on a pipe — is
  reassembled without the reader having to know anything about framing.
- The header name is matched case-insensitively; a header the client does not
  need (`Content-Type`, anything unknown) is skipped without being decoded.
- Failures are typed and explicit: no `Content-Length`, a `Content-Length` that
  is not a usable number, a body that is not UTF-8. A protocol violation is never
  guessed at, and every error **consumes the bytes it describes**, so the reader
  cannot spin on the same frame forever. What the reader does with the error is
  §8: report it and drop the child.

### 3. Which server, in which order (PATH)

Discovery is per language, in a documented order, over the PATH:

| Language | Order |
| --- | --- |
| Python | `pylsp`, then `pyright-langserver --stdio` |
| SQL | `sql-language-server up --method stdio` |

- **The candidate order decides, not the directory order**: `pylsp` in a later
  PATH entry still beats `pyright-langserver` in an earlier one. The first
  candidate of the language that is present wins, and there is no scoring.
- Only an **executable regular file** counts (the symmetry is followed, so a
  symlink to an executable works). A non-executable file or a directory that
  happens to be called `pylsp` is not a server.
- **Empty PATH entries are skipped** instead of resolving to the working
  directory, so which server Kestrel starts does not depend on where the app was
  launched from.
- `discover(language, path)` takes the PATH as a parameter: the caller reads the
  process PATH, and the tests run against a directory they built, not against
  whatever the machine has installed.
- Nothing found is `None` — the answer §8 reports.

The SQL server is optional in v1: when it is absent, SQL still completes from
Kestrel's own source (§5), which is the part that knows the connection.

### 4. The user's override: `lsp.json`, `version: 1`

`<config dir>/lsp.json` — Kestrel's default path is
`~/.config/kestrel/lsp.json` — lets the user name the server Kestrel must start
for a language, instead of what discovery would pick:

```json
{
  "version": 1,
  "servers": {
    "python": { "program": "/home/me/venv/bin/pylsp", "args": [] },
    "sql": { "program": "/home/me/bin/sql-language-server", "args": ["up", "--method", "stdio"] }
  }
}
```

The language keys are the `Language::id()` values of §3: `python`, `sql`. For a
language the file names, the override decides; for the rest, discovery answers.
An override is taken at its word — Kestrel does not second-guess the path it was
given — so an override that cannot be launched is reported exactly like any
other failed start (§8).

The three rules of the file — the same contract the saved queries of KES-9
follow, and deliberately *not* the one `connections.json` follows:

- **A missing file is the normal case**, not an error: there is no override and
  discovery answers.
- **An unknown `version` is refused, naming the version it found**, and the file
  is never rewritten or "reset". A silent reset would discard a file the user
  hand-wrote that exists nowhere else; this is the KES-9 rule, and the reason it
  differs from `connections.json` (which a user retypes in a minute).
- **Unreadable JSON is a message the UI can show**, never a panic. The same goes
  for an entry that names no program at all.

A language Kestrel does not know yet is kept as written instead of being dropped,
so a future language does not make an existing file unreadable.

### 5. Kestrel's own source, with no server involved

**SQL — the schema of the active connection.** This is the whole reason SQL keeps
a source of its own even when `sql-language-server` is installed: a generic SQL
server does not know which database the editor is looking at, and Kestrel does.
The source is the schema tree the explorer already shows (introspection is not
reimplemented: it comes from the existing `get_schema` command, ADR-004), cached
per `(connection id, catalog, schema)` and stamped with the version it was loaded
for, so a load that finishes after the user switched connection is dropped rather
than overwriting a newer cache. On top of that cache sits the pure analysis of
`completion.rs`: what is being completed (a table reference, a column, a column
after a `.`), which relations the statement under the caret reads from or writes
to (parsed with `sqlparser`, with a token scan for the half-typed statement a
parser cannot accept), and what to offer — tables, views, columns, aliases and
SQL keywords, capped and deduplicated by label.

**Python — the helper API the runner embeds.** A script executed by Kestrel
(KES-12/KES-18) runs with `kestrel.py` and the launcher's globals already in
place, and the editor must offer that API without the user importing anything
they can see:

- the module's public names, `__all__` of `src-tauri/src/python/kestrel.py`:
  `config_path`, `connections`, `find_connection`, `connect`, `sqlite`, `mysql`,
  `redis`;
- the `db` global the launcher injects — `connect(find_connection(<active
  connection>))` — and the methods the object it returns really has: `query`,
  `execute`, `close`, or `query` and `close` on Redis, with their real
  signatures.

The list lives in a pure module, and one of its tests contrasts it against
`src-tauri/src/python/kestrel.py` itself, so the day the helper grows a function
the editor's list fails its test instead of quietly lying. (That module is the
next step's; this ADR fixes the contract.)

### 6. One popup, two sources

Kestrel's own items and the server's items are merged into the same popup, and
**on an equal label the server's item wins** — it is the one that knows the
project. The merge is by label and the result is deduplicated, so a keyword that
both sides offer shows once.

Kestrel's own items carry no `textEdit`: the editor maps the position itself
(`src/lib/lspPositions.ts`, 0-based line/character counted in UTF-16, which is
what the protocol uses and not what a JS string index is) and replaces exactly the
prefix already typed. An item from an external server keeps whatever the server
sent it with.

### 7. Lifecycle

- **Lazy start**: a server is launched when an editor is opened, never at app
  start. An app that spawns processes nobody asked for is a bug, not a feature.
- **Bounded start**: the launch has a timeout; a server that never answers
  `initialize` is a failed start (§8), not a hang.
- **No orphans**: the child is killed — its whole process group, the same way the
  Python runner does it — when the app closes, when the connection changes and
  when the language changes. A child that outlives its editor is a leak the user
  should never have to find with `pgrep`.
- **A big change sends the full text.** `didChange` carries the whole document
  rather than a diff: the editor already has the text, and an incremental diff is
  the kind of arithmetic that silently corrupts a document when it is off by one.
- A server that dies mid-session does not take the editor with it: the state
  becomes the degraded one of §8, and nothing is restarted behind the user's back.

### 8. The honesty rule

Without a server, after a failed start, or after the server has died, the editor
**says so in its status line** — `LSP: no language server found` — and keeps
editing with Kestrel's own completion from §5. Text is never lost, a keystroke is
never blocked, and an absent server is never dressed up as a working one: no fake
empty result, no silent fallback that looks like success. The whole point of
having a source of its own is that the editor has something true to fall back to.

### 9. v1 scope

In: **diagnostics** (`publishDiagnostics` draws the underline in the overlay and
the message under the editor, and both are cleared when the document closes) and
**merged completion** (§6). **Hover** if it turns out to be cheap: the server
answers it and the editor already has a place to put it; it is not a criterion.

Out: **goto-definition, rename, format, code actions and references**. Each is a
real feature with its own contract; none of them is in this ticket, and a
half-wired one is worse than an absent one.

### 10. Commands and events (next step)

The connection binding and a document's open/change are **Tauri commands and
events of Kestrel's own**, never protocol notifications: a language server has no
say in which connection Kestrel is open to. Retiring the server of steps 1-2
removed the `kestrel/connectionChanged` notification it defined; its payload
survives as the plain Rust structure `lsp::state::ConnectionBinding`, which is
what the command will deserialize. The status the editor paints comes from an
event too, so §8 can be honest without polling. The concrete command and event
names are fixed in the step that wires them, and this ADR is updated there.

## History — steps 1 and 2 built the opposite, and this is what survived

Commits `55bb837` and `fd332b5` built Kestrel as a **server**: `tower-lsp`, an
`impl tower_lsp::LanguageServer` in `lsp/server.rs`, thin adapters in
`lsp/handlers/`, and a `kestrel/connectionChanged` notification to bind the
editor to a connection. The ticket asked for a client. The direction was the
PM's and the implementation followed it; the tester found the mismatch on
2026-10-17 and the ticket was re-framed, with the boss's decision above as the
target.

What survived is not a consolation prize: `completion.rs` (the SQL context
analysis of §5), `schema.rs` (the cache fed by `get_schema`) and the state slot
with its versioning guard *are* Kestrel's own source — they were the reusable
half all along, and the server shape around them was the part that was wrong.
What was server-only is deleted: `lsp/server.rs`, `lsp/handlers/`, the
`LanguageServer` implementation and its dependency. `ConnectionChangedParams`, a
notification payload, became the internal `ConnectionBinding`. Three helpers
nothing called and nothing tested — `state::invalidate_schema`,
`state::active_connection` and `utils::is_keyword` — went with them rather than
surviving as an API with no caller; the step that needs any of them writes the
one test that justifies it.

`tower-lsp` leaves `Cargo.toml`; `lsp-types` becomes a direct dependency (0.95),
since the protocol types no longer come re-exported from a framework.

## Consequences

- The ticket's own module documentation pointed at `docs/adr-002-connectors.md`
  for choices that ADR does not make; it points here now.
- Nothing in this step touches `src/`: the frontend contract (position mapping,
  merged popup, status line) lands with the commands that feed it, and until then
  the editors are exactly as KES-37 left them.
- Discovery and the override are decided before the transport exists, so the next
  step wires *what* to run rather than also deciding *where to look*; the two are
  testable today, with a fake PATH and a fake config file, and neither needs a
  server installed.
- Framing a message wrongly is the classic way a JSON-RPC client hangs without an
  error. The decoder is pure and covered by tests for exactly the shapes that
  break in the field (split reads, extra headers, wrong capitalisation, a length
  that never arrives), so the next step's transport has to get the process right
  and not the parsing.
- `lsp-types` is pinned to 0.95 and is now the *only* source of the protocol
  types. A second version would make two `CompletionItem` types distinct and
  fail to compile where they meet, which is the intended failure.
- An override file that names a program Kestrel cannot launch is refused by the
  spawn and reported by §8, not validated twice here: one place decides.

## Manual verification pending

`happy-dom` and unit tests settle none of the following; they are checks for the
real webview and the real machine, and they belong to the app's manual pass
(KES-48):

- With a server installed and with none: the status line says which case it is,
  the editor keeps completing from Kestrel's own source, and no text is lost.
- Real diagnostics: the underline lands on the offending span, the message shows
  under the editor, and both clear when the document closes.
- The merged popup: a label offered by both sources appears once, and the
  server's item is the one that wins.
- The child does not survive app close, a connection change or a language change
  (`pgrep -f pylsp` after each).
- An override in `lsp.json` is picked up without restarting the app, and an
  unknown `version` is refused with its message and the file left untouched.
