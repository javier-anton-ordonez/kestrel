import { test } from "node:test";
import assert from "node:assert/strict";
import { loadComponent, mountComponent, setInvoke } from "./testing/componentHarness.ts";
import type { ConnectionEntry } from "./types.ts";

interface FakeDb {
  connections: Map<string, ConnectionEntry>;
  saveCalls: number;
}

let db: FakeDb;

function installFakeBackend(initial: ConnectionEntry[]): void {
  db = {
    connections: new Map(initial.map((c) => [c.id, c])),
    saveCalls: 0,
  };
  setInvoke(async (command: string, args: Record<string, unknown>) => {
    if (command === "list_connections") return [...db.connections.values()];
    if (command === "list_recents") return [];
    if (command === "save_connection") {
      const config = args.config as ConnectionEntry;
      db.saveCalls += 1;
      const id = config.id || `conn-${db.saveCalls}`;
      const saved = { ...config, id };
      db.connections.set(id, saved);
      return saved;
    }
    if (command === "delete_connection") {
      db.connections.delete(args.id as string);
      return null;
    }
    if (command === "test_connection") {
      return { engine: "sqlite", version: null, database: null, objectCount: 0 };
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

function entry(id: string, name: string): ConnectionEntry {
  return {
    id,
    name,
    engine: "sqlite",
    host: "",
    port: null,
    username: null,
    password: null,
    passwordStored: false,
    database: null,
    path: null,
  };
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

function setName(mounted: Awaited<ReturnType<typeof mountHome>>, value: string): void {
  const input = mounted.query<HTMLInputElement>('input[placeholder="e.g. Production MySQL"]');
  assert.ok(input, "the name field is rendered");
  input.value = value;
  input.dispatchEvent(new window.Event("input", { bubbles: true }));
}

test("the header New button presents the connection form as a modal overlay", async () => {
  installFakeBackend([]);
  const mounted = await mountHome();
  assert.equal(mounted.query("form.form"), null, "no form before the click");
  buttonByText(mounted, "New").click();
  mounted.flush();
  const form = mounted.query("form.form");
  assert.ok(form, "the click mounts the form");
  assert.ok(form.closest(".overlay"), "the form sits in the modal overlay, visible above the home");
  assert.match(mounted.text(), /New connection/);
  mounted.unmount();
});

test("the empty-state button opens the form in the overlay and Cancel closes it", async () => {
  installFakeBackend([]);
  const mounted = await mountHome();
  assert.ok(mounted.query(".empty-state"), "the empty state is shown with no connections");
  buttonByText(mounted, "New connection").click();
  mounted.flush();
  const form = mounted.query("form.form");
  assert.ok(form, "the empty-state button mounts the form");
  assert.ok(form.closest(".overlay"), "the form sits in the modal overlay");
  buttonByText(mounted, "Cancel").click();
  mounted.flush();
  assert.equal(mounted.query("form.form"), null, "Cancel closes the form");
  assert.equal(mounted.query(".overlay"), null, "the overlay is gone after Cancel");
  mounted.unmount();
});

test("create -> save -> listed without reloading the app", async () => {
  installFakeBackend([]);
  const mounted = await mountHome();
  buttonByText(mounted, "New").click();
  mounted.flush();
  setName(mounted, "shop");
  buttonByText(mounted, "Save connection").click();
  await new Promise((resolve) => setTimeout(resolve, 0));
  mounted.flush();
  assert.equal(db.saveCalls, 1, "save_connection ran once");
  assert.ok(
    [...db.connections.values()].some((conn) => conn.name === "shop"),
    "the backend stored the connection",
  );
  assert.equal(mounted.query("form.form"), null, "the form closes after saving");
  const card = mounted.query(".connection-card");
  assert.ok(card, "the new connection is listed without an app reload");
  assert.match(card.textContent ?? "", /shop/);
  assert.equal(mounted.query(".empty-state"), null, "the empty state is replaced by the grid");
  mounted.unmount();
});

test("edit reopens the connection in the modal and persists the new name", async () => {
  installFakeBackend([entry("c1", "shop")]);
  const mounted = await mountHome();
  const edit = mounted.query<HTMLButtonElement>('button[aria-label="Edit connection"]');
  assert.ok(edit, "the card offers edit");
  edit.click();
  mounted.flush();
  const form = mounted.query("form.form");
  assert.ok(form, "edit mounts the form");
  assert.ok(form.closest(".overlay"), "edit presents the form in the overlay");
  assert.match(mounted.text(), /Edit connection/);
  const name = mounted.query<HTMLInputElement>('input[placeholder="e.g. Production MySQL"]');
  assert.equal(name?.value, "shop", "the form is pre-filled with the connection");
  setName(mounted, "shop2");
  buttonByText(mounted, "Save changes").click();
  await new Promise((resolve) => setTimeout(resolve, 0));
  mounted.flush();
  assert.equal(db.connections.get("c1")?.name, "shop2", "the backend kept the id and new name");
  assert.match(
    mounted.query(".connection-card")?.textContent ?? "",
    /shop2/,
    "the card shows the new name without a reload",
  );
  mounted.unmount();
});

test("delete still works: confirm dialog removes the connection and returns to the empty state", async () => {
  installFakeBackend([entry("c1", "shop")]);
  const mounted = await mountHome();
  const del = mounted.query<HTMLButtonElement>('button[aria-label="Delete connection"]');
  assert.ok(del, "the card offers delete");
  del.click();
  mounted.flush();
  assert.ok(mounted.query(".overlay"), "the confirm dialog opens");
  assert.match(mounted.text(), /Delete connection/);
  const confirm = mounted.query<HTMLButtonElement>(".btn-danger");
  assert.ok(confirm, "the destructive button is rendered");
  confirm.click();
  await new Promise((resolve) => setTimeout(resolve, 0));
  mounted.flush();
  assert.equal(db.connections.size, 0, "delete_connection removed the entry");
  assert.equal(mounted.query(".connection-card"), null, "the card is gone");
  assert.ok(mounted.query(".empty-state"), "the home returns to the empty state");
  mounted.unmount();
});