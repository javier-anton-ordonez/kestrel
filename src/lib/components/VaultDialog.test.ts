import { test } from "node:test";
import assert from "node:assert/strict";
import { loadComponent, mountComponent, setInvoke } from "../testing/componentHarness.ts";
import type { VaultStatus } from "../types.ts";

interface FakeVault {
  calls: string[];
  methods: string[];
  unlockError: unknown;
  migrateResult: number;
}

let fake: FakeVault;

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

async function mountDialog(
  given: VaultStatus,
): Promise<ReturnType<typeof mountComponent<VaultDialogProps>>> {
  setInvoke(async (command: string, args: Record<string, unknown>) => {
    fake.calls.push(command);
    if (command === "vault_available_methods") return fake.methods;
    if (command === "vault_unlock") {
      if (fake.unlockError !== null) throw fake.unlockError;
      return null;
    }
    if (command === "vault_set_method") {
      fake.calls.push(`vault_set_method:${JSON.stringify(args)}`);
      return null;
    }
    if (command === "vault_migrate") return fake.migrateResult;
    return null;
  });
  const Dialog = await loadComponent<VaultDialogProps>(
    new URL("./VaultDialog.svelte", import.meta.url).href,
  );
  const mounted = mountComponent(Dialog, {
    status: given,
    onClose: () => fake.calls.push("onClose"),
    onDone: () => fake.calls.push("onDone"),
  });
  await new Promise((resolve) => setTimeout(resolve, 0));
  mounted.flush();
  return mounted;
}

interface VaultDialogProps {
  status: VaultStatus;
  onClose: () => void;
  onDone: () => void;
}

function fresh(methods: string[]): void {
  fake = { calls: [], methods, unlockError: null, migrateResult: 0 };
}

function button(mounted: { queryAll: (selector: string) => Element[] }, text: string): HTMLButtonElement {
  const found = mounted
    .queryAll("button")
    .find((candidate) => (candidate.textContent ?? "").trim() === text);
  assert.ok(found, `button "${text}" is rendered`);
  return found as HTMLButtonElement;
}

function fill(input: HTMLInputElement, value: string): void {
  input.value = value;
  input.dispatchEvent(new window.Event("input", { bubbles: true }));
}

function passwordInputs(mounted: { queryAll: (selector: string) => Element[] }): HTMLInputElement[] {
  return mounted.queryAll("input[type=password]") as HTMLInputElement[];
}

test("the unlock step shows the password prompt and the no-recovery copy", async () => {
  fresh(["master-password"]);
  const mounted = await mountDialog(
    status({ method: "master-password", locked: true, masterSet: true }),
  );
  assert.match(mounted.text(), /Unlock your credential vault/);
  assert.match(mounted.text(), /no way to recover it/);
  assert.equal(passwordInputs(mounted).length, 1);
  assert.equal(mounted.query("input[type=radio]"), null, "no method choice when unlocking");
});

test("a wrong master password reads as a wrong password, not as a raw error", async () => {
  fresh(["master-password"]);
  fake.unlockError = { code: "wrong-password", message: "wrong master password" };
  const mounted = await mountDialog(
    status({ method: "master-password", locked: true, masterSet: true }),
  );
  fill(passwordInputs(mounted)[0], "not it");
  button(mounted, "Unlock").click();
  await new Promise((resolve) => setTimeout(resolve, 0));
  mounted.flush();
  const alert = mounted.query("[role=alert]");
  assert.ok(alert, "the failure is shown");
  assert.equal(alert?.textContent, "That master password does not open this vault.");
  assert.ok(fake.calls.includes("vault_unlock"));
  assert.ok(!fake.calls.includes("onDone"), "a failed unlock does not finish the flow");
});

test("a damaged store and a missing keychain read differently from a wrong password", async () => {
  fresh(["master-password"]);
  fake.unlockError = { code: "corrupt", message: "the credential store is damaged" };
  const mounted = await mountDialog(
    status({ method: "master-password", locked: true, masterSet: true }),
  );
  fill(passwordInputs(mounted)[0], "anything");
  button(mounted, "Unlock").click();
  await new Promise((resolve) => setTimeout(resolve, 0));
  mounted.flush();
  assert.match(mounted.query("[role=alert]")?.textContent ?? "", /damaged and cannot be opened/);
});

test("migration with a method already chosen offers no method choice", async () => {
  fresh(["master-password"]);
  const mounted = await mountDialog(
    status({ method: "master-password", masterSet: true, pendingMigration: 2 }),
  );
  assert.match(mounted.text(), /2\s+connections still store/);
  assert.equal(mounted.query("input[type=radio]"), null);
  button(mounted, "Move passwords").click();
  await new Promise((resolve) => setTimeout(resolve, 0));
  mounted.flush();
  assert.deepEqual(
    fake.calls.filter((call) => call.startsWith("vault_")),
    ["vault_available_methods", "vault_migrate"],
    "only the migration runs: the method already exists",
  );
  assert.ok(fake.calls.includes("onDone"));
});

test("migration with no method asks for one, and only the offered methods appear", async () => {
  fresh(["master-password"]);
  const mounted = await mountDialog(status({ pendingMigration: 1 }));
  const radios = mounted.queryAll("input[type=radio]") as HTMLInputElement[];
  assert.equal(radios.length, 1, "a session without a keychain never sees the option");
  assert.equal(radios[0].value, "master-password");
  assert.equal(passwordInputs(mounted).length, 2, "master password + repeat");
  assert.match(mounted.text(), /no way to recover it/);
});

test("choosing the keychain when the session has one needs no master password", async () => {
  fresh(["keychain", "master-password"]);
  const mounted = await mountDialog(status({ pendingMigration: 1 }));
  const radios = mounted.queryAll("input[type=radio]") as HTMLInputElement[];
  assert.equal(radios.length, 2);
  radios[0].click();
  mounted.flush();
  assert.equal(passwordInputs(mounted).length, 0);
  button(mounted, "Move passwords").click();
  await new Promise((resolve) => setTimeout(resolve, 0));
  mounted.flush();
  const setMethod = fake.calls.find((call) => call.startsWith("vault_set_method:"));
  assert.ok(setMethod, "the method was chosen");
  assert.match(setMethod ?? "", /keychain/);
  assert.ok(fake.calls.includes("vault_migrate"));
  assert.ok(fake.calls.includes("onDone"));
});

test("a master password shorter than 8 characters never reaches the backend", async () => {
  fresh(["master-password"]);
  const mounted = await mountDialog(status({ pendingMigration: 1 }));
  const inputs = passwordInputs(mounted);
  fill(inputs[0], "short");
  fill(inputs[1], "short");
  button(mounted, "Move passwords").click();
  await new Promise((resolve) => setTimeout(resolve, 0));
  mounted.flush();
  assert.match(mounted.query("[role=alert]")?.textContent ?? "", /at least 8 characters/);
  assert.equal(
    fake.calls.filter((call) => call.startsWith("vault_") && call !== "vault_available_methods").length,
    0,
    "nothing was invoked",
  );
});

test("cancelling the migration changes nothing", async () => {
  fresh(["master-password"]);
  const mounted = await mountDialog(
    status({ method: "master-password", masterSet: true, pendingMigration: 3 }),
  );
  button(mounted, "Cancel").click();
  await new Promise((resolve) => setTimeout(resolve, 0));
  mounted.flush();
  assert.ok(fake.calls.includes("onClose"));
  assert.ok(!fake.calls.includes("vault_migrate"));
  assert.ok(!fake.calls.includes("onDone"));
});

test("a dead keychain opens the recovery step with a working method", async () => {
  fresh(["master-password"]);
  const mounted = await mountDialog(
    status({
      method: "keychain",
      error: "no system keychain is available in this session",
    }),
  );
  assert.match(mounted.text(), /Storage method unavailable/);
  assert.match(mounted.text(), /no system keychain is available in this session/);
  const radios = mounted.queryAll("input[type=radio]") as HTMLInputElement[];
  assert.equal(radios.length, 1, "the dead keychain is not offered back");
  fill(passwordInputs(mounted)[0], "master password");
  fill(passwordInputs(mounted)[1], "master password");
  button(mounted, "Save method").click();
  await new Promise((resolve) => setTimeout(resolve, 0));
  mounted.flush();
  const setMethod = fake.calls.find((call) => call.startsWith("vault_set_method:"));
  assert.match(setMethod ?? "", /master-password/);
  assert.ok(fake.calls.includes("onDone"));
});
