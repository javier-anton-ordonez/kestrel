# ADR-014 — Kestrel as an LSP client, and its own completion source (KES-51)

**Status:** accepted (KES-51, the whole re-framed ticket: framing/discovery/override of §2-§4, the child process of §7, Kestrel's own sources of §5, the commands and events of §10, and the frontend half — position mapping, merged popup, status line, diagnostics overlay and the document the two editor panes now name)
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
`shutdown` / `exit`. The **transport does not type the protocol**: it speaks raw
`serde_json::Value` and takes URIs as `String`, so what a server sends arrives as
it was sent and the frontend decides the shape. `lsp-types` (0.95) stays a direct
dependency only for Kestrel's own completion source (`completion.rs`), which
builds `CompletionItem`s for the items no server can know; `sqlparser` stays for
Kestrel's own SQL analysis. `tower-lsp` — a server framework, and what steps 1-2
wrongly built — is gone.

The Rust side of the client is a set of small, separately testable modules under
`src-tauri/src/lsp/`: `framing` (§2), `discovery` (§3), `lsp_conf` (§4),
`client` (the transport and the lifecycle, §7), `state` and `schema` and
`completion` and `utils` (Kestrel's own source, §5). The pure modules of step 3
open no process, and `client` — the one that does — registers no Tauri command
either: that is the following step's.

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
- The caller reads that PATH through the one accessor (`python::path_env`),
  never with `std::env::var` on its own. Under test the accessor waits on the
  shared PATH lock, so a `status()` that has to discover cannot read a PATH a
  test is midway through setting; the production binary takes no lock there.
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
the editor's list fails its test instead of quietly lying.

#### Kestrel's own source (step 5)

Both sources of Kestrel's own therefore live in the `lsp` module and both return
`lsp_types::CompletionItem`, so the editor treats them alike and the merge can
end up in one place. They differ only in what they are allowed to answer:

- the SQL one, `completion.rs`, knows the schema of the active connection and
  answers table references, columns and keywords, as §5 above describes;
- the Python one, `kestrel_api.rs`, knows what the script runner injects and
  answers `kestrel.` (the public names of `python/kestrel.py`), `db.` (the
  connection object's methods — on Redis, `query` takes the command text) and a
  bare line, where it offers the module and the global. Any other qualifier is
  left to the external server and to the keyword floor: an object Kestrel did
  not create is not one it can describe.

The Python list is not kept in sync by hand. Every signature it offers — names,
order and `self` dropped — is contrasted in a unit test against the `def` of the
helper file itself, and the module names against its `__all__`, so a renamed
parameter breaks the test instead of the user's editor.

The fusion with the external server's items happens in the frontend (§6), where
the server wins on an equal label; the module decides only what Kestrel knows.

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

Three invariants make that last rule a property instead of a promise, and they
came out of the reviewer's pass over the bridge (same ticket, 2026-10-20):

- **A failed start is remembered per language.** The `Gone` status with its
  reason is kept in the language's slot, and `lsp_status` and `lsp_completion`
  keep answering with it — not with `stopped`, which would say the opposite of
  what happened — until the user does something explicit: `lsp_stop` or a
  connection rebind clear it. `lsp_open` does **not** clear it and does not
  retry: the editor sends `open` on every typing pause, and retrying behind its
  back is exactly what the rule above forbids. A server that dies mid-session is
  held by the same rule — its session stays and keeps answering `gone`; the next
  start is the user's call.
- **One start in flight per language.** The handshake is synchronous, so while
  one is under way the language is marked in flight: the next `lsp_open` (and
  `lsp_status`) answers `running` with the name of the server that is coming up
  instead of spawning a second one. Should the user stop the language while it
  comes up, the start finishes its handshake and ends itself: a session nobody
  has open any more is torn down, not installed.
- **Every session carries a generation, and the events are checked against it.**
  The `drain` of a session only republishes its `Exited` while that generation is
  still the current one for the language, so the death of a session that was
  stopped or replaced cannot paint `gone` over the `stopped` the user asked for,
  nor over the `running` of the session that took its place.

#### The child, in practice (step 4)

One `LspClient` owns one server, and it is **synchronous on std threads** — the
shape the Python runner already uses, and the reason there is no async runtime in
this process: three pipes, one blocking read each, and a channel. The child is a
`std::process::Command` with the three stdio piped and (Unix) `process_group(0)`,
so its pid *is* the group id. Once `start` returns, four threads hold it:

- a **reader** on the child's `stdout`, feeding `framing::Decoder` and
  dispatching every message it completes;
- a **writer** on `stdin`, fed by a channel, so nothing that sends a request can
  block on the pipe — and when the server stops reading, the channel closes and
  the sender is told instead of hanging;
- a **stderr** drainer keeping the last `MAX_STDERR_LINES` lines, which is what a
  failed start has to show: a server that dies on startup says why there;
- a **supervisor** on `child.wait()`, the only one that reaps the process and
  marks the client gone, so no zombie is left and no waiter hangs.

The handshake is `initialize` with `processId`, `rootUri`, `clientInfo`
(`kestrel` plus the crate version) and exactly the capabilities the client
implements: completion without snippets, **no** dynamic registration of
synchronization, and `workspace/configuration`. It is bounded by the startup
timeout (10 s by default) and its three failures are distinct: a server that never
answers is a `StartTimeout` — killed, and its stderr attached —, one that is
already gone is a `StartFailed` carrying why it went (the exit code when there is
one), and one that answers with a JSON-RPC `error` is a `StartFailed` carrying the
server's own message. Then `initialized`, and the session is up.

**A request from the server is always answered**, because a server waiting on one
does not get on with anything else: `workspace/configuration` gets one `null` per
item asked (Kestrel has no settings to hand out), `client/registerCapability` and
`client/unregisterCapability` get `null`, and anything else gets JSON-RPC's
`-32601`. Kestrel claims only the capabilities it serves, so a well-behaved server
should not ask for the rest — but a client that ignores a request is a client that
hangs a server, which is not the same as not implementing it.

Requests, from Kestrel's side: the response is delivered to whoever waits for that
id, an `error` becomes a refusal carrying code and message, a response with
neither `result` nor `error` is a protocol break (§8), and a response that never
arrives is a `RequestTimeout` (5 s by default). When the child is over, the map of
pending requests is cleared with the status change, so the waiters get an error
and `is_running()` is false for good; nothing after that can panic. `didOpen` and
`didChange` send the whole text, and the version they carry is the client's
business, not the caller's.

Ending it: `shutdown` sends `shutdown` (bounded, the reply is not the point) and
`exit`, waits up to 2 s for the child to leave, and then kills the **whole process
group** — always. The handshake half only happens while the server is still there
to hear it: when it has already died on its own, the supervisor has reaped it and
the status is `Gone`, so `shutdown` skips straight to that same kill, because the
helpers the server forked are still inside the group and nobody else is coming for
them. The kill therefore never depends on `is_running()`, and the one residual
risk this accepts sits in that second case — the group id has outlived its leader,
so between the direct child's death and the kill it could in principle be
recycled, and the kill would then land on a group that is no longer ours. The kill
itself is **one implementation for the whole app**, `child::kill_process_group` —
moved out of `python.rs` so the Python runner and the editor cannot drift.

**Closing the app is a `RunEvent` hook, not `Drop`.** `lib.rs` builds the app and
runs it with `App::run_return`, and its callback ends every live session on
`RunEvent::ExitRequested` — the event Tauri emits when the last window is closed
and the one that still has the app handle — through `LspBridge::stop_all`, which
is the `shutdown` above per language: the group dies whether the server answers or
has already died. That hook is the path that covers the app closing with a server
still up, and it is the only one that can: it is the first thing to run, while the
supervisor has not reaped the children yet.

`Drop for Inner` is **defence in depth, and in practice it never gets the chance
to be the app's**. Each handle is shared with the reader, stderr and supervisor
threads, so the last `Arc` falls only after the child has been reaped — the
supervisor is the one that drops its `Arc` at the end of its own body — and by
then `Drop`'s `kill` finds `reaped` set and returns without touching the group. It
can therefore only fire on the paths where it is already redundant: the `start`
that failed, where the same `kill` was called explicitly, and `shutdown`, where the
group is killed unconditionally. It is kept because it costs one `if` and makes a
future caller that drops a handle without `shutdown` kill the group instead of
leaking it, but it is not a guarantee: **if the hook ever goes away, a live child
would outlive the app**, and no test can cover the hook itself (it is a real event
loop; the manual pass of KES-48 checks it with `pgrep -f pylsp` after closing the
app). What *is* covered is `stop_all` itself, in `tests/lsp_bridge.rs`, with two
languages at once — a live server with a forked helper and a server that died on
its own leaving one — and it requires all four pids absent from `/proc`.

So "no orphans" rests on two calls that do the same unbounded group kill:
`shutdown`, reached from a language stop, a connection change, `stop_all` and the
closing hook, and the killing half of `Drop` on the paths that still reach an
unreaped child (`pgrep -f fake-lsp` after every test).

The client is testable without any server installed: `tests/fixtures/fake_lsp_server.py`
is a dependency-free `python3` script with five modes — `normal` (answers the
handshake, asks the client its three requests and checks the answers, publishes a
diagnostic on `didOpen`, completes, and writes a JSON report on `exit`),
`descendant` (the same, and before it serves it starts a long-lived helper that
inherits its process group, which is what a server that forks leaves behind; its
pid file carries both pids), `orphan` (the same two pids, and then the server dies
**on its own** — exit code 3 as soon as the client opens a document, nobody having
asked it to leave — while the helper keeps running), `mute` (reads and never
answers, so only the startup timeout ends it) and `die` (one line on stderr and
exit 3 at once).
`tests/lsp_client.rs` drives the six: the whole loop with the report saying `ok`
on all three checks, the mute server hitting the startup timeout within its bound,
the immediate death reported with its stderr, the state after `shutdown` refusing
further work, a clean `shutdown` that takes the descendant with it, and a
`shutdown` arriving after the server already died alone that takes the descendant
with it too — the same criterion `tests/lsp_bridge.rs` applies to a change of
connection. Each one ends by requiring the fixture's pid to be **absent** from
`/proc` — a `Z` counts as still there, because a zombie is exactly the child nobody
reaped — and the three cases that leave a helper behind (two here, one in the
bridge) require the helper's pid to be absent too.

#### The editor's half (step 7)

The editor owns a document only when it is handed one. `CodeEditor.svelte`'s
`lsp` prop is `{ language, uri }`, optional, and with no prop the component never
reaches the bridge at all: no `lsp_open`, no listener, no status line, and the
popup stays what it was. Naming the document is the pane's job, and the two panes
that mount the editor do it — `QueryWorkspace` as `sql`, `PythonWorkspace` as
`python`, the `Language::id()` values of §3, in lower case.

In the popup the language's own synchronous list — `sqlLanguage` /
`pythonLanguage`'s `completionAt`, the floor the editor offered before it had a
server — stops being the whole list and becomes its last source. The three are
fused by `lspCompletion.ts` in the order of authority: **the server's items, then
Kestrel's own, then that floor**, the first label wins compared without case, and
the result is capped. Kestrel's own items and the server's arrive in one
`lsp_completion` round-trip, each in its own list until the merge; a refused
request drops the server's half and leaves the floor, which is §8's honest
fallback and not an error to show. Positions go through `lspPositions.ts` (the
protocol's 0-based line/character, counted in UTF-16 and not in JS string
indices), the server's `publishDiagnostics` are drawn by `lspDiagnostics.ts` as an
underline in the overlay plus the message under the editor, and the status line's
copy is `lspStatus.ts`, in English like the rest of the UI copy, painted from the
event because the status is never polled (§10).

The uri is `kestrel://sql/<path>` or `kestrel://python/<path>`, where `<path>` is
the document's path inside the connection's store — the same identity
`read_query` and `save_query` take. It is derived from that path alone, so it does
not change while the document does not: a uri per render would show the server a
new document on every keystroke. **And that is the limit of the uri**: the store
answers with paths *relative* to the connection's directory (`queries.rs`), and
the pane has no absolute file path to offer instead — resolving the config dir is
not the frontend's business. A server that insists on a real path on disk
therefore finds no file behind these documents, saved or not, and on them it is
worth what it knows without opening one.

The connection bind is the pane's too, because the pane is what holds the
`ConnectionEntry`: it is sent from the same effect that loads the schema for the
pane's own completion (§5), and that effect's teardown unbinds
(`lsp_bind(None)`), which is what covers the connection going away and the shell
closing. Sending it again for the connection already bound is not a rebind: the
backend acts on a changed key only (§10).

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

### 10. Commands and events

The connection binding and a document's open/change are **Tauri commands and
events of Kestrel's own**, never protocol notifications: a language server has no
say in which connection Kestrel is open to. Retiring the server of steps 1-2
removed the `kestrel/connectionChanged` notification it defined; its payload
survives as the plain Rust structure `lsp::state::ConnectionBinding`, which is
what the bind command deserializes.

All six live in `lsp::bridge`, and all six are **thin**: they map the language
name (`"python"` / `"sql"`, compared case-insensitively; anything else is an
error that names what arrived), call the core and return what it answered.
`LspBridge` itself carries no Tauri type — it publishes through an injected sink
(`Arc<dyn Fn(BridgeEvent) + Send + Sync>`) — which is what keeps the whole
contract testable with no app running: production hands in the sink that emits on
the app handle, the tests one that records.

```text
lsp_status(language: String) -> LspStatus
lsp_open(language: String, uri: String, text: String) -> LspStatus
lsp_completion(language: String, uri: String, text: String, line: u32, character: u32) -> LspReply
lsp_close(language: String, uri: String)
lsp_stop(language: String)
lsp_bind(binding: Option<ConnectionBinding>)
```

`lsp_status` **starts nothing**: it answers where the server of a language is,
which is the lazy start of §7. `lsp_open` is what starts it, on the first document
of that language, and a start that fails comes back as a status — plain `Gone`
carrying the reason — never as a thrown error: §8 is a state, not an exception.

Two events, named with the repo's `scheme://name` convention (`python://output`
in KES-12) and both carrying the language they belong to, camelCase:

- `lsp://status`, payload `{ kind: "status", language, status }` with `status` as
  `{ state, server?, reason? }`, `state` being `running`, `stopped`, `gone` or
  `noServer`. It is emitted on every change — a start that failed, a session that
  stopped, a server that died — so the status line is **event-driven and is never
  polled**.
- `lsp://diagnostics`, payload `{ kind: "diagnostics", language, uri,
  diagnostics }`, the raw `publishDiagnostics` objects, which the overlay draws as
  an underline under the editor and clears on `lsp_close`.

`lsp_completion` answers the two sources **separately**: `own` are Kestrel's own
items as `lsp_types::CompletionItem`, and `server` is the server's list exactly as
it sent it — an array of items or a `CompletionList`, flattened to its `items`.
The merge is not done here: it happens in the frontend by label, with the server's
item winning (§6), because that is where the popup, the position mapping and the
prefix replacement live. The request is answered with no server at all when there
is none, with `own` carrying Kestrel's half (§5, §8).

`lsp_bind(None)` unbinds: the active connection goes and every session is stopped.
`lsp_bind(Some(binding))` records the connection and, **only when the key
changed**, stops every session and reloads the cache through the existing
`get_schema` command (`lsp::schema`); re-selecting the same connection is not a
reason to re-introspect, and leaves the cache and the servers alone. A child never
outlives the connection it served, nor the language change, nor the app (§7).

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
- Nothing in the Rust steps touched `src/`: the frontend contract (position
  mapping, merged popup, status line, diagnostics overlay and the document the
  panes name) landed with the commands that feed it, in the step that followed, and
  until then the editors were exactly as KES-37 left them.
- Discovery and the override are decided before the transport exists, so the step
  that wired it needed *what* to run rather than also deciding *where to look*; the
  two are testable with a fake PATH and a fake config file, and neither needs a
  server installed. The transport in turn takes a `ServerLaunch` and does not care
  which of the two produced it.
- Framing a message wrongly is the classic way a JSON-RPC client hangs without an
  error. The decoder is pure and covered by tests for exactly the shapes that
  break in the field (split reads, extra headers, wrong capitalisation, a length
  that never arrives), so the transport (`client`) had to get the process right and
  not the parsing — and a frame the decoder refuses ends the session instead of
  leaving the reader spinning on it.
- `lsp-types` is pinned to 0.95 and is now the only source of the protocol types
  Kestrel's *own* source builds; the transport deliberately types nothing, so a
  server's shapes never have to round-trip through a second vocabulary. A second
  version of the crate would still make two `CompletionItem` types distinct and
  fail to compile where they meet, which is the intended failure.
- An override file that names a program Kestrel cannot launch is refused by the
  spawn and reported by §8, not validated twice here: one place decides.

## Manual verification pending

`happy-dom` and unit tests settle none of the following; they are checks for the
real webview and the real machine, and they belong to the app's manual pass
(KES-48):

- With a server installed and with none: the status line says which case it is,
  the editor keeps completing from Kestrel's own source, and no text is lost.
- The status line tells the truth in each of its four states — a live session, one
  that was never started, one that died or failed to start (with its reason), and
  no server found at all — and it says nothing before the first answer.
- Kestrel's own source is there without any server: in a Python script `db.`
  offers the methods the active connection really has (`query`, `execute`,
  `close`; on Redis `query` and `close`) and `kestrel.` the helper's public names,
  and in SQL the tables and columns of the bound connection.
- Real diagnostics: the underline lands on the offending span, the message shows
  under the editor, and both clear when the document closes.
- The merged popup: a label offered by both sources appears once, and the
  server's item is the one that wins.
- The box keeps out of the way of the line being written with the ghost showing
  after the caret, and the ghost does not move the box or the caret.
- The child does not survive app close, a connection change or a language change
  (`pgrep -f pylsp` after each), nor the editor going away — closing the pane
  leaves no child behind it. The app-close case is the one only this pass can
  check: it is a real event loop, so no test in the repo drives it, and what it
  exercises is the `RunEvent::ExitRequested` hook of §7.
- An override in `lsp.json` is picked up without restarting the app, and an
  unknown `version` is refused with its message and the file left untouched.
