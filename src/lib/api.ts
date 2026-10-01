// Typed wrappers around the Tauri commands: connection management
// (src-tauri/src/config.rs), the schema command, the bounded data-grid page
// command and the three row-writing commands.
import { invoke } from "@tauri-apps/api/core";
import type {
  ConnectionEntry,
  ConnectionTestInfo,
  DeleteRowsRequest,
  InsertRowRequest,
  SchemaTree,
  TablePage,
  TablePageRequest,
  UpdateRowRequest,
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

/** Introspect the schema of a saved connection (tables/views → columns,
 * PK/FKs/indexes). Runs on a blocking thread pool in Rust. */
export function getSchema(config: ConnectionEntry): Promise<SchemaTree> {
  return invoke("get_schema", { config });
}

/** Load one server-side sorted/filtered page. Blocking driver work is
 *  moved to Rust's blocking pool, and the response is capped in the backend. */
export function getTablePage(
  config: ConnectionEntry,
  request: TablePageRequest,
): Promise<TablePage> {
  return invoke("get_table_page", { config, request });
}

/** Insert one row, resolving with the rows the engine says it inserted. */
export function insertRow(
  config: ConnectionEntry,
  request: InsertRowRequest,
): Promise<number> {
  return invoke("insert_row", { config, request });
}

/** Update the row the request anchors to, resolving with the rows affected. */
export function updateRow(
  config: ConnectionEntry,
  request: UpdateRowRequest,
): Promise<number> {
  return invoke("update_row", { config, request });
}

/** Delete the named rows, resolving with the rows the engine really removed. */
export function deleteRows(
  config: ConnectionEntry,
  request: DeleteRowsRequest,
): Promise<number> {
  return invoke("delete_rows", { config, request });
}

/** Normalize a rejected invoke into a readable message. */
export function describeInvokeError(err: unknown): string {
  if (err instanceof Error) return err.message;
  return String(err);
}