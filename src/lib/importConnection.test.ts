import { test } from "node:test";
import assert from "node:assert/strict";
import { loadComponent, mountComponent, setInvoke } from "./testing/componentHarness.ts";
import type { ConnectionEntry } from "./types.ts";

interface FakeDb {
  connections: Map<string, ConnectionEntry>;
  dialogPath: string | null;
  importCalls: number;
  importError: Error | null;
}

let db: FakeDb;

function installFakeBackend(initial: ConnectionEntry[]): void {
  db = {
    connections: new Map(initial.map((c) => [c.id, c])),
    dialogPath: "/tmp/imported.json",
    importCalls: 0,
    importError: null,
  };
  setInvoke(async (command: string) => {
    if (command === "list_connections") return [...db.connections.values()];
    if (command === "list_recents") return [];
    if (command === "plugin:dialog|open") return db.dialogPath;
    if (command === "import_connection") {
      db.importCalls += 1;
      if (db.importError !== null) throw db.importError;
      const saved: ConnectionEntry = {
        id: "imp-1",
        name: "imported",
        engine: "sqlite",
        host: "",
        port: null,
        username: null,
        password: null,
        passwordStored: false,
        database: null,
        path: "/tmp/imported.db",
      };
      db.connections.set(saved.id, saved);
      return saved;
    }
    return null;
  });
  interface TauriInternals {
    __TAURI_INTERNALS__: { metadata: { currentWindow: { label: string } } };
    __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: () => void };
  }
  const internals = window as unknown as TauriInternals;
  internals.__TAURI_INTERNALS__.metadata = { currentWindow: { label: "main" } };
  internals.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
}

async function mountHome(): Promise<ReturnType<typeof mountComponent<Record<string, never>>>> {
  const App = await loadComponent<Record<string, never>>(
    new URL("../App.svelte", import.meta.url).href,
  );
  const mounted = mountComponent(App, {});
  await new Promise((resolve) => setTimeout(resolve, 0));
  mounted.flush();
  return mounted;
}

function buttonByText(mounted: Awaited<ReturnType<typeof mountHome>>, text: string): HTMLButtonElement {
  const button = mounted
    .queryAll("button")
    .find((candidate) => (candidate.textContent ?? "").trim() === text);
  assert.ok(button, `button "${text}" is rendered`);
  return button as HTMLButtonElement;
}

test("Import button -> picker -> the imported connection appears in the grid with a success notice", async () => {
  installFakeBackend([]);
  const mounted = await mountHome();
  assert.equal(mounted.query(".connection-card"), null, "empty grid before the import");
  buttonByText(mounted, "Import").click();
  await new Promise((resolve) => setTimeout(resolve, 0));
  mounted.flush();
  assert.equal(db.importCalls, 1, "import_connection ran once with the picked path");
  const card = mounted.query(".connection-card");
  assert.ok(card, "the imported connection is listed without an app reload");
  assert.match(card?.textContent ?? "", /imported/);
  const notice = mounted.query('div[role="status"]');
  assert.ok(notice, "a success notice appears");
  assert.match(notice?.textContent ?? "", /Imported imported/);
  mounted.unmount();
});

test("a failed import shows an error notice and leaves the connections untouched", async () => {
  installFakeBackend([]);
  db.importError = new Error('a connection named "imported" already exists');
  const mounted = await mountHome();
  buttonByText(mounted, "Import").click();
  await new Promise((resolve) => setTimeout(resolve, 0));
  mounted.flush();
  assert.equal(db.importCalls, 1, "import_connection was attempted");
  assert.equal(db.connections.size, 0, "nothing was saved on failure");
  assert.equal(mounted.query(".connection-card"), null, "no card appears");
  const alert = mounted.query('div[role="alert"]');
  assert.ok(alert, "an error notice appears");
  assert.match(alert?.textContent ?? "", /already exists/);
  mounted.unmount();
});

test("cancelling the picker does nothing", async () => {
  installFakeBackend([]);
  db.dialogPath = null;
  const mounted = await mountHome();
  buttonByText(mounted, "Import").click();
  await new Promise((resolve) => setTimeout(resolve, 0));
  mounted.flush();
  assert.equal(db.importCalls, 0, "no import was attempted");
  assert.equal(mounted.query('div[role="alert"]'), null, "no error notice");
  assert.equal(mounted.query('div[role="status"]'), null, "no success notice");
  mounted.unmount();
});