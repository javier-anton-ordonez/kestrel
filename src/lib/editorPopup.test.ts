import { test } from "node:test";
import assert from "node:assert/strict";

import {
  EDITOR_LINE_HEIGHT,
  POPUP_GAP,
  caretTop,
  placePopup,
  popupHeight,
  type PopupFrame,
  type PopupPlacement,
} from "./editorPopup.ts";

function frame(overrides: Partial<PopupFrame> = {}): PopupFrame {
  return { caretLine: 1, scrollTop: 0, rows: 1, viewportHeight: 300, ...overrides };
}

/** Whether the box leaves the caret's own line alone, whichever side it took. */
function clearsCaretLine(frame: PopupFrame, placement: PopupPlacement): boolean {
  const lineTop = caretTop(frame.caretLine, frame.scrollTop);
  const lineBottom = lineTop + EDITOR_LINE_HEIGHT;
  return placement.top + placement.maxHeight <= lineTop || placement.top >= lineBottom;
}

test("the caret's line is counted from the text's padding, minus what has scrolled", () => {
  assert.equal(caretTop(1, 0), 10);
  assert.equal(caretTop(3, 0), 50);
  assert.equal(caretTop(3, 40), 10);
  assert.equal(caretTop(0, 0), 10);
});

test("a box of n rows is n rows tall, borders included", () => {
  assert.equal(popupHeight(0), 2);
  assert.equal(popupHeight(1), 28);
  assert.equal(popupHeight(8), 210);
});

test("a caret at the top with room below puts the box under its own line", () => {
  assert.deepEqual(placePopup(frame({ caretLine: 1, rows: 1 })), {
    side: "below",
    top: 34,
    maxHeight: 28,
  });
});

test("a caret near the bottom with no room below puts the box above its line", () => {
  assert.deepEqual(placePopup(frame({ caretLine: 12, rows: 4 })), {
    side: "above",
    top: 120,
    maxHeight: 106,
  });
});

test("the box goes below while the room below holds all eight rows", () => {
  assert.deepEqual(placePopup(frame({ caretLine: 2, rows: 8, viewportHeight: 600 })), {
    side: "below",
    top: 54,
    maxHeight: 210,
  });
});

test("eight rows too tall for the room below go above when the room above holds them", () => {
  assert.deepEqual(placePopup(frame({ caretLine: 15, rows: 8, viewportHeight: 400 })), {
    side: "above",
    top: 76,
    maxHeight: 210,
  });
});

test("when neither side holds the box, the roomier side takes it and it is capped", () => {
  assert.deepEqual(placePopup(frame({ caretLine: 5, rows: 8, viewportHeight: 300 })), {
    side: "below",
    top: 114,
    maxHeight: 186,
  });
  assert.deepEqual(placePopup(frame({ caretLine: 10, rows: 8, viewportHeight: 300 })), {
    side: "above",
    top: 0,
    maxHeight: 186,
  });
});

test("an unmeasured viewport leaves the box below the line", () => {
  assert.deepEqual(placePopup(frame({ caretLine: 9, rows: 3, viewportHeight: Infinity })), {
    side: "below",
    top: 194,
    maxHeight: 80,
  });
});

test("scrolling the caret's line to the top of the visible area moves the box with it", () => {
  const scrolled = frame({ caretLine: 6, scrollTop: 100, rows: 2 });
  assert.deepEqual(placePopup(scrolled), placePopup({ ...scrolled, caretLine: 1, scrollTop: 0 }));
});

test("no caret line and no box size ever overlap, in either direction", () => {
  for (let rows = 0; rows <= 8; rows += 1) {
    for (let caretLine = 1; caretLine <= 24; caretLine += 1) {
      for (const viewportHeight of [40, 120, 300, 800, Infinity]) {
        const current = frame({ caretLine, rows, viewportHeight });
        const placement = placePopup(current);
        assert.ok(
          clearsCaretLine(current, placement),
          `rows ${rows}, line ${caretLine}, viewport ${viewportHeight}: ${JSON.stringify(placement)}`,
        );
        assert.ok(placement.top >= 0, `top ${placement.top} is inside the visible area`);
        assert.ok(placement.maxHeight <= popupHeight(rows));
      }
    }
  }
});

test("the box is placed a gap away from the line it must not cover", () => {
  const below = placePopup(frame({ caretLine: 1, rows: 1 }));
  assert.equal(below.top, caretTop(1, 0) + EDITOR_LINE_HEIGHT + POPUP_GAP);
  const above = placePopup(frame({ caretLine: 12, rows: 4 }));
  assert.equal(above.top + above.maxHeight, caretTop(12, 0) - POPUP_GAP);
});
