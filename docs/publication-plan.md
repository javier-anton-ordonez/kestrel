# Publication plan — GitHub

Written for KES-40 (repo preparation, not publication). The goal is a clean first
push **within one or two months**; today there is no remote and nothing pushed.

This file is the living checklist. Re-read it before configuring the remote.

## 1. Remote and first push

- Decide owner and repo name, create it on GitHub (private for the first push).
- Add the remote and push `main`.
- Do this **after deciding §2** (history rewrite): with no remote yet it is the
  cheapest moment to rewrite, and once pushed the window closes.

## 2. History and personal paths

The working tree is clean, but a few **historical commits** still contain the
developer's absolute home path (`/home/<user>/...`):

- `e163275` — canonical spec (`Descripción general.md`), a mocked UI path.
- `a0b9e97` — old `ConnectionForm.svelte` placeholder.
- `9555a84` — `docs/session-2026-09-24.md`, a shared `CARGO_TARGET_DIR`.

No credential or token is involved; only the username and a local directory.
Two options for the owner:

- **Leave as-is** — reveals a username and a path only.
- **Rewrite history before the first push** (`git filter-repo`, fallback
  `git filter-branch`) to replace the paths. This changes every affected hash, so
  it must be a single, owner-approved pass done **before** the remote exists.

## 3. License — DEFERRED (owner decision)

There is **no `LICENSE` file** and no recorded intent, so there is no basis to
choose one. Until a license is added, the default is "all rights reserved",
which conflicts with a public repo. Options to present to the owner:

- **MIT** — permissive, short; good default for a tool.
- **Apache-2.0** — permissive with an explicit patent grant; common in Rust.
- **`MIT OR Apache-2.0`** — the Rust ecosystem dual convention.
- **GPLv3 / AGPLv3** — copyleft; AGPL keeps a hosted variant open.
- **(All rights reserved / proprietary)** — readable source, no reuse.

Shipping it is one `LICENSE` file plus a License line in the README. Not added in
KES-40: the choice belongs to the owner.

## 4. KES-13 (credential encryption) — blocker before release

Connection passwords are stored **in plaintext** in
`~/.config/kestrel/connections.json` (contract in `backlog.json` KES-3; deferral
in KES-13). A public **source** repo does not by itself expose a user's file, but
the standing rule is that there must be no public distribution while passwords
are stored in the clear. KES-13 must land before any release/binary is
published; publishing the source can proceed without it if the owner agrees.

`README.md` and `docs/adr-002-connectors.md` only use throwaway test credentials
(`kestrel/kestrel`, `root:secret`); that is expected and harmless.

## 5. CI — recommended, not done

There is no CI today. A proposed GitHub Actions workflow on `ubuntu-latest`:

- Rust: `cargo build`, `cargo test`, `cargo clippy --all-targets --all-features
  -- -D warnings`, `cargo fmt --check`.
- Frontend: `npm test`, `npm run build`, `npm run check:ts`, `npm run check`
  (Node ≥ 22.18).
- Live MySQL/MariaDB and Redis suites via a `services:` block, with the DSNs from
  `docs/adr-002-connectors.md` §4, as a separate job.

The Tauri system dependencies (`webkit2gtk-4.1`, `patchelf`, …) are needed only
for `npm run tauri build`, not for the baseline above.

## 6. Branches

Already-merged local branches were deleted in KES-40; only `main` plus branches
with live work remain. A further prune is possible after the push.

## 7. Other

- `backlog.json` is a fork of the "Emprende" harness and is partly in Spanish;
  decide whether the public repo keeps it as-is, translates it, or trims the
  harness section from the README.
- Add `CONTRIBUTING.md` / issue templates only if contributions are wanted.
- Existing commit author identities were not audited; decide whether to normalize
  them (same `filter-repo` pass as §2).