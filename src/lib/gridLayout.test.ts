// The row-number track is the one column whose width the grid cannot take from
// the window: it has to hold the largest number of the result set. These checks
// pin that requirement, because the fixed 64px track it used to be sized for
// became too narrow the moment the body font size changed, and a too-narrow
// track does not truncate — the number paints over the first data cell.
//
// The footer formats the totals with the runtime's default locale, so the
// glyphs a label is made of are a property of the machine that runs the app. The
// exact px expectations are pinned to one stated locale below; the property
// check then runs the locales that group differently, because "the track holds
// its own label" has to survive all of them.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import { rowNumberColumnWidth } from "./gridLayout.ts";

/**
 * The locale the exact px expectations are written against. Without it these
 * numbers are the ones the machine running the suite happens to produce:
 * `hi-IN` groups as `1,00,00,00,000`, which is 14 glyphs where this one has 13,
 * and the assertions below would fail on a laptop and pass in CI.
 */
const LOCALE = "es-ES";
const format = (value: number) => new Intl.NumberFormat(LOCALE).format(value);

/** Widest glyph advance in the `--font-code` stack at the 13px body size. */
const GLYPH_PX = 7.93;
/** Cell padding (8px a side) plus its 1px right border. */
const CELL_CHROME_PX = 17;

/** The advance and the chrome `gridLayout.ts` builds the width from. */
const MONO_ADVANCE_EM = 0.61;

/**
 * Body size the track was actually built for, recovered from its own output: at
 * this label length the `Math.ceil` in the module is exact, so the division
 * gives back the body size the module was written against.
 */
function impliedBodySizePx(): number {
  const label = "0".repeat(200);
  return (
    (rowNumberColumnWidth(label) - CELL_CHROME_PX) / label.length / MONO_ADVANCE_EM
  );
}

/** `--font-size-body` as declared in `app.css`, the source of truth for it. */
function declaredBodySizePx(): number {
  const css = readFileSync(
    fileURLToPath(new URL("../app.css", import.meta.url)),
    "utf8",
  );
  const declared = css.match(/--font-size-body\s*:\s*([^;]+);/);
  assert.ok(declared, "app.css no longer declares --font-size-body");
  return Number.parseFloat(declared[1]);
}

test("a result set of a few hundred rows keeps the 64px track it always had", () => {
  assert.equal(rowNumberColumnWidth("0"), 64);
  assert.equal(rowNumberColumnWidth("500"), 64);
  assert.equal(rowNumberColumnWidth("999"), 64);
});

test("past a hundred thousand rows the track widens instead of clipping", () => {
  assert.equal(rowNumberColumnWidth("100.000"), 73);
  assert.equal(rowNumberColumnWidth("1.000.000"), 89);
});

test("every total up to a billion fits its own formatted row number", () => {
  for (const total of [1, 999, 1000, 99_999, 1_000_000, 999_999_999, 1_000_000_000]) {
    const label = format(total);
    const width = rowNumberColumnWidth(label);
    const glyphs = (width - CELL_CHROME_PX) / GLYPH_PX;
    assert.ok(
      glyphs >= label.length,
      `${width}px holds ${glyphs.toFixed(1)} glyphs and ${label} needs ${label.length}`,
    );
  }
});

test("the track holds its label under every locale grouping", () => {
  // `hi-IN` is the one that changes the answer: it groups in pairs, so a billion
  // is 14 glyphs where `es-ES` writes 13, and `en-US` writes 1,000 where
  // `es-ES` writes 1.000. The track is derived from the label the footer really
  // prints, so it has to hold in all of them — not just the one this machine
  // defaults to.
  for (const locale of ["es-ES", "en-US", "de-DE", "fr-FR", "ja-JP", "hi-IN"]) {
    for (const total of [1, 999, 1000, 99_999, 1_000_000, 999_999_999, 1_000_000_000]) {
      const label = new Intl.NumberFormat(locale).format(total);
      const width = rowNumberColumnWidth(label);
      assert.ok(
        width - CELL_CHROME_PX >= label.length * GLYPH_PX,
        `${locale}: ${width}px holds ${label.length} glyphs (${label})`,
      );
    }
  }
});

test("the track never narrows as the result set grows", () => {
  const widths = [1, 1_000, 1_000_000, 1_000_000_000].map((total) =>
    rowNumberColumnWidth(format(total)),
  );
  for (let index = 1; index < widths.length; index += 1) {
    assert.ok(widths[index] >= widths[index - 1], `${widths[index - 1]} → ${widths[index]}`);
  }
  assert.equal(widths.at(-1), 121);
});

test("the track is sized for the body size the stylesheet declares", () => {
  // `gridLayout.ts` cannot read a CSS token, so it carries the body size as a
  // constant and nothing else in the repo notices when the two drift apart: the
  // track would keep a 12px advance while the digits are painted at 13, and a
  // track ~8% short does not ellipsize the row number, it clips it. Reading the
  // token here is what keeps the two in agreement.
  const declared = declaredBodySizePx();
  assert.equal(
    Number(impliedBodySizePx().toFixed(3)),
    declared,
    `app.css declares --font-size-body: ${declared}px but gridLayout.ts sizes the track for ${
      impliedBodySizePx().toFixed(3)
    }px`,
  );
});
