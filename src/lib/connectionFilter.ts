// Home search — filters the saved-connections list by name, engine and host.
//
// The search box in App.svelte only binds its input and calls this module;
// everything that decides which saved connections stay visible lives here,
// pure, so it is unit-testable without a webview. Since KES-71 matching is
// fuzzy: the query must appear as a case-insensitive subsequence of one of the
// three fields, so 'bnc' finds 'bench dev'. Non-empty results are ordered
// most-recent-first by the recents list (the store keeps no per-connection
// timestamp — see adr-010-recents-store.md); a connection outside the recents
// list ranks after every recent one and keeps its habitual relative order. A
// blank query returns the input list unchanged (the same reference), so the
// grid falls back to the live list.
import type { ConnectionEntry } from "./types";

function isSubsequence(needle: string, haystack: string): boolean {
  const target = Array.from(needle);
  let index = 0;
  for (const ch of Array.from(haystack)) {
    if (index < target.length && ch === target[index]) index += 1;
  }
  return index === target.length;
}

function matches(connection: ConnectionEntry, needle: string): boolean {
  return (
    isSubsequence(needle, connection.name.toLowerCase()) ||
    isSubsequence(needle, connection.engine.toLowerCase()) ||
    isSubsequence(needle, connection.host.toLowerCase())
  );
}

function recencyRank(connection: ConnectionEntry, recents: ConnectionEntry[]): number {
  const found = recents.findIndex((recent) => recent.id === connection.id);
  return found === -1 ? recents.length : found;
}

/**
 * The saved connections matching `query` as a case-insensitive subsequence of
 * their name, engine or host, ordered most-recent-first by `recents` (the
 * store's most-recent-first list); matches outside `recents` follow in the
 * input order. A blank query returns `connections` itself; the input list is
 * never mutated.
 */
export function filterConnections(
  connections: ConnectionEntry[],
  query: string,
  recents: ConnectionEntry[] = [],
): ConnectionEntry[] {
  const needle = query.trim().toLowerCase();
  if (needle === "") return connections;
  return connections
    .filter((connection) => matches(connection, needle))
    .sort((a, b) => recencyRank(a, recents) - recencyRank(b, recents));
}
