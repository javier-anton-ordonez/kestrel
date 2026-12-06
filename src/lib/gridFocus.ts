/**
 * Which cell of the grid body the keyboard is on, and which one Tab lands on.
 *
 * Kept out of `DataGrid.svelte` for the reason `gridBody.ts` is out of it: every
 * decision here is a decision about a (row, column) pair, and none of them needs a
 * webview to check (`gridFocus.test.ts`).
 *
 * The grid declares `role="grid"`, and ARIA's grid is a single tab stop with arrow
 * keys inside it. KES-6 gave every editable cell a `tabindex="0"`, so a page of 500
 * rows published hundreds of them: the markup contradicted the contract it
 * declared. This is the state that makes the promise true — one cell carries
 * `tabindex="0"`, the rest carry `-1`, and the arrows move which one that is.
 * Over the stored cells Tab walks one column (`tabColumn`) and hands itself to the
 * browser only from the first or last column, so a horizontal walk never wraps a
 * row and never traps the keyboard inside the grid.
 *
 * A row being filled in is not part of this state. That draft belongs to
 * `rowEditing.ts`, because it has its own Tab (KES-26: Tab walks the draft's columns
 * and stops at the last rather than leaving). Focus over the stored cells and the
 * draft column are two pieces of state with two different Tab behaviours, and
 * folding them into one is what would make either of them wrong.
 */

/** A cell of the loaded page. */
export interface CellPosition {
  rowIndex: number;
  columnIndex: number;
}

/** The cell the keyboard is on, or nowhere. */
export type GridFocus = CellPosition | null;

/** What the focus can move across. */
export interface FocusBounds {
  /** Rows the loaded page holds. */
  rowCount: number;
  /** Columns the table has. */
  columnCount: number;
  /** Rows a PageUp or PageDown travels. */
  pageSize: number;
}

/** What a key asks of the focus. */
export type FocusStep =
  | "up"
  | "down"
  | "left"
  | "right"
  | "rowStart"
  | "rowEnd"
  | "screenUp"
  | "screenDown"
  | "pageStart"
  | "pageEnd";

/** The cell Tab lands on when the grid is entered with no cell focused yet. */
export function firstCell(bounds: FocusBounds): CellPosition | null {
  if (!reachable(bounds)) return null;
  return { rowIndex: 0, columnIndex: 0 };
}

/**
 * The one cell that carries `tabindex="0"`: the focused cell, or the first cell when
 * nothing holds focus yet.
 *
 * A grid with no remembered focus still needs one way in, and it has to be a cell
 * that exists — publishing a tab stop on a cell outside the page is how a grid ends
 * up unreachable by keyboard.
 *
 * `mounted` is the range of rows the window has in the DOM, which only the component
 * knows. A focus on a row outside it would leave the grid with no way in at all: the
 * cell is not rendered, so Tab steps straight over the whole grid and Shift+Tab
 * returns to nothing. The stop moves to the first mounted row, which is where the
 * viewport already sits after the scroll that unmounted the focused row.
 */
export function tabStop(
  focus: GridFocus,
  bounds: FocusBounds,
  mounted?: { first: number; last: number },
): CellPosition | null {
  if (!reachable(bounds)) return null;
  const cell = focusInside(focus, bounds) ?? firstCell(bounds);
  if (cell === null || mounted === undefined) return cell;
  if (cell.rowIndex >= mounted.first && cell.rowIndex < mounted.last) return cell;
  const first = clamp(mounted.first, 0, bounds.rowCount - 1);
  return { rowIndex: first, columnIndex: cell.columnIndex };
}

/**
 * The cell a key moves the focus to, or the same cell when the key goes nowhere.
 *
 * Every move is bounded by the page that is loaded and stops at its edge instead of
 * wrapping: a grid that wrapped would make End mean two different things depending
 * on where the cursor was, and Tab — which walks one column and leaves only from the
 * first or last one — is the way out.
 *
 * A move with nowhere to land clears the focus rather than leaving it on a cell that
 * is not there, so the tab stop and the focus can never disagree.
 */
export function moveFocus(focus: GridFocus, step: FocusStep, bounds: FocusBounds): GridFocus {
  if (!reachable(bounds)) return null;
  const from = focusInside(focus, bounds) ?? firstCell(bounds)!;
  const lastRow = bounds.rowCount - 1;
  const lastColumn = bounds.columnCount - 1;
  const screen = Math.max(1, bounds.pageSize);
  const row =
    step === "up"
      ? from.rowIndex - 1
      : step === "down"
        ? from.rowIndex + 1
        : step === "screenUp"
          ? from.rowIndex - screen
          : step === "screenDown"
            ? from.rowIndex + screen
            : step === "pageStart"
              ? 0
              : step === "pageEnd"
                ? lastRow
                : from.rowIndex;
  const column =
    step === "left"
      ? from.columnIndex - 1
      : step === "right"
        ? from.columnIndex + 1
        : step === "rowStart" || step === "pageStart"
          ? 0
          : step === "rowEnd" || step === "pageEnd"
            ? lastColumn
            : from.columnIndex;
  return {
    rowIndex: clamp(row, 0, lastRow),
    columnIndex: clamp(column, 0, lastColumn),
  };
}

/**
 * The focus step a key asks for, or `null` for a key the grid does not take.
 *
 * One mapping for every grid: the arrows and the paging keys mean the same thing in
 * the data grid and in the results grid, and a second copy of this switch is where
 * the two would drift apart. Tab is not a step here — `tabColumn` answers for it.
 */
export function focusStepFor(event: {
  key: string;
  altKey: boolean;
  ctrlKey: boolean;
}): FocusStep | null {
  if (event.altKey) return null;
  switch (event.key) {
    case "ArrowUp":
      return "up";
    case "ArrowDown":
      return "down";
    case "ArrowLeft":
      return "left";
    case "ArrowRight":
      return "right";
    case "Home":
      return event.ctrlKey ? "pageStart" : "rowStart";
    case "End":
      return event.ctrlKey ? "pageEnd" : "rowEnd";
    case "PageUp":
      return "screenUp";
    case "PageDown":
      return "screenDown";
    default:
      return null;
  }
}

/** Where a Tab press goes: one column over, or out of the grid at the row's edge. */
export type TabStep = CellPosition | "exit";

/**
 * The cell Tab moves to from this one, or `"exit"` when the row has no more columns
 * in that direction.
 *
 * Tab walks a column and never a row: from the middle of the row it moves exactly one
 * column, and at the first or last column it hands itself to the browser, which
 * continues its own tab order from there — that hand-off is the exit, so the caller
 * must not preventDefault on `"exit"`. Shift+Tab mirrors the walk backwards. The
 * keyboard is never trapped: every horizontal walk ends either one column over or
 * outside the grid's own handling.
 */
export function tabColumn(
  from: CellPosition,
  bounds: FocusBounds,
  shiftKey: boolean,
): TabStep | null {
  if (!reachable(bounds)) return null;
  const lastColumn = bounds.columnCount - 1;
  if (shiftKey ? from.columnIndex <= 0 : from.columnIndex >= lastColumn) return "exit";
  return {
    rowIndex: clamp(from.rowIndex, 0, bounds.rowCount - 1),
    columnIndex: from.columnIndex + (shiftKey ? -1 : 1),
  };
}

/**
 * The focus after a page or a table changed: the same cell where that cell still
 * exists, the nearest one where it does not, and nowhere on an empty page.
 *
 * A reload that dropped rows can leave the remembered cell past the last one, and a
 * focus left there is a tab stop on a cell nobody renders — the grid would have no
 * way in at all. Clamping is what keeps the focus on a row that is on the page.
 */
export function focusSurvives(focus: GridFocus, bounds: FocusBounds): GridFocus {
  if (!reachable(bounds)) return null;
  if (focus === null) return null;
  return {
    rowIndex: clamp(focus.rowIndex, 0, bounds.rowCount - 1),
    columnIndex: clamp(focus.columnIndex, 0, bounds.columnCount - 1),
  };
}

/**
 * The scroll position that puts this row inside the window, and the one it already
 * is when it needs no move.
 *
 * A row the arrows just reached can be anywhere in a page of 500, and a focus that
 * is not on screen is a focus the user cannot see they moved. Leaving the viewport
 * alone when the row is already visible is the difference between arrowing down a
 * list and having it jump under the pointer every few rows.
 */
export function scrollToRevealRow(
  rowIndex: number,
  current: { scrollTop: number; headerHeight: number; rowHeight: number; viewportHeight: number },
): number {
  const { scrollTop, headerHeight, rowHeight, viewportHeight } = current;
  if (rowHeight <= 0) return scrollTop;
  const rowTop = rowIndex * rowHeight;
  const rowBottom = rowTop + rowHeight;
  const viewTop = scrollTop + headerHeight;
  const viewBottom = scrollTop + viewportHeight;
  if (rowTop < viewTop) return Math.max(0, rowTop - headerHeight);
  if (rowBottom > viewBottom) return rowBottom - viewportHeight;
  return scrollTop;
}

function reachable(bounds: FocusBounds): boolean {
  return bounds.rowCount > 0 && bounds.columnCount > 0;
}

function focusInside(focus: GridFocus, bounds: FocusBounds): CellPosition | null {
  if (focus === null) return null;
  if (focus.rowIndex < 0 || focus.rowIndex >= bounds.rowCount) return null;
  if (focus.columnIndex < 0 || focus.columnIndex >= bounds.columnCount) return null;
  return focus;
}

function clamp(value: number, low: number, high: number): number {
  return Math.min(high, Math.max(low, value));
}