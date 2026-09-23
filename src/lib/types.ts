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