<script lang="ts">
  // Server-paginated + client-virtualized SQL data grid.
  // Rust returns at most one bounded page (default 500 rows); this component
  // mounts only the rows intersecting the viewport plus a small overscan.
  //
  // The request/controls state machine lives in `../gridState` (pure, unit
  // tested with `npm test`): `draft` is what the toolbar shows, `applied` is
  // the control set that produced the rows on screen, and a failed request
  // rolls the draft back, so no control or footer ever advertises a request the
  // backend did not serve. That is a statement about one table: a change of
  // table drops the served page instead of rolling back onto it.
  //
  // The object tree beside it drives this grid from the outside: it asks for a
  // table, an order and a filter column through the `*Request` props, and reads
  // back the order the rows are really in through `onSortApplied`, so the tree
  // never claims a column is sorted when a failed request rolled it back.
  import { onDestroy, tick, untrack } from "svelte";
  import { describeInvokeError, getTablePage } from "../api";
  import { rowNumberColumnWidth } from "../gridLayout";
  import {
    appliedSort,
    applyFilterInput,
    applyFilterRequest,
    applySortRequest,
    buildPageRequest,
    clearFilterInput,
    createGridState,
    hasFilterText,
    pageCountFor,
    pageNumberFor,
    requestFailed,
    requestStarted,
    requestSucceeded,
    switchTable,
    withControls,
    withFilterInput,
    withSort,
    type GridFilterRequest,
    type GridSortRequest,
  } from "../gridState";
  import {
    NO_SORT,
    nextSort,
    sortDirectionOf,
    sortGlyph,
    typeGlyph as typeGlyphOf,
    type TreeSort,
  } from "../schemaTree";
  import type {
    ConnectionEntry,
    SchemaObject,
    TableCell,
    TableSort,
  } from "../types";

  const ROW_HEIGHT = 30;
  const HEADER_HEIGHT = 34;
  const OVERSCAN = 8;
  const FILTER_DEBOUNCE_MS = 300;

  let {
    connection,
    table,
    sortRequest = null,
    filterRequest = null,
    onSortApplied,
    onFilterColumnApplied,
  }: {
    connection: ConnectionEntry;
    table: SchemaObject;
    /** Order the object tree asks for; `null` asks for none. */
    sortRequest?: GridSortRequest | null;
    /** Column the object tree points the filter at, with an empty box. */
    filterRequest?: GridFilterRequest | null;
    /** The order the rows on screen are in, for the tree to mark. */
    onSortApplied?: (sort: TableSort | null) => void;
    /** The column the filter box is set to, for the tree to mark. */
    onFilterColumnApplied?: (column: string) => void;
  } = $props();

  let view = $state(createGridState());
  let scrollTop = $state(0);
  let viewportHeight = $state(0);
  let viewport = $state<HTMLDivElement | null>(null);
  let filterBox = $state<HTMLInputElement | null>(null);

  let requestVersion = 0;
  let destroyed = false;
  let filterTimer: ReturnType<typeof setTimeout> | null = null;

  const page = $derived(view.page);
  const rows = $derived(page?.rows ?? []);
  const columns = $derived(page?.columns ?? table.columns.map((column) => column.name));
  const totalRows = $derived(page?.totalRows ?? 0);
  const loading = $derived(view.loading);
  const error = $derived(view.error);
  const requestedPage = $derived(view.requestedPage);
  const sortColumn = $derived(view.draft.sortColumn);
  const sortAscending = $derived(view.draft.sortAscending);
  // The order the headers describe. `../schemaTree` answers what a given column
  // header shows, so the grid header and the tree row cannot disagree on it.
  const draftSort = $derived<TreeSort>({
    column: sortColumn,
    ascending: sortAscending,
  });
  const filterColumn = $derived(view.draft.filterColumn);
  const pageSize = $derived(view.draft.pageSize);
  // Raw filter-box text. It is the user's own: only typing, Clear and a failed
  // request that changed the filter write it, so text typed but not yet sent
  // survives an unrelated request.
  const filterInput = $derived(view.filterInput);
  // The Clear control must not offer to clear a filter that was never applied.
  const filterClearable = $derived(hasFilterText(view.filterInput));
  // The page the rows on screen represent, including a server-side clamp. The
  // pending navigation target stays separate until the backend confirms it.
  const loadedPage = $derived(page === null ? 1 : pageNumberFor(page));
  // Page count of the *loaded* result: the divisor is the limit that produced
  // the rows, never a page size that has not been loaded.
  const pageCount = $derived(pageCountFor(page, view.draft.pageSize));
  const bodyHeight = $derived(rows.length * ROW_HEIGHT);
  const rowNumberWidth = $derived(rowNumberColumnWidth(formatNumber(totalRows)));
  const gridTemplate = $derived(
    `${rowNumberWidth}px repeat(${Math.max(columns.length, 1)}, minmax(160px, 1fr))`,
  );
  const gridMinWidth = $derived(rowNumberWidth + Math.max(columns.length, 1) * 180);
  const firstVisibleNumber = $derived(page && rows.length > 0 ? page.offset + 1 : 0);
  const lastVisibleNumber = $derived(page ? page.offset + rows.length : 0);

  const visibleRange = $derived.by(() => {
    const bodyScrollTop = Math.max(0, scrollTop - HEADER_HEIGHT);
    const bodyViewportHeight = Math.max(0, viewportHeight - HEADER_HEIGHT);
    const first = Math.max(
      0,
      Math.floor(bodyScrollTop / ROW_HEIGHT) - OVERSCAN,
    );
    const visibleCount =
      Math.ceil(bodyViewportHeight / ROW_HEIGHT) + OVERSCAN * 2;
    const last = Math.min(rows.length, first + visibleCount);
    return { first, last };
  });

  const visibleRows = $derived.by(() =>
    rows.slice(visibleRange.first, visibleRange.last).map((cells, index) => {
      const rowIndex = visibleRange.first + index;
      return {
        key: `${page?.offset ?? 0}:${rowIndex}`,
        cells,
        rowIndex,
        rowNumber: (page?.offset ?? 0) + rowIndex + 1,
      };
    }),
  );

  onDestroy(() => {
    destroyed = true;
    requestVersion += 1;
    cancelFilterTimer();
  });

  // Selecting another table in the tree keeps the grid mounted, so the state the
  // user set (page size, the order, the filter) survives the switch — and what
  // the table being left *served* does not, which is why the switch goes through
  // `switchTable`. Keyed by connection and table, so a tree refresh that hands
  // over an equal table is not a second load, while a switch of connection
  // always is.
  let loadedKey: string | null = null;

  $effect(() => {
    const key = `${connection.id}/${table.name}`;
    untrack(() => {
      if (key === loadedKey) return;
      loadedKey = key;
      view = switchTable(
        view,
        table.name,
        table.columns.map((column) => column.name),
        sortRequest,
        filterRequest,
      );
      void load(1);
    });
  });

  // The tree's order click. A request naming another table is ignored, so a
  // click on a table the user has already left cannot reorder the one shown.
  $effect(() => {
    const request = sortRequest;
    const name = table.name;
    untrack(() => {
      if (request === null || request.table !== name) return;
      const next = applySortRequest(view, request);
      if (next === view) return;
      view = next;
      void load(1);
    });
  });

  // The tree's filter icon: select the column, empty the box, hand it over
  // focused — the request says which column, the user types the value.
  $effect(() => {
    const request = filterRequest;
    const name = table.name;
    untrack(() => {
      if (request === null || request.table !== name) return;
      cancelFilterTimer();
      const next = applyFilterRequest(view, request);
      if (next !== view) {
        view = next;
        void load(1);
      }
      void tick().then(() => filterBox?.focus());
    });
  });

  async function load(targetPage: number = loadedPage) {
    const version = ++requestVersion;
    // Keep the loaded rows/page visible while a new page is pending. The
    // footer continues to describe `page`; this target is committed only after
    // a successful response, so a failed navigation cannot leave the two out
    // of sync.
    view = requestStarted(view, targetPage);
    scrollTop = 0;
    viewport?.scrollTo({ top: 0 });

    const request = buildPageRequest(table.name, view.draft, targetPage);

    try {
      const result = await getTablePage(connection, request);
      if (destroyed || version !== requestVersion) return;
      // Commits the controls, the page and the clamped page number together.
      view = requestSucceeded(view, result);
    } catch (err) {
      if (destroyed || version !== requestVersion) return;
      // Keep the last successful page and its rows together, drop the pending
      // target and roll every control — including the filter box, when this
      // request is the one that changed the filter — back to the request that
      // produced them.
      view = requestFailed(view, describeInvokeError(err));
    }
    // Reported from `applied`, after any rollback, so the tree marks the column
    // the rows on screen are really ordered by and filtered by.
    onSortApplied?.(appliedSort(view));
    onFilterColumnApplied?.(view.applied?.filterColumn ?? view.draft.filterColumn);
  }

  function sortBy(column: string) {
    view = withSort(view, nextSort(draftSort, column));
    void load(1);
  }

  function clearSort() {
    if (sortColumn === null) return;
    view = withSort(view, NO_SORT);
    void load(1);
  }

  function cancelFilterTimer() {
    if (filterTimer !== null) clearTimeout(filterTimer);
    filterTimer = null;
  }

  /**
   * Typing records the raw text and re-arms the debounce; the debounce then
   * commits it to the draft and asks for a page. A pending keystroke is never
   * dropped by a request that was started for another control.
   */
  function filterTyped(event: Event) {
    view = withFilterInput(view, (event.currentTarget as HTMLInputElement).value);
    queueFilter();
  }

  function queueFilter() {
    cancelFilterTimer();
    filterTimer = setTimeout(applyFilter, FILTER_DEBOUNCE_MS);
  }

  function applyFilter() {
    cancelFilterTimer();
    const next = applyFilterInput(view);
    // Unchanged normalized text: nothing to ask the backend for.
    if (next === view) return;
    view = next;
    void load(1);
  }

  function clearFilter() {
    // Drop the pending debounce too, so a queued commit cannot re-apply the
    // text the user just cleared.
    cancelFilterTimer();
    const next = clearFilterInput(view);
    if (next.draft === view.draft) {
      view = next;
      return;
    }
    view = next;
    void load(1);
  }

  function filterColumnChanged(event: Event) {
    const next = (event.currentTarget as HTMLSelectElement).value;
    if (next === filterColumn) return;
    view = withControls(view, { filterColumn: next });
    void load(1);
  }

  function pageSizeChanged(event: Event) {
    const next = Number((event.currentTarget as HTMLSelectElement).value);
    if (next === pageSize) return;
    view = withControls(view, { pageSize: next });
    void load(1);
  }

  function goToPage(nextPage: number) {
    const bounded = Math.min(pageCount, Math.max(1, nextPage));
    if (bounded === loadedPage || bounded === requestedPage) return;
    void load(bounded);
  }

  function handleScroll(event: Event) {
    scrollTop = (event.currentTarget as HTMLDivElement).scrollTop;
  }

  function typeGlyph(name: string): string {
    const type = table.columns.find((column) => column.name === name)?.dataType ?? "";
    return typeGlyphOf(type);
  }

  function isPrimaryKey(name: string): boolean {
    return table.primaryKey.includes(name);
  }

  function orderGlyph(name: string): string {
    return sortGlyph(sortDirectionOf(draftSort, name));
  }

  function cellText(cell: TableCell | undefined): string {
    if (cell === undefined) return "";
    switch (cell.type) {
      case "null":
        return "NULL";
      case "integer":
      case "real":
        // Rust sends the exact decimal string, so a large i64 keeps every digit
        // and a non-finite real stays visible. Never re-parse it as a double.
        return cell.value;
      case "text":
        return cell.value;
      case "blob":
        return `<blob: ${cell.value.byteLength} bytes>`;
    }
  }

  function cellIsNull(cell: TableCell | undefined): boolean {
    return cell?.type === "null";
  }

  /** `NaN`, `Infinity` and `-Infinity` are real data, not a missing value. */
  function cellIsNonFinite(cell: TableCell | undefined): boolean {
    return (
      cell?.type === "real" &&
      (cell.value === "NaN" || cell.value === "Infinity" || cell.value === "-Infinity")
    );
  }

  function formatNumber(value: number): string {
    return new Intl.NumberFormat().format(value);
  }
</script>

{#snippet iconRefresh()}
  <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor"
    stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M21 12a9 9 0 1 1-2.64-6.36" />
    <path d="M21 3v6h-6" />
  </svg>
{/snippet}

{#snippet iconFilter()}
  <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor"
    stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M4 5h16l-6 7v5l-4 2v-7Z" />
  </svg>
{/snippet}

{#snippet iconTable()}
  <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor"
    stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <rect x="3" y="3" width="18" height="18" rx="2" />
    <path d="M3 9h18M9 3v18" />
  </svg>
{/snippet}

{#snippet iconPrevious()}
  <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor"
    stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="m15 18-6-6 6-6" />
  </svg>
{/snippet}

{#snippet iconNext()}
  <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor"
    stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="m9 18 6-6-6-6" />
  </svg>
{/snippet}

<div class="data-view">
  <header class="grid-titlebar">
    <span class:view-badge={table.kind === "view"} class="table-badge" aria-hidden="true">
      {@render iconTable()}
    </span>
    <div class="title-copy">
      <h1>{table.name}</h1>
      <span>
        {table.kind === "view" ? "View" : "Table"}
        {#if page !== null}
          · {formatNumber(page.rows.length)} loaded of {formatNumber(totalRows)} rows
        {/if}
      </span>
    </div>
    <span class="sort-summary" class:sort-summary--active={sortColumn !== null}>
      {sortColumn === null
        ? "Unsorted"
        : `Sorted by ${sortColumn} ${orderGlyph(sortColumn)}`}
    </span>
    <button class="btn btn-secondary refresh-button" type="button" onclick={() => void load()}
      disabled={loading}>
      <span class:spin={loading}>{@render iconRefresh()}</span>
      {loading ? "Loading…" : "Refresh"}
    </button>
  </header>

  <div class="grid-toolbar">
    <div class="filter-group">
      <span class="filter-label">{@render iconFilter()} Filter</span>
      <select value={filterColumn} onchange={filterColumnChanged}
        aria-label="Filter column" disabled={columns.length === 0}>
        {#each columns as column (column)}
          <option value={column}>{column}</option>
        {/each}
      </select>
      <input
        class="filter-input"
        type="search"
        bind:this={filterBox}
        value={filterInput}
        oninput={filterTyped}
        onkeydown={(event) => {
          if (event.key === "Enter") {
            event.preventDefault();
            applyFilter();
          }
        }}
        placeholder="Contains…"
        aria-label={`Filter ${filterColumn || "rows"}`}
        disabled={columns.length === 0}
        maxlength="1024"
      />
      {#if filterClearable}
        <button class="clear-filter" type="button" onclick={clearFilter}>Clear</button>
      {/if}
    </div>
    {#if sortColumn !== null}
      <button class="clear-sort" type="button" onclick={clearSort}>Clear sort</button>
    {/if}
    <span class="virtual-note">
      Virtualized · {visibleRows.length} rows mounted
    </span>
  </div>

  {#if error !== null}
    <div class="grid-error" role="alert">
      <span>{error}</span>
      <button class="btn btn-ghost" type="button" onclick={() => void load()}>Retry</button>
    </div>
  {/if}

  <div class="grid-frame">
    <div
      class="grid-scroll"
      bind:this={viewport}
      bind:clientHeight={viewportHeight}
      onscroll={handleScroll}
      role="grid"
      aria-label={`${table.name} data`}
      aria-rowcount={totalRows}
      aria-colcount={columns.length + 1}
    >
      <div class="grid-canvas" style:min-width={`${gridMinWidth}px`}>
        <div class="grid-header" style:grid-template-columns={gridTemplate} role="row">
          <div class="header-number" role="columnheader">#</div>
          {#each columns as column (column)}
            <div
              class="header-cell"
              class:header-cell--active={sortColumn === column}
              role="columnheader"
              aria-sort={sortDirectionOf(draftSort, column)}
            >
              <button type="button" onclick={() => sortBy(column)}
                title={`Sort by ${column}`}>
                <span class="type-glyph">{typeGlyph(column)}</span>
                {#if isPrimaryKey(column)}
                  <span class="pk-glyph" title="Primary key">PK</span>
                {/if}
                <span class="column-name">{column}</span>
                <span class="sort-glyph" aria-hidden="true">
                  {orderGlyph(column)}
                </span>
              </button>
            </div>
          {/each}
        </div>

        <div class="grid-body" style:height={`${bodyHeight}px`}>
          {#each visibleRows as row (row.key)}
            <div
              class="grid-row"
              style:grid-template-columns={gridTemplate}
              style:transform={`translateY(${row.rowIndex * ROW_HEIGHT}px)`}
              role="row"
              aria-rowindex={row.rowNumber}
            >
              <div class="row-number" role="rowheader">{formatNumber(row.rowNumber)}</div>
              {#each columns as column, columnIndex (column)}
                <div
                  class="data-cell"
                  class:data-cell--null={cellIsNull(row.cells[columnIndex])}
                  class:data-cell--nonfinite={cellIsNonFinite(row.cells[columnIndex])}
                  role="gridcell"
                  title={cellText(row.cells[columnIndex])}
                >
                  {cellText(row.cells[columnIndex])}
                </div>
              {/each}
            </div>
          {/each}
        </div>
      </div>
    </div>

    {#if loading}
      <div class="loading-indicator" aria-live="polite">
        <span class="spinner" aria-hidden="true"></span>
        Querying…
      </div>
    {/if}

    {#if page !== null && totalRows === 0 && !loading}
      <div class="grid-empty">No rows match this filter.</div>
    {/if}
  </div>

  <footer class="pagination-bar">
    <span class="row-range">
      {#if totalRows === 0}
        0 rows
      {:else}
        {formatNumber(firstVisibleNumber)}–{formatNumber(lastVisibleNumber)}
        of {formatNumber(totalRows)}
      {/if}
    </span>
    <span class="page-size-label" id={`${table.name}-page-size`}>Rows per page</span>
    <select
      aria-labelledby={`${table.name}-page-size`}
      value={pageSize}
      onchange={pageSizeChanged}
    >
      <option value={100}>100</option>
      <option value={500}>500</option>
      <option value={1000}>1,000</option>
    </select>
    <span class="page-label">Page {formatNumber(loadedPage)} of {formatNumber(pageCount)}</span>
    {#if loading && requestedPage !== null && requestedPage !== loadedPage}
      <span class="page-pending" aria-live="polite">
        Loading page {formatNumber(requestedPage)}…
      </span>
    {/if}
    <div class="page-buttons">
      <button type="button" aria-label="Previous page" title="Previous page"
        disabled={loadedPage <= 1 || loading} onclick={() => goToPage(loadedPage - 1)}>
        {@render iconPrevious()}
      </button>
      <button type="button" aria-label="Next page" title="Next page"
        disabled={loadedPage >= pageCount || loading} onclick={() => goToPage(loadedPage + 1)}>
        {@render iconNext()}
      </button>
    </div>
  </footer>
</div>

<style>
  .data-view {
    display: flex;
    flex-direction: column;
    width: 100%;
    height: 100%;
    min-width: 0;
    min-height: 0;
    background: var(--bg);
  }

  .grid-titlebar {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 54px;
    padding: 8px 12px;
    border-bottom: 1px solid var(--divider);
    background: var(--bg-sidebar);
  }

  .table-badge,
  .filter-label {
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }

  .table-badge {
    width: 28px;
    height: 28px;
    flex-shrink: 0;
    color: var(--green);
    background: rgba(37, 201, 138, 0.1);
    border: 1px solid rgba(37, 201, 138, 0.24);
    border-radius: var(--radius-md);
  }

  .table-badge.view-badge {
    color: var(--accent);
    background: rgba(40, 104, 246, 0.1);
    border-color: rgba(40, 104, 246, 0.28);
  }

  .title-copy {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .title-copy h1 {
    margin: 0;
    color: var(--text-primary);
    font-size: var(--font-size-title);
    font-weight: var(--font-weight-strong);
    line-height: 1.25;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .title-copy span {
    color: var(--text-muted);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .sort-summary {
    margin-left: auto;
    padding: 3px 8px;
    color: var(--text-muted);
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    font-size: var(--font-size-body);
    white-space: nowrap;
  }

  .sort-summary--active {
    color: var(--accent);
    border-color: rgba(40, 104, 246, 0.32);
  }

  .refresh-button {
    height: 30px;
    padding: 0 10px;
    font-size: var(--font-size-body);
  }

  .refresh-button span {
    display: inline-flex;
  }

  .refresh-button span.spin {
    animation: grid-spin 0.8s linear infinite;
  }

  @keyframes grid-spin {
    to {
      transform: rotate(360deg);
    }
  }

  .grid-toolbar {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 42px;
    padding: 6px 12px;
    background: var(--bg-sidebar);
    border-bottom: 1px solid var(--divider);
  }

  .filter-group {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }

  .filter-label {
    gap: 5px;
    flex-shrink: 0;
    color: var(--text-secondary);
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-regular);
  }

  .filter-group select,
  .filter-input,
  .pagination-bar select {
    color: var(--text-primary);
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    font-family: var(--font-ui);
    font-size: var(--font-size-body);
  }

  .filter-group select {
    width: 130px;
    height: 28px;
    padding: 0 7px;
  }

  .filter-input {
    width: min(220px, 26vw);
    min-width: 110px;
    height: 28px;
    padding: 0 8px;
    font-family: var(--font-code);
  }

  .filter-input:focus,
  .filter-group select:focus,
  .pagination-bar select:focus {
    outline: none;
    border-color: var(--accent);
    box-shadow: var(--focus-ring);
  }

  .clear-filter,
  .clear-sort {
    height: 26px;
    padding: 0 7px;
    color: var(--text-muted);
    background: transparent;
    border: 0;
    border-radius: var(--radius-sm);
    font-size: var(--font-size-body);
    cursor: pointer;
  }

  .clear-filter:hover,
  .clear-sort:hover {
    color: var(--text-primary);
    background: var(--surface-hover);
  }

  .virtual-note {
    margin-left: auto;
    color: var(--text-disabled);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    white-space: nowrap;
    user-select: none;
  }

  .grid-error {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin: 8px 12px 0;
    padding: 7px 9px;
    color: var(--error);
    background: rgba(227, 75, 82, 0.08);
    border: 1px solid rgba(227, 75, 82, 0.28);
    border-radius: var(--radius-md);
    font-size: var(--font-size-body);
  }

  .grid-error .btn {
    height: 26px;
    flex-shrink: 0;
    font-size: var(--font-size-body);
  }

  .grid-frame {
    position: relative;
    flex: 1;
    min-height: 0;
    margin: 8px 12px;
    overflow: hidden;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
  }

  .grid-scroll {
    width: 100%;
    height: 100%;
    overflow: auto;
    overscroll-behavior: contain;
  }

  .grid-canvas {
    position: relative;
    min-height: 100%;
    background: var(--bg);
  }

  .grid-header {
    position: sticky;
    top: 0;
    z-index: 10;
    display: grid;
    height: 34px;
    background: #18191d;
    border-bottom: 1px solid var(--border-strong);
    box-shadow: 0 1px 0 rgba(0, 0, 0, 0.18);
  }

  .header-number,
  .header-cell {
    min-width: 0;
    border-right: 1px solid var(--divider);
  }

  .header-number {
    position: sticky;
    left: 0;
    z-index: 12;
    display: grid;
    place-items: center;
    color: var(--text-disabled);
    background: #18191d;
    border-right-color: var(--border-strong);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    user-select: none;
  }

  .header-cell button {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    height: 100%;
    min-width: 0;
    padding: 0 8px;
    color: var(--text-secondary);
    background: transparent;
    border: 0;
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-strong);
    text-align: left;
    cursor: pointer;
    user-select: none;
  }

  .header-cell button:hover {
    color: var(--text-primary);
    background: var(--surface-hover);
  }

  .header-cell--active button {
    color: var(--accent);
    background: rgba(40, 104, 246, 0.08);
  }

  .type-glyph {
    flex-shrink: 0;
    color: var(--text-disabled);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-regular);
  }

  .pk-glyph {
    flex-shrink: 0;
    padding: 1px 3px;
    color: var(--warning);
    background: rgba(217, 164, 65, 0.1);
    border-radius: 3px;
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    line-height: 1.2;
  }

  .column-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .sort-glyph {
    margin-left: auto;
    flex-shrink: 0;
    color: var(--text-disabled);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
  }

  .header-cell--active .sort-glyph {
    color: var(--accent);
  }

  .grid-body {
    position: relative;
  }

  .grid-row {
    position: absolute;
    top: 0;
    left: 0;
    display: grid;
    width: 100%;
    height: 30px;
    background: var(--bg);
    border-bottom: 1px solid #24262b;
    contain: layout paint style;
  }

  .grid-row:hover {
    background: #17191d;
  }

  .row-number {
    position: sticky;
    left: 0;
    z-index: 2;
    display: flex;
    align-items: center;
    justify-content: flex-end;
    min-width: 0;
    padding: 0 8px;
    overflow: hidden;
    color: var(--text-disabled);
    background: inherit;
    border-right: 1px solid var(--border-strong);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    user-select: none;
  }

  .data-cell {
    display: flex;
    align-items: center;
    min-width: 0;
    padding: 0 8px;
    overflow: hidden;
    color: var(--text-secondary);
    border-right: 1px solid var(--divider);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    line-height: 1;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .data-cell--null {
    color: var(--text-disabled);
    font-style: italic;
  }

  /* A non-finite real is real data, so it is shown — just not as a normal
     number, to keep it distinct from both NULL and a finite value. */
  .data-cell--nonfinite {
    color: var(--accent);
  }

  .loading-indicator {
    position: absolute;
    top: 9px;
    right: 10px;
    z-index: 20;
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 5px 8px;
    color: var(--text-secondary);
    background: rgba(29, 30, 34, 0.94);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    box-shadow: 0 4px 14px rgba(0, 0, 0, 0.24);
    font-size: var(--font-size-body);
    pointer-events: none;
  }

  .grid-empty {
    position: absolute;
    inset: 34px 0 0;
    display: grid;
    place-items: center;
    color: var(--text-muted);
    font-size: var(--font-size-body);
    pointer-events: none;
  }

  .pagination-bar {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
    min-height: 38px;
    padding: 5px 12px;
    color: var(--text-muted);
    background: var(--bg-sidebar);
    border-top: 1px solid var(--divider);
    font-size: var(--font-size-body);
  }

  .row-range {
    margin-right: auto;
    font-family: var(--font-code);
  }

  .page-size-label,
  .page-label {
    white-space: nowrap;
  }

  .page-pending {
    color: var(--text-secondary);
    white-space: nowrap;
  }

  .pagination-bar select {
    width: 68px;
    height: 26px;
    padding: 0 6px;
    font-family: var(--font-code);
  }

  .page-buttons {
    display: flex;
    gap: 4px;
    margin-left: 3px;
  }

  .page-buttons button {
    display: grid;
    place-items: center;
    width: 27px;
    height: 27px;
    padding: 0;
    color: var(--text-secondary);
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    cursor: pointer;
  }

  .page-buttons button:hover:not(:disabled) {
    color: var(--text-primary);
    background: var(--surface-hover);
    border-color: var(--border-strong);
  }

  .page-buttons button:disabled {
    color: var(--text-disabled);
    cursor: default;
    opacity: 0.55;
  }

  @media (max-width: 1050px) {
    .sort-summary,
    .virtual-note {
      display: none;
    }

    .filter-group {
      width: 100%;
    }

    .filter-input {
      flex: 1;
      width: auto;
    }
  }
</style>
