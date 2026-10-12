# ADR-010: Recents — recently opened connections, persisted in the config store (KES-45)

- **Status:** Accepted
- **Date:** 2026-10-12
- **Decisor:** desarrollador (shape/dedupe/prune policy; the ticket left the mechanism open)
- **Ticket:** KES-45

## Context

The home's Recents row was five hardcoded sample cards in `App.svelte` (`const
recents`), with no `onclick` and no data. The user's scope (2026-10-09, in the
ticket): **recents = connections opened recently, persisted across sessions**,
and clicking a card reopens that connection. The ticket left the mechanism
open ("p.ej. lista ordenada de ids en config.json, comando list_recents, patron
config.rs").

Opening a connection today is local state only: `App.svelte` sets `opened =
connection` and mounts `WorkspaceShell`; nothing is written down, so "recent"
had no source.

## Decisions

### 1. The recents ride in the existing `connections.json`, not a second file

`ConnectionsFile` gains a `recents: Vec<String>` at the same root as
`version` and `connections`:

```json
{"version":1,"connections":[...],"recents":["<uuid>","<uuid>"]}
```

The list stores **ids**, not copies of the entries: a connection is defined in
exactly one place, and a rename or an edit of host/port shows up in Recents on
the next render without a second write path to keep in sync. It is the same
store file the home already loads and the same `ConfigStore` (atomic
temp-file+rename write) — a second file would need its own corruption/version
story for a five-element list.

Rejected alternative: a separate `recents.json`. It would keep this list out of
a file the KES-3 CONTRACT pins, but it doubles the persistence surface (two
files to write atomically together, two corruption cases) for no gain, and the
recents are meaningless without the connections file anyway.

### 2. `serde(default)`: the CONTRACT grows backwards-compatible, `version` stays 1

`#[serde(default)]` on the new key means a `connections.json` written by the
current version (no `recents` key) loads unchanged, with an empty recents list.
Existing users keep their connections and their first save adds the key. There
is no data to migrate, so bumping `version` would only force a reset path
(`ConfigStore::load_file` treats an unknown version as empty) on users whose
file is perfectly readable — the opposite of what "backward compatible"
means here. The field is an additive optional key inside version 1.

### 3. Bounded, deduplicated, and never dangling

- **Cap 5** (`MAX_RECENTS`): the row is a strip of compact cards; the cap is
  the product limit the ticket named, applied in the backend so the UI cannot
  grow the file without bound.
- **Dedupe/move-to-front**: `touch_recent(id)` removes any earlier occurrence,
  inserts the id at the front and truncates. Opening a connection already in
  the list moves it, never repeats it.
- **Prune**: `delete_connection` drops the id from `recents` in the same write
  (the store never keeps a dangling id after a delete), and `list_recents`
  additionally **filters** an id with no matching connection when resolving —
  read-only, it does not rewrite the file. So a hand-edited or foreign id can
  never reach the UI, and a stale one is dropped at the next delete/touch.
- **An unknown id is rejected** by `touch_recent` rather than stored: the
  command only ever receives an entry the user just opened from the store.

### 4. Two thin commands, the list resolved in Rust

- `list_recents()` → the resolved `Vec<ConnectionEntry>` (most recent first);
- `touch_recent(id)` → the same list after the move, so the home updates in one
  round-trip.

Resolution and policy live in `config.rs` next to the CONTRACT (KES-3 pattern,
one source of truth). The frontend only calls the two commands and renders the
entries it gets; it never orders, dedupes or caps anything itself.

### 5. Opening is best-effort on the recents write

`App.svelte` opens the workspace first and then calls `touch_recent`. A failure
there leaves Recents as it was (the home shows what it last loaded) instead of
blocking or blanking the open, which has already happened. Opening a connection
is the user's intent; recording it is bookkeeping.

### 6. The row is hidden when empty

With no recents the whole `<section>` (title included) is not rendered, the way
the home already hides sections it has no content for, rather than inventing a
placeholder or keeping five fake cards to fill the strip. The first opened
connection brings the row back.

The card reuses the existing line-icon vocabulary (`drum`, the database mark
already in `icons.ts`) and the existing `openConnection` flow the saved
connection cards use, so clicking a recent and clicking a card take one code
path. It does **not** grow the icon vocabulary per engine — that is KES-25's
sweep.
