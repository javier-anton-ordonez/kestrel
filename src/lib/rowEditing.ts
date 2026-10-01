// Row-editing state — pure, so it can be unit tested without a webview.
//
// `DataGrid.svelte` owns the DOM (which cell shows the input, which checkbox is
// ticked); everything that decides *what an edit is* lives here:
//
// - `EditState` is the cycle of one cell: which cell holds the draft, what the
//   draft says, and whether a write is in flight. Opening, typing, saving and
//   cancelling are transitions on it, not imperative calls in a template.
// - Row selection is its own state, because "delete 3 rows" is a request about a
//   set of rows and the header checkbox has to be able to describe that set
//   (all loaded, some, none).
// - `buildInsertRequest` / `buildUpdateRequest` / `buildDeleteRequest` translate
//   the state into exactly the payloads the backend takes.
//
// Three rules hold the module together:
//
// - A **value travels as the grid reports it**. `cellEditValue` repeats the cell's
//   tag, so an `i64` above 2^53 and a `NaN` reach Rust intact, and typed text
//   travels as text. Which engine type a value becomes is decided by the column's
//   declared type in Rust (`db/write.rs`), not here: the frontend repeats what it
//   was given and nothing else, so the parse rule has one home.
// - **An unchanged cell is not sent**. An empty editor leaves the column out of
//   the request, which means "keep the engine's DEFAULT" for a new row and "do
//   not touch it" for an existing one, and a draft equal to the text the cell
//   opened with is not a write at all: the engine would run its triggers and
//   bump a `rowversion` to store what it already held. This is also why no NULL
//   can be written from the grid: a NULL cell opens as an empty box whose
//   placeholder says `NULL`, and saving it empty leaves the value alone.
// - **A view is read-only**. `isWritable` is false for a view, and the backend
//   refuses the same writes, so hiding the controls is a convenience and not the
//   guarantee.
//
// The write itself is pessimistic: after a successful write the grid reloads the
// page it was showing rather than patching the row in place (`writeSucceeded`
// says so with its `reload` flag). A failed write keeps the draft, because the
// user's typing is still what they want to store.
import type { SchemaObject, TableCell } from "./types";

/** One value in the shape the backend takes (`db/write.rs`: `EditValue`). */
export type EditValue =
  | { type: "null" }
  | { type: "integer"; value: string }
  | { type: "real"; value: string }
  | { type: "text"; value: string }
  | { type: "blob"; value: { byteLength: number } };

export type EditValues = Record<string, EditValue>;

/** A cell being written, by page row index (not by the absolute row number). */
export interface EditTarget {
  rowIndex: number;
  columnIndex: number;
}

/** The cell holding a draft, what the draft says, and the write's own state. */
export interface EditState {
  target: EditTarget | null;
  /** What the user has typed; the editor's own text, not the cell's. */
  draft: string;
  /**
   * The draft as the editor opened it — the cell's own text. A NULL opens as
   * `""` like the draft does, because a NULL and an untouched empty editor are
   * the same "leave this column alone".
   */
  original: string;
  saving: boolean;
  error: string | null;
}

/** A new row the user is filling in, before it exists in the table. */
export interface NewRowState {
  /** The values typed so far, by column name. */
  values: EditValues;
  /** The column the editor is on; Enter walks the columns holding a value. */
  columnIndex: number;
  /**
   * The connection and table the row was started for. Its values are column
   * names and its insert names a table, so the page it was typed on does not
   * matter — but another table's columns are not its columns.
   */
  key: string;
}

export interface RowEditingState {
  edit: EditState;
  newRow: NewRowState | null;
  /** Page row indices the user ticked, ascending. */
  selected: number[];
  /** A write is in flight; the controls that would race it are disabled. */
  busy: boolean;
}

export function createEditState(): EditState {
  return { target: null, draft: "", original: "", saving: false, error: null };
}

export function createRowEditingState(): RowEditingState {
  return { edit: createEditState(), newRow: null, selected: [], busy: false };
}

/**
 * Whether a write is offered at all. A view has no UPDATE/DELETE to perform, and
 * the backend refuses the request anyway, so the controls are simply absent.
 */
export function isWritable(object: Pick<SchemaObject, "kind">): boolean {
  return object.kind !== "view";
}

/** The text a cell shows, and the text its editor opens with. */
export function cellText(cell: TableCell | undefined): string {
  if (cell === undefined) return "";
  switch (cell.type) {
    case "null":
      return "NULL";
    case "integer":
    case "real":
      // The exact decimal string, never a re-parsed double: a large i64 keeps
      // every digit and a non-finite real stays visible.
      return cell.value;
    case "text":
      return cell.value;
    case "blob":
      return `<blob: ${cell.value.byteLength} bytes>`;
  }
}

/**
 * The placeholder of an editor: a NULL cell opens empty, and says so, so an
 * untouched NULL is not mistaken for an empty string about to be stored.
 */
export function editorPlaceholder(cell: TableCell | undefined): string {
  return cell?.type === "null" ? "NULL" : "";
}

/**
 * The wire value of a cell, or `null` when the cell must not be sent.
 *
 * A binary cell has no text to write back (the grid only ever reported its
 * length), so it is not sent rather than sent as its own description.
 */
export function cellEditValue(cell: TableCell | undefined): EditValue | null {
  if (cell === undefined || cell.type === "blob") return null;
  return cell;
}

/** Typed text is a value of the column's own type, decided by the backend. */
export function textEditValue(text: string): EditValue {
  return { type: "text", value: text };
}

/**
 * The anchor of one row: the values that identify it, by column name.
 *
 * The key is the primary key, or every column when the table has none — which is
 * the same rule the backend applies, so the request and the `WHERE` it builds
 * cannot disagree. `null` when the row holds a cell that cannot be sent, because
 * such a row cannot be named and the write would be refused anyway.
 */
export function anchorFor(
  object: Pick<SchemaObject, "columns" | "primaryKey">,
  cells: TableCell[],
): EditValues | null {
  const names =
    object.primaryKey.length > 0
      ? object.primaryKey
      : object.columns.map((column) => column.name);
  const anchor: EditValues = {};
  for (const name of names) {
    const index = object.columns.findIndex((column) => column.name === name);
    if (index < 0) return null;
    const value = cellEditValue(cells[index]);
    if (value === null) return null;
    anchor[name] = value;
  }
  return anchor;
}

/**
 * Whether a cell can be written back. A binary cell cannot: the grid only ever
 * reported its length, so there is no value to send. It stays readable.
 */
export function isEditableCell(cell: TableCell | undefined): boolean {
  return cell !== undefined && cell.type !== "blob";
}

/** Whether the editor may open on a cell of this row. */
export function canEditCell(
  object: Pick<SchemaObject, "kind">,
  cells: TableCell[],
  columnIndex: number,
): boolean {
  return isWritable(object) && isEditableCell(cells[columnIndex]);
}

/** Open the editor on one cell of an existing row. */
export function openCell(
  state: RowEditingState,
  target: EditTarget,
  cell: TableCell | undefined,
): RowEditingState {
  // A pending new row is a different edit: opening a stored cell abandons the
  // half-typed row rather than merging the two.
  //
  // NULL opens empty: sending the literal text "NULL" would store a string.
  const opened = cell?.type === "null" ? "" : cellText(cell);
  return {
    ...state,
    newRow: null,
    edit: {
      target,
      draft: opened,
      original: opened,
      saving: false,
      error: null,
    },
  };
}

/** Record a keystroke in the open editor. */
export function withEditText(state: RowEditingState, draft: string): RowEditingState {
  return { ...state, edit: { ...state.edit, draft } };
}

/** Close the editor, keeping the rows and the selection as they were. */
export function cancelEdit(state: RowEditingState): RowEditingState {
  return { ...state, edit: createEditState() };
}

/** Mark a write as in flight and drop the previous failure. */
export function writeStarted(state: RowEditingState): RowEditingState {
  return {
    ...state,
    busy: true,
    edit: { ...state.edit, saving: true, error: null },
  };
}

/**
 * A write that is no longer in flight, with no verdict on the data: the grid is
 * writable again and the draft survives, because the user typed it and may still
 * want it. Every path that started a write comes back through here or through
 * `writeSucceeded`, or the controls stay disabled with nothing left running.
 */
export function writeSettled(state: RowEditingState): RowEditingState {
  return { ...state, busy: false, edit: { ...state.edit, saving: false } };
}

/**
 * A write the engine refused, on top of `writeSettled`: the request reached the
 * engine and came back with a reason, and the engine's own message is what is
 * shown, verbatim.
 */
export function writeFailed(state: RowEditingState, message: string): RowEditingState {
  const settled = writeSettled(state);
  return { ...settled, edit: { ...settled.edit, error: message } };
}

/**
 * A write that never reached the engine: the request could not be built, so
 * nothing was sent and nothing changed. The draft stays for the same reason it
 * survives a rejected write — the user typed it and may still want it — and the
 * message has to say that nothing was written, because nothing was attempted.
 *
 * `busy` is deliberately left alone: nothing was started, so there is no
 * in-flight write to end. `writeSettled` is the transition that ends one.
 */
export function writeNotSent(state: RowEditingState, message: string): RowEditingState {
  return { ...state, edit: { ...state.edit, error: message } };
}

/**
 * Whether the delete confirmation may be opened. A confirmation promises a row
 * count, so a dialog with nothing named would ask "Delete 0 rows?" and its
 * confirm button would do nothing at all.
 */
export function askDeleteAllowed(rowCount: number): boolean {
  return rowCount > 0;
}

/**
 * Whether an open editor holds a change worth sending.
 *
 * Two drafts are not a change. An emptied editor is "leave this column alone"
 * rather than "store an empty string", and a draft equal to the text the cell
 * opened with is a value the row already holds — an `UPDATE` for it would fire
 * triggers and bump a `rowversion` or a timestamp without changing anything. In
 * both cases the cell visibly keeps its stored value and the editor closes, so
 * there is no refusal to report.
 *
 * The comparison is textual because that is all the frontend knows: a draft
 * spelling a number differently ("1.50" for 1.5) is a change here, and only the
 * backend's parse knows it is not.
 */
export function hasPendingChange(state: RowEditingState): boolean {
  const { draft, original } = state.edit;
  return draft !== "" && draft !== original;
}

/**
 * A write that landed. The editor closes and the selection is dropped: both
 * describe rows the reloaded page is about to replace, and a selected row that no
 * longer exists would be a delete request for a row the user cannot see.
 *
 * `reload` is set so the caller re-reads the page instead of patching the row in
 * place — the engine may have applied a default, a trigger or a cascade that the
 * grid cannot know about.
 *
 * `wrote` is which row the write was about, and only an insert consumes the
 * pending new row: those values are now the row they became. An update or a
 * delete touched stored rows the pending row never named, so it goes on being
 * filled — and the reload `reload` asks for keeps it, being the same table it was
 * started for.
 */
export function writeSucceeded(
  state: RowEditingState,
  wrote: "insert" | "stored-row",
): { state: RowEditingState; reload: true } {
  return {
    state: {
      ...state,
      busy: false,
      selected: [],
      edit: createEditState(),
      newRow: wrote === "insert" ? null : state.newRow,
    },
    reload: true,
  };
}

/**
 * The page in front of the user changed: the engine served one, or the grid moved
 * to another table and is waiting for its first.
 *
 * A stored cell's editor and a ticked row name rows by their index on the page
 * in front of the user, so both are dropped. A pending new row is not one of
 * them: its values are column names and its insert names a table, so no page read
 * can invalidate it — a re-sort, a filter, a page-size change or a plain refresh
 * leaves it exactly as sendable as it was, caret included. Only a change of
 * connection or table does, and there its column names are a different table's
 * column names — which is why the caller also runs this at the switch, whose page
 * may never arrive.
 */
export function pageServed(state: RowEditingState, servedKey: string): RowEditingState {
  const newRow = state.newRow;
  return {
    ...state,
    edit: createEditState(),
    selected: [],
    newRow: newRow !== null && newRow.key === servedKey ? newRow : null,
  };
}

/** Whether a cell currently holds the editor. */
export function isEditing(state: RowEditingState, target: EditTarget): boolean {
  const open = state.edit.target;
  return (
    open !== null && open.rowIndex === target.rowIndex && open.columnIndex === target.columnIndex
  );
}

/**
 * The update request for the open editor, or `null` when there is nothing to
 * send: no editor on this row, a draft that is empty or exactly what the cell
 * holds (both mean "leave this column alone" rather than "store an empty
 * string"), a row whose anchor cannot be named, or a column that is no longer at
 * the editor's index. `unnamedRowMessage` is what the caller shows for the last
 * two, and the first two close the editor without a word.
 */
export function buildUpdateRequest(
  state: RowEditingState,
  object: Pick<SchemaObject, "name" | "columns" | "primaryKey">,
  cells: TableCell[],
  rowIndex: number,
): { table: string; values: EditValues; anchor: EditValues } | null {
  const edit = state.edit;
  if (edit.target === null || edit.target.rowIndex !== rowIndex) return null;
  if (!hasPendingChange(state)) return null;
  const column = object.columns[edit.target.columnIndex];
  if (column === undefined) return null;
  const anchor = anchorFor(object, cells);
  if (anchor === null) return null;
  return {
    table: object.name,
    values: { [column.name]: textEditValue(edit.draft) },
    anchor,
  };
}

/**
 * Open a new row, focused on its first column.
 *
 * A row already pending is left exactly as it is. Restarting it would throw away
 * what the user has typed and nothing in the grid would say so, so the control
 * that opens a new row is not allowed to be destructive: the pending row is
 * already on screen waiting to be filled or confirmed, and the caller can bring
 * the caret back to it instead.
 *
 * `key` is the connection and table the row is being typed for, which is what
 * decides whether it survives the page reads `pageServed` lets through.
 */
export function startNewRow(state: RowEditingState, key: string): RowEditingState {
  if (state.newRow !== null) return state;
  return {
    ...state,
    edit: createEditState(),
    newRow: { values: {}, columnIndex: 0, key },
  };
}

/** Cancel the pending new row, discarding what was typed into it. */
export function cancelNewRow(state: RowEditingState): RowEditingState {
  return { ...state, newRow: null };
}

/** Record a keystroke in the pending new row's current column. */
export function withNewRowText(
  state: RowEditingState,
  object: Pick<SchemaObject, "columns">,
  text: string,
): RowEditingState {
  const newRow = state.newRow;
  if (newRow === null) return state;
  const column = object.columns[newRow.columnIndex];
  if (column === undefined) return state;
  const values = { ...newRow.values };
  if (text === "") {
    delete values[column.name];
  } else {
    values[column.name] = textEditValue(text);
  }
  return { ...state, newRow: { ...newRow, values } };
}

/**
 * The text one column of a pending new row shows: what was typed, or empty. An
 * emptied cell leaves the value out of the request, so it reads back as empty
 * rather than as the placeholder.
 */
export function newRowText(
  state: RowEditingState,
  object: Pick<SchemaObject, "columns">,
  columnIndex: number,
): string {
  const column = object.columns[columnIndex];
  if (column === undefined) return "";
  const value = state.newRow?.values[column.name];
  return value !== undefined && value.type === "text" ? value.value : "";
}

/**
 * The columns of a pending new row that hold a value, in table order — the
 * columns Enter walks through.
 */
export function filledColumnIndexes(
  state: RowEditingState,
  object: Pick<SchemaObject, "columns">,
): number[] {
  const newRow = state.newRow;
  if (newRow === null) return [];
  return object.columns
    .map((column, index) => (newRow.values[column.name] !== undefined ? index : -1))
    .filter((index) => index >= 0);
}

/**
 * Where Enter goes in a pending new row: the next column *after* the current one
 * that holds a value, or `null` when there is none — which is the signal to
 * insert. Empty columns in between are skipped, so Enter does not walk the
 * blank tail of a wide table, and it never walks backwards.
 */
export function nextFilledColumn(
  state: RowEditingState,
  object: Pick<SchemaObject, "columns">,
): number | null {
  const current = state.newRow?.columnIndex ?? 0;
  return filledColumnIndexes(state, object).find((index) => index > current) ?? null;
}

/**
 * The insert request for the pending new row, or `null` when every cell is
 * empty: an all-empty row is not a row, and sending it would insert a row of
 * defaults the user never asked for.
 */
export function buildInsertRequest(
  state: RowEditingState,
  object: Pick<SchemaObject, "name">,
): { table: string; values: EditValues } | null {
  const newRow = state.newRow;
  if (newRow === null) return null;
  if (Object.keys(newRow.values).length === 0) return null;
  return { table: object.name, values: { ...newRow.values } };
}

/** Whether the header checkbox offers "select every loaded row". */
export function canSelectAll(rowCount: number): boolean {
  return rowCount > 0;
}

/** Tick or untick one row, keeping the selection sorted and unique. */
export function toggleRow(state: RowEditingState, rowIndex: number): RowEditingState {
  const selected = state.selected.includes(rowIndex)
    ? state.selected.filter((index) => index !== rowIndex)
    : [...state.selected, rowIndex].sort((a, b) => a - b);
  return { ...state, selected };
}

/**
 * Select every loaded row, or clear the selection when it already is all of
 * them. One control, one meaning: clicking it twice returns to where it started
 * instead of stranding the user with 500 ticked rows.
 */
export function toggleSelectAll(state: RowEditingState, rowCount: number): RowEditingState {
  if (state.selected.length === rowCount) return { ...state, selected: [] };
  return { ...state, selected: Array.from({ length: rowCount }, (_, index) => index) };
}

/** Whether every loaded row is ticked; `null` when there are none. */
export function allSelected(state: RowEditingState, rowCount: number): boolean | null {
  if (rowCount === 0) return null;
  return state.selected.length === rowCount;
}

export function isSelected(state: RowEditingState, rowIndex: number): boolean {
  return state.selected.includes(rowIndex);
}

/** Drop the selection: a reloaded page is a new set of rows. */
export function clearSelection(state: RowEditingState): RowEditingState {
  return { ...state, selected: [] };
}

/**
 * The delete request for the ticked rows, or `null` when none is ticked.
 *
 * The rows are addressed by the same anchor rule as an update, one entry per
 * row, so a row that no longer exists contributes nothing to the delete instead
 * of widening it. A row whose anchor cannot be built stops the whole request
 * rather than being skipped: silently deleting fewer rows than the dialog
 * confirmed is the one outcome a confirmation must never produce.
 */
export function buildDeleteRequest(
  state: RowEditingState,
  object: Pick<SchemaObject, "name" | "columns" | "primaryKey">,
  rows: TableCell[][],
): { table: string; anchors: EditValues[] } | null {
  if (state.selected.length === 0) return null;
  const anchors: EditValues[] = [];
  for (const rowIndex of state.selected) {
    const cells = rows[rowIndex];
    if (cells === undefined) return null;
    const anchor = anchorFor(object, cells);
    if (anchor === null) return null;
    anchors.push(anchor);
  }
  return { table: object.name, anchors };
}

/**
 * What a write that could not even be built has to say.
 *
 * Nothing was sent and nothing changed, so the message says both: a confirmed
 * delete that ends in silence, or a draft that vanishes, leaves the user
 * deciding whether their rows are gone. The cause is a row the anchor cannot
 * name — a binary column the grid only reports the length of. The delete path
 * can also be refused because the loaded page no longer holds a ticked row, but
 * the update path is anchored to the row the editor is open on, so its only
 * other cause is a column index that went stale while the editor was open.
 */
export function unnamedRowMessage(action: "delete" | "update"): string {
  return action === "delete"
    ? "Nothing was deleted. A selected row cannot be named: binary column, or no longer on this page."
    : "Nothing was saved. The row or the column cannot be named: a binary cell, or the table changed while it was open.";
}

/**
 * What the delete confirmation says. The count is the number of rows actually
 * named, which is what the dialog promises and what the request will address.
 */
export function deleteConfirmation(rowCount: number): {
  title: string;
  body: string;
  confirmLabel: string;
} {
  const rows = rowCount === 1 ? "row" : "rows";
  return {
    title: "Delete rows",
    body:
      rowCount === 1
        ? "Delete 1 row? This cannot be undone."
        : `Delete ${rowCount} ${rows}? This cannot be undone.`,
    confirmLabel: rowCount === 1 ? "Delete row" : `Delete ${rowCount} ${rows}`,
  };
}
