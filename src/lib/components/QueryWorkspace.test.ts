import { test } from "node:test";
import assert from "node:assert/strict";
import { loadComponent, mountComponent, setInvoke } from "../testing/componentHarness.ts";
import type { MountedComponent } from "../testing/componentHarness.ts";
import type { ConnectionEntry, QueryNode } from "../types.ts";

const connection: ConnectionEntry = {
  id: "conn-1",
  name: "local",
  engine: "sqlite",
  host: "",
  port: null,
  username: null,
  password: null,
  database: null,
  path: "/tmp/kestrel-test.db",
};

const entry = { id: "sql", label: "SQL", icon: "code" };

type WorkspaceProps = {
  connection: ConnectionEntry;
  entry: { id: string; label: string; icon: string };
};

function folder(name: string, path = name): QueryNode {
  return {
    name,
    path,
    kind: "folder",
    extension: null,
    sizeBytes: null,
    modifiedMs: 100,
  };
}

function query(name: string, path: string, extension = "sql"): QueryNode {
  return {
    name,
    path,
    kind: "query",
    extension,
    sizeBytes: 12,
    modifiedMs: 200,
  };
}

const SAVED: QueryNode[] = [
  folder("reports"),
  folder("scripts"),
  query("top.sql", "top.sql"),
  query("report.py", "report.py", "py"),
  query("daily.sql", "reports/daily.sql"),
  query("extra.py", "reports/extra.py", "py"),
  query("nightly.py", "scripts/nightly.py", "py"),
];

let saved: QueryNode[] = structuredClone(SAVED);

setInvoke(async (command, args) => {
  if (command === "list_queries") return structuredClone(saved);
  if (command === "create_query_node") {
    const parent = args.parent as string;
    const name = args.name as string;
    const path = parent === "" ? name : `${parent}/${name}`;
    const node = args.kind === "folder" ? folder(name, path) : query(name, path);
    saved.push(node);
    return node;
  }
  return null;
});

const Workspace = await loadComponent<WorkspaceProps>(
  new URL("./workspaces/QueryWorkspace.svelte", import.meta.url).href,
);

async function settle(mounted: { flush(): void }): Promise<void> {
  for (let i = 0; i < 6; i += 1) await new Promise((resolve) => setTimeout(resolve, 0));
  mounted.flush();
  await Promise.resolve();
  mounted.flush();
}

async function renderWorkspace(): Promise<MountedComponent<WorkspaceProps>> {
  const mounted = mountComponent(Workspace, { connection, entry });
  await settle(mounted);
  return mounted;
}

function rowNames(mounted: MountedComponent<WorkspaceProps>): string[] {
  return mounted
    .queryAll(".row-name")
    .map((row) => row.textContent ?? "")
    .sort();
}

test("the SQL explorer lists only .sql files and the folders that still hold one", async () => {
  const mounted = await renderWorkspace();
  assert.deepEqual(rowNames(mounted), ["reports", "top.sql"]);
  mounted.unmount();
});

test("New query in the SQL workspace still defaults to .sql", async () => {
  const mounted = await renderWorkspace();
  const button = mounted.query<HTMLButtonElement>('button[title="New query"]');
  assert.ok(button, "the SQL page offers New query");
  button.click();
  mounted.flush();
  const input = mounted.query<HTMLInputElement>(".draft-input");
  assert.ok(input, "the draft form opens");
  assert.equal(input.placeholder, "name.sql");
  mounted.unmount();
});

test("New folder lands in the SQL explorer as a visible row", async () => {
  saved = structuredClone(SAVED);
  const mounted = await renderWorkspace();
  const button = mounted.query<HTMLButtonElement>('button[title="New folder"]');
  assert.ok(button, "the SQL page offers New folder");
  button.click();
  mounted.flush();
  const input = mounted.query<HTMLInputElement>(".draft-input");
  assert.ok(input, "the draft form opens");
  input.value = "archive";
  input.dispatchEvent(new window.Event("input", { bubbles: true }));
  mounted.flush();
  const form = mounted.query<HTMLFormElement>("form.draft");
  assert.ok(form, "the draft form is rendered");
  form.dispatchEvent(new window.Event("submit", { bubbles: true, cancelable: true }));
  await settle(mounted);
  assert.deepEqual(rowNames(mounted), ["archive", "reports", "top.sql"]);
  mounted.unmount();
});
