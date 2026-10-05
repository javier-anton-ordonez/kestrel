import assert from "node:assert/strict";
import test from "node:test";

import { runPythonScript, stopPython } from "./api.ts";
import type { ConnectionEntry } from "./types.ts";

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
