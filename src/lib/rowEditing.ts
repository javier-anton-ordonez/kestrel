// Row editing — the row draft the keyboard fills, pure, so it can be unit tested
// without a webview.
//
// `DataGrid.svelte` owns the DOM (which row shows the editor, where the caret is);
// everything that decides *what a write is* lives here:
//
// - `RowDraft` is **one row being filled in**, whether it exists yet or not: a
//   single editor walks its columns (Tab forwards, Shift+Tab back, or
//   Ctrl+ArrowLeft / Ctrl+ArrowRight through the same `nextDraftColumn`, and the
//   walk stops at the last editable column because there is no next row) and one
//   row up or down (Ctrl+ArrowUp / Ctrl+ArrowDown, `draftRowJump`, which stops at
//   the edge of the page), and what the user typed accumulates in the draft keyed
//   by column name. Enter sends the whole row as one write and Esc throws it
//   away — in an insert and in an edit alike, because it is the same draft.
//   Opening, typing, walking, sending and cancelling are transitions on it, not
//   imperative calls in a template.
// - `RowEditingState` is what the grid is doing: the draft it holds, the rows it
//   holds selected, the message it owes the user, and whether a write is in
//   flight.
// - `buildInsertRequest` / `buildUpdateRequest` / `buildDeleteRequest` translate
//   that into exactly the payloads the backend takes.
//
// Rules that hold the module together:
//
// - **A value travels as the grid reports it.** `cellEditValue` repeats the cell's
//   tag, so an `i64` above 2^53 and a `NaN` reach Rust intact, and typed text
//   travels as text. Which engine type a value becomes is decided by the column's
//   declared type in Rust (`db/write.rs`), not here: the frontend repeats what it
//   was given and nothing else, so the parse rule has one home.
// - **A draft is keyed by column name, never by index.** An index belongs to a page
//   that a reload, a re-sort, a filter or a page-size change replaces; a column
//   name belongs to the table. That is why a draft survives all of them, and why
//   the pending row it accumulates is still sendable afterwards.
// - **An untouched column is not sent.** An emptied cell means "leave alone", and a
//   draft equal to the text the cell opened with is a value the row already holds
//   — an `UPDATE` for it would fire triggers and bump a `rowversion` to store what
//   it already had. An explicit NULL (`withDraftNull`) is the one value a cell can
//   take without typing text, and it follows the same rule: a NULL on a column that
//   already holds one changes nothing. The rule has this one home.
// - **A write is anchored to the row the user was looking at.** The anchor is
//   captured from the row's own cells when the draft opens, and `draftIsAt` then
//   recognises that same row by comparing anchors rather than by index — so a
//   reload that moves the row moves where it is *shown*, never where it is
//   *written*. An update's anchor also carries the previous value of every
//   column it writes (compare-and-set, ADR-012 §3): the backend turns the extra
//   entries into `WHERE` predicates, so a row another session changed between
//   read and write matches nothing instead of being overwritten in silence. A row
//   the anchor cannot name opens no editor at all: there would be no write to
//   send, and an editor that refuses everything typed into it is a trap. The rule
//   that skips a column the write cannot take reaches the row too.
// - **A view is read-only**. `isWritable` is false for a view, and the backend
//   refuses the same writes, so hiding the controls is a convenience and not the
//   guarantee.
//
// The write itself is pessimistic: after a successful write the grid reloads the
// page it was showing rather than patching the row in place (`writeSucceeded`
// says so with its `reload` flag). A failed write keeps the draft, because the
// user's typing is still what they want to store.
import type { CellPosition } from "./gridFocus";
import type { SchemaColumn, SchemaObject, TableCell } from "./types";

/** One value in the shape the backend takes (`db/write.rs`: `EditValue`). */
export type EditValue =
  | { type: "null" }
  | { type: "integer"; value: string }
  | { type: "real"; value: string }
  | { type: "text"; value: string }
  | { type: "blob"; value: { byteLength: number } };

export type EditValues = Record<string, EditValue>;

/** What the user typed, by column name. A column absent from it holds nothing. */
type DraftValues = Record<string, string | null>;

/**
 * The cells a draft opened on, by column name. Empty for a row that does not exist
 * yet, which is why "what the row holds" is a question the draft can answer on its
 * own — it never has to go back to the page it was opened on.
 */
type DraftOriginals = Record<string, TableCell>;

/** Which row the draft is about: one that exists, or one that does not yet. */
type DraftKind = "new" | "stored";

/** Which way the walk goes: Tab, or Shift+Tab. */
export type DraftStep = "next" | "previous";

/** What a row being filled in holds, whether it exists yet or not. */
interface DraftFill {
  /** What the user typed, by column name. */
  values: DraftValues;
  /** The cells the row held when the draft opened, by column name. */
  originals: DraftOriginals;
  /** The column the one editor is on. */
  columnIndex: number;
  /**
   * The connection and table the draft belongs to. Its values are column names and
   * its insert names a table, so the page it was typed on does not matter — but
   * another table's columns are not its columns, which is what `key` decides.
   */
  key: string;
}

/**
 * One row being filled in, with a single editor that walks its columns. The two
 * kinds differ in what a write can be anchored to, so they are two types and not one
 * field: a stored draft always names the row it was opened on, because
 * `openDraft` refuses a row whose key holds something the grid cannot send — there
 * would be no write to make, and an editor there would only collect typing that
 * cannot be stored.
 */
type RowDraft = NewRowDraft | StoredRowDraft;

/** A row that does not exist yet: nothing to anchor to, and nothing to write back. */
interface NewRowDraft extends DraftFill {
  kind: "new";
  anchor: null;
}

/** A row that existed when the draft opened: the write names it by these values. */
interface StoredRowDraft extends DraftFill {
  kind: "stored";
  /** The values that named the row, captured from its own cells as it opened. */
  anchor: EditValues;
}

/** What the grid is doing with the row it is editing. */
export interface RowEditingState {
  draft: RowDraft | null;
  /** Page row indices the user ticked, ascending. */
  selected: number[];
  /** A write is in flight; the controls that would race it are disabled. */
  busy: boolean;
  /** What a write the user is waiting on has to say. */
  error: string | null;
}

/** The row a draft is opened on, and where its editor starts. */
interface DraftTarget {
  kind: DraftKind;
  /** The connection and table the draft belongs to. */
  key: string;
  object: Pick<SchemaObject, "kind" | "columns" | "primaryKey">;
  /** The row's cells, in table column order. Empty for a row that does not exist yet. */
  cells: TableCell[];
  /** The column the editor opens on. */
  columnIndex: number;
}

export function createRowEditingState(): RowEditingState {
  return { draft: null, selected: [], busy: false, error: null };
}

/**
 * Whether a write is offered at all. A view has no UPDATE/DELETE to perform, and
 * the backend refuses the request anyway, so the controls are simply absent.
 */
export function isWritable(object: Pick<SchemaObject, "kind">): boolean {
  return object.kind !== "view";
}

/**
 * The text a cell shows: the wire value's own text, never a re-parsed number, so a
 * large i64 keeps every digit and a non-finite real stays visible.
 */
export function cellText(cell: TableCell | undefined): string {
  if (cell === undefined) return "";
  switch (cell.type) {
    case "null":
      return "NULL";
    case "integer":
    case "real":
      return cell.value;
    case "text":
      return cell.value;
    case "blob":
      return `<blob: ${cell.value.byteLength} bytes>`;
  }
}

/**
 * The text an editor for a cell opens with. A NULL opens empty rather than as the
 * literal text `NULL`, which would store the string: an untouched NULL and an
 * untouched empty editor are the same "leave this column alone".
 */
export function editorText(cell: TableCell | undefined): string {
  return cell?.type === "null" ? "" : cellText(cell);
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
export function cellEditValue(cell: TableCell | undefined, column?: Pick<SchemaColumn, "dataType" | "binary">): EditValue | null {
  if (cell === undefined || cell.type === "blob") return null;
  if (column !== undefined && column.binary) return null;
  return cell;
}

/** Typed text is a value of the column's own type, decided by the backend. */
function textEditValue(text: string): EditValue {
  return { type: "text", value: text };
}

/**
 * Whether two sets of wire values name the same thing, compared exactly: the tag
 * is part of the value, so the integer `1` and the text `'1'` are not the same row.
 */
export function sameValues(left: EditValues, right: EditValues): boolean {
  const names = Object.keys(left);
  if (names.length !== Object.keys(right).length) return false;
  return names.every((name) => sameValue(left[name], right[name]));
}

function sameValue(left: EditValue | undefined, right: EditValue | undefined): boolean {
  if (left === undefined || right === undefined || left.type !== right.type) return false;
  switch (left.type) {
    case "null":
      return true;
    case "blob":
      return right.type === "blob" && left.value.byteLength === right.value.byteLength;
    case "integer":
      return right.type === "integer" && left.value === right.value;
    case "real":
      return right.type === "real" && left.value === right.value;
    case "text":
      return right.type === "text" && left.value === right.value;
  }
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
    const columnIndex = object.columns.findIndex((column) => column.name === name);
    if (columnIndex < 0) return null;
    const column = object.columns[columnIndex];
    const value = cellEditValue(cells[columnIndex], column);
    if (value === null) return null;
    anchor[name] = value;
  }
  return anchor;
}

/**
 * Whether a cell can be written back. A binary cell cannot: the grid only ever
 * reported its length, so there is no value to send. It stays readable.
 */
function isEditableCell(cell: TableCell | undefined, column?: Pick<SchemaColumn, "dataType" | "binary">): boolean {
  if (cell === undefined || cell.type === "blob") return false;
  if (column !== undefined && column.binary) return false;
  return true;
}

/** Whether the editor may open on a cell of this row. */
export function canEditCell(
  object: Pick<SchemaObject, "kind" | "columns">,
  cells: TableCell[],
  columnIndex: number,
): boolean {
  const column = object.columns?.[columnIndex];
  return isWritable(object) && isEditableCell(cells[columnIndex], column);
}

/**
 * Whether a row can be edited at all: a table that can be written, and a row a write
 * could name. A binary cell in its key leaves it with no anchor, so no UPDATE could
 * ever address it — an editor there could only collect typing that no write is able
 * to store.
 */
export function rowTakesEdits(
  object: Pick<SchemaObject, "kind" | "columns" | "primaryKey">,
  cells: TableCell[],
): boolean {
  return isWritable(object) && anchorFor(object, cells) !== null;
}

/**
 * Whether the editor may open on this cell of a row that already exists: the row has
 * to take edits at all, and this cell has to take what is typed into it.
 */
export function canOpenStoredDraft(
  object: Pick<SchemaObject, "kind" | "columns" | "primaryKey">,
  cells: TableCell[],
  columnIndex: number,
): boolean {
  const column = object.columns?.[columnIndex];
  return rowTakesEdits(object, cells) && isEditableCell(cells[columnIndex], column);
}

/**
 * Open a draft on one row, with its editor on `columnIndex`.
 *
 * The row's cells are copied into the draft as its originals, and its anchor is
 * captured from them, so from here on the draft describes that row and no page
 * read can change where the write goes.
 *
 * A view, a target that names no column, a stored row's binary cell and a stored row
 * with no name to be anchored to open nothing: an editor on a cell the write would
 * refuse is worse than no editor, and a row that cannot be named has no write at all.
 */
export function openDraft(state: RowEditingState, target: DraftTarget): RowEditingState {
  const { object, cells, columnIndex } = target;
  if (!isWritable(object)) return state;
  if (object.columns[columnIndex] === undefined) return state;
  const originals: DraftOriginals = {};
  object.columns.forEach((column, index) => {
    const cell = cells[index];
    if (cell !== undefined) originals[column.name] = cell;
  });
  const draft = target.kind === "new" ? newRowDraft(target, originals) : storedRowDraft(target, originals);
  return draft === null ? state : { ...state, error: null, draft };
}

function newRowDraft(target: DraftTarget, originals: DraftOriginals): NewRowDraft {
  return {
    kind: "new",
    values: {},
    originals,
    columnIndex: target.columnIndex,
    key: target.key,
    anchor: null,
  };
}

function storedRowDraft(target: DraftTarget, originals: DraftOriginals): StoredRowDraft | null {
  const { object, cells, columnIndex } = target;
  const anchor = anchorFor(object, cells);
  const column = object.columns?.[columnIndex];
  if (anchor === null || !isEditableCell(cells[columnIndex], column)) return null;
  return {
    kind: "stored",
    values: {},
    originals,
    columnIndex,
    key: target.key,
    anchor,
  };
}

/**
 * Whether the editor may sit on this column of a new row. The row has reported no
 * cell yet, so the column's own type is the only thing that can refuse the text —
 * and an opaque column refuses it, the same way the backend would.
 */
function newRowColumnTakesEdits(column: SchemaColumn | undefined): boolean {
  return column !== undefined && !column.binary;
}

/**
 * Open a new row, with the editor on its first walkable column — the same rule the
 * Tab walk applies, so an opaque column is never where a blank row starts. A table
 * whose every column is opaque opens nothing at all: there would be no column to
 * fill in.
 *
 * A new row already pending is left exactly as it is. Restarting it would throw away
 * what the user has typed and nothing in the grid would say so, so the control that
 * opens a new row is not allowed to be destructive: the pending row is already on
 * screen waiting to be filled or confirmed, and the caller can bring the caret back
 * to it instead.
 */
export function startNewRow(
  state: RowEditingState,
  key: string,
  object: Pick<SchemaObject, "kind" | "columns" | "primaryKey">,
): RowEditingState {
  if (state.draft !== null && state.draft.kind === "new") return state;
  const columnIndex = object.columns.findIndex((column) => newRowColumnTakesEdits(column));
  if (columnIndex < 0) return state;
  return openDraft(state, {
    kind: "new",
    key,
    object,
    cells: [],
    columnIndex,
  });
}

export function cancelDraft(state: RowEditingState): RowEditingState {
  return { ...state, draft: null };
}

/** Record a keystroke in the draft's current column. */
export function withDraftText(
  state: RowEditingState,
  object: Pick<SchemaObject, "columns">,
  text: string,
): RowEditingState {
  const draft = state.draft;
  if (draft === null) return state;
  const column = object.columns[draft.columnIndex];
  if (column === undefined) return state;
  const values = { ...draft.values };
  if (text === "") {
    delete values[column.name];
  } else {
    values[column.name] = text;
  }
  return { ...state, draft: { ...draft, values } };
}

/** Mark the draft's current column as an explicit NULL (distinct from untouched). */
export function withDraftNull(state: RowEditingState, object: Pick<SchemaObject, "columns">): RowEditingState {
  const draft = state.draft;
  const column = draft === null ? undefined : object.columns[draft.columnIndex];
  if (draft === null || column === undefined) return state;
  if (!isDraftColumnEditable(state, object, draft.columnIndex)) return state;
  const values = { ...draft.values };
  values[column.name] = null;
  return { ...state, draft: { ...draft, values } };
}

export function withDraftColumn(state: RowEditingState, columnIndex: number): RowEditingState {
  const draft = state.draft;
  if (draft === null) return state;
  return { ...state, draft: { ...draft, columnIndex } };
}

/**
 * Whether the editor may sit on this column of the draft row.
 *
 * A row that exists has said so itself: a binary cell cannot take what is typed
 * (the backend refuses it) and an editor there would be a trap. A row that does not
 * exist yet has reported no cell at all, so the column's own type is the only thing
 * that can refuse the text — and it does refuse an opaque column. A new row
 * therefore opens on its first walkable column and walks only those, and a table
 * with no walkable column opens no editor at all.
 */
export function isDraftColumnEditable(
  state: RowEditingState,
  object: Pick<SchemaObject, "columns">,
  columnIndex: number,
): boolean {
  const draft = state.draft;
  if (draft === null) return false;
  const column = object.columns[columnIndex];
  if (draft.kind === "new") return newRowColumnTakesEdits(column);
  if (column === undefined || column.binary) return false;
  return isEditableCell(draft.originals[column.name], column);
}

/** The columns the walk visits, in table order. */
export function walkableColumnIndexes(
  state: RowEditingState,
  object: Pick<SchemaObject, "columns">,
): number[] {
  if (state.draft === null) return [];
  const walkable: number[] = [];
  object.columns.forEach((_, index) => {
    if (isDraftColumnEditable(state, object, index)) walkable.push(index);
  });
  return walkable;
}

/**
 * Where the walk goes: the next editable column in that direction, or `null` when
 * there is none. There is no row below the draft row to carry on into, so the walk
 * ends at the last editable column instead of wrapping to the first.
 */
export function nextDraftColumn(
  state: RowEditingState,
  object: Pick<SchemaObject, "columns">,
  step: DraftStep,
): number | null {
  const from = state.draft?.columnIndex ?? -1;
  const walkable = walkableColumnIndexes(state, object);
  const backwards = walkable.slice().reverse();
  const next =
    step === "next"
      ? walkable.find((index) => index > from)
      : backwards.find((index) => index < from);
  return next ?? null;
}

/** Which way Ctrl+ArrowUp or Ctrl+ArrowDown moves the open editor between rows. */
export type RowJumpStep = "up" | "down";

/** Every move an open editor's arrow key can ask for: across rows or across columns. */
export type EditorArrowStep = RowJumpStep | DraftStep;

/**
 * The move an open editor's key asks for, or `null` for a key the editor does not
 * take. Ctrl+ArrowUp and Ctrl+ArrowDown move the editor one row up or down in the
 * same column; Ctrl+ArrowLeft and Ctrl+ArrowRight walk it one column back or forth
 * in the same row, the way Tab and Shift+Tab do — so the browser's word jump never
 * runs inside the editor. A plain arrow stays with the input (the caret to the start
 * or the end of the text, one character at a time). Shift is left out because it
 * extends a selection, and Alt because AltGr types — neither is a move of the editor.
 */
export function editorArrowStepFor(event: {
  key: string;
  altKey: boolean;
  ctrlKey: boolean;
  shiftKey: boolean;
}): EditorArrowStep | null {
  if (!event.ctrlKey || event.altKey || event.shiftKey) return null;
  switch (event.key) {
    case "ArrowUp":
      return "up";
    case "ArrowDown":
      return "down";
    case "ArrowLeft":
      return "previous";
    case "ArrowRight":
      return "next";
    default:
      return null;
  }
}

/**
 * The cell Ctrl+ArrowUp or Ctrl+ArrowDown takes an open editor to: the same column
 * one row up or down from the row the draft sits on.
 *
 * A new row sits past the last stored row, so a jump up lands on the last stored
 * row and a jump down has nowhere to go — and a stored row at the edge of the page
 * has the same nowhere in its own direction. `null` when there is no draft or no
 * row to land on: the caller leaves the editor exactly as it was.
 */
export function draftRowJump(
  state: RowEditingState,
  object: Pick<SchemaObject, "columns" | "primaryKey">,
  rows: TableCell[][],
  step: RowJumpStep,
): CellPosition | null {
  const draft = state.draft;
  if (draft === null) return null;
  const from = draftRowIndex(state, object, rows);
  const rowIndex = step === "up" ? from - 1 : from + 1;
  if (rowIndex < 0 || rowIndex >= rows.length) return null;
  return { rowIndex, columnIndex: draft.columnIndex };
}

/** What a column of the draft row shows: what was typed, else what the row holds. */
export function draftText(
  state: RowEditingState,
  object: Pick<SchemaObject, "columns">,
  columnIndex: number,
): string {
  const draft = state.draft;
  const column = object.columns[columnIndex];
  if (draft === null || column === undefined) return "";
  const typed = draft.values[column.name];
  if (typed === undefined) return editorText(draft.originals[column.name]);
  return typed === null ? "" : typed;
}

/**
 * The cell a draft column would show untouched. The draft row draws itself from
 * its own originals, so a NULL or a binary placeholder keeps the styling it has in
 * the grid without the row reaching back to the page it was opened on.
 */
export function draftOriginalCell(
  state: RowEditingState,
  object: Pick<SchemaObject, "columns">,
  columnIndex: number,
): TableCell | undefined {
  const draft = state.draft;
  const column = object.columns[columnIndex];
  if (draft === null || column === undefined) return undefined;
  return draft.originals[column.name];
}

/**
 * Whether the draft is about this row of the page: the same row by the values that
 * named it when the draft opened. It is what lets a draft recognise its row after a
 * reload moved it, and what keeps a write from being aimed at whatever happens to
 * sit at that index.
 */
export function draftIsAt(
  state: RowEditingState,
  object: Pick<SchemaObject, "columns" | "primaryKey">,
  cells: TableCell[] | undefined,
): boolean {
  const draft = state.draft;
  if (draft === null || draft.kind !== "stored" || cells === undefined) return false;
  const anchor = anchorFor(object, cells);
  return anchor !== null && sameValues(anchor, draft.anchor);
}

/**
 * Where the draft row sits in the body: over the row it is about, wherever a
 * reload, a re-sort or a filter left that row, and past the last row when the page
 * does not hold it at all.
 *
 * The row is looked for by its key rather than remembered where it was, because the
 * editor must not be drawn over whichever row took the old index: the write goes to
 * the anchored row, and an editor sitting on a different one would show the user
 * editing something the save would not touch.
 */
export function draftRowIndex(
  state: RowEditingState,
  object: Pick<SchemaObject, "columns" | "primaryKey">,
  rows: TableCell[][],
): number {
  if (state.draft === null) return -1;
  const at = rows.findIndex((cells) => draftIsAt(state, object, cells));
  return at < 0 ? rows.length : at;
}

/**
 * The columns the draft would send, or `null` when it sends nothing: every column
 * that was emptied back to nothing (leave it alone), every column whose text is what
 * the row already holds (an `UPDATE` for it would fire triggers and bump a
 * `rowversion` to store what it had), every column the table no longer has (a
 * schema change while the draft was open — there is nothing to name it with), and
 * an explicit NULL on a column that already holds one, which changes nothing.
 *
 * The comparison is textual because that is all the frontend knows: a draft spelling
 * a number differently ("1.50" for 1.5) is a change here, and only the backend's
 * parse knows it is not.
 */
export function draftValues(
  state: RowEditingState,
  object: Pick<SchemaObject, "columns">,
): EditValues | null {
  const draft = state.draft;
  if (draft === null) return null;
  const values: EditValues = {};
  for (const [name, typed] of Object.entries(draft.values)) {
    if (typed === undefined || !object.columns.some((column) => column.name === name)) continue;
    const original = draft.originals[name];
    if (typed === null) {
      if (original !== undefined && original.type === "null") continue;
      values[name] = { type: "null" };
      continue;
    }
    if (typed === "") continue;
    if (original !== undefined && editorText(original) === typed) continue;
    values[name] = textEditValue(typed);
  }
  return Object.keys(values).length > 0 ? values : null;
}

/**
 * Whether the draft holds something worth sending — and therefore whether throwing
 * it away is worth warning about.
 */
export function hasPendingChange(
  state: RowEditingState,
  object: Pick<SchemaObject, "columns">,
): boolean {
  return draftValues(state, object) !== null;
}

/**
 * The insert request for a pending new row, or `null` when there is nothing to
 * insert: an all-empty row is not a row, and sending it would insert a row of
 * defaults the user never asked for. A draft on a stored row never inserts.
 */
export function buildInsertRequest(
  state: RowEditingState,
  object: Pick<SchemaObject, "name" | "columns">,
): { table: string; values: EditValues } | null {
  if (state.draft?.kind !== "new") return null;
  const values = draftValues(state, object);
  if (values === null) return null;
  return { table: object.name, values };
}

/**
 * The update request for the draft: every changed column in one write, anchored to
 * the values that named the row when the draft opened **plus the previous value
 * of every column the write touches** — the compare-and-set of ADR-012 §3, which
 * the backend turns into extra `WHERE` predicates (`IS NULL` for a NULL), so a
 * row another session changed between read and write matches nothing instead of
 * being overwritten in silence. `null` only when there is nothing to send — a
 * stored draft always has the anchor its write is named by, or it is not a draft
 * (see `openDraft`).
 */
export function buildUpdateRequest(
  state: RowEditingState,
  object: Pick<SchemaObject, "name" | "columns">,
): { table: string; values: EditValues; anchor: EditValues } | null {
  const draft = state.draft;
  if (draft === null || draft.kind !== "stored") return null;
  const values = draftValues(state, object);
  if (values === null) return null;
  return { table: object.name, values, anchor: compareAndSetAnchor(draft, values) };
}

/**
 * The anchor an update travels with: the draft's own key, extended with the row's
 * previous value for every column being written. A column already in the anchor
 * (a written key column) is left as it is — its previous value *is* the anchor's
 * own — and a column whose previous cell cannot be sent (a binary cell) is left
 * out rather than anchoring the write on a value the engine would refuse.
 */
function compareAndSetAnchor(draft: StoredRowDraft, values: EditValues): EditValues {
  const anchor: EditValues = { ...draft.anchor };
  for (const name of Object.keys(values)) {
    if (name in anchor) continue;
    const previous = cellEditValue(draft.originals[name]);
    if (previous === null) continue;
    anchor[name] = previous;
  }
  return anchor;
}

/** What Enter on a draft does: the write it sends, or how it ends without one. */
type DraftConfirmation =
  | { write: "insert"; request: { table: string; values: EditValues } }
  | { write: "update"; request: { table: string; values: EditValues; anchor: EditValues } }
  /** Nothing to send, so the row is simply not there: the editor closes. */
  | { end: "closed" }
  /** Something to send that cannot be sent, with what the user has to be told. */
  | { end: "refused"; message: string };

/**
 * What Enter does from any column of the draft: the whole row, as one write.
 *
 * A draft with nothing to send closes instead — the user asked to be done with it
 * and there is no row to write.
 *
 * Text in a column the table no longer has is refused first, and refused whole: a
 * partial write would store the columns it can and drop the rest without saying so,
 * and a silent close would do the same with all of them. A stored draft has nothing
 * else it could fail on — it cannot exist without the anchor its write is named by,
 * which is why there is no refusal left for a row that cannot be named.
 */
export function confirmDraft(
  state: RowEditingState,
  object: Pick<SchemaObject, "name" | "columns" | "primaryKey">,
): DraftConfirmation | null {
  const draft = state.draft;
  if (draft === null) return null;
  const gone = unsendableColumns(state, object);
  if (gone.length > 0) {
    return {
      end: "refused",
      message: droppedColumnMessage(draft.kind === "new" ? "insert" : "update", gone),
    };
  }
  if (draft.kind === "new") {
    const request = buildInsertRequest(state, object);
    return request === null ? { end: "closed" } : { write: "insert", request };
  }
  const request = buildUpdateRequest(state, object);
  return request === null ? { end: "closed" } : { write: "update", request };
}

/**
 * The columns a draft holds text for that the table does not have — a schema change
 * while the draft was open. What is typed there has no name to be written under.
 */
export function unsendableColumns(
  state: RowEditingState,
  object: Pick<SchemaObject, "columns">,
): string[] {
  const draft = state.draft;
  if (draft === null) return [];
  return Object.keys(draft.values).filter(
    (name) => !object.columns.some((column) => column.name === name),
  );
}

function droppedColumnMessage(action: "insert" | "update", columns: string[]): string {
  const outcome = action === "insert" ? "Nothing was inserted" : "Nothing was saved";
  return `${outcome}: the table no longer has ${columns.join(", ")}. What is typed is still here.`;
}

/**
 * The page in front of the user changed: the engine served one, or the grid moved
 * to another table and is waiting for its first.
 *
 * A ticked row names a row by its index on the page in front of the user, so it is
 * dropped. A draft is not: its values are column names, its anchor was captured from
 * its own row's cells, and its insert names a table — so no page read can invalidate
 * it, and a re-sort, a filter, a page-size change or a plain refresh leaves it
 * exactly as sendable as it was, editor column included. Only a change of connection
 * or table does, and there its column names are a different table's column names.
 */
export function pageServed(state: RowEditingState, servedKey: string): RowEditingState {
  const draft = state.draft;
  return {
    ...state,
    selected: [],
    draft: draft !== null && draft.key === servedKey ? draft : null,
  };
}

/** Mark a write as in flight and drop the previous message. */
export function writeStarted(state: RowEditingState): RowEditingState {
  return { ...state, busy: true, error: null };
}

/**
 * A write that is no longer in flight, with no verdict on the data: the grid is
 * writable again and the draft survives, because the user typed it and may still
 * want it. Every path that started a write comes back through here or through
 * `writeSucceeded`, or the controls stay disabled with nothing left running.
 */
export function writeSettled(state: RowEditingState): RowEditingState {
  return { ...state, busy: false };
}

/**
 * A write the engine refused, on top of `writeSettled`: the request reached the
 * engine and came back with a reason, and the engine's own message is what is
 * shown, verbatim.
 */
export function writeFailed(state: RowEditingState, message: string): RowEditingState {
  return { ...writeSettled(state), error: message };
}

/**
 * A write that never reached the engine: the request could not be built, so nothing
 * was sent and nothing changed. The draft stays for the same reason it survives a
 * rejected write — the user typed it and may still want it — and the message has to
 * say that nothing was written, because nothing was attempted.
 *
 * `busy` is deliberately left alone: nothing was started, so there is no in-flight
 * write to end. `writeSettled` is the transition that ends one.
 */
export function writeNotSent(state: RowEditingState, message: string): RowEditingState {
  return { ...state, error: message };
}

/** Drop a message the user has read. */
export function dismissError(state: RowEditingState): RowEditingState {
  return { ...state, error: null };
}

/**
 * A write that landed. The editor closes and the selection is dropped: both describe
 * rows the reloaded page is about to replace, and a selected row that no longer exists
 * would be a delete request for a row the user cannot see.
 *
 * `reload` is set so the caller re-reads the page instead of patching the row in
 * place — the engine may have applied a default, a trigger or a cascade that the
 * grid cannot know about.
 *
 * `wrote` is what the write was about, and a draft is only consumed by the write it
 * describes: the insert turned those values into the row they became, and the update
 * stored them. A delete is about other rows, so the draft goes on being filled —
 * unless the delete named the draft's own row, which leaves the draft describing a
 * row that no longer exists.
 */
export function writeSucceeded(
  state: RowEditingState,
  wrote: "insert" | "update" | "delete",
  deleted: EditValues[] = [],
): { state: RowEditingState; reload: true } {
  const draft = state.draft;
  const consumed = wrote !== "delete" || deletedRowMatches(draft, deleted);
  return {
    state: { ...state, busy: false, selected: [], error: null, draft: consumed ? null : draft },
    reload: true,
  };
}

function deletedRowMatches(draft: RowDraft | null, deleted: EditValues[]): boolean {
  if (draft === null || draft.kind !== "stored") return false;
  return deleted.some((row) => sameValues(row, draft.anchor));
}

/**
 * A write the engine accepted and that stored nothing.
 *
 * Every engine reports how many rows a write touched and none of them fails on zero,
 * so an anchor whose row another client deleted comes back as a success with no row
 * behind it. Closing the editor over that would tell the user their typing is
 * stored when it is not, and a row draft outlives arbitrarily many reloads, so the
 * window between opening it and sending it is minutes long rather than one
 * interaction.
 *
 * Nothing was stored, so the draft stays — the typing is still what the user wants —
 * and the selection goes with the page, which is about to be re-read. The message is
 * what the count is: a fact about rows, not an engine fault.
 *
 * A count of zero on an UPDATE can only mean the anchor named no row, because every
 * connector here reports rows *matched* (MySQL needs `CLIENT_FOUND_ROWS` for it, and
 * has it — see `db/mysql.rs`), so the message no longer offers the second cause it
 * used to name.
 */
export function writeSavedNothing(
  state: RowEditingState,
  wrote: "insert" | "update" | "delete",
): RowEditingState {
  const error =
    wrote === "insert"
      ? "Nothing was inserted: the engine stored no row."
      : wrote === "update"
        ? "Nothing was saved: no row matched that row anymore."
        : "Nothing was deleted: those rows were already gone.";
  return { ...writeSettled(state), selected: [], error };
}

/**
 * Whether the delete confirmation may be opened. A confirmation promises a row
 * count, so a dialog with nothing named would ask "Delete 0 rows?" and its confirm
 * button would do nothing at all.
 */
export function askDeleteAllowed(rowCount: number): boolean {
  return rowCount > 0;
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
 * Select every loaded row, or clear the selection when it already is all of them.
 * One control, one meaning: clicking it twice returns to where it started instead of
 * stranding the user with 500 ticked rows.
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
 * Why one cell cannot be written, in the user's terms: the column's own name
 * and the type the engine reported for it. Either the column is binary or
 * spatial — the grid has no bytes or geometry to send, and the engine refuses
 * the write — or the cell itself is binary, of which the grid only ever shows
 * the length. The column can also be gone, when the table changed under the
 * page; there is no name or type left to quote, so the motive says that. The
 * backend refuses the same write with the same facts (ADR-012 §2), and a
 * refusal that does not name the column and the type is a guess the user cannot
 * act on.
 */
export function unwritableCellMotive(cell: TableCell | undefined, column: SchemaColumn | undefined): string {
  if (column === undefined) {
    return "this column is no longer a column of this table";
  }
  if (cell === undefined) {
    return `column '${column.name}' (${column.dataType}) reported no value the grid can send`;
  }
  if (cell.type === "blob") {
    return `column '${column.name}' (${column.dataType}) holds binary data the grid only shows the length of`;
  }
  return `column '${column.name}' (${column.dataType}) is a binary or spatial column the engine refuses to write`;
}

/**
 * What a delete that could not even be built has to say.
 *
 * Nothing was sent and nothing changed, so the message says both: a confirmed
 * delete that ends in silence leaves the user deciding whether their rows are
 * gone. The cause is named the way `unwritableCellMotive` names it — the column
 * and the type that refuses to name the row — or the page-relative fact when
 * the row is simply no longer on the page. A delete is page-relative, so both
 * are live; an update is anchored to the row its draft was opened on and its
 * refusals are reported elsewhere.
 */
export function deleteRefusalMessage(
  state: RowEditingState,
  object: Pick<SchemaObject, "columns" | "primaryKey">,
  rows: TableCell[][],
): string {
  for (const rowIndex of state.selected) {
    const cells = rows[rowIndex];
    if (cells === undefined) {
      return "Nothing was deleted. A selected row is no longer on this page.";
    }
    const motive = unnamedKeyColumnMotive(object, cells);
    if (motive !== null) {
      return `Nothing was deleted. A selected row cannot be named: ${motive}`;
    }
  }
  return "Nothing was deleted. No row was selected.";
}

/**
 * The reason one row cannot be named by its key, mirroring the walk `anchorFor`
 * makes — the two must agree, because this explains a refusal `anchorFor`
 * already produced. `null` when the row is nameable.
 */
function unnamedKeyColumnMotive(
  object: Pick<SchemaObject, "columns" | "primaryKey">,
  cells: TableCell[],
): string | null {
  const names =
    object.primaryKey.length > 0
      ? object.primaryKey
      : object.columns.map((column) => column.name);
  for (const name of names) {
    const columnIndex = object.columns.findIndex((column) => column.name === name);
    if (columnIndex < 0) {
      return `column '${name}' is no longer a column of this table`;
    }
    const column = object.columns[columnIndex];
    if (cellEditValue(cells[columnIndex], column) === null) {
      return unwritableCellMotive(cells[columnIndex], column);
    }
  }
  return null;
}

/**
 * What a switch that would throw a draft away says before it throws it away. A
 * draft that sends nothing is not worth a dialog — nothing would be lost — so the
 * caller only asks when `hasPendingChange` is true.
 */
export function draftSwitchConfirmation(to: DraftKind): {
  title: string;
  body: string;
  confirmLabel: string;
} {
  return to === "new"
    ? {
        title: "Discard the row you are editing?",
        body: "It has changes that are not saved yet. Insert row throws them away.",
        confirmLabel: "Discard and insert",
      }
    : {
        title: "Discard the new row?",
        body: "It has values that are not inserted yet. Editing this cell throws them away.",
        confirmLabel: "Discard and edit",
      };
}

/**
 * What a change of connection or table says about a draft it could not keep.
 *
 * The draft has to go there: its column names are another table's column names, and
 * a draft kept across the switch would be written into whatever shares those names.
 *
 * The notice is asked before the drop, because afterwards the draft is gone and
 * nothing left could say it had anything. Whether it held something is read from the
 * draft alone — typed text is text whatever the table now showing calls those
 * columns — and a draft that was opened and never typed into says nothing, because
 * nothing is lost.
 */
export function draftDroppedNotice(state: RowEditingState, servedKey: string): string | null {
  const draft = state.draft;
  if (draft === null || draft.key === servedKey) return null;
  if (!hasTypedText(state)) return null;
  return draft.kind === "new"
    ? "Nothing was inserted. Another table or connection is shown now, so the new row was discarded."
    : "Nothing was saved. Another table or connection is shown now, so the row you were editing was discarded.";
}

/**
 * Whether anything at all was typed into the draft — which is what deciding to throw
 * it away is about, and is asked of a draft whose table the grid no longer has.
 */
export function hasTypedText(state: RowEditingState): boolean {
  return Object.keys(state.draft?.values ?? {}).length > 0;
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