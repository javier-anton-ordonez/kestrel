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
  cancelEdit,
  cancelNewRow,
  cellEditValue,
  cellText,
  clearSelection,
  createRowEditingState,
  deleteConfirmation,
  editorPlaceholder,
  filledColumnIndexes,
  hasPendingChange,
  isEditing,
  isSelected,
  isWritable,
  nextFilledColumn,
  newRowText,
  openCell,
  pageServed,
  startNewRow,
  toggleRow,
  toggleSelectAll,
  unnamedRowMessage,
  withEditText,
  withNewRowText,
  writeFailed,
  writeNotSent,
  writeSettled,
  writeStarted,
  writeSucceeded,
} from "./rowEditing.ts";
import type { SchemaObject, TableCell } from "./types.ts";

const TABLE: Pick<SchemaObject, "name" | "kind" | "columns" | "primaryKey"> = {
  name: "people",
  kind: "table",
  columns: [
    { name: "id", dataType: "INTEGER", nullable: false },
    { name: "name", dataType: "TEXT", nullable: false },
    { name: "score", dataType: "REAL", nullable: true },
  ],
  primaryKey: ["id"],
};

const KEYLESS: Pick<SchemaObject, "name" | "kind" | "columns" | "primaryKey"> = {
  name: "readings",
  kind: "table",
  columns: [
    { name: "label", dataType: "TEXT", nullable: false },
    { name: "value", dataType: "REAL", nullable: true },
  ],
  primaryKey: [],
};

const VIEW: Pick<SchemaObject, "name" | "kind" | "columns" | "primaryKey"> = {
  ...TABLE,
  name: "people_view",
  kind: "view",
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

const ROWS: TableCell[][] = [ADA, GRACE];

/** The connection and table the grid serves in these tests. */
const KEY = "conn-1/people";
const OTHER_KEY = "conn-2/people";

function startNewRowFor(key = KEY) {
  return startNewRow(createRowEditingState(), key);
}

function editing(cell: TableCell, rowIndex = 0, columnIndex = 0) {
  return openCell(
    createRowEditingState(),
    { rowIndex, columnIndex },
    cell,
  );
}

test("a cell's wire value repeats its own tag, never a re-typed number", () => {
  assert.deepEqual(cellEditValue(ADA[0]), { type: "integer", value: "1" });
  assert.deepEqual(cellEditValue(ADA[2]), { type: "real", value: "1.5" });
  assert.deepEqual(cellEditValue(GRACE[2]), { type: "null" });
  // A value above 2^53 keeps every digit on the way to the backend.
  assert.deepEqual(cellEditValue(HUGE[0]), {
    type: "integer",
    value: "9007199254740993",
  });
  assert.deepEqual(cellEditValue(HUGE[2]), { type: "real", value: "NaN" });
  assert.equal(cellEditValue(undefined), null);
});

test("a binary cell is not sent, so it cannot be written back as its length", () => {
  const blob: TableCell = { type: "blob", value: { byteLength: 12 } };
  assert.equal(cellEditValue(blob), null);
  assert.equal(cellText(blob), "<blob: 12 bytes>");
});

test("a NULL cell opens as an empty editor that says so", () => {
  assert.equal(editorPlaceholder(GRACE[2]), "NULL");
  assert.equal(editorPlaceholder(ADA[1]), "");
  const opened = editing(GRACE[2], 1, 2);
  assert.equal(opened.edit.draft, "", "NULL never opens as the text NULL");
  assert.equal(cellText(GRACE[2]), "NULL", "but it is shown as NULL");
});

test("a view offers no write at all", () => {
  assert.equal(isWritable(TABLE), true);
  assert.equal(isWritable(VIEW), false);
  assert.equal(canEditCell(TABLE, ADA, 0), true);
  assert.equal(canEditCell(VIEW, ADA, 0), false);
  const blob: TableCell = { type: "blob", value: { byteLength: 3 } };
  assert.equal(
    canEditCell(TABLE, [blob, ADA[1], ADA[2]], 0),
    false,
    "a binary cell stays readable but is not editable",
  );
});

test("the anchor is the primary key, and every column when there is none", () => {
  assert.deepEqual(anchorFor(TABLE, ADA), { id: { type: "integer", value: "1" } });
  assert.deepEqual(anchorFor(KEYLESS, [ADA[1], ADA[2]]), {
    label: { type: "text", value: "Ada" },
    value: { type: "real", value: "1.5" },
  });
  // A row the grid cannot name is refused instead of anchored on less than it is.
  const blob: TableCell = { type: "blob", value: { byteLength: 3 } };
  assert.equal(anchorFor(TABLE, [blob, ADA[1], ADA[2]]), null);
});

test("the update request names the row by its key and writes one column", () => {
  const state = withEditText(editing(ADA[1], 0, 1), "Ada Lovelace");
  assert.deepEqual(buildUpdateRequest(state, TABLE, ADA, 0), {
    table: "people",
    values: { name: { type: "text", value: "Ada Lovelace" } },
    anchor: { id: { type: "integer", value: "1" } },
  });
});

test("an emptied editor writes nothing, so the column keeps its value", () => {
  const nullEdited = editing(GRACE[2], 1, 2);
  assert.equal(
    buildUpdateRequest(nullEdited, TABLE, GRACE, 1),
    null,
    "a NULL the user left alone is not overwritten with an empty string",
  );
  const cleared = withEditText(editing(ADA[1]), "");
  assert.equal(
    buildUpdateRequest(cleared, TABLE, ADA, 0),
    null,
    "a cell emptied back to nothing sends no column at all",
  );
});

test("a retyped number is sent as text, for the backend to read as the column", () => {
  const state = withEditText(editing(ADA[2], 0, 2), "9");
  const request = buildUpdateRequest(state, TABLE, ADA, 0);
  assert.deepEqual(request?.values, { score: { type: "text", value: "9" } });
  // The grid reported an integer and the user typed a number, so the value could
  // travel either way; the tag it leaves with is text and the column's declared
  // type is the only thing that decides what it becomes.
  const retagged = withEditText(editing(ADA[0], 0, 0), "7");
  assert.deepEqual(buildUpdateRequest(retagged, TABLE, ADA, 0)?.values, {
    id: { type: "text", value: "7" },
  });
});

test("an update is only built for the row the editor is on", () => {
  const state = withEditText(editing(ADA[1]), "changed");
  assert.equal(buildUpdateRequest(state, TABLE, GRACE, 1), null);
  assert.equal(buildUpdateRequest(createRowEditingState(), TABLE, ADA, 0), null);

  // A NULL outside the key is no obstacle: the anchor only needs the key, so the
  // row is still addressable and the edit still lands.
  const withNull = [ADA[0], ADA[1], { type: "null" } as TableCell];
  const request = buildUpdateRequest(state, TABLE, withNull, 0);
  assert.deepEqual(request?.anchor, { id: { type: "integer", value: "1" } });
});

test("cancelling an editor keeps the rows and the selection", () => {
  const state = withEditText(editing(ADA[1]), "changed");
  const selected = toggleRow(withEditText(state, "changed"), 1);
  const cancelled = cancelEdit(selected);
  assert.equal(cancelled.edit.target, null);
  assert.deepEqual(cancelled.selected, [1]);
  assert.equal(isEditing(cancelled, { rowIndex: 0, columnIndex: 1 }), false);
});

test("a failed write keeps the draft and shows the engine's own words", () => {
  const state = withEditText(editing(ADA[1], 0, 1), "Ada Lovelace");
  const started = writeStarted(state);
  assert.equal(started.busy, true);
  assert.equal(started.edit.saving, true);
  const failed = writeFailed(
    started,
    "sqlite: UNIQUE constraint failed: people.name",
  );
  assert.equal(failed.busy, false);
  assert.equal(failed.edit.saving, false);
  assert.equal(failed.edit.draft, "Ada Lovelace", "the typing is still wanted");
  assert.equal(
    failed.edit.error,
    "sqlite: UNIQUE constraint failed: people.name",
  );
  assert.equal(isEditing(failed, { rowIndex: 0, columnIndex: 1 }), true);
});

test("a write the engine refuses leaves the grid writable again", () => {
  // The delete path has no editor to write a failure into, so it can only settle
  // the write: anything else leaves `busy` set and every control in the grid
  // disabled for the rest of the session.
  const deleted = writeSettled(writeStarted(toggleRow(createRowEditingState(), 1)));
  assert.equal(deleted.busy, false);
  assert.deepEqual(deleted.selected, [1], "the selection is not the write's business");
  assert.deepEqual(buildDeleteRequest(deleted, TABLE, ROWS)?.anchors, [
    { id: { type: "integer", value: "2" } },
  ]);

  // The three commands share the transitions, so a refusal of any of them ends
  // the same way — this is the asymmetry that survived review untested.
  for (const refused of [
    writeFailed(writeStarted(createRowEditingState()), "sqlite: FOREIGN KEY constraint failed"),
    writeSettled(writeStarted(createRowEditingState())),
  ]) {
    assert.equal(refused.busy, false);
    assert.equal(refused.edit.saving, false);
  }
});

test("a write that never started does not claim the grid was busy", () => {
  const state = withEditText(editing(ADA[1], 0, 1), "Ada Lovelace");
  const notSent = writeNotSent(state, unnamedRowMessage("update"));
  assert.equal(notSent.busy, false, "nothing was started, so nothing is in flight");
  assert.equal(notSent.edit.saving, false);
  assert.equal(notSent.edit.draft, "Ada Lovelace");
  assert.equal(isEditing(notSent, { rowIndex: 0, columnIndex: 1 }), true);
});

test("a write that landed closes the editor, drops the selection and reloads", () => {
  const state = toggleRow(withEditText(editing(ADA[1]), "changed"), 1);
  const done = writeSucceeded(writeStarted(state), "stored-row");
  assert.equal(done.reload, true);
  assert.equal(done.state.edit.target, null);
  assert.deepEqual(done.state.selected, []);
  assert.equal(done.state.busy, false);
});

test("a new row starts empty and only carries what was typed", () => {
  const started = startNewRowFor();
  assert.deepEqual(started.newRow, { values: {}, columnIndex: 0, key: KEY });
  assert.equal(
    buildInsertRequest(started, TABLE),
    null,
    "an all-empty row is not a row",
  );
  const typed = withNewRowText(started, TABLE, "Edsger");
  assert.deepEqual(buildInsertRequest(typed, TABLE), {
    table: "people",
    values: { id: { type: "text", value: "Edsger" } },
  });
  const cleared = withNewRowText(typed, TABLE, "");
  assert.equal(buildInsertRequest(cleared, TABLE), null);
});

test("a new row's cell shows what was typed, and a cleared cell reads back empty", () => {
  const started = startNewRowFor();
  assert.equal(newRowText(started, TABLE, 0), "");
  // Typing lands on the column the editor is on, and reads back from that same
  // column: the row has one editor, so the text has exactly one home.
  const typed = withNewRowText(started, TABLE, "Alan");
  assert.equal(newRowText(typed, TABLE, 0), "Alan");
  assert.equal(newRowText(typed, TABLE, 1), "", "another column is not this one's text");
  const cleared = withNewRowText(typed, TABLE, "");
  assert.equal(newRowText(cleared, TABLE, 0), "");
  assert.equal(buildInsertRequest(cleared, TABLE), null, "clearing it leaves nothing to insert");
  assert.equal(newRowText(typed, TABLE, 9), "", "a column that does not exist holds nothing");
  assert.equal(newRowText(cancelNewRow(typed), TABLE, 0), "");
});

test("Enter walks the filled columns of a new row and inserts when none is left", () => {
  let state = startNewRowFor();
  state = withNewRowText(state, TABLE, "3");
  state = { ...state, newRow: { ...state.newRow!, columnIndex: 1 } };
  assert.equal(
    nextFilledColumn(state, TABLE),
    null,
    "nothing typed after this column: Enter inserts",
  );
  state = withNewRowText(state, TABLE, "Alan");
  assert.deepEqual(Object.keys(state.newRow!.values), ["id", "name"]);
  assert.equal(nextFilledColumn(state, TABLE), null, "on the last filled column");
  const onEmptyColumn = { ...state, newRow: { ...state.newRow!, columnIndex: 2 } };
  assert.equal(
    nextFilledColumn(onEmptyColumn, TABLE),
    null,
    "an empty column past the last value inserts instead of jumping backwards",
  );
  assert.deepEqual(buildInsertRequest(onEmptyColumn, TABLE)?.values, {
    id: { type: "text", value: "3" },
    name: { type: "text", value: "Alan" },
  });

  // A value further right than the current column is where Enter goes next.
  const typedId = withNewRowText(startNewRowFor(), TABLE, "3");
  const typedScore = withNewRowText(
    { ...typedId, newRow: { ...typedId.newRow!, columnIndex: 2 } },
    TABLE,
    "4.5",
  );
  assert.deepEqual(filledColumnIndexes(typedScore, TABLE), [0, 2]);
  assert.equal(
    nextFilledColumn({ ...typedScore, newRow: { ...typedScore.newRow!, columnIndex: 0 } }, TABLE),
    2,
    "Enter moves to the next value holding one",
  );
});

test("opening a stored cell abandons a half-typed new row", () => {
  const state = withNewRowText(startNewRowFor(), TABLE, "half");
  const opened = openCell(state, { rowIndex: 0, columnIndex: 1 }, ADA[1]);
  assert.equal(opened.newRow, null);
  assert.equal(opened.edit.draft, "Ada");
  assert.equal(buildInsertRequest(opened, TABLE), null);
});

test("cancelling a new row discards what was typed into it", () => {
  const state = withNewRowText(startNewRowFor(), TABLE, "half");
  const cancelled = cancelNewRow(state);
  assert.equal(cancelled.newRow, null);
  assert.equal(buildInsertRequest(cancelled, TABLE), null);
});

test("opening a new row again does not restart the one already being filled", () => {
  let state = withNewRowText(startNewRowFor(), TABLE, "half");
  state = { ...state, newRow: { ...state.newRow!, columnIndex: 1 } };
  const again = startNewRow(state, OTHER_KEY);
  assert.equal(again.newRow?.key, KEY, "another click is not a re-stamp of a live row's identity");
  assert.equal(newRowText(again, TABLE, 0), "half", "the typing is still there");
  assert.equal(again.newRow?.columnIndex, 1, "the editor stays on the column it was on");
  assert.deepEqual(buildInsertRequest(again, TABLE), {
    table: "people",
    values: { id: { type: "text", value: "half" } },
  });
});

test("a served page keeps the row being filled, whatever page it is", () => {
  let state = withNewRowText(startNewRowFor(), TABLE, "half");
  state = { ...state, newRow: { ...state.newRow!, columnIndex: 1 } };
  state = toggleRow(state, 0);

  // A refresh, a re-sort, a filter or a page-size change all arrive here as the
  // same connection and table, and none of them is about the rows the draft and
  // the selection were opened on: those are page-relative and go.
  const reloaded = pageServed(state, KEY);
  assert.equal(newRowText(reloaded, TABLE, 0), "half", "the typing survives a reload");
  assert.equal(reloaded.newRow?.columnIndex, 1, "and so does the column it was on");
  assert.deepEqual(buildInsertRequest(reloaded, TABLE), {
    table: "people",
    values: { id: { type: "text", value: "half" } },
  });
  assert.deepEqual(reloaded.selected, [], "a ticked row index means nothing here");
  assert.equal(reloaded.edit.target, null, "nor does an editor on a row of that page");
  // Repeating it is idempotent, so a second reload cannot lose the row either.
  assert.deepEqual(pageServed(reloaded, KEY).newRow, reloaded.newRow);

  const edited = pageServed(withEditText(editing(ADA[1]), "changed"), KEY);
  assert.equal(edited.edit.draft, "", "a stored cell's draft describes a row of the old page");
});

test("a page of another connection or table drops the row being filled", () => {
  const typed = withNewRowText(startNewRowFor(), TABLE, "half");
  assert.equal(pageServed(typed, OTHER_KEY).newRow, null);
  assert.equal(pageServed(typed, "conn-1/others").newRow, null);
  assert.equal(buildInsertRequest(pageServed(typed, OTHER_KEY), TABLE), null);

  // Nothing pending means nothing to lose, whichever page arrives.
  assert.deepEqual(pageServed(createRowEditingState(), OTHER_KEY).newRow, null);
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
  assert.deepEqual(
    pageServed(inFlight, KEY).selected,
    [],
    "the rest of the reset still applies once the caller lets it",
  );

  assert.equal(writeSucceeded(inFlight, "stored-row").state.busy, false);
  assert.equal(writeSettled(inFlight).busy, false);
});

test("a write about stored rows leaves the row being filled alone", () => {
  let pending = withNewRowText(startNewRowFor(), TABLE, "half");
  pending = { ...pending, newRow: { ...pending.newRow!, columnIndex: 1 } };
  const state = toggleRow(pending, 1);

  // Deleting a row the draft never named: the reload the delete asks for is the
  // page those deleted rows were on, and it still serves the draft's own table.
  const deleted = writeSucceeded(writeStarted(state), "stored-row");
  assert.deepEqual(deleted.state.selected, [], "the deleted rows are gone from the page");
  assert.equal(newRowText(deleted.state, TABLE, 0), "half", "the typing the user wants stays");
  assert.equal(deleted.state.newRow?.columnIndex, 1, "and the column it was on");
  assert.deepEqual(buildInsertRequest(pageServed(deleted.state, KEY), TABLE), {
    table: "people",
    values: { id: { type: "text", value: "half" } },
  });

  // An update of a stored row is the same case: the write was not about the draft.
  const updated = writeSucceeded(writeStarted(state), "stored-row");
  assert.equal(newRowText(updated.state, TABLE, 0), "half");

  // Only the insert consumes it — those values became the row they were about.
  assert.equal(writeSucceeded(writeStarted(state), "insert").state.newRow, null);
});

test("a new row opens again once the pending one is confirmed or abandoned", () => {
  const typed = withNewRowText(startNewRowFor(), TABLE, "3");
  const confirmed = writeSucceeded(writeStarted(typed), "insert").state;
  assert.deepEqual(startNewRow(confirmed, KEY).newRow, { values: {}, columnIndex: 0, key: KEY });

  const abandoned = cancelNewRow(typed);
  assert.deepEqual(startNewRow(abandoned, KEY).newRow, { values: {}, columnIndex: 0, key: KEY });
  assert.equal(buildInsertRequest(startNewRow(abandoned, KEY), TABLE), null, "it starts empty");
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
  const blob: TableCell = { type: "blob", value: { byteLength: 4 } };
  assert.equal(
    buildDeleteRequest(state, TABLE, [ADA, [blob, GRACE[1], GRACE[2]]]),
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
});

test("a confirmation whose request cannot be built stops offering the action", () => {
  // The dialog stays open — `deleteError` renders nowhere else — but the rows it
  // named cannot be named, so a second press would build the same absent
  // request. What the dialog is offering has to be visible in the dialog.
  const state = toggleRow(createRowEditingState(), 0);
  const blob: TableCell = { type: "blob", value: { byteLength: 4 } };
  const rows = [[blob, GRACE[1], GRACE[2]]];
  assert.equal(
    buildDeleteRequest(state, TABLE, rows),
    null,
    "the row cannot be named, so there is no request",
  );
  assert.match(
    unnamedRowMessage("delete"),
    /Nothing was deleted\./,
    "and the dialog says the confirmed outcome is an unchanged table",
  );
});

test("a write that could not be built says so instead of failing silently", () => {
  const state = withEditText(editing(ADA[1], 0, 1), "Ada Lovelace");
  assert.notEqual(buildUpdateRequest(state, TABLE, ADA, 0), null);
  const refused = writeNotSent(state, unnamedRowMessage("update"));
  assert.equal(refused.edit.draft, "Ada Lovelace", "the typing is still wanted");
  assert.match(refused.edit.error ?? "", /^Nothing was saved\./);
  assert.equal(isEditing(refused, { rowIndex: 0, columnIndex: 1 }), true);
  assert.match(
    unnamedRowMessage("delete"),
    /^Nothing was deleted\./,
    "the confirmed outcome is named, not left to be guessed",
  );
});

test("the update refusal names the causes it can actually have", () => {
  const message = unnamedRowMessage("update");
  // The editor is open on the row it refuses to write, so a row that is "no
  // longer on this page" is not a cause here — a stale column index is.
  assert.doesNotMatch(message, /no longer on this page/, message);
  assert.match(message, /table changed/, message);

  // Both remaining causes really do reach that message.
  const stale = withEditText(editing(ADA[1], 0, 1), "renamed");
  assert.equal(
    buildUpdateRequest(stale, { ...TABLE, columns: [TABLE.columns[0]] }, ADA, 0),
    null,
    "a column that is no longer at the editor's index cannot be written",
  );
  const blob: TableCell = { type: "blob", value: { byteLength: 4 } };
  const keyless = withEditText(editing(ADA[2], 0, 1), "3.5");
  assert.equal(
    buildUpdateRequest(keyless, KEYLESS, [blob, GRACE[2]], 0),
    null,
    "a keyless row holding a binary cell cannot be anchored on at all",
  );
});

test("a draft that changes nothing is no change to report", () => {
  const cleared = withEditText(editing(ADA[1]), "");
  assert.equal(hasPendingChange(cleared), false, "an emptied editor leaves the column alone");
  assert.equal(buildUpdateRequest(cleared, TABLE, ADA, 0), null);

  // Opening a cell and pressing Enter types nothing, so there is no request: an
  // UPDATE storing the value the row already holds would fire the table's
  // triggers and bump its rowversion for nothing.
  const untouched = editing(ADA[1]);
  assert.equal(untouched.edit.draft, "Ada");
  assert.equal(hasPendingChange(untouched), false);
  assert.equal(
    buildUpdateRequest(untouched, TABLE, ADA, 0),
    null,
    "Enter on an unchanged cell writes nothing",
  );
  assert.equal(
    buildUpdateRequest(withEditText(cleared, "Ada"), TABLE, ADA, 0),
    null,
    "typing the stored value back over a cleared editor is still not a change",
  );

  // Any difference at all is a change, and a NULL that opened empty has nothing
  // stored to be equal to.
  assert.equal(hasPendingChange(withEditText(untouched, "Ada Lovelace")), true);
  assert.notEqual(buildUpdateRequest(withEditText(untouched, "Ada Lovelace"), TABLE, ADA, 0), null);
  const nullCell = editing(GRACE[2], 1, 2);
  assert.equal(hasPendingChange(nullCell), false);
  assert.equal(hasPendingChange(withEditText(nullCell, "text")), true);
});
