import assert from "node:assert/strict";
import test from "node:test";

import {
  completionSpan,
  lineColumnAt,
  opensCompletionAt,
  replaceRange,
  tokenAt,
  wordAt,
  type Token,
} from "./editorLanguage.ts";

const QUOTED: Token[] = [
  { kind: "identifier", text: "name", start: 0 },
  { kind: "punctuation", text: " = ", start: 4 },
  { kind: "string", text: '"value"', start: 7 },
];

test("the caret on a token's first character sits before it, not inside it", () => {
  assert.equal(tokenAt(QUOTED, 7), null, "on the opening quote");
  assert.equal(tokenAt(QUOTED, 8)?.kind, "string", "on the first character of the value");
  assert.equal(tokenAt(QUOTED, 13)?.kind, "string", "on the last character of the value");
  assert.equal(tokenAt(QUOTED, 14), null, "after the closing quote the caret is back in code");
});

test("the caret at the end of a literal that never closed is still inside it", () => {
  const tokens: Token[] = [
    { kind: "identifier", text: "name", start: 0 },
    { kind: "punctuation", text: " = ", start: 4 },
    { kind: "string", text: "'open", start: 7 },
  ];
  assert.equal(tokenAt(tokens, 12)?.kind, "string");
});

test("a caret outside a token, or between two of them, belongs to neither", () => {
  const tokens: Token[] = [
    { kind: "keyword", text: "SELECT", start: 0 },
    { kind: "punctuation", text: " ", start: 6 },
    { kind: "number", text: "1", start: 7 },
  ];
  assert.equal(tokenAt(tokens, 0), null, "before the first character of the keyword");
  assert.equal(tokenAt(tokens, 1)?.kind, "keyword", "on the second character, inside it");
  assert.equal(tokenAt(tokens, 6), null, "in the space between the two tokens");
  assert.equal(tokenAt(tokens, 7), null, "on the first character of the number");
});

test("a word is what the caret has just written, dollar signs included", () => {
  assert.deepEqual(wordAt("from orders", 4), { word: "from", start: 0 });
  assert.equal(wordAt("from orders", 5), null, "the caret is past the space, not in a word");
  assert.deepEqual(wordAt("t.total", 7), { word: "total", start: 2 });
  assert.deepEqual(wordAt("price$", 6), { word: "price$", start: 0 });
});

test("a completion replaces the word in place", () => {
  assert.equal(replaceRange("sele*", 0, 4, "SELECT"), "SELECT*");
  assert.equal(replaceRange("", 0, 0, "x"), "x");
});

test("lines and columns count from one, as engines and the gutter do", () => {
  assert.deepEqual(lineColumnAt("a\nbb\nccc", 0), { line: 1, column: 1 });
  assert.deepEqual(lineColumnAt("a\nbb\nccc", 3), { line: 2, column: 2 });
  assert.deepEqual(lineColumnAt("a\nbb\nccc", 7), { line: 3, column: 3 });
});

test("a box may open at the end of a word and right after a dot, and nowhere else", () => {
  assert.equal(opensCompletionAt("kestrel.co", 10), true, "a word is being written");
  assert.equal(opensCompletionAt("kestrel.", 8), true, "the dot is the moment itself");
  assert.equal(opensCompletionAt("select * from users.", 20), true);
  assert.equal(opensCompletionAt("select ", 7), false, "a space must not open a box");
  assert.equal(opensCompletionAt("select * ", 9), false);
  assert.equal(opensCompletionAt("", 0), false, "an empty buffer has nothing to offer");
  assert.equal(opensCompletionAt("users.i", 7), true);
});

test("the span a completion takes ends at the caret, receiver included", () => {
  assert.deepEqual(completionSpan("us", 2, "user"), { start: 0, end: 2 });
  assert.deepEqual(completionSpan("kestrel.", 8, "connect"), { start: 8, end: 8 });
  assert.deepEqual(completionSpan("kestrel.co", 10, "connect"), { start: 8, end: 10 });
  assert.deepEqual(completionSpan("select * from users.", 20, "users.id"), {
    start: 14,
    end: 20,
  });
  assert.deepEqual(completionSpan("select * from users.i", 21, "users.id"), {
    start: 14,
    end: 21,
  });
  assert.deepEqual(
    completionSpan("select ", 7, "select"),
    { start: 7, end: 7 },
    "no word, no dot: the label is written at the caret",
  );
});

test("the span of a completion with nothing typed under the caret is the caret itself", () => {
  assert.deepEqual(completionSpan("SELECT * FROM ", 14, "orders"), { start: 14, end: 14 });
  assert.deepEqual(completionSpan("", 0, "select"), { start: 0, end: 0 });
});
