import { test } from "node:test";
import assert from "node:assert/strict";

import { mergeCompletions, serverCompletions } from "./lspCompletion.ts";
import type { Completion } from "./editorLanguage.ts";

const SERVER: Completion[] = [{ label: "SELECT", kind: "keyword", detail: "plan" }];
const OWN: Completion[] = [
  { label: "select", kind: "helper" },
  { label: "users", kind: "table" },
];
const FLOOR: Completion[] = [
  { label: "users", kind: "keyword" },
  { label: "where", kind: "keyword" },
];

function kindsOf(kind: unknown): Completion["kind"] | undefined {
  return serverCompletions([{ label: "name", kind }])[0]?.kind;
}

test("an array of items and a completion list say the same thing", () => {
  const items = [{ label: "select", kind: 14 }];
  assert.deepEqual(serverCompletions({ items }), serverCompletions(items));
  assert.deepEqual(serverCompletions(items), [{ label: "select", kind: "keyword" }]);
  assert.deepEqual(serverCompletions({ isIncomplete: true, items }), [
    { label: "select", kind: "keyword" },
  ]);
});

test("an item without a label, or with a label that is not text, is not offered", () => {
  assert.deepEqual(
    serverCompletions([{ kind: 14 }, { label: 5 }, { label: "" }, { label: "ok" }, null, 7]),
    [{ label: "ok", kind: "helper" }],
  );
  assert.deepEqual(serverCompletions([{}]), []);
});

test("the kind decides the colour: keyword, member, and a helper for the rest", () => {
  assert.equal(kindsOf(14), "keyword");
  for (const kind of [2, 3, 4]) assert.equal(kindsOf(kind), "helper", `method ${kind}`);
  for (const kind of [7, 9, 13]) assert.equal(kindsOf(kind), "helper", `type ${kind}`);
  for (const kind of [5, 6, 10, 20, 21, 22, 23]) {
    assert.equal(kindsOf(kind), "member", `member ${kind}`);
  }
});

test("an absent or unknown kind is a helper, not a missing line", () => {
  for (const kind of [1, 8, 11, 12, 15, 16, 17, 18, 19, 24, 25, 0, 99, undefined, null, "14"]) {
    assert.equal(kindsOf(kind), "helper", `kind ${String(kind)}`);
  }
  assert.equal(kindsOf(14), "keyword");
});

test("the detail is kept when the server sent one, and never invented", () => {
  assert.deepEqual(serverCompletions([{ label: "select", kind: 14, detail: "SQL keyword" }]), [
    { label: "select", kind: "keyword", detail: "SQL keyword" },
  ]);
  const [without] = serverCompletions([{ label: "select", kind: 14 }]);
  assert.deepEqual(without, { label: "select", kind: "keyword" });
  assert.equal(Object.hasOwn(without, "detail"), false);
  const [odd] = serverCompletions([{ label: "select", detail: 7 }]);
  assert.equal(Object.hasOwn(odd, "detail"), false);
});

test("anything that is neither items nor a list offers nothing", () => {
  const results: unknown[] = [
    null,
    undefined,
    42,
    "select",
    {},
    { items: "no" },
    { items: null },
    true,
    () => [],
  ];
  for (const result of results) {
    assert.deepEqual(serverCompletions(result), [], `result ${String(result)}`);
  }
});

test("the three sources arrive in the order they deserve", () => {
  assert.deepEqual(mergeCompletions(SERVER, OWN, FLOOR, 10), [
    { label: "SELECT", kind: "keyword", detail: "plan" },
    { label: "users", kind: "table" },
    { label: "where", kind: "keyword" },
  ]);
  assert.deepEqual(mergeCompletions([], [], [], 10), []);
});

test("at the same label the earlier source wins, comparing without case", () => {
  const merged = mergeCompletions(SERVER, OWN, FLOOR, 10);
  assert.equal(merged[0]?.label, "SELECT");
  assert.equal(merged[0]?.detail, "plan");
  assert.equal(merged.find((completion) => completion.label === "users")?.kind, "table");
  assert.equal(merged.filter((completion) => completion.label.toLowerCase() === "users").length, 1);
});

test("no label shows up twice, however the sources repeat themselves", () => {
  const merged = mergeCompletions(
    [
      { label: "a", kind: "helper" },
      { label: "a", kind: "member" },
    ],
    [{ label: "A", kind: "keyword" }],
    [
      { label: "a", kind: "table" },
      { label: "b", kind: "table" },
    ],
    20,
  );
  const labels = merged.map((completion) => completion.label.toLowerCase());
  assert.deepEqual(labels, ["a", "b"]);
  assert.equal(new Set(labels).size, labels.length);
  assert.equal(merged[0]?.kind, "helper");
});

test("the cap cuts the list, and a cap of zero or less has nothing to show", () => {
  const labels = (max: number) =>
    mergeCompletions(SERVER, OWN, FLOOR, max).map((completion) => completion.label);
  assert.deepEqual(labels(1), ["SELECT"]);
  assert.deepEqual(labels(2), ["SELECT", "users"]);
  assert.deepEqual(labels(3), ["SELECT", "users", "where"]);
  assert.deepEqual(labels(5), ["SELECT", "users", "where"]);
  assert.deepEqual(labels(0), []);
  assert.deepEqual(labels(-3), []);
});
