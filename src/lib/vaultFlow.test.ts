import assert from "node:assert/strict";
import test from "node:test";

import { methodOptions, openVaultDialog, vaultErrorCode, vaultFailureMessage } from "./vaultFlow.ts";
import type { VaultStatus } from "./types.ts";

function status(overrides: Partial<VaultStatus> = {}): VaultStatus {
  return {
    method: null,
    locked: false,
    masterSet: false,
    pendingMigration: 0,
    storedIds: [],
    error: null,
    ...overrides,
  };
}

test("plaintext passwords still in connections.json open the migration step", () => {
  const dialog = openVaultDialog(status({ pendingMigration: 3, method: "keychain" }));
  assert.equal(dialog.kind, "migrate");
  assert.equal(dialog.pending, 3);
  assert.equal(dialog.needsMethod, false);
});

test("migration with no method chosen asks for a method first", () => {
  const dialog = openVaultDialog(status({ pendingMigration: 1 }));
  assert.equal(dialog.kind, "migrate");
  assert.equal(dialog.needsMethod, true);
});

test("a locked master-password vault with a store opens the unlock step", () => {
  const dialog = openVaultDialog(
    status({ method: "master-password", locked: true, masterSet: true }),
  );
  assert.equal(dialog.kind, "unlock");
});

test("unlock wins over a pending migration: the vault must open first", () => {
  const dialog = openVaultDialog(
    status({
      method: "master-password",
      locked: true,
      masterSet: true,
      pendingMigration: 2,
    }),
  );
  assert.equal(dialog.kind, "unlock");
});

test("a dead keychain opens the recovery step", () => {
  const dialog = openVaultDialog(
    status({ method: "keychain", error: "no system keychain is available in this session" }),
  );
  assert.equal(dialog.kind, "recover");
  assert.equal(dialog.needsMethod, true);
});

test("a keychain vault is never asked to unlock", () => {
  const dialog = openVaultDialog(
    status({ method: "keychain", locked: true, storedIds: ["conn-1"] }),
  );
  assert.equal(dialog.kind, "hidden");
});

test("a locked vault with nothing stored behind it stays out of the way", () => {
  const dialog = openVaultDialog(status({ method: "master-password", locked: true }));
  assert.equal(dialog.kind, "hidden");
});

test("an unlocked vault with nothing to migrate asks nothing", () => {
  const dialog = openVaultDialog(
    status({ method: "master-password", storedIds: ["conn-1"], masterSet: true }),
  );
  assert.equal(dialog.kind, "hidden");
});

test("the method list preselects the active method, or the first one available", () => {
  const both = ["keychain", "master-password"] as const;
  const active = methodOptions([...both], "master-password");
  assert.deepEqual(
    active.map((option) => option.selected),
    [false, true],
  );
  const fresh = methodOptions([...both], null);
  assert.deepEqual(
    fresh.map((option) => option.selected),
    [true, false],
  );
  assert.equal(fresh[0].label, "System keychain");
  assert.match(fresh[1].hint, /no way to recover/i);
});

test("only the methods the session really has are offered", () => {
  const options = methodOptions(["master-password"], "keychain");
  assert.equal(options.length, 1);
  assert.equal(options[0].value, "master-password");
  assert.equal(options[0].selected, false);
});

test("a rejected vault command yields its stable code", () => {
  assert.equal(vaultErrorCode({ code: "wrong-password", message: "nope" }), "wrong-password");
  assert.equal(vaultErrorCode({ code: "corrupt", message: "damaged" }), "corrupt");
  assert.equal(vaultErrorCode("plain string"), null);
  assert.equal(vaultErrorCode(null), null);
  assert.equal(vaultErrorCode(new Error("boom")), null);
});

test("a wrong password, a damaged file and a missing keychain read differently", () => {
  assert.equal(
    vaultFailureMessage({ code: "wrong-password", message: "wrong master password" }),
    "That master password does not open this vault.",
  );
  assert.match(
    vaultFailureMessage({ code: "corrupt", message: "the credential store is damaged" }),
    /damaged and cannot be opened/,
  );
  assert.equal(
    vaultFailureMessage({ code: "keychain-unavailable", message: "gone" }),
    "No system keychain is available in this session.",
  );
});

test("a failure without a code falls back to its message", () => {
  assert.equal(vaultFailureMessage("plain string"), "plain string");
  assert.equal(vaultFailureMessage(new Error("boom")), "boom");
  assert.equal(vaultFailureMessage({ message: "pair message" }), "pair message");
});
