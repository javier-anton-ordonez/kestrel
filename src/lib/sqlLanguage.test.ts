import assert from "node:assert/strict";
import test from "node:test";

import {
  completionAt,
  completionOpensAt,
  insideLiteral,
  lineColumnAt,
  lineStarts,
  replaceRange,
  tokenize,
  wordAt,
} from "./sqlLanguage.ts";
import type { SchemaTree } from "./types.ts";

const SCHEMA: SchemaTree = {
  database: "shop",
  objects: [
    {
      name: "orders",
      kind: "table",
      columns: [
        { name: "id", dataType: "INTEGER", nullable: false, binary: false },
        { name: "customer", dataType: "TEXT", nullable: true, binary: false },
      ],
      primaryKey: ["id"],
      foreignKeys: [],
      indexes: [],
    },
    { name: "customers", kind: "table", columns: [{ name: "name", dataType: "TEXT", nullable: true, binary: false }], primaryKey: [], foreignKeys: [], indexes: [] },
    { name: "active_orders", kind: "view", columns: [], primaryKey: [], foreignKeys: [], indexes: [] },
  ],
};

/** The tokens of a document, which is what makes the coverage property testable. */
function kinds(text: string): [SqlKind, string][] {
  return tokenize(text).map((token) => [token.kind, token.text]);
}
type SqlKind = ReturnType<typeof tokenize>[number]["kind"];

test("the tokens of a document concatenate back into the document", () => {
  const text = "SELECT id, 'a''b' -- note\nFROM orders WHERE id > 10;";
  assert.equal(tokenize(text).map((token) => token.text).join(""), text);
});

test("keywords, names, numbers and literals are told apart", () => {
  assert.deepEqual(kinds("select id from orders"), [
    ["keyword", "select"],
    ["punctuation", " "],
    ["identifier", "id"],
    ["punctuation", " "],
    ["keyword", "from"],
    ["punctuation", " "],
    ["identifier", "orders"],
  ]);
  assert.deepEqual(kinds("x = 42.5e-3"), [
    ["identifier", "x"],
    ["punctuation", " "],
    ["punctuation", "="],
    ["punctuation", " "],
    ["number", "42.5e-3"],
  ]);
});

test("a keyword is a keyword whatever its case", () => {
  assert.equal(tokenize("SeLeCt")[0]?.kind, "keyword");
  assert.equal(tokenize("selection")[0]?.kind, "identifier");
});

test("each dialect's comment form is recognised, and a single dash is not", () => {
  assert.deepEqual(kinds("-- gone\nx")[0], ["comment", "-- gone"]);
  assert.deepEqual(kinds("# gone\nx")[0], ["comment", "# gone"]);
  assert.deepEqual(kinds("/* gone */x")[0], ["comment", "/* gone */"]);
  assert.equal(tokenize("a - b")[2]?.kind, "punctuation");
});

test("a doubled quote is one literal, not the end of it followed by a stray", () => {
  assert.deepEqual(kinds("'a''b' x"), [
    ["string", "'a''b'"],
    ["punctuation", " "],
    ["identifier", "x"],
  ]);
});

test("a backtick quotes an identifier, not a string", () => {
  assert.deepEqual(kinds("`select`"), [["identifier", "`select`"]]);
});

test("a literal that never closes runs to the end instead of failing", () => {
  const tokens = tokenize("SELECT 'oops");
  assert.equal(tokens[tokens.length - 1]?.kind, "string");
  assert.equal(tokens.map((token) => token.text).join(""), "SELECT 'oops");
});

test("the word at the caret is the one being typed, and null when it is not there", () => {
  assert.deepEqual(wordAt("SELECT crea", 11), { word: "crea", start: 7 });
  assert.deepEqual(wordAt("SELECT crea", 10), { word: "cre", start: 7 });
  assert.equal(wordAt("SELECT ", 7), null);
  assert.equal(wordAt("SELECT crea", 7), null, "the caret before the word is not in it");
});

test("a caret inside a literal or a comment is not typing a word", () => {
  assert.equal(insideLiteral("SELECT 'abc", 11), true);
  assert.equal(insideLiteral("SELECT 1 -- abc", 12), true);
  assert.equal(insideLiteral("SELECT abc", 11), false);
});

test("completion offers the keywords and the tables that the typed prefix allows", () => {
  const labels = completionAt("SEL", 3, SCHEMA).map((offer) => offer.label);
  assert.ok(labels.includes("select"));
  assert.ok(!labels.includes("insert"));
  assert.ok(completionAt("cust", 4, SCHEMA).some((offer) => offer.label === "customers"));
});

test("a column is offered qualified, so the popup says which table it belongs to", () => {
  const labels = completionAt("", 0, SCHEMA).map((offer) => offer.label);
  assert.ok(labels.includes("orders"));
  assert.ok(labels.includes("orders.customer"));
  assert.ok(labels.includes("active_orders"), "a view is a name the user can type too");
  assert.ok(labels.includes("select"), "and the keywords are still there");
});

test("a prefix typed after a table keyword narrows the tables, and only the tables", () => {
  assert.deepEqual(
    completionAt("SELECT * FROM ord", 18, SCHEMA).map((offer) => offer.label),
    ["orders", "active_orders"],
  );
});

test("after a dot the offer is that table's columns and nothing else", () => {
  const offers = completionAt("SELECT orders.", 14, SCHEMA);
  assert.deepEqual(offers.map((offer) => offer.label), ["orders.id", "orders.customer"]);
  assert.equal(offers[0]?.detail, "INTEGER");
  assert.equal(completionAt("SELECT nope.", 12, SCHEMA).length, 0);
});

test("a partial column after a dot filters", () => {
  assert.deepEqual(
    completionAt("SELECT orders.cus", 16, SCHEMA).map((offer) => offer.label),
    ["orders.customer"],
  );
});

test("completion says nothing inside a literal", () => {
  assert.deepEqual(completionAt("SELECT 'cus", 11, SCHEMA), []);
  assert.deepEqual(completionAt("-- cus", 6, SCHEMA), []);
});

test("no schema means keywords only, and no connection is not a crash", () => {
  assert.ok(completionAt("SEL", 3, null).some((offer) => offer.label === "select"));
  assert.deepEqual(completionAt("orders.", 7, null), []);
});

test("line and column count from one, as engines count them", () => {
  assert.deepEqual(lineColumnAt("abc", 0), { line: 1, column: 1 });
  assert.deepEqual(lineColumnAt("abc", 3), { line: 1, column: 4 });
  assert.deepEqual(lineColumnAt("a\nbc", 3), { line: 2, column: 2 });
  assert.deepEqual(lineColumnAt("a\nbc", 99), { line: 2, column: 3 });
});

test("line starts are where each line begins, so the gutter can number them", () => {
  assert.deepEqual(lineStarts("a\nb\nc"), [0, 2, 4]);
  assert.deepEqual(lineStarts(""), [0]);
});

test("a chosen completion replaces the word instead of piling onto it", () => {
  assert.equal(replaceRange("SELECT crea", 7, 11, "create"), "SELECT create");
  assert.equal(replaceRange("SELECT ", 7, 7, "count"), "SELECT count");
});

test("a word already typed in full is not offered back to the user", () => {
  assert.ok(
    !completionAt("SELECT", 6, SCHEMA).some((offer) => offer.label === "SELECT"),
    "the keyword the user just finished is not in its own popup",
  );
  assert.ok(
    !completionAt("select * from orders", 20, SCHEMA).some((offer) => offer.label === "orders"),
    "nor is the table name",
  );
  assert.deepEqual(
    completionAt("SELECT order", 12, SCHEMA).map((offer) => offer.label),
    ["orders", "orders.id", "orders.customer", "active_orders"],
    "the keyword the word already spells is dropped, and the table that extends it leads",
  );
});

test("after a table keyword the box opens, and only the tables and views of the connection are offered", () => {
  const from = "SELECT * FROM ";
  const lower = "select * from ";
  const joined = "SELECT * FROM orders LEFT JOIN ";
  const inserted = "INSERT INTO ";
  const updated = "UPDATE ";
  assert.equal(completionOpensAt(from, from.length, false), true);
  assert.equal(completionOpensAt(lower, lower.length, false), true);
  assert.equal(completionOpensAt(joined, joined.length, false), true);
  assert.equal(completionOpensAt(inserted, inserted.length, false), true);
  assert.equal(completionOpensAt(updated, updated.length, false), true);
  assert.deepEqual(
    completionAt(from, from.length, SCHEMA).map((offer) => offer.label),
    ["orders", "customers", "active_orders"],
    "a view is a name the user can type too, and keywords and columns stay out",
  );
});

test("a space that is not after a table keyword does not open the box", () => {
  const where = "SELECT * FROM users WHERE ";
  const set = "UPDATE users SET ";
  const plain = "select ";
  const literal = "SELECT 'from ";
  assert.equal(completionOpensAt(where, where.length, false), false);
  assert.equal(completionOpensAt(set, set.length, false), false);
  assert.equal(completionOpensAt(plain, plain.length, false), false);
  assert.equal(completionOpensAt(literal, literal.length, false), false, "a literal is not a table clause");
});

test("the box opens when a focused editor holds an empty buffer", () => {
  assert.equal(completionOpensAt("", 0, true), true);
  assert.equal(completionOpensAt("  \n", 3, true), true);
  assert.equal(completionOpensAt("", 0, false), false, "the focus is what opens it");
  assert.equal(
    completionOpensAt("select", 6, true),
    false,
    "a buffer with text keeps the word rule alone",
  );
});

test("the common statement starts lead the empty buffer, with tables and columns still offered", () => {
  const labels = completionAt("", 0, SCHEMA).map((offer) => offer.label);
  assert.deepEqual(labels.slice(0, 5), ["select", "insert", "update", "delete", "create"]);
  assert.ok(labels.includes("orders"), "the tables are still offered");
  assert.ok(labels.includes("orders.customer"), "and so are the columns, qualified");
});