import { test } from "node:test";
import assert from "node:assert/strict";
import {
  QUERY_PAGE_SIZE,
  queryPageNextOffset,
  queryPageNumber,
  queryPagePreviousOffset,
  queryPageRange,
  queryPageVisible,
  queryPageWithBlock,
} from "./queryPage.ts";
import type { QueryRun, QuerySet } from "./types.ts";

test("a statement whose rows all arrived shows no pager", () => {
  assert.equal(QUERY_PAGE_SIZE, 1000, "one page is 1000 rows, as the ticket asks");
  assert.equal(queryPageVisible({ offset: 0, hasMore: false }), false);
});

test("a following block or a non-first block shows the pager", () => {
  assert.equal(queryPageVisible({ offset: 0, hasMore: true }), true);
  assert.equal(queryPageVisible({ offset: 1000, hasMore: true }), true);
  assert.equal(queryPageVisible({ offset: 1000, hasMore: false }), true);
});

test("the page number counts pages of QUERY_PAGE_SIZE from the offset", () => {
  assert.equal(queryPageNumber(0), 1);
  assert.equal(queryPageNumber(1000), 2);
  assert.equal(queryPageNumber(4500), 5);
});

test("the range names the first and last row of the window", () => {
  assert.equal(queryPageRange(0, 1000), "1–1,000");
  assert.equal(queryPageRange(1000, 500), "1,001–1,500");
  assert.equal(queryPageRange(1000, 0), "", "an empty window names no range");
});

test("the offsets step one page and never fall below zero", () => {
  assert.equal(queryPageNextOffset(0), 1000);
  assert.equal(queryPageNextOffset(1000), 2000);
  assert.equal(queryPagePreviousOffset(1000), 0);
  assert.equal(queryPagePreviousOffset(350), 0);
});

function blockSet(offset: number, hasMore: boolean): QuerySet {
  return {
    columns: ["id"],
    rows: [],
    affected_rows: 0,
    line: 1,
    column: 1,
    offset,
    has_more: hasMore,
  };
}

test("a fetched block lands on its own set and leaves the rest of the run alone", () => {
  const other = blockSet(0, false);
  const run: QueryRun = { sets: [blockSet(0, true), other], failure: null };
  const block = blockSet(1000, false);

  const paged = queryPageWithBlock(run, 0, block);

  assert.equal(paged.sets[1], other, "the set that was not paged keeps its window");
  assert.equal(paged.sets[0], block, "the block replaces the set it was fetched for");
  assert.equal(paged.failure, null, "whatever the run carried stays as it was");
});
