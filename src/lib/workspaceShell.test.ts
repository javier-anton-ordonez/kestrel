import assert from "node:assert/strict";
import { test } from "node:test";
import { COMPACT_WIDTH, railPresentation } from "./workspaceShell.ts";

test("a wide window docks the rail and offers no toggle", () => {
  assert.deepEqual(railPresentation(1280, false), { mode: "docked", toggleVisible: false });
  assert.deepEqual(railPresentation(1280, true), { mode: "docked", toggleVisible: false });
});

test("a narrow window hides the rail but keeps the toggle that reopens it", () => {
  assert.deepEqual(railPresentation(900, false), { mode: "hidden", toggleVisible: true });
});

test("the toggle over a narrow window opens the rail as an overlay", () => {
  assert.deepEqual(railPresentation(900, true), { mode: "overlay", toggleVisible: true });
});

test("the compact breakpoint is the boundary between docked and hidden", () => {
  assert.equal(railPresentation(COMPACT_WIDTH, false).mode, "hidden");
  assert.equal(railPresentation(COMPACT_WIDTH + 1, false).mode, "docked");
});
