// Focus tests — the pure module (`gridFocus.ts`), no webview.
import { test } from "node:test";
import assert from "node:assert/strict";

import { planBody } from "./gridBody.ts";
import {
  firstCell,
  focusStepFor,
  focusSurvives,
  moveFocus,
  scrollToRevealRow,
  tabColumn,
  tabStop,
  type CellPosition,
  type FocusBounds,
  type GridFocus,
} from "./gridFocus.ts";

const ROW_HEIGHT = 30;
const HEADER_HEIGHT = 34;
const VIEWPORT_HEIGHT = HEADER_HEIGHT + 10 * ROW_HEIGHT;

/** A 500-row, 4-column page with a 10-row screen. */
function bounds(overrides: Partial<FocusBounds> = {}): FocusBounds {
  return { rowCount: 500, columnCount: 4, pageSize: 10, ...overrides };
}

function at(rowIndex: number, columnIndex: number): CellPosition {
  return { rowIndex, columnIndex };
}

function viewport(scrollTop: number) {
  return { scrollTop, headerHeight: HEADER_HEIGHT, rowHeight: ROW_HEIGHT, viewportHeight: VIEWPORT_HEIGHT };
}

test("a grid nobody has focused still has exactly one way in", () => {
  const stop = tabStop(null, bounds());
  assert.deepEqual(stop, at(0, 0), "the first cell is where Tab lands");
  assert.deepEqual(firstCell(bounds()), at(0, 0));
});

test("only the focused cell is the tab stop, out of a page that has hundreds of cells", () => {
  const focus = at(37, 2);
  const page = bounds();
  assert.deepEqual(tabStop(focus, page), at(37, 2));

  const stop = tabStop(focus, page);
  const stops = [];
  for (let rowIndex = 0; rowIndex < page.rowCount; rowIndex += 1) {
    for (let columnIndex = 0; columnIndex < page.columnCount; columnIndex += 1) {
      const cell = at(rowIndex, columnIndex);
      if (stop !== null && cell.rowIndex === stop.rowIndex && cell.columnIndex === stop.columnIndex) {
        stops.push(cell);
      }
    }
  }
  assert.deepEqual(stops, [at(37, 2)], "2000 cells, one tab stop");
  assert.notDeepEqual(at(37, 1), stop);
  assert.notDeepEqual(at(38, 2), stop);
});

test("the tab stop is never on a row the window does not have", () => {
  const page = bounds();
  const window = { first: 0, last: 26 };

  assert.deepEqual(tabStop(at(9, 3), page, window), at(9, 3), "a mounted row keeps it");
  assert.deepEqual(
    tabStop(at(400, 3), page, window),
    at(0, 3),
    "a row the reload scrolled away from hands the stop to the first mounted row",
  );
  assert.deepEqual(
    tabStop(at(400, 3), page, { first: 12, last: 40 }),
    at(12, 3),
    "the column is kept, so a user returns to the same field",
  );
  assert.deepEqual(
    tabStop(at(80, 3), bounds({ rowCount: 100 }), { first: 480, last: 520 }),
    at(99, 3),
    "a window claiming rows past the end of the page still gets a real row",
  );
});

test("the tab stop always lands on a row the window has, however the two disagree", () => {
  const page = bounds();
  for (const window of [
    { first: 0, last: 26 },
    { first: 30, last: 56 },
    { first: 400, last: 426 },
    { first: 474, last: 500 },
  ]) {
    for (const focus of [null, at(4, 1), at(37, 2), at(400, 3), at(499, 7)]) {
      const stop = tabStop(focus, page, window);
      assert.notEqual(stop, null, `a stop is published for ${JSON.stringify(focus)}`);
      const cell = stop as CellPosition;
      assert.ok(
        cell.rowIndex >= window.first && cell.rowIndex < window.last,
        `row ${cell.rowIndex} is outside the window ${JSON.stringify(window)} for ${JSON.stringify(focus)}`,
      );
      assert.ok(cell.columnIndex >= 0 && cell.columnIndex < page.columnCount);
    }
  }
});

test("a page with no cells publishes no tab stop at all", () => {
  assert.equal(tabStop(null, bounds({ rowCount: 0 })), null);
  assert.equal(tabStop(at(0, 0), bounds({ rowCount: 0 })), null);
  assert.equal(tabStop(null, bounds({ columnCount: 0 })), null);
  assert.equal(firstCell(bounds({ rowCount: 0 })), null);
  assert.deepEqual(moveFocus(at(0, 0), "down", bounds({ rowCount: 0 })), null);
});

test("the arrows move one cell at a time, over every cell and not only the editable ones", () => {
  const page = bounds();
  const from: GridFocus = at(10, 1);
  assert.deepEqual(moveFocus(from, "up", page), at(9, 1));
  assert.deepEqual(moveFocus(from, "down", page), at(11, 1));
  assert.deepEqual(moveFocus(from, "left", page), at(10, 0));
  assert.deepEqual(moveFocus(from, "right", page), at(10, 2));
  assert.deepEqual(
    moveFocus(at(10, 0), "right", bounds({ columnCount: 1 })),
    at(10, 0),
    "the module knows nothing about which cells take an edit: every cell is a target",
  );
});

test("an arrow pressed before anything is focused moves off the cell Tab lands on", () => {
  assert.deepEqual(
    moveFocus(null, "down", bounds()),
    at(1, 0),
    "the first cell is where the grid puts you already, so Down moves off it",
  );
  assert.deepEqual(moveFocus(null, "right", bounds()), at(0, 1));
});

test("the arrows stop at the edge of the page instead of wrapping", () => {
  const page = bounds({ rowCount: 3, columnCount: 3 });
  assert.deepEqual(moveFocus(at(0, 0), "up", page), at(0, 0));
  assert.deepEqual(moveFocus(at(0, 0), "left", page), at(0, 0));
  assert.deepEqual(moveFocus(at(2, 2), "down", page), at(2, 2));
  assert.deepEqual(moveFocus(at(2, 2), "right", page), at(2, 2));
});

test("Home and End go to the ends of the row and leave the row alone", () => {
  const page = bounds();
  assert.deepEqual(moveFocus(at(12, 2), "rowStart", page), at(12, 0));
  assert.deepEqual(moveFocus(at(12, 2), "rowEnd", page), at(12, 3));
});

test("PageUp and PageDown travel one screen, and the screen is never zero rows", () => {
  const page = bounds();
  assert.deepEqual(moveFocus(at(100, 1), "screenDown", page), at(110, 1));
  assert.deepEqual(moveFocus(at(100, 1), "screenUp", page), at(90, 1));
  assert.deepEqual(
    moveFocus(at(100, 1), "screenDown", bounds({ pageSize: 0 })),
    at(101, 1),
    "a screen of no rows would stand still and look broken",
  );
});

test("Ctrl+Home and Ctrl+End go to the first and last cell of the page", () => {
  const page = bounds();
  assert.deepEqual(moveFocus(at(250, 2), "pageStart", page), at(0, 0));
  assert.deepEqual(moveFocus(at(250, 2), "pageEnd", page), at(499, 3));
});

test("a screen jump off the end of the page lands on the last row", () => {
  const page = bounds({ rowCount: 12 });
  assert.deepEqual(moveFocus(at(5, 0), "screenDown", page), at(11, 0));
  assert.deepEqual(moveFocus(at(5, 0), "screenUp", page), at(0, 0));
});

test("a reload keeps the focus on a cell the page still has", () => {
  const page = bounds();
  assert.deepEqual(focusSurvives(at(37, 2), page), at(37, 2));
});

test("a reload that dropped rows leaves the focus on a row that is still there", () => {
  assert.deepEqual(
    focusSurvives(at(499, 2), bounds({ rowCount: 20 })),
    at(19, 2),
    "a focus past the last row is a tab stop on a cell nobody renders",
  );
  assert.deepEqual(focusSurvives(at(3, 9), bounds({ columnCount: 4 })), at(3, 3));
  assert.equal(focusSurvives(at(3, 1), bounds({ rowCount: 0 })), null, "an empty page has no cell");
  assert.equal(focusSurvives(null, bounds()), null);
});

test("a focus that fell off the page stops being the tab stop, and the first cell takes over", () => {
  const page = bounds({ rowCount: 5 });
  assert.deepEqual(tabStop(at(400, 0), page), at(0, 0));
});

test("reaching a row with the arrows brings it on screen, and an already visible row stays put", () => {
  const top = viewport(0);
  assert.equal(scrollToRevealRow(3, top), 0, "row 3 is already under the header");
  assert.equal(
    scrollToRevealRow(40, top),
    41 * ROW_HEIGHT - VIEWPORT_HEIGHT,
    "the row goes to the bottom edge when it is below the window",
  );

  const middle = viewport(20 * ROW_HEIGHT);
  assert.equal(scrollToRevealRow(22, middle), middle.scrollTop, "no jump while the row is in view");
  assert.equal(
    scrollToRevealRow(5, middle),
    5 * ROW_HEIGHT - HEADER_HEIGHT,
    "a row above the window goes to the top edge, under the sticky header",
  );
});

test("revealing a row never scrolls past the top of the page", () => {
  assert.equal(scrollToRevealRow(0, viewport(0)), 0);
  assert.equal(scrollToRevealRow(0, viewport(ROW_HEIGHT)), 0);
});

test("a row reached with the arrows is mounted without mounting the page around it", () => {
  const page = bounds();
  const revealed = scrollToRevealRow(400, viewport(0));
  const plan = planBody({
    storedRowCount: page.rowCount,
    scrollTop: revealed,
    viewportHeight: VIEWPORT_HEIGHT,
    headerHeight: HEADER_HEIGHT,
    rowHeight: ROW_HEIGHT,
    overscan: 8,
    draftIndex: -1,
  });

  assert.ok(plan.first <= 400 && 400 < plan.last, "the row the arrows reached is inside the window");
  assert.ok(
    plan.last - plan.first <= 10 + 8 * 2,
    `the window is the screen and its overscan, not the 500 rows of the page (got ${plan.last - plan.first})`,
  );
  assert.equal(plan.count, 500, "the body stays tall enough for the whole page");
});

test("a viewport of no height has no row inside it, so the row goes to the top edge", () => {
  const flat = { scrollTop: 120, headerHeight: HEADER_HEIGHT, rowHeight: ROW_HEIGHT, viewportHeight: HEADER_HEIGHT };
  assert.equal(
    scrollToRevealRow(4, flat),
    4 * ROW_HEIGHT - HEADER_HEIGHT,
    "there is no window to be inside, so the row lands under the header",
  );
  assert.equal(
    scrollToRevealRow(4, { ...flat, rowHeight: 0 }),
    flat.scrollTop,
    "a row of no height has no edge to scroll to",
  );
});

test("Tab walks one column and hands itself over only at the edge of the row", () => {
  const page = bounds();
  assert.deepEqual(tabColumn(at(7, 1), page, false), at(7, 2), "Tab moves one column right");
  assert.deepEqual(tabColumn(at(7, 2), page, true), at(7, 1), "Shift+Tab mirrors it one column left");
  assert.deepEqual(tabColumn(at(7, 0), page, false), at(7, 1), "the first column still moves forward");
  assert.deepEqual(tabColumn(at(7, 2), page, true), at(7, 1), "the last column still moves back");
  assert.equal(
    tabColumn(at(7, 3), page, false),
    "exit",
    "the last column is where Tab leaves the grid for the next control",
  );
  assert.equal(
    tabColumn(at(7, 0), page, true),
    "exit",
    "the first column is where Shift+Tab leaves the grid for the previous control",
  );
});

test("the Tab walk never changes row and never wraps around the columns", () => {
  const page = bounds({ rowCount: 3, columnCount: 3 });
  for (const shiftKey of [false, true]) {
    for (let columnIndex = 0; columnIndex < 3; columnIndex += 1) {
      const step = tabColumn(at(1, columnIndex), page, shiftKey);
      if (step === "exit" || step === null) continue;
      assert.equal(step.rowIndex, 1, `Tab kept the row on column ${columnIndex}`);
      assert.ok(step.columnIndex >= 0 && step.columnIndex < 3, "the column stays inside the row");
    }
  }
  const only = bounds({ columnCount: 1 });
  assert.equal(tabColumn(at(4, 0), only, false), "exit", "a one-column grid has no column to move to");
  assert.equal(tabColumn(at(4, 0), only, true), "exit");
});

test("a grid with nothing to walk has no Tab answer at all", () => {
  assert.equal(tabColumn(at(0, 0), bounds({ rowCount: 0 }), false), null);
  assert.equal(tabColumn(at(0, 0), bounds({ columnCount: 0 }), true), null);
});

test("one key mapping decides what a key means in both grids", () => {
  const step = (key: string, mods: { altKey?: boolean; ctrlKey?: boolean } = {}) =>
    focusStepFor({ key, altKey: false, ctrlKey: false, ...mods });

  assert.equal(step("ArrowUp"), "up");
  assert.equal(step("ArrowDown"), "down");
  assert.equal(step("ArrowLeft"), "left");
  assert.equal(step("ArrowRight"), "right");
  assert.equal(step("Home"), "rowStart");
  assert.equal(step("End"), "rowEnd");
  assert.equal(step("PageUp"), "screenUp");
  assert.equal(step("PageDown"), "screenDown");
  assert.equal(step("Home", { ctrlKey: true }), "pageStart");
  assert.equal(step("End", { ctrlKey: true }), "pageEnd");
});

test("keys the grid does not own are not focus steps", () => {
  const step = (key: string, mods: { altKey?: boolean; ctrlKey?: boolean } = {}) =>
    focusStepFor({ key, altKey: false, ctrlKey: false, ...mods });

  assert.equal(step("ArrowUp", { altKey: true }), null, "Alt+arrows belong to the browser");
  assert.equal(step("Tab"), null, "Tab walks columns through tabColumn, not as a step");
  assert.equal(step("Escape"), null);
  assert.equal(step("Enter"), null);
  assert.equal(step("a"), null);
});