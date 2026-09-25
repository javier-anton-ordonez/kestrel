// Shared frontend types for KES-3 connection management.
// Mirrors the Rust types in src-tauri/src/config.rs (serde camelCase) —
// keep both sides in sync when the CONTRACT evolves.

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

// ---------------------------------------------------------------------------
// KES-4 schema explorer types — mirror src-tauri/src/db/schema.rs (serde
// camelCase). Keep both sides in sync when the model evolves.
// ---------------------------------------------------------------------------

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

// ---------------------------------------------------------------------------
// KES-5 virtualized data-grid types — mirror src-tauri/src/db/connector.rs
// (`TablePageRequest`, `TablePage`, `TableCell`; serde camelCase/tagged values).
// ---------------------------------------------------------------------------

export interface TableSort {
  column: string;
  ascending: boolean;
}

export interface TableFilter {
  column: string;
  query: string;
}

export interface TablePageRequest {
  table: string;
  offset: number;
  limit: number;
  sort: TableSort | null;
  filter: TableFilter | null;
}

export type TableCell =
  | { type: "null" }
  | { type: "integer"; value: number }
  | { type: "real"; value: number }
  | { type: "text"; value: string }
  | { type: "blob"; value: { byteLength: number } };

export interface TablePage {
  columns: string[];
  rows: TableCell[][];
  totalRows: number;
  offset: number;
  limit: number;
}
