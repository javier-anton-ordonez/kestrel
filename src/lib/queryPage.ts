/**
 * The pager arithmetic of the query results: which block of the answer is on
 * screen, which page of it that is, and where the arrows step to. Kept out of
 * `QueryResults.svelte` so the numbers can be checked without a webview
 * (`queryPage.test.ts`), the same reason `gridBody.ts` holds the scroll window.
 *
 * The engine answers every read statement windowed at `QUERY_PAGE_SIZE` rows —
 * the backend constant mirrored here — so a set carries where its window starts
 * and whether another one follows. A statement of at most one page has no
 * offset and no successor, which is what hides the pager and leaves it costing
 * nothing.
 */

import type { QueryRun, QuerySet } from "./types";

export const QUERY_PAGE_SIZE = 1000;

export interface QueryPage {
  /** 0-based index of the first row on screen in the statement's own result. */
  offset: number;
  /** Whether the engine holds a row past the window on screen. */
  hasMore: boolean;
}

/** A first block with nothing after it is a whole answer, not a page of one. */
export function queryPageVisible(page: QueryPage): boolean {
  return page.offset > 0 || page.hasMore;
}

/** The 1-based page the window starts at, in pages of `QUERY_PAGE_SIZE`. */
export function queryPageNumber(offset: number): number {
  return Math.floor(offset / QUERY_PAGE_SIZE) + 1;
}

const grouping = new Intl.NumberFormat("en-US");

/** The rows on screen named by their 1-based positions, or nothing when the
 *  window holds no row. */
export function queryPageRange(offset: number, count: number): string {
  if (count <= 0) return "";
  return `${grouping.format(offset + 1)}–${grouping.format(offset + count)}`;
}

export function queryPageNextOffset(offset: number): number {
  return offset + QUERY_PAGE_SIZE;
}

export function queryPagePreviousOffset(offset: number): number {
  return Math.max(0, offset - QUERY_PAGE_SIZE);
}

/** The same run with one of its sets swapped for `block`: a fetched page
 *  replaces the window on screen and leaves every other set — and the failure,
 *  if the run stopped early — exactly as the run produced them. */
export function queryPageWithBlock(run: QueryRun, setIndex: number, block: QuerySet): QueryRun {
  return {
    ...run,
    sets: run.sets.map((kept, index) => (index === setIndex ? block : kept)),
  };
}
