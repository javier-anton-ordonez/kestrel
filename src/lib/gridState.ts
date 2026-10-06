// Grid request state — pure, so it can be unit tested without a browser.
//
// `DataGrid.svelte` owns the scroll/viewport refs; everything that decides
// *which request is running* and *which controls describe the rows on screen*
// lives here:
//
// - `draft` is the control set the toolbar offers: the order, the page size and
//   the active filter chips. `buildPageRequest` turns exactly that into the
//   backend request, whose filters are combined with `AND`.
// - `applied` is the control set that produced `page`, the last successful
//   response. It is the only thing the footer and page counter describe.
// - `filterDraft` is the chip being composed (column + operator + raw text). It
//   is the user's own input and reaches the chips through `commitFilterDraft`.
//
// A failed request therefore cannot leave a control (sort, a filter chip, page
// size) advertising a request the backend never served: the draft rolls back to
// `applied` and the rows stay untouched. `pageCount` is derived from `page.limit`
// — the limit that actually produced the rows — not from a page size that failed
// to apply.
//
// The chips survive pagination, a re-sort and a page-size change: those change
// only the request coordinates, never the list.
//
// The tree panel drives the grid from the outside, through the two request
// types below, and `appliedSort`/`appliedFilters` are what the panel and the
// full-table export read back; the panel's *filter* callback points the composer
// at the chip of a column.
//
// That rollback is *within* one table. The grid stays mounted while the user
// walks the object tree, so `page` and `applied` describe *a table*: on a change
// of table they go with it ({@link switchTable}), because a stale page under
// another table's title is a data-integrity failure, not a visual one.
import type {
  ColumnFilter,
  SchemaColumn,
  TablePage,
  TablePageRequest,
  TableSort,
} from "./types";
// The extension is spelled out because this is the first *value* import between
// two pure modules here, and `node --test` resolves it: a type-only import is
// erased before the runner ever sees the specifier.
import {
  addFilter,
  filtersEqual,
  makeFilter,
  removeFilterAt,
  removeFilterMatching,
  reconcileFilterDraft,
  reconcileFilters,
  type FilterDraft,
} from "./gridFilters.ts";
import { nextSort } from "./schemaTree.ts";

export const DEFAULT_PAGE_SIZE = 500;

/** The order the object tree asks the grid for; `null` asks for none. */
export interface GridSortRequest {
  table: string;
  column: string | null;
  ascending: boolean;
}

/** The column the object tree points the composer at. */
export interface GridFilterRequest {
  table: string;
  column: string;
}

/** The control set a grid request is built from. */
export interface GridControls {
  sortColumn: string | null;
  sortAscending: boolean;
  filters: ColumnFilter[];
  pageSize: number;
}

export interface GridViewState {
  page: TablePage | null;
  applied: GridControls | null;
  draft: GridControls;
  /** The chip being composed: a column, an operator and raw text. */
  filterDraft: FilterDraft;
  requestedPage: number | null;
  loading: boolean;
  error: string | null;
}

export function createControls(pageSize: number = DEFAULT_PAGE_SIZE): GridControls {
  return {
    sortColumn: null,
    sortAscending: true,
    filters: [],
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
    draft: createControls(pageSize),
    filterDraft: { column: columns[0] ?? "", operator: "contains", value: "" },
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
 * The filters the loaded rows are really filtered by, as {@link buildPageRequest}
 * would carry them. `applied` and not `draft`, for the same reason as
 * {@link appliedSort}: a consumer that describes the rows on screen (a
 * full-table export) must not pick up a chip the backend never served.
 */
export function appliedFilters(state: GridViewState): ColumnFilter[] {
  return state.applied?.filters ?? [];
}

/**
 * The controls a newly selected table can still express. Page size survives, and
 * so do the order and the filters when the new table has the same columns: only
 * what the new table cannot show is dropped. A filter on a column it does not
 * have goes, because a condition on a missing column can only error.
 *
 * The composer is reconciled by family, not just by name: a column that keeps its
 * name but changes family would leave the old operator without an option in the
 * toolbar's select, so it moves to the family's default and the value typed for
 * the old comparison goes with it.
 */
export function reconcileColumns(
  state: GridViewState,
  columns: SchemaColumn[],
): GridViewState {
  const names = columns.map((column) => column.name);
  const sortColumn =
    state.draft.sortColumn !== null && names.includes(state.draft.sortColumn)
      ? state.draft.sortColumn
      : null;
  const filters = reconcileFilters(state.draft.filters, names);
  const filterDraft = reconcileFilterDraftColumn(state.filterDraft, columns);
  if (
    sortColumn === state.draft.sortColumn &&
    filters === state.draft.filters &&
    filterDraft === state.filterDraft
  ) {
    return state;
  }
  return {
    ...state,
    draft: { ...state.draft, sortColumn, filters },
    filterDraft,
  };
}

function reconcileFilterDraftColumn(
  draft: FilterDraft,
  columns: SchemaColumn[],
): FilterDraft {
  const target = columns.find((column) => column.name === draft.column) ?? columns[0];
  if (target === undefined) {
    return draft.column === "" && draft.value === ""
      ? draft
      : { ...draft, column: "", value: "" };
  }
  const operator = reconcileFilterDraft(draft, target.dataType).operator;
  if (target.name === draft.column && operator === draft.operator) return draft;
  return { ...draft, column: target.name, operator, value: "" };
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
  const base =
    pending !== null && pending.table === table
      ? { column: pending.column, ascending: pending.ascending }
      : { column: null, ascending: true };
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
  columns: SchemaColumn[],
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
 * and a filter the new table can still express carry over.
 */
export function switchTable(
  state: GridViewState,
  table: string,
  columns: SchemaColumn[],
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
 * Point the composer at the requested column: the first of its chips when the
 * grid has any (the raw value is loaded so the user edits it), an empty box
 * otherwise. The state is returned unchanged when the composer already points
 * there with the same value, so a second click on the same icon asks for nothing
 * new. The chips on other columns are left alone.
 */
export function applyFilterRequest(
  state: GridViewState,
  request: GridFilterRequest,
): GridViewState {
  const chip = state.draft.filters.find((filter) => filter.column === request.column);
  const filterDraft: FilterDraft =
    chip === undefined
      ? { ...state.filterDraft, column: request.column, value: "" }
      : {
          ...state.filterDraft,
          column: request.column,
          operator: chip.operator,
          value: chip.value ?? "",
        };
  if (
    filterDraft.column === state.filterDraft.column &&
    filterDraft.value === state.filterDraft.value
  ) {
    return state;
  }
  return { ...state, filterDraft };
}

/**
 * Record raw typing in the composer. This is the user's own pending text: it
 * reaches the chips through {@link commitFilterDraft}, and no request carries
 * it before then, so a response for an older control set cannot swallow it.
 */
export function withFilterValue(state: GridViewState, value: string): GridViewState {
  return { ...state, filterDraft: { ...state.filterDraft, value } };
}

/** Point the composer at a column, or switch its operator. */
export function withFilterDraft(
  state: GridViewState,
  patch: Partial<FilterDraft>,
): GridViewState {
  return { ...state, filterDraft: { ...state.filterDraft, ...patch } };
}

/**
 * Commit the composer into the chips. A value-taking operator with a blank value
 * removes the chip that shares the composer's `(column, operator)`; any other
 * draft replaces that same chip. A new identity at the limit is refused here, and
 * the UI must not have offered it. Returns the state unchanged when the commit
 * would not change the list, so a debounce that fires after an unrelated request
 * sends no redundant request.
 */
export function commitFilterDraft(state: GridViewState): GridViewState {
  return commitDraft(state, state.filterDraft);
}

/** Empty the composer value and drop the chip it described, if any. */
export function clearFilterDraft(state: GridViewState): GridViewState {
  return commitDraft(state, { ...state.filterDraft, value: "" });
}

/** Remove the chip at one position (its × button). */
export function removeFilterChip(
  state: GridViewState,
  index: number,
): GridViewState {
  const filters = removeFilterAt(state.draft.filters, index);
  if (filters === state.draft.filters) return state;
  return { ...state, draft: { ...state.draft, filters } };
}

/** Drop every chip at once. */
export function clearFilterChips(state: GridViewState): GridViewState {
  if (state.draft.filters.length === 0) return state;
  return { ...state, draft: { ...state.draft, filters: [] } };
}

/** Keep the composer's operator inside the operators its column offers. */
export function reconcileFilterDraftType(
  state: GridViewState,
  dataType: string,
): GridViewState {
  const filterDraft = reconcileFilterDraft(state.filterDraft, dataType);
  return filterDraft === state.filterDraft ? state : { ...state, filterDraft };
}

/**
 * The commit shared by {@link commitFilterDraft} and {@link clearFilterDraft}.
 * A blank value on a value-taking operator removes the chip of the composer's
 * `(column, operator)`; another condition on the same column is not touched.
 */
function commitDraft(state: GridViewState, draft: FilterDraft): GridViewState {
  const filter = makeFilter(draft.column, draft.operator, draft.value);
  const filters =
    filter === null
      ? removeFilterMatching(state.draft.filters, draft.column, draft.operator)
      : addFilter(state.draft.filters, filter);
  if (filters === state.draft.filters && draft === state.filterDraft) return state;
  return {
    ...state,
    filterDraft: draft,
    draft: filters === state.draft.filters ? state.draft : { ...state.draft, filters },
  };
}

/** Translate the toolbar controls into one bounded backend request. */
export function buildPageRequest(
  table: string,
  controls: GridControls,
  targetPage: number,
): TablePageRequest {
  const page = Math.max(1, Math.floor(targetPage));
  return {
    table,
    offset: (page - 1) * Math.max(1, controls.pageSize),
    limit: Math.max(1, controls.pageSize),
    sort:
      controls.sortColumn === null
        ? null
        : { column: controls.sortColumn, ascending: controls.sortAscending },
    filters: [...controls.filters],
  };
}

/** Replace part of the draft (sort click, page size). */
export function withControls(
  state: GridViewState,
  patch: Partial<GridControls>,
): GridViewState {
  return { ...state, draft: { ...state.draft, ...patch } };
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
 * with the limit the backend reports, and the draft follows it.
 *
 * `filterDraft` is deliberately left alone: a value the user has typed but not
 * yet committed is pending input, not a control this response can describe.
 */
export function requestSucceeded(
  state: GridViewState,
  page: TablePage,
): GridViewState {
  const sent: GridControls = { ...state.draft, pageSize: page.limit };
  return {
    ...state,
    page,
    applied: sent,
    draft: { ...sent },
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
 * The composer follows the same rule: when the failed request changed the chips,
 * it is restored to the applied value of the column it points at, so the text
 * next to the rows is the one those rows obey; when the request did not change
 * the chips (a sort, a page-size or a page change while filters are active), the
 * text the user has typed but not sent is left alone.
 *
 * Before the first successful page there is nothing to roll back to, so the
 * draft and the composer are kept and the error is simply reported.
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
  const filtersChanged = !filtersEqual(state.draft.filters, applied.filters);
  const filterDraft = filtersChanged
    ? restoreDraft(state.filterDraft, applied.filters)
    : state.filterDraft;
  return {
    ...state,
    draft: applied,
    filterDraft,
    requestedPage: null,
    loading: false,
    error: message,
  };
}

/** The composer value the applied chips describe, after a rolled-back request. */
function restoreDraft(draft: FilterDraft, filters: ColumnFilter[]): FilterDraft {
  const applied = filters.find((filter) => filter.column === draft.column);
  if (applied === undefined) return { ...draft, value: "" };
  return { ...draft, operator: applied.operator, value: applied.value ?? "" };
}