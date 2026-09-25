// KES-5 grid request state — pure, so it can be unit tested without a browser.
//
// `DataGrid.svelte` owns the scroll/viewport refs; everything that decides
// *which request is running* and *which controls describe the rows on screen*
// lives here:
//
// - `draft` is what the toolbar shows right now (the user's pending choice).
// - `applied` is the control set that produced `page`, the last successful
//   response. It is the only thing the footer and page counter describe.
//
// A failed request therefore cannot leave a control (sort, filter column,
// filter text, page size) advertising a request the backend never served: the
// draft rolls back to `applied` and the rows stay untouched. `pageCount` is
// derived from `page.limit` — the limit that actually produced the rows — not
// from a page size that failed to apply.
import type { TablePage, TablePageRequest } from "./types";

export const DEFAULT_PAGE_SIZE = 500;

/** The controls that describe one table-grid request. */
export interface GridControls {
  sortColumn: string | null;
  sortAscending: boolean;
  filterColumn: string;
  filterQuery: string;
  pageSize: number;
}

/** Everything the grid needs to render, without any DOM reference. */
export interface GridViewState {
  /** Columns and rows of the last successful page; null before the first one. */
  page: TablePage | null;
  /** Controls that produced `page`; null until the first successful page. */
  applied: GridControls | null;
  /** Controls the toolbar currently shows. */
  draft: GridControls;
  /** Pending navigation target, committed only after a successful response. */
  requestedPage: number | null;
  loading: boolean;
  error: string | null;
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
    filter:
      controls.filterQuery.trim() === "" || controls.filterColumn === ""
        ? null
        : { column: controls.filterColumn, query: controls.filterQuery },
  };
}

/** Replace part of the draft (sort click, filter edit, page-size change). */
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
 * with the limit the backend reports, and the draft follows it — including the
 * filter column, which is reset when the result no longer contains it.
 */
export function requestSucceeded(
  state: GridViewState,
  page: TablePage,
): GridViewState {
  const requested: GridControls = { ...state.draft, pageSize: page.limit };
  const filterColumn = page.columns.includes(requested.filterColumn)
    ? requested.filterColumn
    : (page.columns[0] ?? "");
  const applied: GridControls = { ...requested, filterColumn };
  return {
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
 */
export function requestFailed(
  state: GridViewState,
  message: string,
): GridViewState {
  return {
    ...state,
    draft: state.applied === null ? state.draft : { ...state.applied },
    requestedPage: null,
    loading: false,
    error: message,
  };
}

/** Filter text of the request that produced the rows on screen. */
export function appliedFilterQuery(state: GridViewState): string {
  return (state.applied ?? state.draft).filterQuery;
}
