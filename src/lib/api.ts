// Typed wrappers around the KES-3 Tauri commands (src-tauri/src/config.rs),
// the KES-4 schema command and the KES-5 bounded data-grid page command.
import { invoke } from "@tauri-apps/api/core";
import type {
  ConnectionEntry,
  ConnectionTestInfo,
  SchemaTree,
  TablePage,
  TablePageRequest,
} from "./types";

/** List all saved connections (in file order). */
export function listConnections(): Promise<ConnectionEntry[]> {
  return invoke("list_connections");
}

/** Create or update (by id) a connection; resolves with the persisted entry. */
export function saveConnection(config: ConnectionEntry): Promise<ConnectionEntry> {
  return invoke("save_connection", { config });
}

/** Delete a connection by id (idempotent). */
export function deleteConnection(id: string): Promise<void> {
  return invoke("delete_connection", { id });
}

/** Test a connection against its engine; resolves with engine metadata. */
export function testConnection(config: ConnectionEntry): Promise<ConnectionTestInfo> {
  return invoke("test_connection", { config });
}

/** KES-4: introspect the schema of a saved connection (tables/views → columns,
 * PK/FKs/indexes). Runs on a blocking thread pool in Rust. */
export function getSchema(config: ConnectionEntry): Promise<SchemaTree> {
  return invoke("get_schema", { config });
}

/** KES-5: load one server-side sorted/filtered page. Blocking driver work is
 *  moved to Rust's blocking pool, and the response is capped in the backend. */
export function getTablePage(
  config: ConnectionEntry,
  request: TablePageRequest,
): Promise<TablePage> {
  return invoke("get_table_page", { config, request });
}

/** Normalize a rejected invoke into a readable message. */
export function describeInvokeError(err: unknown): string {
  if (err instanceof Error) return err.message;
  return String(err);
}