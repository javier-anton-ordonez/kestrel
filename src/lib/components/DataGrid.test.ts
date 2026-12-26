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
  passwordStored: false,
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

const pageWithOpaqueKey = (): TablePage => ({
  columns: ["id", "name"],
  rows: [
    [{ type: "integer", value: "1" }, cell("Ada")],
    [{ type: "blob", value: { byteLength: 4 } }, cell("Locked")],
    [{ type: "integer", value: "3" }, cell("Huey")],
  ],
  totalRows: 3,
  offset: 0,
  limit: 500,
});

type GridProps = { connection: ConnectionEntry; table: SchemaObject };
type Grid = MountedComponent<GridProps>;

type Invoke = (command: string, args: Record<string, unknown>) => unknown;

let mock: Invoke = () => null;
setInvoke((command, args) => mock(command, args));

const Grid = await loadComponent<GridProps>(new URL("./DataGrid.svelte", import.meta.url).href);

async function renderGrid(config: Invoke = () => null, served: TablePage = page()): Promise<Grid> {
  mock = (command, args) => {
    if (command === "get_table_page") return Promise.resolve(served);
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
test("Ctrl+ArrowDown with the editor open moves it to the same column of the next row", async () => {
  const grid = await renderGrid();
  fire(cellAt(grid.target, 0, 1), "dblclick");
  await settle(grid);
  const opened = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(opened, "the cell editor opens on the double-clicked cell");
  assert.equal(opened.value, "Ada");

  const taken = fireKey(opened, "ArrowDown", { ctrlKey: true });
  await settle(grid);
  assert.equal(taken, false, "the grid takes Ctrl+ArrowDown instead of leaving it to the input");

  const jumped = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(jumped, "the editor is still open");
  assert.equal(jumped.getAttribute("aria-label"), "Edit name", "the same column, one row down");
  assert.equal(jumped.value, "Grace", "on the next row's value");
  assert.equal(jumped.selectionStart, 0, "the value is selected");
  assert.equal(jumped.selectionEnd, "Grace".length, "ready to type over it, as with a click-open");
  assert.equal(dialog(grid.target), null, "nothing pending, so nothing asks");

  const walkedTab = fireKey(jumped, "Tab", { shiftKey: true });
  await settle(grid);
  assert.equal(walkedTab, false, "the walk still owns Tab after a jump");
  const walked = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(walked, "the editor is still open after the walk");
  assert.equal(walked.getAttribute("aria-label"), "Edit id", "Shift+Tab walks a column as it always did");
  assert.equal(walked.value, "2", "still on the row the jump landed on");
  assert.equal(walked.selectionStart, walked.value.length, "the walk leaves the caret at the end, not a selection");
  assert.equal(walked.selectionEnd, walked.value.length);

  fireKey(walked, "Escape");
  await settle(grid);
  assert.equal(grid.target.querySelector(".cell-editor"), null, "Escape still throws the draft away");
  assert.equal(
    cellAt(grid.target, 1, 1).getAttribute("tabindex"),
    "0",
    "the grid's tab stop followed the editor to the row it jumped to",
  );
  grid.unmount();
});

test("a pending change asks with the existing discard dialog: confirm jumps, cancel stays", async () => {
  const grid = await renderGrid();
  fire(cellAt(grid.target, 0, 1), "dblclick");
  await settle(grid);
  const editor = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(editor, "the cell editor opens");
  editor.value = "Ada2";
  fire(editor, "input");
  await settle(grid);

  const taken = fireKey(editor, "ArrowDown", { ctrlKey: true });
  await settle(grid);
  assert.equal(taken, false, "the key is taken even though it cannot jump yet");
  const ask = dialog(grid.target);
  assert.ok(ask, "what is typed would be lost, so the jump asks first");
  assert.match(ask.textContent ?? "", /throws them away/, "the existing discard dialog, not a new one");
  assert.ok(button(grid.target, "Discard and edit"), "the existing dialog's own confirm");

  button(grid.target, "Cancel").click();
  await settle(grid);
  assert.equal(dialog(grid.target), null, "cancel closes the question");
  const stayed = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(stayed, "the editor is still open after cancel");
  assert.equal(stayed.value, "Ada2", "cancel keeps the editor where it was, with what was typed");
  assert.equal(stayed.getAttribute("aria-label"), "Edit name", "and on the row it was editing");

  const askedAgain = fireKey(stayed, "ArrowDown", { ctrlKey: true });
  await settle(grid);
  assert.equal(askedAgain, false, "the jump asks again");
  const confirm = grid.target.querySelector<HTMLButtonElement>(".dialog .btn-danger");
  assert.ok(confirm, "the dialog offers its own confirm");
  confirm.click();
  await settle(grid);
  assert.equal(dialog(grid.target), null, "confirming answers it");
  const jumped = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(jumped, "the editor is open after confirming");
  assert.equal(jumped.value, "Grace", "confirm jumps to the target cell");
  assert.equal(jumped.selectionStart, 0, "selected and ready to type, as a click-open would be");
  assert.equal(jumped.selectionEnd, "Grace".length);
  grid.unmount();
});

test("at the page edges Ctrl+Arrow does nothing and leaves the editor unbroken", async () => {
  const grid = await renderGrid();
  fire(cellAt(grid.target, 0, 1), "dblclick");
  await settle(grid);
  const atTop = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(atTop, "the editor opens on the first row");

  const up = fireKey(atTop, "ArrowUp", { ctrlKey: true });
  await settle(grid);
  assert.equal(up, false, "the key is still the grid's, it simply has nowhere to go");
  const afterUp = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(afterUp, "the editor survives the refused jump");
  assert.equal(afterUp.value, "Ada", "the first row stays put");
  assert.equal(afterUp.getAttribute("aria-label"), "Edit name");
  assert.equal(dialog(grid.target), null, "a refused jump does not ask about anything");

  fire(cellAt(grid.target, 1, 1), "dblclick");
  await settle(grid);
  const atBottom = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(atBottom, "the editor moves to the last row the ordinary way");
  assert.equal(atBottom.value, "Grace");

  const down = fireKey(atBottom, "ArrowDown", { ctrlKey: true });
  await settle(grid);
  assert.equal(down, false, "the key is taken with nowhere to go");
  const afterDown = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(afterDown, "the editor survives that refused jump too");
  assert.equal(afterDown.value, "Grace", "the last row stays put");
  assert.equal(afterDown.getAttribute("aria-label"), "Edit name", "the editor is still whole");
  assert.equal(dialog(grid.target), null);
  grid.unmount();
});

test("a target cell that takes no editor moves only the grid focus, and the walk carries on", async () => {
  const grid = await renderGrid(() => null, pageWithOpaqueKey());
  fire(cellAt(grid.target, 0, 1), "dblclick");
  await settle(grid);
  const editor = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(editor, "the editor opens on the row that takes edits");
  assert.equal(editor.value, "Ada");

  const taken = fireKey(editor, "ArrowDown", { ctrlKey: true });
  await settle(grid);
  assert.equal(taken, false, "the key is taken");
  const target = cellAt(grid.target, 1, 1);
  assert.equal(target.getAttribute("tabindex"), "0", "the grid focus moved to the target cell");
  assert.equal(
    grid.target.ownerDocument.activeElement,
    target,
    "DOM focus followed it, so the keyboard is not stuck in the editor",
  );
  const stillThere = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(stillThere, "the editor of the row it came from is untouched");
  assert.equal(stillThere.value, "Ada", "no editor opened on the row that takes none");
  assert.equal(dialog(grid.target), null, "nothing was discarded, so nothing asks");

  const further = fireKey(target, "ArrowDown");
  await settle(grid);
  assert.equal(further, false, "the arrows keep walking from the new focus");
  assert.equal(
    cellAt(grid.target, 2, 1).getAttribute("tabindex"),
    "0",
    "the walk is not blocked by the row that took no editor",
  );
  grid.unmount();
});

test("on the new-row draft Ctrl+ArrowUp jumps to the last stored row and Ctrl+ArrowDown does nothing", async () => {
  const grid = await renderGrid();
  button(grid.target, "Insert row").click();
  await settle(grid);
  const fresh = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(fresh, "the new row opens its editor");
  assert.equal(fresh.getAttribute("aria-label"), "Edit id", "on the first column the row can take");
  assert.equal(fresh.value, "", "a blank row starts blank");

  const down = fireKey(fresh, "ArrowDown", { ctrlKey: true });
  await settle(grid);
  assert.equal(down, false, "the key is taken");
  const stillNew = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(stillNew, "the pending row's editor is still open");
  assert.equal(stillNew.value, "", "there is no row below the pending one");
  assert.equal(dialog(grid.target), null);

  const up = fireKey(stillNew, "ArrowUp", { ctrlKey: true });
  await settle(grid);
  assert.equal(up, false, "the key is taken");
  const jumped = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(jumped, "the editor is still open after the jump");
  assert.equal(jumped.value, "2", "the jump lands on the last stored row");
  assert.equal(jumped.getAttribute("aria-label"), "Edit id", "the same column it was on");
  assert.equal(dialog(grid.target), null, "an untouched draft asks nothing");

  button(grid.target, "Insert row").click();
  await settle(grid);
  const typed = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(typed, "a fresh new row opens its editor");
  typed.value = "42";
  fire(typed, "input");
  await settle(grid);

  const asked = fireKey(typed, "ArrowUp", { ctrlKey: true });
  await settle(grid);
  assert.equal(asked, false, "the key is taken");
  assert.ok(dialog(grid.target), "the values that would be lost ask first");
  const confirm = grid.target.querySelector<HTMLButtonElement>(".dialog .btn-danger");
  assert.ok(confirm, "the dialog offers its own confirm");
  confirm.click();
  await settle(grid);
  const confirmed = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(confirmed, "the editor is open after confirming");
  assert.equal(confirmed.value, "2", "confirming discards the new row and lands on the last stored one");
  grid.unmount();
});

test("plain arrows stay with the input while Ctrl+arrows walk the editor across columns", async () => {
  const grid = await renderGrid();
  fire(cellAt(grid.target, 0, 1), "dblclick");
  await settle(grid);
  const editor = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(editor, "the cell editor opens");

  assert.equal(fireKey(editor, "ArrowDown"), true, "a plain ArrowDown is not taken: the caret goes to the end of the text");
  assert.equal(fireKey(editor, "ArrowUp"), true, "a plain ArrowUp is not taken: the caret goes to the start");
  assert.equal(fireKey(editor, "ArrowLeft"), true, "a plain ArrowLeft is not taken: the caret walks one character");

  const walked = fireKey(editor, "ArrowLeft", { ctrlKey: true });
  await settle(grid);
  assert.equal(walked, false, "Ctrl+ArrowLeft is taken: the editor walks instead of jumping a word");
  const atId = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(atId, "the editor did not close");
  assert.equal(atId.getAttribute("aria-label"), "Edit id", "the previous column of the same row");
  assert.equal(atId.value, "1", "the target column's value is what the editor shows");
  assert.equal(dialog(grid.target), null, "the same row asks nothing");
  grid.unmount();
});

test("Ctrl+arrows walk the editor within its row and stop at the first and last column", async () => {
  const grid = await renderGrid();
  fire(cellAt(grid.target, 0, 0), "dblclick");
  await settle(grid);
  const first = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(first, "the cell editor opens on the first column");
  assert.equal(first.getAttribute("aria-label"), "Edit id");

  const right = fireKey(first, "ArrowRight", { ctrlKey: true });
  await settle(grid);
  assert.equal(right, false, "Ctrl+ArrowRight is taken");
  const second = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(second, "the editor is still open after the walk");
  assert.equal(second.getAttribute("aria-label"), "Edit name", "the next column of the same row");
  assert.equal(second.value, "Ada", "on the value the row holds");
  assert.equal(dialog(grid.target), null, "walking the row never asks to discard");

  const atEnd = fireKey(second, "ArrowRight", { ctrlKey: true });
  await settle(grid);
  assert.equal(atEnd, false, "the last column still takes the key, so no word jump runs inside the editor");
  const stillLast = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(stillLast, "the draft never leaves the editor");
  assert.equal(stillLast.getAttribute("aria-label"), "Edit name", "nowhere to go forward");
  assert.equal(stillLast.value, "Ada");
  assert.equal(dialog(grid.target), null);

  const back = fireKey(stillLast, "ArrowLeft", { ctrlKey: true });
  await settle(grid);
  assert.equal(back, false, "Ctrl+ArrowLeft is taken walking back");
  const previous = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(previous, "the editor is still open walking back");
  assert.equal(previous.getAttribute("aria-label"), "Edit id", "the previous column of the same row");

  const atStart = fireKey(previous, "ArrowLeft", { ctrlKey: true });
  await settle(grid);
  assert.equal(atStart, false, "the first column takes the key too");
  const stillFirst = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(stillFirst, "the draft is still open at the first column");
  assert.equal(stillFirst.getAttribute("aria-label"), "Edit id", "nowhere to go back");
  assert.equal(stillFirst.value, "1");
  assert.equal(dialog(grid.target), null, "staying put asks nothing either");
  grid.unmount();
});

test("walking the editor's column keeps what is typed and never asks to discard it", async () => {
  const grid = await renderGrid();
  fire(cellAt(grid.target, 0, 1), "dblclick");
  await settle(grid);
  const editor = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(editor, "the cell editor opens");
  editor.value = "Ada L";
  fire(editor, "input");
  await settle(grid);

  const walked = fireKey(editor, "ArrowLeft", { ctrlKey: true });
  await settle(grid);
  assert.equal(walked, false, "the key is taken");
  assert.equal(dialog(grid.target), null, "the same row never asks to discard, even with changes pending");
  const atId = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(atId, "the editor moved within the row");
  assert.equal(atId.getAttribute("aria-label"), "Edit id");

  const back = fireKey(atId, "ArrowRight", { ctrlKey: true });
  await settle(grid);
  assert.equal(back, false, "the walk back is taken too");
  const restored = grid.target.querySelector<HTMLInputElement>(".cell-editor");
  assert.ok(restored, "the editor walked back");
  assert.equal(restored.getAttribute("aria-label"), "Edit name");
  assert.equal(restored.value, "Ada L", "the typed text survived the walk");
  assert.equal(dialog(grid.target), null);
  grid.unmount();
});

test("with the editor closed the arrows keep walking the focus and never open one by themselves", async () => {
  const grid = await renderGrid();
  const plain = fireKey(cellAt(grid.target, 0, 0), "ArrowDown");
  await settle(grid);
  assert.equal(plain, false, "the grid still takes the arrows");
  assert.equal(cellAt(grid.target, 1, 0).getAttribute("tabindex"), "0", "the KES-66 walk is intact");

  const controlled = fireKey(cellAt(grid.target, 1, 0), "ArrowUp", { ctrlKey: true });
  await settle(grid);
  assert.equal(controlled, false, "a Ctrl+arrow is taken the same way when no editor is open");
  assert.equal(cellAt(grid.target, 0, 0).getAttribute("tabindex"), "0", "the focus walked back");
  assert.equal(grid.target.querySelector(".cell-editor"), null, "no editor opened by itself");
  assert.equal(dialog(grid.target), null);

  const sideways = fireKey(cellAt(grid.target, 0, 0), "ArrowRight", { ctrlKey: true });
  await settle(grid);
  assert.equal(sideways, false, "a horizontal Ctrl+arrow is taken the same way with no editor open");
  assert.equal(cellAt(grid.target, 0, 1).getAttribute("tabindex"), "0", "the focus walked one column, as the plain arrow does");
  assert.equal(grid.target.querySelector(".cell-editor"), null, "the walk opens no editor by itself");
  assert.equal(dialog(grid.target), null);
  grid.unmount();
});

function headerCells(target: HTMLElement): HTMLElement[] {
  return [...target.querySelectorAll<HTMLElement>(".grid-header .header-cell")];
}

test("a column header carries only its name, the PK mark and the sort glyph", async () => {
  const grid = await renderGrid();
  const headers = headerCells(grid.target);
  assert.equal(headers.length, 2, "one header cell per column");

  for (const header of headers) {
    assert.equal(
      header.querySelector(".type-glyph") !== null,
      false,
      "no type prefix in the header",
    );
    assert.ok(header.querySelector(".column-name"), "the column name is what remains");
    assert.ok(header.querySelector(".sort-glyph"), "the sort glyph stays");
  }

  assert.ok(headers[0]?.querySelector(".pk-glyph"), "the primary key keeps its PK badge");
  assert.equal(headers[1]?.querySelector(".pk-glyph") !== null, false, "a non-key column has no PK badge");
  grid.unmount();
});

test("the editing help phrase is not rendered", async () => {
  const grid = await renderGrid();
  assert.equal(grid.target.querySelector(".grid-hint") !== null, false, "the help element is gone");
  assert.equal(
    grid.text().includes("Double-click or press Enter on a cell to edit it"),
    false,
    "the help sentence is gone too",
  );
  grid.unmount();
});

function selectAllBox(target: HTMLElement): HTMLInputElement {
  const box = target.querySelector<HTMLInputElement>(".grid-header .header-number .row-check");
  assert.ok(box, "the header renders the select-all checkbox");
  return box;
}

test("the select-all checkbox selects every loaded row and a row checkbox deselects one", async () => {
  const grid = await renderGrid();
  const selectAll = selectAllBox(grid.target);
  assert.equal(selectAll.disabled, false, "select-all is enabled while rows are loaded");

  selectAll.checked = true;
  fire(selectAll, "change");
  await settle(grid);
  assert.equal(
    grid.target.querySelectorAll(".grid-row--selected").length,
    2,
    "every loaded row is selected",
  );
  assert.equal(
    rowChecks(grid.target).every((box) => box.checked),
    true,
    "each row checkbox reflects the selection",
  );

  const first = rowChecks(grid.target)[0];
  assert.ok(first, "the first row still has its checkbox");
  first.checked = false;
  fire(first, "change");
  await settle(grid);
  assert.equal(
    grid.target.querySelectorAll(".grid-row--selected").length,
    1,
    "the row checkbox deselects just its row",
  );
  assert.equal(first.checked, false, "the row checkbox shows the deselected state");
  assert.equal(selectAllBox(grid.target).checked, false, "select-all stops claiming every row");
  grid.unmount();
});

test("with no rows loaded the select-all checkbox is rendered disabled", async () => {
  const grid = await renderGrid(() => null, {
    columns: ["id", "name"],
    rows: [],
    totalRows: 0,
    offset: 0,
    limit: 500,
  });
  const selectAll = selectAllBox(grid.target);
  assert.equal(selectAll.disabled, true, "select-all is disabled when there is nothing to select");
  assert.equal(rowChecks(grid.target).length, 0, "no row checkboxes to render");
  grid.unmount();
});
