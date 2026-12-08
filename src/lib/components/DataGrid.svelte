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
  //
  // Row editing is the same split: `../rowEditing` owns the row draft, the
  // selection and the payloads, and this file owns the DOM, the focus and the
  // three `invoke` calls. One draft is one row being filled in — a new row or an
  // existing one — and one input walks its columns: Tab and Shift+Tab move it,
  // Enter sends the whole row, Esc throws it away. Writes are pessimistic — the
  // page is re-read after a successful one, never patched in place, because a
  // DEFAULT, a trigger or a cascade can change rows the grid never asked about.
  //
  // What the DOM owes the draft, and where each of these lives:
  //
  // - The draft row is mounted apart from the virtual window (`../gridBody`
  //   plans it), because the window is the page and the draft row is not one of
  //   its rows: reaching it by widening the window would mount the whole page to
  //   keep one input alive. The page row the draft is about is therefore not
  //   mounted separately — the draft row draws it.
  // - The editor follows the draft. One effect focuses it whenever the input can
  //   have been remounted, and also when a write ends, because the input was
  //   disabled while it ran and being disabled takes the caret with it. A fresh
  //   cell selects its text so typing replaces the value; a walk to the next
  //   column puts the caret at the end of it, so typing appends. The input is
  //   keyed on the row the draft sits on, so a jump to another row remounts it
  //   and the cell it lands on is fresh too.
  // - Clicking another cell of the row the draft already holds is not a switch at
  //   all — the draft has that row, so the click only moves the one editor. Any
  //   other row, and the new row, is a switch that loses what is typed, so it
  //   asks first. A second "Insert row" over a pending new row is not a switch
  //   either: it only brings the caret back to the row already being filled.
  // - Ctrl+ArrowUp / Ctrl+ArrowDown with the editor open walk it one row up or
  //   down in the same column, through the same switch a click makes — the same
  //   discard dialog when something is typed — and a target cell that takes no
  //   editor only moves the grid focus, so the walk is never blocked. A
  //   Ctrl+ArrowLeft / Ctrl+ArrowRight walks one column back or forth in the
  //   same row instead, the same walk Tab and Shift+Tab make, so the native word
  //   jump does not run inside the editor. Every other key of the input, plain
  //   arrows included, is left to the browser.
  // - A change of connection or table drops the draft, because its column names
  //   would become another table's, and says what it held before it goes:
  //   afterwards nothing would be left that could say it.
  // - Blur drops nothing. The draft is a row, not a cell, and clicking away from
  //   it is not a decision to throw it away.
  // - A page read that lands while a write is in flight does not reset what that
  //   write is about: the delete dialog is the only place a refusal is rendered, so
  //   closing it under a read would leave a confirmed delete ending in silence with
  //   its rows still there. Every write's own reload runs after it settled, so
  //   nothing owed there is skipped.
  import { onDestroy, tick, untrack } from "svelte";
  import {
    deleteRows,
    describeInvokeError,
    exportGrid,
    exportTable,
    getTablePage,
    insertRow,
    updateRow,
  } from "../api";
  import ConfirmDialog from "./ConfirmDialog.svelte";
  import ImportDialog from "./ImportDialog.svelte";
  import LineIcon from "./LineIcon.svelte";
  import NoticeBanner from "./NoticeBanner.svelte";
  import {
    buildGridExportRequest,
    buildTableExportRequest,
    errorFeedback,
    exportFeedback,
    type TransferNotice,
  } from "../importExport";
  import { rowNumberColumnWidth } from "../gridLayout";
  import { planBody } from "../gridBody";
  import {
    focusStepFor,
    focusSurvives,
    moveFocus,
    scrollToRevealRow,
    tabColumn,
    tabStop,
    type FocusBounds,
    type FocusStep,
    type GridFocus,
  } from "../gridFocus";
  import {
    appliedFilters,
    appliedSort,
    applyFilterRequest,
    applySortRequest,
    buildPageRequest,
    clearFilterChips,
    commitFilterDraft,
    createGridState,
    pageCountFor,
    pageNumberFor,
    reconcileFilterDraftType,
    removeFilterChip,
    requestFailed,
    requestStarted,
    requestSucceeded,
    switchTable,
    withControls,
    withFilterDraft,
    withFilterValue,
    withSort,
    type GridFilterRequest,
    type GridSortRequest,
  } from "../gridState";
  import {
    MAX_TABLE_FILTERS,
    defaultOperator,
    filterLimitReached,
    filterOperators,
    filterSummary,
    operatorLabel,
    operatorTakesValue,
  } from "../gridFilters";
  import { isTabKey } from "../tabKey";
  import {
    allSelected,
    askDeleteAllowed,
    buildDeleteRequest,
    canEditCell,
    canOpenStoredDraft,
    canSelectAll,
    cancelDraft,
    cellText as editCellText,
    confirmDraft,
    createRowEditingState,
    deleteConfirmation,
    deleteRefusalMessage,
    dismissError,
    draftDroppedNotice,
    draftIsAt,
    draftOriginalCell,
    draftRowIndex,
    draftRowJump,
    draftSwitchConfirmation,
    draftText,
    editorArrowStepFor,
    editorPlaceholder,
    hasPendingChange,
    isDraftColumnEditable,
    isSelected,
    isWritable,
    nextDraftColumn,
    openDraft,
    pageServed,
    rowTakesEdits,
    startNewRow,
    toggleRow,
    toggleSelectAll,
    unwritableCellMotive,
    withDraftColumn,
    withDraftNull,
    withDraftText,
    writeFailed,
    writeNotSent,
    writeSavedNothing,
    writeSettled,
    writeStarted,
    writeSucceeded,
    type DraftStep,
    type RowJumpStep,
  } from "../rowEditing";
  import {
    NO_SORT,
    nextSort,
    sortDirectionOf,
    sortGlyph,
    typeGlyph as typeGlyphOf,
    type TreeSort,
  } from "../schemaTree";
  import type {
    ColumnFilter,
    ConnectionEntry,
    ExportResult,
    FileFormat,
    FilterOperator,
    InsertRowRequest,
    SchemaObject,
    TableCell,
    TableSort,
    UpdateRowRequest,
  } from "../types";

  const ROW_HEIGHT = 30;
  const HEADER_HEIGHT = 34;
  const OVERSCAN = 8;
  const CHECKBOX_GUTTER_PX = 22;

  /**
   * A switch the user has been asked to confirm, with the table it was asked about.
   * The stored row is held as the cells it had when it was clicked, not as the index
   * it had: a page read that lands while the dialog is open replaces the rows, and an
   * index would then name whatever took its place. The key is what says the question
   * is still about this grid — a table switch drops the draft the dialog is asking
   * about, and another table's columns are not these cells'.
   */
  type PendingSwitch =
    | { to: "new"; key: string }
    | { to: "stored"; key: string; cells: TableCell[]; columnIndex: number };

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
    /** Column the object tree points the composer at. */
    filterRequest?: GridFilterRequest | null;
    /** The order the rows on screen are in, for the tree to mark. */
    onSortApplied?: (sort: TableSort | null) => void;
    /** The column the composer is set to, for the tree to mark. */
    onFilterColumnApplied?: (column: string) => void;
  } = $props();

  let view = $state(createGridState());
  let editing = $state(createRowEditingState());
  let scrollTop = $state(0);
  let viewportHeight = $state(0);
  let viewport = $state<HTMLDivElement | null>(null);
  let filterBox = $state<HTMLInputElement | null>(null);
  let editorBox = $state<HTMLInputElement | null>(null);
  let confirmingDelete = $state(false);
  let deleteError = $state<string | null>(null);
  let deleteRequestRefused = $state(false);
  let selectEditorOnFocus = $state(false);
  let pendingSwitch = $state<PendingSwitch | null>(null);
  let focus: GridFocus = $state(null);
  let focusPending = $state(false);
  let transfer = $state<TransferNotice | null>(null);
  let exporting = $state(false);
  let importOpen = $state(false);

  let requestVersion = 0;
  let destroyed = false;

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
  const filters = $derived(view.draft.filters);
  const filterDraft = $derived(view.filterDraft);
  const pageSize = $derived(view.draft.pageSize);
  // The operators the composer offers for the column it points at; an unknown
  // type reads as text, so the picker is never empty.
  const filterOperatorOptions = $derived(filterOperators(dataTypeOf(filterDraft.column)));
  // `isNull`/`isNotNull` compare no value, so the input is hidden for them.
  const filterTakesValue = $derived(operatorTakesValue(filterDraft.operator));
  // Adding a new `(column, operator)` identity is refused at the backend's
  // maximum; replacing one that already has a chip is always offered. A
  // value-taking operator needs a non-blank value, which the backend would
  // otherwise read as "no filter".
  const filterAddBlocked = $derived(
    columns.length === 0 ||
      (filterTakesValue && filterDraft.value.trim() === "") ||
      (filterLimitReached(filters) &&
        !filters.some(
          (filter) =>
            filter.column === filterDraft.column &&
            filter.operator === filterDraft.operator,
        )),
  );
  // The page the rows on screen represent, including a server-side clamp. The
  // pending navigation target stays separate until the backend confirms it.
  const loadedPage = $derived(page === null ? 1 : pageNumberFor(page));
  // Page count of the *loaded* result: the divisor is the limit that produced
  // the rows, never a page size that has not been loaded.
  const pageCount = $derived(pageCountFor(page, view.draft.pageSize));
  const draftAt = $derived(draftRowIndex(editing, table, rows));
  // Whether the page in front of the user holds the row the draft is about. A row
  // that is not on it is drawn past the page — where the row number at that index
  // would name a row on another page, so it is numbered and tickable only when it
  // really is one of these rows.
  const draftOnPage = $derived(draftIsAt(editing, table, rows[draftAt]));
  const bodyPlan = $derived(
    planBody({
      storedRowCount: rows.length,
      scrollTop,
      viewportHeight,
      headerHeight: HEADER_HEIGHT,
      rowHeight: ROW_HEIGHT,
      overscan: OVERSCAN,
      draftIndex: draftAt,
    }),
  );
  const bodyHeight = $derived(bodyPlan.count * ROW_HEIGHT);
  // What the keyboard can move across: the rows of the page that is loaded, the
  // columns the table has, and a screen measured from the window on screen.
  const focusBounds = $derived<FocusBounds>({
    rowCount: rows.length,
    columnCount: columns.length,
    pageSize: Math.max(1, Math.floor(Math.max(0, viewportHeight - HEADER_HEIGHT) / ROW_HEIGHT)),
  });
  // The one cell that carries `tabindex="0"`. Every other cell is reachable with
  // the arrows but not with Tab, which is what `role="grid"` promises. It is
  // resolved against the mounted window so the grid is always enterable.
  const focusStop = $derived(tabStop(focus, focusBounds, bodyPlan));
  const writable = $derived(isWritable(table));
  // A view has no write to make, so the row number column keeps no checkbox.
  const rowNumberWidth = $derived(
    writable
      ? rowNumberColumnWidth(formatNumber(totalRows)) + CHECKBOX_GUTTER_PX
      : rowNumberColumnWidth(formatNumber(totalRows)),
  );
  const gridTemplate = $derived(
    `${rowNumberWidth}px repeat(${Math.max(columns.length, 1)}, minmax(160px, 1fr))`,
  );
  const gridMinWidth = $derived(rowNumberWidth + Math.max(columns.length, 1) * 180);
  const firstVisibleNumber = $derived(page && rows.length > 0 ? page.offset + 1 : 0);
  const lastVisibleNumber = $derived(page ? page.offset + rows.length : 0);

  const mountedRows = $derived.by(() => {
    const mounted: {
      key: string;
      cells: TableCell[];
      rowIndex: number;
      rowNumber: number;
      editable: boolean;
    }[] = [];
    for (let rowIndex = bodyPlan.first; rowIndex < bodyPlan.last; rowIndex += 1) {
      if (rowIndex === bodyPlan.draft) continue;
      mounted.push({
        key: `${page?.offset ?? 0}:${rowIndex}`,
        cells: rows[rowIndex],
        rowIndex,
        rowNumber: (page?.offset ?? 0) + rowIndex + 1,
        editable: rowTakesEdits(table, rows[rowIndex]),
      });
    }
    return mounted;
  });

  const draftRow = $derived(
    bodyPlan.draft < 0
      ? null
      : {
          rowIndex: bodyPlan.draft,
          rowNumber: draftOnPage ? (page?.offset ?? 0) + bodyPlan.draft + 1 : null,
        },
  );
  const mountedCount = $derived(mountedRows.length + (draftRow === null ? 0 : 1));

  onDestroy(() => {
    destroyed = true;
    requestVersion += 1;
  });

  // Selecting another table in the tree keeps the grid mounted, so the state the
  // user set (page size, the order, the filter) survives the switch — and what
  // the table being left *served* does not, which is why the switch goes through
  // `switchTable`. Keyed by connection and table, so a tree refresh that hands
  // over an equal table is not a second load, while a switch of connection
  // always is.
  let loadedKey: string | null = null;

  function keyOfServed() {
    return `${connection.id}/${table.name}`;
  }

  $effect(() => {
    const key = keyOfServed();
    untrack(() => {
      if (key === loadedKey) return;
      loadedKey = key;
      const dropped = draftDroppedNotice(editing, key);
      editing =
        dropped === null ? pageServed(editing, key) : writeNotSent(pageServed(editing, key), dropped);
      // A switch asked about is a switch about this table's draft, which the drop
      // above has just taken away: its question has no subject left to answer.
      pendingSwitch = null;
      view = switchTable(
        view,
        table.name,
        table.columns,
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

  // The tree's filter icon: point the composer at that column, load its chip
  // when it has one and hand the box over focused — the request says which
  // column, the user types the value.
  $effect(() => {
    const request = filterRequest;
    const name = table.name;
    untrack(() => {
      if (request === null || request.table !== name) return;
      const next = reconcileFilterDraftType(
        applyFilterRequest(view, request),
        dataTypeOf(request.column),
      );
      if (next !== view) {
        view = next;
        void load(1);
      }
      void tick().then(() => filterBox?.focus());
    });
  });

  $effect(() => {
    const box = editorBox;
    const writeInFlight = editing.busy;
    if (box === null || writeInFlight) return;
    untrack(() => {
      if (selectEditorOnFocus) {
        selectEditorOnFocus = false;
        box.select();
        return;
      }
      box.focus();
      box.setSelectionRange(box.value.length, box.value.length);
    });
  });

  /**
   * A focus that a reload, a re-sort, a filter or a page-size change left pointing
   * at a cell the page no longer has is moved onto the nearest one it does have.
   *
   * The alternative is a tab stop on a row nobody renders, which is how a grid ends
   * up with no way in at all. Clamping rather than clearing is what makes the focus
   * survive a reload instead of being thrown away by one.
   */
  $effect(() => {
    const kept = focusSurvives(focus, focusBounds);
    if (kept === null) return;
    if (kept.rowIndex === focus?.rowIndex && kept.columnIndex === focus?.columnIndex) return;
    focus = kept;
  });

  /**
   * Hand DOM focus to the cell the state says holds it.
   *
   * The row the arrows reached can be outside the window, in which case the cell
   * does not exist yet: the effect is left pending and the scroll below re-runs it
   * once the window has mounted the row.
   */
  $effect(() => {
    const cell = focusStop;
    const mounted = mountedRows.length;
    const box = viewport;
    if (!focusPending || cell === null || box === null || mounted === 0) return;
    const node = box.querySelector<HTMLElement>(`[data-cell="${cell.rowIndex}:${cell.columnIndex}"]`);
    if (node === null) return;
    focusPending = false;
    node.focus();
  });

  /**
   * Move the focus one step and bring the row it landed on into the window.
   *
   * The scroll is left alone when the row is already visible, so arrowing down a
   * page does not jump under the pointer every few rows.
   */
  function moveCellFocus(step: FocusStep) {
    if (editing.busy) return;
    focus = moveFocus(focus, step, focusBounds);
    focusPending = true;
    if (focus !== null) revealRow(focus.rowIndex);
  }

  function revealRow(rowIndex: number) {
    if (viewport === null) return;
    const next = scrollToRevealRow(rowIndex, {
      scrollTop,
      headerHeight: HEADER_HEIGHT,
      rowHeight: ROW_HEIGHT,
      viewportHeight,
    });
    if (next !== scrollTop) viewport.scrollTop = next;
  }

  /**
   * A cell takes the key: Enter opens the editor where the cell can take one, every
   * navigation key moves the focus instead of scrolling the page under it, and Tab
   * walks one column — handed to the browser untouched only from the first or last
   * column, which is what puts the keyboard on the next control. While a draft or
   * editor is open it owns Tab, so this handler leaves the key alone.
   */
  function cellKeydown(event: KeyboardEvent, rowIndex: number, columnIndex: number) {
    if (editing.busy) return;
    if (isTabKey(event)) {
      if (editing.draft !== null) return;
      const walked = tabColumn({ rowIndex, columnIndex }, focusBounds, event.shiftKey);
      if (walked === null || walked === "exit") return;
      event.preventDefault();
      focus = walked;
      focusPending = true;
      revealRow(walked.rowIndex);
      return;
    }
    if (event.key === "Enter") {
      event.preventDefault();
      focus = { rowIndex, columnIndex };
      openEditor(rowIndex, columnIndex);
      return;
    }
    const step = focusStepFor(event);
    if (step === null) return;
    event.preventDefault();
    moveCellFocus(step);
  }

  /** A click moves the tab stop to the cell it landed on. */
  function cellClicked(rowIndex: number, columnIndex: number) {
    focus = { rowIndex, columnIndex };
  }

  /** The `tabindex` that keeps one cell the grid's only tab stop. */
  function cellTabIndex(rowIndex: number, columnIndex: number): 0 | -1 {
    const cell = focusStop;
    if (cell === null || cell.rowIndex !== rowIndex || cell.columnIndex !== columnIndex) return -1;
    return 0;
  }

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
      if (!editing.busy) {
        editing = pageServed(editing, keyOfServed());
        clearDeleteDialog();
      }
    } catch (err) {
      if (destroyed || version !== requestVersion) return;
      // Keep the last successful page and its rows together, drop the pending
      // target and roll every control — including the filter box, when this
      // request is the one that changed the filter — back to the request that
      // produced them.
      view = requestFailed(view, describeInvokeError(err));
    }
    // Reported from `applied`, after any rollback, so the tree marks the column
    // the rows on screen are really ordered by and the composer is filtered by.
    onSortApplied?.(appliedSort(view));
    onFilterColumnApplied?.(view.filterDraft.column);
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

  /** Point the composer at a column, loading its first chip's operator and value. */
  function applyFilterColumn(column: string) {
    const chip = view.draft.filters.find((filter) => filter.column === column);
    view = withFilterDraft(view, {
      column,
      operator: chip?.operator ?? defaultOperator(dataTypeOf(column)),
      value: chip?.value ?? "",
    });
  }

  /** Point the composer at an existing chip so the next commit edits it. */
  function applyFilterChip(chip: ColumnFilter) {
    view = withFilterDraft(view, {
      column: chip.column,
      operator: chip.operator,
      value: chip.value ?? "",
    });
  }

  function filterColumnChanged(event: Event) {
    const column = (event.currentTarget as HTMLSelectElement).value;
    if (column !== filterDraft.column) applyFilterColumn(column);
  }

  function filterOperatorChanged(event: Event) {
    view = withFilterDraft(view, {
      operator: (event.currentTarget as HTMLSelectElement).value as FilterOperator,
    });
  }

  function filterValueTyped(event: Event) {
    view = withFilterValue(view, (event.currentTarget as HTMLInputElement).value);
  }

  /** Turn the composer into a chip and ask for the page it describes. */
  function commitFilter() {
    const next = commitFilterDraft(view);
    if (next === view) return;
    view = next;
    void load(1);
  }

  function editFilterChip(chip: ColumnFilter) {
    applyFilterChip(chip);
    void tick().then(() => filterBox?.focus());
  }

  function dropFilterChip(index: number) {
    const next = removeFilterChip(view, index);
    if (next === view) return;
    view = next;
    void load(1);
  }

  function clearFilters() {
    const next = clearFilterChips(view);
    if (next === view) return;
    view = next;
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

  async function runExport(send: () => Promise<ExportResult>) {
    if (exporting) return;
    exporting = true;
    transfer = null;
    try {
      transfer = exportFeedback(await send());
    } catch (err) {
      transfer = errorFeedback(err);
    } finally {
      exporting = false;
    }
  }

  /** The rows on screen, as they are on screen — no second query that could
   *  drift from the page, filter and order the backend already served. */
  function exportVisibleRows() {
    if (page === null) return;
    void runExport(() =>
      exportGrid(buildGridExportRequest("csv", table.name, page.columns, page.rows)),
    );
  }

  function exportWholeTable(format: FileFormat) {
    void runExport(() =>
      exportTable(
        connection,
        buildTableExportRequest(
          table.name,
          format,
          table.name,
          appliedSort(view),
          appliedFilters(view),
        ),
      ),
    );
  }

  function importLanded(notice: TransferNotice) {
    importOpen = false;
    transfer = notice;
    void load(loadedPage);
  }

  function handleScroll(event: Event) {
    scrollTop = (event.currentTarget as HTMLDivElement).scrollTop;
  }

  function dataTypeOf(name: string): string {
    return table.columns.find((column) => column.name === name)?.dataType ?? "";
  }

  function typeGlyph(name: string): string {
    return typeGlyphOf(dataTypeOf(name));
  }

  function isPrimaryKey(name: string): boolean {
    return table.primaryKey.includes(name);
  }

  function orderGlyph(name: string): string {
    return sortGlyph(sortDirectionOf(draftSort, name));
  }

  function cellText(cell: TableCell | undefined): string {
    return editCellText(cell);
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

  /** The cell a draft column draws, so a NULL keeps its styling off the page. */
  function draftCell(columnIndex: number): TableCell | undefined {
    return draftOriginalCell(editing, table, columnIndex);
  }

  function draftCellText(columnIndex: number): string {
    return draftText(editing, table, columnIndex);
  }

  function editorPlaceholderFor(cell: TableCell | undefined): string {
    return editorPlaceholder(cell);
  }

  function openEditor(rowIndex: number, columnIndex: number) {
    if (editing.busy || !writable) return;
    const cells = rows[rowIndex];
    if (cells === undefined || !canOpenStoredDraft(table, cells, columnIndex)) return;
    if (editing.draft?.kind === "stored" && draftIsAt(editing, table, cells)) {
      draftColumnFocused(columnIndex);
      return;
    }
    if (editing.draft !== null && hasPendingChange(editing, table)) {
      pendingSwitch = { to: "stored", key: keyOfServed(), cells, columnIndex };
      return;
    }
    openStoredDraft(cells, columnIndex);
  }

  function openStoredDraft(cells: TableCell[], columnIndex: number) {
    editing = openDraft(editing, {
      kind: "stored",
      key: keyOfServed(),
      object: table,
      cells,
      columnIndex,
    });
    selectEditorOnFocus = true;
  }

  /**
   * Ctrl+ArrowUp or Ctrl+ArrowDown with the editor open: it walks one row up or
   * down in the same column, exactly as clicking that cell would — the focus moves
   * first, then `openEditor` takes over: it opens the editor on the target cell, or
   * asks about what is typed first when the switch would lose it. A cell that takes
   * no editor stops at the focus alone, so the walk is never blocked.
   */
  function jumpEditorRow(step: RowJumpStep) {
    if (editing.busy) return;
    const target = draftRowJump(editing, table, rows, step);
    if (target === null) return;
    focus = target;
    const cells = rows[target.rowIndex];
    if (cells !== undefined && canOpenStoredDraft(table, cells, target.columnIndex)) {
      openEditor(target.rowIndex, target.columnIndex);
      return;
    }
    focusPending = true;
    revealRow(target.rowIndex);
  }

  function editTyped(event: Event) {
    editing = withDraftText(editing, table, (event.currentTarget as HTMLInputElement).value);
  }

  function draftKeydown(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      abandonDraft();
      return;
    }
    if (event.key === "Enter") {
      event.preventDefault();
      void sendDraft();
      return;
    }
    if (isTabKey(event)) {
      tabWalksDraft(event);
      return;
    }
    const step = editorArrowStepFor(event);
    if (step === null) return;
    event.preventDefault();
    if (step === "up" || step === "down") {
      jumpEditorRow(step);
      return;
    }
    walkDraftColumn(step);
  }

  /** Tab walks this row, so the browser must not walk it out of the input. */
  function tabWalksDraft(event: KeyboardEvent) {
    event.preventDefault();
    walkDraftColumn(event.shiftKey ? "previous" : "next");
  }

  function walkDraftColumn(step: DraftStep) {
    const next = nextDraftColumn(editing, table, step);
    if (next !== null) editing = withDraftColumn(editing, next);
  }

  function draftColumnFocused(columnIndex: number) {
    if (editing.busy || editing.draft === null || !isDraftColumnEditable(editing, table, columnIndex)) {
      return;
    }
    if (editing.draft.columnIndex === columnIndex) return;
    editing = withDraftColumn(editing, columnIndex);
  }

  function writeNullToDraft() {
    if (editing.busy || editing.draft === null) return;
    editing = withDraftNull(editing, table);
  }

  /** Enter on the draft: the whole row, from whichever column the editor is on. */
  async function sendDraft() {
    if (editing.busy) return;
    const confirmed = confirmDraft(editing, table);
    if (confirmed === null) return;
    if ("write" in confirmed) {
      if (confirmed.write === "insert") await runInsert(confirmed.request);
      else await runUpdate(confirmed.request);
      return;
    }
    editing =
      confirmed.end === "closed" ? cancelDraft(editing) : writeNotSent(editing, confirmed.message);
  }

  function abandonDraft() {
    editing = cancelDraft(editing);
  }

  /**
   * Start a new row, or bring the caret back to the one already being filled: a
   * pending new row is left alone, so the scroll and the focus below are all a
   * second click does. Only the other kind of switch loses something, and it asks
   * first.
   */
  function beginInsert() {
    if (editing.busy || !writable) return;
    if (editing.draft?.kind === "new") {
      scrollToDraft();
      return;
    }
    if (editing.draft !== null && hasPendingChange(editing, table)) {
      pendingSwitch = { to: "new", key: keyOfServed() };
      return;
    }
    editing = startNewRow(editing, keyOfServed(), table);
    selectEditorOnFocus = true;
    scrollToDraft();
  }

  /** The draft row sits at the end of the body, which the page may have to grow into. */
  function scrollToDraft() {
    void tick().then(() => viewport?.scrollTo({ top: bodyHeight }));
  }

  /**
   * Confirming a switch: discard what is typed and open what was asked for.
   *
   * A question asked about a table the grid has since left is dropped rather than
   * answered — the draft it is about is gone and already announced, and confirming
   * would open a row of the previous table against the columns of this one.
   */
  function applySwitch() {
    const request = pendingSwitch;
    pendingSwitch = null;
    if (request === null || request.key !== keyOfServed()) return;
    editing = cancelDraft(editing);
    if (request.to === "new") {
      editing = startNewRow(editing, request.key, table);
      selectEditorOnFocus = true;
      scrollToDraft();
      return;
    }
    openStoredDraft(request.cells, request.columnIndex);
  }

  async function runInsert(request: InsertRowRequest) {
    editing = writeStarted(editing);
    try {
      const affected = await insertRow(connection, request);
      if (destroyed) return;
      // Pessimistic: the engine may have filled a default, fired a trigger or
      // cascaded into other rows, so the page is re-read rather than patched.
      editing =
        affected === 0 ? writeSavedNothing(editing, "insert") : writeSucceeded(editing, "insert").state;
      await load(loadedPage);
    } catch (err) {
      if (destroyed) return;
      editing = writeFailed(editing, describeInvokeError(err));
    }
  }

  async function runUpdate(request: UpdateRowRequest) {
    editing = writeStarted(editing);
    try {
      const affected = await updateRow(connection, request);
      if (destroyed) return;
      editing =
        affected === 0
          ? writeSavedNothing(editing, "update")
          : writeSucceeded(editing, "update").state;
      await load(loadedPage);
    } catch (err) {
      if (destroyed) return;
      editing = writeFailed(editing, describeInvokeError(err));
    }
  }

  function rowToggled(rowIndex: number) {
    if (editing.busy) return;
    editing = toggleRow(editing, rowIndex);
  }

  function selectAllToggled() {
    if (editing.busy) return;
    editing = toggleSelectAll(editing, rows.length);
  }

  /** A DELETE has no undo, so it is confirmed with the exact row count. */
  function askDelete() {
    if (editing.busy || !writable || !askDeleteAllowed(editing.selected.length)) return;
    clearDeleteDialog();
    confirmingDelete = true;
  }

  function clearDeleteDialog() {
    confirmingDelete = false;
    deleteError = null;
    deleteRequestRefused = false;
  }

  /**
   * A delete in flight cannot be dismissed. The dialog is the only place
   * `deleteError` is rendered, so closing it while the engine still has the
   * request leaves a refused delete with nowhere to say so: the outcome arrives,
   * nothing shows it, and the rows the dialog promised are simply still there.
   *
   * The guard belongs here rather than on Cancel because Cancel is not the only
   * way out — the modal also closes on its X, on Escape and on a backdrop click,
   * and only the button already honours `busy`.
   */
  function cancelDelete() {
    if (editing.busy) return;
    clearDeleteDialog();
  }

  async function confirmDelete() {
    const request = buildDeleteRequest(editing, table, rows);
    if (request === null) {
      // The dialog stays open on purpose: it is the only place deleteError is
      // rendered, so closing it here would throw the reason away. Confirming
      // again would build the same absent request, so the button goes instead.
      deleteError = deleteRefusalMessage(editing, table, rows);
      deleteRequestRefused = true;
      return;
    }
    editing = writeStarted(editing);
    try {
      const affected = await deleteRows(connection, request);
      if (destroyed) return;
      clearDeleteDialog();
      editing =
        affected === 0
          ? writeSavedNothing(editing, "delete")
          : writeSucceeded(editing, "delete", request.anchors).state;
      await load(loadedPage);
    } catch (err) {
      if (destroyed) return;
      deleteError = describeInvokeError(err);
      // The dialog has no editor of its own, so the message lands here — but the
      // write did start, and only `writeSettled` ends one. Without it every
      // control in the grid stays disabled for good.
      editing = writeSettled(editing);
    }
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
      <select value={filterDraft.column} onchange={filterColumnChanged}
        aria-label="Filter column" disabled={columns.length === 0}>
        {#each columns as column (column)}
          <option value={column}>{column}</option>
        {/each}
      </select>
      <select value={filterDraft.operator} onchange={filterOperatorChanged}
        aria-label="Filter operator" disabled={columns.length === 0}>
        {#each filterOperatorOptions as operator (operator)}
          <option value={operator}>{operatorLabel(operator)}</option>
        {/each}
      </select>
      {#if filterTakesValue}
        <input
          class="filter-input"
          type="search"
          bind:this={filterBox}
          value={filterDraft.value}
          oninput={filterValueTyped}
          onkeydown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              commitFilter();
            }
          }}
          placeholder="Value…"
          aria-label={`Filter ${filterDraft.column || "rows"}`}
          disabled={columns.length === 0}
          maxlength="1024"
        />
      {/if}
      <button
        class="add-filter"
        type="button"
        onclick={commitFilter}
        disabled={filterAddBlocked}
        title={filterAddBlocked
          ? `A filter needs a non-blank value and at most ${MAX_TABLE_FILTERS} filters`
          : "Add or replace this filter"}
      >
        Add
      </button>
      {#if filters.length > 0}
        <button class="clear-filter" type="button" onclick={clearFilters}>Clear all</button>
      {/if}
    </div>
    {#if filters.length > 0}
      <div class="filter-chips">
        {#each filters as chip, index (`${chip.column}:${chip.operator}`)}
          <span class="filter-chip">
            <button
              class="filter-chip-label"
              type="button"
              onclick={() => editFilterChip(chip)}
              title={`Edit ${filterSummary(chip)}`}
            >
              {filterSummary(chip)}
            </button>
            <button
              class="filter-chip-remove"
              type="button"
              onclick={() => dropFilterChip(index)}
              aria-label={`Remove filter ${filterSummary(chip)}`}
            >
              ×
            </button>
          </span>
        {/each}
      </div>
    {/if}
    {#if sortColumn !== null}
      <button class="clear-sort" type="button" onclick={clearSort}>Clear sort</button>
    {/if}
    {#if writable}
      <div class="write-actions">
        <button class="btn btn-secondary" type="button" onclick={beginInsert}
          disabled={editing.busy} title="Fill in a new row and insert it">
          <LineIcon name="plus" size={14} />
          Insert row
        </button>
        <button class="btn btn-danger" type="button" onclick={askDelete}
          disabled={editing.busy || editing.selected.length === 0}>
          <LineIcon name="trash" size={14} />
          Delete
          {#if editing.selected.length > 0}
            <span class="selected-count">({editing.selected.length})</span>
          {/if}
        </button>
      </div>
    {/if}
    <div class="transfer-actions">
      <button
        class="btn btn-secondary"
        type="button"
        onclick={exportVisibleRows}
        disabled={page === null || exporting}
        title="Export the rows on screen — current page, filter and sort applied — to CSV"
      >
        Export CSV
      </button>
      <button
        class="btn btn-secondary"
        type="button"
        onclick={() => exportWholeTable("csv")}
        disabled={exporting}
        title="Export the whole table to CSV, with the current sort and filter"
      >
        Table CSV
      </button>
      <button
        class="btn btn-secondary"
        type="button"
        onclick={() => exportWholeTable("json")}
        disabled={exporting}
        title="Export the whole table to JSON, with the current sort and filter"
      >
        Table JSON
      </button>
      {#if writable}
        <button
          class="btn btn-secondary"
          type="button"
          onclick={() => (importOpen = true)}
          disabled={exporting}
          title="Import a CSV or JSON file into this table, mapping its columns"
        >
          Import…
        </button>
      {/if}
    </div>
    <span class="virtual-note">
      Virtualized · {mountedCount} rows mounted
    </span>
  </div>

  {#if transfer !== null}
    <div class="transfer-notice">
      <NoticeBanner notice={transfer} onDismiss={() => (transfer = null)} />
    </div>
  {/if}

  {#if writable}
    <p class="grid-hint">
      Double-click or press Enter on a cell to edit it · Tab walks the row, Enter saves it, Esc
      cancels it
    </p>
  {/if}

  {#if error !== null}
    <div class="grid-error" role="alert">
      <span>{error}</span>
      <button class="btn btn-ghost" type="button" onclick={() => void load()}>Retry</button>
    </div>
  {/if}

  {#if editing.error !== null}
    <div class="grid-error" role="alert">
      <span>{editing.error}</span>
      <button class="btn btn-ghost" type="button" onclick={() => (editing = dismissError(editing))}
        >Dismiss</button
      >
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
          <div class="header-number" role="columnheader">
            {#if writable}
              <input
                class="row-check"
                type="checkbox"
                checked={allSelected(editing, rows.length) === true}
                disabled={!canSelectAll(rows.length) || editing.busy}
                onchange={selectAllToggled}
                aria-label="Select every loaded row"
                title="Select every loaded row"
              />
            {/if}
            <span class="row-number-label">#</span>
          </div>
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
          {#each mountedRows as row (row.key)}
            <div
              class="grid-row"
              class:grid-row--selected={writable && isSelected(editing, row.rowIndex)}
              style:grid-template-columns={gridTemplate}
              style:transform={`translateY(${row.rowIndex * ROW_HEIGHT}px)`}
              role="row"
              aria-rowindex={row.rowNumber}
            >
              <div class="row-number" role="rowheader">
                {#if writable}
                  <input
                    class="row-check"
                    type="checkbox"
                    checked={isSelected(editing, row.rowIndex)}
                    disabled={editing.busy}
                    onchange={() => rowToggled(row.rowIndex)}
                    aria-label={`Select row ${row.rowNumber}`}
                  />
                {/if}
                <span class="row-number-label">{formatNumber(row.rowNumber)}</span>
              </div>
              {#each columns as column, columnIndex (column)}
                <div
                  class="data-cell"
                  class:data-cell--null={cellIsNull(row.cells[columnIndex])}
                  class:data-cell--nonfinite={cellIsNonFinite(row.cells[columnIndex])}
                  class:data-cell--editable={row.editable && canEditCell(table, row.cells, columnIndex)}
                  role="gridcell"
                  title={cellText(row.cells[columnIndex])}
                  tabindex={cellTabIndex(row.rowIndex, columnIndex)}
                  data-cell={`${row.rowIndex}:${columnIndex}`}
                  onclick={() => cellClicked(row.rowIndex, columnIndex)}
                  ondblclick={() => openEditor(row.rowIndex, columnIndex)}
                  onkeydown={(event) => cellKeydown(event, row.rowIndex, columnIndex)}
                >
                  {cellText(row.cells[columnIndex])}
                </div>
              {/each}
            </div>
          {/each}

          {#if draftRow !== null}
            {@const newRow = editing.draft?.kind === "new"}
            <div
              class="grid-row"
              class:grid-row--new={newRow}
              class:grid-row--draft={!newRow}
              class:grid-row--selected={!newRow && writable && isSelected(editing, draftRow.rowIndex)}
              style:grid-template-columns={gridTemplate}
              style:transform={`translateY(${draftRow.rowIndex * ROW_HEIGHT}px)`}
              role="row"
              aria-rowindex={draftRow.rowNumber ?? undefined}
            >
              <div class="row-number" role="rowheader">
                {#if newRow}
                  <span class="new-row-mark" title="New row">✦</span>
                {:else if writable && draftOnPage}
                  <input
                    class="row-check"
                    type="checkbox"
                    checked={isSelected(editing, draftRow.rowIndex)}
                    disabled={editing.busy}
                    onchange={() => rowToggled(draftRow.rowIndex)}
                    aria-label={`Select row ${draftRow.rowNumber}`}
                  />
                {/if}
                {#if draftRow.rowNumber !== null}
                  <span class="row-number-label">{formatNumber(draftRow.rowNumber)}</span>
                {/if}
              </div>
              {#each columns as column, columnIndex (column)}
                {@const editable = isDraftColumnEditable(editing, table, columnIndex)}
                {@const open = editing.draft?.columnIndex === columnIndex}
                {@const cell = draftCell(columnIndex)}
                {#if open}
                  <div class="data-cell data-cell--editing" role="gridcell">
                    {#key draftAt}
                      <input
                        class="cell-editor"
                        bind:this={editorBox}
                        value={draftCellText(columnIndex)}
                        oninput={editTyped}
                        onkeydown={draftKeydown}
                        placeholder={editorPlaceholderFor(cell)}
                        aria-label={`Edit ${column}`}
                        disabled={editing.busy}
                        autocomplete="off"
                        spellcheck="false"
                      />
                    {/key}
                    {#if editable && table.columns[columnIndex]?.nullable}
                      <button
                        class="null-button"
                        type="button"
                        title="Write NULL"
                        aria-label={`Write NULL to ${column}`}
                        disabled={editing.busy}
                        onclick={() => writeNullToDraft()}
                      >
                        NULL
                      </button>
                    {/if}
                  </div>
                {:else}
                  {@const unwritable = editable
                    ? null
                    : unwritableCellMotive(cell, table.columns[columnIndex])}
                  <div
                    class="data-cell"
                    class:data-cell--null={!newRow && cellIsNull(cell)}
                    class:data-cell--nonfinite={cellIsNonFinite(cell)}
                    class:data-cell--editable={editable}
                    role="gridcell"
                    title={editable ? draftCellText(columnIndex) : `${draftCellText(columnIndex)}${unwritable ? ` — ${unwritable}` : ""}`}
                    tabindex={editing.draft?.columnIndex === columnIndex ? 0 : -1}
                    onclick={() => draftColumnFocused(columnIndex)}
                    onkeydown={(event) => {
                      if (event.key !== "Enter") return;
                      event.preventDefault();
                      draftColumnFocused(columnIndex);
                    }}
                  >
                    {#if newRow}
                      <span class="new-row-value">{draftCellText(columnIndex)}</span>
                    {:else}
                      {draftCellText(columnIndex)}
                    {/if}
                  </div>
                {/if}
              {/each}
            </div>
          {/if}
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

  {#if confirmingDelete && editing.selected.length > 0}
    {@const confirmation = deleteConfirmation(editing.selected.length)}
    <ConfirmDialog
      title={confirmation.title}
      body={confirmation.body}
      confirmLabel={confirmation.confirmLabel}
      busyLabel="Deleting…"
      error={deleteError}
      busy={editing.busy}
      confirmDisabled={deleteRequestRefused}
      onCancel={cancelDelete}
      onConfirm={() => void confirmDelete()}
    />
  {/if}

  {#if pendingSwitch !== null}
    {@const switchPrompt = draftSwitchConfirmation(pendingSwitch.to)}
    <ConfirmDialog
      title={switchPrompt.title}
      body={switchPrompt.body}
      confirmLabel={switchPrompt.confirmLabel}
      busyLabel="Discarding…"
      busy={false}
      onCancel={() => (pendingSwitch = null)}
      onConfirm={applySwitch}
    />
  {/if}

  {#if importOpen}
    <ImportDialog
      {connection}
      {table}
      onClose={() => (importOpen = false)}
      onLanded={importLanded}
    />
  {/if}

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
    color: var(--accent-text);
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
    color: var(--accent-text);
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
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    min-height: 42px;
    padding: 6px 12px;
    background: var(--bg-sidebar);
    border-bottom: 1px solid var(--divider);
  }

  .write-actions,
  .transfer-actions {
    display: flex;
    align-items: center;
    gap: 6px;
    padding-left: 8px;
    border-left: 1px solid var(--divider);
  }

  .transfer-notice {
    margin: 8px 12px 0;
  }

  .write-actions .btn,
  .transfer-actions .btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 28px;
  }

  .transfer-actions .btn {
    padding: 0 10px;
  }

  .selected-count {
    font-family: var(--font-code);
    opacity: 0.8;
  }

  .grid-hint {
    margin: 0;
    padding: 5px 12px;
    color: var(--text-muted);
    background: var(--bg-sidebar);
    border-bottom: 1px solid var(--divider);
    font-size: var(--font-size-body);
  }

  .filter-group {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }

  .filter-chips {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 5px;
    min-width: 0;
  }

  .filter-chip {
    display: inline-flex;
    align-items: center;
    overflow: hidden;
    color: var(--text-secondary);
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 999px;
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    white-space: nowrap;
  }

  .filter-chip-label,
  .filter-chip-remove {
    color: inherit;
    background: transparent;
    border: 0;
    font: inherit;
    cursor: pointer;
  }

  .filter-chip-label {
    max-width: 220px;
    padding: 3px 8px;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .filter-chip-remove {
    padding: 3px 8px 3px 4px;
    color: var(--text-muted);
    line-height: 1;
  }

  .filter-chip-label:hover,
  .filter-chip-remove:hover {
    color: var(--text-primary);
    background: var(--surface-hover);
  }

  .add-filter {
    height: 28px;
    padding: 0 10px;
    color: var(--text-secondary);
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    font-family: var(--font-ui);
    font-size: var(--font-size-body);
    cursor: pointer;
  }

  .add-filter:hover:not(:disabled) {
    color: var(--text-primary);
    background: var(--surface-hover);
    border-color: var(--border-strong);
  }

  .add-filter:disabled {
    color: var(--text-disabled);
    cursor: default;
    opacity: 0.55;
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
    color: var(--text-muted);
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
    color: var(--error-text);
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
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--text-muted);
    background: #18191d;
    border-right-color: var(--border-strong);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    user-select: none;
  }

  .row-check {
    flex-shrink: 0;
    width: 13px;
    height: 13px;
    margin: 0;
    accent-color: var(--accent);
    cursor: pointer;
  }

  .row-check:disabled {
    cursor: default;
    opacity: 0.45;
  }

  .row-number-label {
    flex: 1;
    text-align: right;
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
    color: var(--accent-text);
    background: rgba(40, 104, 246, 0.08);
  }

  .type-glyph {
    flex-shrink: 0;
    color: var(--text-muted);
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
    color: var(--text-muted);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
  }

  .header-cell--active .sort-glyph {
    color: var(--accent-text);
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

  .grid-row--selected {
    background: rgba(40, 104, 246, 0.1);
  }

  .grid-row--selected:hover {
    background: rgba(40, 104, 246, 0.16);
  }

  /* The new row is not stored yet, so it is tinted and marked rather than
     numbered: it reads as a pending write, not as data. */
  .grid-row--new {
    background: rgba(37, 201, 138, 0.08);
    border-bottom: 1px dashed rgba(37, 201, 138, 0.4);
  }

  /* An edit draws the row it is about, so it is marked as the row being filled in
     without hiding the values it already holds. */
  .grid-row--draft {
    background: rgba(40, 104, 246, 0.07);
    box-shadow: inset 2px 0 0 var(--accent);
  }

  .grid-row--draft:hover {
    background: rgba(40, 104, 246, 0.1);
  }

  .new-row-mark {
    color: var(--green);
    font-size: var(--font-size-body);
  }

  .row-number {
    position: sticky;
    left: 0;
    z-index: 2;
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    padding: 0 8px;
    overflow: hidden;
    color: var(--text-muted);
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
    color: var(--text-muted);
    font-style: italic;
  }

  /* A non-finite real is real data, so it is shown — just not as a normal
     number, to keep it distinct from both NULL and a finite value. */
  .data-cell--nonfinite {
    color: var(--accent-text);
  }

  .data-cell--editable {
    cursor: text;
  }

  .data-cell--editable:focus-visible,
  .data-cell--editable:hover {
    background: var(--surface-hover);
    outline: 1px solid rgba(40, 104, 246, 0.45);
    outline-offset: -1px;
  }

  /* The editor fills the cell exactly, so opening one does not reflow the row. */
  .data-cell--editing {
    padding: 0;
    overflow: visible;
  }

  .cell-editor {
    width: 100%;
    height: 100%;
    min-width: 0;
    padding: 0 8px;
    color: var(--text-primary);
    background: var(--bg);
    border: 1px solid var(--accent);
    border-radius: 0;
    outline: none;
    font-family: var(--font-code);
    font-size: var(--font-size-body);
  }

  .null-button {
    position: absolute;
    right: 2px;
    top: 50%;
    transform: translateY(-50%);
    padding: 2px 6px;
    font-size: var(--font-size-small);
    font-family: var(--font-code);
    color: var(--text-secondary);
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    cursor: pointer;
  }

  .null-button:hover {
    color: var(--text-primary);
    border-color: var(--accent);
  }

  .new-row-value {
    color: var(--text-muted);
    font-style: italic;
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
