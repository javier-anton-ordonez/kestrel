import { test } from "node:test";
import assert from "node:assert/strict";
import { loadComponent, mountComponent } from "../testing/componentHarness.ts";
import type { MountedComponent } from "../testing/componentHarness.ts";
import type { QuerySet, TableCell } from "../types.ts";

type ResultsProps = {
  sets: QuerySet[];
  active: number;
  onSelect: (index: number) => void;
  context: string;
};

const Results = await loadComponent<ResultsProps>(
  new URL("./QueryResults.svelte", import.meta.url).href,
);

const cell = (value: string): TableCell => ({ type: "text", value });

function resultSet(columns: string[], rows: TableCell[][]): QuerySet {
  return { columns, rows, affected_rows: 0, line: 1, column: 1 };
}

function renderResults(sets: QuerySet[]): MountedComponent<ResultsProps> {
  return mountComponent(Results, {
    sets,
    active: 0,
    onSelect: () => {},
    context: "/queries/people.sql",
  });
}

function trackCount(template: string): number {
  const repeat = template.match(/^repeat\((\d+),/);
  assert.ok(repeat, `expected a repeat() template, got "${template}"`);
  return Number(repeat[1]);
}

test("the header spreads one track per column with the template the data cells use", () => {
  const mounted = renderResults([
    resultSet(
      ["id", "name", "email"],
      [
        [cell("1"), cell("Ada"), cell("ada@example.com")],
        [cell("2"), cell("Grace"), cell("grace@example.com")],
      ],
    ),
  ]);
  const header = mounted.query<HTMLElement>(".results__columns");
  const cells = mounted.query<HTMLElement>(".results__cells");
  assert.ok(header, "the header row renders");
  assert.ok(cells, "a data row renders its cells");
  assert.equal(trackCount(header.style.gridTemplateColumns), 3);
  assert.equal(
    header.style.gridTemplateColumns,
    cells.style.gridTemplateColumns,
    "the header and the data cells share one column template",
  );
  assert.equal(mounted.queryAll(".results__column").length, 3);
  mounted.unmount();
});

test("the header and every data row share the same gutter track", () => {
  const mounted = renderResults([
    resultSet(
      ["id", "name"],
      [[cell("1"), cell("Ada")]],
    ),
  ]);
  const scroll = mounted.query<HTMLElement>(".results__scroll");
  const header = mounted.query<HTMLElement>(".results__header");
  const row = mounted.query<HTMLElement>(".results__row");
  assert.ok(scroll, "the scroll viewport renders");
  assert.ok(header, "the header renders");
  assert.ok(row, "a data row renders");
  assert.ok(
    scroll.contains(header),
    "the header lives inside the scroll viewport so it shares the rows' content box",
  );
  assert.equal(header.style.gridTemplateColumns, row.style.gridTemplateColumns);
  assert.notEqual(header.style.gridTemplateColumns, "");
  mounted.unmount();
});

test("a set without columns keeps the affected-row message and no grid", () => {
  const mounted = renderResults([
    { ...resultSet([], []), affected_rows: 3, line: 7 },
  ]);
  assert.match(mounted.text(), /affected 3\s+rows/);
  assert.equal(mounted.query(".results__grid"), null);
  assert.equal(mounted.query(".results__header"), null);
  mounted.unmount();
});

test("a set without rows keeps the no-rows message and no grid", () => {
  const mounted = renderResults([resultSet(["id"], [])]);
  assert.match(mounted.text(), /returned no rows/);
  assert.equal(mounted.query(".results__grid"), null);
  assert.equal(mounted.query(".results__header"), null);
  mounted.unmount();
});

test("with nothing run yet the empty state is what renders", () => {
  const mounted = renderResults([]);
  assert.match(mounted.text(), /Nothing ran yet/);
  assert.equal(mounted.query(".results__grid"), null);
  mounted.unmount();
});

interface DomWindow extends Window {
  Event: typeof Event;
  KeyboardEvent: typeof KeyboardEvent;
}

function windowOf(target: HTMLElement): DomWindow {
  return target.ownerDocument.defaultView as unknown as DomWindow;
}

function fire(target: EventTarget, type: string, init?: Record<string, unknown>): void {
  const window = windowOf(target as unknown as HTMLElement);
  target.dispatchEvent(new window.Event(type, { bubbles: true, ...init }));
}

function fireKey(target: EventTarget, key: string, init?: Record<string, unknown>): boolean {
  const window = windowOf(target as unknown as HTMLElement);
  return target.dispatchEvent(
    new window.KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init }),
  );
}

function cellAt(target: HTMLElement, row: number, column: number): HTMLElement {
  const element = target.querySelector<HTMLElement>(`[data-cell="${row}:${column}"]`);
  assert.ok(element, `cell ${row}:${column} is mounted`);
  return element;
}

function tabStops(mounted: MountedComponent<ResultsProps>): HTMLElement[] {
  return mounted
    .queryAll<HTMLElement>(".results__cell")
    .filter((element) => element.getAttribute("tabindex") === "0");
}

function threeByThree(): QuerySet {
  return resultSet(
    ["id", "name", "email"],
    [
      [cell("1"), cell("Ada"), cell("ada@example.com")],
      [cell("2"), cell("Grace"), cell("grace@example.com")],
      [cell("3"), cell("Alan"), cell("alan@example.com")],
    ],
  );
}

test("the grid publishes one tab stop and the arrows walk it one cell at a time", () => {
  const mounted = renderResults([threeByThree()]);
  assert.equal(tabStops(mounted).length, 1, "one tab stop for the whole grid");
  assert.equal(
    cellAt(mounted.target, 0, 0).getAttribute("tabindex"),
    "0",
    "the first data cell is where Tab lands",
  );

  fireKey(cellAt(mounted.target, 0, 0), "ArrowDown");
  mounted.flush();
  assert.equal(cellAt(mounted.target, 1, 0).getAttribute("tabindex"), "0", "Down moved one row");
  assert.equal(cellAt(mounted.target, 0, 0).getAttribute("tabindex"), "-1");

  fireKey(cellAt(mounted.target, 1, 0), "ArrowRight");
  mounted.flush();
  assert.equal(cellAt(mounted.target, 1, 1).getAttribute("tabindex"), "0", "Right moved one column");

  fireKey(cellAt(mounted.target, 1, 1), "ArrowUp");
  mounted.flush();
  assert.equal(cellAt(mounted.target, 0, 1).getAttribute("tabindex"), "0", "Up moved one row");

  fireKey(cellAt(mounted.target, 0, 1), "ArrowLeft");
  mounted.flush();
  assert.equal(cellAt(mounted.target, 0, 0).getAttribute("tabindex"), "0", "Left moved one column");

  fireKey(cellAt(mounted.target, 0, 0), "ArrowUp");
  mounted.flush();
  assert.equal(cellAt(mounted.target, 0, 0).getAttribute("tabindex"), "0", "no wrap past the first row");
  fireKey(cellAt(mounted.target, 0, 0), "ArrowLeft");
  mounted.flush();
  assert.equal(cellAt(mounted.target, 0, 0).getAttribute("tabindex"), "0", "no wrap past the first column");
  assert.equal(tabStops(mounted).length, 1, "still exactly one stop after every move");
  mounted.unmount();
});

test("Tab steps one column and hands itself over only at the row's edges", () => {
  const mounted = renderResults([threeByThree()]);
  assert.equal(cellAt(mounted.target, 0, 0).getAttribute("tabindex"), "0");

  const taken = fireKey(cellAt(mounted.target, 0, 0), "Tab");
  mounted.flush();
  assert.equal(taken, false, "the grid takes Tab while the row has a column to move to");
  assert.equal(cellAt(mounted.target, 0, 1).getAttribute("tabindex"), "0", "Tab moved one column");

  const shifted = fireKey(cellAt(mounted.target, 0, 1), "Unidentified", {
    shiftKey: true,
    code: "Tab",
  });
  mounted.flush();
  assert.equal(shifted, false, "WebKitGTK's ISO Left Tab face is taken too");
  assert.equal(cellAt(mounted.target, 0, 0).getAttribute("tabindex"), "0", "Shift+Tab moved back");

  const forward = fireKey(cellAt(mounted.target, 0, 0), "Tab");
  mounted.flush();
  assert.equal(forward, false);
  const forwardAgain = fireKey(cellAt(mounted.target, 0, 1), "Tab");
  mounted.flush();
  assert.equal(forwardAgain, false);
  assert.equal(cellAt(mounted.target, 0, 2).getAttribute("tabindex"), "0", "the walk reaches the last column");

  const leftGrid = fireKey(cellAt(mounted.target, 0, 2), "Tab");
  mounted.flush();
  assert.equal(leftGrid, true, "the last column leaves Tab to the browser for the next control");
  assert.equal(
    cellAt(mounted.target, 0, 2).getAttribute("tabindex"),
    "0",
    "Tab never wraps to the next row",
  );

  const backOne = fireKey(cellAt(mounted.target, 0, 2), "Unidentified", {
    shiftKey: true,
    code: "Tab",
  });
  mounted.flush();
  assert.equal(backOne, false, "Shift+Tab is taken while the row has a column to move back to");
  assert.equal(cellAt(mounted.target, 0, 1).getAttribute("tabindex"), "0", "Shift+Tab moved one column back");

  const backTwo = fireKey(cellAt(mounted.target, 0, 1), "Unidentified", {
    shiftKey: true,
    code: "Tab",
  });
  mounted.flush();
  assert.equal(backTwo, false);
  assert.equal(cellAt(mounted.target, 0, 0).getAttribute("tabindex"), "0", "the walk reaches the first column");

  const backOut = fireKey(cellAt(mounted.target, 0, 0), "Unidentified", {
    shiftKey: true,
    code: "Tab",
  });
  mounted.flush();
  assert.equal(backOut, true, "the first column leaves Shift+Tab to the browser for the previous control");
  assert.equal(
    cellAt(mounted.target, 0, 0).getAttribute("tabindex"),
    "0",
    "Shift+Tab never wraps to the previous row",
  );
  mounted.unmount();
});

test("a click moves the tab stop to the cell it lands on", () => {
  const mounted = renderResults([threeByThree()]);
  fire(cellAt(mounted.target, 2, 1), "click");
  mounted.flush();
  assert.equal(cellAt(mounted.target, 2, 1).getAttribute("tabindex"), "0", "the clicked cell holds the stop");
  assert.equal(cellAt(mounted.target, 0, 0).getAttribute("tabindex"), "-1");
  assert.equal(tabStops(mounted).length, 1, "the click did not publish a second stop");
  mounted.unmount();
});
