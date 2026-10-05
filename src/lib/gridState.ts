// Grid request state — pure, so it can be unit tested without a browser.
//
// `DataGrid.svelte` owns the scroll/viewport refs; everything that decides
// *which request is running* and *which controls describe the rows on screen*
// lives here:
//
// - `draft` is the control set the toolbar offers, in its normalized form, and
//   `buildPageRequest` turns exactly that into the backend request.
// - `applied` is the control set that produced `page`, the last successful
//   response. It is the only thing the footer and page counter describe.
// - `filterInput` is the raw text of the filter box. It is the user's own text:
//   it is written by typing and by Clear, and it is only rewritten by a failed
//   request that actually changed the filter.
//
// A failed request therefore cannot leave a control (sort, filter column,
// filter text, page size) advertising a request the backend never served: the
// draft rolls back to `applied` and the rows stay untouched. `pageCount` is
// derived from `page.limit` — the limit that actually produced the rows — not
// from a page size that failed to apply.
//
// The tree panel drives the grid from the outside, through the two request
// types below, and `appliedSort` is what the panel reads back to mark the
// column the grid is really ordered by.
//
// That rollback is *within* one table. The grid stays mounted while the user
// walks the object tree, so `page` and `applied` describe *a table*: on a change
// of table they go with it ({@link switchTable}), because a stale page under
// another table's title is a data-integrity failure, not a visual one.
import type { TableFilter, TablePage, TablePageRequest, TableSort } from "./types";
// The extension is spelled out because this is the first *value* import between
// two pure modules here, and `node --test` resolves it: a type-only import is
// erased before the runner ever sees the specifier.
import { NO_SORT, nextSort, type TreeSort } from "./schemaTree.ts";

export const DEFAULT_PAGE_SIZE = 500;

/**
 * The workspace pointing the grid at an order. A request naming no column is
 * the request to drop the order; the direction is then meaningless and is
 * normalized away, so an order that is already off is not a new request.
 */
export interface GridSortRequest {
  table: string;
  column: string | null;
  ascending: boolean;
}

/**
 * The workspace pointing the grid's filter at a column. The grid selects that
 * column, empties the box and focuses it: the workspace asks where to filter,
 * the user types the value.
 */
export interface GridFilterRequest {
  table: string;
  column: string;
}

/** The controls that describe one table-grid request. */
export interface GridControls {
  sortColumn: string | null;
  sortAscending: boolean;
  filterColumn: string;
  /**
   * The filter text as the backend receives it: normalized by
   * {@link normalizeFilter}, so an all-whitespace filter is no filter at all.
   */
  filterQuery: string;
  pageSize: number;
}

/** Everything the grid needs to render, without any DOM reference. */
export interface GridViewState {
  /** Columns and rows of the last successful page; null before the first one. */
  page: TablePage | null;
  /** Controls that produced `page`; null until the first successful page. */
  applied: GridControls | null;
  /** Controls the toolbar currently offers. */
  draft: GridControls;
  /** Raw text of the filter box, exactly as typed (see the module comment). */
  filterInput: string;
  /** Pending navigation target, committed only after a successful response. */
  requestedPage: number | null;
  loading: boolean;
  error: string | null;
}

/**
 * The filter text as the backend receives it. Trimming is what keeps the
 * committed filter and the rows consistent: `"  "` matches nothing, so
 * committing it would advertise a filter that was never sent.
 */
export function normalizeFilter(text: string): string {
  return text.trim();
}

/** Whether a raw filter box holds something worth clearing or committing. */
export function hasFilterText(text: string): boolean {
  return normalizeFilter(text) !== "";
}

export function createControls(
  columns: string[] = [],
  pageSize: number = DEFAULT_PAGE_SIZE,
): GridControls {
  return {
    sortColumn: null,
    sortAscending: true,
    filterColumn: columns[0] ?? "",
    filterQuery: "",
    pageSize,
  };
}

export function createGridState(
  columns: string[] = [],
  pageSize: number = DEFAULT_PAGE_SIZE,
): GridViewState {
  return {
    page: null,
    applied: null,
    draft: createControls(columns, pageSize),
    filterInput: "",
    requestedPage: null,
    loading: false,
    error: null,
  };
}

/** 1-based page number of a loaded page, honouring a server-side clamp. */
export function pageNumberFor(page: TablePage): number {
  return Math.floor(page.offset / Math.max(1, page.limit)) + 1;
}

/**
 * Number of pages of the loaded result. The divisor is the limit that produced
 * the rows, never a page size the user picked but has not loaded yet.
 */
export function pageCountFor(page: TablePage | null, fallbackLimit: number): number {
  const limit =
    page !== null && page.limit > 0 ? page.limit : Math.max(1, fallbackLimit);
  return Math.max(1, Math.ceil((page?.totalRows ?? 0) / limit));
}

/**
 * The order the loaded rows are in, as the workspace's tree shows it.
 *
 * `applied` and not `draft`: a failed request rolls the order back, and the
 * tree must not keep marking a column as the sorted one after the grid stopped
 * sorting by it.
 */
export function appliedSort(state: GridViewState): TableSort | null {
  const sort = state.applied;
  if (sort === null || sort.sortColumn === null) return null;
  return { column: sort.sortColumn, ascending: sort.sortAscending };
}

/**
 * The filter the loaded rows are really filtered by, as {@link buildPageRequest}
 * would carry it. `applied` and not `draft`, for the same reason as
 * {@link appliedSort}: a consumer that describes the rows on screen (a
 * full-table export) must not pick up text that was typed but never served.
 */
export function appliedFilter(state: GridViewState): TableFilter | null {
  const controls = state.applied;
  if (controls === null) return null;
  const query = normalizeFilter(controls.filterQuery);
  if (query === "" || controls.filterColumn === "") return null;
  return { column: controls.filterColumn, query };
}

/**
 * The controls a newly selected table can still express. Page size survives, and
 * so do the order and the filter when the new table has the same columns: only
 * what the new table cannot show is dropped. A filter column it does not have
 * drops the query with it, because a text the user typed for another column
 * would otherwise silently filter this one.
 */
export function reconcileColumns(
  state: GridViewState,
  columns: string[],
): GridViewState {
  const sortColumn =
    state.draft.sortColumn !== null && columns.includes(state.draft.sortColumn)
      ? state.draft.sortColumn
      : null;
  const filterColumn = columns.includes(state.draft.filterColumn)
    ? state.draft.filterColumn
    : (columns[0] ?? "");
  if (sortColumn === state.draft.sortColumn && filterColumn === state.draft.filterColumn) {
    return state;
  }
  // A query typed for another column filters rows the user never asked about,
  // so it goes with the column it was typed for, box included.
  const filterMoved = filterColumn !== state.draft.filterColumn;
  return {
    ...state,
    draft: {
      ...state.draft,
      sortColumn,
      filterColumn,
      filterQuery: filterMoved ? "" : state.draft.filterQuery,
    },
    filterInput: filterMoved ? "" : state.filterInput,
  };
}

/** Replace the order, from a {@link TreeSort} or from one column. */
export function withSort(
  state: GridViewState,
  sort: { column: string | null; ascending: boolean },
): GridViewState {
  return withControls(state, { sortColumn: sort.column, sortAscending: sort.ascending });
}

/** Order by the requested column, or drop the order when it names none. */
export function applySortRequest(
  state: GridViewState,
  request: GridSortRequest,
): GridViewState {
  const ascending = request.column === null ? true : request.ascending;
  if (
    state.draft.sortColumn === request.column &&
    state.draft.sortAscending === ascending
  ) {
    return state;
  }
  return withControls(state, { sortColumn: request.column, sortAscending: ascending });
}

/**
 * The order the next click on `column` asks for, cycling from the request
 * already made for this table rather than from the order the grid reported.
 *
 * The report only lands after the request round-trips, so a base read from it is
 * stale for every click that arrives before the answer: three quick clicks would
 * ask for the same order twice and never reach "no order". {@link
 * appliedSortRequest} puts the base back on the served order once a request
 * settles, including when it rolled back.
 */
export function cycleSortRequest(
  pending: GridSortRequest | null,
  table: string,
  column: string,
): GridSortRequest {
  const base: TreeSort =
    pending !== null && pending.table === table
      ? { column: pending.column, ascending: pending.ascending }
      : NO_SORT;
  const next = nextSort(base, column);
  return { table, column: next.column, ascending: next.ascending };
}

/**
 * The order the grid really served, as the request the next click cycles from. A
 * request that rolled back is replaced by it, so the cycle does not skip the
 * step the user never saw applied.
 */
export function appliedSortRequest(
  table: string,
  applied: TableSort | null,
): GridSortRequest | null {
  if (applied === null) return null;
  return { table, column: applied.column, ascending: applied.ascending };
}

/**
 * The controls a newly opened table starts from: what it kept from the table
 * before it, plus any request the tree made for *this* table in the same tick.
 * Clicking a column row of a table the grid was not showing selects it and asks
 * for an order at once, and folding both into one state loads the table once,
 * already ordered — a second load of the same table would only be discarded.
 *
 * A request naming another table is not applied: it belongs to a table the user
 * left, and both request handlers are idempotent, so applying the same request
 * again in the grid's own effect changes nothing.
 */
export function openTable(
  state: GridViewState,
  table: string,
  columns: string[],
  sort: GridSortRequest | null,
  filter: GridFilterRequest | null,
): GridViewState {
  let next = reconcileColumns(state, columns);
  if (sort !== null && sort.table === table) next = applySortRequest(next, sort);
  if (filter !== null && filter.table === table) next = applyFilterRequest(next, filter);
  return next;
}

/**
 * {@link openTable}, plus the drop of what the table being left confirmed.
 *
 * The grid is still mounted after the switch, so a kept `page` would render the
 * previous table's rows, columns and total under the new table's title, and a
 * load that then failed would roll the controls back onto a page of another
 * table's data. With `applied` gone the failure has nothing to roll back to and
 * is simply reported, over an empty grid. The draft survives, so the page size
 * and an order or filter the new table can still express carry over.
 */
export function switchTable(
  state: GridViewState,
  table: string,
  columns: string[],
  sort: GridSortRequest | null,
  filter: GridFilterRequest | null,
): GridViewState {
  return {
    ...openTable(state, table, columns, sort, filter),
    page: null,
    applied: null,
  };
}

/**
 * Point the filter at the requested column with an empty box. The state is
 * returned unchanged when the grid already filters that column and nothing is
 * typed, so a second click on the same icon asks for no new request.
 */
export function applyFilterRequest(
  state: GridViewState,
  request: GridFilterRequest,
): GridViewState {
  if (
    state.draft.filterColumn === request.column &&
    !hasFilterText(state.filterInput)
  ) {
    return state;
  }
  return clearFilterInput(withControls(state, { filterColumn: request.column }));
}

/** Translate the toolbar controls into one bounded backend request. */
export function buildPageRequest(
  table: string,
  controls: GridControls,
  targetPage: number,
): TablePageRequest {
  const page = Math.max(1, Math.floor(targetPage));
  const query = normalizeFilter(controls.filterQuery);
  return {
    table,
    offset: (page - 1) * Math.max(1, controls.pageSize),
    limit: Math.max(1, controls.pageSize),
    sort:
      controls.sortColumn === null
        ? null
        : { column: controls.sortColumn, ascending: controls.sortAscending },
    filter:
      query === "" || controls.filterColumn === ""
        ? null
        : { column: controls.filterColumn, query },
  };
}

/** Replace part of the draft (sort click, filter column, page size). */
export function withControls(
  state: GridViewState,
  patch: Partial<GridControls>,
): GridViewState {
  return { ...state, draft: { ...state.draft, ...patch } };
}

/**
 * Record typing in the filter box. This is the user's own pending text: it
 * reaches the draft through {@link applyFilterInput}, and no request carries it
 * before then, so a response for an older control set cannot swallow it.
 */
export function withFilterInput(state: GridViewState, text: string): GridViewState {
  return { ...state, filterInput: text };
}

/**
 * Commit the filter box to the draft. Returns the state unchanged when the
 * normalized text is already the committed one, so a debounce that fires after
 * an unrelated request does not send a redundant no-op request.
 */
export function applyFilterInput(state: GridViewState): GridViewState {
  const query = normalizeFilter(state.filterInput);
  if (query === state.draft.filterQuery) return state;
  return { ...state, draft: { ...state.draft, filterQuery: query } };
}

/** Empty the filter box and commit "no filter". */
export function clearFilterInput(state: GridViewState): GridViewState {
  return {
    ...state,
    filterInput: "",
    draft: { ...state.draft, filterQuery: "" },
  };
}

/** Mark a request as in flight; the rows on screen are left alone. */
export function requestStarted(
  state: GridViewState,
  targetPage: number,
): GridViewState {
  return {
    ...state,
    requestedPage: targetPage,
    loading: true,
    error: null,
  };
}

/**
 * Commit a response. `applied` becomes the control set of the request that ran,
 * with the limit the backend reports and the filter text exactly as it was
 * sent, and the draft follows it — including the filter column, which is reset
 * when the result no longer contains it.
 *
 * `filterInput` is deliberately left alone: text the user has typed but not yet
 * committed is pending input, not a control this response can describe.
 */
export function requestSucceeded(
  state: GridViewState,
  page: TablePage,
): GridViewState {
  const sent: GridControls = {
    ...state.draft,
    pageSize: page.limit,
    filterQuery: normalizeFilter(state.draft.filterQuery),
  };
  const filterColumn = page.columns.includes(sent.filterColumn)
    ? sent.filterColumn
    : (page.columns[0] ?? "");
  const applied: GridControls = { ...sent, filterColumn };
  return {
    ...state,
    page,
    applied,
    draft: { ...applied },
    requestedPage: null,
    loading: false,
    error: null,
  };
}

/**
 * Fail a request. The displayed page and its `loadedPage` stay exactly as they
 * were, the pending target is dropped, and every control rolls back to the last
 * successfully applied request so nothing advertises a request that never ran.
 *
 * The filter box follows the same rule, from the request that actually failed:
 *
 * - the request asked for a **different filter** than the rows on screen are
 *   filtered by — including "no filter" when the user cleared the box — so the
 *   box is restored to the applied text. A blank box next to filtered rows is
 *   the inconsistency this prevents;
 * - the request carried the **applied filter** unchanged (a sort, page-size or
 *   page change while a filter is active), so the box is left exactly as the
 *   user left it, including text that was typed but never sent.
 *
 * Before the first successful page there is nothing to roll back to, so the
 * draft and the box are kept and the error is simply reported.
 */
export function requestFailed(
  state: GridViewState,
  message: string,
): GridViewState {
  if (state.applied === null) {
    return {
      ...state,
      requestedPage: null,
      loading: false,
      error: message,
    };
  }
  const applied = { ...state.applied };
  const filterChanged = state.draft.filterQuery !== applied.filterQuery;
  return {
    ...state,
    draft: applied,
    filterInput: filterChanged ? applied.filterQuery : state.filterInput,
    requestedPage: null,
    loading: false,
    error: message,
  };
}
