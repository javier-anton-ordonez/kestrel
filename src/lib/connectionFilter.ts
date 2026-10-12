// Home search — filters the saved-connections list by name, engine and host.
//
// The search box in App.svelte only binds its input and calls this module;
// everything that decides which saved connections stay visible lives here,
// pure, so it is unit-testable without a webview. Matching is case-insensitive
// and applies anywhere in the string. A blank query returns the input list
// unchanged (the same reference), so the grid falls back to the live list.
import type { ConnectionEntry } from "./types";

/**
 * The saved connections whose name, engine or host contains `query`,
 * case-insensitively, in the order they were given. A blank query returns
 * `connections` itself; the input list is never mutated.
 */
export function filterConnections(
  connections: ConnectionEntry[],
  query: string,
): ConnectionEntry[] {
  const needle = query.trim().toLowerCase();
  if (needle === "") return connections;
  return connections.filter(
    (conn) =>
      conn.name.toLowerCase().includes(needle) ||
      conn.engine.toLowerCase().includes(needle) ||
      conn.host.toLowerCase().includes(needle),
  );
}