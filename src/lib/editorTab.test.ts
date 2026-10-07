import { test } from "node:test";
import assert from "node:assert/strict";

import { applyTab } from "./editorTab.ts";

test("a collapsed caret takes the tab at the caret", () => {
  assert.deepEqual(applyTab("ab", 1, 1, false), { text: "a\tb", start: 2, end: 2 });
  assert.deepEqual(applyTab("ab", 0, 0, false), { text: "\tab", start: 1, end: 1 });
  assert.deepEqual(applyTab("ab", 2, 2, false), { text: "ab\t", start: 3, end: 3 });
});

test("a selection indents every line it touches, first and last included", () => {
  assert.deepEqual(applyTab("a\nb", 0, 3, false), { text: "\ta\n\tb", start: 1, end: 5 });
  assert.deepEqual(applyTab("a\nb", 0, 1, false), { text: "\ta\nb", start: 1, end: 2 });
  assert.deepEqual(applyTab("a\nb", 2, 3, false), { text: "a\n\tb", start: 3, end: 4 });
});

test("a selection ending exactly at a line start leaves that line alone", () => {
  assert.deepEqual(applyTab("a\nb", 0, 2, false), { text: "\ta\nb", start: 1, end: 3 });
});

test("Shift+Tab removes a leading tab or up to two spaces", () => {
  assert.deepEqual(applyTab("\tab", 2, 2, true), { text: "ab", start: 1, end: 1 });
  assert.deepEqual(applyTab("  ab", 3, 3, true), { text: "ab", start: 1, end: 1 });
  assert.deepEqual(applyTab(" ab", 2, 2, true), { text: "ab", start: 1, end: 1 });
});

test("Shift+Tab on a line with nothing to remove changes nothing", () => {
  assert.deepEqual(applyTab("ab", 1, 1, true), { text: "ab", start: 1, end: 1 });
  assert.deepEqual(applyTab("", 0, 0, true), { text: "", start: 0, end: 0 });
  assert.deepEqual(applyTab("\n\n", 1, 1, true), { text: "\n\n", start: 1, end: 1 });
});

test("a selection outdents every line it touches", () => {
  assert.deepEqual(applyTab("\ta\n\tb", 0, 5, true), { text: "a\nb", start: 0, end: 3 });
  assert.deepEqual(applyTab("\ta\nb", 0, 4, true), { text: "a\nb", start: 0, end: 3 });
});

test("indent then outdent on a block round-trips", () => {
  const indented = applyTab("select 1\nfrom t\nwhere x", 0, 22, false);
  assert.deepEqual(applyTab(indented.text, indented.start, indented.end, true), {
    text: "select 1\nfrom t\nwhere x",
    start: 0,
    end: 22,
  });
});