// The tree is projected into rows by a pure module so the panel can render them
// without deciding anything: expansion, the order cycle and the key of every
// column are resolved here, where they can be checked without a webview.
import { test } from "node:test";
import assert from "node:assert/strict";

import type { SchemaColumn, SchemaObject } from "./types.ts";
import {
  NO_SORT,
  columnKey,
  foreignTargets,
  nextSort,
  sortDirectionOf,
  sortGlyph,
  sortObjects,
  toggleExpanded,
  treeRows,
  typeGlyph,
  type Expanded,
  type SchemaColumnRow,
  type SchemaObjectRow,
  type TreeSort,
  type TreeView,
} from "./schemaTree.ts";

function column(name: string, dataType = "TEXT", nullable = true): SchemaColumn {
  return { name, dataType, nullable, binary: false };
}

function object(overrides: Partial<SchemaObject> & { name: string }): SchemaObject {
  return {
    kind: "table",
    columns: [column("id", "INTEGER", false)],
    primaryKey: ["id"],
    foreignKeys: [],
    indexes: [],
    ...overrides,
  };
}

const users = object({
  name: "users",
  columns: [
    column("id", "INTEGER", false),
    column("email", "VARCHAR(255)", false),
    column("team_id", "INTEGER"),
  ],
  foreignKeys: [
    { name: null, column: "team_id", referencedTable: "teams", referencedColumn: "id" },
  ],
  indexes: [{ name: "idx_users_email", columns: ["email"], unique: true }],
});

const teams = object({ name: "teams", columns: [column("id", "INTEGER", false)] });

const audit = object({
  name: "audit",
  kind: "view",
  columns: [column("id", "INTEGER", false), column("at", "TIMESTAMP", false)],
  primaryKey: [],
});

/** The tree as the panel holds it: nothing expanded, nothing ordered. */
function view(overrides: Partial<TreeView> = {}): TreeView {
  return {
    expanded: {},
    selectedTable: null,
    sort: NO_SORT,
    filterColumn: null,
    ...overrides,
  };
}

function names(rows: ReturnType<typeof treeRows>): string[] {
  return rows.map((row) => row.name);
}

function objectRows(rows: ReturnType<typeof treeRows>): SchemaObjectRow[] {
  return rows.filter((row) => row.kind === "object");
}

function columnRows(rows: ReturnType<typeof treeRows>): SchemaColumnRow[] {
  return rows.filter((row) => row.kind === "column");
}

test("objects are listed alphabetically, whatever order introspection reported", () => {
  assert.deepEqual(
    objectRows(treeRows([users, teams, audit], view())).map((row) => row.name),
    ["audit", "teams", "users"],
  );
  assert.deepEqual(
    sortObjects([users, teams, audit]).map((entry) => entry.name),
    ["audit", "teams", "users"],
  );
});

test("a collapsed object is a single row carrying its kind and column count", () => {
  const rows = treeRows([users], view());
  assert.equal(rows.length, 1);
  assert.deepEqual(rows[0], {
    kind: "object",
    name: "users",
    objectKind: "table",
    columnCount: 3,
    expanded: false,
    selected: false,
  });
  assert.equal(objectRows(treeRows([audit], view()))[0].objectKind, "view");
});

test("expanding an object appends its columns, in the order the schema reports", () => {
  const rows = treeRows([users, teams], view({ expanded: { users: true } }));
  assert.deepEqual(names(rows), ["teams", "users", "id", "email", "team_id"]);
});

test("toggling the same object again collapses it", () => {
  const expanded = toggleExpanded(toggleExpanded({}, "users"), "users");
  assert.deepEqual(expanded, { users: false });
  assert.deepEqual(names(treeRows([users], view({ expanded }))), ["users"]);
});

test("expansion is per object, so opening a second tree leaves the first open", () => {
  const expanded = toggleExpanded(toggleExpanded({}, "users"), "teams");
  assert.deepEqual(names(treeRows([users, teams], view({ expanded }))), [
    "teams",
    "id",
    "users",
    "id",
    "email",
    "team_id",
  ]);
});

test("the order cycle is ascending, then descending, then no order", () => {
  const first = nextSort(NO_SORT, "email");
  const second = nextSort(first, "email");
  const third = nextSort(second, "email");
  assert.deepEqual(first, { column: "email", ascending: true });
  assert.deepEqual(second, { column: "email", ascending: false });
  assert.deepEqual(third, NO_SORT);
  assert.equal(third.column, null);
});

test("clicking a different column starts ascending, whatever was ordered before", () => {
  const descending: TreeSort = { column: "email", ascending: false };
  assert.deepEqual(nextSort(descending, "id"), { column: "id", ascending: true });
});

test("a row shows the order of its own column only", () => {
  const sort: TreeSort = { column: "email", ascending: false };
  assert.equal(sortDirectionOf(sort, "email"), "descending");
  assert.equal(sortDirectionOf({ column: "email", ascending: true }, "email"), "ascending");
  assert.equal(sortDirectionOf(sort, "id"), "none");
  assert.equal(sortDirectionOf(NO_SORT, "email"), "none");
});

test("the order and the filter mark the selected table only, never another one", () => {
  const rows = columnRows(
    treeRows([users, teams], {
      expanded: { users: true, teams: true },
      selectedTable: "users",
      sort: { column: "id", ascending: true },
      filterColumn: "id",
    }),
  );
  const marked = rows.filter((row) => row.sort !== "none" || row.filtered);
  assert.deepEqual(
    marked.map((row) => `${row.table}.${row.name}`),
    ["users.id"],
  );
  assert.deepEqual(
    rows.map((row) => `${row.table}.${row.name}`),
    ["teams.id", "users.id", "users.email", "users.team_id"],
  );
  assert.deepEqual(rows.map((row) => row.sort), ["none", "ascending", "none", "none"]);
});

test("a column that is both keys is reported as the primary one", () => {
  const both = object({
    name: "memberships",
    columns: [column("user_id", "INTEGER", false)],
    primaryKey: ["user_id"],
    foreignKeys: [
      { name: "fk_user", column: "user_id", referencedTable: "users", referencedColumn: "id" },
    ],
  });
  const rows = columnRows(treeRows([both], view({ expanded: { memberships: true } })));
  assert.equal(rows[0].key, "primary");
  assert.deepEqual(rows[0].references, ["users.id"]);
});

test("a foreign key row names what it references, a plain column names nothing", () => {
  const rows = columnRows(treeRows([users], view({ expanded: { users: true } })));
  assert.deepEqual(
    rows.map((row) => [row.name, row.key, row.references]),
    [
      ["id", "primary", []],
      ["email", null, []],
      ["team_id", "foreign", ["teams.id"]],
    ],
  );
});

test("a view with no primary key marks none of its columns as one", () => {
  assert.equal(columnKey(audit, audit.columns[0]), null);
  assert.equal(columnKey(audit, audit.columns[1]), null);
  assert.deepEqual(foreignTargets(audit, audit.columns[0]), []);
});

test("the type glyph follows the data type", () => {
  assert.deepEqual(
    ["INTEGER", "BIGINT", "DECIMAL(10,2)", "REAL", "NUMERIC(4)"].map(typeGlyph),
    ["123", "123", "123", "123", "123"],
  );
  assert.deepEqual(["VARCHAR(10)", "TEXT", "CLOB", "STRING"].map(typeGlyph), [
    "A",
    "A",
    "A",
    "A",
  ]);
  assert.deepEqual(["BLOB", "DATE", "BOOLEAN"].map(typeGlyph), ["#", "#", "#"]);
});

test("each order a column can be in has its own mark", () => {
  assert.deepEqual(
    (["ascending", "descending", "none"] as const).map(sortGlyph),
    ["↑", "↓", "↕"],
  );
});

test("expansion survives the object list the tree was built from", () => {
  const expanded: Expanded = toggleExpanded({}, "teams");
  const rows = treeRows([users, teams], view({ expanded }));
  assert.equal(columnRows(rows).length, 1);
  const byName = new Map(objectRows(rows).map((row) => [row.name, row.expanded]));
  assert.equal(byName.get("teams"), true);
  assert.equal(byName.get("users"), false);
});
