<!--
  Read-only results for a run: one tab per result set, the rows virtualized with
  the same window arithmetic the data grid uses (`../gridBody`), because a
  `SELECT` with no `LIMIT` can return as many rows as the table has.

  The header lives inside the scroll viewport, sticky over the rows, so both
  share one content box — scrollbar included — and the same gutter + column
  template; kept outside the scroll, its labels would sit a scrollbar-width off
  their columns.

  Nothing here edits: the results of a query are what the engine answered, and
  editing them would mean editing a result set that no table backs.

  The body is a grid the keyboard walks the way the data grid walks it
  (`../gridFocus`): one tab stop, arrows one cell at a time, Tab/Shift+Tab one
  column and out of the grid only from the first or last column. A cell the
  arrows reach can sit outside the virtual window, so a move scrolls first and
  focuses after, once the window has mounted the row.

  The engine answers a statement windowed, so what a tab holds is one block of
  the answer: when another block follows, the footer's arrows ask the workspace
  for it (`../queryPage` holds the arithmetic), and the tab says so instead of
  claiming the window is the whole answer.
-->
<script lang="ts">
  import { exportGrid } from "../api";
  import {
    buildGridExportRequest,
    errorFeedback,
    exportFeedback,
    type TransferNotice,
  } from "../importExport";
  import NoticeBanner from "./NoticeBanner.svelte";
  import PageArrows from "./PageArrows.svelte";
  import { planBody } from "../gridBody";
  import {
    focusStepFor,
    focusSurvives,
    moveFocus,
    scrollToRevealRow,
    tabColumn,
    tabStop,
    type FocusBounds,
    type GridFocus,
  } from "../gridFocus";
  import {
    queryPageNextOffset,
    queryPageNumber,
    queryPagePreviousOffset,
    queryPageRange,
    queryPageVisible,
  } from "../queryPage";
  import { isTabKey } from "../tabKey";
  import { cellText } from "../rowEditing";
  import type { FileFormat, QuerySet } from "../types";

  const ROW_HEIGHT = 30;
  const HEADER_HEIGHT = 34;
  const OVERSCAN = 8;
  const GUTTER_WIDTH = 56;

  let {
    sets,
    active,
    onSelect,
    context,
    onPage,
  }: {
    sets: QuerySet[];
    active: number;
    onSelect: (index: number) => void;
    /** Names the export file: the path of the query these results come from. */
    context: string;
    /** Asks the workspace for another block of the active statement. */
    onPage: (offset: number) => Promise<void>;
  } = $props();

  let scrollTop = $state(0);
  let viewportHeight = $state(0);
  let viewport: HTMLDivElement | undefined = $state();
  let exporting = $state(false);
  let notice = $state<TransferNotice | null>(null);
  let focus = $state<GridFocus>(null);
  let focusPending = $state(false);
  let paging = $state(false);

  const set = $derived(sets[active] ?? null);
  const rows = $derived(set?.rows ?? []);
  const exportable = $derived(set !== null && set.columns.length > 0);
  const pagerVisible = $derived(
    set !== null && queryPageVisible({ offset: set.offset, hasMore: set.has_more }),
  );
  const bodyPlan = $derived(
    planBody({
      storedRowCount: rows.length,
      scrollTop,
      viewportHeight,
      headerHeight: HEADER_HEIGHT,
      rowHeight: ROW_HEIGHT,
      overscan: OVERSCAN,
      draftIndex: -1,
    }),
  );
  const bodyHeight = $derived(bodyPlan.count * ROW_HEIGHT);
  const columns = $derived(set?.columns ?? []);
  const focusBounds = $derived<FocusBounds>({
    rowCount: rows.length,
    columnCount: columns.length,
    pageSize: Math.max(1, Math.floor(Math.max(0, viewportHeight - HEADER_HEIGHT) / ROW_HEIGHT)),
  });
  const focusStop = $derived(tabStop(focus, focusBounds, bodyPlan));

  $effect(() => {
    const kept = focusSurvives(focus, focusBounds);
    if (kept === null) return;
    if (kept.rowIndex === focus?.rowIndex && kept.columnIndex === focus.columnIndex) return;
    focus = kept;
  });

  $effect(() => {
    const cell = focusStop;
    const plan = bodyPlan;
    const box = viewport;
    if (!focusPending || cell === null || box === undefined) return;
    if (cell.rowIndex < plan.first || cell.rowIndex >= plan.last) return;
    const node = box.querySelector<HTMLElement>(`[data-cell="${cell.rowIndex}:${cell.columnIndex}"]`);
    if (node === null) return;
    focusPending = false;
    node.focus();
  });

  function revealRow(rowIndex: number) {
    if (viewport === undefined) return;
    const next = scrollToRevealRow(rowIndex, {
      scrollTop,
      headerHeight: HEADER_HEIGHT,
      rowHeight: ROW_HEIGHT,
      viewportHeight,
    });
    if (next !== scrollTop) viewport.scrollTop = next;
  }

  function focusCell(cell: GridFocus) {
    focus = cell;
    focusPending = true;
    if (cell !== null) revealRow(cell.rowIndex);
  }

  function cellKeydown(event: KeyboardEvent, rowIndex: number, columnIndex: number) {
    if (isTabKey(event)) {
      const step = tabColumn({ rowIndex, columnIndex }, focusBounds, event.shiftKey);
      if (step === null || step === "exit") return;
      event.preventDefault();
      focusCell(step);
      return;
    }
    const step = focusStepFor(event);
    if (step === null) return;
    event.preventDefault();
    focusCell(moveFocus({ rowIndex, columnIndex }, step, focusBounds));
  }

  function cellClicked(rowIndex: number, columnIndex: number) {
    focus = { rowIndex, columnIndex };
  }

  function cellTabIndex(rowIndex: number, columnIndex: number): 0 | -1 {
    const cell = focusStop;
    if (cell === null || cell.rowIndex !== rowIndex || cell.columnIndex !== columnIndex) return -1;
    return 0;
  }

  async function runExport(format: FileFormat) {
    if (exporting || set === null || set.columns.length === 0) return;
    exporting = true;
    notice = null;
    try {
      const result = await exportGrid(
        buildGridExportRequest(format, context, set.columns, set.rows),
      );
      notice = exportFeedback(result);
    } catch (err) {
      notice = errorFeedback(err);
    } finally {
      exporting = false;
    }
  }

  async function turnPage(offset: number) {
    if (paging) return;
    paging = true;
    try {
      await onPage(offset);
      if (viewport !== undefined) viewport.scrollTop = 0;
      scrollTop = 0;
    } finally {
      paging = false;
    }
  }
</script>

<div class="results">
  <div class="results__bar">
    <div class="results__tabs" role="tablist" aria-label="Result sets">
      {#each sets as item, index (index)}
        <button
          class="results__tab"
          class:is-active={index === active}
          role="tab"
          aria-selected={index === active}
          type="button"
          onclick={() => onSelect(index)}
        >
          {index + 1}
          <span class="results__tab-detail">
            {item.columns.length === 0
              ? `${item.affected_rows} affected`
              : `${item.rows.length}${item.has_more ? "+" : ""} rows`}
          </span>
        </button>
      {/each}
    </div>
    <div class="results__export">
      <button
        class="btn btn-secondary"
        type="button"
        onclick={() => void runExport("csv")}
        disabled={exporting || !exportable}
        title="Export this result set to CSV"
      >
        Export CSV
      </button>
      <button
        class="btn btn-secondary"
        type="button"
        onclick={() => void runExport("json")}
        disabled={exporting || !exportable}
        title="Export this result set to JSON"
      >
        Export JSON
      </button>
    </div>
  </div>

  {#if notice !== null}
    <div class="results__notice">
      <NoticeBanner {notice} onDismiss={() => (notice = null)} />
    </div>
  {/if}

  {#if set === null}
    <p class="results__empty">Nothing ran yet.</p>
  {:else if set.columns.length === 0}
    <p class="results__empty">
      Statement at line {set.line} affected {set.affected_rows}
      {set.affected_rows === 1 ? "row" : "rows"}.
    </p>
  {:else if rows.length === 0}
    <p class="results__empty">The statement at line {set.line} returned no rows.</p>
  {:else}
    <div class="results__grid" role="grid" aria-rowcount={rows.length} aria-colcount={columns.length + 1}>
      <div
        class="results__scroll"
        bind:this={viewport}
        bind:clientHeight={viewportHeight}
        onscroll={() => (scrollTop = viewport?.scrollTop ?? 0)}
      >
        <div class="results__header" style:grid-template-columns={`${GUTTER_WIDTH}px 1fr`}>
          <div class="results__corner" role="columnheader" aria-colindex={1}>#</div>
          <div
            class="results__columns"
            role="row"
            style:grid-template-columns={`repeat(${columns.length}, minmax(0, 1fr))`}
          >
            {#each columns as name, index (index)}
              <div class="results__column" role="columnheader" aria-colindex={index + 2}>
                {name}
              </div>
            {/each}
          </div>
        </div>

        <div class="results__body" style:height={`${bodyHeight}px`}>
          {#each rows as row, index (index)}
            {#if index >= bodyPlan.first && index < bodyPlan.last}
              <div
                class="results__row"
                style:grid-template-columns={`${GUTTER_WIDTH}px 1fr`}
                style:transform={`translateY(${index * ROW_HEIGHT}px)`}
                role="row"
                aria-rowindex={index + 1}
              >
                <div class="results__number" role="rowheader">{index + 1}</div>
                <div class="results__cells" style:grid-template-columns={`repeat(${columns.length}, minmax(0, 1fr))`}>
                  {#each row as cell, cellIndex (cellIndex)}
                    <div
                      class="results__cell"
                      class:is-null={cell.type === "null"}
                      title={cellText(cell)}
                      role="gridcell"
                      aria-colindex={cellIndex + 2}
                      tabindex={cellTabIndex(index, cellIndex)}
                      data-cell={`${index}:${cellIndex}`}
                      onclick={() => cellClicked(index, cellIndex)}
                      onkeydown={(event) => cellKeydown(event, index, cellIndex)}
                    >
                      {cellText(cell)}
                    </div>
                  {/each}
                </div>
              </div>
            {/if}
          {/each}
        </div>
      </div>
    </div>
  {/if}

  {#if set !== null && pagerVisible}
    <footer class="pagination-bar">
      <span class="row-range">{queryPageRange(set.offset, rows.length)}</span>
      <span class="page-label">Page {queryPageNumber(set.offset)}</span>
      <PageArrows
        canPrevious={set.offset > 0}
        canNext={set.has_more}
        busy={paging}
        onPrevious={() => void turnPage(queryPagePreviousOffset(set.offset))}
        onNext={() => void turnPage(queryPageNextOffset(set.offset))}
      />
    </footer>
  {/if}
</div>

<style>
  .results {
    display: flex;
    flex-direction: column;
    min-height: 0;
    height: 100%;
    gap: 8px;
  }

  .results__bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex: none;
  }

  .results__export {
    display: flex;
    gap: 6px;
  }

  .results__export .btn {
    height: 28px;
    padding: 0 10px;
  }

  .results__notice {
    flex: none;
  }

  .results__tabs {
    display: flex;
    flex: none;
    gap: 4px;
  }

  .results__tab {
    display: flex;
    gap: 6px;
    align-items: baseline;
    padding: 4px 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface);
    color: var(--text-secondary);
    font-size: var(--font-size-body);
    cursor: pointer;
  }

  .results__tab.is-active {
    border-color: var(--border-strong);
    background: var(--surface-selected);
    color: var(--text-primary);
  }

  .results__tab-detail {
    color: var(--text-muted);
  }

  .results__empty {
    flex: 1;
    margin: 0;
    padding: 16px;
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface);
    color: var(--text-secondary);
    font-size: var(--font-size-body);
  }

  .results__grid {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    overflow: hidden;
    background: var(--surface);
  }

  .results__header {
    position: sticky;
    top: 0;
    z-index: 10;
    display: grid;
    height: 34px;
    border-bottom: 1px solid var(--border-strong);
    background: var(--bg-sidebar);
  }

  .results__corner {
    padding: 8px 10px;
    color: var(--text-muted);
    font-size: var(--font-size-body);
    text-align: right;
  }

  .results__columns {
    display: grid;
    min-width: 0;
  }

  .results__column {
    display: flex;
    align-items: center;
    padding: 0 10px;
    border-left: 1px solid var(--divider);
    color: var(--text-secondary);
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-strong);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .results__scroll {
    flex: 1;
    min-height: 0;
    overflow: auto;
  }

  .results__body {
    position: relative;
  }

  .results__row {
    position: absolute;
    top: 0;
    left: 0;
    display: grid;
    width: 100%;
    height: 30px;
    border-bottom: 1px solid var(--divider);
  }

  .results__number {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    padding: 0 10px;
    color: var(--text-muted);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
  }

  .results__cells {
    display: grid;
    min-width: 0;
  }

  .results__cell {
    padding: 0 10px;
    border-left: 1px solid var(--divider);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    line-height: 30px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .results__cell:focus-visible {
    background: var(--surface-hover);
    outline: 1px solid rgba(40, 104, 246, 0.45);
    outline-offset: -1px;
  }

  .results__cell.is-null {
    color: var(--text-muted);
    font-style: italic;
  }

  .pagination-bar {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
    flex: none;
    min-height: 38px;
    padding: 5px 12px;
    color: var(--text-muted);
    background: var(--bg-sidebar);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    font-size: var(--font-size-body);
  }

  .row-range {
    margin-right: auto;
    font-family: var(--font-code);
  }

  .page-label {
    white-space: nowrap;
  }
</style>