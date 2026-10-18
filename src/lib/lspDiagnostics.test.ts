import { test } from "node:test";
import assert from "node:assert/strict";

import { GHOST_KIND, type LayerPiece } from "./editorGhost.ts";
import { markUnderlined, underlineRanges } from "./lspDiagnostics.ts";

const TEXT = "select users";

const PIECES: LayerPiece[] = [
  { key: "token:0", kind: "keyword", text: "select" },
  { key: "space", kind: "punctuation", text: " " },
  { key: "token:7", kind: "identifier", text: "users" },
];

function span(line: number, from: number, to: number): unknown {
  return {
    range: { start: { line, character: from }, end: { line, character: to } },
    message: "unused",
    severity: 2,
  };
}

function flags(marked: (LayerPiece & { underlined: boolean })[]): boolean[] {
  return marked.map((piece) => piece.underlined);
}

test("a diagnostic inside a token marks that piece and none of its neighbours", () => {
  const ranges = underlineRanges(TEXT, [span(0, 2, 5)]);
  assert.deepEqual(ranges, [{ start: 2, end: 5 }]);
  assert.deepEqual(markUnderlined(PIECES, ranges), [
    { key: "token:0", kind: "keyword", text: "select", underlined: true },
    { key: "space", kind: "punctuation", text: " ", underlined: false },
    { key: "token:7", kind: "identifier", text: "users", underlined: false },
  ]);
});

test("a diagnostic crossing two tokens marks both, and the gap between them", () => {
  const ranges = underlineRanges(TEXT, [span(0, 3, 8)]);
  assert.deepEqual(ranges, [{ start: 3, end: 8 }]);
  assert.deepEqual(flags(markUnderlined(PIECES, ranges)), [true, true, true]);
});

test("overlapping and touching diagnostics come out as one span", () => {
  assert.deepEqual(underlineRanges(TEXT, [span(0, 0, 3), span(0, 3, 6)]), [{ start: 0, end: 6 }]);
  assert.deepEqual(underlineRanges(TEXT, [span(0, 0, 6), span(0, 2, 4)]), [{ start: 0, end: 6 }]);
  assert.deepEqual(underlineRanges(TEXT, [span(0, 2, 6), span(0, 0, 4)]), [{ start: 0, end: 6 }]);
  assert.deepEqual(underlineRanges(TEXT, [span(0, 5, 9), span(0, 0, 3)]), [
    { start: 0, end: 3 },
    { start: 5, end: 9 },
  ]);
});

test("a token touched by two diagnostics is one underlined piece", () => {
  const ranges = underlineRanges(TEXT, [span(0, 7, 9), span(0, 10, 12)]);
  assert.deepEqual(ranges, [
    { start: 7, end: 9 },
    { start: 10, end: 12 },
  ]);
  assert.deepEqual(flags(markUnderlined(PIECES, ranges)), [false, false, true]);
});

test("a diagnostic on the last line lands, one past the document does not", () => {
  const text = "select\nusers";
  const pieces: LayerPiece[] = [
    { key: "token:0", kind: "keyword", text: "select" },
    { key: "newline", kind: "punctuation", text: "\n" },
    { key: "token:7", kind: "identifier", text: "users" },
  ];
  assert.deepEqual(underlineRanges(text, [span(1, 1, 3)]), [{ start: 8, end: 10 }]);
  assert.deepEqual(flags(markUnderlined(pieces, underlineRanges(text, [span(1, 1, 3)]))), [
    false,
    false,
    true,
  ]);
  assert.deepEqual(underlineRanges(text, [span(4, 0, 2)]), []);
  assert.deepEqual(underlineRanges(text, [span(1, 6, 9)]), []);
});

test("a diagnostic only partly inside the text is kept as far as the text goes", () => {
  const pastTheLastLine = {
    range: { start: { line: 0, character: 5 }, end: { line: 9, character: 0 } },
  };
  assert.deepEqual(underlineRanges(TEXT, [pastTheLastLine]), [{ start: 5, end: 12 }]);
  assert.deepEqual(underlineRanges(TEXT, [span(0, 7, 99)]), [{ start: 7, end: 12 }]);
  assert.deepEqual(underlineRanges(TEXT, [span(0, 5, 8)]), [{ start: 5, end: 8 }]);
});

test("the spans mark the same pieces whatever order they arrive in", () => {
  const ranges = [
    { start: 10, end: 12 },
    { start: 0, end: 6 },
  ];
  assert.deepEqual(flags(markUnderlined(PIECES, ranges)), [true, false, true]);
});

test("a diagnostic without a full range, upside down or empty is dropped", () => {
  const broken: unknown[] = [
    null,
    7,
    "range",
    {},
    { range: null },
    { range: { start: { line: 0, character: 2 } } },
    { range: { start: { line: 0, character: 2 }, end: { line: 0 } } },
    { range: { start: { line: 0, character: "2" }, end: { line: 0, character: 5 } } },
    { range: { start: { line: 0, character: null }, end: { line: 0, character: 5 } } },
    { range: { start: { line: 0, character: 5 }, end: { line: 0, character: 2 } } },
    { range: { start: { line: 0, character: 4 }, end: { line: 0, character: 4 } } },
    { range: { start: { line: 0, character: Number.NaN }, end: { line: 0, character: 5 } } },
    { range: { start: { line: 0 }, end: { line: 0, character: 5 } } },
  ];
  assert.deepEqual(underlineRanges(TEXT, broken), []);
  assert.deepEqual(underlineRanges(TEXT, null), []);
  assert.deepEqual(underlineRanges(TEXT, { items: [] }), []);
  assert.deepEqual(underlineRanges(TEXT, [...broken, span(0, 0, 6)]), [{ start: 0, end: 6 }]);
});

test("the ghost is not text, so it leaves the offsets where the document put them", () => {
  const pieces: LayerPiece[] = [
    { key: "token:0", kind: "keyword", text: "select" },
    { key: "ghost", kind: GHOST_KIND, text: "er" },
    { key: "space", kind: "punctuation", text: " " },
    { key: "token:7", kind: "identifier", text: "users" },
  ];
  const marked = new Map(
    markUnderlined(pieces, underlineRanges(TEXT, [span(0, 7, 12)])).map((piece) => [
      piece.key,
      piece.underlined,
    ]),
  );
  assert.equal(marked.get("token:0"), false);
  assert.equal(marked.get("space"), false);
  assert.equal(marked.get("token:7"), true);

  const space = markUnderlined(pieces, underlineRanges(TEXT, [span(0, 6, 7)])).find(
    (piece) => piece.key === "space",
  );
  assert.equal(space?.underlined, true);
});

test("without diagnostics the layer keeps its pieces and nothing is underlined", () => {
  const marked = markUnderlined(PIECES, []);
  assert.deepEqual(flags(marked), [false, false, false]);
  assert.deepEqual(
    marked.map((piece) => [piece.key, piece.kind, piece.text]),
    PIECES.map((piece) => [piece.key, piece.kind, piece.text]),
  );
  assert.deepEqual(underlineRanges(TEXT, []), []);
  assert.deepEqual(markUnderlined([], underlineRanges(TEXT, [span(0, 0, 3)])), []);
});
