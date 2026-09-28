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

test("every width the window can take keeps the actions reachable", () => {
  // The window cannot go below its configured minWidth, but nothing in this rule
  // depends on that: the invariant is what keeps an action from becoming
  // unreachable, at any width and whatever the toggle was left at.
  for (let width = 0; width <= 2560; width++) {
    for (const open of [false, true]) {
      const { mode, toggleVisible } = railPresentation(width, open);
      assert.equal(
        toggleVisible,
        mode !== "docked",
        `at ${width}px (${open ? "opened" : "closed"}) the rail is ${mode} with toggle ${toggleVisible}`,
      );
    }
  }
});

test("the two window sizes the shell is specified for behave as specified", () => {
  assert.equal(railPresentation(1280, false).mode, "docked");
  assert.equal(railPresentation(900, false).mode, "hidden");
  assert.equal(railPresentation(900, true).mode, "overlay");
});
