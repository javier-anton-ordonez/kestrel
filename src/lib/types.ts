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
  /**
   * True when the password lives in the credential vault (KES-13): `password`
   * is then null while the vault is locked, and the flag is what tells the UI
   * "a secret exists but is locked away" apart from "no password at all".
   */
  passwordStored: boolean;
}

// Credential vault types — mirror src-tauri/src/vault.rs (serde camelCase).
// See docs/adr-016-credential-vault.md.

/** The two credential-storage methods the user picks between. */
export type VaultMethod = "keychain" | "master-password";

/** What the unlock flow renders from: method, lock state, pending work. */
export interface VaultStatus {
  method: VaultMethod | null;
  locked: boolean;
  masterSet: boolean;
  pendingMigration: number;
  storedIds: string[];
  error: string | null;
}

/**
 * A rejected vault command. Rust serializes `VaultError` as this pair, so the
 * UI can branch on `code` (wrong password vs damaged file vs no keychain)
 * while showing `message` unchanged.
 */
export interface VaultFailure {
  code: string;
  message: string;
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

/** One column of a table/view (name, engine type, nullability, binary flag). */
export interface SchemaColumn {
  name: string;
  dataType: string;
  nullable: boolean;
  binary: boolean;
}

/** One foreign-key pair: local column → referencedTable.referencedColumn. */
interface SchemaForeignKey {
  /** Constraint name when the engine exposes one (MySQL); null for SQLite. */
  name: string | null;
  column: string;
  referencedTable: string;
  referencedColumn: string;
}

/** One index (PRIMARY KEY excluded — exposed separately as primaryKey). */
interface SchemaIndex {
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
  /** 0-based index of the first row of `rows` in the statement's own result. */
  offset: number;
  /** Whether the engine holds rows past this window. */
  has_more: boolean;
}

interface QueryFailure {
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

/** One recorded execution of `run_query`, newest first — mirror of
 *  src-tauri/src/history.rs (serde camelCase). Keep both sides in sync.
 *  `runs` is the total executions of that statement on that connection,
 *  this one included; the backend always sends it, defaulting old files
 *  to 1. */
export interface HistoryEntry {
  id: string;
  connectionId: string;
  sql: string;
  ranAtMs: number;
  ok: boolean;
  runs: number;
}

/** Redis browser types — mirror src-tauri/src/db/redis_browser.rs (serde camelCase). Keep
 * both sides in sync when the contract evolves. */
export interface RedisScanRequest {
  cursor?: string;
  limit?: number;
  match?: string;
  type?: string;
}

export type RedisScalarKind = "nil" | "text" | "binary";

export interface RedisScalarBase {
  kind: RedisScalarKind;
}

export interface RedisScalarNil extends RedisScalarBase {
  kind: "nil";
}

export interface RedisScalarText extends RedisScalarBase {
  kind: "text";
  text: string;
}

export interface RedisScalarBinary extends RedisScalarBase {
  kind: "binary";
  byteLength: number;
  hex: string;
  truncated: boolean;
}

export type RedisScalar = RedisScalarNil | RedisScalarText | RedisScalarBinary;

export interface RedisScanKey {
  key: RedisScalar;
  type: string;
  ttl: number;
}

export interface RedisScanPage {
  keys: RedisScanKey[];
  nextCursor: string | null;
  done: boolean;
}

export interface RedisInspectRequest {
  key: RedisScalar;
  cursor?: string;
  limit?: number;
}

export interface RedisField {
  field: RedisScalar;
  value: RedisScalar;
}

export interface RedisListItem {
  index: number;
  value: RedisScalar;
}

export interface RedisScoredMember {
  member: RedisScalar;
  score: string;
}

export interface RedisStreamEntry {
  id: string;
  fields: RedisField[];
}

export type RedisValueViewKind =
  | "missing"
  | "scalar"
  | "hash"
  | "list"
  | "set"
  | "zset"
  | "stream";

export interface RedisValueViewBase {
  kind: RedisValueViewKind;
}

export interface RedisValueViewMissing extends RedisValueViewBase {
  kind: "missing";
}

export interface RedisValueViewScalar extends RedisValueViewBase {
  kind: "scalar";
  value: RedisScalar;
}

export interface RedisValueViewHash extends RedisValueViewBase {
  kind: "hash";
  entries: RedisField[];
  total: number;
}

export interface RedisValueViewList extends RedisValueViewBase {
  kind: "list";
  items: RedisListItem[];
  total: number;
}

export interface RedisValueViewSet extends RedisValueViewBase {
  kind: "set";
  members: RedisScalar[];
  total: number;
}

export interface RedisValueViewZSet extends RedisValueViewBase {
  kind: "zset";
  members: RedisScoredMember[];
  total: number;
}

export interface RedisValueViewStream extends RedisValueViewBase {
  kind: "stream";
  entries: RedisStreamEntry[];
  total: number;
}

export type RedisValueView =
  | RedisValueViewMissing
  | RedisValueViewScalar
  | RedisValueViewHash
  | RedisValueViewList
  | RedisValueViewSet
  | RedisValueViewZSet
  | RedisValueViewStream;

export interface RedisInspectPage {
  ttl: number;
  view: RedisValueView;
  nextCursor: string | null;
  done: boolean;
}

export type RedisEditActionKind =
  | "setString"
  | "setField"
  | "deleteField"
  | "setListItem"
  | "appendItem"
  | "removeListItem"
  | "addMember"
  | "removeMember"
  | "expire"
  | "persist"
  | "delete";

export interface RedisEditActionBase {
  action: RedisEditActionKind;
}

export interface RedisEditActionSetString extends RedisEditActionBase {
  action: "setString";
  anchor?: RedisScalar;
  value: string;
}

export interface RedisEditActionSetField extends RedisEditActionBase {
  action: "setField";
  field: RedisScalar;
  value: string;
  anchor?: RedisScalar;
}

export interface RedisEditActionDeleteField extends RedisEditActionBase {
  action: "deleteField";
  field: RedisScalar;
  anchor: RedisScalar;
}

export interface RedisEditActionSetListItem extends RedisEditActionBase {
  action: "setListItem";
  index: number;
  value: string;
  anchor: RedisScalar;
}

export interface RedisEditActionAppendItem extends RedisEditActionBase {
  action: "appendItem";
  value: string;
}

export interface RedisEditActionRemoveListItem extends RedisEditActionBase {
  action: "removeListItem";
  index: number;
  anchor: RedisScalar;
}

export interface RedisEditActionAddMember extends RedisEditActionBase {
  action: "addMember";
  member: RedisScalar;
  score?: string;
}

export interface RedisEditActionRemoveMember extends RedisEditActionBase {
  action: "removeMember";
  member: RedisScalar;
  anchor?: RedisScalar;
}

export interface RedisEditActionExpire extends RedisEditActionBase {
  action: "expire";
  seconds: number;
}

export interface RedisEditActionPersist extends RedisEditActionBase {
  action: "persist";
}

export interface RedisEditActionDelete extends RedisEditActionBase {
  action: "delete";
}

export type RedisEditAction =
  | RedisEditActionSetString
  | RedisEditActionSetField
  | RedisEditActionDeleteField
  | RedisEditActionSetListItem
  | RedisEditActionAppendItem
  | RedisEditActionRemoveListItem
  | RedisEditActionAddMember
  | RedisEditActionRemoveMember
  | RedisEditActionExpire
  | RedisEditActionPersist
  | RedisEditActionDelete;

export interface RedisEditRequest {
  key: RedisScalar;
  action: RedisEditAction;
}

export interface RedisEditResult {
  affected: number;
  page: RedisInspectPage;
}
