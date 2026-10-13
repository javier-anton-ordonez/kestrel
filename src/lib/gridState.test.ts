// Regression tests for the grid request state machine.
//
// Run with `npm test` (Node's built-in runner, type stripping enabled): the
// module under test is pure, so no browser, Vite or Svelte runtime is needed.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";

import type { FilterOperator, SchemaColumn, TablePage } from "./types";
import {
  DEFAULT_PAGE_SIZE,
  appliedFilters,
  appliedSort,
  applyFilterRequest,
  applySortRequest,
  buildPageRequest,
  clearFilterChips,
  clearFilterDraft,
  commitFilterDraft,
  createControls,
  createGridState,
  cycleSortRequest,
  openTable,
  pageCountFor,
  pageNumberFor,
  reconcileColumns,
  reconcileFilterDraftType,
  removeFilterChip,
  requestFailed,
  requestStarted,
  requestSucceeded,
  switchTable,
  withControls,
  withFilterDraft,
  withFilterValue,
  type GridViewState,
} from "./gridState.ts";

function page(overrides: Partial<TablePage> = {}): TablePage {
  return {
    columns: ["id", "name"],
    rows: [
      [
        { type: "integer", value: "1" },
        { type: "text", value: "one" },
      ],
    ],
    totalRows: 1_000,
    offset: 0,
    limit: DEFAULT_PAGE_SIZE,
    ...overrides,
  };
}

/** A grid with one successful page of 1,000 rows at 500 rows per page. */
function loadedGrid(): GridViewState {
  return requestSucceeded(requestStarted(createGridState(["id", "name"]), 1), page());
}

function columns(...specs: [string, string][]): SchemaColumn[] {
  return specs.map(([name, dataType]) => ({ name, dataType, nullable: true, binary: false }));
}

/** Point the composer at `column`+`operator`, type `value` and commit the chip. */
function withFilter(
  state: GridViewState,
  column: string,
  operator: FilterOperator,
  value: string,
): GridViewState {
  return commitFilterDraft(withFilterValue(withFilterDraft(state, { column, operator }), value));
}

/** A grid showing rows filtered by `name` containing `query`. */
function filteredGrid(query = "on"): GridViewState {
  const state = withFilter(createGridState(["id", "name"]), "name", "contains", query);
  return requestSucceeded(requestStarted(state, 1), page());
}

test("a successful response becomes the applied control set", () => {
  let state = withControls(createGridState(["id", "name"]), {
    sortColumn: "name",
    sortAscending: false,
    pageSize: 100,
  });
  state = withFilter(state, "name", "contains", "on");
  state = requestStarted(state, 1);
  state = requestSucceeded(state, page({ limit: 100, totalRows: 1_000 }));

  assert.equal(state.applied?.sortColumn, "name");
  assert.equal(state.applied?.sortAscending, false);
  assert.deepEqual(state.applied?.filters, [{ column: "name", operator: "contains", value: "on" }]);
  assert.equal(state.applied?.pageSize, 100);
  assert.equal(state.draft.sortColumn, "name");
  assert.deepEqual(state.draft.filters, [{ column: "name", operator: "contains", value: "on" }]);
  assert.equal(state.requestedPage, null);
  assert.equal(state.loading, false);
  assert.equal(state.error, null);
});

test("the footer page count comes from the loaded page limit, not the draft", () => {
  const state = loadedGrid();
  assert.equal(pageCountFor(state.page, state.draft.pageSize), 2);
  const pending = withControls(state, { pageSize: 1_000 });
  assert.equal(pageCountFor(pending.page, pending.draft.pageSize), 2);
});

test("a failed page-size change keeps the rows, the limit and the page count", () => {
  const loaded = loadedGrid();
  const failed = requestFailed(requestStarted(withControls(loaded, { pageSize: 1_000 }), 1), "locked");
  assert.equal(failed.page, loaded.page, "the old rows stay on screen");
  assert.equal(failed.draft.pageSize, 500, "the control rolled back");
  assert.equal(pageCountFor(failed.page, failed.draft.pageSize), 2);
  assert.equal(failed.requestedPage, null, "no pending target is left behind");
  assert.equal(failed.error, "locked");
});

test("a failed sort keeps the applied sort indicator", () => {
  const sorted = loadedGrid();
  const failed = requestFailed(
    requestStarted(withControls(sorted, { sortColumn: "name", sortAscending: true }), 1),
    "sort failed",
  );
  assert.equal(failed.draft.sortColumn, null, "the header shows no sort");
  assert.equal(failed.page, sorted.page);
  assert.equal(failed.error, "sort failed");
});

test("a failed filter commit restores the applied chips next to the filtered rows", () => {
  const filtered = filteredGrid("on");
  const typed = withFilter(filtered, "name", "contains", "zzz");
  assert.deepEqual(typed.draft.filters, [{ column: "name", operator: "contains", value: "zzz" }]);

  const failed = requestFailed(requestStarted(typed, 1), "query failed");
  assert.deepEqual(failed.draft.filters, [{ column: "name", operator: "contains", value: "on" }]);
  assert.deepEqual(appliedFilters(failed), [{ column: "name", operator: "contains", value: "on" }]);
  assert.equal(failed.filterDraft.value, "on", "the composer describes the rows on screen");
  assert.equal(failed.page, filtered.page, "the filtered rows stay on screen");
  assert.equal(failed.error, "query failed");
});

test("a failed first request has no rollback target and keeps the draft", () => {
  const failed = requestFailed(
    requestStarted(withControls(createGridState(["id", "name"]), { pageSize: 100 }), 1),
    "cannot open",
  );
  assert.equal(failed.page, null);
  assert.equal(failed.applied, null);
  assert.equal(failed.draft.pageSize, 100, "nothing was applied yet, nothing rolls back");
  assert.equal(failed.error, "cannot open");
});

test("page count and page number follow a server-side clamp", () => {
  const clamped = requestSucceeded(
    requestStarted(createGridState(["id", "name"]), 9),
    page({ totalRows: 1_000, offset: 500, limit: 500 }),
  );
  assert.equal(pageNumberFor(clamped.page as TablePage), 2);
  assert.equal(pageCountFor(clamped.page, clamped.draft.pageSize), 2);
  assert.equal(clamped.requestedPage, null);
});

test("buildPageRequest maps controls to a bounded request with filters", () => {
  const controls = createControls();
  const request = buildPageRequest("items", { ...controls, sortColumn: "name" }, 3);
  assert.deepEqual(request, {
    table: "items",
    offset: 1_000,
    limit: 500,
    sort: { column: "name", ascending: true },
    filters: [],
  });

  const withChips = buildPageRequest(
    "items",
    {
      ...controls,
      filters: [
        { column: "name", operator: "contains", value: "on" },
        { column: "id", operator: "isNull" },
      ],
    },
    1,
  );
  assert.deepEqual(withChips.filters, [
    { column: "name", operator: "contains", value: "on" },
    { column: "id", operator: "isNull" },
  ]);

  assert.equal(buildPageRequest("items", controls, 0).offset, 0, "a page below one is clamped");
});

test("the chips survive pagination, a re-sort and a page-size change", () => {
  const filtered = filteredGrid("on");
  const moved = withControls(filtered, { sortColumn: "id", sortAscending: false, pageSize: 100 });
  assert.deepEqual(moved.draft.filters, [{ column: "name", operator: "contains", value: "on" }]);

  const nextPage = requestSucceeded(requestStarted(moved, 2), page({ limit: 100, offset: 100 }));
  assert.deepEqual(nextPage.draft.filters, [{ column: "name", operator: "contains", value: "on" }]);
  assert.deepEqual(buildPageRequest("items", nextPage.draft, 2).filters, [
    { column: "name", operator: "contains", value: "on" },
  ]);
});

test("the list order does not depend on insertion, and the same identity replaces its chip", () => {
  const first = withFilter(
    withFilter(createGridState(["id", "name"]), "name", "contains", "on"),
    "id",
    "eq",
    "1",
  );
  const reordered = withFilter(
    withFilter(createGridState(["id", "name"]), "id", "eq", "1"),
    "name",
    "contains",
    "on",
  );
  assert.deepEqual(first.draft.filters, reordered.draft.filters, "canonical order, not insertion order");
  assert.deepEqual(
    buildPageRequest("items", first.draft, 1),
    buildPageRequest("items", reordered.draft, 1),
    "insertion order cannot change the request",
  );

  const replaced = withFilter(first, "name", "contains", "off");
  assert.deepEqual(replaced.draft.filters, [
    { column: "id", operator: "eq", value: "1" },
    { column: "name", operator: "contains", value: "off" },
  ], "the same (column, operator) is replaced, not duplicated");
});

test("two operators on one column ride the same request as an AND range", () => {
  const range = withFilter(
    withFilter(createGridState(["id"]), "id", "gt", "3"),
    "id",
    "lt",
    "10",
  );
  assert.deepEqual(range.draft.filters, [
    { column: "id", operator: "gt", value: "3" },
    { column: "id", operator: "lt", value: "10" },
  ]);
  assert.deepEqual(buildPageRequest("items", range.draft, 1).filters, [
    { column: "id", operator: "gt", value: "3" },
    { column: "id", operator: "lt", value: "10" },
  ]);
});

test("the list stops at the backend maximum, and a blank value removes the column's chip", () => {
  let state = createGridState(["a", "b", "c", "d", "e", "f"]);
  for (const column of ["a", "b", "c", "d", "e"]) state = withFilter(state, column, "eq", "1");
  assert.equal(state.draft.filters.length, 5);

  const refused = withFilter(state, "f", "eq", "1");
  assert.equal(refused.draft.filters.length, 5, "a new column at the limit is not added");

  const repeated = withFilter(state, "a", "gt", "2");
  assert.equal(repeated.draft.filters.length, 5, "nor a new condition on a used column");

  const blanked = withFilter(
    withFilter(createGridState(["id", "name"]), "name", "contains", "on"),
    "name",
    "contains",
    "",
  );
  assert.deepEqual(blanked.draft.filters, [], "a blank value is no filter");

  const nulled = withFilter(createGridState(["id"]), "id", "isNull", "");
  assert.deepEqual(nulled.draft.filters, [{ column: "id", operator: "isNull" }], "a null operator takes no value");
});

test("a failed clear-filter restores the applied chip next to the filtered rows", () => {
  const filtered = filteredGrid("on");
  const cleared = clearFilterDraft(filtered);
  assert.deepEqual(cleared.draft.filters, []);
  assert.equal(buildPageRequest("items", cleared.draft, 1).filters.length, 0);

  const failed = requestFailed(requestStarted(cleared, 1), "query failed");
  assert.deepEqual(failed.draft.filters, [{ column: "name", operator: "contains", value: "on" }]);
  assert.equal(failed.filterDraft.value, "on");
  assert.equal(failed.page, filtered.page);
});

test("the composer keeps unsent typing across an unrelated request", () => {
  const filtered = filteredGrid("on");
  const typing = withFilterValue(filtered, "zzz");
  assert.deepEqual(typing.draft.filters, [{ column: "name", operator: "contains", value: "on" }]);

  const pending = requestStarted(withControls(typing, { pageSize: 100 }), 1);
  const failed = requestFailed(pending, "too many rows");
  assert.equal(failed.filterDraft.value, "zzz", "an unrelated failure must not eat typing");
  assert.equal(failed.draft.pageSize, 500, "the page size rolled back");

  const succeeded = requestSucceeded(pending, page({ limit: 100 }));
  assert.equal(succeeded.filterDraft.value, "zzz", "a response must not swallow pending typing");
  assert.deepEqual(succeeded.draft.filters, [{ column: "name", operator: "contains", value: "on" }]);
});

test("removing a chip drops only that chip", () => {
  const two = withFilter(
    withFilter(createGridState(["id", "name"]), "name", "contains", "on"),
    "id",
    "eq",
    "1",
  );
  const withoutId = removeFilterChip(two, 0);
  assert.deepEqual(withoutId.draft.filters, [{ column: "name", operator: "contains", value: "on" }]);
  assert.equal(removeFilterChip(withoutId, 5), withoutId, "an out-of-range index is a no-op");
  assert.deepEqual(clearFilterChips(two).draft.filters, []);
});

test("a table with the same columns keeps the grid's controls untouched", () => {
  const sorted = withControls(filteredGrid("on"), { sortColumn: "name", sortAscending: false, pageSize: 100 });
  const typed = columns(["id", "INTEGER"], ["name", "TEXT"]);
  assert.equal(reconcileColumns(sorted, typed), sorted, "nothing changed, so no request is asked for");
});

test("switching to a table without the sorted or filtered column drops them", () => {
  const sorted = withControls(filteredGrid("on"), { sortColumn: "name" });
  const next = reconcileColumns(sorted, columns(["id", "INTEGER"], ["other", "TEXT"]));
  assert.equal(next.draft.sortColumn, null, "the new table has no such column");
  assert.deepEqual(next.draft.filters, [], "nor the filtered one");
});

test("a filter column the new table lacks takes its composer value with it", () => {
  const next = reconcileColumns(filteredGrid("on"), columns(["id", "INTEGER"]));
  assert.equal(next.filterDraft.column, "id", "the composer falls back to the first column");
  assert.equal(next.filterDraft.value, "", "the box is empty, not another column's text");
});

test("a surviving column of another family takes the stale operator and value with it", () => {
  const text = withFilterDraft(createGridState(["name"]), {
    column: "name",
    operator: "contains",
    value: "on",
  });
  const moved = reconcileColumns(text, columns(["name", "INTEGER"]));
  assert.equal(moved.filterDraft.column, "name", "the column survives under the same name");
  assert.equal(moved.filterDraft.operator, "eq", "the select moves to the integer family's default");
  assert.equal(moved.filterDraft.value, "", "the text typed for contains is not sent as a number");

  const sameFamily = withFilterDraft(createGridState(["name"]), {
    column: "name",
    operator: "startsWith",
    value: "on",
  });
  assert.equal(
    reconcileColumns(sameFamily, columns(["name", "TEXT"])),
    sameFamily,
    "the same family and operator keep the composer untouched",
  );
});

test("a table with no columns empties the composer", () => {
  const filled = withFilterDraft(createGridState(["name"]), {
    column: "name",
    operator: "contains",
    value: "on",
  });
  const next = reconcileColumns(filled, []);
  assert.equal(next.filterDraft.column, "");
  assert.equal(next.filterDraft.value, "");
  assert.equal(reconcileColumns(createGridState([]), []).filterDraft.column, "");
});

test("a workspace sort request orders the grid, and a later one clears it", () => {
  const ascending = applySortRequest(createGridState(["id", "name"]), {
    table: "users",
    column: "name",
    ascending: true,
  });
  assert.equal(ascending.draft.sortColumn, "name");
  assert.equal(
    applySortRequest(ascending, { table: "users", column: "name", ascending: true }),
    ascending,
    "asking for the order already in place asks for nothing new",
  );

  const cleared = applySortRequest(ascending, { table: "users", column: null, ascending: true });
  assert.equal(cleared.draft.sortColumn, null);
  assert.equal(buildPageRequest("users", cleared.draft, 1).sort, null);
});

test("opening a table applies the order the tree asked for and points the composer", () => {
  const opened = openTable(
    loadedGrid(),
    "teams",
    columns(["id", "INTEGER"], ["name", "TEXT"]),
    { table: "teams", column: "id", ascending: true },
    { table: "teams", column: "name" },
  );
  assert.equal(opened.draft.sortColumn, "id");
  assert.equal(opened.filterDraft.column, "name");
  assert.equal(opened.filterDraft.value, "", "the user types the value");
  assert.equal(
    applySortRequest(opened, { table: "teams", column: "id", ascending: true }),
    opened,
    "the effect that runs after this changes nothing, so it loads once",
  );
});

test("opening a table ignores a request left over from another one", () => {
  const opened = openTable(
    filteredGrid("on"),
    "teams",
    columns(["id", "INTEGER"], ["name", "TEXT"]),
    null,
    {
      table: "users",
      column: "id",
    },
  );
  assert.equal(opened.filterDraft.column, "name", "the table's own state survives");
  assert.deepEqual(opened.draft.filters, [{ column: "name", operator: "contains", value: "on" }]);
});

test("switching to another table drops the page and the applied set it described", () => {
  const loaded = withFilter(loadedGrid(), "name", "contains", "on");
  const switched = switchTable(
    loaded,
    "teams",
    columns(["id", "INTEGER"], ["name", "TEXT"]),
    null,
    null,
  );

  assert.equal(switched.page, null, "the other table's rows are gone, not relabelled");
  assert.equal(switched.applied, null);
  assert.equal(appliedSort(switched), null, "so the tree cannot mark an order never served");
  assert.deepEqual(switched.draft.filters, [{ column: "name", operator: "contains", value: "on" }]);

  const failed = requestFailed(requestStarted(switched, 1), "no such table: teams");
  assert.equal(failed.page, null);
  assert.deepEqual(failed.draft.filters, [{ column: "name", operator: "contains", value: "on" }]);
  assert.equal(failed.error, "no such table: teams");
});

test("a table switch reconciles the composer against the new column's family", () => {
  const composing = withFilterDraft(loadedGrid(), {
    column: "name",
    operator: "contains",
    value: "on",
  });
  const switched = switchTable(
    composing,
    "teams",
    columns(["id", "INTEGER"], ["name", "INTEGER"]),
    null,
    null,
  );
  assert.equal(switched.filterDraft.column, "name", "the same name survives");
  assert.equal(switched.filterDraft.operator, "eq", "but the text operator does not");
  assert.equal(switched.filterDraft.value, "", "nor the text value");
});

test("the order cycle runs off the request, so three quick clicks reach no order", () => {
  const first = cycleSortRequest(null, "users", "email");
  assert.deepEqual(first, { table: "users", column: "email", ascending: true });
  const second = cycleSortRequest(first, "users", "email");
  assert.equal(second.ascending, false);
  const third = cycleSortRequest(second, "users", "email");
  assert.deepEqual(third, { table: "users", column: null, ascending: true });
  assert.deepEqual(cycleSortRequest(third, "teams", "id"), { table: "teams", column: "id", ascending: true });
});

test("the sort the tree marks is the one the loaded rows are in", () => {
  assert.equal(appliedSort(createGridState(["id", "name"])), null);
  const sorted = requestSucceeded(
    requestStarted(withControls(createGridState(["id", "name"]), { sortColumn: "name" }), 1),
    page(),
  );
  assert.deepEqual(appliedSort(sorted), { column: "name", ascending: true });
  const failed = requestFailed(requestStarted(withControls(sorted, { sortColumn: "id" }), 1), "unknown column");
  assert.deepEqual(appliedSort(failed), { column: "name", ascending: true }, "a rolled-back order is not marked");
});

test("a workspace filter request points the composer at a column's chip", () => {
  const pointed = applyFilterRequest(filteredGrid("on"), { table: "users", column: "name" });
  assert.equal(pointed.filterDraft.column, "name");
  assert.equal(pointed.filterDraft.operator, "contains");
  assert.equal(pointed.filterDraft.value, "on", "the chip's value is loaded for editing");
  assert.equal(
    applyFilterRequest(pointed, { table: "users", column: "name" }),
    pointed,
    "the same column with the same value asks for nothing new",
  );

  const empty = applyFilterRequest(filteredGrid("on"), { table: "users", column: "id" });
  assert.equal(empty.filterDraft.column, "id");
  assert.equal(empty.filterDraft.value, "");
  assert.deepEqual(
    empty.draft.filters,
    [{ column: "name", operator: "contains", value: "on" }],
    "other chips are left alone",
  );
});

test("the composer's operator is stolen back to the column's family", () => {
  const text = withFilterDraft(createGridState(["name"]), { column: "name", operator: "contains" });
  assert.equal(reconcileFilterDraftType(text, "VARCHAR(20)"), text, "contains is a text operator");

  const wrongFamily = withFilterDraft(createGridState(["id"]), { column: "id", operator: "contains" });
  assert.equal(
    reconcileFilterDraftType(wrongFamily, "INT").filterDraft.operator,
    "eq",
    "an operator the family does not offer is replaced by its default",
  );
});

test("the filters a full-table export carries are the ones the rows on screen obey", () => {
  const typed = withFilterValue(createGridState(["id", "name"]), "on");
  assert.deepEqual(appliedFilters(typed), [], "a draft is never applied");

  const filtered = filteredGrid("on");
  assert.deepEqual(appliedFilters(filtered), [{ column: "name", operator: "contains", value: "on" }]);

  const reloaded = requestSucceeded(requestStarted(clearFilterChips(filtered), 1), page({ rows: [] }));
  assert.deepEqual(appliedFilters(reloaded), [], "a cleared and served list of chips is none");
});

test("the single KES-5 text filter is gone from the grid state API", () => {
  const request = buildPageRequest("items", createGridState(["id"]).draft, 1);
  assert.equal((request as { filter?: unknown }).filter, undefined, "the request carries `filters`, not `filter`");
  assert.ok(Array.isArray(request.filters));
});

test("no production module still names the removed KES-5 filter contract", () => {
  for (const [name, text] of readSourceFiles()) {
    assert.equal(
      /(?<![A-Za-z])(TableFilter|applyFilterInput|clearFilterInput|hasFilterText|normalizeFilter|withFilterInput|appliedFilter)(?![A-Za-z])/.test(
        text,
      ),
      false,
      `${name} still mentions the single-filter API`,
    );
    assert.equal(/\bfilterQuery\b/.test(text), false, `${name} still mentions filterQuery`);
  }
});

/** Every `.ts`/`.svelte` source under `src/`, minus the test files themselves. */
function readSourceFiles(): [string, string][] {
  const out: [string, string][] = [];
  const walk = (dir: URL) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      if (entry.isDirectory()) {
        walk(new URL(`${entry.name}/`, dir));
      } else if (/\.(ts|svelte)$/.test(entry.name) && !entry.name.endsWith(".test.ts")) {
        out.push([entry.name, readFileSync(new URL(entry.name, dir), "utf8")]);
      }
    }
  };
  walk(new URL("../", import.meta.url));
  return out;
}