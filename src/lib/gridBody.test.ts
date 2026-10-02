// Body plan tests — the pure module (`gridBody.ts`), no webview.
import { test } from "node:test";
import assert from "node:assert/strict";

import { planBody, type BodyPlanRequest } from "./gridBody.ts";

const ROW_HEIGHT = 30;
const HEADER_HEIGHT = 34;
const OVERSCAN = 8;

/** A 500-row page in a viewport that shows about 10 rows at a time. */
function plan(overrides: Partial<BodyPlanRequest> = {}) {
  return planBody({
    storedRowCount: 500,
    scrollTop: 0,
    viewportHeight: HEADER_HEIGHT + 10 * ROW_HEIGHT,
    headerHeight: HEADER_HEIGHT,
    rowHeight: ROW_HEIGHT,
    overscan: OVERSCAN,
    draftIndex: -1,
    ...overrides,
  });
}

test("the window is the viewport plus the overscan, and no page row beyond it", () => {
  const top = plan();
  assert.equal(top.first, 0, "no row above the first one is mounted");
  assert.equal(top.last, 10 + OVERSCAN * 2);

  const scrolled = plan({ scrollTop: HEADER_HEIGHT + 100 * ROW_HEIGHT });
  assert.equal(scrolled.first, 100 - OVERSCAN);
  assert.equal(scrolled.last, 100 - OVERSCAN + 10 + OVERSCAN * 2);

  const bottom = plan({ scrollTop: HEADER_HEIGHT + 499 * ROW_HEIGHT });
  assert.equal(bottom.first, 499 - OVERSCAN);
  assert.equal(bottom.last, 500, "a window past the last row is cut at the page");

  const short = plan({ storedRowCount: 3 });
  assert.deepEqual(
    [short.first, short.last],
    [0, 3],
    "a page shorter than the window mounts the page, and never a negative slice",
  );
  const overScrolled = plan({ storedRowCount: 3, scrollTop: 100000 });
  assert.deepEqual([overScrolled.first, overScrolled.last], [3, 3]);
  assert.equal(overScrolled.count, 3);
});

test("the sticky header is not a row: it is subtracted before the window is cut", () => {
  assert.equal(
    plan({ scrollTop: HEADER_HEIGHT - 10 }).first,
    0,
    "scrolled to the very top the sticky header covers the first rows, so nothing is above row 0",
  );
  assert.equal(plan({ scrollTop: HEADER_HEIGHT + ROW_HEIGHT }).first, 0);
  assert.equal(plan({ scrollTop: HEADER_HEIGHT + 2 * ROW_HEIGHT }).first, 0);
  assert.equal(plan({ scrollTop: HEADER_HEIGHT + 10 * ROW_HEIGHT }).first, 10 - OVERSCAN);
});

test("no draft means no extra row and nothing to keep mounted", () => {
  const none = plan({ scrollTop: HEADER_HEIGHT + 300 * ROW_HEIGHT });
  assert.equal(none.draft, -1);
  assert.equal(none.count, 500, "the body is exactly the page it is showing");
});

test("the row being filled in is mounted whatever the scroll is doing", () => {
  for (const scrollTop of [0, 100, HEADER_HEIGHT + 5 * ROW_HEIGHT, 100000]) {
    const planAt = plan({ scrollTop, draftIndex: 500 });
    assert.equal(
      planAt.draft,
      500,
      `scroll ${scrollTop} unmounts a draft row that sits past every window`,
    );
    assert.equal(planAt.count, 501, `scroll ${scrollTop} leaves the draft row outside the body`);
  }

  const inPlace = plan({ scrollTop: 0, draftIndex: 3 });
  assert.equal(inPlace.draft, 3, "a draft drawn over a page row needs no room of its own");
  assert.equal(inPlace.count, 500, "the window already covers that index, so the body is the page");
});

test("a draft row cannot be planned past the end of the body", () => {
  const stale = plan({ storedRowCount: 10, draftIndex: 40 });
  assert.equal(stale.draft, 10);
  assert.equal(stale.count, 11);
});