import { test } from "node:test";
import assert from "node:assert/strict";
import { loadComponent, mountComponent, setInvoke } from "../testing/componentHarness.ts";
import type { MountedComponent } from "../testing/componentHarness.ts";
import type { ConnectionEntry, QueryNode, QueryNodeKind } from "../types.ts";

const connection: ConnectionEntry = {
  id: "conn-1",
  name: "local",
  engine: "sqlite",
  host: "",
  port: null,
  username: null,
  password: null,
  passwordStored: false,
  database: null,
  path: "/tmp/kestrel-test.db",
};

type ExplorerProps = {
  connection: ConnectionEntry;
  onOpen: (query: { path: string; content: string }) => void;
  extension?: "sql" | "py";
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
  folder("SQL"),
  folder("Python"),
  query("daily.sql", "SQL/daily.sql"),
  query("top.sql", "SQL/top.sql"),
  query("report.py", "Python/report.py", "py"),
  query("run.py", "Python/run.py", "py"),
];

let saved: QueryNode[] = structuredClone(SAVED);
const creates: { parent: string; name: string; kind: QueryNodeKind }[] = [];
const renames: { path: string; name: string }[] = [];

setInvoke(async (command, args) => {
  if (command === "list_queries") return structuredClone(saved);
  if (command === "read_query") return { path: args.path as string, content: "" };
  if (command === "create_query_node") {
    const parent = args.parent as string;
    const name = args.name as string;
    const kind = args.kind as QueryNodeKind;
    creates.push({ parent, name, kind });
    const path = parent === "" ? name : `${parent}/${name}`;
    const node =
      kind === "folder"
        ? folder(name, path)
        : query(name, path, name.toLowerCase().endsWith(".py") ? "py" : "sql");
    saved.push(node);
    return node;
  }
  if (command === "rename_query_node") {
    const path = args.path as string;
    const name = args.name as string;
    renames.push({ path, name });
    const index = saved.findIndex((node) => node.path === path);
    if (index < 0) return null;
    const parent = path.slice(0, path.lastIndexOf("/") + 1);
    saved[index] = { ...saved[index], name, path: `${parent}${name}` };
    return saved[index];
  }
  return null;
});

const Explorer = await loadComponent<ExplorerProps>(
  new URL("./QueryExplorer.svelte", import.meta.url).href,
);

async function settle(mounted: { flush(): void }): Promise<void> {
  for (let i = 0; i < 6; i += 1) await new Promise((resolve) => setTimeout(resolve, 0));
  mounted.flush();
  await Promise.resolve();
  mounted.flush();
}

async function renderExplorer(extension: "sql" | "py"): Promise<MountedComponent<ExplorerProps>> {
  const mounted = mountComponent(Explorer, { connection, onOpen: () => {}, extension });
  await settle(mounted);
  return mounted;
}

function openDraft(mounted: MountedComponent<ExplorerProps>, title: string): HTMLInputElement {
  const button = mounted.query<HTMLButtonElement>(`button[title="${title}"]`);
  assert.ok(button, `the explorer offers ${title}`);
  button.click();
  mounted.flush();
  const input = mounted.query<HTMLInputElement>(".draft-input");
  assert.ok(input, "the draft form opens");
  return input;
}

function typeDraft(mounted: MountedComponent<ExplorerProps>, value: string): void {
  const input = mounted.query<HTMLInputElement>(".draft-input");
  assert.ok(input, "the draft form is open");
  input.value = value;
  input.dispatchEvent(new window.Event("input", { bubbles: true }));
  mounted.flush();
}

async function submitDraft(mounted: MountedComponent<ExplorerProps>): Promise<void> {
  const form = mounted.query<HTMLFormElement>("form.draft");
  assert.ok(form, "the draft form is rendered");
  form.dispatchEvent(new window.Event("submit", { bubbles: true, cancelable: true }));
  await settle(mounted);
}

function selectRow(mounted: MountedComponent<ExplorerProps>, name: string): void {
  const row = mounted
    .queryAll<HTMLButtonElement>(".row-label")
    .find((button) => (button.textContent ?? "").includes(name));
  assert.ok(row, `the tree lists ${name}`);
  row.click();
  mounted.flush();
}

function startRename(mounted: MountedComponent<ExplorerProps>): void {
  const button = mounted
    .queryAll<HTMLButtonElement>(".row-actions button")
    .find((entry) => (entry.textContent ?? "").trim() === "Rename");
  assert.ok(button, "the selected row offers Rename");
  button.click();
  mounted.flush();
}

function draftError(mounted: MountedComponent<ExplorerProps>): string | null {
  return mounted.query(".draft-error")?.textContent ?? null;
}

function submitButton(mounted: MountedComponent<ExplorerProps>): HTMLButtonElement {
  const button = mounted.query<HTMLButtonElement>('form.draft button[type="submit"]');
  assert.ok(button, "the draft form has a submit button");
  return button;
}

function reset(): void {
  saved = structuredClone(SAVED);
  creates.length = 0;
  renames.length = 0;
}

test("the SQL create dialog asks for the name only and shows the fixed .sql suffix", async () => {
  reset();
  const mounted = await renderExplorer("sql");
  const input = openDraft(mounted, "New query");
  assert.equal(input.placeholder, "name", "the extension is not asked for");
  assert.equal(mounted.query(".draft-suffix")?.textContent, ".sql");
  typeDraft(mounted, "informe");
  assert.equal(draftError(mounted), null, "a plain name is a valid draft");
  mounted.unmount();
});

test("a plain name is created with the SQL explorer's extension", async () => {
  reset();
  const mounted = await renderExplorer("sql");
  openDraft(mounted, "New query");
  typeDraft(mounted, "informe");
  await submitDraft(mounted);
  assert.equal(creates.length, 1, "the draft is committed");
  assert.equal(creates[0].name, "informe.sql");
  assert.equal(creates[0].parent, "SQL");
  mounted.unmount();
});

test("the other explorer's extension is corrected instead of creating an invisible file", async () => {
  reset();
  const mounted = await renderExplorer("sql");
  openDraft(mounted, "New query");
  typeDraft(mounted, "informe.py");
  await submitDraft(mounted);
  assert.equal(creates.length, 1, "the draft is committed");
  assert.equal(creates[0].name, "informe.sql");
  mounted.unmount();
});

test("typing the right extension does not double it", async () => {
  reset();
  const mounted = await renderExplorer("sql");
  openDraft(mounted, "New query");
  typeDraft(mounted, "informe.sql");
  await submitDraft(mounted);
  assert.equal(creates.length, 1, "the draft is committed");
  assert.equal(creates[0].name, "informe.sql");
  mounted.unmount();
});

test("a name with its own dots keeps them and gains the explorer's suffix", async () => {
  reset();
  const mounted = await renderExplorer("sql");
  openDraft(mounted, "New query");
  typeDraft(mounted, "informe.2024");
  await submitDraft(mounted);
  assert.equal(creates.length, 1, "the draft is committed");
  assert.equal(creates[0].name, "informe.2024.sql");
  mounted.unmount();
});

test("creating a name whose normalized form is taken is refused", async () => {
  reset();
  const mounted = await renderExplorer("sql");
  openDraft(mounted, "New query");
  typeDraft(mounted, "top");
  assert.match(draftError(mounted)!, /already exists/, "the clash is judged on top.sql");
  assert.equal(submitButton(mounted).disabled, true, "Create stays disabled");
  await submitDraft(mounted);
  assert.equal(creates.length, 0, "nothing reaches the store");
  mounted.unmount();
});

test("the Python create dialog shows .py and creates .py files", async () => {
  reset();
  const mounted = await renderExplorer("py");
  const input = openDraft(mounted, "New script");
  assert.equal(input.placeholder, "name", "the extension is not asked for");
  assert.equal(mounted.query(".draft-suffix")?.textContent, ".py");
  typeDraft(mounted, "informe");
  await submitDraft(mounted);
  assert.equal(creates.length, 1, "the draft is committed");
  assert.equal(creates[0].name, "informe.py");
  assert.equal(creates[0].parent, "Python");
  mounted.unmount();
});

test("a .sql name typed in the Python explorer becomes a .py file", async () => {
  reset();
  const mounted = await renderExplorer("py");
  openDraft(mounted, "New script");
  typeDraft(mounted, "informe.sql");
  await submitDraft(mounted);
  assert.equal(creates.length, 1, "the draft is committed");
  assert.equal(creates[0].name, "informe.py");
  mounted.unmount();
});

test("rename starts from the base name and saves with the explorer's extension", async () => {
  reset();
  const mounted = await renderExplorer("sql");
  selectRow(mounted, "daily.sql");
  startRename(mounted);
  const input = mounted.query<HTMLInputElement>(".draft-input");
  assert.ok(input, "the draft form opens");
  assert.equal(input.value, "daily", "the field shows the name without its extension");
  assert.equal(draftError(mounted), null, "the dialog opens without a clash against itself");
  typeDraft(mounted, "weekly");
  await submitDraft(mounted);
  assert.equal(renames.length, 1, "the rename is committed");
  assert.equal(renames[0].path, "SQL/daily.sql");
  assert.equal(renames[0].name, "weekly.sql");
  mounted.unmount();
});

test("a rename typed with the other explorer's extension still lands on .sql", async () => {
  reset();
  const mounted = await renderExplorer("sql");
  selectRow(mounted, "top.sql");
  startRename(mounted);
  typeDraft(mounted, "weekly.py");
  await submitDraft(mounted);
  assert.equal(renames.length, 1, "the rename is committed");
  assert.equal(renames[0].name, "weekly.sql");
  mounted.unmount();
});

test("a rename typed with dots keeps them and gains the explorer's suffix", async () => {
  reset();
  const mounted = await renderExplorer("sql");
  selectRow(mounted, "top.sql");
  startRename(mounted);
  typeDraft(mounted, "informe.2024");
  await submitDraft(mounted);
  assert.equal(renames.length, 1, "the rename is committed");
  assert.equal(renames[0].name, "informe.2024.sql");
  mounted.unmount();
});

test("a rename whose normalized target is taken is refused", async () => {
  reset();
  const mounted = await renderExplorer("sql");
  selectRow(mounted, "top.sql");
  startRename(mounted);
  typeDraft(mounted, "daily");
  assert.match(draftError(mounted)!, /already exists/, "the clash is judged on daily.sql");
  await submitDraft(mounted);
  assert.equal(renames.length, 0, "nothing reaches the store");
  mounted.unmount();
});

test("rename in the Python explorer preloads the base name and saves .py", async () => {
  reset();
  const mounted = await renderExplorer("py");
  selectRow(mounted, "report.py");
  startRename(mounted);
  const input = mounted.query<HTMLInputElement>(".draft-input");
  assert.ok(input, "the draft form opens");
  assert.equal(input.value, "report", "the field shows the name without its extension");
  assert.equal(draftError(mounted), null, "the dialog opens without a clash against itself");
  typeDraft(mounted, "daily.sql");
  await submitDraft(mounted);
  assert.equal(renames.length, 1, "the rename is committed");
  assert.equal(renames[0].path, "Python/report.py");
  assert.equal(renames[0].name, "daily.py");
  mounted.unmount();
});
