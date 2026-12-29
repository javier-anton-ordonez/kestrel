import { test } from "node:test";
import assert from "node:assert/strict";
import { loadComponent, mountComponent, setInvoke } from "../testing/componentHarness.ts";
import type { MountedComponent } from "../testing/componentHarness.ts";
import type { ConnectionEntry, HistoryEntry, QueryNode } from "../types.ts";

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

const entry = { id: "sql", label: "SQL", icon: "code" };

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

function query(name: string, path: string, extension = "sql"): QueryNode {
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
  folder("reports", "SQL/reports"),
  folder("scripts", "Python/scripts"),
  query("top.sql", "SQL/top.sql"),
  query("report.py", "Python/report.py", "py"),
  query("daily.sql", "SQL/reports/daily.sql"),
  query("extra.py", "Python/reports/extra.py", "py"),
  query("nightly.py", "Python/scripts/nightly.py", "py"),
];

let saved: QueryNode[] = structuredClone(SAVED);

const HISTORY: HistoryEntry[] = [
  {
    id: "h2",
    connectionId: "conn-1",
    sql: "SELECT * FROM missing",
    ranAtMs: new Date(2026, 11, 4, 14, 6).getTime(),
    ok: false,
    runs: 1,
  },
  {
    id: "h1",
    connectionId: "conn-1",
    sql: "SELECT id,\n  name FROM people",
    ranAtMs: new Date(2026, 11, 4, 14, 5).getTime(),
    ok: true,
    runs: 1,
  },
  {
    id: "other",
    connectionId: "conn-2",
    sql: "SELECT 1",
    ranAtMs: new Date(2026, 11, 4, 12, 0).getTime(),
    ok: true,
    runs: 1,
  },
];

let historyEntries: HistoryEntry[] = [];
const runCalls: { sql: string; onlyLine: number | null }[] = [];
const pageCalls: { sql: string; line: number; offset: number }[] = [];

setInvoke(async (command, args) => {
  if (command === "list_queries") return structuredClone(saved);
  if (command === "read_query") {
    const path = args.path as string;
    return { path, content: "SELECT 1" };
  }
  if (command === "list_history") {
    const connectionId = args.connectionId as string;
    return structuredClone(historyEntries.filter((entry) => entry.connectionId === connectionId));
  }
  if (command === "run_query") {
    const sql = args.sql as string;
    runCalls.push({ sql, onlyLine: (args.onlyLine as number | null) ?? null });
    const ok = !sql.includes("missing");
    const matching = historyEntries.filter(
      (entry) => entry.connectionId === connection.id && entry.sql === sql,
    );
    if (matching.length > 0) {
      const [newest] = matching;
      const total = matching.reduce((sum, entry) => sum + entry.runs, 0);
      historyEntries = historyEntries.filter((entry) => !matching.includes(entry));
      historyEntries = [
        { ...newest, ranAtMs: Date.now(), ok, runs: total + 1 },
        ...historyEntries,
      ];
    } else {
      historyEntries = [
        { id: `run-${runCalls.length}`, connectionId: connection.id, sql, ranAtMs: Date.now(), ok, runs: 1 },
        ...historyEntries,
      ];
    }
    return ok
      ? {
          sets: [
            {
              columns: ["one"],
              rows: [[{ type: "text", value: "1" }]],
              affected_rows: 0,
              line: 1,
              column: 1,
              offset: 0,
              has_more: sql.includes("people"),
            },
          ],
          failure: null,
        }
      : { sets: [], failure: { message: "no such table: missing", line: 1, column: 8 } };
  }
  if (command === "run_query_page") {
    pageCalls.push({
      sql: args.sql as string,
      line: args.line as number,
      offset: args.offset as number,
    });
    return {
      sets: [
        {
          columns: ["one"],
          rows: [[{ type: "text", value: "page-2" }]],
          affected_rows: 0,
          line: args.line as number,
          column: 1,
          offset: args.offset as number,
          has_more: false,
        },
      ],
      failure: null,
    };
  }
  if (command === "delete_history_entry") {
    const entryId = args.entryId as string;
    historyEntries = historyEntries.filter((entry) => entry.id !== entryId);
    return null;
  }
  if (command === "create_query_node") {
    const parent = args.parent as string;
    const name = args.name as string;
    const path = parent === "" ? name : `${parent}/${name}`;
    const node = args.kind === "folder" ? folder(name, path) : query(name, path);
    saved.push(node);
    return node;
  }
  return null;
});

const Workspace = await loadComponent<WorkspaceProps>(
  new URL("./workspaces/QueryWorkspace.svelte", import.meta.url).href,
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

function rowNames(mounted: MountedComponent<WorkspaceProps>): string[] {
  return mounted
    .queryAll(".row-name")
    .map((row) => row.textContent ?? "")
    .sort();
}

test("the SQL explorer lists only .sql files and the folders that still hold one", async () => {
  const mounted = await renderWorkspace();
  assert.deepEqual(rowNames(mounted), ["reports", "top.sql"]);
  mounted.unmount();
});

test("New query in the SQL workspace asks for the name and shows the fixed .sql suffix", async () => {
  const mounted = await renderWorkspace();
  const button = mounted.query<HTMLButtonElement>('button[title="New query"]');
  assert.ok(button, "the SQL page offers New query");
  button.click();
  mounted.flush();
  const input = mounted.query<HTMLInputElement>(".draft-input");
  assert.ok(input, "the draft form opens");
  assert.equal(input.placeholder, "name");
  assert.equal(mounted.query(".draft-suffix")?.textContent, ".sql");
  mounted.unmount();
});

test("New folder lands in the SQL explorer as a visible row", async () => {
  saved = structuredClone(SAVED);
  const mounted = await renderWorkspace();
  const button = mounted.query<HTMLButtonElement>('button[title="New folder"]');
  assert.ok(button, "the SQL page offers New folder");
  button.click();
  mounted.flush();
  const input = mounted.query<HTMLInputElement>(".draft-input");
  assert.ok(input, "the draft form opens");
  input.value = "archive";
  input.dispatchEvent(new window.Event("input", { bubbles: true }));
  mounted.flush();
  const form = mounted.query<HTMLFormElement>("form.draft");
  assert.ok(form, "the draft form is rendered");
  form.dispatchEvent(new window.Event("submit", { bubbles: true, cancelable: true }));
  await settle(mounted);
  assert.deepEqual(rowNames(mounted), ["archive", "reports", "top.sql"]);
  mounted.unmount();
});

test("the history panel lists the active connection's runs with a date and a run button", async () => {
  historyEntries = structuredClone(HISTORY);
  const mounted = await renderWorkspace();

  const items = mounted.queryAll(".history-item");
  assert.equal(items.length, 2, "only the active connection's runs are listed");
  assert.ok(!mounted.text().includes("SELECT 1"), "another connection's run stays out");
  assert.match(mounted.text(), /SELECT id, name FROM people/, "the preview is one line");
  const when = mounted.query<HTMLElement>(".history-when");
  assert.ok(when, "each entry carries its date");
  assert.match(when.textContent ?? "", /\d{2}:\d{2}/);
  assert.ok(mounted.query(".history-failed"), "a run that failed is marked as such");

  const runButtons = mounted.queryAll<HTMLButtonElement>(".history-run");
  assert.equal(runButtons.length, 2, "each entry has its re-run button");
  assert.equal(runButtons[0].getAttribute("aria-label"), "Run again");
  mounted.unmount();
});

test("a history entry re-runs its own text through run_query and its failure shows like a normal run", async () => {
  historyEntries = structuredClone(HISTORY);
  runCalls.length = 0;
  const mounted = await renderWorkspace();

  const runButtons = mounted.queryAll<HTMLButtonElement>(".history-run");
  runButtons[0].click();
  await settle(mounted);

  assert.equal(runCalls.length, 1, "one click, one run");
  assert.equal(runCalls[0].sql, "SELECT * FROM missing");
  assert.equal(runCalls[0].onlyLine, null, "a re-run runs the whole stored text");
  const banner = mounted.query<HTMLElement>(".editor-error");
  assert.ok(banner, "the failure reaches the pane");
  assert.match(banner.textContent ?? "", /no such table: missing/);
  mounted.unmount();
});

test("a re-run's rows land in the same grid and the panel refreshes without a remount", async () => {
  historyEntries = structuredClone(HISTORY);
  runCalls.length = 0;
  const mounted = await renderWorkspace();
  assert.equal(mounted.queryAll(".history-item").length, 2);
  assert.equal(mounted.query(".results"), null, "nothing ran yet");

  mounted.queryAll<HTMLButtonElement>(".history-run")[1].click();
  await settle(mounted);

  assert.equal(runCalls[0].sql, "SELECT id,\n  name FROM people");
  assert.ok(mounted.query(".results__cells"), "the rows reach the grid a normal run uses");
  const items = mounted.queryAll(".history-item");
  assert.equal(items.length, 2, "the re-run collapses onto its own entry, not a new row");
  assert.match(items[0].textContent ?? "", /SELECT id, name FROM people/, "the survivor moved to the top");
  assert.equal(mounted.query<HTMLElement>(".history-runs")?.textContent, "×2", "its count went up");
  mounted.unmount();
});

test("the next arrow re-runs only its statement through run_query_page and shows the block", async () => {
  historyEntries = structuredClone(HISTORY);
  runCalls.length = 0;
  pageCalls.length = 0;
  const mounted = await renderWorkspace();

  mounted.queryAll<HTMLButtonElement>(".history-run")[1].click();
  await settle(mounted);
  assert.ok(mounted.query(".results__cells"), "the re-run's rows reach the grid");

  const next = mounted.query<HTMLButtonElement>('button[aria-label="Next page"]');
  assert.ok(next, "a statement with a block left over offers the next arrow");
  next.click();
  await settle(mounted);

  assert.equal(pageCalls.length, 1, "one click, one page fetch");
  assert.deepEqual(pageCalls[0], {
    sql: "SELECT id,\n  name FROM people",
    line: 1,
    offset: 1000,
  }, "the page fetch re-runs the statement the set came from, at the next block");
  assert.equal(runCalls.length, 1, "paging never goes through run_query");
  assert.match(mounted.text(), /page-2/, "the fetched block replaces the window on screen");
  assert.equal(
    mounted.query<HTMLElement>(".history-runs")?.textContent,
    "×2",
    "paging is navigation, not a new recorded run",
  );
  mounted.unmount();
});

test("a history entry leaves the panel when it is removed", async () => {
  historyEntries = structuredClone(HISTORY);
  const mounted = await renderWorkspace();
  assert.equal(mounted.queryAll(".history-item").length, 2);

  mounted.queryAll<HTMLButtonElement>(".history-remove")[0].click();
  await settle(mounted);

  assert.equal(mounted.queryAll(".history-item").length, 1, "the entry is gone");
  assert.ok(!mounted.text().includes("SELECT * FROM missing"), "and its text with it");
  mounted.unmount();
});

test("the panel shows a ×N badge only on entries executed more than once", async () => {
  historyEntries = [
    {
      id: "h3",
      connectionId: "conn-1",
      sql: "SELECT 3",
      ranAtMs: new Date(2026, 11, 4, 14, 7).getTime(),
      ok: true,
      runs: 4,
    },
    {
      id: "h1",
      connectionId: "conn-1",
      sql: "SELECT 1",
      ranAtMs: new Date(2026, 11, 4, 14, 5).getTime(),
      ok: true,
      runs: 1,
    },
  ];
  const mounted = await renderWorkspace();

  const badges = mounted.queryAll<HTMLElement>(".history-runs");
  assert.equal(badges.length, 1, "only the counted entry carries a badge");
  assert.equal(badges[0].textContent, "×4");
  assert.match(itemsText(mounted, 0), /×4/, "the badge sits in its row next to the date");
  assert.ok(!itemsText(mounted, 1).includes("×"), "a single execution shows no counter");
  mounted.unmount();
});

test("Run again bumps the count of a counted entry without duplicating its row", async () => {
  historyEntries = [
    {
      id: "h1",
      connectionId: "conn-1",
      sql: "SELECT 1",
      ranAtMs: new Date(2026, 11, 4, 14, 5).getTime(),
      ok: true,
      runs: 2,
    },
  ];
  runCalls.length = 0;
  const mounted = await renderWorkspace();
  assert.equal(mounted.query<HTMLElement>(".history-runs")?.textContent, "×2");

  mounted.queryAll<HTMLButtonElement>(".history-run")[0].click();
  await settle(mounted);

  assert.equal(runCalls.length, 1, "one click, one run");
  assert.equal(mounted.queryAll(".history-item").length, 1, "the counted entry is not duplicated");
  assert.equal(mounted.query<HTMLElement>(".history-runs")?.textContent, "×3");
  mounted.unmount();
});

test("removing a counted entry takes its whole row out", async () => {
  historyEntries = [
    {
      id: "h1",
      connectionId: "conn-1",
      sql: "SELECT 1",
      ranAtMs: new Date(2026, 11, 4, 14, 5).getTime(),
      ok: true,
      runs: 7,
    },
  ];
  const mounted = await renderWorkspace();
  assert.equal(mounted.queryAll(".history-item").length, 1);

  mounted.queryAll<HTMLButtonElement>(".history-remove")[0].click();
  await settle(mounted);

  assert.equal(mounted.queryAll(".history-item").length, 0, "the counted entry is gone");
  assert.ok(!mounted.text().includes("×7"));
  mounted.unmount();
});

test("a legacy history holding the same statement twice ends as one counted row", async () => {
  historyEntries = [
    {
      id: "a-new",
      connectionId: "conn-1",
      sql: "SELECT 1",
      ranAtMs: new Date(2026, 11, 4, 14, 7).getTime(),
      ok: true,
      runs: 1,
    },
    {
      id: "b",
      connectionId: "conn-1",
      sql: "SELECT 2",
      ranAtMs: new Date(2026, 11, 4, 14, 6).getTime(),
      ok: true,
      runs: 1,
    },
    {
      id: "a-old",
      connectionId: "conn-1",
      sql: "SELECT 1",
      ranAtMs: new Date(2026, 11, 4, 14, 5).getTime(),
      ok: false,
      runs: 1,
    },
  ];
  runCalls.length = 0;
  const mounted = await renderWorkspace();
  assert.equal(mounted.queryAll(".history-item").length, 3, "the legacy file really holds a duplicate");

  mounted.queryAll<HTMLButtonElement>(".history-run")[0].click();
  await settle(mounted);

  assert.equal(runCalls.length, 1, "one click, one run");
  const items = mounted.queryAll(".history-item");
  assert.equal(items.length, 2, "both copies of the statement collapsed into one row");
  assert.match(items[0].textContent ?? "", /SELECT 1/, "the survivor leads the list");
  assert.equal(
    mounted.query<HTMLElement>(".history-runs")?.textContent,
    "×3",
    "1 + 1 legacy runs plus this one",
  );
  assert.match(items[1].textContent ?? "", /SELECT 2/, "the other statement keeps its place");
  assert.equal(items[1].querySelector(".history-runs"), null, "and keeps its own count");
  mounted.unmount();
});

test("the SQL explorer shows only its own subtree, never the Python one nor legacy root files", async () => {
  saved = [
    folder("SQL"),
    folder("Python"),
    folder("reports", "SQL/reports"),
    query("top.sql", "SQL/top.sql"),
    query("daily.sql", "SQL/reports/daily.sql"),
    folder("scripts", "Python/scripts"),
    query("run.py", "Python/scripts/run.py", "py"),
    query("legacy.sql", "legacy.sql"),
  ];
  const mounted = await renderWorkspace();
  assert.deepEqual(rowNames(mounted), ["reports", "top.sql"]);
  mounted.unmount();
  saved = structuredClone(SAVED);
});

function itemsText(mounted: MountedComponent<WorkspaceProps>, index: number): string {
  return mounted.queryAll(".history-item")[index]?.textContent ?? "";
}

async function openTopQuery(mounted: MountedComponent<WorkspaceProps>): Promise<void> {
  const row = mounted
    .queryAll<HTMLButtonElement>(".row-label")
    .find((button) => (button.textContent ?? "").includes("top.sql"));
  assert.ok(row, "the saved query is listed");
  row.click();
  await settle(mounted);
}

async function runOpenQuery(mounted: MountedComponent<WorkspaceProps>): Promise<void> {
  const runButton = mounted.query<HTMLButtonElement>(
    'button[title="Run the whole script (Ctrl/⌘+Enter)"]',
  );
  assert.ok(runButton, "the open query offers Run");
  runButton.click();
  await settle(mounted);
}

test("the Insert indicator and the Export CSV/JSON buttons share one line", async () => {
  const mounted = await renderWorkspace();
  await openTopQuery(mounted);
  await runOpenQuery(mounted);

  const line = mounted.target.querySelector(".code-editor__hint");
  assert.ok(line, "the status line renders under the editor");
  const mode = line.querySelector(".code-editor__mode");
  assert.ok(mode, "the Insert indicator is on the line");
  assert.match(mode.textContent ?? "", /INSERT/, "the editor opens in insert mode");
  const csv = line.querySelector<HTMLButtonElement>(
    'button[title="Export this result set to CSV"]',
  );
  const json = line.querySelector<HTMLButtonElement>(
    'button[title="Export this result set to JSON"]',
  );
  assert.ok(csv, "Export CSV sits on the same line as the Insert indicator");
  assert.ok(json, "Export JSON sits on the same line too");
  assert.equal(csv.disabled, false, "the button works once a result set exists");
  assert.equal(
    mounted.target.querySelector(".results__bar .results__export"),
    null,
    "the results bar no longer carries an export group of its own",
  );
  mounted.unmount();
});

test("the ? control on the SQL status line reveals the shortcut help", async () => {
  const mounted = await renderWorkspace();
  await openTopQuery(mounted);

  const help = mounted.target.querySelector<HTMLButtonElement>(".code-editor__help");
  assert.ok(help, "the ? control sits on the status line");
  assert.equal(help.getAttribute("aria-expanded"), "false", "the help starts closed");
  help.click();
  mounted.flush();

  const panelId = help.getAttribute("aria-controls") ?? "";
  const panel = mounted.target.querySelector<HTMLElement>(`#${panelId}`);
  assert.ok(panel, "clicking ? reveals the help");
  const shown = panel.textContent ?? "";
  assert.match(shown, /Ctrl\/⌘\+Enter/);
  assert.match(shown, /runs the script/);
  assert.match(shown, /Ctrl\/⌘\+Shift\+Enter/);
  assert.match(shown, /runs the statement on this line/);
  assert.match(shown, /Escape/);
  assert.match(shown, /leaves insert mode/);
  mounted.unmount();
});

test("without a query open the export buttons stay in the results bar", async () => {
  historyEntries = structuredClone(HISTORY);
  const mounted = await renderWorkspace();
  assert.equal(
    mounted.target.querySelector(".code-editor__hint"),
    null,
    "no editor, no status line",
  );

  mounted.queryAll<HTMLButtonElement>(".history-run")[1].click();
  await settle(mounted);

  const bar = mounted.target.querySelector(".results__bar");
  assert.ok(bar, "the re-run renders the results bar");
  assert.ok(
    bar.querySelector('button[title="Export this result set to CSV"]'),
    "export stays reachable from the bar when no query is open",
  );
  assert.equal(mounted.target.querySelector(".code-editor__help"), null, "no editor, no ? control");
  mounted.unmount();
});
