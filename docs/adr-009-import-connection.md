# ADR-009: Connection import from a JSON file (KES-46)

- **Status:** Accepted
- **Date:** 2026-10-12
- **Decisor:** user (scope) + pm (validation-in-Rust) + desarrollador (plugin pick)
- **Ticket:** KES-46 (user-approved stack addition: the Tauri v2 dialog plugin)

## Context

The home "Import / Export" button was dead (`App.svelte`, no `onclick`). The
user decided (2026-10-09) it should **import** a database connection from a
JSON file — no export. The file describes one connection with the fields
engine-dependent, mirroring the ConnectionForm CONTRACT:

- `sqlite` → `name` + `path`;
- `mysql` / `mariadb` → `name` + `host` + `port` + `username` + `password` + `database`;
- `redis` → `name` + `host` + `port` + `password` + `database` (the logical index).

The project had no native file picker (KES-10's export writes to a fixed
directory; import reads text the webview got from an HTML `<input type=file>`).
Adding one is a stack change, approved by the user.

## Decisions

### 1. Native file picker via the official Tauri v2 dialog plugin

`tauri-plugin-dialog` (Rust) + `@tauri-apps/plugin-dialog` (JS) + the
`dialog:default` capability. The home is a Tauri webview; the official plugin
gives the platform's native dialog with zero custom code per OS, and it is the
same major version as the pinned `tauri` 2.x. The button opens the picker
filtered to `*.json`; the file path is read **in Rust** (`std::fs`) — the
webview never sees the file bytes.

### 2. Parsing and validation live in Rust, next to the connection model

`parse_connection_json` sits in `config.rs` beside `ConnectionEntry` (the
KES-3 single-source-of-truth pattern). The frontend only wires
button → dialog → `invoke("import_connection", { path })` → notice. There is
no TS-side validation, so the Rust CONTRACT cannot drift from what the import
accepts. Errors are staged (`ImportError::Read | Parse | Schema | Duplicate |
Save`) and their `Display` text is the exact message the UI shows.

Field normalization mirrors the form: text fields are trimmed, a blank
optional field becomes unset (`None`), an absent port means the engine default
(3306 / 6379) at connect time, and the redis index defaults to 0.

### 3. An import is always a NEW connection

Unknown extra keys in the file are ignored (forward compatibility), including
`id`: the parser never reads it, so a file can never overwrite an existing
entry via the upsert-by-id path. The store generates a fresh uuid, exactly
like a form-created connection.

### 4. Duplicate rejection happens before anything is saved

Identity rules (case-sensitive, matching what is stored):

- same `name`;
- same sqlite `path`;
- same `host` + effective port + `database` (mysql/mariadb), with the default
  port applied when absent;
- same `host` + effective port + index (redis), with index 0 for absent/blank.

A duplicate fails with a message naming the colliding target; the store is
untouched.

### 5. Credentials stay plaintext

**Superseded by [ADR-016](adr-016-credential-vault.md) (KES-13, 2026-12-22).**
The file's password is stored exactly like a hand-written connection —
plaintext in `connections.json` (KES-13 encryption pending), until the user
picks a vault method; from then on imports park the password in the vault.

## Consequences

- The native picker itself cannot be exercised headless; the wiring
  (button → dialog → invoke → card/notice) is covered by the component
  harness with a faked `plugin:dialog|open`, and the full click-through needs
  one manual pass in `npm run tauri dev`.
- One more dependency on each side of the stack, versioned with the existing
  Tauri 2 toolchain.