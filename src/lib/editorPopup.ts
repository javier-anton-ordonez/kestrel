/**
 * Where the completion box goes, and the pixel frame that decides it.
 *
 * The box is placed from numbers, not from the DOM: below the caret's line when
 * the visible area has room for its whole height, above it when it does not, and
 * never over the line being written. When neither side can hold the whole box
 * the roomier side takes it and the box is capped to that room, so it scrolls
 * instead of covering what the user is typing.
 *
 * `CodeEditor.svelte` reports the caret's line, how far the text has scrolled,
 * how many rows the box shows at once and how tall the visible area is, and paints
 * the answer; the arithmetic that turns those into a place lives here, where it
 * can be checked without a webview.
 *
 * `EDITOR_LINE_HEIGHT`, `EDITOR_PADDING_TOP`, `POPUP_ROW_HEIGHT` and
 * `POPUP_BORDER` are pixels CSS has to agree with: one of them disagreeing with
 * `.code-editor__layer` or `.code-editor__offer` moves the box without any code
 * noticing.
 */

/** One line of text, in pixels: the layers' own `line-height`. */
export const EDITOR_LINE_HEIGHT = 20;

/** The text's top padding inside the layer, which the scrolled text starts below. */
export const EDITOR_PADDING_TOP = 10;

/** One row of the box, in pixels, borders and padding included: the offer's own `height`. */
export const POPUP_ROW_HEIGHT = 26;

/** The box's two 1px borders. */
export const POPUP_BORDER = 2;

/** How much room is kept between the box and the line it must not cover. */
export const POPUP_GAP = 4;

export type PopupSide = "below" | "above";

/** What the component knows about the editor when it has to place the box. */
export interface PopupFrame {
  /** The 1-based line the caret is on. */
  caretLine: number;
  /** How far the text has scrolled up, in pixels. */
  scrollTop: number;
  /** How many rows the box shows at once; the offers beyond them scroll beneath. */
  rows: number;
  /** The visible height of the text area, in pixels; `Infinity` while unmeasured. */
  viewportHeight: number;
}

export interface PopupPlacement {
  side: PopupSide;
  /** The box's top edge, in pixels from the top of the visible text area. */
  top: number;
  /** The height the box may take; below its content's only when it must scroll. */
  maxHeight: number;
}

/** The caret line's top edge, in pixels from the top of the visible text area. */
export function caretTop(caretLine: number, scrollTop: number): number {
  return EDITOR_PADDING_TOP + EDITOR_LINE_HEIGHT * (Math.max(1, caretLine) - 1) - scrollTop;
}

/** How tall a box of `rows` rows is, its borders included. */
export function popupHeight(rows: number): number {
  return Math.max(0, rows) * POPUP_ROW_HEIGHT + POPUP_BORDER;
}

/**
 * The side and the top the box takes, from the caret's line downwards unless the
 * visible area runs out: the box owns the space its own height needs and the line
 * owns the line, and when the two do not both fit the box gives way and scrolls
 * rather than covering the caret.
 */
export function placePopup(frame: PopupFrame): PopupPlacement {
  const height = popupHeight(frame.rows);
  const lineTop = caretTop(frame.caretLine, frame.scrollTop);
  const below = lineTop + EDITOR_LINE_HEIGHT + POPUP_GAP;
  const roomAbove = lineTop - POPUP_GAP;
  const roomBelow = frame.viewportHeight - below;
  if (height <= roomBelow) return { side: "below", top: below, maxHeight: height };
  if (height <= roomAbove) return { side: "above", top: roomAbove - height, maxHeight: height };
  return roomAbove > roomBelow
    ? { side: "above", top: 0, maxHeight: Math.max(0, roomAbove) }
    : { side: "below", top: below, maxHeight: Math.max(0, roomBelow) };
}
