// KES-97: the SQL popup as a layer over a real LSP, with the LSP faked.
//
// The responses replayed here are the ones `sqls` sent during the KES-96 spike
// (docs/spike-kes-96-evidence/transcript.md): kinds 5/7, the detail strings,
// the empty list and the JSON-RPC error. No network and no process: what is
// checked is the seam from a wire response to the popup's offers —
// `serverCompletions` translates the payload, `popupOffers` decides who is
// speaking while the server is alive and who answers once it is not.
import { test } from "node:test";
import assert from "node:assert/strict";

import { popupOffers, serverCompletions } from "./lspCompletion.ts";
import { sqlLanguage } from "./sqlLanguage.ts";
import type { Completion } from "./editorLanguage.ts";
import type { SchemaTree } from "./types.ts";

/** One exchange of a fake `sqls`, shaped like the transcript's real one. */
const fakeLsp = {
  initialize: {
    jsonrpc: "2.0",
    id: 1,
    result: {
      capabilities: {
        textDocumentSync: 1,
        hoverProvider: true,
        completionProvider: { triggerCharacters: ["(", "."] },
        definitionProvider: true,
        documentFormattingProvider: true,
      },
    },
  },
  completion: {
    tables: {
      jsonrpc: "2.0",
      id: 2,
      result: [
        { label: "orders", kind: 7, detail: "table", sortText: "1orders" },
        { label: "users", kind: 7, detail: "table", sortText: "1users" },
      ],
    },
    selectList: {
      jsonrpc: "2.0",
      id: 3,
      result: [
        { label: "id", kind: 5, detail: 'column from "users"', sortText: "0id" },
        { label: "name", kind: 5, detail: 'column from "users"', sortText: "0name" },
        { label: "users", kind: 7, detail: "referenced table", sortText: "1users" },
      ],
    },
    empty: { jsonrpc: "2.0", id: 4, result: [] },
    refused: { jsonrpc: "2.0", id: 5, error: { code: -32603, message: "db is locked" } },
  },
};

const SCHEMA: SchemaTree = {
  database: "shop",
  objects: [
    {
      name: "users",
      kind: "table",
      columns: [{ name: "id", dataType: "INTEGER", nullable: false, binary: false }],
      primaryKey: ["id"],
      foreignKeys: [],
      indexes: [],
    },
    { name: "orders", kind: "table", columns: [], primaryKey: [], foreignKeys: [], indexes: [] },
  ],
};

const OWN: Completion[] = [{ label: "admins", kind: "table" }];

function floor(): Completion[] {
  return sqlLanguage.completionAt("SELECT * FROM ", 14, SCHEMA);
}

function resultOf(response: unknown): unknown {
  return (response as { result?: unknown }).result;
}

function offersOf(
  response: unknown,
  options: { alive?: boolean; own?: Completion[]; max?: number } = {},
): Completion[] {
  const { alive = true, own = OWN, max = 8 } = options;
  return popupOffers({ alive, server: serverCompletions(resultOf(response)), own }, floor(), max);
}

test("the fake session opens with the handshake sqls answered in the spike", () => {
  const { capabilities } = fakeLsp.initialize.result;
  assert.equal(capabilities.textDocumentSync, 1);
  assert.deepEqual(capabilities.completionProvider.triggerCharacters, ["(", "."]);
});

test("columns arrive as the popup's members and tables as its helpers", () => {
  assert.deepEqual(serverCompletions(fakeLsp.completion.tables.result), [
    { label: "orders", kind: "helper", detail: "table" },
    { label: "users", kind: "helper", detail: "table" },
  ]);
  assert.deepEqual(serverCompletions(fakeLsp.completion.selectList.result), [
    { label: "id", kind: "member", detail: 'column from "users"' },
    { label: "name", kind: "member", detail: 'column from "users"' },
    { label: "users", kind: "helper", detail: "referenced table" },
  ]);
});

test("while the LSP is alive its list is the whole popup, in its order", () => {
  const offers = offersOf(fakeLsp.completion.selectList);
  assert.deepEqual(
    offers.map((offer) => offer.label),
    ["id", "name", "users"],
    "the server decides what is offered and in which order",
  );
  assert.equal(
    offers.some((offer) => offer.label === "admins"),
    false,
    "Kestrel's own source does not speak while the server does",
  );
});

test("the cap is the popup's: the server's list is cut, never reordered", () => {
  const many = {
    result: Array.from({ length: 12 }, (_, index) => ({ label: `col${index}`, kind: 5 })),
  };
  const offers = offersOf(many, { max: 8 });
  assert.deepEqual(
    offers.map((offer) => offer.label),
    ["col0", "col1", "col2", "col3", "col4", "col5", "col6", "col7"],
  );
  assert.deepEqual(offersOf(many, { max: 0 }), []);
});

test("the moment the LSP is not alive its list is out and the language module answers", () => {
  const stale = serverCompletions(fakeLsp.completion.tables.result);
  const offers = popupOffers({ alive: false, server: stale, own: OWN }, floor(), 8);
  assert.equal(
    offers.some((offer) => offer.label === "orders" && offer.kind === "helper"),
    false,
    "a stale server list is never painted once the status is not running",
  );
  assert.deepEqual(
    offers.map((offer) => offer.label),
    ["admins", "users", "orders"],
  );
});

test("an alive LSP that answers nothing leaves the language module in charge", () => {
  const offers = offersOf(fakeLsp.completion.empty);
  assert.deepEqual(
    offers.map((offer) => offer.label),
    ["admins", "users", "orders"],
    "sqls with its own database connection down answers an empty list, not an error",
  );
});

test("a JSON-RPC error carries no result and lands on the same fallback", () => {
  const response = fakeLsp.completion.refused;
  assert.equal(resultOf(response), undefined);
  assert.deepEqual(serverCompletions(resultOf(response)), []);
  const offers = offersOf(response);
  assert.deepEqual(
    offers.map((offer) => offer.label),
    ["admins", "users", "orders"],
  );
});
