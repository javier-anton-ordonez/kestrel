import assert from "node:assert/strict";
import test from "node:test";

import {
  buildGridExportRequest,
  buildTableExportRequest,
  errorFeedback,
  exportFeedback,
  formatOf,
  importFeedback,
  suggestMapping,
} from "./importExport.ts";
import type { TableCell, ImportSummary } from "./types.ts";

const CELLS: TableCell[][] = [
  [{ type: "integer", value: "9007199254740993" }, { type: "null" }],
  [{ type: "text", value: 'Ana, "la del banco"' }, { type: "real", value: "NaN" }],
  [{ type: "blob", value: { byteLength: 3 } }, { type: "integer", value: "-1" }],
];

test("a grid export keeps the column order and every cell shape it was given", () => {
  const request = buildGridExportRequest("json", "clientes", ["z", "a"], CELLS);
  assert.deepEqual(request, {
    format: "json",
    context: "clientes",
    columns: ["z", "a"],
    rows: CELLS,
  });
  assert.deepEqual(request.columns, ["z", "a"]);
  assert.deepEqual(request.rows[1][0], { type: "text", value: 'Ana, "la del banco"' });
  assert.deepEqual(request.rows[2][0], { type: "blob", value: { byteLength: 3 } });
});

test("a table export carries the sort and filters of the grid, or nothing", () => {
  assert.deepEqual(
    buildTableExportRequest(
      "clientes",
      "csv",
      "clientes",
      { column: "nombre", ascending: false },
      [{ column: "nombre", operator: "contains", value: "an" }],
    ),
    {
      table: "clientes",
      format: "csv",
      context: "clientes",
      sort: { column: "nombre", ascending: false },
      filters: [{ column: "nombre", operator: "contains", value: "an" }],
    },
  );
  const plain = buildTableExportRequest("clientes", "json", "clientes", null, []);
  assert.equal(plain.sort, null);
  assert.deepEqual(plain.filters, []);
});

test("only .csv and .json file names are importable, in any case", () => {
  assert.equal(formatOf("clientes.csv"), "csv");
  assert.equal(formatOf("clientes.CSV"), "csv");
  assert.equal(formatOf("backup.json"), "json");
  assert.equal(formatOf("notes.txt"), null);
  assert.equal(formatOf("archive.csv.txt"), null);
  assert.equal(formatOf("no-extension"), null);
});

test("an exact file column maps to the table column with the same name", () => {
  assert.deepEqual(suggestMapping(["id", "nombre"], ["id", "nombre", "alta"]), [
    { source: "id", target: "id" },
    { source: "nombre", target: "nombre" },
  ]);
});

test("matching ignores case and surrounding spaces", () => {
  assert.deepEqual(suggestMapping([" ID ", "Nombre", "ALTA"], ["id", "nombre", "alta"]), [
    { source: " ID ", target: "id" },
    { source: "Nombre", target: "nombre" },
    { source: "ALTA", target: "alta" },
  ]);
});

test("a column with no counterpart is left on Ignore", () => {
  assert.deepEqual(suggestMapping(["id", "comentario_vacio"], ["id"]), [
    { source: "id", target: "id" },
    { source: "comentario_vacio", target: null },
  ]);
});

test("two file columns never claim the same table column", () => {
  assert.deepEqual(suggestMapping(["id", "ID", "Id "], ["id", "nombre"]), [
    { source: "id", target: "id" },
    { source: "ID", target: null },
    { source: "Id ", target: null },
  ]);
});

test("an export notice carries the row count and the path to copy", () => {
  assert.deepEqual(exportFeedback({ path: "/home/u/.config/kestrel/exports/a.csv", rowCount: 3 }), {
    tone: "ok",
    message: "3 rows exported to",
    path: "/home/u/.config/kestrel/exports/a.csv",
  });
  assert.equal(exportFeedback({ path: "/x/b.json", rowCount: 1 }).message, "1 row exported to");
});

test("a full import reports every row and the table it landed in", () => {
  const summary: ImportSummary = {
    table: "clientes",
    totalRows: 5,
    importedRows: 5,
    failedRow: null,
    error: null,
  };
  assert.deepEqual(importFeedback(summary), {
    tone: "ok",
    message: "5 rows imported into clientes",
    path: null,
  });
  assert.equal(
    importFeedback({ ...summary, totalRows: 1, importedRows: 1 }).message,
    "1 row imported into clientes",
  );
});

test("a partial import reports the rows that landed and the row that stopped it", () => {
  const notice = importFeedback({
    table: "clientes",
    totalRows: 10,
    importedRows: 2,
    failedRow: 3,
    error: "UNIQUE constraint failed: clientes.id",
  });
  assert.equal(notice.tone, "error");
  assert.equal(
    notice.message,
    "2 of 10 rows imported into clientes; stopped at row 3: UNIQUE constraint failed: clientes.id",
  );
});

test("a stopped import without a row number still reports what landed", () => {
  const notice = importFeedback({
    table: "clientes",
    totalRows: 10,
    importedRows: 2,
    failedRow: null,
    error: "connection lost",
  });
  assert.equal(notice.message, "2 of 10 rows imported into clientes: connection lost");
});

test("a rejected invoke becomes an error notice with the normalized message", () => {
  assert.deepEqual(errorFeedback(new Error("mapping does not resolve")), {
    tone: "error",
    message: "mapping does not resolve",
    path: null,
  });
  assert.equal(errorFeedback("plain reason").message, "plain reason");
});
