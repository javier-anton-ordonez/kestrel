import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

import {
  completionAt,
  tokenize,
  DB_MEMBERS,
  KEYSTREL_MEMBERS,
  CONTEXT_GLOBALS,
  pythonLanguageFor,
} from "./pythonLanguage.ts";
import type { SchemaTree } from "./types.ts";

const HELPER = readFileSync(new URL("../../src-tauri/src/python/kestrel.py", import.meta.url), "utf8");
const RUNNER = readFileSync(new URL("../../src-tauri/src/python.rs", import.meta.url), "utf8");

const SCHEMA: SchemaTree = {
  database: "shop",
  objects: [
    { name: "orders", kind: "table", columns: [], primaryKey: [], foreignKeys: [], indexes: [] },
    { name: "customers", kind: "table", columns: [], primaryKey: [], foreignKeys: [], indexes: [] },
  ],
};

type Kind = ReturnType<typeof tokenize>[number]["kind"];

function kinds(text: string): [Kind, string][] {
  return tokenize(text).map((token) => [token.kind, token.text]);
}

/** The offset just past the last character of `text`. */
const atEnd = (text: string) => text.length;

test("the tokens of a script concatenate back into the script", () => {
  const source = [
    "# a comment",
    'rows = db.query("SELECT * FROM orders WHERE total > 1.5e-3")',
    "for row in rows:",
    "    print(row['id'])",
  ].join("\n");
  assert.equal(tokenize(source).map((token) => token.text).join(""), source);
});

test("tokens are cut in order and never overlap", () => {
  const tokens = tokenize("def f(x):\n    return x + 1  # ok\n");
  let cursor = 0;
  for (const token of tokens) {
    assert.equal(token.start, cursor);
    cursor = token.start + token.text.length;
  }
});

test("keywords are matched case-sensitively, as Python matches them", () => {
  assert.deepEqual(kinds("If"), [["identifier", "If"]]);
  assert.deepEqual(kinds("if"), [["keyword", "if"]]);
});

test("a name is plain text, a builtin and a context global are coloured", () => {
  assert.deepEqual(kinds("myrows print db kestrel"), [
    ["identifier", "myrows"],
    ["punctuation", " "],
    ["builtin", "print"],
    ["punctuation", " "],
    ["builtin", "db"],
    ["punctuation", " "],
    ["builtin", "kestrel"],
  ]);
});

test("a comment runs to the end of its line", () => {
  assert.deepEqual(kinds("x = 1  # 1 + db.query"), [
    ["identifier", "x"],
    ["punctuation", " "],
    ["punctuation", "="],
    ["punctuation", " "],
    ["number", "1"],
    ["punctuation", "  "],
    ["comment", "# 1 + db.query"],
  ]);
});

test("a # inside a string is string, not a comment", () => {
  assert.deepEqual(kinds('s = "# not a comment"').at(-1), ["string", '"# not a comment"']);
});

test("an unclosed string ends at the newline instead of eating the file", () => {
  const tokens = tokenize('"open\nafter');
  assert.equal(tokens[0]?.text, '"open');
  assert.equal(tokens[1]?.text, "\n");
  assert.deepEqual(tokens[2], { kind: "identifier", text: "after", start: 6 });
});

test("an escaped quote does not close the string it sits in", () => {
  assert.equal(tokenize('s = "a\\"b"').at(-1)?.text, '"a\\"b"');
});

test("a triple-quoted string spans the lines it covers", () => {
  assert.deepEqual(kinds("'''one\ntwo'''"), [["string", "'''one\ntwo'''"]]);
});

test("a number keeps its decimal point, exponent and sign", () => {
  assert.deepEqual(kinds("1.5e-3").map(([, text]) => text), ["1.5e-3"]);
  assert.deepEqual(kinds("0x1f").map(([, text]) => text), ["0x1f"]);
});

test("nothing is offered inside a comment", () => {
  assert.deepEqual(completionAt("# db.", atEnd("# db."), SCHEMA), []);
});

test("after db. the handle's methods are offered", () => {
  const labels = completionAt("db.q", atEnd("db.q"), SCHEMA).map((offer) => offer.label);
  assert.deepEqual(labels, ["query"]);
});

test("on a Redis connection db. offers only what a Redis handle has", () => {
  const labels = pythonLanguageFor("redis")
    .completionAt("db.", atEnd("db."), SCHEMA)
    .map((offer) => offer.label);
  assert.deepEqual(labels, ["close", "query"], "a Redis handle has no execute");
});

test("on the SQL engines db. keeps query, execute and close", () => {
  for (const engine of ["sqlite", "mysql", "mariadb"] as const) {
    const labels = pythonLanguageFor(engine)
      .completionAt("db.", atEnd("db."), SCHEMA)
      .map((offer) => offer.label);
    assert.deepEqual(labels, ["close", "query", "execute"], `engine: ${engine}`);
  }
});

test("the redis handle's public methods are exactly what db. offers on redis", () => {
  const body = /class _Redis[\s\S]*?(?=\ndef redis\()/.exec(HELPER);
  assert.ok(body !== null, "kestrel.py must define class _Redis");
  const publicMethods = [...body[0].matchAll(/^\s+def (\w+)\(/gm)]
    .map((match) => match[1])
    .filter((name) => !name.startsWith("_"));
  assert.deepEqual([...publicMethods].sort(), ["close", "query"]);
});

test("after kestrel. the helper's API is offered, shortest first", () => {
  const labels = completionAt("kestrel.con", atEnd("kestrel.con"), SCHEMA).map((o) => o.label);
  assert.deepEqual(labels, ["connect", "config_path", "connections"]);
});

test("after an unknown receiver nothing is offered", () => {
  assert.deepEqual(completionAt("foo.", atEnd("foo."), SCHEMA), []);
});

test("the popup keeps only what matches what is typed, shortest first", () => {
  const labels = completionAt("p", atEnd("p"), SCHEMA).map((offer) => offer.label);
  assert.deepEqual(labels, ["pow", "pass", "print", "property"]);
});

test("a prefix that is the whole name stops offering that name", () => {
  const labels = completionAt("if", atEnd("if"), SCHEMA).map((offer) => offer.label);
  assert.ok(!labels.includes("if"));
});

test("tables are offered inside the string of a db.query being written", () => {
  const text = 'db.query("ord';
  const labels = completionAt(text, atEnd(text), SCHEMA).map((offer) => offer.label);
  assert.deepEqual(labels, ["orders"]);
});

test("the same string without db.query in front of it offers no table", () => {
  const text = 'name = "ord';
  assert.deepEqual(completionAt(text, atEnd(text), SCHEMA), []);
});

test("a schema that could not be read still completes everything else", () => {
  const text = 'db.query("ord';
  assert.deepEqual(completionAt(text, atEnd(text), null), []);
  assert.ok(completionAt("db.", atEnd("db."), null).length > 0);
});

function exportedHelperNames(): string[] {
  const block = /__all__\s*=\s*\[([^\]]*)\]/.exec(HELPER);
  assert.ok(block !== null, "kestrel.py must declare __all__");
  return [...block[1].matchAll(/"([^"]+)"/g)].map((match) => match[1]);
}

test("every name the helper exports is offered behind kestrel.", () => {
  const missing = exportedHelperNames().filter((name) => !(KEYSTREL_MEMBERS as readonly string[]).includes(name));
  assert.deepEqual(missing, [], `KEYSTREL_MEMBERS is missing ${missing.join(", ")}`);
});

test("every name offered behind kestrel. is one the helper exports", () => {
  const exported = exportedHelperNames();
  const extra = (KEYSTREL_MEMBERS as readonly string[]).filter((name) => !exported.includes(name));
  assert.deepEqual(extra, [], `kestrel.py does not export ${extra.join(", ")}`);
});

test("every method offered behind db. is a method the helper defines", () => {
  for (const name of DB_MEMBERS) {
    assert.ok(
      new RegExp(`\\bdef ${name}\\(`).test(HELPER),
      `kestrel.py defines no def ${name}(, but the popup offers db.${name}`,
    );
  }
});

test("the sqlite handle's public methods are exactly what db. offers", () => {
  const body = /class _Sqlite[\s\S]*?(?=\ndef sqlite\()/.exec(HELPER);
  assert.ok(body !== null, "kestrel.py must define class _Sqlite");
  const publicMethods = [...body[0].matchAll(/^\s+def (\w+)\(/gm)]
    .map((match) => match[1])
    .filter((name) => !name.startsWith("_"));
  assert.deepEqual([...publicMethods].sort(), [...DB_MEMBERS].sort());
});

test("the globals the launcher mounts are the ones the editor offers", () => {
  const launcher = /const LAUNCHER: &str = r#"([\s\S]*?)"#;/.exec(RUNNER);
  assert.ok(launcher !== null, "python.rs must define LAUNCHER");
  const mounted = new Set<string>();
  for (const [, key] of launcher[1].matchAll(/_globals\[\s*"(\w+)"\s*\]/g)) mounted.add(key);
  for (const [, key] of launcher[1].matchAll(/_globals\s*=\s*\{\s*"(\w+)"/g)) mounted.add(key);
  assert.deepEqual([...mounted].sort(), [...CONTEXT_GLOBALS].sort());
});
