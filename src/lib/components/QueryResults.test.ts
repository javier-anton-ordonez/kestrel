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
