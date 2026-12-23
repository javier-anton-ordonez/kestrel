import { test } from "node:test";
import assert from "node:assert/strict";
import { loadComponent, mountComponent, setInvoke } from "../testing/componentHarness.ts";
import type { ConnectionEntry, ConnectionTestInfo } from "../types.ts";

interface Recorded {
  command: string;
  args: Record<string, unknown>;
}

interface Fake {
  calls: Recorded[];
  testInfo: ConnectionTestInfo;
  testError: unknown;
  saveError: unknown;
  saved: ConnectionEntry | null;
  onSavedThrows: unknown;
}

let fake: Fake;

interface ConnectionFormProps {
  initial?: ConnectionEntry | null;
  onClose: () => void;
  onSaved: (saved: ConnectionEntry) => void;
}

type Mounted = ReturnType<typeof mountComponent<ConnectionFormProps>>;

let previous: Mounted | null = null;

function fresh(overrides: Partial<Fake> = {}): void {
  fake = {
    calls: [],
    testInfo: { engine: "mysql", version: "8.4.13", database: "kestrel_test", objectCount: 1 },
    testError: null,
    saveError: null,
    saved: null,
    onSavedThrows: null,
    ...overrides,
  };
}

async function mountForm(initial: ConnectionEntry | null = null): Promise<Mounted> {
  if (previous !== null) previous.unmount();
  setInvoke(async (command: string, args: Record<string, unknown>) => {
    fake.calls.push({ command, args });
    if (command === "test_connection") {
      if (fake.testError !== null) throw fake.testError;
      return fake.testInfo;
    }
    if (command === "save_connection") {
      if (fake.saveError !== null) throw fake.saveError;
      const config = args.config as ConnectionEntry;
      fake.saved = config;
      return { ...config, id: config.id === "" ? "saved-uuid" : config.id };
    }
    return null;
  });
  const Form = await loadComponent<ConnectionFormProps>(
    new URL("./ConnectionForm.svelte", import.meta.url).href,
  );
  const mounted = mountComponent(Form, {
    initial,
    onClose: () => fake.calls.push({ command: "onClose", args: {} }),
    onSaved: () => {
      fake.calls.push({ command: "onSaved", args: {} });
      if (fake.onSavedThrows !== null) throw fake.onSavedThrows;
    },
  });
  await new Promise((resolve) => setTimeout(resolve, 0));
  mounted.flush();
  previous = mounted;
  return mounted;
}

function button(mounted: Mounted, text: string): HTMLButtonElement {
  const found = mounted
    .queryAll("button")
    .find((candidate) => (candidate.textContent ?? "").trim() === text);
  assert.ok(found, `button "${text}" is rendered`);
  return found as HTMLButtonElement;
}

function field(mounted: Mounted, label: string): HTMLInputElement {
  const found = labelInput(mounted, label);
  assert.ok(found, `field "${label}" is rendered`);
  return found as HTMLInputElement;
}

function labelInput(mounted: Mounted, label: string): HTMLInputElement | null {
  const found = mounted.queryAll("label").find((candidate) => {
    const name = candidate.querySelector(".field-label")?.textContent ?? "";
    return name.trim() === label;
  });
  return (found?.querySelector("input") ?? null) as HTMLInputElement | null;
}

function fill(input: HTMLInputElement, value: string): void {
  input.value = value;
  input.dispatchEvent(new window.Event("input", { bubbles: true }));
}

async function settle(mounted: Mounted): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve, 0));
  mounted.flush();
}

function invoke(command: string): Recorded | undefined {
  return fake.calls.find((candidate) => candidate.command === command);
}

function savedConfig(): ConnectionEntry {
  const save = invoke("save_connection");
  assert.ok(save, "save_connection was invoked");
  return save?.args.config as ConnectionEntry;
}

test("the form offers the four engines as tabs", async () => {
  fresh();
  const mounted = await mountForm();
  button(mounted, "SQLite");
  button(mounted, "MySQL");
  button(mounted, "MariaDB");
  button(mounted, "Redis");
  assert.equal(mounted.queryAll(".engine-tab").length, 4);
});

test("sqlite renders without a port field", async () => {
  fresh();
  const mounted = await mountForm();
  assert.equal(labelInput(mounted, "Port") !== null, false);
  assert.equal(mounted.query("input[type=number]") !== null, false);
  assert.match(mounted.text(), /Database file/);
});

test("mysql shows the port field next to the host", async () => {
  fresh();
  const mounted = await mountForm();
  button(mounted, "MySQL").click();
  mounted.flush();
  const port = labelInput(mounted, "Port");
  assert.equal(port !== null, true);
  assert.equal((port as unknown as HTMLInputElement | null)?.type ?? "", "number");
});

test("saving a mysql connection sends port 3307 from the number input", async () => {
  fresh();
  const mounted = await mountForm();
  button(mounted, "MySQL").click();
  mounted.flush();
  fill(field(mounted, "Name"), "kestrel");
  fill(field(mounted, "Host"), "127.0.0.1");
  fill(field(mounted, "Port"), "3307");
  fill(field(mounted, "Username"), "kestrel");
  fill(field(mounted, "Password"), "kestrel");
  fill(field(mounted, "Database"), "kestrel_test");
  button(mounted, "Save connection").click();
  await settle(mounted);
  const config = savedConfig();
  assert.equal(config.port, 3307);
  assert.equal(config.passwordStored, false);
  assert.equal(config.host, "127.0.0.1");
  assert.equal(config.database, "kestrel_test");
  assert.equal(config.username, "kestrel");
  assert.equal(fake.calls.some((candidate) => candidate.command === "onSaved"), true);
});

test("saving sqlite sends port null", async () => {
  fresh();
  const mounted = await mountForm();
  fill(field(mounted, "Name"), "local");
  fill(field(mounted, "Database file"), "/tmp/app.db");
  button(mounted, "Save connection").click();
  await settle(mounted);
  const config = savedConfig();
  assert.equal(config.engine, "sqlite");
  assert.equal(config.port, null);
  assert.equal(config.path, "/tmp/app.db");
  assert.equal(fake.calls.some((candidate) => candidate.command === "onSaved"), true);
});

test("clearing the port field tests with port null", async () => {
  fresh();
  const mounted = await mountForm();
  button(mounted, "MySQL").click();
  mounted.flush();
  fill(field(mounted, "Name"), "kestrel");
  fill(field(mounted, "Port"), "3307");
  fill(field(mounted, "Port"), "");
  button(mounted, "Test connection").click();
  await settle(mounted);
  const test = invoke("test_connection");
  assert.ok(test, "test_connection was invoked");
  assert.equal((test?.args.config as ConnectionEntry).port, null);
  assert.match(mounted.text(), /Connected · MySQL/);
});

test("test connection shows the spinner and then the ok state", async () => {
  fresh();
  const mounted = await mountForm();
  button(mounted, "MySQL").click();
  mounted.flush();
  fill(field(mounted, "Name"), "kestrel");
  fill(field(mounted, "Port"), "3307");
  button(mounted, "Test connection").click();
  mounted.flush();
  assert.match(mounted.text(), /Testing…/);
  assert.equal(button(mounted, "Test connection").disabled, true);
  await settle(mounted);
  assert.match(mounted.text(), /Connected · MySQL 8\.4\.13/);
  const test = invoke("test_connection");
  assert.equal((test?.args.config as ConnectionEntry).port, 3307);
});

test("a failed test paints the backend error message", async () => {
  fresh({
    testError: { code: "ECONNREFUSED", message: "connection refused (os error 111)" },
  });
  const mounted = await mountForm();
  button(mounted, "MySQL").click();
  mounted.flush();
  fill(field(mounted, "Name"), "kestrel");
  fill(field(mounted, "Port"), "3307");
  button(mounted, "Test connection").click();
  await settle(mounted);
  assert.match(mounted.text(), /connection refused \(os error 111\)/);
  assert.equal(mounted.text().includes("Testing…"), false);
});

test("a port typed into the number field reaches Test and Save and paints state", async () => {
  fresh();
  const mounted = await mountForm();
  button(mounted, "MySQL").click();
  mounted.flush();
  fill(field(mounted, "Name"), "kestrel");
  fill(field(mounted, "Host"), "127.0.0.1");
  fill(field(mounted, "Port"), "3307");
  button(mounted, "Test connection").click();
  mounted.flush();
  assert.match(mounted.text(), /Testing…/);
  await settle(mounted);
  assert.match(mounted.text(), /Connected · MySQL/);
  const test = invoke("test_connection");
  assert.equal((test?.args.config as ConnectionEntry).port, 3307);
  button(mounted, "Save connection").click();
  await settle(mounted);
  assert.equal(savedConfig().port, 3307);
  assert.equal(fake.calls.some((candidate) => candidate.command === "onSaved"), true);
});

test("editing a saved connection keeps its port editable and saved", async () => {
  fresh();
  const mounted = await mountForm({
    id: "abc",
    name: "old name",
    engine: "mysql",
    host: "127.0.0.1",
    port: 3307,
    username: "kestrel",
    password: null,
    database: "kestrel_test",
    path: null,
    passwordStored: false,
  });
  assert.match(mounted.text(), /Edit connection/);
  assert.match(mounted.text(), /Save changes/);
  const port = field(mounted, "Port");
  assert.equal(port.value, "3307");
  fill(port, "3308");
  fill(field(mounted, "Name"), "renamed");
  button(mounted, "Save changes").click();
  await settle(mounted);
  const config = savedConfig();
  assert.equal(config.id, "abc");
  assert.equal(config.port, 3308);
  assert.equal(config.name, "renamed");
});

test("an unexpected error while saving is painted instead of vanishing", async () => {
  fresh({ onSavedThrows: new Error("save hook exploded") });
  const mounted = await mountForm();
  fill(field(mounted, "Name"), "local");
  fill(field(mounted, "Database file"), "/tmp/app.db");
  button(mounted, "Save connection").click();
  await settle(mounted);
  assert.match(mounted.text(), /save hook exploded/);
  assert.equal(button(mounted, "Save connection").disabled, false);
});

test("cancel and escape close the form without saving", async () => {
  fresh();
  const mounted = await mountForm();
  fill(field(mounted, "Name"), "local");
  button(mounted, "Cancel").click();
  await settle(mounted);
  window.dispatchEvent(new window.KeyboardEvent("keydown", { key: "Escape" }));
  await settle(mounted);
  assert.equal(
    fake.calls.filter((candidate) => candidate.command === "onClose").length,
    2,
  );
  assert.equal(invoke("save_connection") !== undefined, false);
});
