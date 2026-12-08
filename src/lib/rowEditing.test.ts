// Row-editing state tests — the pure module (`rowEditing.ts`), no webview.
//
// Two invariants these tests pin, both easy to lose in a refactor:
//
// - An update travels with its own key *plus* the previous value of every column
//   it writes (compare-and-set, ADR-012 §3), because the backend turns the extra
//   entries into `WHERE` predicates. A previous value of NULL travels as the NULL
//   tag, which the backend renders as `IS NULL`: the only portable comparison
//   that matches a NULL. A written column that is itself part of the key is
//   already named by the anchor and does not travel a second time.
// - A row whose key holds an opaque cell (a blob, a VARBINARY the grid reports
//   as text) cannot be named, so it has no write at all. The refusal names the
//   column that holds the data and the type the engine reported for it — the
//   same facts the backend's own refusal carries.
import { test } from "node:test";
import assert from "node:assert/strict";

import {
  allSelected,
  anchorFor,
  askDeleteAllowed,
  buildDeleteRequest,
  buildInsertRequest,
  buildUpdateRequest,
  canEditCell,
  canOpenStoredDraft,
  canSelectAll,
  cancelDraft,
  cellEditValue,
  cellText,
  clearSelection,
  confirmDraft,
  createRowEditingState,
  deleteConfirmation,
  dismissError,
  draftDroppedNotice,
  draftIsAt,
  draftOriginalCell,
  draftRowIndex,
  draftRowJump,
  draftSwitchConfirmation,
  draftText,
  draftValues,
  editorArrowStepFor,
  editorPlaceholder,
  editorText,
  hasPendingChange,
  hasTypedText,
  isDraftColumnEditable,
  isSelected,
  isWritable,
  nextDraftColumn,
  openDraft,
  pageServed,
  rowTakesEdits,
  sameValues,
  startNewRow,
  toggleRow,
  toggleSelectAll,
  deleteRefusalMessage,
  unsendableColumns,
  unwritableCellMotive,
  walkableColumnIndexes,
  withDraftColumn,
  withDraftNull,
  withDraftText,
  writeFailed,
  writeNotSent,
  writeSavedNothing,
  writeSettled,
  writeStarted,
  writeSucceeded,
  type DraftStep,
  type RowEditingState,
} from "./rowEditing.ts";
import type { SchemaObject, TableCell } from "./types.ts";

type Object_ = Pick<SchemaObject, "name" | "kind" | "columns" | "primaryKey">;

const TABLE: Object_ = {
  name: "people",
  kind: "table",
  columns: [
    { name: "id", dataType: "INTEGER", nullable: false, binary: false },
    { name: "name", dataType: "TEXT", nullable: false, binary: false },
    { name: "score", dataType: "REAL", nullable: true, binary: false },
  ],
  primaryKey: ["id"],
};

const KEYLESS: Object_ = {
  name: "readings",
  kind: "table",
  columns: [
    { name: "label", dataType: "TEXT", nullable: false, binary: false },
    { name: "value", dataType: "REAL", nullable: true, binary: false },
  ],
  primaryKey: [],
};

const VIEW: Object_ = { ...TABLE, name: "people_view", kind: "view" };

/** A table with a binary column between two writable ones. */
const WITH_BLOB: Object_ = {
  name: "assets",
  kind: "table",
  columns: [
    { name: "id", dataType: "INTEGER", nullable: false, binary: false },
    { name: "label", dataType: "TEXT", nullable: true, binary: false },
    { name: "bytes", dataType: "BLOB", nullable: true, binary: true },
    { name: "note", dataType: "TEXT", nullable: true, binary: false },
  ],
  primaryKey: ["id"],
};

/** A keyless table with an opaque column: its anchor is the whole row, so the
 * opaque column is part of what would have to name the row. */
const KEYLESS_WITH_OPAQUE: Object_ = {
  name: "payloads",
  kind: "table",
  columns: [
    { name: "label", dataType: "TEXT", nullable: false, binary: false },
    { name: "bytes", dataType: "BLOB", nullable: true, binary: true },
  ],
  primaryKey: [],
};

/** A table whose first column is opaque: a new row must not open on it. */
const OPAQUE_FIRST: Object_ = {
  name: "documents",
  kind: "table",
  columns: [
    { name: "bytes", dataType: "BLOB", nullable: true, binary: true },
    { name: "label", dataType: "TEXT", nullable: false, binary: false },
    { name: "note", dataType: "TEXT", nullable: true, binary: false },
  ],
  primaryKey: [],
};

/** A table whose every column is opaque: a new row has no column to fill in. */
const ALL_OPAQUE: Object_ = {
  name: "shapes",
  kind: "table",
  columns: [
    { name: "bytes", dataType: "VARBINARY", nullable: true, binary: true },
    { name: "shape", dataType: "GEOMETRY", nullable: true, binary: true },
  ],
  primaryKey: [],
};

const ADA: TableCell[] = [
  { type: "integer", value: "1" },
  { type: "text", value: "Ada" },
  { type: "real", value: "1.5" },
];

const GRACE: TableCell[] = [
  { type: "integer", value: "2" },
  { type: "text", value: "Grace" },
  { type: "null" },
];

const HUGE: TableCell[] = [
  { type: "integer", value: "9007199254740993" },
  { type: "text", value: "two53" },
  { type: "real", value: "NaN" },
];

const ASSET: TableCell[] = [
  { type: "integer", value: "7" },
  { type: "text", value: "logo" },
  { type: "blob", value: { byteLength: 12 } },
  { type: "null" },
];

const ROWS: TableCell[][] = [ADA, GRACE];

/** The connection and table the grid serves in these tests. */
const KEY = "conn-1/people";
const OTHER_KEY = "conn-2/people";

function startNewRowFor(object: Object_ = TABLE, key = KEY) {
  return startNewRow(createRowEditingState(), key, object);
}

function storedDraft(
  columnIndex = 0,
  rowIndex = 0,
  object: Object_ = TABLE,
  cells: TableCell[] = ROWS[rowIndex] ?? ADA,
) {
  return openDraft(createRowEditingState(), {
    kind: "stored",
    key: KEY,
    object,
    cells,
    columnIndex,
  });
}

/** The walk, as the component performs it: move the editor, or stay put. */
function walk(state: RowEditingState, object: Object_, step: DraftStep = "next") {
  const next = nextDraftColumn(state, object, step);
  return next === null ? state : withDraftColumn(state, next);
}

/** The walk that is expected to move, so a walk that does not fails the test. */
function tabTo(state: RowEditingState, object: Object_, step: DraftStep = "next") {
  const next = nextDraftColumn(state, object, step);
  assert.notEqual(next, null, "the walk was expected to move the editor");
  return withDraftColumn(state, next as number);
}

test("a cell's wire value repeats its own tag, never a re-typed number", () => {
  assert.deepEqual(cellEditValue(ADA[0]), { type: "integer", value: "1" });
  assert.deepEqual(cellEditValue(ADA[2]), { type: "real", value: "1.5" });
  assert.deepEqual(cellEditValue(GRACE[2]), { type: "null" });
  assert.deepEqual(
    cellEditValue(HUGE[0]),
    { type: "integer", value: "9007199254740993" },
    "a value above 2^53 keeps every digit on the way to the backend",
  );
  assert.deepEqual(cellEditValue(HUGE[2]), { type: "real", value: "NaN" });
  assert.equal(cellEditValue(undefined), null);
});

test("a binary cell is not sent, so it cannot be written back as its length", () => {
  assert.equal(cellEditValue(ASSET[2]), null);
  assert.equal(cellText(ASSET[2]), "<blob: 12 bytes>");
  assert.equal(isWritable(TABLE), true);
  assert.equal(isWritable(VIEW), false);
  assert.equal(canEditCell(TABLE, ASSET, 1), true);
  assert.equal(canEditCell(TABLE, ASSET, 2), false, "a binary cell stays readable, not editable");
  assert.equal(canEditCell(VIEW, ASSET, 1), false, "a view has no write to perform");
});

test("a NULL opens as an empty editor that says so, and is still shown as NULL", () => {
  assert.equal(editorText(GRACE[2]), "", "NULL never opens as the text NULL");
  assert.equal(cellText(GRACE[2]), "NULL", "but the cell is shown as NULL");
  assert.equal(editorPlaceholder(GRACE[2]), "NULL");
  assert.equal(editorPlaceholder(ADA[1]), "");
  assert.equal(editorText(ASSET[2]), "<blob: 12 bytes>", "a binary cell opens on its placeholder");
});

test("the anchor is the primary key, and every column when there is none", () => {
  assert.deepEqual(anchorFor(TABLE, ADA), { id: { type: "integer", value: "1" } });
  assert.deepEqual(anchorFor(KEYLESS, [ADA[1], ADA[2]]), {
    label: { type: "text", value: "Ada" },
    value: { type: "real", value: "1.5" },
  });
  assert.equal(
    anchorFor(TABLE, [ASSET[2], ADA[1], ADA[2]]),
    null,
    "a row the grid cannot name is refused instead of anchored on less than it is",
  );
});

test("two sets of values name the same row only when every value matches", () => {
  const one = { id: { type: "integer", value: "1" } } as const;
  assert.equal(sameValues({ ...one }, { id: { type: "integer", value: "1" } }), true);
  assert.equal(
    sameValues({ ...one }, { id: { type: "text", value: "1" } }),
    false,
    "the tag is part of the value: the integer 1 and the text '1' are not one row",
  );
  assert.equal(sameValues({ ...one }, { name: { type: "text", value: "Ada" } }), false);
  assert.equal(
    sameValues({ id: one.id, name: { type: "text", value: "Ada" } }, { ...one }),
    false,
    "a wider key is a different key, not a superset match",
  );
});

test("a new row opens on its first column, with nothing in it", () => {
  const started = startNewRowFor();
  assert.equal(started.draft?.kind, "new");
  assert.equal(started.draft?.columnIndex, 0);
  assert.deepEqual(started.draft?.values, {});
  assert.equal(started.draft?.anchor, null, "a row that does not exist cannot be named");
  assert.equal(buildInsertRequest(started, TABLE), null, "an all-empty row is not a row");
});

test("Tab records the column it leaves and moves the editor to the next one", () => {
  let state = startNewRowFor();
  state = withDraftText(state, TABLE, "3");

  state = tabTo(state, TABLE);
  assert.equal(state.draft?.columnIndex, 1);
  assert.deepEqual(state.draft?.values, { id: "3" }, "the draft holds text, by column name");

  state = withDraftText(state, TABLE, "Alan");
  state = tabTo(state, TABLE);
  assert.equal(state.draft?.columnIndex, 2);
  assert.deepEqual(
    buildInsertRequest(state, TABLE)?.values,
    { id: { type: "text", value: "3" }, name: { type: "text", value: "Alan" } },
    "the row is one write, not one per column: the walk builds it, Enter sends it",
  );
});

test("Shift+Tab walks back and stops at the first column", () => {
  let state = startNewRowFor();
  state = withDraftText(state, TABLE, "3");
  state = tabTo(state, TABLE);
  state = withDraftText(state, TABLE, "Alan");

  state = tabTo(state, TABLE, "previous");
  assert.equal(state.draft?.columnIndex, 0, "the column walked back to is the one before it");
  assert.equal(nextDraftColumn(state, TABLE, "previous"), null, "the walk has nowhere to go");
  assert.equal(
    walk(state, TABLE, "previous"),
    state,
    "and a walk with nowhere to go leaves the draft exactly as it was",
  );
  assert.deepEqual(state.draft?.values, { id: "3", name: "Alan" });
});

test("Tab on the last column does nothing, and does not wrap to the first", () => {
  let state = startNewRowFor();
  state = tabTo(state, TABLE);
  state = tabTo(state, TABLE);
  assert.equal(state.draft?.columnIndex, 2);
  assert.equal(nextDraftColumn(state, TABLE, "next"), null);
  assert.equal(
    walk(state, TABLE),
    state,
    "no next row exists below the draft row, so the editor stays put",
  );
});

test("the walk steps over a column that cannot be written, both ways", () => {
  const opened = storedDraft(0, 0, WITH_BLOB, ASSET);
  assert.deepEqual(walkableColumnIndexes(opened, WITH_BLOB), [0, 1, 3]);
  assert.equal(isDraftColumnEditable(opened, WITH_BLOB, 2), false);
  assert.equal(isDraftColumnEditable(opened, WITH_BLOB, 1), true);

  let state = tabTo(opened, WITH_BLOB);
  assert.equal(state.draft?.columnIndex, 1, "the binary column is skipped, not entered");
  state = tabTo(state, WITH_BLOB);
  assert.equal(state.draft?.columnIndex, 3);
  assert.equal(nextDraftColumn(state, WITH_BLOB, "next"), null);
  assert.equal(nextDraftColumn(state, WITH_BLOB, "previous"), 1, "it is skipped backwards too");

  assert.deepEqual(
    walkableColumnIndexes(startNewRowFor(WITH_BLOB), WITH_BLOB),
    [0, 1, 3],
    "an opaque column is skipped even in a new row, where no cell exists yet",
  );

  const fresh = startNewRowFor(WITH_BLOB);
  assert.equal(fresh.draft?.columnIndex, 0, "the first walkable column, not the opaque one");
  const onBlob = withDraftNull(withDraftColumn(fresh, 2), WITH_BLOB);
  assert.deepEqual(
    onBlob.draft?.values,
    {},
    "an opaque column takes no NULL, even in a new row where nothing is typed yet",
  );
});

test("a new row opens on the first column that can be written, not on an opaque one", () => {
  const started = startNewRow(createRowEditingState(), KEY, OPAQUE_FIRST);
  assert.equal(started.draft?.kind, "new");
  assert.equal(started.draft?.columnIndex, 1, "the opaque first column is not where it opens");
  assert.equal(isDraftColumnEditable(started, OPAQUE_FIRST, 0), false);
  assert.equal(isDraftColumnEditable(started, OPAQUE_FIRST, 1), true);
  assert.deepEqual(walkableColumnIndexes(started, OPAQUE_FIRST), [1, 2]);
});

test("a NULL is not recorded on a column the walk refuses", () => {
  const started = startNewRow(createRowEditingState(), KEY, OPAQUE_FIRST);
  const forced = withDraftColumn(started, 0);
  const attempted = withDraftNull(forced, OPAQUE_FIRST);
  assert.equal(attempted, forced, "an opaque column is never offered a NULL");
  assert.deepEqual(attempted.draft?.values, {});
  assert.deepEqual(draftValues(attempted, OPAQUE_FIRST), null);
});

test("a table with no writable column opens no new row at all", () => {
  const empty = createRowEditingState();
  assert.equal(startNewRow(empty, KEY, ALL_OPAQUE), empty);
  assert.equal(isDraftColumnEditable(empty, ALL_OPAQUE, 0), false);
  assert.deepEqual(walkableColumnIndexes(startNewRow(empty, KEY, ALL_OPAQUE), ALL_OPAQUE), []);
});

test("Enter on any column sends the whole new row as one insert", () => {
  let state = startNewRowFor();
  state = withDraftText(state, TABLE, "3");
  state = tabTo(state, TABLE);
  state = withDraftText(state, TABLE, "Alan");
  state = tabTo(state, TABLE);
  state = withDraftText(state, TABLE, "4.5");
  assert.equal(state.draft?.columnIndex, 2, "confirmed from the last column, not the first");
  assert.deepEqual(buildInsertRequest(state, TABLE), {
    table: "people",
    values: {
      id: { type: "text", value: "3" },
      name: { type: "text", value: "Alan" },
      score: { type: "text", value: "4.5" },
    },
  });
});

test("Esc throws the whole draft away, in a new row and in an edit", () => {
  const typed = withDraftText(tabTo(withDraftText(startNewRowFor(), TABLE, "3"), TABLE), TABLE, "Alan");
  const cancelled = cancelDraft(typed);
  assert.equal(cancelled.draft, null);
  assert.equal(buildInsertRequest(cancelled, TABLE), null);

  const edited = withDraftText(storedDraft(1), TABLE, "Ada Lovelace");
  assert.equal(cancelDraft(edited).draft, null);
  assert.equal(buildUpdateRequest(cancelDraft(edited), TABLE), null);
  assert.deepEqual(
    cancelDraft(toggleRow(edited, 1)).selected,
    [1],
    "cancelling a draft is not the selection's business",
  );
});

test("an edit sends every changed column in one update, anchored to its own row", () => {
  let state = storedDraft(1);
  state = withDraftText(state, TABLE, "Ada Lovelace");
  state = tabTo(state, TABLE);
  state = withDraftText(state, TABLE, "9");
  assert.deepEqual(buildUpdateRequest(state, TABLE), {
    table: "people",
    values: {
      name: { type: "text", value: "Ada Lovelace" },
      score: { type: "text", value: "9" },
    },
    anchor: {
      id: { type: "integer", value: "1" },
      name: { type: "text", value: "Ada" },
      score: { type: "real", value: "1.5" },
    },
  });
  assert.deepEqual(
    buildUpdateRequest(withDraftText(storedDraft(0), TABLE, "7"), TABLE)?.values,
    { id: { type: "text", value: "7" } },
    "the tag is the grid's, not a re-typing: the backend reads it as the column",
  );
  assert.deepEqual(buildUpdateRequest(withDraftText(storedDraft(0, 1), TABLE, "8"), TABLE)?.anchor, {
    id: { type: "integer", value: "2" },
  }, "the written column is the key itself, so its previous value is the anchor's own");
});

test("the update anchor compares against the previous value of every written column", () => {
  let state = storedDraft(2, 1);
  state = withDraftText(state, TABLE, "3.5");
  assert.deepEqual(buildUpdateRequest(state, TABLE), {
    table: "people",
    values: { score: { type: "text", value: "3.5" } },
    anchor: {
      id: { type: "integer", value: "2" },
      score: { type: "null" },
    },
  });

  const keyWritten = buildUpdateRequest(withDraftText(storedDraft(0), TABLE, "7"), TABLE);
  assert.deepEqual(keyWritten?.anchor, { id: { type: "integer", value: "1" } });
});

test("the columns nobody touched stay out of the write", () => {
  const oneColumn = withDraftText(storedDraft(1), TABLE, "Ada Lovelace");
  assert.deepEqual(
    Object.keys(buildUpdateRequest(oneColumn, TABLE)?.values ?? {}),
    ["name"],
    "one column typed: the others keep what the engine holds and fire no trigger",
  );

  assert.equal(
    hasPendingChange(withDraftText(storedDraft(1), TABLE, "Ada"), TABLE),
    false,
    "typed back to what the row holds is not a change: an UPDATE would bump a rowversion to store what it had",
  );
  assert.equal(buildUpdateRequest(withDraftText(storedDraft(1), TABLE, "Ada"), TABLE), null);

  const emptied = withDraftText(storedDraft(1), TABLE, "");
  assert.equal(
    buildUpdateRequest(emptied, TABLE),
    null,
    "emptied means leave this column alone, not store an empty string",
  );
  assert.equal(emptied.draft?.values.name, undefined, "an emptied column is not a value");

  const nullCell = storedDraft(2, 1);
  assert.equal(
    hasPendingChange(nullCell, TABLE),
    false,
    "a NULL opened empty and left alone stays out",
  );
  assert.deepEqual(
    buildUpdateRequest(withDraftText(nullCell, TABLE, "text"), TABLE)?.values,
    { score: { type: "text", value: "text" } },
    "typed into, it is a write",
  );

  const renamed = withDraftText(storedDraft(1), TABLE, "Ada Lovelace");
  assert.equal(
    buildUpdateRequest(renamed, { ...TABLE, columns: [TABLE.columns[0]] }),
    null,
    "a column the table no longer has is not a column the write can name",
  );
  assert.equal(hasPendingChange(renamed, TABLE), true, "the draft still holds what was typed");
});

test("a draft that sends nothing closes without a write", () => {
  assert.equal(buildUpdateRequest(storedDraft(1), TABLE), null, "opened and untouched");
  assert.equal(buildInsertRequest(storedDraft(1), TABLE), null, "an edit is never an insert");
  assert.equal(buildInsertRequest(startNewRowFor(), TABLE), null, "an empty new row is not a row");
  assert.equal(
    buildInsertRequest(withDraftText(storedDraft(1), TABLE, "x"), TABLE),
    null,
    "the one thing an edit must never build is an insert",
  );
  assert.equal(buildUpdateRequest(withDraftText(startNewRowFor(), TABLE, "3"), TABLE), null);
});

test("Enter sends the whole row from wherever the editor is, or says why it cannot", () => {
  assert.equal(confirmDraft(createRowEditingState(), TABLE), null, "no draft, nothing to confirm");

  let newRow = withDraftText(startNewRowFor(), TABLE, "3");
  newRow = withDraftText(tabTo(newRow, TABLE), TABLE, "Alan");
  const filled = withDraftText(tabTo(newRow, TABLE), TABLE, "4.5");
  assert.equal(filled.draft?.columnIndex, 2, "confirmed from the last column");
  assert.deepEqual(confirmDraft(filled, TABLE), {
    write: "insert",
    request: {
      table: "people",
      values: {
        id: { type: "text", value: "3" },
        name: { type: "text", value: "Alan" },
        score: { type: "text", value: "4.5" },
      },
    },
  });

  const edit = tabTo(withDraftText(storedDraft(0), TABLE, "9"), TABLE);
  assert.deepEqual(
    confirmDraft(edit, TABLE),
    {
      write: "update",
      request: {
        table: "people",
        values: { id: { type: "text", value: "9" } },
        anchor: { id: { type: "integer", value: "1" } },
      },
    },
    "an edit confirmed from its last column is the same single update, anchored to its row",
  );

  assert.deepEqual(
    confirmDraft(storedDraft(1), TABLE),
    { end: "closed" },
    "nothing to send closes the editor",
  );
  assert.deepEqual(confirmDraft(startNewRowFor(), TABLE), { end: "closed" });

  const dropped = withDraftText(storedDraft(1), TABLE, "Alan");
  const withoutName = { ...TABLE, columns: [TABLE.columns[0]] };
  const lost = confirmDraft(dropped, withoutName);
  assert.equal(
    lost !== null && "end" in lost && lost.end,
    "refused",
    "a column the table no longer has is refused out loud, not written around",
  );
  assert.match(
    lost !== null && "end" in lost && lost.end === "refused" ? lost.message : "",
    /no longer has name/,
  );
  assert.match(
    lost !== null && "end" in lost && lost.end === "refused" ? lost.message : "",
    /still here/,
    "and what is typed is kept, because nothing was sent",
  );
  assert.deepEqual(
    unsendableColumns(dropped, withoutName),
    ["name"],
    "the dropped column is the only one that cannot be sent",
  );
  assert.deepEqual(unsendableColumns(dropped, TABLE), []);
  const newRowRefused = confirmDraft(
    withDraftText(tabTo(startNewRowFor(), TABLE), TABLE, "Alan"),
    withoutName,
  );
  assert.equal(
    newRowRefused !== null && "write" in newRowRefused,
    false,
    "a new row is refused the same way rather than inserting the columns it still has",
  );
  assert.match(
    newRowRefused !== null &&
      "end" in newRowRefused &&
      newRowRefused.end === "refused"
      ? newRowRefused.message
      : "",
    /Nothing was inserted/,
    "and it says nothing was inserted, because an insert is what was refused",
  );
});

test("the editor does not open on a column that cannot be written", () => {
  const empty = createRowEditingState();
  assert.equal(openDraft(empty, {
    kind: "stored",
    key: KEY,
    object: WITH_BLOB,
    cells: ASSET,
    columnIndex: 2,
  }), empty, "a binary cell opens nothing rather than an editor the write would refuse");
  assert.equal(openDraft(empty, {
    kind: "stored",
    key: KEY,
    object: TABLE,
    cells: ADA,
    columnIndex: 9,
  }), empty, "nor does a column the table does not have");
  assert.equal(openDraft(empty, {
    kind: "stored",
    key: KEY,
    object: VIEW,
    cells: ADA,
    columnIndex: 1,
  }), empty, "nor a view, whose rows the backend would refuse to write");
  assert.equal(
    startNewRow(empty, KEY, VIEW),
    empty,
    "and a new row of a view has no INSERT either, so the walk has nothing to fill in",
  );
  assert.deepEqual(
    walkableColumnIndexes(startNewRow(empty, KEY, VIEW), VIEW),
    [],
  );
});

test("the draft row shows the typed text, and the row's own text elsewhere", () => {
  let state = withDraftText(storedDraft(0, 1, TABLE, GRACE), TABLE, "Grace Hopper");
  assert.equal(draftText(state, TABLE, 0), "Grace Hopper");
  assert.equal(draftText(state, TABLE, 1), "Grace", "a column nobody typed keeps its value");
  assert.equal(draftText(state, TABLE, 2), "", "a NULL shows as the editor's empty box");
  assert.deepEqual(draftOriginalCell(state, TABLE, 2), { type: "null" });
  assert.deepEqual(draftOriginalCell(state, TABLE, 1), { type: "text", value: "Grace" });

  state = withDraftText(tabTo(state, TABLE), TABLE, "9.5");
  assert.equal(state.draft?.columnIndex, 1, "the editor is on the column Tab moved it to");
  assert.equal(draftText(state, TABLE, 1), "9.5", "what is typed lands on the column typed on");
  assert.equal(draftText(state, TABLE, 0), "Grace Hopper", "and earlier text stays where it was");
  assert.equal(draftText(state, TABLE, 9), "");
  assert.equal(draftText(cancelDraft(state), TABLE, 0), "");

  const fresh = startNewRowFor(WITH_BLOB);
  assert.equal(
    draftText(fresh, WITH_BLOB, 3),
    "",
    "a new row has nothing of its own to show",
  );
  assert.deepEqual(
    draftOriginalCell(fresh, WITH_BLOB, 2),
    undefined,
    "and its binary column has reported no cell at all",
  );
});

test("a row the write could never name opens no editor at all", () => {
  const empty = createRowEditingState();
  const unnameable = { kind: "stored" as const, key: KEY, object: KEYLESS, cells: [ADA[1], ASSET[2]], columnIndex: 0 };
  assert.equal(
    openDraft(empty, unnameable).draft,
    null,
    "a binary cell in its key leaves the row with no anchor, so no UPDATE could address it",
  );
  assert.equal(
    rowTakesEdits(KEYLESS, [ADA[1], ASSET[2]]),
    false,
    "and such a row does not take edits",
  );
  assert.equal(rowTakesEdits(KEYLESS, [ADA[1], ADA[2]]), true, "a nameable row does");
  assert.equal(rowTakesEdits(VIEW, ROWS[0]), false, "nor does a view's");
  assert.equal(
    canOpenStoredDraft(KEYLESS, [ADA[1], ASSET[2]], 0),
    false,
    "so neither its nameable column nor its binary one opens an editor",
  );
  assert.equal(canOpenStoredDraft(KEYLESS, [ADA[1], ADA[2]], 0), true);
  assert.equal(
    canOpenStoredDraft(WITH_BLOB, ASSET, 2),
    false,
    "a binary cell still opens nothing on a row that does take edits",
  );
  assert.equal(canEditCell(TABLE, ASSET, 1), true, "the cell-level rule is unchanged");
  assert.equal(canEditCell(VIEW, ASSET, 1), false, "a view has no write to perform");
});

test("the draft row is drawn over the row it was opened on, and past the page when it is gone", () => {
  const state = withDraftText(storedDraft(1, 0, TABLE, ADA), TABLE, "Ada Lovelace");
  assert.equal(draftIsAt(state, TABLE, ADA), true, "the same row is recognised by its key");
  assert.equal(draftIsAt(state, TABLE, GRACE), false, "another row is not this draft's row");
  assert.equal(draftIsAt(state, TABLE, undefined), false, "a row the page no longer holds is not it");
  assert.equal(draftIsAt(startNewRowFor(), TABLE, ADA), false, "a new row is no stored row");

  assert.equal(draftRowIndex(state, TABLE, ROWS), 0, "shown over the row it was opened on");
  assert.equal(
    draftRowIndex(state, TABLE, [GRACE, ADA]),
    1,
    "a reload moved it down: the row follows its own key",
  );
  assert.equal(
    draftRowIndex(state, TABLE, [GRACE]),
    1,
    "and when the row is not on the page at all, it is not drawn over another one",
  );
  assert.equal(draftRowIndex(startNewRowFor(), TABLE, ROWS), 2, "a new row is past the page");
  assert.equal(draftRowIndex(cancelDraft(state), TABLE, ROWS), -1);
});

test("a reload cannot move where an edit draft's write goes", () => {
  const state = withDraftText(storedDraft(1, 0), TABLE, "Ada Lovelace");
  const request = buildUpdateRequest(state, TABLE);
  assert.deepEqual(request?.anchor, {
    id: { type: "integer", value: "1" },
    name: { type: "text", value: "Ada" },
  });

  for (const served of [pageServed(state, KEY), pageServed(pageServed(state, KEY), KEY)]) {
    assert.deepEqual(
      buildUpdateRequest(served, TABLE),
      request,
      "every read the grid can make — another page, order, filter, refresh or page size — keeps the anchor",
    );
  }
  assert.deepEqual(
    buildUpdateRequest(pageServed(state, KEY), TABLE)?.values,
    { name: { type: "text", value: "Ada Lovelace" } },
    "the typed value is a column name, so a new page cannot invalidate it either",
  );

  const moved = pageServed(state, KEY);
  assert.equal(draftIsAt(moved, TABLE, ADA), true, "the row it is about is still recognisable");
  assert.deepEqual(
    buildUpdateRequest(moved, TABLE)?.anchor,
    {
      id: { type: "integer", value: "1" },
      name: { type: "text", value: "Ada" },
    },
    "the write still names row 1, never row 0 or row 2",
  );
  assert.equal(draftIsAt(moved, TABLE, GRACE), false);
  assert.equal(
    draftRowIndex(moved, TABLE, [GRACE, ADA]),
    1,
    "so the editor is drawn over that row at its new index",
  );
  assert.equal(
    draftRowIndex(moved, TABLE, [GRACE]),
    1,
    "and over no page row at all when the row is on another page",
  );
});

test("a draft survives a reload, a re-sort, a filter and a page-size change", () => {
  let state = withDraftText(startNewRowFor(), TABLE, "half");
  state = withDraftText(tabTo(state, TABLE), TABLE, "typed");
  state = toggleRow(state, 0);

  const reloaded = pageServed(state, KEY);
  assert.equal(draftText(reloaded, TABLE, 0), "half", "the typing survives a reload");
  assert.equal(reloaded.draft?.columnIndex, 1, "and so does the column it was on");
  assert.deepEqual(buildInsertRequest(reloaded, TABLE), {
    table: "people",
    values: {
      id: { type: "text", value: "half" },
      name: { type: "text", value: "typed" },
    },
  });
  assert.deepEqual(reloaded.selected, [], "a ticked row index means nothing on a new page");
  assert.deepEqual(pageServed(reloaded, KEY).draft, reloaded.draft, "repeating it is idempotent");

  const edited = pageServed(withDraftText(storedDraft(1), TABLE, "renamed"), KEY);
  assert.equal(edited.draft?.kind, "stored", "an edit draft survives the reload too");
  assert.notEqual(buildUpdateRequest(edited, TABLE), null, "keeping its anchor and its typed values");
});

test("another table or connection drops the draft, and says that it did", () => {
  const typed = withDraftText(startNewRowFor(), TABLE, "half");
  assert.equal(draftDroppedNotice(typed, KEY), null, "the same table keeps the draft");
  assert.equal(pageServed(typed, KEY).draft?.kind, "new");
  assert.equal(pageServed(typed, OTHER_KEY).draft, null);
  assert.equal(pageServed(typed, "conn-1/others").draft, null);
  assert.equal(buildInsertRequest(pageServed(typed, OTHER_KEY), TABLE), null);

  const notice = draftDroppedNotice(typed, OTHER_KEY);
  assert.match(
    notice ?? "",
    /^Nothing was inserted\./,
    "the notice is asked before the drop, while the typed text is still there to measure",
  );
  assert.match(notice ?? "", /Another table or connection/);

  const editNotice = draftDroppedNotice(withDraftText(storedDraft(1), TABLE, "renamed"), OTHER_KEY);
  assert.match(editNotice ?? "", /^Nothing was saved\./);

  const undone = withDraftText(storedDraft(1), TABLE, "Ada");
  assert.equal(
    hasTypedText(undone),
    true,
    "the notice goes by what is in the draft, not by what the table now showing would send",
  );
  assert.equal(
    hasPendingChange(undone, TABLE),
    false,
    "edited back to the same text still counts as having been edited",
  );

  assert.equal(
    draftDroppedNotice(startNewRowFor(), OTHER_KEY),
    null,
    "a draft with nothing in it loses nothing, so nothing is said about it",
  );
  assert.equal(draftDroppedNotice(storedDraft(1), OTHER_KEY), null);
  assert.equal(draftDroppedNotice(createRowEditingState(), OTHER_KEY), null);
});

test("opening a new row again does not restart the one already being filled", () => {
  let state = withDraftText(startNewRowFor(), TABLE, "half");
  state = tabTo(state, TABLE);
  const again = startNewRow(state, OTHER_KEY, TABLE);
  assert.equal(again.draft?.key, KEY, "another click is not a re-stamp of a live row's identity");
  assert.equal(draftText(again, TABLE, 0), "half", "the typing is still there");
  assert.equal(again.draft?.columnIndex, 1, "the editor stays on the column it was on");
  assert.deepEqual(buildInsertRequest(again, TABLE), {
    table: "people",
    values: { id: { type: "text", value: "half" } },
  });

  const edited = withDraftText(storedDraft(1), TABLE, "renamed");
  assert.equal(
    startNewRow(edited, KEY, TABLE).draft?.kind,
    "new",
    "only a new row is protected this way: starting one over an edit is the switch that asks",
  );
  assert.equal(startNewRow(startNewRowFor(), KEY, TABLE).draft?.columnIndex, 0, "and it opens on column 0");
});

test("a switch that would lose what was typed asks first", () => {
  const toNew = draftSwitchConfirmation("new");
  assert.match(toNew.body, /not saved yet/);
  assert.match(toNew.body, /throws them away/);
  assert.notEqual(toNew.confirmLabel, toNew.title);
  const toEdit = draftSwitchConfirmation("stored");
  assert.match(toEdit.body, /not inserted yet/);
  assert.match(toEdit.body, /throws them away/);

  assert.equal(
    hasPendingChange(storedDraft(1), TABLE),
    false,
    "nothing to lose, nothing to ask about: the control is not allowed to nag",
  );
  assert.equal(hasPendingChange(withDraftText(storedDraft(1), TABLE, "renamed"), TABLE), true);
  assert.equal(hasPendingChange(startNewRowFor(), TABLE), false);
});

test("a write ends the draft it describes, and only that one", () => {
  const newRow = withDraftText(startNewRowFor(), TABLE, "3");
  assert.equal(writeSucceeded(writeStarted(newRow), "insert").state.draft, null);

  const edited = withDraftText(storedDraft(1), TABLE, "renamed");
  assert.equal(writeSucceeded(writeStarted(edited), "update").state.draft, null);

  const deleted = writeSucceeded(writeStarted(toggleRow(newRow, 0)), "delete", [
    { id: { type: "integer", value: "1" } },
  ]);
  assert.deepEqual(
    draftText(deleted.state, TABLE, 0),
    "3",
    "a delete is about other rows, so a new row goes on being filled",
  );
  assert.equal(deleted.state.draft?.columnIndex, 0);
  assert.deepEqual(deleted.state.selected, [], "the deleted rows are gone from the page");
  assert.equal(deleted.reload, true);

  const own = writeSucceeded(writeStarted(edited), "delete", [
    { id: { type: "integer", value: "2" } },
    { id: { type: "integer", value: "1" } },
  ]);
  assert.equal(
    own.state.draft,
    null,
    "a delete that named the draft's own row leaves nothing to write to",
  );
  const other = writeSucceeded(writeStarted(edited), "delete", [
    { id: { type: "integer", value: "2" } },
  ]);
  assert.deepEqual(draftText(other.state, TABLE, 1), "renamed");
});

test("a write that lands ends the write, drops the message and reloads", () => {
  const done = writeSucceeded(writeStarted(toggleRow(writeFailed(storedDraft(1), "late"), 0)), "delete");
  assert.equal(done.reload, true);
  assert.equal(done.state.busy, false);
  assert.equal(done.state.error, null);
  assert.deepEqual(done.state.selected, []);
});

test("a write the engine accepted and stored nothing is not reported as one that landed", () => {
  const edited = withDraftText(storedDraft(1, 0, TABLE, ADA), TABLE, "Ada Lovelace");
  const started = writeStarted(edited);
  const nothing = writeSavedNothing(started, "update");
  assert.notEqual(nothing, writeSucceeded(started, "update").state, "a 0 count is not a write that landed");
  assert.equal(nothing.busy, false, "the write the grid was waiting on is over either way");
  assert.equal(nothing.draft?.kind, "stored", "and the editor keeps the typing, which was never stored");
  assert.equal(draftText(nothing, TABLE, 1), "Ada Lovelace");
  assert.match(nothing.error ?? "", /^Nothing was saved:/, "the outcome is named, not left to be guessed");
  assert.match(
    nothing.error ?? "",
    /no row matched/,
    "a 0 on an UPDATE can only be a row the anchor no longer names: every connector counts matched rows",
  );
  assert.doesNotMatch(
    nothing.error ?? "",
    /error|failed|refused/i,
    "the count is a fact about rows, not an engine fault, so the message must not read like one",
  );

  const newRow = writeSavedNothing(writeStarted(withDraftText(startNewRowFor(), TABLE, "3")), "insert");
  assert.match(newRow.error ?? "", /^Nothing was inserted/);
  assert.equal(newRow.draft?.kind, "new", "a new row nothing was stored for is still pending");

  const deleted = writeSavedNothing(writeStarted(toggleRow(edited, 0)), "delete");
  assert.match(deleted.error ?? "", /^Nothing was deleted/);
  assert.deepEqual(deleted.selected, [], "the page is re-read, so no ticked index can outlive it");
});

test("a failed write keeps the draft and shows the engine's own words", () => {
  const state = withDraftText(storedDraft(1, 0, TABLE, ADA), TABLE, "Ada Lovelace");
  const started = writeStarted(state);
  assert.equal(started.busy, true);
  assert.equal(started.error, null, "the previous message is not left hanging there");
  const failed = writeFailed(started, "sqlite: UNIQUE constraint failed: people.name");
  assert.equal(failed.busy, false);
  assert.equal(failed.error, "sqlite: UNIQUE constraint failed: people.name");
  assert.equal(draftText(failed, TABLE, 1), "Ada Lovelace", "the typing is still wanted");
  assert.equal(draftText(failed, TABLE, 0), "1", "and the row it belongs to is still the same row");
});

test("a write that never started does not claim the grid was busy", () => {
  const state = withDraftText(storedDraft(1), TABLE, "Ada Lovelace");
  const notSent = writeNotSent(state, "Nothing was sent.");
  assert.equal(notSent.busy, false, "nothing was started, so nothing is in flight");
  assert.equal(draftText(notSent, TABLE, 1), "Ada Lovelace");
  assert.equal(notSent.error, "Nothing was sent.");
  assert.equal(dismissError(notSent).error, null);
  assert.deepEqual(dismissError(notSent).draft, notSent.draft, "dismissing says nothing about the draft");
});

test("the delete request names every ticked row and stops if one cannot be named", () => {
  let state = toggleRow(createRowEditingState(), 1);
  state = toggleRow(state, 0);
  assert.deepEqual(buildDeleteRequest(state, TABLE, ROWS), {
    table: "people",
    anchors: [
      { id: { type: "integer", value: "1" } },
      { id: { type: "integer", value: "2" } },
    ],
  });
  assert.equal(
    buildDeleteRequest(createRowEditingState(), TABLE, ROWS),
    null,
    "nothing ticked deletes nothing",
  );
  assert.equal(
    buildDeleteRequest(state, TABLE, [ADA, [ASSET[2], GRACE[1], GRACE[2]]]),
    null,
    "a row that cannot be anchored stops the request instead of being skipped",
  );
  assert.equal(
    buildDeleteRequest(toggleRow(createRowEditingState(), 9), TABLE, ROWS),
    null,
    "an index past the loaded rows cannot be addressed",
  );
});

test("the delete refusal names the column and the type that refused to name the row", () => {
  const unnameable = toggleRow(createRowEditingState(), 0);
  const message = deleteRefusalMessage(unnameable, KEYLESS, [[ADA[1], ASSET[2], ADA[2]]]);
  assert.match(message, /^Nothing was deleted\./, "the outcome is named, not left to be guessed");
  assert.match(message, /column 'value' \(REAL\)/, message);

  const opaque = deleteRefusalMessage(
    unnameable,
    KEYLESS_WITH_OPAQUE,
    [[{ type: "text", value: "tag" }, { type: "text", value: "looks like text" }]],
  );
  assert.match(opaque, /column 'bytes' \(BLOB\)/, opaque);
  assert.match(opaque, /binary or spatial/, opaque);

  assert.equal(
    deleteRefusalMessage(unnameable, KEYLESS, []),
    "Nothing was deleted. A selected row is no longer on this page.",
  );

  assert.equal(
    deleteRefusalMessage(createRowEditingState(), KEYLESS, []),
    "Nothing was deleted. No row was selected.",
  );

  assert.equal(
    unwritableCellMotive(ASSET[2], WITH_BLOB.columns[2]),
    "column 'bytes' (BLOB) holds binary data the grid only shows the length of",
  );
  assert.equal(
    unwritableCellMotive({ type: "text", value: "valid utf-8" }, KEYLESS_WITH_OPAQUE.columns[1]),
    "column 'bytes' (BLOB) is a binary or spatial column the engine refuses to write",
  );
  assert.equal(
    unwritableCellMotive(ASSET[2], undefined),
    "this column is no longer a column of this table",
    "a column the table no longer has is answered without dereferencing it",
  );
  assert.equal(
    unwritableCellMotive(undefined, undefined),
    "this column is no longer a column of this table",
  );
});

test("the delete confirmation states how many rows are named", () => {
  assert.deepEqual(deleteConfirmation(1), {
    title: "Delete rows",
    body: "Delete 1 row? This cannot be undone.",
    confirmLabel: "Delete row",
  });
  const many = deleteConfirmation(3);
  assert.match(many.body, /Delete 3 rows\?/);
  assert.equal(many.confirmLabel, "Delete 3 rows");
  assert.equal(
    askDeleteAllowed(0),
    false,
    "nothing named is nothing to confirm, so the dialog is not opened at all",
  );
  assert.equal(askDeleteAllowed(1), true);
});

test("selection is a sorted set of row indices the header can describe", () => {
  let state = createRowEditingState();
  state = toggleRow(state, 1);
  state = toggleRow(state, 0);
  assert.deepEqual(state.selected, [0, 1]);
  assert.equal(isSelected(state, 0), true);
  state = toggleRow(state, 0);
  assert.deepEqual(state.selected, [1]);

  state = toggleSelectAll(createRowEditingState(), 2);
  assert.deepEqual(state.selected, [0, 1]);
  assert.equal(allSelected(state, 2), true);
  state = toggleSelectAll(state, 2);
  assert.deepEqual(state.selected, [], "a second click clears the selection");
  assert.equal(allSelected(state, 2), false);
  assert.equal(allSelected(createRowEditingState(), 0), null, "no rows, no state");
  assert.equal(canSelectAll(0), false);
  assert.equal(canSelectAll(2), true);
  assert.deepEqual(clearSelection(state).selected, []);
});

test("a served page does not claim the in-flight write is over", () => {
  const inFlight = writeStarted(toggleRow(createRowEditingState(), 1));
  assert.equal(inFlight.busy, true);
  assert.equal(
    pageServed(inFlight, KEY).busy,
    true,
    "a read landing mid-write must not end the write and re-enable controls the engine is busy with",
  );
  assert.equal(pageServed(inFlight, OTHER_KEY).busy, true, "nor is a table switch");
  assert.deepEqual(pageServed(inFlight, KEY).selected, [], "the rest of the reset still applies");

  const typed = writeStarted(withDraftText(startNewRowFor(), TABLE, "half"));
  assert.deepEqual(
    pageServed(typed, KEY).draft?.values,
    { id: "half" },
    "and a read landing mid-write drops no draft either: the write still needs what it holds",
  );

  assert.equal(writeSucceeded(inFlight, "delete").state.busy, false);
  assert.equal(writeSettled(inFlight).busy, false);
});

test("the values a draft sends are the whole of what a write is", () => {
  const state = withDraftText(tabTo(withDraftText(startNewRowFor(), TABLE, "3"), TABLE), TABLE, "Alan");
  assert.deepEqual(
    draftValues(state, TABLE),
    { id: { type: "text", value: "3" }, name: { type: "text", value: "Alan" } },
    "both request builders read this, so no column named here is a column the engine writes",
  );
  assert.equal(draftValues(createRowEditingState(), TABLE), null);
  assert.equal(draftValues(startNewRowFor(), TABLE), null);
});

test("an explicit NULL is a value the write sends, and one already NULL is not a write", () => {
  const empty = createRowEditingState();
  assert.equal(withDraftNull(empty, TABLE), empty, "no draft, no change");

  const nulled = withDraftNull(storedDraft(1), TABLE);
  assert.equal(nulled.draft?.values.name, null, "the current column is marked NULL");
  assert.equal(draftText(nulled, TABLE, 1), "", "a NULL shows as the editor's empty box");
  assert.deepEqual(
    buildUpdateRequest(nulled, TABLE),
    {
      table: "people",
      values: { name: { type: "null" } },
      anchor: {
        id: { type: "integer", value: "1" },
        name: { type: "text", value: "Ada" },
      },
    },
    "an explicit NULL is a value the write sends, guarded by the value the row held",
  );

  const alreadyNull = storedDraft(2, 1);
  assert.equal(
    buildUpdateRequest(withDraftNull(alreadyNull, TABLE), TABLE),
    null,
    "a NULL left as it already is changes nothing, like an unchanged text value",
  );
  assert.equal(hasPendingChange(withDraftNull(alreadyNull, TABLE), TABLE), false);
  assert.deepEqual(
    confirmDraft(withDraftNull(alreadyNull, TABLE), TABLE),
    { end: "closed" },
    "nothing to send closes the editor",
  );

  const overText = withDraftNull(withDraftText(storedDraft(1), TABLE, "Ada Lovelace"), TABLE);
  assert.equal(hasPendingChange(overText, TABLE), true, "the explicit NULL replaces the text");
  assert.deepEqual(buildUpdateRequest(overText, TABLE)?.values, { name: { type: "null" } });

  const retyped = withDraftText(withDraftNull(storedDraft(1), TABLE), TABLE, "Grace");
  assert.deepEqual(
    buildUpdateRequest(retyped, TABLE)?.values,
    { name: { type: "text", value: "Grace" } },
    "a NULL then text is the text: the last thing typed wins",
  );

  assert.deepEqual(
    buildUpdateRequest(withDraftNull(storedDraft(0), TABLE), TABLE)?.values,
    { id: { type: "null" } },
    "the grid does not decide nullability: a NOT NULL column still sends NULL and the engine's error is what the user sees",
  );
});

test("a new row can be inserted with an explicit NULL in a nullable column", () => {
  let state = startNewRowFor();
  state = tabTo(state, TABLE);
  state = tabTo(state, TABLE);
  assert.equal(state.draft?.columnIndex, 2, "on the nullable score column");
  const nulled = withDraftNull(state, TABLE);
  assert.deepEqual(
    buildInsertRequest(nulled, TABLE),
    { table: "people", values: { score: { type: "null" } } },
    "NULL opens the insert, and the request is what the engine takes",
  );
});

test("Ctrl+arrows ask the open editor for a row jump or a column walk", () => {
  assert.equal(editorArrowStepFor({ key: "ArrowUp", altKey: false, ctrlKey: true, shiftKey: false }), "up");
  assert.equal(editorArrowStepFor({ key: "ArrowDown", altKey: false, ctrlKey: true, shiftKey: false }), "down");
  assert.equal(
    editorArrowStepFor({ key: "ArrowRight", altKey: false, ctrlKey: true, shiftKey: false }),
    "next",
    "the editor walks to the next column of the same row, the way Tab does",
  );
  assert.equal(
    editorArrowStepFor({ key: "ArrowLeft", altKey: false, ctrlKey: true, shiftKey: false }),
    "previous",
    "and back one column the way Shift+Tab does",
  );
  assert.equal(
    editorArrowStepFor({ key: "ArrowUp", altKey: false, ctrlKey: false, shiftKey: false }),
    null,
    "a plain arrow is the input's own caret move",
  );
  assert.equal(
    editorArrowStepFor({ key: "ArrowDown", altKey: false, ctrlKey: false, shiftKey: false }),
    null,
    "same for the end of the text",
  );
  assert.equal(
    editorArrowStepFor({ key: "ArrowLeft", altKey: false, ctrlKey: false, shiftKey: false }),
    null,
    "the caret walks one character, it does not move the editor",
  );
  assert.equal(
    editorArrowStepFor({ key: "ArrowDown", altKey: true, ctrlKey: true, shiftKey: false }),
    null,
    "AltGr types, it does not navigate",
  );
  assert.equal(
    editorArrowStepFor({ key: "ArrowDown", altKey: false, ctrlKey: true, shiftKey: true }),
    null,
    "Shift keeps extending the selection",
  );
  assert.equal(
    editorArrowStepFor({ key: "ArrowLeft", altKey: false, ctrlKey: true, shiftKey: true }),
    null,
    "a Ctrl+Shift+arrow selects, it does not walk the columns",
  );
});

test("a row jump lands on the same column one row away and stops at the page edges", () => {
  assert.equal(draftRowJump(createRowEditingState(), TABLE, ROWS, "down"), null, "with no draft there is no editor to move");
  const top = storedDraft(2, 0);
  assert.equal(draftRowJump(top, TABLE, ROWS, "up"), null, "the first row has nowhere above it");
  assert.deepEqual(draftRowJump(top, TABLE, ROWS, "down"), { rowIndex: 1, columnIndex: 2 });
  const bottom = storedDraft(1, 1);
  assert.deepEqual(draftRowJump(bottom, TABLE, ROWS, "up"), { rowIndex: 0, columnIndex: 1 });
  assert.equal(draftRowJump(bottom, TABLE, ROWS, "down"), null, "the last row has nowhere below it");
});

test("the new-row draft sits past the last row: a jump up lands on it, a jump down goes nowhere", () => {
  const fresh = startNewRowFor();
  assert.deepEqual(draftRowJump(fresh, TABLE, ROWS, "up"), { rowIndex: ROWS.length - 1, columnIndex: 0 });
  assert.equal(draftRowJump(fresh, TABLE, ROWS, "down"), null);
  const dropped = storedDraft(1, 0, TABLE, HUGE);
  assert.deepEqual(
    draftRowJump(dropped, TABLE, ROWS, "up"),
    { rowIndex: ROWS.length - 1, columnIndex: 1 },
    "a draft whose row the page no longer holds jumps from where it is drawn",
  );
  assert.equal(draftRowJump(dropped, TABLE, ROWS, "down"), null);
});
