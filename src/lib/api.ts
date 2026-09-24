// Typed wrappers around the KES-3 Tauri commands (src-tauri/src/config.rs).
import { invoke } from "@tauri-apps/api/core";
import type { ConnectionEntry, ConnectionTestInfo } from "./types";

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

/** Normalize a rejected invoke into a readable message. */
export function describeInvokeError(err: unknown): string {
  if (err instanceof Error) return err.message;
  return String(err);
}