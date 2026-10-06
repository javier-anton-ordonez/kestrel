// Shared frontend types, mirroring the Rust types in src-tauri (serde
// camelCase) — keep both sides in sync when the CONTRACT evolves.
//
// The grid cell contract (TableCell) sends numeric payloads as strings so no
// i64 is rounded and non-finite reals stay representable.
// See docs/adr-006-virtualized-data-grid.md §4.

import type { EditValue, EditValues } from "./rowEditing";

export type EngineKind = "sqlite" | "mysql" | "mariadb" | "redis";

/** One saved connection — the pm-fixed connections.json CONTRACT object. */
export interface ConnectionEntry {
  id: string;
  name: string;
  engine: EngineKind;
  host: string;
  port: number | null;
  username: string | null;
  password: string | null;
  database: string | null;
  path: string | null;
}

/** Result of a successful `test_connection` (engine version, …). */
export interface ConnectionTestInfo {
  engine: string;
  version: string | null;
  database: string | null;
  objectCount: number;
}

/** Display labels for the engine selector / status lines. */
export const ENGINE_LABELS: Record<EngineKind, string> = {
  sqlite: "SQLite",
  mysql: "MySQL",
  mariadb: "MariaDB",
  redis: "Redis",
};

export const ENGINE_ORDER: EngineKind[] = ["sqlite", "mysql", "mariadb", "redis"];

// Schema explorer types — mirror src-tauri/src/db/schema.rs (serde
// camelCase). Keep both sides in sync when the model evolves.

export type SchemaObjectKind = "table" | "view";

/** One column of a table/view (name, engine type, nullability). */
export interface SchemaColumn {
  name: string;
  dataType: string;
  nullable: boolean;
}

/** One foreign-key pair: local column → referencedTable.referencedColumn. */
export interface SchemaForeignKey {
  /** Constraint name when the engine exposes one (MySQL); null for SQLite. */
  name: string | null;
  column: string;
  referencedTable: string;
  referencedColumn: string;
}

/** One index (PRIMARY KEY excluded — exposed separately as primaryKey). */
export interface SchemaIndex {
  name: string;
  columns: string[];
  unique: boolean;
}

/** One table or view of the schema tree. */
export interface SchemaObject {
  name: string;
  kind: SchemaObjectKind;
  columns: SchemaColumn[];
  primaryKey: string[];
  foreignKeys: SchemaForeignKey[];
  indexes: SchemaIndex[];
}

/** The full schema of one connection, as shown in the workspace sidebar. */
export interface SchemaTree {
  /** Display name of the database/schema (file path for SQLite). */
  database: string;
  /** Tables and views, sorted by name. */
  objects: SchemaObject[];
}

// Virtualized data-grid types — mirror src-tauri/src/db/connector.rs
// (`TablePageRequest`, `TablePage`, `TableCell`; serde camelCase/tagged values).

export interface TableSort {
  column: string;
  ascending: boolean;
}

/**
 * Every comparison a {@link ColumnFilter} may ask for, spelled the way the IPC
 * payload spells it (`FilterOperator` in `connector.rs`). The array is the
 * single source of the {@link FilterOperator} union *and* of its runtime list:
 * `gridFilters.test.ts` reads the Rust literal of each variant and fails if the
 * two sides ever drift, so this is a mirror with a guard rather than a copy.
 */
export const FILTER_OPERATORS = [
  "eq",
  "notEq",
  "contains",
  "startsWith",
  "gt",
  "gte",
  "lt",
  "lte",
  "isNull",
  "isNotNull",
] as const;

export type FilterOperator = (typeof FILTER_OPERATORS)[number];

/**
 * One `column operator value` filter. `value` is absent for the null
 * operators, which take no comparison value; the backend ignores a value sent
 * with them, so a stale chip value cannot block the filter.
 */
export interface ColumnFilter {
  column: string;
  operator: FilterOperator;
  value?: string;
}

export interface TablePageRequest {
  table: string;
  offset: number;
  limit: number;
  sort: TableSort | null;
  /** Combined with `AND`; an empty list is an unfiltered page. */
  filters: ColumnFilter[];
}

/**
 * One grid cell as it crosses the Tauri IPC bridge.
 *
 * `integer` and `real` payloads are **strings** on purpose: a JavaScript number
 * is an IEEE-754 double, so it cannot hold every `i64` (anything above
 * 2^53 - 1 is already rounded) and cannot hold `NaN`/`Infinity` at all. Rust
 * sends the exact base-10 decimal of an integer, and for a real either the
 * shortest decimal that round-trips or one of the explicit tokens `NaN`,
 * `Infinity`, `-Infinity`.
 */
export type TableCell =
  | { type: "null" }
  | { type: "integer"; value: string }
  | { type: "real"; value: string }
  | { type: "text"; value: string }
  | { type: "blob"; value: { byteLength: number } };

export interface TablePage {
  columns: string[];
  rows: TableCell[][];
  totalRows: number;
  offset: number;
  limit: number;
}

// Row-editing types — mirror src-tauri/src/db/write.rs (`EditValue`,
// `InsertRowRequest`, `UpdateRowRequest`, `DeleteRowsRequest`).
//
// `EditValue` is the same tagged shape `TableCell` already has, for the same
// reason: integers and reals are decimal strings so no `i64` is rounded and
// `NaN`/`Infinity` survive the trip. `rowEditing.ts` builds these; nothing here
// decides which engine type a value becomes — Rust does, from the column's
// declared type.

export type { EditValue, EditValues };

export interface InsertRowRequest {
  table: string;
  values: Record<string, EditValue>;
}

export interface UpdateRowRequest {
  table: string;
  values: Record<string, EditValue>;
  anchor: Record<string, EditValue>;
}

export interface DeleteRowsRequest {
  table: string;
  anchors: Record<string, EditValue>[];
}

// Import/export types — mirror src-tauri/src/import_export (serde camelCase,
// `FileFormat` lowercase). The builders and the feedback messages live in
// `importExport.ts`; the wrappers that send these in `api.ts`.

/** The file format, spelled the way the IPC payload spells it. */
export type FileFormat = "csv" | "json";

/** A finished export: the absolute path of the file and the rows it holds. */
export interface ExportResult {
  path: string;
  rowCount: number;
}

/** The rows the webview already shows, ready to be written to a file. */
export interface GridExportRequest {
  format: FileFormat;
  /** Names the file: a slug of it plus a timestamp becomes the file name. */
  context: string;
  columns: string[];
  rows: TableCell[][];
}

/** A whole table for the backend to read back and write out. */
export interface TableExportRequest {
  table: string;
  format: FileFormat;
  context: string;
  sort?: TableSort | null;
  filters?: ColumnFilter[];
}

/** One file column and the table column it feeds; `target` null skips it. */
export interface ImportColumnMap {
  source: string;
  target: string | null;
}

/** The file's own columns and data-row count — what the mapping UI needs. */
export interface ImportPreview {
  columns: string[];
  rowCount: number;
}

/** A file's whole text plus the explicit mapping, for `import_rows`. */
export interface ImportRequest {
  table: string;
  format: FileFormat;
  content: string;
  mapping: ImportColumnMap[];
}

/**
 * How the import ended. `failedRow` is 1-based among the file's data rows; on
 * a partial import `importedRows` rows are already in the table (each row
 * commits on its own — there is no transaction across them).
 */
export interface ImportSummary {
  table: string;
  totalRows: number;
  importedRows: number;
  failedRow: number | null;
  error: string | null;
}

// Saved queries and folders — mirror src-tauri/src/queries.rs (`QueryNode`,
// `QueryNodeKind`, `QueryContent`). Paths are relative to the connection's
// directory and always use `/`, whatever separator the OS uses.

export type QueryNodeKind = "folder" | "query";

export interface QueryNode {
  name: string;
  path: string;
  kind: QueryNodeKind;
  /** "sql" or "py" for a query, null for a folder. */
  extension: string | null;
  sizeBytes: number | null;
  modifiedMs: number | null;
}

export interface QueryContent {
  path: string;
  content: string;
}

export interface QuerySet {
  columns: string[];
  rows: TableCell[][];
  affected_rows: number;
  line: number;
  column: number;
}

export interface QueryFailure {
  message: string;
  line: number;
  column: number;
  statement_index: number;
}

/** A run stops at the first statement that fails, so `sets` is a prefix. */
export interface QueryRun {
  sets: QuerySet[];
  failure: QueryFailure | null;
}
