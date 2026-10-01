/**
 * Which rows of the grid body are mounted, and how tall the body has to be for the
 * ones it shows. Kept out of `DataGrid.svelte` so the answer can be checked without
 * a webview (`gridBody.test.ts`), the same reason `gridLayout.ts` holds the column
 * widths: these are arithmetic over the scroll position, not DOM behaviour.
 *
 * The page is the data boundary and the body is a virtual window over it
 * (ADR-006 §3), so only the rows the viewport reaches are mounted. The row being
 * filled in is the one row that is exempt, and it is exempt by *not being a page
 * row*: it is planned separately from the window, so scrolling can never unmount
 * its input. Widening the window instead would mount the whole page to keep one
 * input alive — a thousand rows of DOM for a single editor.
 */

export interface BodyPlan {
  /** First page row the window mounts, inclusive. */
  first: number;
  /** Last page row the window mounts, exclusive. */
  last: number;
  /** Where the draft row sits, or -1 when no draft is open. */
  draft: number;
  /** Rows the body must be tall enough to hold. */
  count: number;
}

export interface BodyPlanRequest {
  /** Page rows the loaded page holds. */
  storedRowCount: number;
  scrollTop: number;
  viewportHeight: number;
  headerHeight: number;
  rowHeight: number;
  /** Rows mounted above and below the viewport. */
  overscan: number;
  /** Where the draft row sits, or -1 when no draft is open. */
  draftIndex: number;
}

export function planBody(request: BodyPlanRequest): BodyPlan {
  const { storedRowCount, headerHeight, rowHeight, overscan } = request;
  const scrollTop = Math.max(0, request.scrollTop - headerHeight);
  const viewportHeight = Math.max(0, request.viewportHeight - headerHeight);
  const first = Math.min(
    storedRowCount,
    Math.max(0, Math.floor(scrollTop / rowHeight) - overscan),
  );
  const visible = Math.ceil(viewportHeight / rowHeight) + overscan * 2;
  const last = Math.min(storedRowCount, first + visible);
  const draft = Math.max(-1, Math.min(request.draftIndex, storedRowCount));
  return {
    first,
    last: Math.max(first, last),
    draft,
    count: Math.max(storedRowCount, draft + 1),
  };
}