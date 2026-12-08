import { test } from "node:test";
import assert from "node:assert/strict";

import {
  GHOST_KIND,
  acceptsGhost,
  completionEdit,
  ghostText,
  layerPieces,
  type LayerPiece,
} from "./editorGhost.ts";
import type { Token } from "./editorLanguage.ts";

const TOKENS: Token[] = [
  { kind: "keyword", text: "select", start: 0 },
  { kind: "punctuation", text: " ", start: 6 },
  { kind: "identifier", text: "us", start: 7 },
];

function written(pieces: LayerPiece[]): string {
  return pieces.filter((piece) => piece.kind !== GHOST_KIND).map((piece) => piece.text).join("");
}

function suggested(pieces: LayerPiece[]): string {
  return pieces.filter((piece) => piece.kind === GHOST_KIND).map((piece) => piece.text).join("");
}

test("the ghost writes what the suggestion adds to the word being typed", () => {
  assert.equal(ghostText("us", 2, "user"), "er");
  assert.equal(ghostText("select * from us", 16, "user"), "er");
  assert.equal(ghostText("db.que", 6, "query"), "ry");
});

test("the prefix match ignores case, the same way the language's own filter does", () => {
  assert.equal(ghostText("US", 2, "user"), "er");
  assert.equal(ghostText("us", 2, "USER"), "ER");
});

test("nothing is suggested without a label, or with no rest left", () => {
  assert.equal(ghostText("us", 2, null), null);
  assert.equal(ghostText("user", 4, "user"), null);
});

test("a letter that breaks the prefix takes the ghost away", () => {
  assert.equal(ghostText("us", 2, "user"), "er");
  assert.equal(ghostText("usx", 3, "user"), null);
  assert.equal(ghostText("ux", 2, "user"), null);
});

test("only Tab takes the ghost, on either face of the key, and never with Shift", () => {
  assert.equal(acceptsGhost({ key: "Tab", code: "Tab", shift: false }, "er"), true);
  assert.equal(acceptsGhost({ key: "Tab", code: "Tab", shift: true }, "er"), false);
  assert.equal(acceptsGhost({ key: "Tab", code: "Tab", shift: false }, null), false);
  assert.equal(acceptsGhost({ key: "Enter", code: "Enter", shift: false }, "er"), false);
  assert.equal(acceptsGhost({ key: "Escape", code: "Escape", shift: false }, "er"), false);
  assert.equal(
    acceptsGhost({ key: "Unidentified", code: "Tab", shift: false }, "er"),
    true,
    "WebKitGTK's Unidentified face of plain Tab still takes the ghost",
  );
  assert.equal(
    acceptsGhost({ key: "Unidentified", code: "Tab", shift: true }, "er"),
    false,
    "the Unidentified face of Shift+Tab is still the way out of an indent",
  );
});

test("taking a suggestion replaces the word under the caret, caret after the label", () => {
  assert.deepEqual(completionEdit("us", 2, "user"), { text: "user", caret: 4 });
  assert.deepEqual(completionEdit("select * from us", 16, "user"), {
    text: "select * from user",
    caret: 18,
  });
  assert.deepEqual(completionEdit("us()", 2, "user"), { text: "user()", caret: 4 });
});

test("a suggestion is taken at the word's start, whatever the caret did inside it", () => {
  assert.deepEqual(completionEdit("useer", 3, "user"), { text: "userer", caret: 4 });
  assert.deepEqual(
    completionEdit("select ", 7, "select"),
    { text: "select select", caret: 13 },
    "no word under the caret: the label is written at the caret",
  );
});

test("a caret on a dot takes the label whole instead of doing nothing", () => {
  assert.deepEqual(completionEdit("kestrel.", 8, "connect"), {
    text: "kestrel.connect",
    caret: 15,
  });
  assert.deepEqual(completionEdit("select * from users.", 20, "users.id"), {
    text: "select * from users.id",
    caret: 22,
  });
  assert.deepEqual(completionEdit("select * from users.i", 21, "users.id"), {
    text: "select * from users.id",
    caret: 22,
  });
});

test("the ghost after a dot shows only what is not written yet", () => {
  assert.equal(ghostText("kestrel.", 8, "connect"), "connect");
  assert.equal(ghostText("select * from users.", 20, "users.id"), "id");
  assert.equal(ghostText("select * from users.i", 21, "users.id"), "d");
  assert.equal(ghostText("select ", 7, "select"), "select");
});

test("the label is written whole at the caret where the box opens with nothing typed under it", () => {
  assert.deepEqual(completionEdit("SELECT * FROM ", 14, "orders"), {
    text: "SELECT * FROM orders",
    caret: 20,
  });
  assert.equal(ghostText("SELECT * FROM ", 14, "orders"), "orders");
  assert.equal(ghostText("", 0, "select"), "select");
});

test("the ghost is spliced at the end of the word the caret closes", () => {
  assert.deepEqual(layerPieces(TOKENS, 9, "er"), [
    { key: "token:0", kind: "keyword", text: "select" },
    { key: "token:6", kind: "punctuation", text: " " },
    { key: "token:7", kind: "identifier", text: "us" },
    { key: "ghost", kind: GHOST_KIND, text: "er" },
  ]);
});

test("a caret inside a token splits it, so the ghost keeps the token's own colour around it", () => {
  assert.deepEqual(layerPieces(TOKENS, 8, "er"), [
    { key: "token:0", kind: "keyword", text: "select" },
    { key: "token:6", kind: "punctuation", text: " " },
    { key: "head:7", kind: "identifier", text: "u" },
    { key: "ghost", kind: GHOST_KIND, text: "er" },
    { key: "tail:7", kind: "identifier", text: "s" },
  ]);
});

test("a caret on a token boundary puts the ghost before the token that starts there", () => {
  assert.deepEqual(layerPieces(TOKENS, 6, "er"), [
    { key: "token:0", kind: "keyword", text: "select" },
    { key: "ghost", kind: GHOST_KIND, text: "er" },
    { key: "token:6", kind: "punctuation", text: " " },
    { key: "token:7", kind: "identifier", text: "us" },
  ]);
  assert.deepEqual(layerPieces(TOKENS, 0, "er")[0], { key: "ghost", kind: GHOST_KIND, text: "er" });
});

test("without a ghost the layer is the tokens themselves, in order", () => {
  assert.deepEqual(layerPieces(TOKENS, 8, null), [
    { key: "token:0", kind: "keyword", text: "select" },
    { key: "token:6", kind: "punctuation", text: " " },
    { key: "token:7", kind: "identifier", text: "us" },
  ]);
  assert.deepEqual(layerPieces(TOKENS, 8, ""), layerPieces(TOKENS, 8, null));
  assert.deepEqual(layerPieces([], 0, null), []);
});

test("the ghost never hides or reorders the text, wherever the caret is", () => {
  const text = TOKENS.map((token) => token.text).join("");
  for (let caret = 0; caret <= text.length; caret += 1) {
    const pieces = layerPieces(TOKENS, caret, "er");
    assert.equal(written(pieces), text, `caret ${caret}`);
    assert.equal(suggested(pieces), "er", `caret ${caret}`);
    assert.equal(new Set(pieces.map((piece) => piece.key)).size, pieces.length, `caret ${caret}`);
  }
});

test("the ghost stands alone when the text has no tokens at all", () => {
  assert.deepEqual(layerPieces([], 0, "er"), [{ key: "ghost", kind: GHOST_KIND, text: "er" }]);
});
