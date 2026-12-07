import { test } from "node:test";
import assert from "node:assert/strict";
import { loadComponent, mountComponent, setInvoke } from "../testing/componentHarness.ts";
import type { MountedComponent } from "../testing/componentHarness.ts";
import type { ConnectionEntry, SchemaObject, TableCell, TablePage } from "../types.ts";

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

function tableOf(columns: SchemaObject["columns"]): SchemaObject {
  return {
    name: "people",
    kind: "table",
    columns,
    primaryKey: ["id"],
    foreignKeys: [],
    indexes: [],
  };
}

const TABLE = tableOf([
  { name: "id", dataType: "INTEGER", nullable: false, binary: false },
  { name: "name", dataType: "TEXT", nullable: true, binary: false },
]);

const cell = (value: string): TableCell => ({ type: "text", value });

const page = (): TablePage => ({
  columns: ["id", "name"],
  rows: [
    [{ type: "integer", value: "1" }, cell("Ada")],
    [{ type: "integer", value: "2" }, cell("Grace")],
  ],
  totalRows: 2,
  offset: 0,
  limit: 500,
});

type GridProps = { connection: ConnectionEntry; table: SchemaObject };
type Grid = MountedComponent<GridProps>;

type Invoke = (command: string, args: Record<string, unknown>) => unknown;

let mock: Invoke = () => null;
setInvoke((command, args) => mock(command, args));

const Grid = await loadComponent<GridProps>(new URL("./DataGrid.svelte", import.meta.url).href);

async function renderGrid(config: Invoke = () => null): Promise<Grid> {
  mock = (command, args) => {
    if (command === "get_table_page") return Promise.resolve(page());
    return config(command, args);
  };
  const grid = mountComponent<GridProps>(Grid, {
    connection,
    table: structuredClone(TABLE),
  });
  await settle(grid);
  return grid;
}

async function settle(grid: { flush(): void }): Promise<void> {
  for (let i = 0; i < 6; i += 1) await new Promise((resolve) => setTimeout(resolve, 0));
  grid.flush();
  await Promise.resolve();
  grid.flush();
}

interface DomWindow extends Window {
  Event: typeof Event;
  KeyboardEvent: typeof KeyboardEvent;
  MouseEvent: typeof MouseEvent;
}

function windowOf(target: HTMLElement): DomWindow {
  return target.ownerDocument.defaultView as unknown as DomWindow;
}

function fire(target: EventTarget, type: string, init?: Record<string, unknown>): void {
  const window = windowOf(target as unknown as HTMLElement);
  target.dispatchEvent(new window.Event(type, { bubbles: true, ...init }));
}

function fireKey(target: EventTarget, key: string, init?: Record<string, unknown>): boolean {
  const window = windowOf(target as unknown as HTMLElement);
  return target.dispatchEvent(
    new window.KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init }),
  );
}

function rowChecks(target: HTMLElement): HTMLInputElement[] {
  return [...target.querySelectorAll<HTMLInputElement>(".grid-body .grid-row .row-check")].filter(
    (box) => box.closest(".grid-row--new, .grid-row--draft") === null,
  );
}

function tickRow(target: HTMLElement): void {
  const box = rowChecks(target)[0];
  assert.ok(box, "the first loaded row has a checkbox");
  box.checked = true;
  fire(box, "change");
}

function button(target: HTMLElement, label: string): HTMLButtonElement {
  const found = [...target.querySelectorAll("button")].find((candidate) =>
    candidate.textContent?.includes(label),
  );
  assert.ok(found, `a "${label}" button is rendered`);
  return found;
}

function dialog(target: HTMLElement): Element | null {
  return target.querySelector(".dialog");
}

async function openDeleteDialog(grid: Grid): Promise<void> {
  tickRow(grid.target);
  await settle(grid);
  button(grid.target, "Delete").click();
  await settle(grid);
}

function cellAt(target: HTMLElement, row: number, column: number): HTMLElement {
  const element = target.querySelector<HTMLElement>(`[data-cell="${row}:${column}"]`);
  assert.ok(element, `cell ${row}:${column} is mounted`);
  return element;
}

test("a served page after a refused delete ends the dialog instead of resurrecting it", async () => {
  const grid = await renderGrid(() => Promise.reject(new Error("FOREIGN KEY constraint failed")));
  await openDeleteDialog(grid);
  assert.ok(dialog(grid.target), "the confirmation opens for the ticked row");

  const confirm = grid.target.querySelector<HTMLButtonElement>(".dialog .btn-danger");
  assert.ok(confirm, "the dialog offers its own confirm");
  confirm.click();
  await settle(grid);
  assert.match(grid.text(), /FOREIGN KEY constraint failed/);
  assert.ok(dialog(grid.target), "the refusal renders inside the dialog");

  button(grid.target, "Refresh").click();
  await settle(grid);
  assert.equal(dialog(grid.target), null, "a served page ends the dialog");

  tickRow(grid.target);
  await settle(grid);
  assert.equal(dialog(grid.target), null, "a fresh selection does not revive the closed refusal");
  grid.unmount();
});

test("a refused delete leaves the grid writable instead of stuck busy", async () => {
  const grid = await renderGrid(() => Promise.reject(new Error("permission denied")));
  await openDeleteDialog(grid);
  const confirm = grid.target.querySelector<HTMLButtonElement>(".dialog .btn-danger");
  assert.ok(confirm, "the dialog offers its own confirm");
  confirm.click();
  await settle(grid);

  assert.equal(
    button(grid.target, "Insert row").disabled,
    false,
    "the write controls are usable after a refusal",
  );
  assert.equal(rowChecks(grid.target)[0]?.disabled, false, "the row checkboxes are usable too");
  grid.unmount();
});

test("a delete in flight cannot be dismissed out from under its own error", async () => {
  let release: (rows: number) => void = () => {};
  const grid = await renderGrid(
    (command) =>
      new Promise<number>((resolve) => {
        if (command === "delete_rows") release = resolve;
      }),
  );
  await openDeleteDialog(grid);
  const confirm = grid.target.querySelector<HTMLButtonElement>(".dialog .btn-danger");
  assert.ok(confirm, "the dialog offers its own confirm");
  confirm.click();
  await settle(grid);
  assert.ok(dialog(grid.target), "the dialog stays while the delete runs");
  assert.match(grid.target.textContent ?? "", /Deleting/);

  const window = windowOf(grid.target);
  window.dispatchEvent(new window.KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  await settle(grid);
  assert.ok(dialog(grid.target), "Escape cannot close a dialog with a delete in flight");

  const close = grid.target.querySelector<HTMLButtonElement>(".dialog .icon-btn-sm");
  assert.ok(close, "the dialog has its own close control");
  close.click();
  await settle(grid);
  assert.ok(dialog(grid.target), "its close control cannot close a delete in flight either");

  release(1);
  await settle(grid);
  grid.unmount();
});

test("Insert row does not discard the row already being filled in", async () => {
  const grid = await renderGrid();
  button(grid.target, "Insert row").click();
  await settle(grid);
  const editor = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(editor, "a new row opens an editor");
  editor.value = "typed by the user";
  fire(editor, "input");
  await settle(grid);
  assert.equal(editor.value, "typed by the user");

  button(grid.target, "Insert row").click();
  await settle(grid);
  const stillOpen = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(stillOpen, "the pending row's editor is still open");
  assert.equal(stillOpen.value, "typed by the user", "what was typed survives the second click");
  assert.ok(grid.target.querySelector(".grid-row--new"), "the pending row is not restarted");
  grid.unmount();
});

test("a rejected write keeps the cell editor open with what was typed", async () => {
  const grid = await renderGrid(() => Promise.reject(new Error("trigger exploded")));
  const cell = cellAt(grid.target, 0, 1);
  fire(cell, "dblclick");
  await settle(grid);
  const editor = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(editor, "a cell editor opens on the stored row");
  editor.value = "typed by the user";
  fire(editor, "input");
  await settle(grid);
  fireKey(editor, "Enter");
  await settle(grid);

  const reopened = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(reopened, "the editor survives the engine's refusal");
  assert.equal(reopened.value, "typed by the user", "the typing is still what the user wanted");
  assert.match(grid.target.textContent ?? "", /trigger exploded/);
  grid.unmount();
});

test("a write that cannot be built keeps the editor and says nothing was saved", async () => {
  const grid = await renderGrid();
  const cell = cellAt(grid.target, 0, 1);
  fire(cell, "dblclick");
  await settle(grid);
  const editor = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(editor, "a cell editor opens on the stored row");
  editor.value = "typed by the user";
  fire(editor, "input");
  await settle(grid);

  grid.props.table = tableOf([{ name: "id", dataType: "INTEGER", nullable: false, binary: false }]);
  grid.flush();
  fireKey(editor, "Enter");
  await settle(grid);

  assert.ok(
    grid.target.querySelector<HTMLInputElement>(".cell-editor"),
    "the editor is not closed when its write cannot be built",
  );
  assert.match(grid.target.textContent ?? "", /Nothing was saved/);
  grid.unmount();
});

test("Shift+Tab walks the cell editor back, an exact mirror of Tab", async () => {
  const grid = await renderGrid();
  fire(cellAt(grid.target, 0, 1), "dblclick");
  await settle(grid);
  const opened = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(opened, "the cell editor opens on the double-clicked column");
  assert.equal(opened.getAttribute("aria-label"), "Edit name");

  fireKey(opened, "Unidentified", { shiftKey: true, code: "Tab" });
  await settle(grid);
  const stepped = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(stepped, "the editor stays open while the walk runs");
  assert.equal(
    stepped.getAttribute("aria-label"),
    "Edit id",
    "WebKitGTK delivers Shift+Tab as ISO Left Tab: key Unidentified, code Tab",
  );

  fireKey(stepped, "Unidentified", { shiftKey: true, code: "Tab" });
  await settle(grid);
  const atFirst = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.equal(
    atFirst?.getAttribute("aria-label"),
    "Edit id",
    "at the first editable column Shift+Tab does not move",
  );

  fireKey(atFirst as HTMLInputElement, "Tab");
  await settle(grid);
  const forward = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.equal(
    forward?.getAttribute("aria-label"),
    "Edit name",
    "Tab still walks forward as it always did",
  );

  fireKey(forward as HTMLInputElement, "Tab", { shiftKey: true, code: "Tab" });
  await settle(grid);
  const shiftedTabFace = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.equal(
    shiftedTabFace?.getAttribute("aria-label"),
    "Edit id",
    "the other face of Shift+Tab, key Tab with shift, walks back too",
  );
  grid.unmount();
});

test("without an editor open, Tab walks one column and leaves only at the row's edge", async () => {
  const grid = await renderGrid();
  assert.equal(cellAt(grid.target, 0, 0).getAttribute("tabindex"), "0", "the first cell holds the stop");

  const taken = fireKey(cellAt(grid.target, 0, 0), "Tab");
  await settle(grid);
  assert.equal(taken, false, "the grid takes Tab while the row has a column to move to");
  assert.equal(cellAt(grid.target, 0, 1).getAttribute("tabindex"), "0", "Tab moved one column");

  const leftGrid = fireKey(cellAt(grid.target, 0, 1), "Tab");
  await settle(grid);
  assert.equal(leftGrid, true, "the last column leaves Tab to the browser for the next control");
  assert.equal(
    cellAt(grid.target, 0, 1).getAttribute("tabindex"),
    "0",
    "Tab never wraps into the next row",
  );

  const back = fireKey(cellAt(grid.target, 0, 1), "Unidentified", { shiftKey: true, code: "Tab" });
  await settle(grid);
  assert.equal(back, false, "Shift+Tab is taken while the row has a column to move back to");
  assert.equal(cellAt(grid.target, 0, 0).getAttribute("tabindex"), "0", "Shift+Tab moved one column back");

  const backOut = fireKey(cellAt(grid.target, 0, 0), "Unidentified", {
    shiftKey: true,
    code: "Tab",
  });
  await settle(grid);
  assert.equal(backOut, true, "the first column leaves Shift+Tab to the browser for the previous control");
  assert.equal(cellAt(grid.target, 0, 0).getAttribute("tabindex"), "0");

  const down = fireKey(cellAt(grid.target, 0, 0), "ArrowDown");
  await settle(grid);
  assert.equal(down, false, "the arrows are still taken by the grid");
  assert.equal(cellAt(grid.target, 1, 0).getAttribute("tabindex"), "0", "the arrows still walk rows");
  grid.unmount();
});

test("with the editor open, a stored cell keeps leaving the grid on Tab", async () => {
  const grid = await renderGrid();
  fire(cellAt(grid.target, 0, 1), "dblclick");
  await settle(grid);
  assert.ok(grid.target.querySelector(".cell-editor"), "the cell editor is open");

  const out = fireKey(cellAt(grid.target, 1, 0), "Tab");
  await settle(grid);
  assert.equal(
    out,
    true,
    "the draft walk owns Tab while a draft is open; a stored cell hands Tab to the browser as it always did",
  );
  assert.ok(grid.target.querySelector(".cell-editor"), "the open editor is untouched");
  grid.unmount();
});