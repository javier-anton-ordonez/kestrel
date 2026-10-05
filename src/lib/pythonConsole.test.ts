import assert from "node:assert/strict";
import test from "node:test";

import { appendLine, consoleStatus, MAX_CONSOLE_LINES, type ConsoleLine } from "./pythonConsole.ts";

function lines(count: number): ConsoleLine[] {
  return Array.from({ length: count }, (_, index) => ({ stream: "stdout", text: `line ${index}` }));
}

test("a line is appended in order", () => {
  const next = appendLine(lines(2), { stream: "stderr", text: "boom" });
  assert.deepEqual(
    next.map((line) => line.text),
    ["line 0", "line 1", "boom"],
  );
});

test("the console keeps every line it still has room for", () => {
  const kept = appendLine(lines(MAX_CONSOLE_LINES - 1), { stream: "stdout", text: "last" });
  assert.equal(kept.length, MAX_CONSOLE_LINES);
  assert.equal(kept.at(-1)?.text, "last");
});

test("the oldest lines are dropped once the cap is passed", () => {
  const kept = appendLine(lines(MAX_CONSOLE_LINES + 10), { stream: "stdout", text: "newest" });
  assert.equal(kept.length, MAX_CONSOLE_LINES);
  assert.equal(kept.at(-1)?.text, "newest");
  assert.equal(kept[0]?.text, "line 11");
});

test("nothing has run yet", () => {
  assert.deepEqual(consoleStatus(false, null, null), { text: "Ready", failed: false });
});

test("a run is announced with its process while it has one", () => {
  assert.deepEqual(consoleStatus(true, null, null), { text: "Running…", failed: false });
  assert.deepEqual(consoleStatus(true, 4242, null), { text: "Running (PID 4242)", failed: false });
});

test("an exit code of zero is a finish, anything else is a failure", () => {
  assert.deepEqual(consoleStatus(false, null, 0), { text: "Finished · exit 0", failed: false });
  assert.deepEqual(consoleStatus(false, null, 1), { text: "Failed · exit 1", failed: true });
  assert.deepEqual(consoleStatus(false, null, 139), { text: "Failed · exit 139", failed: true });
});
