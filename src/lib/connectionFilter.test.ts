// Tests for the home search filtering of saved connections: exact substring
// matching plus fuzzy subsequence matching and most-recent-first ordering
// driven by the recents list.
import { test } from "node:test";
import assert from "node:assert/strict";
import { filterConnections } from "./connectionFilter.ts";
import type { ConnectionEntry } from "./types.ts";

function conn(overrides: Partial<ConnectionEntry> = {}): ConnectionEntry {
  return {
    id: "c1",
    name: "shop",
    engine: "sqlite",
    host: "",
    port: null,
    username: null,
    password: null,
    passwordStored: false,
    database: null,
    path: null,
    ...overrides,
  };
}

test("an empty query returns the whole list, same reference", () => {
  const connections = [conn({ id: "a", name: "Alice" }), conn({ id: "b", name: "Bob" })];
  assert.equal(filterConnections(connections, ""), connections);
});

test("a whitespace-only query returns the whole list, same reference", () => {
  const connections = [conn({ id: "a" })];
  assert.equal(filterConnections(connections, " \t "), connections);
});

test("matches the name case-insensitively, anywhere in the string", () => {
  const connections = [
    conn({ id: "a", name: "Production MySQL", engine: "mysql" }),
    conn({ id: "b", name: "Dev SQLite", engine: "sqlite" }),
  ];
  assert.deepEqual(filterConnections(connections, "mysql"), [connections[0]]);
  assert.deepEqual(filterConnections(connections, "SQLITE"), [connections[1]]);
  assert.deepEqual(filterConnections(connections, "uct"), [connections[0]]);
});

test("matches the engine case-insensitively", () => {
  const connections = [
    conn({ id: "a", engine: "mysql" }),
    conn({ id: "b", engine: "mariadb" }),
    conn({ id: "c", engine: "redis" }),
  ];
  assert.deepEqual(filterConnections(connections, "Maria"), [connections[1]]);
  assert.deepEqual(filterConnections(connections, "MYsql"), [connections[0]]);
  assert.deepEqual(filterConnections(connections, "SQL"), [connections[0]]);
});

test("matches the host case-insensitively, anywhere in the string", () => {
  const connections = [
    conn({ id: "a", host: "localhost" }),
    conn({ id: "b", host: "db.internal.example.com" }),
    conn({ id: "c", host: "10.0.0.5" }),
  ];
  assert.deepEqual(filterConnections(connections, "LOCAL"), [connections[0]]);
  assert.deepEqual(filterConnections(connections, ".example"), [connections[1]]);
  assert.deepEqual(filterConnections(connections, "10.0"), [connections[2]]);
});

test("one query can match the name of one connection and the host of another", () => {
  const connections = [
    conn({ id: "a", name: "prod", host: "localhost" }),
    conn({ id: "b", name: "web", host: "prod-host" }),
    conn({ id: "c", name: "backup", host: "other" }),
  ];
  assert.deepEqual(filterConnections(connections, "prod"), [connections[0], connections[1]]);
});

test("surrounding whitespace in the query is ignored", () => {
  const connections = [conn({ id: "a", name: "shop" }), conn({ id: "b", name: "warehouse" })];
  assert.deepEqual(filterConnections(connections, "  shop "), [connections[0]]);
});

test("a query matching nothing yields an empty list", () => {
  const connections = [conn({ id: "a", name: "shop", engine: "sqlite", host: "local" })];
  assert.deepEqual(filterConnections(connections, "postgres"), []);
});

test("the surviving connections keep their original order", () => {
  const connections = [
    conn({ id: "a", name: "postgres-master" }),
    conn({ id: "b", name: "mysql-slave" }),
    conn({ id: "c", name: "redis-cache" }),
  ];
  assert.deepEqual(filterConnections(connections, "e"), connections);
});

test("filtering never mutates the input list", () => {
  const connections = [conn({ id: "a", name: "shop" }), conn({ id: "b", name: "warehouse" })];
  const snapshot = [...connections];
  const result = filterConnections(connections, "shop");
  assert.deepEqual(connections, snapshot);
  assert.equal(result.length, 1);
  assert.equal(result[0], connections[0], "the surviving element is the same object");
});

test("a connection with a blank host still matches by name and engine", () => {
  const connections = [conn({ id: "a", name: "sales", engine: "mysql", host: "" })];
  assert.deepEqual(filterConnections(connections, "sales"), connections);
  assert.deepEqual(filterConnections(connections, "SQL"), connections);
});

test("a connection with a blank name still matches by host", () => {
  const connections = [conn({ id: "a", name: "", host: "vm-42.example.org" })];
  assert.deepEqual(filterConnections(connections, "vm-42"), connections);
});

test("fuzzy: a subsequence query finds a longer name — 'bnc' finds 'bench dev'", () => {
  const connections = [
    conn({ id: "a", name: "bench dev" }),
    conn({ id: "b", name: "warehouse" }),
  ];
  assert.deepEqual(filterConnections(connections, "bnc"), [connections[0]]);
});

test("fuzzy matching ignores case in both directions, mixed included", () => {
  const connections = [
    conn({ id: "a", name: "bench dev" }),
    conn({ id: "b", name: "ANALYTICS QA" }),
  ];
  assert.deepEqual(filterConnections(connections, "BnC"), [connections[0]]);
  assert.deepEqual(filterConnections(connections, "anq"), [connections[1]]);
});

test("fuzzy matching does not fire when the letters are out of order", () => {
  const connections = [
    conn({ id: "a", name: "bench dev", engine: "sqlite", host: "" }),
    conn({ id: "b", name: "other", engine: "sqlite", host: "" }),
  ];
  assert.deepEqual(filterConnections(connections, "hcn"), []);
});

test("fuzzy matching works on the host field too", () => {
  const connections = [
    conn({ id: "a", name: "cache", host: "db.internal.example.com" }),
    conn({ id: "b", name: "cache", host: "10.0.0.5" }),
  ];
  assert.deepEqual(filterConnections(connections, "dbnx"), [connections[0]]);
});

test("results are ordered most-recent-first using the recents list", () => {
  const connections = [
    conn({ id: "a", name: "bench alpha" }),
    conn({ id: "b", name: "bench beta" }),
    conn({ id: "c", name: "bench gamma" }),
  ];
  const recents = [connections[2], connections[0]];
  assert.deepEqual(filterConnections(connections, "bench", recents), [
    connections[2],
    connections[0],
    connections[1],
  ]);
});

test("connections absent from recents keep their habitual order after the recent ones", () => {
  const connections = [
    conn({ id: "a", name: "bench alpha" }),
    conn({ id: "b", name: "bench beta" }),
    conn({ id: "c", name: "bench gamma" }),
    conn({ id: "d", name: "bench delta" }),
  ];
  const recents = [connections[3], connections[1]];
  assert.deepEqual(filterConnections(connections, "bench", recents), [
    connections[3],
    connections[1],
    connections[0],
    connections[2],
  ]);
});

test("an empty query returns the whole list in its habitual order even when recents exist", () => {
  const connections = [conn({ id: "a", name: "Alice" }), conn({ id: "b", name: "Bob" })];
  const recents = [connections[1], connections[0]];
  assert.equal(filterConnections(connections, "", recents), connections);
  assert.equal(filterConnections(connections, "   ", recents), connections);
});

test("recency ordering never mutates the input list or its elements", () => {
  const connections = [conn({ id: "a", name: "bench alpha" }), conn({ id: "b", name: "bench beta" })];
  const recents = [connections[1]];
  const snapshot = [...connections];
  filterConnections(connections, "bench", recents);
  assert.deepEqual(connections, snapshot);
});

test("a recent connection that does not match the query stays hidden", () => {
  const connections = [
    conn({ id: "a", name: "bench alpha" }),
    conn({ id: "b", name: "warehouse" }),
  ];
  const recents = [connections[1], connections[0]];
  assert.deepEqual(filterConnections(connections, "bnc", recents), [connections[0]]);
});
