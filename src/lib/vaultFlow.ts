// Credential-vault flow decisions (KES-13): which dialog the app owes the
// user on startup, how the storage methods are offered, and how a rejected
// vault command is read. Pure functions so node:test can cover them without a
// webview; the components only render what these decide.
// See docs/adr-016-credential-vault.md.

import { describeInvokeError } from "./api.ts";
import type { VaultMethod, VaultStatus } from "./types";

export type VaultDialogKind = "hidden" | "migrate" | "unlock" | "recover";

export interface VaultDialog {
  kind: VaultDialogKind;
  /** How many connections still hold a plaintext password (the migrate step). */
  pending: number;
  /** True when no method is chosen yet and one must be picked to migrate. */
  needsMethod: boolean;
}

const HIDDEN: VaultDialog = { kind: "hidden", pending: 0, needsMethod: false };

/**
 * The first thing the user is asked for, given the vault status at startup.
 *
 * - a session error (the active keychain went dead) → the recovery step, so
 *   the user is told and can pick a method that works;
 * - a master-password vault that is locked while a store exists → the unlock
 *   step (`storedIds` is empty while locked — the backend cannot enumerate
 *   secrets it cannot decrypt — so `masterSet` is what proves a store);
 * - plaintext passwords still in `connections.json` → the migration step
 *   (which also has to pick a method first when none is chosen yet);
 * - a keychain vault is never asked about: the desktop unlocks it, so the
 *   flow stays transparent there.
 */
export function openVaultDialog(status: VaultStatus): VaultDialog {
  if (status.error !== null) {
    return { kind: "recover", pending: 0, needsMethod: true };
  }
  if (status.method === "master-password" && status.locked && status.masterSet) {
    return { kind: "unlock", pending: 0, needsMethod: false };
  }
  if (status.pendingMigration > 0) {
    return {
      kind: "migrate",
      pending: status.pendingMigration,
      needsMethod: status.method === null,
    };
  }
  return HIDDEN;
}

export interface MethodOption {
  value: VaultMethod;
  label: string;
  hint: string;
  selected: boolean;
}

const METHOD_COPY: Record<VaultMethod, { label: string; hint: string }> = {
  keychain: {
    label: "System keychain",
    hint: "Stored by your desktop's keyring — no password to type or lose.",
  },
  "master-password": {
    label: "Master password",
    hint: "Encrypted with a password you choose. There is no way to recover it.",
  },
};

/**
 * The methods the form offers, in preference order: the active one preselected
 * (or the first available when no method exists yet), the rest as alternatives.
 */
export function methodOptions(available: VaultMethod[], current: VaultMethod | null): MethodOption[] {
  return available.map((value, index) => ({
    value,
    label: METHOD_COPY[value].label,
    hint: METHOD_COPY[value].hint,
    selected: current === null ? index === 0 : value === current,
  }));
}

/**
 * The stable `code` of a rejected vault command, or null when the rejection is
 * not a `VaultError` pair. `describeInvokeError` shows the message; the code
 * is what tells a wrong password from a damaged file from a missing keychain.
 */
export function vaultErrorCode(err: unknown): string | null {
  if (err && typeof err === "object" && "code" in err) {
    const code = (err as { code: unknown }).code;
    if (typeof code === "string") return code;
  }
  return null;
}

const FAILURE_COPY: Record<string, string> = {
  "wrong-password": "That master password does not open this vault.",
  corrupt: "The credential store is damaged and cannot be opened. Nothing was changed.",
  "keychain-unavailable": "No system keychain is available in this session.",
  keychain: "The system keychain could not be reached.",
  "method-unavailable": "That storage method is not available on this machine.",
  locked: "The vault is locked — unlock it first.",
  "master-not-set": "No master password has been set yet.",
  "master-already-set": "A master password already exists — unlock the vault to use it.",
  "invalid-master-password": "The master password must be at least 8 characters.",
};

/**
 * What a failed vault command tells the user: the stable `code` picks the
 * sentence, so a wrong password, a damaged file and a missing keychain never
 * read alike; rejections without a code fall back to their message.
 */
export function vaultFailureMessage(err: unknown): string {
  const code = vaultErrorCode(err);
  if (code !== null && FAILURE_COPY[code] !== undefined) return FAILURE_COPY[code];
  return describeInvokeError(err);
}
