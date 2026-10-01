// Row-editing state tests — the pure module (`rowEditing.ts`), no webview.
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
  draftSwitchConfirmation,
  draftText,
  draftValues,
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
  sameValues,
  startNewRow,
  toggleRow,
  toggleSelectAll,
  unnamedRowMessage,
  walkableColumnIndexes,
  withDraftColumn,
  withDraftText,
  writeFailed,
  writeNotSent,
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
    { name: "id", dataType: "INTEGER", nullable: false },
    { name: "name", dataType: "TEXT", nullable: false },
    { name: "score", dataType: "REAL", nullable: true },
  ],
  primaryKey: ["id"],
};

const KEYLESS: Object_ = {
  name: "readings",
  kind: "table",
  columns: [
    { name: "label", dataType: "TEXT", nullable: false },
    { name: "value", dataType: "REAL", nullable: true },
  ],
  primaryKey: [],
};

const VIEW: Object_ = { ...TABLE, name: "people_view", kind: "view" };

/** A table with a binary column between two writable ones. */
const WITH_BLOB: Object_ = {
  name: "assets",
  kind: "table",
  columns: [
    { name: "id", dataType: "INTEGER", nullable: false },
    { name: "label", dataType: "TEXT", nullable: true },
    { name: "bytes", dataType: "BLOB", nullable: true },
    { name: "note", dataType: "TEXT", nullable: true },
  ],
  primaryKey: ["id"],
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
  // A value above 2^53 keeps every digit on the way to the backend.
  assert.deepEqual(cellEditValue(HUGE[0]), { type: "integer", value: "9007199254740993" });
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
  // A row the grid cannot name is refused instead of anchored on less than it is.
  assert.equal(anchorFor(TABLE, [ASSET[2], ADA[1], ADA[2]]), null);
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
  // The row is one write, not a write per column: what walking accumulates is a
  // request, and what sends it is the confirmation, not the walk.
  assert.deepEqual(buildInsertRequest(state, TABLE)?.values, {
    id: { type: "text", value: "3" },
    name: { type: "text", value: "Alan" },
  });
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

  // A row that does not exist yet has reported no cell, so nothing is known to
  // refuse what is typed and every column is walked.
  assert.deepEqual(walkableColumnIndexes(startNewRowFor(WITH_BLOB), WITH_BLOB), [0, 1, 2, 3]);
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
    anchor: { id: { type: "integer", value: "1" } },
  });
  // The tag is the grid's, not a re-typing: the backend reads it as the column.
  assert.deepEqual(buildUpdateRequest(withDraftText(storedDraft(0), TABLE, "7"), TABLE)?.values, {
    id: { type: "text", value: "7" },
  });
  assert.deepEqual(buildUpdateRequest(withDraftText(storedDraft(0, 1), TABLE, "8"), TABLE)?.anchor, {
    id: { type: "integer", value: "2" },
  });
});

test("the columns nobody touched stay out of the write", () => {
  // One column typed: the other two are not in the payload, so the engine keeps
  // what it holds and fires no trigger for them.
  const oneColumn = withDraftText(storedDraft(1), TABLE, "Ada Lovelace");
  assert.deepEqual(Object.keys(buildUpdateRequest(oneColumn, TABLE)?.values ?? {}), ["name"]);

  // Typed back to what the row holds is not a change at all: an UPDATE for it
  // would bump a rowversion to store what it already had.
  assert.equal(hasPendingChange(withDraftText(storedDraft(1), TABLE, "Ada"), TABLE), false);
  assert.equal(buildUpdateRequest(withDraftText(storedDraft(1), TABLE, "Ada"), TABLE), null);

  // Emptied is "leave this column alone", not "store an empty string" — which is
  // also why the grid cannot write a NULL (KES-28 is that affordance).
  const emptied = withDraftText(storedDraft(1), TABLE, "");
  assert.equal(buildUpdateRequest(emptied, TABLE), null);
  assert.equal(emptied.draft?.values.name, undefined, "an emptied column is not a value");

  // A NULL opened empty and left alone stays out; typed into, it is a write.
  const nullCell = storedDraft(2, 1);
  assert.equal(hasPendingChange(nullCell, TABLE), false);
  assert.deepEqual(buildUpdateRequest(withDraftText(nullCell, TABLE, "text"), TABLE)?.values, {
    score: { type: "text", value: "text" },
  });

  // A column the table no longer has is not a column the write can name.
  const renamed = withDraftText(storedDraft(1), TABLE, "Ada Lovelace");
  assert.equal(buildUpdateRequest(renamed, { ...TABLE, columns: [TABLE.columns[0]] }), null);
  assert.equal(hasPendingChange(renamed, TABLE), true, "the draft still holds what was typed");
});

test("a draft that sends nothing closes without a write", () => {
  assert.equal(buildUpdateRequest(storedDraft(1), TABLE), null, "opened and untouched");
  assert.equal(buildInsertRequest(storedDraft(1), TABLE), null, "an edit is never an insert");
  assert.equal(buildInsertRequest(startNewRowFor(), TABLE), null, "an empty new row is not a row");
  // The one thing an edit must never build is an insert.
  assert.equal(buildInsertRequest(withDraftText(storedDraft(1), TABLE, "x"), TABLE), null);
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

  // An edit from its last column sends the same single update, anchored to its row.
  const edit = tabTo(withDraftText(storedDraft(0), TABLE, "9"), TABLE);
  assert.deepEqual(confirmDraft(edit, TABLE), {
    write: "update",
    request: {
      table: "people",
      values: { id: { type: "text", value: "9" } },
      anchor: { id: { type: "integer", value: "1" } },
    },
  });

  // Nothing to send closes the editor; something to send that cannot be named is
  // refused out loud rather than closed over.
  assert.deepEqual(confirmDraft(storedDraft(1), TABLE), { end: "closed" });
  assert.deepEqual(confirmDraft(startNewRowFor(), TABLE), { end: "closed" });
  const keyless = withDraftText(storedDraft(0, 0, KEYLESS, [ADA[1], ASSET[2]]), KEYLESS, "measured");
  const refused = confirmDraft(keyless, KEYLESS);
  assert.equal(refused !== null && "end" in refused && refused.end, "refused");
  assert.match(
    refused !== null && "end" in refused && refused.end === "refused" ? refused.message : "",
    /Nothing was saved\./,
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

  // A new row has nothing of its own to show, and its binary column has no cell.
  const fresh = startNewRowFor(WITH_BLOB);
  assert.equal(draftText(fresh, WITH_BLOB, 3), "");
  assert.deepEqual(draftOriginalCell(fresh, WITH_BLOB, 2), undefined);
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
  assert.deepEqual(request?.anchor, { id: { type: "integer", value: "1" } });

  // Every read the grid can make: another page, another order, another filter, a
  // refresh, a page-size change. The draft survives them, and so does its anchor.
  for (const served of [pageServed(state, KEY), pageServed(pageServed(state, KEY), KEY)]) {
    assert.deepEqual(buildUpdateRequest(served, TABLE), request);
  }
  assert.deepEqual(
    buildUpdateRequest(pageServed(state, KEY), TABLE)?.values,
    { name: { type: "text", value: "Ada Lovelace" } },
    "the typed value is a column name, so a new page cannot invalidate it either",
  );

  // The row moved to another page: the write still names row 1, never row 0 or 2,
  // and the editor follows that same row rather than staying at the index.
  const moved = pageServed(state, KEY);
  assert.equal(draftIsAt(moved, TABLE, ADA), true, "the row it is about is still recognisable");
  assert.deepEqual(buildUpdateRequest(moved, TABLE)?.anchor, { id: { type: "integer", value: "1" } });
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

  // An edit draft is no different: it keeps its anchor and its typed values.
  const edited = pageServed(withDraftText(storedDraft(1), TABLE, "renamed"), KEY);
  assert.equal(edited.draft?.kind, "stored");
  assert.notEqual(buildUpdateRequest(edited, TABLE), null);
});

test("another table or connection drops the draft, and says that it did", () => {
  const typed = withDraftText(startNewRowFor(), TABLE, "half");
  assert.equal(draftDroppedNotice(typed, KEY), null, "the same table keeps the draft");
  assert.equal(pageServed(typed, KEY).draft?.kind, "new");
  assert.equal(pageServed(typed, OTHER_KEY).draft, null);
  assert.equal(pageServed(typed, "conn-1/others").draft, null);
  assert.equal(buildInsertRequest(pageServed(typed, OTHER_KEY), TABLE), null);

  // The notice is asked before the drop, while the typed text is still there to be
  // measured — afterwards there would be nothing left to measure it with.
  const notice = draftDroppedNotice(typed, OTHER_KEY);
  assert.match(notice ?? "", /^Nothing was inserted\./);
  assert.match(notice ?? "", /Another table or connection/);

  const editNotice = draftDroppedNotice(withDraftText(storedDraft(1), TABLE, "renamed"), OTHER_KEY);
  assert.match(editNotice ?? "", /^Nothing was saved\./);

  // It goes by what is in the draft, not by what the table now showing would send:
  // the old table's columns are gone, and "nothing would have been written" is not
  // the question the notice answers — the question is what was thrown away.
  const undone = withDraftText(storedDraft(1), TABLE, "Ada");
  assert.equal(hasTypedText(undone), true, "it was edited, even back to the same text");
  assert.equal(hasPendingChange(undone, TABLE), false, "though it would have sent nothing");

  // A draft with nothing in it loses nothing, so nothing is said about it.
  assert.equal(draftDroppedNotice(startNewRowFor(), OTHER_KEY), null);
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

  // Only a new row is protected this way: starting a new row over an edit is the
  // switch the grid asks about first, and by then the confirm is the only thing
  // between the two drafts.
  const edited = withDraftText(storedDraft(1), TABLE, "renamed");
  assert.equal(startNewRow(edited, KEY, TABLE).draft?.kind, "new");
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

  // Nothing to lose, nothing to ask about: the control is not allowed to nag.
  assert.equal(hasPendingChange(storedDraft(1), TABLE), false);
  assert.equal(hasPendingChange(withDraftText(storedDraft(1), TABLE, "renamed"), TABLE), true);
  assert.equal(hasPendingChange(startNewRowFor(), TABLE), false);
});

test("a write ends the draft it describes, and only that one", () => {
  const newRow = withDraftText(startNewRowFor(), TABLE, "3");
  assert.equal(writeSucceeded(writeStarted(newRow), "insert").state.draft, null);

  const edited = withDraftText(storedDraft(1), TABLE, "renamed");
  assert.equal(writeSucceeded(writeStarted(edited), "update").state.draft, null);

  // A delete is about other rows: the draft goes on being filled.
  const deleted = writeSucceeded(writeStarted(toggleRow(newRow, 0)), "delete", [
    { id: { type: "integer", value: "1" } },
  ]);
  assert.deepEqual(draftText(deleted.state, TABLE, 0), "3", "a new row survives a delete");
  assert.equal(deleted.state.draft?.columnIndex, 0);
  assert.deepEqual(deleted.state.selected, [], "the deleted rows are gone from the page");
  assert.equal(deleted.reload, true);

  // Unless the delete named the draft's own row: then the draft describes a row
  // that no longer exists, and keeping it would offer a write to nothing.
  const own = writeSucceeded(writeStarted(edited), "delete", [
    { id: { type: "integer", value: "2" } },
    { id: { type: "integer", value: "1" } },
  ]);
  assert.equal(own.state.draft, null);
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
  const notSent = writeNotSent(state, unnamedRowMessage("update"));
  assert.equal(notSent.busy, false, "nothing was started, so nothing is in flight");
  assert.equal(draftText(notSent, TABLE, 1), "Ada Lovelace");
  assert.match(notSent.error ?? "", /^Nothing was saved\./);
  assert.equal(dismissError(notSent).error, null);
  assert.deepEqual(dismissError(notSent).draft, notSent.draft, "dismissing says nothing about the draft");
});

test("the update refusal names the cause it can actually have", () => {
  const message = unnamedRowMessage("update");
  assert.match(message, /^Nothing was saved\./, "the outcome is named, not left to be guessed");
  assert.doesNotMatch(message, /no longer on this page/, "the draft is anchored, not page-relative");

  // The cause is a row whose key cannot be named: a keyless row holding a binary
  // cell has no anchor at all, so the update cannot be built. The editor still opens
  // — the column being typed is writable — it just cannot be saved.
  const keyless = withDraftText(
    storedDraft(0, 0, KEYLESS, [ADA[1], ASSET[2]]),
    KEYLESS,
    "measured",
  );
  assert.equal(keyless.draft?.anchor, null, "the row cannot be named");
  assert.equal(hasPendingChange(keyless, KEYLESS), true, "but there is something to write");
  assert.equal(buildUpdateRequest(keyless, KEYLESS), null);
  assert.match(writeNotSent(keyless, message).error ?? "", /binary cell in its key/);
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

test("the delete confirmation states how many rows are named", () => {
  assert.deepEqual(deleteConfirmation(1), {
    title: "Delete rows",
    body: "Delete 1 row? This cannot be undone.",
    confirmLabel: "Delete row",
  });
  const many = deleteConfirmation(3);
  assert.match(many.body, /Delete 3 rows\?/);
  assert.equal(many.confirmLabel, "Delete 3 rows");
  // Nothing named is nothing to confirm, so the dialog is not opened at all
  // rather than asking to delete a row count of zero.
  assert.equal(askDeleteAllowed(0), false);
  assert.equal(askDeleteAllowed(1), true);
  assert.match(unnamedRowMessage("delete"), /^Nothing was deleted\./);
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
  // The grid gates its page-served reset on `busy`, so `pageServed` has to leave
  // `busy` alone — otherwise a read landing mid-write would end the write and
  // re-enable controls the engine is still busy with. Only a write's own
  // transition ends it.
  const inFlight = writeStarted(toggleRow(createRowEditingState(), 1));
  assert.equal(inFlight.busy, true);
  assert.equal(pageServed(inFlight, KEY).busy, true, "a reload is not the end of a write");
  assert.equal(pageServed(inFlight, OTHER_KEY).busy, true, "nor is a table switch");
  assert.deepEqual(pageServed(inFlight, KEY).selected, [], "the rest of the reset still applies");

  assert.equal(writeSucceeded(inFlight, "delete").state.busy, false);
  assert.equal(writeSettled(inFlight).busy, false);
});

test("the values a draft sends are the whole of what a write is", () => {
  // `draftValues` is what both request builders read, so one assertion here covers
  // insert and update: no column named is a column the engine is asked to write.
  const state = withDraftText(tabTo(withDraftText(startNewRowFor(), TABLE, "3"), TABLE), TABLE, "Alan");
  assert.deepEqual(draftValues(state, TABLE), {
    id: { type: "text", value: "3" },
    name: { type: "text", value: "Alan" },
  });
  assert.equal(draftValues(createRowEditingState(), TABLE), null);
  assert.equal(draftValues(startNewRowFor(), TABLE), null);
});