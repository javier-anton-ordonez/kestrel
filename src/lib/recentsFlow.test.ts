// Flow tests for the home's Recents row (KES-45): the list comes from the
// backend, opening a connection moves it to the front, and a recent card opens
// the same workspace a saved-connection card does.
//
// The store itself (cap, dedupe, prune, backward compatibility) is Rust's
// (`src-tauri/src/config.rs`) — this file exercises the wiring, with a fake
// backend that answers `list_recents` and `touch_recent` the way the store does.
import { test } from "node:test";
import assert from "node:assert/strict";
import { loadComponent, mountComponent, setInvoke } from "./testing/componentHarness.ts";
import type { ConnectionEntry } from "./types.ts";

interface FakeDb {
  connections: Map<string, ConnectionEntry>;
  recents: string[];
}

let db: FakeDb;

function resolve(id: string): ConnectionEntry | null {
  return db.connections.get(id) ?? null;
}

function installFakeBackend(initial: ConnectionEntry[], recentIds: string[] = []): void {
  db = {
    connections: new Map(initial.map((c) => [c.id, c])),
    recents: [...recentIds],
  };
  setInvoke((command: string, args: Record<string, unknown>) => {
    if (command === "list_connections") return [...db.connections.values()];
    if (command === "list_recents") {
      return db.recents.map(resolve).filter((conn) => conn !== null);
    }
    if (command === "touch_recent") {
      const id = args.id as string;
      if (!db.connections.has(id)) throw new Error(`no saved connection with id ${id}`);
      db.recents = [id, ...db.recents.filter((recent) => recent !== id)];
      return db.recents.map(resolve).filter((conn) => conn !== null);
    }
    if (command === "save_connection") {
      const config = args.config as ConnectionEntry;
      db.connections.set(config.id, config);
      return config;
    }
    if (command === "delete_connection") {
      const id = args.id as string;
      db.connections.delete(id);
      db.recents = db.recents.filter((recent) => recent !== id);
      return null;
    }
    if (command === "get_schema") return { database: "test", objects: [] };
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
    path: `/tmp/${id}.db`,
  };
}

async function mountHome() {
  const App = await loadComponent<Record<string, never>>(
    new URL("../App.svelte", import.meta.url).href,
  );
  const mounted = mountComponent(App, {});
  await new Promise((resolve) => setTimeout(resolve, 0));
  mounted.flush();
  return mounted;
}

function recentCards(mounted: Awaited<ReturnType<typeof mountHome>>): HTMLButtonElement[] {
  return mounted.queryAll(".recent-card") as HTMLButtonElement[];
}

function recentLabels(mounted: Awaited<ReturnType<typeof mountHome>>): string[] {
  return mounted
    .queryAll(".recent-card .recent-card-label")
    .map((label) => (label.textContent ?? "").trim());
}

async function settle(mounted: Awaited<ReturnType<typeof mountHome>>): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve, 0));
  mounted.flush();
}

function buttonByText(
  mounted: Awaited<ReturnType<typeof mountHome>>,
  text: string,
): HTMLButtonElement {
  const button = mounted
    .queryAll("button")
    .find((candidate) => (candidate.textContent ?? "").trim() === text);
  assert.ok(button, `button "${text}" is rendered`);
  return button as HTMLButtonElement;
}

test("the Recents row renders the persisted connections, not the old sample cards", async () => {
  installFakeBackend([entry("c1", "shop"), entry("c2", "analytics")], ["c2", "c1"]);
  const mounted = await mountHome();

  assert.ok(mounted.query(".recents-row"), "the row is rendered");
  assert.deepEqual(recentLabels(mounted), ["analytics", "shop"], "backend order, most recent first");
  assert.doesNotMatch(mounted.text(), /Sample: Export orders/, "the sample cards are gone");
  mounted.unmount();
});

test("no recents hides the section instead of showing an empty strip", async () => {
  installFakeBackend([entry("c1", "shop")]);
  const mounted = await mountHome();

  assert.equal(mounted.query(".recents-row"), null, "nothing to show, nothing rendered");
  assert.doesNotMatch(mounted.text(), /Recents/);
  assert.match(mounted.text(), /Saved Connections/, "the rest of the home is intact");
  mounted.unmount();
});

test("clicking a saved connection opens it and moves it to the front of Recents", async () => {
  installFakeBackend([entry("c1", "shop"), entry("c2", "analytics")], ["c2"]);
  const mounted = await mountHome();
  assert.deepEqual(recentLabels(mounted), ["analytics"]);

  const card = mounted.query<HTMLButtonElement>(".connection-card .card-main");
  assert.ok(card, "the saved connection card is rendered");
  card.click();
  await settle(mounted);

  assert.deepEqual(db.recents, ["c1", "c2"], "opening moved c1 to the front");
  const back = mounted.query<HTMLButtonElement>('button[aria-label="Back to connections"]');
  assert.ok(back, "the workspace is open");
  back.click();
  await settle(mounted);
  assert.deepEqual(recentLabels(mounted), ["shop", "analytics"], "the home shows the new order");
  mounted.unmount();
});

test("editing a connection present in Recents refreshes the card and what it opens", async () => {
  installFakeBackend([entry("c1", "shop"), entry("c2", "analytics")], ["c1", "c2"]);
  const mounted = await mountHome();
  assert.deepEqual(recentLabels(mounted), ["shop", "analytics"]);

  const edit = mounted.query<HTMLButtonElement>('button[aria-label="Edit connection"]');
  assert.ok(edit, "the first card offers edit");
  edit.click();
  mounted.flush();
  const name = mounted.query<HTMLInputElement>('input[placeholder="e.g. Production MySQL"]');
  assert.ok(name, "the edit form is pre-filled");
  name.value = "shop-2";
  name.dispatchEvent(new window.Event("input", { bubbles: true }));
  buttonByText(mounted, "Save changes").click();
  await settle(mounted);

  assert.deepEqual(
    recentLabels(mounted),
    ["shop-2", "analytics"],
    "the Recents card follows the saved edit",
  );

  const recent = recentCards(mounted).find((card) => (card.textContent ?? "").includes("shop-2"));
  assert.ok(recent, "the edited connection is still the first recent");
  recent.click();
  await settle(mounted);

  assert.equal(mounted.query(".connection-card"), null, "the workspace replaced the home");
  assert.equal(
    mounted.query(".topbar-title")?.textContent?.trim(),
    "shop-2",
    "the workspace opened the entry as saved, not the stale cached one",
  );
  mounted.unmount();
});

test("clicking a recent card opens that connection with the same flow", async () => {
  installFakeBackend([entry("c1", "shop"), entry("c2", "analytics")], ["c2", "c1"]);
  const mounted = await mountHome();

  const recent = recentCards(mounted).find((card) =>
    (card.textContent ?? "").includes("analytics"),
  );
  assert.ok(recent, "the analytics recent card is rendered");
  recent.click();
  await settle(mounted);

  assert.equal(mounted.query(".connection-card"), null, "the home was replaced by the workspace");
  assert.match(mounted.text(), /analytics/, "the workspace belongs to the connection clicked");
  assert.deepEqual(db.recents, ["c2", "c1"], "the clicked connection stays at the front");
  mounted.unmount();
});

test("deleting a connection removes it from Recents as well", async () => {
  installFakeBackend([entry("c1", "shop"), entry("c2", "analytics")], ["c1", "c2"]);
  const mounted = await mountHome();
  assert.deepEqual(recentLabels(mounted), ["shop", "analytics"]);

  const del = mounted.queryAll('button[aria-label="Delete connection"]')[0] as
    | HTMLButtonElement
    | undefined;
  assert.ok(del, "the first card offers delete");
  del.click();
  mounted.flush();
  const confirm = mounted.query<HTMLButtonElement>(".btn-danger");
  assert.ok(confirm, "the confirm dialog is rendered");
  confirm.click();
  await settle(mounted);

  assert.deepEqual(recentLabels(mounted), ["analytics"], "the deleted connection left the row");
  mounted.unmount();
});
