# ADR-016: Credential vault — keychain or master password, user's choice (KES-13)

- **Status:** Accepted
- **Date:** 2026-12-22
- **Decisor:** user (method choice, verbatim 2026-12-21) + desarrollador (primitives, layout, flow)
- **Ticket:** KES-13
- **Supersedes:** the "Credentials stay plaintext" decision of `adr-009-import-connection.md`

## Context

Until this ticket, `connections.json` stored every connection password in
clear (`config.rs` CONTRACT: "Passwords are **plaintext** in v1"). The user
reactivated KES-13 on 2026-12-21 with the decision verbatim: *"deja que el
usuario escoja si quieres por keychain del SO o por contraseña maestra y la
guarda la propia app, en el caso de no haber Keychain del SO siempre sera por
parte de la app"* — two methods, the user picks, and when the session has no
keychain the app's own master password is the only path.

Constraints the design had to honour:

- **Standard primitives only** — no home-grown crypto (KES-13 criterio 3).
- **Honest availability**: a session without a Secret Service must not be
  offered a keychain option that cannot work (criterio 2).
- **Migration** from today's plaintext file, idempotent, grep-zero after
  acceptance, cancel-safe (criterio 5).
- **No leaks**: no passwords in logs/errors/clipboard/temp files; the
  connector error funnel is masked (criterio 6).
- **No recovery** for the master password — the UI must say so explicitly
  (criterio 4).

## Decision

### 1. Two methods behind one `Vault` seam, chosen by the user

`src-tauri/src/vault.rs` owns both methods behind a `Keychain` trait
(`probe`/`get`/`set`/`remove`):

- **System keychain**: the `keyring` crate (v3.6, `sync-secret-service` +
  `crypto-rust` features) over the freedesktop Secret Service via D-Bus. The
  secret never touches disk; the unlocked desktop session is the gate.
- **Master password**: `credentials.enc` in the config directory, sealed with
  AES-256-GCM under a key derived from the master password with **Argon2id**
  (m=19456 KiB, t=2, lanes=1, OWASP-class parameters, salt 16 bytes random
  per store).

The preference lives in `vault.json` as `{"version":1,"method":"<name>"}` —
the *name* of the method in clear, never a secret (criterio 1).

Chosen crates, all maintained, all standard: `argon2` (RustCrypto KDF),
`aes-gcm` (RustCrypto AEAD), `getrandom` (OS entropy), `zeroize` (drop-time
wiping of derived keys), `keyring` (Secret Service). Rejected: `chacha20poly1305`
— equally valid, AES-GCM picked for ubiquity; `ashpd`/`zbus` hand-rolled
Secret Service client — more code for the same D-Bus calls the `keyring`
maintainers already debugged; PBKDF2 — weaker than Argon2id for the same
effort; any "encrypted with a fixed app key" scheme — that is obfuscation,
not protection.

### 2. Availability is probed, never assumed

`Keychain::probe()` performs a non-invasive roundtrip the session either
allows or refuses. `vault_available_methods` returns what the session really
has: without a Secret Service the list is `["master-password"]` only — the UI
never renders a dead option. The probe runs on the blocking pool (a first
Secret Service access can take tens of seconds); no command blocks the UI
thread.

If the *active* method is a keychain that later dies, `vault_status` reports
`error: "no system keychain is available in this session"` and the frontend
opens the recovery step (`openVaultDialog` → `recover`): the user is told and
can pick the master password instead — switching away from a dead keychain
keeps what it can read and never fails the app.

### 3. On-disk layout of the master-password store

`credentials.enc` = 64-byte header + AEAD ciphertext, written atomically
(temp + rename) at mode 0600:

| bytes | content |
| --- | --- |
| 0..8 | magic `KSTLVLT1` |
| 8 | format version (1) |
| 9 | KDF id (1 = Argon2id) |
| 10 | output length (64) |
| 11 | salt length (16) |
| 12..28 | salt |
| 28..60 | check value (second half of the Argon2 output) |
| 60..72 | nonce (12 bytes, fresh random **per write**) |
| 72.. | AES-256-GCM(header as AAD, JSON `{id: password}` map) |

- **Wrong password vs corrupt file are different answers**: the check value
  fails → `wrong-password`; the magic/version/header or the AEAD tag fails →
  `corrupt`. The header is bound as AEAD associated data, so tampering with
  salt/nonce is detected rather than misread.
- **Unique nonce per operation**: every `write_store` draws fresh randomness,
  so two saves of the same secrets never share a nonce under one key.
- The JSON payload is the id→secret map keyed by connection id; ids are the
  same ones `connections.json` uses.

### 4. `connections.json` loses the password, keeps a flag

Once a method exists, `Vault::park` strips the password before the entry is
written and `Vault::reveal` fills it back on read (commands run on the
blocking pool). The entry gains `passwordStored: bool` so a *locked* vault is
distinguishable from *no password* in the UI. While no method is chosen the
file behaves exactly as before KES-13 (plaintext), which is what makes the
migration a user decision instead of a surprise.

`ConfigStore::migrate_plaintext` moves every visible password into the active
method in one pass: refused with `method-unavailable` when no method exists
(the cancel path — the file is not even rewritten), idempotent (second run
finds nothing and writes nothing), single write at the end so a failure cannot
half-migrate. Verified by grep over `connections.json` in the tests.

### 5. Flow, errors and copy

`vault_status` reports `{method, locked, masterSet, pendingMigration,
storedIds, error}`; `src/lib/vaultFlow.ts` turns it into the step the UI owes
the user (pure, unit-tested):

1. `recover` — active keychain is dead;
2. `unlock` — master-password vault locked while a store exists
   (`storedIds` is empty while locked: the backend cannot enumerate secrets it
   cannot decrypt, so `masterSet` is the proof a store exists);
3. `migrate` — plaintext passwords still in the file (asks for a method first
   when none is chosen);
4. otherwise hidden — a keychain vault never prompts (transparent unlock).

`VaultError` serializes as `{code, message}` with stable codes
(`wrong-password`, `corrupt`, `keychain-unavailable`, `method-unavailable`,
…) and `vaultFailureMessage` maps each to its own sentence — a wrong password,
a damaged file and a missing keychain never read alike (criterio 4). The
master-password steps carry explicit "there is no way to recover it" copy.

### 6. No leaks

- `mask_password` runs over the connector error funnel (`friendly_error`), so
  no driver message can echo a password to UI or logs; there is no logging of
  secrets anywhere in the crate.
- The unlock/make flows never touch the clipboard nor write temp files; the
  only files the vault writes are its own 0600 store and preference.
- Tests use the RAII `test_env::TempDir` under the system temp dir — never
  the real home/config directory.

## Consequences

- A forgotten master password means the stored passwords are unrecoverable by
  design; the UI says so before the user commits.
- Plaintext passwords keep working until the user accepts the migration, so
  existing setups do not break on upgrade; the status keeps prompting until
  the file is clean (grep-zero is a test).
- The `sqls.yml` DSN copy stays out of scope (accepted): it is 0600 and
  regenerated per connection (KES-97).
- The keychain probe cost is paid once per status call on the blocking pool;
  a session with no Secret Service pays a failed D-Bus attempt, not a hang.
- Switching methods moves secrets in two phases (read all, then write all) so
  a mid-way failure leaves the old method intact; a *dead* keychain is the one
  exception — its content cannot be read, and `vault_status` has already told
  the user before they reach that call.
