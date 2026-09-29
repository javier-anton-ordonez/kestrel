import assert from "node:assert/strict";
import { test } from "node:test";
import { COMPACT_WIDTH, railMode } from "./workspaceShell.ts";

test("a wide window docks the rail whatever the toggle was left at", () => {
  assert.equal(railMode(1280, false), "docked");
  assert.equal(railMode(1280, true), "docked");
});

test("the compact breakpoint is the boundary between docked and hidden", () => {
  assert.equal(railMode(COMPACT_WIDTH, false), "hidden");
  assert.equal(railMode(COMPACT_WIDTH + 1, false), "docked");
});

test("a narrow window hides the rail until the toggle opens it as an overlay", () => {
  assert.equal(railMode(900, false), "hidden");
  assert.equal(railMode(900, true), "overlay");
});
