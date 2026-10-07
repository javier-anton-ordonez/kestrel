/**
 * Grid layout rules, kept out of `DataGrid.svelte` so they can be checked
 * without a webview (`gridLayout.test.ts`).
 *
 * The column widths the grid derives live here because they are a function of
 * the result set, not of the window: the typography pass moved the body size
 * without moving the hardcoded track the row numbers were laid out for, and a
 * fixed track then became narrower than the number it had to hold.
 */

/**
 * Glyph advance of the code font at `--font-size-body`. The faces in the
 * `--font-code` stack advance 0.6-0.61em, and the widest one is the one an
 * estimate has to survive.
 */
const MONO_ADVANCE_EM = 0.61;
const BODY_SIZE_PX = 13;

/** Padding (8px a side) plus the 1px right border of a `.row-number` cell. */
const ROW_NUMBER_CHROME_PX = 17;

/** A result set of a few hundred rows never needs a wider track than this. */
const ROW_NUMBER_FLOOR_PX = 64;

/**
 * Width of the row-number column, in px, for the widest number it can be asked
 * to hold: the last row of the result set, formatted the way the footer and the
 * titlebar format it (so the grouping separator counts as a glyph).
 *
 * Deriving it from the total is what keeps a million rows readable. A track
 * sized for the previous threshold does not push the row numbers aside, it lets
 * them paint over the first data cell.
 */
export function rowNumberColumnWidth(formattedTotalRows: string): number {
  const glyphs = Math.max(1, formattedTotalRows.length);
  return Math.max(
    ROW_NUMBER_FLOOR_PX,
    Math.ceil(glyphs * BODY_SIZE_PX * MONO_ADVANCE_EM) + ROW_NUMBER_CHROME_PX,
  );
}
