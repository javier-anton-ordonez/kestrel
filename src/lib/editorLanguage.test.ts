import assert from "node:assert/strict";
import test from "node:test";

import { lineColumnAt, replaceRange, tokenAt, wordAt, type Token } from "./editorLanguage.ts";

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
