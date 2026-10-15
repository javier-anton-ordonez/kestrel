import { test } from "node:test";
import assert from "node:assert/strict";
import { focusTarget } from "./focusMove.ts";

test("next walks the tab order forward and wraps at the end", () => {
  assert.equal(focusTarget(0, 3, "next"), 1);
  assert.equal(focusTarget(1, 3, "next"), 2);
  assert.equal(focusTarget(2, 3, "next"), 0);
});

test("previous walks the tab order backward and wraps at the start", () => {
  assert.equal(focusTarget(2, 3, "previous"), 1);
  assert.equal(focusTarget(1, 3, "previous"), 0);
  assert.equal(focusTarget(0, 3, "previous"), 2);
});

test("nothing to reach means no target, so the key stays with the browser", () => {
  assert.equal(focusTarget(0, 1, "next"), null);
  assert.equal(focusTarget(0, 0, "previous"), null);
  assert.equal(focusTarget(-1, 4, "next"), null);
});
