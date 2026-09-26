// KES-5 regression tests for the grid request state machine.
//
// Run with `npm test` (Node's built-in runner, type stripping enabled): the
// module under test is pure, so no browser, Vite or Svelte runtime is needed.
import { test } from "node:test";
import assert from "node:assert/strict";

import type { TablePage } from "./types";
import {
  DEFAULT_PAGE_SIZE,
  applyFilterInput,
  buildPageRequest,
  clearFilterInput,
  createControls,
  createGridState,
  hasFilterText,
  normalizeFilter,
  pageCountFor,
  pageNumberFor,
  requestFailed,
  requestStarted,
  requestSucceeded,
  withControls,
  withFilterInput,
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
  return requestSucceeded(
    requestStarted(createGridState(["id", "name"]), 1),
    page(),
  );
}

/** A grid showing rows filtered by `name` containing `query`. */
function filteredGrid(query = "on"): GridViewState {
  let state = withControls(createGridState(["id", "name"]), { filterColumn: "name" });
  state = withFilterInput(state, query);
  state = requestStarted(applyFilterInput(state), 1);
  return requestSucceeded(
    state,
    page({ rows: [[{ type: "integer", value: "1" }, { type: "text", value: "one" }]] }),
  );
}

test("a successful response becomes the applied control set", () => {
  let state = withControls(createGridState(["id", "name"]), {
    sortColumn: "name",
    sortAscending: false,
    filterQuery: "on",
    pageSize: 100,
  });
  state = requestStarted(state, 1);
  state = requestSucceeded(state, page({ limit: 100, totalRows: 1_000 }));

  assert.equal(state.applied?.sortColumn, "name");
  assert.equal(state.applied?.sortAscending, false);
  assert.equal(state.applied?.filterQuery, "on");
  assert.equal(state.applied?.pageSize, 100);
  assert.equal(state.draft.sortColumn, "name");
  assert.equal(state.draft.filterQuery, "on");
  assert.equal(state.requestedPage, null);
  assert.equal(state.loading, false);
  assert.equal(state.error, null);
});

test("the footer page count comes from the loaded page limit, not the draft", () => {
  const state = loadedGrid();
  // 1,000 rows loaded at 500 per page is two pages...
  assert.equal(pageCountFor(state.page, state.draft.pageSize), 2);
  // ...and it stays two pages while a 1,000-row page size is pending, because
  // the pending control has not produced a page yet.
  const pending = withControls(state, { pageSize: 1_000 });
  assert.equal(pageCountFor(pending.page, pending.draft.pageSize), 2);
});

test("a failed page-size change keeps the rows, the limit and the page count", () => {
  const loaded = loadedGrid();
  const loadedPage = pageNumberFor(loaded.page as TablePage);
  assert.equal(loadedPage, 1);

  const pending = requestStarted(withControls(loaded, { pageSize: 1_000 }), 1);
  assert.equal(pending.requestedPage, 1);
  assert.equal(pending.loading, true);

  const failed = requestFailed(pending, "database is locked");
  assert.equal(failed.page, loaded.page, "the old rows stay on screen");
  assert.equal(failed.draft.pageSize, 500, "the control rolled back");
  assert.equal(failed.applied?.pageSize, 500);
  assert.equal(pageNumberFor(failed.page as TablePage), loadedPage);
  assert.equal(pageCountFor(failed.page, failed.draft.pageSize), 2);
  assert.equal(failed.requestedPage, null, "no pending target is left behind");
  assert.equal(failed.loading, false);
  assert.equal(failed.error, "database is locked");
});

test("a failed sort keeps the applied sort indicator", () => {
  const sorted = requestSucceeded(
    requestStarted(createGridState(["id", "name"]), 1),
    page(),
  );
  const pending = requestStarted(
    withControls(sorted, { sortColumn: "name", sortAscending: true }),
    1,
  );
  const failed = requestFailed(pending, "sort failed");

  assert.equal(failed.draft.sortColumn, null, "the header shows no sort");
  assert.equal(failed.draft.sortAscending, true);
  assert.equal(failed.applied?.sortColumn, null);
  assert.equal(failed.page, sorted.page);
  assert.equal(failed.error, "sort failed");
});

test("a failed filter-column change and a failed filter keep the applied filter", () => {
  const filtered = requestSucceeded(
    requestStarted(
      withControls(createGridState(["id", "name"]), {
        filterColumn: "name",
        filterQuery: "on",
      }),
      1,
    ),
    page(),
  );

  // A filter-column change that fails rolls back to the applied column...
  const failedColumn = requestFailed(
    requestStarted(withControls(filtered, { filterColumn: "id" }), 1),
    "bad column",
  );
  assert.equal(failedColumn.draft.filterColumn, "name");
  assert.equal(failedColumn.draft.filterQuery, "on");

  // ...and a filter text change that fails rolls back to the applied text.
  const failedText = requestFailed(
    requestStarted(withControls(filtered, { filterQuery: "zzz" }), 1),
    "bad filter",
  );
  assert.equal(failedText.draft.filterQuery, "on");
  assert.equal(failedText.page, filtered.page);
});

test("a failed first request has no rollback target and keeps the draft", () => {
  const initial = createGridState(["id", "name"]);
  const pending = requestStarted(withControls(initial, { pageSize: 100 }), 1);
  const failed = requestFailed(pending, "cannot open database");

  assert.equal(failed.page, null);
  assert.equal(failed.applied, null);
  assert.equal(failed.draft.pageSize, 100, "nothing was applied yet, nothing rolls back");
  assert.equal(failed.error, "cannot open database");
  assert.equal(pageCountFor(failed.page, failed.draft.pageSize), 1);
});

test("page count and page number follow a server-side clamp", () => {
  const clamped = requestSucceeded(
    requestStarted(createGridState(["id", "name"]), 1),
    page({ totalRows: 1_000, offset: 500, limit: 500 }),
  );
  assert.equal(pageNumberFor(clamped.page as TablePage), 2);
  assert.equal(pageCountFor(clamped.page, clamped.draft.pageSize), 2);

  // Requesting page 9 of 1,000 rows is clamped by the backend to page 2, and
  // the clamped page is what the footer describes.
  const clampedLast = requestSucceeded(
    requestStarted(createGridState(["id", "name"]), 9),
    page({ totalRows: 1_000, offset: 500, limit: 500 }),
  );
  assert.equal(pageNumberFor(clampedLast.page as TablePage), 2);
  assert.equal(clampedLast.requestedPage, null);
});

test("a result without the filtered column resets the filter column", () => {
  const state = requestSucceeded(
    requestStarted(
      withControls(createGridState(["id", "name"]), { filterColumn: "name" }),
      1,
    ),
    page({ columns: ["id", "name"] }),
  );
  assert.equal(state.draft.filterColumn, "name");

  const missing = requestSucceeded(
    requestStarted(withControls(state, { filterColumn: "gone" }), 1),
    page({ columns: ["id", "other"] }),
  );
  assert.equal(missing.draft.filterColumn, "id", "the control falls back to the first column");
  assert.equal(missing.applied?.filterColumn, "id");
});

test("buildPageRequest maps controls to a bounded request", () => {
  const controls = createControls(["id", "name"]);
  const request = buildPageRequest("items", { ...controls, sortColumn: "name" }, 3);
  assert.deepEqual(request, {
    table: "items",
    offset: 1_000,
    limit: 500,
    sort: { column: "name", ascending: true },
    filter: null,
  });

  const filtered = buildPageRequest(
    "items",
    { ...controls, filterQuery: "  ", filterColumn: "name" },
    1,
  );
  assert.equal(filtered.filter, null, "a blank filter is not sent");

  const withFilter = buildPageRequest(
    "items",
    { ...controls, filterColumn: "name", filterQuery: "on" },
    1,
  );
  assert.deepEqual(withFilter.filter, { column: "name", query: "on" });

  // A target page below one is clamped rather than producing a negative offset.
  const clamped = buildPageRequest("items", controls, 0);
  assert.equal(clamped.offset, 0);
});

test("cell values are strings, so the UI never re-parses them as doubles", () => {
  // A type-level guard: the assignment below fails to compile if a numeric
  // payload is reintroduced in the IPC contract.
  const cell: TablePage["rows"][number][number] = {
    type: "integer",
    value: "9007199254740993",
  };
  assert.equal(cell.type, "integer");
  if (cell.type === "integer") {
    assert.equal(cell.value, "9007199254740993");
  }
});

test("a failed clear-filter restores the applied text next to the filtered rows", () => {
  const filtered = filteredGrid("on");
  assert.equal(filtered.applied?.filterQuery, "on");
  assert.equal(filtered.filterInput, "on");

  // Clearing the box sends a request that carries *no* filter, so the failed
  // request cannot be recognised by "did it carry a filter?" — but it did ask
  // for a different filter than the rows on screen have.
  const cleared = clearFilterInput(filtered);
  assert.equal(cleared.filterInput, "");
  assert.equal(cleared.draft.filterQuery, "");
  assert.equal(buildPageRequest("items", cleared.draft, 1).filter, null);

  const failed = requestFailed(requestStarted(cleared, 1), "query failed");
  assert.equal(failed.filterInput, "on", "the box must describe the rows on screen");
  assert.equal(failed.draft.filterQuery, "on");
  assert.equal(failed.page, filtered.page, "the filtered rows stay on screen");
  assert.equal(failed.applied?.filterQuery, "on");
  assert.equal(hasFilterText(failed.filterInput), true, "Clear stays available");
  assert.equal(failed.error, "query failed");
});

test("a debounce pending when another control changes keeps the unsent text", () => {
  const filtered = filteredGrid("on");

  // The user types a new filter; the 300 ms debounce has not fired yet, so the
  // text is only in the box and the draft still carries the applied filter.
  const typing = withFilterInput(filtered, "zzz");
  assert.equal(typing.draft.filterQuery, "on");
  assert.equal(typing.applied?.filterQuery, "on");

  // The page-size change is requested before the debounce fires, so it carries
  // the applied filter...
  const pendingSize = requestStarted(withControls(typing, { pageSize: 100 }), 1);
  assert.equal(buildPageRequest("items", pendingSize.draft, 1).filter?.query, "on");

  // ...and whether it fails or succeeds, the unsent text is untouched.
  const failed = requestFailed(pendingSize, "too many rows");
  assert.equal(failed.filterInput, "zzz", "an unrelated failure must not eat typing");
  assert.equal(failed.draft.pageSize, 500, "the page size rolled back");
  assert.equal(failed.draft.filterQuery, "on", "the applied filter is unchanged");

  const succeeded = requestSucceeded(pendingSize, page({ limit: 100 }));
  assert.equal(succeeded.filterInput, "zzz", "a response must not swallow pending typing");
  assert.equal(succeeded.draft.filterQuery, "on", "the typed text is not applied yet");

  // When the debounce finally fires, the text is committed and requested.
  const committed = requestStarted(applyFilterInput(succeeded), 1);
  assert.equal(committed.draft.filterQuery, "zzz");
  assert.equal(buildPageRequest("items", committed.draft, 1).filter?.query, "zzz");
});

test("a whitespace-only filter is committed as no filter at all", () => {
  // The user replaces an active filter with spaces, which matches nothing.
  const filtered = filteredGrid("on");
  const whitespace = withFilterInput(filtered, "   ");
  const committed = applyFilterInput(whitespace);
  assert.equal(committed.draft.filterQuery, "", "the draft is normalized, not blank-ish");
  assert.notEqual(committed, whitespace, "clearing the filter is a real change");

  const request = buildPageRequest("items", committed.draft, 1);
  assert.equal(request.filter, null);

  const succeeded = requestSucceeded(requestStarted(committed, 1), page());
  assert.equal(succeeded.applied?.filterQuery, "", "the applied filter matches what was sent");
  assert.equal(
    hasFilterText(succeeded.filterInput),
    false,
    "no stale Clear control for a filter that was never applied",
  );
  assert.equal(succeeded.draft.filterQuery, "");

  // Re-committing the same blank text is a no-op: no redundant request.
  assert.equal(applyFilterInput(succeeded), succeeded);
  assert.equal(normalizeFilter("  on  "), "on", "the backend receives the trimmed text");
  assert.deepEqual(
    buildPageRequest(
      "items",
      { ...createControls(["name"]), filterColumn: "name", filterQuery: "  on  " },
      1,
    ).filter,
    { column: "name", query: "on" },
  );
});

test("a failed filter-column change keeps the box, and a failed filter restores it", () => {
  const filtered = filteredGrid("on");

  // The request changed the column, not the text, so the box is left as it is
  // and still describes the rows.
  const failedColumn = requestFailed(
    requestStarted(withControls(filtered, { filterColumn: "id" }), 1),
    "bad column",
  );
  assert.equal(failedColumn.draft.filterColumn, "name", "the column rolled back");
  assert.equal(failedColumn.draft.filterQuery, "on");
  assert.equal(failedColumn.filterInput, "on", "the text is still the applied one");
  assert.equal(failedColumn.page, filtered.page);

  // This one did change the text, so the box rolls back with the draft.
  const typed = applyFilterInput(withFilterInput(filtered, "zzz"));
  assert.equal(typed.draft.filterQuery, "zzz");
  const failedText = requestFailed(requestStarted(typed, 1), "bad filter");
  assert.equal(failedText.draft.filterQuery, "on");
  assert.equal(failedText.filterInput, "on", "the box matches the rolled-back filter");
  assert.equal(failedText.page, filtered.page);

  // A first-request failure has nothing to roll back to, so the box keeps the
  // text the user typed and the error is simply reported.
  const firstFailure = requestFailed(
    requestStarted(applyFilterInput(withFilterInput(createGridState(["id", "name"]), "on")), 1),
    "cannot open database",
  );
  assert.equal(firstFailure.applied, null);
  assert.equal(firstFailure.draft.filterQuery, "on");
  assert.equal(firstFailure.filterInput, "on");
  assert.equal(firstFailure.error, "cannot open database");
});
