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
  folder("reports", "SQL/reports"),
  query("daily.sql", "SQL/daily.sql"),
  query("top.sql", "SQL/top.sql"),
  query("old.sql", "SQL/reports/old.sql"),
  query("report.py", "Python/report.py", "py"),
  query("run.py", "Python/run.py", "py"),
];

let saved: QueryNode[] = structuredClone(SAVED);
const creates: { parent: string; name: string; kind: QueryNodeKind }[] = [];
const renames: { path: string; name: string }[] = [];
const moves: { path: string; newParent: string }[] = [];
const deletes: string[] = [];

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
  if (command === "move_query_node") {
    const path = args.path as string;
    const newParent = args.newParent as string;
    moves.push({ path, newParent });
    const index = saved.findIndex((node) => node.path === path);
    if (index < 0) return null;
    const name = path.slice(path.lastIndexOf("/") + 1);
    saved[index] = { ...saved[index], path: `${newParent}/${name}` };
    return saved[index];
  }
  if (command === "delete_query_node") {
    const path = args.path as string;
    deletes.push(path);
    saved = saved.filter((node) => node.path !== path && !node.path.startsWith(`${path}/`));
    return null;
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
  moves.length = 0;
  deletes.length = 0;
}

function rowLi(mounted: MountedComponent<ExplorerProps>, name: string): HTMLLIElement {
  const li = mounted
    .queryAll<HTMLLIElement>(".tree-row")
    .find((entry) => (entry.textContent ?? "").includes(name));
  assert.ok(li, `the tree lists ${name}`);
  return li;
}

function fireKey(target: EventTarget, key: string): void {
  target.dispatchEvent(
    new window.KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }),
  );
}

function rowLabel(mounted: MountedComponent<ExplorerProps>, name: string): HTMLButtonElement {
  const label = rowLi(mounted, name).querySelector<HTMLButtonElement>(".row-label");
  assert.ok(label, `the ${name} row has a label button`);
  return label;
}

function transfer(): DataTransfer {
  const store = new Map<string, string>();
  return {
    setData: (type: string, value: string) => void store.set(type, value),
    getData: (type: string) => store.get(type) ?? "",
    dropEffect: "none",
    effectAllowed: "move",
    types: [],
    files: [],
  } as unknown as DataTransfer;
}

function drag(type: string): Event & { dataTransfer: DataTransfer } {
  const event = new window.Event(type, {
    bubbles: true,
    cancelable: true,
  }) as Event & { dataTransfer: DataTransfer };
  event.dataTransfer = transfer();
  return event;
}

function rightClick(mounted: MountedComponent<ExplorerProps>, name: string): void {
  rowLi(mounted, name).dispatchEvent(
    new window.MouseEvent("contextmenu", {
      bubbles: true,
      cancelable: true,
      clientX: 40,
      clientY: 60,
    }),
  );
  mounted.flush();
}

function menuLabels(mounted: MountedComponent<ExplorerProps>): string[] {
  return mounted
    .queryAll<HTMLButtonElement>(".ctx-item")
    .map((button) => button.querySelector("span")?.textContent ?? "");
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

test("the panel title reads Scripts for Python and Queries for SQL", async () => {
  const sql = await renderExplorer("sql");
  assert.equal(sql.query(".explorer-title")?.textContent, "Queries");
  sql.unmount();
  const py = await renderExplorer("py");
  assert.equal(py.query(".explorer-title")?.textContent, "Scripts");
  py.unmount();
});

test("the header actions are icon buttons whose native titles carry the meaning", async () => {
  const mounted = await renderExplorer("sql");
  const actions = mounted.queryAll<HTMLButtonElement>(".head-actions button");
  assert.equal(actions.length, 3, "new folder, new query and refresh");
  assert.deepEqual(
    actions.map((button) => button.title),
    ["New folder", "New query", "Refresh"],
  );
  for (const button of actions) {
    assert.equal((button.textContent ?? "").trim(), "", "the button reads as an icon, not a word");
  }
  mounted.unmount();
  const py = await renderExplorer("py");
  const titles = py
    .queryAll<HTMLButtonElement>(".head-actions button")
    .map((button) => button.title);
  assert.deepEqual(titles, ["New folder", "New script", "Refresh"]);
  py.unmount();
});

test("the create dialog confirms with a check icon and cancels with an X", async () => {
  reset();
  const mounted = await renderExplorer("sql");
  openDraft(mounted, "New query");
  const confirm = submitButton(mounted);
  assert.equal(confirm.title, "Create");
  assert.equal((confirm.textContent ?? "").trim(), "", "the confirm button is the check icon");
  const cancel = mounted.query<HTMLButtonElement>('form.draft button[type="button"]');
  assert.ok(cancel, "the dialog offers a cancel");
  assert.equal(cancel.title, "Cancel");
  assert.equal((cancel.textContent ?? "").trim(), "", "the cancel button is the X icon");
  cancel.click();
  mounted.flush();
  assert.ok(mounted.query(".draft-input") === null, "the X closes the dialog");
  mounted.unmount();
});

test("the Move controls are gone from the footer", async () => {
  const mounted = await renderExplorer("sql");
  selectRow(mounted, "daily.sql");
  assert.ok(mounted.query(".move-select") === null, "no move select");
  const labels = mounted
    .queryAll<HTMLButtonElement>(".row-actions button")
    .map((button) => (button.textContent ?? "").trim());
  assert.ok(!labels.includes("Move"), `the footer holds ${labels.join(", ")}, no Move`);
  assert.ok(labels.includes("Rename") && labels.includes("Delete"), "the footer actions still work");
  mounted.unmount();
});

test("right-click on a file opens the context menu with the panel's actions", async () => {
  reset();
  const mounted = await renderExplorer("sql");
  rightClick(mounted, "daily.sql");
  assert.ok(mounted.query(".ctx-menu"), "the menu is open");
  assert.deepEqual(menuLabels(mounted), ["Open", "Rename", "Delete", "New File", "New Folder"]);
  const rename = mounted
    .queryAll<HTMLButtonElement>(".ctx-item")
    .find((button) => button.querySelector("span")?.textContent === "Rename");
  assert.ok(rename);
  rename.click();
  mounted.flush();
  assert.ok(mounted.query(".ctx-menu") === null, "the menu closes on an action");
  const input = mounted.query<HTMLInputElement>(".draft-input");
  assert.ok(input, "the rename draft opens");
  assert.equal(input.value, "daily");
  mounted.unmount();
});

test("right-click on a folder offers the creations and no Open", async () => {
  reset();
  const mounted = await renderExplorer("sql");
  rightClick(mounted, "reports");
  assert.deepEqual(menuLabels(mounted), ["Rename", "Delete", "New File", "New Folder"]);
  mounted.unmount();
});

test("Delete on a focused row asks for confirmation and the confirm deletes", async () => {
  reset();
  const mounted = await renderExplorer("sql");
  fireKey(rowLabel(mounted, "daily.sql"), "Delete");
  mounted.flush();
  const dialog = mounted.query(".dialog");
  assert.ok(dialog, "the confirmation dialog opens");
  const confirm = dialog.querySelector<HTMLButtonElement>(".btn-danger");
  assert.ok(confirm);
  confirm.click();
  await settle(mounted);
  assert.deepEqual(deletes, ["SQL/daily.sql"], "the store was asked to delete");
  assert.ok(!mounted.text().includes("daily.sql"), "the row is gone");
  mounted.unmount();
});

test("F2 on a focused row starts the inline rename with its base name", async () => {
  reset();
  const mounted = await renderExplorer("sql");
  fireKey(rowLabel(mounted, "top.sql"), "F2");
  mounted.flush();
  const input = mounted.query<HTMLInputElement>(".draft-input");
  assert.ok(input, "the rename draft opens");
  assert.equal(input.value, "top");
  const confirm = submitButton(mounted);
  assert.equal(confirm.title, "Rename");
  assert.equal((confirm.textContent ?? "").trim(), "");
  mounted.unmount();
});

test("dragging a file onto a folder moves it there with the folder highlighted", async () => {
  reset();
  const mounted = await renderExplorer("sql");
  const file = rowLi(mounted, "daily.sql");
  const target = rowLi(mounted, "reports");
  file.dispatchEvent(drag("dragstart"));
  mounted.flush();
  target.dispatchEvent(drag("dragover"));
  mounted.flush();
  assert.ok(target.classList.contains("is-drop-target"), "the destination shows itself as the target");
  target.dispatchEvent(drag("drop"));
  await settle(mounted);
  assert.deepEqual(moves, [{ path: "SQL/daily.sql", newParent: "SQL/reports" }]);
  assert.equal(
    rowLi(mounted, "daily.sql").dataset.path,
    "SQL/reports/daily.sql",
    "the file now lives under its new folder",
  );
  file.dispatchEvent(drag("dragend"));
  mounted.flush();
  assert.ok(
    !target.classList.contains("is-drop-target"),
    "the highlight is gone once the drag is over",
  );
  mounted.unmount();
});

test("dropping on the panel background moves the node back to the workspace root", async () => {
  reset();
  const mounted = await renderExplorer("sql");
  rowLi(mounted, "reports").querySelector<HTMLButtonElement>(".row-twisty")?.click();
  mounted.flush();
  rowLi(mounted, "old.sql").dispatchEvent(drag("dragstart"));
  mounted.flush();
  const tree = mounted.query<HTMLElement>("ul.tree");
  assert.ok(tree, "the tree is rendered");
  tree.dispatchEvent(drag("dragover"));
  mounted.flush();
  assert.ok(tree.classList.contains("is-drop-root"), "the background shows itself as the target");
  tree.dispatchEvent(drag("drop"));
  await settle(mounted);
  assert.deepEqual(moves, [{ path: "SQL/reports/old.sql", newParent: "SQL" }]);
  mounted.unmount();
});
