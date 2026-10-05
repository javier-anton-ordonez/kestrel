// Import/export request building and feedback messages — pure, so
// `node --test` checks them without a webview. TypeScript never parses or
// writes CSV/JSON (the backend owns every byte of that, ADR-007): it only
// assembles the request objects the commands take and turns their answers
// into the one message the UI shows.

import { describeInvokeError } from "./api.ts";
import type {
  ExportResult,
  FileFormat,
  GridExportRequest,
  ImportColumnMap,
  ImportSummary,
  TableExportRequest,
  TableCell,
  TableFilter,
  TableSort,
} from "./types";

/** One message the transfer UI shows, and the path it must let the user copy. */
export interface TransferNotice {
  tone: "ok" | "error";
  message: string;
  /** Absolute path of an export; null when the notice is not about a file. */
  path: string | null;
}

/** The rows exactly as the grid or a result set holds them, order untouched. */
export function buildGridExportRequest(
  format: FileFormat,
  context: string,
  columns: string[],
  rows: TableCell[][],
): GridExportRequest {
  return { format, context, columns, rows };
}

/** The table plus the sort/filter the grid really serves, so a full-table
 *  export still honours what the user mounted on screen. */
export function buildTableExportRequest(
  table: string,
  format: FileFormat,
  context: string,
  sort: TableSort | null,
  filter: TableFilter | null,
): TableExportRequest {
  return { table, format, context, sort, filter };
}

/** The format a file name declares, or null when Kestrel will not import it. */
export function formatOf(fileName: string): FileFormat | null {
  const dot = fileName.lastIndexOf(".");
  if (dot < 0) return null;
  const extension = fileName.slice(dot + 1).toLowerCase();
  return extension === "csv" || extension === "json" ? extension : null;
}

/** Column matching for the mapping UI: trim and case are not differences
 *  between a file column and a table column, and every target is claimed at
 *  most once — two file columns that normalize to the same name leave the
 *  second on Ignore rather than both feeding one table column. */
export function suggestMapping(
  fileColumns: string[],
  tableColumns: string[],
): ImportColumnMap[] {
  const keys = tableColumns.map(normalizeColumn);
  const claimed = new Set<number>();
  return fileColumns.map((source) => {
    const key = normalizeColumn(source);
    const index = keys.findIndex((candidate, i) => candidate === key && !claimed.has(i));
    if (index < 0) return { source, target: null };
    claimed.add(index);
    return { source, target: tableColumns[index] };
  });
}

function normalizeColumn(name: string): string {
  return name.trim().toLowerCase();
}

function rowsLabel(count: number): string {
  return `${count} ${count === 1 ? "row" : "rows"}`;
}

/** Export feedback (C4): the count, and the path rendered selectable so the
 *  user can copy where the file landed. */
export function exportFeedback(result: ExportResult): TransferNotice {
  return {
    tone: "ok",
    message: `${rowsLabel(result.rowCount)} exported to`,
    path: result.path,
  };
}

/**
 * Import feedback (C4). On a partial import the rows that landed are reported
 * as landed — the backend commits each row on its own, so `importedRows` is
 * what a retry has to work with, never `totalRows - failedRow`.
 */
export function importFeedback(summary: ImportSummary): TransferNotice {
  if (summary.error === null) {
    return {
      tone: "ok",
      message: `${rowsLabel(summary.importedRows)} imported into ${summary.table}`,
      path: null,
    };
  }
  const stopped = summary.failedRow === null ? "" : `; stopped at row ${summary.failedRow}`;
  return {
    tone: "error",
    message: `${summary.importedRows} of ${rowsLabel(summary.totalRows)} imported into ${summary.table}${stopped}: ${summary.error}`,
    path: null,
  };
}

/** A rejected invoke, normalized with the helper every other caller uses. */
export function errorFeedback(err: unknown): TransferNotice {
  return { tone: "error", message: describeInvokeError(err), path: null };
}
