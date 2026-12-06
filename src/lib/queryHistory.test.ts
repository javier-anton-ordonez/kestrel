import { test } from "node:test";
import assert from "node:assert/strict";
import { historyPreview, historyRunsBadge, historyWhen } from "./queryHistory.ts";

test("the preview collapses a script to a single line", () => {
  assert.equal(
    historyPreview("SELECT id,\n  name\nFROM people\nWHERE id = 1"),
    "SELECT id, name FROM people WHERE id = 1",
  );
  assert.equal(historyPreview("  SELECT\t  1  "), "SELECT 1");
  assert.equal(historyPreview(""), "");
});

test("the preview cuts a long script with an ellipsis and keeps its head", () => {
  const script = `SELECT ${"x".repeat(200)}`;
  const preview = historyPreview(script, 40);
  assert.equal(preview.length, 40);
  assert.ok(preview.endsWith("…"));
  assert.ok(script.startsWith(preview.slice(0, -1)));
  assert.equal(historyPreview("SELECT 1", 40), "SELECT 1");
});

test("the date reads as today, yesterday or a date of its own", () => {
  const now = new Date(2026, 11, 4, 18, 0).getTime();
  assert.equal(historyWhen(new Date(2026, 11, 4, 14, 5).getTime(), now), "Today 14:05");
  assert.equal(historyWhen(new Date(2026, 11, 3, 23, 59).getTime(), now), "Yesterday 23:59");
  assert.equal(historyWhen(new Date(2026, 10, 30, 9, 7).getTime(), now), "30 Nov 09:07");
  assert.equal(historyWhen(new Date(2025, 0, 2, 8, 9).getTime(), now), "2 Jan 2025 08:09");
});

test("the repeat badge stays hidden for a single execution and counts from the second on", () => {
  assert.equal(historyRunsBadge(1), null, "one run shows no badge");
  assert.equal(historyRunsBadge(2), "×2");
  assert.equal(historyRunsBadge(12), "×12");
});
