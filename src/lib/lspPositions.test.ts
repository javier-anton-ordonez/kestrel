import { test } from "node:test";
import assert from "node:assert/strict";

import { fromLspPosition, toLspPosition } from "./lspPositions.ts";

const DOCUMENT = "select *\nfrom users\nwhere id = 1";

test("an offset and its position are each other's way back, across lines", () => {
  for (let offset = 0; offset <= DOCUMENT.length; offset += 1) {
    const position = toLspPosition(DOCUMENT, offset);
    assert.equal(fromLspPosition(DOCUMENT, position), offset, `offset ${offset}`);
  }
  assert.deepEqual(toLspPosition(DOCUMENT, 0), { line: 0, character: 0 });
  assert.deepEqual(toLspPosition(DOCUMENT, 8), { line: 0, character: 8 });
  assert.deepEqual(toLspPosition(DOCUMENT, 9), { line: 1, character: 0 });
  assert.deepEqual(toLspPosition(DOCUMENT, 14), { line: 1, character: 5 });
  assert.deepEqual(toLspPosition(DOCUMENT, 32), { line: 2, character: 12 });
  assert.equal(fromLspPosition(DOCUMENT, { line: 2, character: 6 }), 26);
});

test("the round trip holds whatever the document holds", () => {
  const documents = [
    "",
    "a",
    "select * from users",
    "select *\nfrom users\nwhere id = 1\n",
    "a😀b",
    "\n\n\n",
  ];
  for (const text of documents) {
    for (let offset = 0; offset <= text.length; offset += 1) {
      const position = toLspPosition(text, offset);
      assert.equal(fromLspPosition(text, position), offset, `${JSON.stringify(text)} @ ${offset}`);
    }
  }
});

test("a character outside the BMP counts two units, because that is what LSP counts", () => {
  assert.deepEqual(toLspPosition("😀x", 0), { line: 0, character: 0 });
  assert.deepEqual(toLspPosition("😀x", 2), { line: 0, character: 2 });
  assert.deepEqual(toLspPosition("a😀b", 3), { line: 0, character: 3 });
  assert.equal(fromLspPosition("a😀b", { line: 0, character: 3 }), 3);
  assert.equal(fromLspPosition("a😀b", { line: 0, character: 4 }), 4);
});

test("a position inside a surrogate pair answers that raw UTF-16 index, inside the pair", () => {
  const position = fromLspPosition("😀x", { line: 0, character: 1 });
  assert.equal(position, 1);
  assert.equal(position < "😀x".indexOf("x"), true, "the offset lands inside the surrogate pair");
  assert.deepEqual(toLspPosition("😀x", position), { line: 0, character: 1 });
});

test("in a CRLF document the line is the right one, terminator included", () => {
  const text = "a\r\nbc\r\n";
  assert.deepEqual(toLspPosition(text, 3), { line: 1, character: 0 });
  assert.deepEqual(toLspPosition(text, 4), { line: 1, character: 1 });
  assert.equal(fromLspPosition(text, { line: 1, character: 1 }), 4);
  assert.equal(fromLspPosition(text, { line: 1, character: 3 }), 6);
  assert.deepEqual(toLspPosition(text, 6), { line: 1, character: 3 });
});

test("a line the document does not have is the end of the document", () => {
  assert.equal(fromLspPosition("ab\ncd", { line: 5, character: 0 }), 5);
  assert.equal(fromLspPosition("ab\ncd", { line: -1, character: 0 }), 5);
  assert.equal(fromLspPosition("ab\ncd", { line: 1.5, character: 0 }), 5);
});

test("a character past its line ends at that line, not past it", () => {
  assert.equal(fromLspPosition("ab\ncd", { line: 0, character: 99 }), 2);
  assert.equal(fromLspPosition("ab\ncd", { line: 1, character: 99 }), 5);
  assert.equal(fromLspPosition("ab\ncd", { line: 1, character: -4 }), 3);
});

test("an empty document has one line and one offset", () => {
  assert.deepEqual(toLspPosition("", 0), { line: 0, character: 0 });
  assert.deepEqual(toLspPosition("", 9), { line: 0, character: 0 });
  assert.deepEqual(toLspPosition("", -9), { line: 0, character: 0 });
  assert.equal(fromLspPosition("", { line: 0, character: 0 }), 0);
  assert.equal(fromLspPosition("", { line: 0, character: 7 }), 0);
  assert.equal(fromLspPosition("", { line: 4, character: 0 }), 0);
});

test("a document ending in a newline has a last line, and it is empty", () => {
  assert.deepEqual(toLspPosition("ab\n", 3), { line: 1, character: 0 });
  assert.equal(fromLspPosition("ab\n", { line: 1, character: 0 }), 3);
  assert.equal(fromLspPosition("ab\n", { line: 1, character: 9 }), 3);
});

test("an offset outside the document clamps into it", () => {
  assert.deepEqual(toLspPosition("ab", 99), { line: 0, character: 2 });
  assert.deepEqual(toLspPosition("ab", -3), { line: 0, character: 0 });
  assert.deepEqual(toLspPosition("ab\ncd", 99), { line: 1, character: 2 });
  assert.deepEqual(toLspPosition("ab\ncd", -3), { line: 0, character: 0 });
});
