// The row-number track is the one column whose width the grid cannot take from
// the window: it has to hold the largest number of the result set. These checks
// pin that requirement, because the fixed 64px track it used to be sized for
// became too narrow the moment the body font size changed, and a too-narrow
// track does not truncate — the number paints over the first data cell.
import assert from "node:assert/strict";
import { test } from "node:test";
import { rowNumberColumnWidth } from "./gridLayout.ts";

/** Widest glyph advance in the `--font-code` stack at a 12px body size. */
const GLYPH_PX = 7.32;
/** Cell padding (8px a side) plus its 1px right border. */
const CELL_CHROME_PX = 17;

test("a result set of a few hundred rows keeps the 64px track it always had", () => {
  assert.equal(rowNumberColumnWidth("0"), 64);
  assert.equal(rowNumberColumnWidth("500"), 64);
  assert.equal(rowNumberColumnWidth("999"), 64);
});

test("past a hundred thousand rows the track widens instead of clipping", () => {
  assert.equal(rowNumberColumnWidth("100.000"), 69);
  assert.equal(rowNumberColumnWidth("1.000.000"), 83);
});

test("every total up to a billion fits its own formatted row number", () => {
  for (const total of [1, 999, 1000, 99_999, 1_000_000, 999_999_999, 1_000_000_000]) {
    const label = new Intl.NumberFormat().format(total);
    const width = rowNumberColumnWidth(label);
    const glyphs = (width - CELL_CHROME_PX) / GLYPH_PX;
    assert.ok(
      glyphs >= label.length,
      `${width}px holds ${glyphs.toFixed(1)} glyphs and ${label} needs ${label.length}`,
    );
  }
});

test("the track never narrows as the result set grows", () => {
  const widths = [1, 1_000, 1_000_000, 1_000_000_000].map((total) =>
    rowNumberColumnWidth(new Intl.NumberFormat().format(total)),
  );
  for (let index = 1; index < widths.length; index += 1) {
    assert.ok(widths[index] >= widths[index - 1], `${widths[index - 1]} → ${widths[index]}`);
  }
  assert.equal(widths.at(-1), 113);
});
