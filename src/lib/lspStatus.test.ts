import { test } from "node:test";
import assert from "node:assert/strict";
import { lspStatusDetail, lspStatusText } from "./lspStatus.ts";

test("nothing reported yet is no line at all", () => {
  assert.equal(lspStatusText(null), null);
});

test("a running server is named on the line", () => {
  assert.equal(lspStatusText({ state: "running", server: "pylsp" }), "LSP: pylsp");
});

test("a running state with no name still says it is running", () => {
  assert.equal(lspStatusText({ state: "running" }), "LSP: running");
});

test("a server that has not started says so next to its name", () => {
  assert.equal(
    lspStatusText({ state: "stopped", server: "pyright-langserver" }),
    "LSP: pyright-langserver not started",
  );
});

test("a stopped state with no name drops the name", () => {
  assert.equal(lspStatusText({ state: "stopped" }), "LSP: not started");
});

test("a server that went away carries the reason", () => {
  assert.equal(
    lspStatusText({ state: "gone", server: "pylsp", reason: "child exited with code 1" }),
    "LSP: server gone — child exited with code 1",
  );
});

test("a gone state with no reason drops the reason", () => {
  assert.equal(lspStatusText({ state: "gone" }), "LSP: server gone");
});

test("nothing to start at all is its own line", () => {
  assert.equal(lspStatusText({ state: "noServer" }), "LSP: no language server found");
});

test("a stopped state carries the note the backend attached", () => {
  assert.equal(
    lspStatusText({ state: "stopped", server: "sqls", reason: "config dir missing" }),
    "LSP: sqls not started — config dir missing",
  );
});

test("a state with no server carries the note the backend attached", () => {
  assert.equal(
    lspStatusText({ state: "noServer", reason: "sqls is not on PATH" }),
    "LSP: no language server found — sqls is not on PATH",
  );
});

const REFUSED =
  'textDocument/completion was refused by the language server (code 0): failed parse table info, unknown node type *ast.FunctionLiteral, value "LIMIT(1000)" in "users, LIMIT(1000)"';

test("the painted line never carries the whole dump of a long reason", () => {
  assert.equal(
    lspStatusText({ state: "gone", server: "sqls", reason: REFUSED }),
    "LSP: server gone — textDocument/completion was refused by the…",
  );
});

test("the tooltip carries the whole line when the state carries a long note", () => {
  assert.equal(
    lspStatusDetail({ state: "gone", server: "sqls", reason: REFUSED }),
    `LSP: server gone — ${REFUSED}`,
  );
});

test("a line that is already complete as painted asks for no tooltip", () => {
  assert.equal(lspStatusDetail(null), null);
  assert.equal(lspStatusDetail({ state: "running", server: "sqls" }), null);
  assert.equal(lspStatusDetail({ state: "gone", server: "sqls" }), null);
  assert.equal(
    lspStatusDetail({ state: "stopped", server: "sqls", reason: "config dir missing" }),
    null,
    "a short note fits the budget, so a title would repeat the bar",
  );
});
