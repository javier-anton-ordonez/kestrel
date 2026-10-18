import { test } from "node:test";
import assert from "node:assert/strict";
import { lspStatusText } from "./lspStatus.ts";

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
