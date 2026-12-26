import assert from "node:assert/strict";
import { test } from "node:test";
import { LINE_ICONS } from "./icons.ts";
import {
  allFolders,
  buildTree,
  canMoveInto,
  childPath,
  expandTo,
  filterByExtension,
  filterBySubtree,
  isSameFolder,
  moveTargets,
  nameError,
  normalizeQueryName,
  queryBaseName,
  rowIconFor,
  subtreeFor,
  toggleExpanded,
  visibleRows,
  type QueryNode,
} from "./queryTree.ts";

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

const FLAT: QueryNode[] = [
  folder("reports"),
  query("daily.sql", "reports/daily.sql"),
  query("nightly.py", "reports/nightly.py", "py"),
  folder("archive"),
  query("old.sql", "archive/old.sql"),
  query("top.sql", "top.sql"),
];

test("a flat list nests under its folders with a depth per level", () => {
  const roots = buildTree(FLAT, new Set());
  assert.deepEqual(
    roots.map((node) => node.path),
    ["archive", "reports", "top.sql"],
    "folders before queries, alphabetical",
  );
  const reports = roots.find((node) => node.path === "reports")!;
  assert.equal(reports.depth, 0);
  assert.deepEqual(
    reports.children.map((node) => node.path),
    ["reports/daily.sql", "reports/nightly.py"],
  );
  assert.equal(reports.children[0].depth, 1);
});

test("a folder with nothing in it still shows, with no children", () => {
  const roots = buildTree([folder("empty")], new Set());
  assert.equal(roots.length, 1);
  assert.deepEqual(roots[0].children, []);
  assert.equal(visibleRows(roots)[0].hasChildren, false);
});

test("a query whose folder is missing from the list is kept, not dropped", () => {
  const roots = buildTree([query("orphan.sql", "gone/orphan.sql")], new Set());
  assert.equal(roots.length, 1, "it surfaces at the root instead of vanishing");
  assert.equal(roots[0].path, "gone/orphan.sql");
  assert.equal(roots[0].depth, 0);
});

test("only the folders that are open contribute their rows", () => {
  const closed = buildTree(FLAT, new Set());
  assert.deepEqual(
    visibleRows(closed).map((row) => row.path),
    ["archive", "reports", "top.sql"],
    "a closed folder shows itself and nothing inside",
  );

  const open = buildTree(FLAT, new Set(["reports"]));
  assert.deepEqual(
    visibleRows(open).map((row) => row.path),
    ["archive", "reports", "reports/daily.sql", "reports/nightly.py", "top.sql"],
  );
  assert.equal(open.find((node) => node.path === "reports")!.expanded, true);
});

test("a row carries what the panel draws without walking the tree", () => {
  const rows = visibleRows(buildTree(FLAT, new Set(["reports"])));
  const daily = rows.find((row) => row.path === "reports/daily.sql")!;
  assert.equal(daily.name, "daily.sql");
  assert.equal(daily.kind, "query");
  assert.equal(daily.extension, "sql");
  assert.equal(daily.sizeBytes, 12);
  assert.equal(daily.depth, 1);
  assert.equal(daily.hasChildren, false);
});

test("expanding is a set, and toggling it twice closes it again", () => {
  const once = toggleExpanded(new Set(), "reports");
  assert.ok(once.has("reports"));
  const twice = toggleExpanded(once, "reports");
  assert.equal(twice.has("reports"), false);
  assert.deepEqual([...twice], []);
});

test("opening a query opens every folder above it", () => {
  const opened = expandTo(new Set(), "a/b/c/deep.sql");
  assert.deepEqual([...opened].sort(), ["a", "a/b", "a/b/c"]);
});

test("all folders lists only the ones that have something inside", () => {
  const roots = buildTree([...FLAT, folder("empty")], new Set());
  assert.deepEqual(allFolders(roots).sort(), ["archive", "reports"]);
});

test("a name the store would accept is a name the panel accepts", () => {
  assert.equal(nameError("daily.sql", "query", []), null);
  assert.equal(nameError("  spaced.sql  ", "query", []), null, "trimmed");
  assert.equal(nameError("reports", "folder", []), null);
  assert.match(nameError("", "folder", [])!, /required/);
  assert.match(nameError("   ", "query", [])!, /required/);
  assert.match(nameError("..", "folder", [])!, /not a usable name/);
  assert.match(nameError("x".repeat(200), "folder", [])!, /120/);
  assert.match(nameError("a/b", "folder", [])!, /cannot contain/);
  assert.match(nameError("a\\b", "folder", [])!, /cannot contain/);
  assert.match(nameError("tab\there", "folder", [])!, /cannot contain/);
});

test("a query name has to carry the extension of its workspace", () => {
  assert.equal(nameError("script.py", "query", [], "py"), null);
  assert.match(nameError("script.sql", "query", [], "py")!, /\.py/);
  assert.match(nameError("script", "query", [])!, /\.sql/);
  assert.equal(nameError("script.SQL", "query", []), null, "case does not matter");
  // A folder is named freely.
  assert.equal(nameError("notes.txt", "folder", []), null);
});

test("a name already used in the folder is refused, whatever its kind", () => {
  const siblings = [query("daily.sql", "daily.sql"), folder("reports", "reports")];
  assert.match(nameError("daily.sql", "query", siblings)!, /already exists/);
  assert.match(nameError("DAILY.SQL", "query", siblings)!, /already exists/);
  assert.match(nameError("reports", "folder", siblings)!, /already exists/);
  // Different names never clash, even when one is the other plus an extension.
  assert.equal(nameError("reports.sql", "query", siblings), null);
  // But a folder and a file of the *same* name do: one namespace on disk.
  assert.match(
    nameError("notes.sql", "folder", [query("notes.sql", "notes.sql")])!,
    /already exists/,
  );
  assert.match(
    nameError("notes.sql", "query", [folder("notes.sql", "notes.sql")])!,
    /already exists/,
  );
  assert.equal(nameError("other.sql", "query", siblings), null);
});

test("a child path hangs off its folder, and the root has no slash", () => {
  assert.equal(childPath("", "a.sql"), "a.sql");
  assert.equal(childPath("reports", "a.sql"), "reports/a.sql");
  assert.equal(childPath("a/b", "c.sql"), "a/b/c.sql");
  assert.equal(childPath("/a/", "c.sql"), "a/c.sql", "leading and trailing slashes are noise");
});

test("moving into the folder a node is already in is recognised as a no-op", () => {
  assert.equal(isSameFolder("reports/a.sql", "reports"), true);
  assert.equal(isSameFolder("reports/a.sql", "archive"), false);
  assert.equal(isSameFolder("a.sql", ""), true);
});

test("the folders a node may be dropped into exclude itself and its own contents", () => {
  const roots = buildTree(
    [
      folder("a"),
      folder("a/inner", "a/inner"),
      folder("b"),
      query("a.sql", "a.sql"),
      query("b/c.sql", "b/c.sql"),
    ],
    new Set(),
  );
  const targets = moveTargets(roots, "a").map((node) => node.path);
  assert.deepEqual(targets, ["b"], "a/inner is inside a, so it cannot take a");

  const others = moveTargets(roots, "b/c.sql").map((node) => node.path).sort();
  assert.deepEqual(others, ["a", "a/inner", "b"], "a query can go anywhere");
});

test("with no extension asked for, the whole list passes through", () => {
  assert.deepEqual(filterByExtension(FLAT), FLAT);
});

test("the SQL explorer hides the .py files and keeps a folder that still has SQL", () => {
  const kept = filterByExtension(FLAT, "sql");
  assert.deepEqual(
    kept.map((node) => node.path).sort(),
    ["archive", "archive/old.sql", "reports", "reports/daily.sql", "top.sql"],
  );
});

test("the Python explorer hides the .sql files and the folders left empty by it", () => {
  const kept = filterByExtension(FLAT, "py");
  assert.deepEqual(
    kept.map((node) => node.path).sort(),
    ["reports", "reports/nightly.py"],
    "archive and top.sql are gone, so an empty folder would be a row leading nowhere",
  );
});

test("a folder with no file of that extension anywhere below it is pruned", () => {
  const kept = filterByExtension(
    [folder("only-sql", "only-sql"), query("a.sql", "only-sql/a.sql")],
    "py",
  );
  assert.deepEqual(kept, []);
});

test("an empty folder stays visible in both explorers", () => {
  const empty = [folder("archive")];
  assert.deepEqual(filterByExtension(empty, "sql"), empty);
  assert.deepEqual(filterByExtension(empty, "py"), empty);
  const mixed = [
    folder("reports"),
    folder("reports/notes", "reports/notes"),
    query("daily.sql", "reports/daily.sql"),
    query("nightly.py", "reports/nightly.py", "py"),
  ];
  assert.deepEqual(
    filterByExtension(mixed, "sql").map((node) => node.path),
    ["reports", "reports/notes", "reports/daily.sql"],
    "an empty subfolder stays reachable next to the files that remain",
  );
});

test("a folder holding only the other extension hides in every explorer", () => {
  const onlyPy = [folder("scripts"), query("run.py", "scripts/run.py", "py")];
  assert.deepEqual(filterByExtension(onlyPy, "sql"), []);
  const onlySql = [folder("reports"), query("daily.sql", "reports/daily.sql")];
  assert.deepEqual(filterByExtension(onlySql, "py"), []);
});

test("an empty subfolder follows its parent: reachable with a kept one, hidden with a hidden one", () => {
  const underHidden = [
    folder("scripts"),
    folder("scripts/empty", "scripts/empty"),
    query("run.py", "scripts/run.py", "py"),
  ];
  assert.deepEqual(filterByExtension(underHidden, "sql"), []);
  const nested = [folder("outer"), folder("outer/inner", "outer/inner")];
  assert.deepEqual(filterByExtension(nested, "sql"), nested);
  assert.deepEqual(filterByExtension(nested, "py"), nested);
});

test("each workspace is named after the extension it asks for", () => {
  assert.equal(subtreeFor("sql"), "SQL");
  assert.equal(subtreeFor("py"), "Python");
  assert.equal(subtreeFor(undefined), "SQL");
});

test("the subtree filter keeps one workspace's rows and drops the fixed folder itself", () => {
  const nodes = [
    folder("SQL"),
    folder("Python"),
    folder("reports", "SQL/reports"),
    query("daily.sql", "SQL/reports/daily.sql"),
    folder("scripts", "Python/scripts"),
    query("run.py", "Python/scripts/run.py", "py"),
    query("loose.sql", "loose.sql"),
    folder("legacy", "legacy"),
    query("old.sql", "legacy/old.sql"),
  ];
  assert.deepEqual(
    filterBySubtree(nodes, "SQL").map((node) => node.path),
    ["SQL/reports", "SQL/reports/daily.sql"],
    "only the SQL subtree, without the SQL row itself and without legacy root files",
  );
  assert.deepEqual(
    filterBySubtree(nodes, "Python").map((node) => node.path),
    ["Python/scripts", "Python/scripts/run.py"],
    "the same in the other direction",
  );
});

test("an empty subtree is an empty list", () => {
  assert.deepEqual(filterBySubtree([folder("SQL"), folder("Python")], "SQL"), []);
  assert.deepEqual(filterBySubtree([], "Python"), []);
});

test("a typed draft ends up carrying the explorer's extension", () => {
  assert.equal(normalizeQueryName("informe", "sql"), "informe.sql");
  assert.equal(normalizeQueryName("informe.sql", "sql"), "informe.sql", "never doubled");
  assert.equal(normalizeQueryName("informe.py", "sql"), "informe.sql");
  assert.equal(normalizeQueryName("informe.2024", "sql"), "informe.2024.sql");
  assert.equal(normalizeQueryName("informe", "py"), "informe.py");
  assert.equal(normalizeQueryName("informe.py", "py"), "informe.py");
  assert.equal(normalizeQueryName("informe.sql", "py"), "informe.py");
  assert.equal(normalizeQueryName("informe.2024", "py"), "informe.2024.py");
  assert.equal(normalizeQueryName("  informe  ", "sql"), "informe.sql", "trimmed");
  assert.equal(normalizeQueryName("", "sql"), "", "an empty draft stays empty for nameError");
  assert.equal(normalizeQueryName(".", "sql"), ".", "unusable names are left for nameError");
  assert.equal(normalizeQueryName("..", "py"), "..", "same for the other unusable name");
  assert.equal(normalizeQueryName("informe.SQL", "sql"), "informe.SQL", "the typed case is kept");
  assert.equal(
    normalizeQueryName("informe.PY", "sql"),
    "informe.sql",
    "case does not keep the other explorer's extension",
  );
});

test("the rename field starts from the name without its extension", () => {
  assert.equal(queryBaseName("informe.sql"), "informe");
  assert.equal(queryBaseName("informe.py"), "informe");
  assert.equal(queryBaseName("informe.2024.sql"), "informe.2024");
  assert.equal(queryBaseName("informe"), "informe");
  assert.equal(queryBaseName("daily.SQL"), "daily");
});

test("the duplicate check runs on the final normalized name", () => {
  const siblings = [query("informe.sql", "SQL/informe.sql")];
  assert.match(
    nameError(normalizeQueryName("informe", "sql"), "query", siblings, "sql")!,
    /already exists/,
    "creating informe over an existing informe.sql is refused",
  );
  assert.equal(
    nameError(normalizeQueryName("otro", "sql"), "query", siblings, "sql"),
    null,
    "a free name still passes",
  );
  assert.equal(
    nameError(normalizeQueryName("informe.sql", "py"), "query", siblings, "py"),
    null,
    "in Python the same draft becomes informe.py, which is free here",
  );
});

test("a drop is a move only into another folder that does not contain the node", () => {
  assert.equal(canMoveInto("SQL/top.sql", "SQL/reports"), true);
  assert.equal(canMoveInto("SQL/reports", "SQL/archive"), true);
  assert.equal(canMoveInto("SQL/reports/daily.sql", "SQL"), true, "back to the workspace root");
  assert.equal(canMoveInto("SQL/top.sql", "SQL/top.sql"), false, "onto itself");
  assert.equal(canMoveInto("SQL/top.sql", "SQL"), false, "a root file on the root is a no-op");
  assert.equal(canMoveInto("SQL/reports", "SQL/reports"), false, "a folder onto itself");
  assert.equal(canMoveInto("SQL/reports", "SQL/reports/archive"), false, "into its own descendant");
});

test("each row's icon names the element's type from the shared vocabulary", () => {
  assert.equal(rowIconFor("folder", null), "folder");
  assert.equal(rowIconFor("query", "sql"), "drum");
  assert.equal(rowIconFor("query", "py"), "terminal");
  assert.equal(rowIconFor("query", null), "code");
  for (const kind of ["folder", "query"] as const) {
    for (const extension of [null, "sql", "py"]) {
      assert.ok(rowIconFor(kind, extension) in LINE_ICONS, "the name exists in LINE_ICONS");
    }
  }
});
