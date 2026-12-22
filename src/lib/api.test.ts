import assert from "node:assert/strict";
import test from "node:test";

import {
  exportGrid,
  exportTable,
  importRows,
  previewImport,
  runPythonScript,
  stopPython,
} from "./api.ts";
import type { ConnectionEntry, ImportRequest } from "./types.ts";

/**
 * The runner mounts `db` from what this call carries, so the payload is the
 * contract of KES-18: a script plus the connection of the moment, never a
 * connection fixed in the file. The IPC is faked here — `invoke` resolves
 * `window.__TAURI_INTERNALS__` when it is called, not when it is imported.
 */
const calls: { command: string; args: Record<string, unknown> }[] = [];

Object.assign(globalThis, {
  window: {
    __TAURI_INTERNALS__: {
      invoke: async (command: string, args: Record<string, unknown>) => {
        calls.push({ command, args });
        return null;
      },
    },
  },
});

const CONNECTION: ConnectionEntry = {
  id: "conn-1",
  name: "shop",
  engine: "sqlite",
  host: "",
  port: null,
  username: null,
  password: null,
  passwordStored: false,
  database: null,
  path: "/tmp/shop.db",
};

test("a run sends the script and the connection it runs with", async () => {
  calls.length = 0;
  await runPythonScript('print(db.query("SELECT 1"))', CONNECTION);
  assert.deepEqual(calls, [
    {
      command: "run_python_script",
      args: { script: 'print(db.query("SELECT 1"))', connection: CONNECTION },
    },
  ]);
});

test("a run without a connection sends null, so the launcher mounts no db", async () => {
  calls.length = 0;
  await runPythonScript("print(1)", null);
  assert.deepEqual(calls, [{ command: "run_python_script", args: { script: "print(1)", connection: null } }]);
});

test("stop asks the runner to kill the script", async () => {
  calls.length = 0;
  await stopPython();
  assert.deepEqual(calls, [{ command: "stop_python", args: {} }]);
});

test("a grid export sends only the rows the webview holds, no connection", async () => {
  calls.length = 0;
  await exportGrid({
    format: "csv",
    context: "clientes",
    columns: ["id"],
    rows: [[{ type: "integer", value: "1" }]],
  });
  assert.deepEqual(calls, [
    {
      command: "export_grid",
      args: {
        request: {
          format: "csv",
          context: "clientes",
          columns: ["id"],
          rows: [[{ type: "integer", value: "1" }]],
        },
      },
    },
  ]);
});

test("a table export sends the connection, the table and its sort and filters", async () => {
  calls.length = 0;
  await exportTable(CONNECTION, {
    table: "clientes",
    format: "json",
    context: "clientes",
    sort: { column: "id", ascending: true },
    filters: [],
  });
  assert.deepEqual(calls, [
    {
      command: "export_table",
      args: {
        config: CONNECTION,
        request: {
          table: "clientes",
          format: "json",
          context: "clientes",
          sort: { column: "id", ascending: true },
          filters: [],
        },
      },
    },
  ]);
});

test("a preview sends the format and the text, and writes nothing", async () => {
  calls.length = 0;
  await previewImport("csv", "id,nombre\n1,ana\n");
  assert.deepEqual(calls, [
    { command: "preview_import", args: { format: "csv", content: "id,nombre\n1,ana\n" } },
  ]);
});

test("an import sends the table, the whole text and the explicit mapping", async () => {
  calls.length = 0;
  const request: ImportRequest = {
    table: "clientes",
    format: "json",
    content: '[{"id":1}]',
    mapping: [
      { source: "id", target: "id" },
      { source: "extra", target: null },
    ],
  };
  await importRows(CONNECTION, request);
  assert.deepEqual(calls, [{ command: "import_rows", args: { config: CONNECTION, request } }]);
});
