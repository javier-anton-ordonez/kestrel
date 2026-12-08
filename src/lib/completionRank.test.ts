import assert from "node:assert/strict";
import test from "node:test";

import { rankCompletions } from "./completionRank.ts";
import type { Completion } from "./editorLanguage.ts";

const STARTERS = [
  "select",
  "insert",
  "update",
  "delete",
  "create",
  "with",
  "drop",
  "alter",
  "truncate",
  "replace",
];

function keyword(label: string): Completion {
  return { label, kind: "keyword" };
}

function labels(offers: Completion[]): string[] {
  return offers.map((offer) => offer.label);
}

test("the offer that matches what is typed best comes first", () => {
  const ranked = rankCompletions(
    [keyword("smart"), keyword("user_art"), keyword("artist"), keyword("train")],
    "art",
    STARTERS,
  );
  assert.deepEqual(labels(ranked), ["artist", "user_art", "smart"]);
});

test("a match that is not a prefix has to be three characters long to be offered", () => {
  const ranked = rankCompletions(
    [keyword("user_id"), keyword("grid"), keyword("identity")],
    "id",
    STARTERS,
  );
  assert.deepEqual(labels(ranked), ["identity"]);
});

test("within one rank the shorter label comes first, then the alphabet, and a starter is not boosted", () => {
  const ranked = rankCompletions(
    [keyword("insert"), keyword("inner"), keyword("index")],
    "in",
    STARTERS,
  );
  assert.deepEqual(labels(ranked), ["index", "inner", "insert"]);
});

test("with nothing typed the common statement starts come first, in their own order", () => {
  const ranked = rankCompletions(
    [keyword("as"), keyword("orders"), keyword("select"), keyword("users"), keyword("insert"), keyword("update")],
    "",
    STARTERS,
  );
  assert.deepEqual(labels(ranked), ["select", "insert", "update", "as", "users", "orders"]);
});

test("the word already typed in full is not offered back, whatever its case", () => {
  const ranked = rankCompletions(
    [keyword("SELECT"), keyword("select"), keyword("selection")],
    "select",
    STARTERS,
  );
  assert.deepEqual(labels(ranked), ["selection"]);
});

test("nothing that does not match what is typed survives the rank", () => {
  assert.deepEqual(rankCompletions([keyword("orders"), keyword("customers")], "zz", STARTERS), []);
});
