import { test } from "node:test";
import assert from "node:assert/strict";
import { loadComponent, mountComponent, setInvoke } from "../testing/componentHarness.ts";
import type { MountedComponent } from "../testing/componentHarness.ts";
import type { ConnectionEntry, QueryNode } from "../types.ts";

const connection: ConnectionEntry = {
  id: "conn-1",
  name: "local",
  engine: "sqlite",
  host: "",
  port: null,
  username: null,
  password: null,
  passwordStored: false,
  database: null,
  path: "/tmp/kestrel-test.db",
};

const entry = { id: "python", label: "Python", icon: "code" };

type WorkspaceProps = {
  connection: ConnectionEntry;
  entry: { id: string; label: string; icon: string };
};

function folder(name: string, path = name): QueryNode {
  return {
    name,
    path,
    kind: "folder",
    extension: null,
    sizeBytes: null,
    modifiedMs: 100,
  };
}

function query(name: string, path: string, extension: string): QueryNode {
  return {
    name,
    path,
    kind: "query",
    extension,
    sizeBytes: 12,
    modifiedMs: 200,
  };
}

const SAVED: QueryNode[] = [
  folder("SQL"),
  folder("Python"),
  folder("reports", "Python/reports"),
  query("report.py", "Python/report.py", "py"),
  query("extra.py", "Python/reports/extra.py", "py"),
  query("top.sql", "SQL/top.sql", "sql"),
];

setInvoke(async (command, args) => {
  if (command === "list_queries") return structuredClone(SAVED);
  if (command === "read_query") {
    const path = args.path as string;
    return { path, content: "print(1)" };
  }
  return null;
});

const Workspace = await loadComponent<WorkspaceProps>(
  new URL("./workspaces/PythonWorkspace.svelte", import.meta.url).href,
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

async function openTopScript(mounted: MountedComponent<WorkspaceProps>): Promise<void> {
  const row = mounted
    .queryAll<HTMLButtonElement>(".row-label")
    .find((button) => (button.textContent ?? "").includes("report.py"));
  assert.ok(row, "the saved script is listed");
  row.click();
  await settle(mounted);
}

test("the ? control on the Python status line reveals the Python shortcuts", async () => {
  const mounted = await renderWorkspace();
  await openTopScript(mounted);

  const help = mounted.target.querySelector<HTMLButtonElement>(".code-editor__help");
  assert.ok(help, "the ? control sits on the Python status line");
  assert.equal(help.getAttribute("aria-expanded"), "false", "the help starts closed");
  help.click();
  mounted.flush();

  const panelId = help.getAttribute("aria-controls") ?? "";
  const panel = mounted.target.querySelector<HTMLElement>(`#${panelId}`);
  assert.ok(panel, "clicking ? reveals the help");
  const shown = panel.textContent ?? "";
  assert.match(shown, /Ctrl\/⌘\+Enter/, "the run shortcut reaches the panel");
  assert.match(shown, /runs the script/);
  assert.match(shown, /Ctrl\/⌘\+S/, "the save shortcut reaches the panel");
  assert.match(shown, /saves it/);
  assert.match(shown, /Tab/, "the Tab rule reaches the panel");
  assert.doesNotMatch(
    shown,
    /Ctrl\/⌘\+Shift\+Enter/,
    "the SQL-only shortcut is not promised to the Python editor",
  );
  mounted.unmount();
});
