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
    ["orders.customer", "orders.id", "orders", "active_orders"],
    "the keyword the word already spells is dropped, and the selection list leads with its columns",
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

test("a space outside a table clause and outside a select list does not open the box", () => {
  const where = "SELECT * FROM users WHERE ";
  const set = "UPDATE users SET ";
  const literal = "SELECT 'from ";
  assert.equal(completionOpensAt(where, where.length, false), false);
  assert.equal(completionOpensAt(set, set.length, false), false);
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

const SELECT_SCHEMA: SchemaTree = {
  database: "app",
  objects: [
    {
      name: "users",
      kind: "table",
      columns: [
        { name: "id", dataType: "INTEGER", nullable: false, binary: false },
        { name: "email", dataType: "TEXT", nullable: false, binary: false },
        { name: "age", dataType: "INTEGER", nullable: true, binary: false },
      ],
      primaryKey: ["id"],
      foreignKeys: [],
      indexes: [],
    },
    {
      name: "orders",
      kind: "table",
      columns: [
        { name: "total", dataType: "NUMERIC", nullable: true, binary: false },
        { name: "placed", dataType: "TEXT", nullable: true, binary: false },
      ],
      primaryKey: [],
      foreignKeys: [],
      indexes: [],
    },
    {
      name: "audit_log",
      kind: "table",
      columns: [{ name: "created", dataType: "TEXT", nullable: false, binary: false }],
      primaryKey: [],
      foreignKeys: [],
      indexes: [],
    },
  ],
};

test("the box opens in the selection list of a SELECT, including right after `select ` with its space", () => {
  const afterSelect = "select ";
  assert.equal(completionOpensAt(afterSelect, 7, false), true);
  const starred = "select * ";
  assert.equal(completionOpensAt(starred, 9, false), true);
  const beforeFrom = "select * from users";
  assert.equal(completionOpensAt(beforeFrom, 9, false), true, "the caret before FROM is still the list");
  const typed = "select cus";
  assert.equal(completionOpensAt(typed, 10, false), true);
  const pastTable = "select * from users ";
  assert.equal(
    completionOpensAt(pastTable, pastTable.length, false),
    false,
    "past the table the list is over",
  );
  const where = "select * from users where ";
  assert.equal(completionOpensAt(where, where.length, false), false);
});

test("in the selection list the columns of the statement's tables lead, alphabetical and qualified", () => {
  const labels = completionAt("select * from users", 9, SELECT_SCHEMA).map((offer) => offer.label);
  assert.deepEqual(labels.slice(0, 3), ["users.age", "users.email", "users.id"]);
  assert.ok(labels.includes("select"), "the keywords still follow");
  assert.ok(labels.includes("users"), "and so do the tables");
  assert.ok(labels.indexOf("users.age") < labels.indexOf("select"));
});

test("the tables come from the whole statement, a FROM after the cursor and one before it alike", () => {
  const afterCursor = completionAt("select * from users", 9, SELECT_SCHEMA).map(
    (offer) => offer.label,
  );
  assert.deepEqual(
    afterCursor.slice(0, 3),
    ["users.age", "users.email", "users.id"],
    "the text before the cursor names no table, the statement does",
  );

  const text = "select (select 1 from orders) from users";
  const labels = completionAt(text, 30, SELECT_SCHEMA).map((offer) => offer.label);
  assert.deepEqual(
    labels.slice(0, 5),
    ["users.age", "users.email", "users.id", "orders.placed", "orders.total"],
    "a FROM before the cursor names its table too",
  );
});

test("with no table named yet every column of the schema leads, alphabetical and qualified", () => {
  const labels = completionAt("select ", 7, SELECT_SCHEMA).map((offer) => offer.label);
  assert.deepEqual(labels.slice(0, 6), [
    "users.age",
    "audit_log.created",
    "users.email",
    "users.id",
    "orders.placed",
    "orders.total",
  ]);
});

test("while the statement names tables another table's columns stay out", () => {
  const labels = completionAt("select * from users", 9, SELECT_SCHEMA).map((offer) => offer.label);
  assert.ok(!labels.includes("orders.total"));
  assert.ok(!labels.includes("audit_log.created"));
  assert.ok(labels.includes("orders"), "the table itself is still offered behind the columns");
});

test("the keywords follow the columns, so typing f still brings up from", () => {
  const empty = completionAt("select * from users", 9, SELECT_SCHEMA).map((offer) => offer.label);
  assert.ok(empty.indexOf("users.age") < empty.indexOf("select"));
  assert.ok(empty.indexOf("users.age") < empty.indexOf("users"));
  const typed = completionAt("select f from users", 8, SELECT_SCHEMA).map((offer) => offer.label);
  assert.equal(typed[0], "from");
});

test("a comma list reads past each table's bare alias, so the table after it is named too", () => {
  const labels = completionAt("select * from users u, orders o", 9, SELECT_SCHEMA).map(
    (offer) => offer.label,
  );
  assert.deepEqual(labels.slice(0, 5), [
    "users.age",
    "users.email",
    "users.id",
    "orders.placed",
    "orders.total",
  ]);
});

test("a comma list reads past an `as` alias too", () => {
  const labels = completionAt("select * from users as u, orders as o", 9, SELECT_SCHEMA).map(
    (offer) => offer.label,
  );
  assert.deepEqual(labels.slice(0, 5), [
    "users.age",
    "users.email",
    "users.id",
    "orders.placed",
    "orders.total",
  ]);
});

test("a table after an aliased one is still named by the comma list", () => {
  const labels = completionAt("select * from users, orders o, audit_log", 9, SELECT_SCHEMA).map(
    (offer) => offer.label,
  );
  assert.deepEqual(labels.slice(0, 6), [
    "users.age",
    "audit_log.created",
    "users.email",
    "users.id",
    "orders.placed",
    "orders.total",
  ]);
  assert.ok(labels.indexOf("audit_log.created") < labels.indexOf("select"));
});

const TIE_SCHEMA: SchemaTree = {
  database: "shop",
  objects: [
    {
      name: "b_t",
      kind: "table",
      columns: [{ name: "id", dataType: "INTEGER", nullable: false, binary: false }],
      primaryKey: ["id"],
      foreignKeys: [],
      indexes: [],
    },
    {
      name: "a_t",
      kind: "table",
      columns: [{ name: "id", dataType: "INTEGER", nullable: false, binary: false }],
      primaryKey: ["id"],
      foreignKeys: [],
      indexes: [],
    },
  ],
};

test("two tables' same-named columns are told apart by their qualified label", () => {
  const labels = completionAt("select * from a_t, b_t", 9, TIE_SCHEMA).map((offer) => offer.label);
  assert.deepEqual(labels.slice(0, 2), ["a_t.id", "b_t.id"]);
});

test("a `;` inside a literal does not end the statement, so the selection list opens after it", () => {
  const text = "select 'a;b', ";
  assert.equal(completionOpensAt(text, 14, false), true);
  const labels = completionAt(text, 14, SELECT_SCHEMA).map((offer) => offer.label);
  assert.deepEqual(labels.slice(0, 6), [
    "users.age",
    "audit_log.created",
    "users.email",
    "users.id",
    "orders.placed",
    "orders.total",
  ]);
});

test("a later statement does not feed the selection list of the one holding the caret", () => {
  const labels = completionAt("select ; select b from orders", 7, SELECT_SCHEMA).map(
    (offer) => offer.label,
  );
  assert.deepEqual(labels.slice(0, 6), [
    "users.age",
    "audit_log.created",
    "users.email",
    "users.id",
    "orders.placed",
    "orders.total",
  ]);
});

test("a real `;` ends the statement, and the next SELECT's list uses its own tables", () => {
  const text = "select ; select b from orders";
  assert.equal(completionOpensAt(text, 16, false), true);
  const labels = completionAt(text, 16, SELECT_SCHEMA).map((offer) => offer.label);
  assert.deepEqual(labels.slice(0, 2), ["orders.placed", "orders.total"]);
});

test("a previous real `;` starts a new statement, so its tables do not feed the current one", () => {
  const text = "select * from users; select ";
  assert.equal(completionOpensAt(text, text.length, false), true);
  assert.deepEqual(completionAt(text, text.length, SELECT_SCHEMA).map((o) => o.label).slice(0, 4), [
    "users.age", "audit_log.created", "users.email", "users.id",
  ]);
});

test("a `;` inside a literal after the caret does not cut the statement short", () => {
  const text = "select 'x;y' from orders";
  assert.equal(completionOpensAt(text, 7, false), true);
  assert.deepEqual(completionAt(text, 7, SELECT_SCHEMA).map((o) => o.label).slice(0, 2), [
    "orders.placed", "orders.total",
  ]);
});
