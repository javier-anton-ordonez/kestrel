import { test } from "node:test";
import assert from "node:assert/strict";
import { loadComponent, mountComponent, setInvoke } from "../testing/componentHarness.ts";
import type { MountedComponent } from "../testing/componentHarness.ts";
import type { ConnectionEntry, GridExportRequest } from "../types.ts";

const connection: ConnectionEntry = {
  id: "conn-redis",
  name: "cache",
  engine: "redis",
  host: "127.0.0.1",
  port: 6379,
  username: null,
  password: null,
  passwordStored: false,
  database: null,
  path: null,
};

const entry = { id: "redis", label: "Redis", icon: "database" };

type WorkspaceProps = {
  connection: ConnectionEntry;
  entry: { id: string; label: string; icon: string };
};

const exports: GridExportRequest[] = [];

setInvoke(async (command, args) => {
  if (command === "scan_keys") return { keys: [], nextCursor: null, done: true };
  if (command === "run_query") {
    return {
      sets: [
        {
          columns: ["value"],
          rows: [[{ type: "text", value: "42" }]],
          affected_rows: 0,
          line: 1,
          column: 1,
          offset: 0,
          has_more: false,
        },
      ],
      failure: null,
    };
  }
  if (command === "export_grid") {
    exports.push(args.request as GridExportRequest);
    return { path: "/tmp/kestrel-export.csv", rowCount: 1 };
  }
  return null;
});

const Workspace = await loadComponent<WorkspaceProps>(
  new URL("./workspaces/RedisWorkspace.svelte", import.meta.url).href,
);

async function settle(mounted: { flush(): void }): Promise<void> {
  for (let i = 0; i < 6; i += 1) await new Promise((resolve) => setTimeout(resolve, 0));
  mounted.flush();
  await Promise.resolve();
  mounted.flush();
}

async function renderWorkspace(): Promise<MountedComponent<WorkspaceProps>> {
  const mounted = mountComponent(Workspace, { connection, entry });
  await settle(mounted);
  return mounted;
}

async function runCommand(mounted: MountedComponent<WorkspaceProps>, line: string): Promise<void> {
  const input = mounted.query<HTMLInputElement>(".cli-input");
  assert.ok(input, "the CLI console offers its input");
  input.value = line;
  input.dispatchEvent(new window.Event("input", { bubbles: true }));
  const send = mounted.query<HTMLButtonElement>(".cli-foot .btn-primary");
  assert.ok(send, "the CLI offers a run button");
  send.click();
  await settle(mounted);
}

test("a CLI answer parks its export buttons on the results bar, one per format", async () => {
  const mounted = await renderWorkspace();
  await runCommand(mounted, "GET user:1");

  const bar = mounted.target.querySelector(".results__bar");
  assert.ok(bar, "the answer renders a results bar");
  const csv = bar.querySelector<HTMLButtonElement>('button[title="Export this result set to CSV"]');
  const json = bar.querySelector<HTMLButtonElement>('button[title="Export this result set to JSON"]');
  assert.ok(csv, "Export CSV sits on the bar");
  assert.ok(json, "Export JSON sits on the bar too");
  assert.equal(csv.disabled, false, "the answer holds a column, so exporting is offered");
  assert.ok(
    mounted.target.querySelector(".code-editor__hint") === null,
    "the Redis workspace has no editor status line to park them on",
  );
  mounted.unmount();
});

test("Export CSV from a CLI answer writes it under the command that produced it", async () => {
  const mounted = await renderWorkspace();
  await runCommand(mounted, "HGETALL session:9");

  exports.length = 0;
  const csv = mounted.query<HTMLButtonElement>(
    '.results__bar button[title="Export this result set to CSV"]',
  );
  assert.ok(csv, "the export control is there");
  csv.click();
  await settle(mounted);

  assert.equal(exports.length, 1, "one click, one export");
  assert.deepEqual(
    { format: exports[0].format, context: exports[0].context },
    { format: "csv", context: "HGETALL session:9" },
    "the file is named after the command the rows came from",
  );
  assert.deepEqual(exports[0].columns, ["value"], "the columns reach the writer");
  assert.equal(exports[0].rows.length, 1, "the rows reach the writer");
  mounted.unmount();
});
