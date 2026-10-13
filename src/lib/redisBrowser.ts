/**
 * Pure logic for the Redis workspace: cursor pagination, filtering, selection,
 * type-aware formatting and the edit operations each type offers. No Svelte,
 * no Tauri, no DOM — only the types the workspace shares with the backend.
 */
import type {
  RedisScalar,
  RedisScanKey,
  RedisScanPage,
  RedisScanRequest,
  RedisInspectRequest,
  RedisInspectPage,
  RedisValueView,
  RedisValueViewKind,
  RedisEditActionKind,
  RedisEditRequest,
  RedisEditResult,
} from "./types";

/** Default page size the backend caps at 100; hard cap is 500. */
export const REDIS_PAGE_DEFAULT = 100;
export const REDIS_PAGE_MAX = 500;

/** Build a `scan_keys` request from the current UI state. */
export function buildScanRequest(
  cursor: string | null,
  limit: number,
  pattern: string,
  keyType: string,
): RedisScanRequest {
  const req: RedisScanRequest = {};
  if (cursor) req.cursor = cursor;
  if (limit !== REDIS_PAGE_DEFAULT) req.limit = Math.min(Math.max(limit, 1), REDIS_PAGE_MAX);
  if (pattern.trim()) req.match = pattern.trim();
  if (keyType.trim()) req.type = keyType.trim();
  return req;
}

/** The next cursor to continue from, or `null` when the scan is done. */
export function nextCursor(page: RedisScanPage): string | null {
  return page.done ? null : page.nextCursor;
}

/** Whether the current page has more pages after it. */
export function hasMore(page: RedisScanPage): boolean {
  return !page.done && page.nextCursor !== null;
}

/** A key row is "missing" when its TTL is -2 (expired/deleted). */
export function isMissing(key: RedisScanKey): boolean {
  return key.ttl === -2;
}

/** The display label for a key's TTL. */
export function ttlLabel(ttl: number): string {
  if (ttl === -1) return "no expiry";
  if (ttl === -2) return "expired";
  if (ttl < 60) return `${ttl}s`;
  if (ttl < 3600) return `${Math.floor(ttl / 60)}m ${ttl % 60}s`;
  const h = Math.floor(ttl / 3600);
  const m = Math.floor((ttl % 3600) / 60);
  return `${h}h ${m}m`;
}

/** Build an `inspect_key` request for a key selected from the list. */
export function buildInspectRequest(
  key: RedisScanKey,
  cursor: string | null,
  limit: number,
): RedisInspectRequest {
  return {
    key: key.key,
    cursor: cursor ?? undefined,
    limit: limit !== REDIS_PAGE_DEFAULT ? Math.min(Math.max(limit, 1), REDIS_PAGE_MAX) : undefined,
  };
}

/** Human-readable type name for a `RedisValueView`. */
export function viewKindLabel(view: RedisValueView): string {
  switch (view.kind) {
    case "missing":
      return "missing";
    case "scalar":
      return "string";
    case "hash":
      return "hash";
    case "list":
      return "list";
    case "set":
      return "set";
    case "zset":
      return "sorted set";
    case "stream":
      return "stream";
  }
}

/** Whether a view is a collection (paginated) or a single scalar. */
export function isCollection(view: RedisValueView): boolean {
  return view.kind !== "scalar" && view.kind !== "missing";
}

/** The total number of elements in a collection view. */
export function collectionTotal(view: RedisValueView): number {
  switch (view.kind) {
    case "hash":
      return view.total;
    case "list":
      return view.total;
    case "set":
      return view.total;
    case "zset":
      return view.total;
    case "stream":
      return view.total;
    default:
      return 0;
  }
}

/** The page's elements for rendering. */
export function collectionElements(view: RedisValueView): readonly unknown[] {
  switch (view.kind) {
    case "hash":
      return view.entries;
    case "list":
      return view.items;
    case "set":
      return view.members;
    case "zset":
      return view.members;
    case "stream":
      return view.entries;
    default:
      return [];
  }
}

/** Format a scalar for display (text, nil, or binary preview). */
export function formatScalar(scalar: RedisScalar): string {
  switch (scalar.kind) {
    case "nil":
      return "(nil)";
    case "text":
      return scalar.text;
    case "binary":
      return `<binary: ${scalar.byteLength} bytes>${scalar.truncated ? " (truncated)" : ""}`;
  }
}

/** Hex view for the value panel; empty for non-binary scalars. */
export function formatScalarHex(scalar: RedisScalar): string {
  if (scalar.kind !== "binary") return "";
  return `${scalar.hex}${scalar.truncated ? "…" : ""}`;
}

/** Format a scalar for the CLI output channel. */
export function formatScalarCli(scalar: RedisScalar): string {
  switch (scalar.kind) {
    case "nil":
      return "(nil)";
    case "text":
      return scalar.text;
    case "binary":
      return `<binary ${scalar.byteLength} bytes ${formatScalarHex(scalar)}>`;
  }
}

/** Find the anchor value for a hash field inside the currently loaded page (or
 *  `null` when the field is not present, i.e. creation). Accepts either a full
 *  inspect page or a value view. */
export function hashFieldAnchor(
  pageOrView: RedisInspectPage | RedisValueView | null | undefined,
  field: string,
): RedisScalar | null {
  const view =
    pageOrView && "view" in (pageOrView as RedisInspectPage)
      ? (pageOrView as RedisInspectPage).view
      : (pageOrView as RedisValueView | null | undefined);
  if (!view || view.kind !== "hash") return null;
  for (const entry of (view as Extract<RedisValueView, { kind: "hash" }>).entries) {
    if (scalarToText(entry.field) === field) return entry.value;
  }
  return null;
}

function scalarToText(scalar: RedisScalar): string {
  if (scalar.kind === "text") return scalar.text;
  if (scalar.kind === "binary") return scalar.hex;
  return "";
}

/** The next cursor for a collection view, or `null` when done. */
export function viewNextCursor(page: RedisInspectPage): string | null {
  return page.done ? null : page.nextCursor;
}

/** Whether a collection view has more pages. */
export function viewHasMore(page: RedisInspectPage): boolean {
  return !page.done && page.nextCursor !== null;
}

/** The edit actions available for a given value view kind. */
export function availableEditActions(viewKind: RedisValueViewKind): RedisEditActionKind[] {
  switch (viewKind) {
    case "missing":
      return ["setString", "delete"];
    case "scalar":
      return ["setString", "expire", "persist", "delete"];
    case "hash":
      return ["setField", "deleteField", "expire", "persist", "delete"];
    case "list":
      return ["setListItem", "appendItem", "removeListItem", "expire", "persist", "delete"];
    case "set":
      return ["addMember", "removeMember", "expire", "persist", "delete"];
    case "zset":
      return ["addMember", "removeMember", "expire", "persist", "delete"];
    case "stream":
      return ["expire", "persist", "delete"];
  }
}

/** Whether an action requires a confirmation dialog. */
export function actionRequiresConfirm(action: RedisEditActionKind): boolean {
  return action === "delete" || action === "expire" || action === "persist";
}

/** Build a `SetString` edit action. */
export function makeSetString(
  key: RedisScalar,
  value: string,
  anchor: RedisScalar | null,
): RedisEditRequest {
  return {
    key,
    action: { action: "setString", value, anchor: anchor ?? undefined },
  };
}

/** Build a `SetField` edit action. */
export function makeSetField(
  key: RedisScalar,
  field: RedisScalar,
  value: string,
  anchor: RedisScalar | null,
): RedisEditRequest {
  return {
    key,
    action: { action: "setField", field, value, anchor: anchor ?? undefined },
  };
}

/** Build a `DeleteField` edit action. */
export function makeDeleteField(
  key: RedisScalar,
  field: RedisScalar,
  anchor: RedisScalar,
): RedisEditRequest {
  return { key, action: { action: "deleteField", field, anchor } };
}

/** Build a `SetListItem` edit action. */
export function makeSetListItem(
  key: RedisScalar,
  index: number,
  value: string,
  anchor: RedisScalar,
): RedisEditRequest {
  return { key, action: { action: "setListItem", index, value, anchor } };
}

/** Build an `AppendItem` edit action. */
export function makeAppendItem(key: RedisScalar, value: string): RedisEditRequest {
  return { key, action: { action: "appendItem", value } };
}

/** Build a `RemoveListItem` edit action. */
export function makeRemoveListItem(
  key: RedisScalar,
  index: number,
  anchor: RedisScalar,
): RedisEditRequest {
  return { key, action: { action: "removeListItem", index, anchor } };
}

/** Build an `AddMember` edit action (set or zset). */
export function makeAddMember(
  key: RedisScalar,
  member: RedisScalar,
  score: string | null,
): RedisEditRequest {
  return {
    key,
    action: { action: "addMember", member, score: score ?? undefined },
  };
}

/** Build a `RemoveMember` edit action. */
export function makeRemoveMember(
  key: RedisScalar,
  member: RedisScalar,
  anchor: RedisScalar | null,
): RedisEditRequest {
  return {
    key,
    action: { action: "removeMember", member, anchor: anchor ?? undefined },
  };
}

/** Build an `Expire` edit action. */
export function makeExpire(key: RedisScalar, seconds: number): RedisEditRequest {
  return { key, action: { action: "expire", seconds } };
}

/** Build a `Persist` edit action. */
export function makePersist(key: RedisScalar): RedisEditRequest {
  return { key, action: { action: "persist" } };
}

/** Build a `Delete` edit action. */
export function makeDelete(key: RedisScalar): RedisEditRequest {
  return { key, action: { action: "delete" } };
}

/** Whether the edit result indicates the key is now missing. */
export function editResultIsMissing(result: RedisEditResult): boolean {
  return result.page.view.kind === "missing";
}

/** The TTL label from an edit result's page. */
export function editResultTtl(result: RedisEditResult): string {
  return ttlLabel(result.page.ttl);
}

/** Parse a CLI command line into tokens (mirrors the Rust parser). */
export function parseCliCommand(line: string): string[] {
  const trimmed = line.trim();
  if (!trimmed) return [];
  const tokens: string[] = [];
  let current = "";
  let hasToken = false;
  const chars = [...trimmed];
  let i = 0;

  while (i < chars.length) {
    const ch = chars[i];
    if (ch === " " || ch === "\t" || ch === "\r" || ch === "\n") {
      if (hasToken) {
        tokens.push(current);
        current = "";
        hasToken = false;
      }
      i++;
    } else if (ch === "\\") {
      i++;
      if (i >= chars.length) throw new Error("Redis command ends with a dangling backslash");
      current += chars[i];
      hasToken = true;
      i++;
    } else if (ch === "'") {
      i++;
      while (i < chars.length) {
        const c = chars[i];
        if (c === "\\" && i + 1 < chars.length && chars[i + 1] === "'") {
          current += "'";
          i += 2;
        } else if (c === "'") {
          i++;
          break;
        } else {
          current += c;
          i++;
        }
      }
      if (i > chars.length || chars[i - 1] !== "'") {
        throw new Error("Redis command has an unterminated single quote");
      }
      hasToken = true;
    } else if (ch === '"') {
      i++;
      while (i < chars.length) {
        const c = chars[i];
        if (c === "\\") {
          i++;
          if (i >= chars.length) throw new Error("Redis command ends with a dangling backslash");
          current += chars[i];
          i++;
        } else if (c === '"') {
          i++;
          break;
        } else {
          current += c;
          i++;
        }
      }
      if (i > chars.length || chars[i - 1] !== '"') {
        throw new Error("Redis command has an unterminated double quote");
      }
      hasToken = true;
    } else {
      current += ch;
      hasToken = true;
      i++;
    }
  }

  if (hasToken) tokens.push(current);
  return tokens;
}

/** Whether a CLI command is one that requires confirmation. */
export function cliRequiresConfirm(tokens: string[]): boolean {
  if (tokens.length === 0) return false;
  const cmd = tokens[0].toUpperCase();
  return cmd === "FLUSHALL" || cmd === "FLUSHDB";
}
/** Merge a "Load more" inspect page into the previous one, appending the
 * collection's elements while preserving scalar/missing tails. */
export function mergeInspectPage(
  previous: RedisInspectPage,
  next: RedisInspectPage,
): RedisInspectPage {
  if (next.view.kind === "missing" || previous.view.kind !== next.view.kind) {
    return next;
  }
  const kind = next.view.kind;
  let view: RedisValueView = next.view;
  if (kind === "hash") {
    const prev = previous.view as Extract<RedisValueView, { kind: "hash" }>;
    const nxt = next.view as Extract<RedisValueView, { kind: "hash" }>;
    view = { ...nxt, entries: [...prev.entries, ...nxt.entries] };
  } else if (kind === "list") {
    const prev = previous.view as Extract<RedisValueView, { kind: "list" }>;
    const nxt = next.view as Extract<RedisValueView, { kind: "list" }>;
    view = { ...nxt, items: [...prev.items, ...nxt.items] };
  } else if (kind === "set") {
    const prev = previous.view as Extract<RedisValueView, { kind: "set" }>;
    const nxt = next.view as Extract<RedisValueView, { kind: "set" }>;
    view = { ...nxt, members: [...prev.members, ...nxt.members] };
  } else if (kind === "zset") {
    const prev = previous.view as Extract<RedisValueView, { kind: "zset" }>;
    const nxt = next.view as Extract<RedisValueView, { kind: "zset" }>;
    view = { ...nxt, members: [...prev.members, ...nxt.members] };
  } else if (kind === "stream") {
    const prev = previous.view as Extract<RedisValueView, { kind: "stream" }>;
    const nxt = next.view as Extract<RedisValueView, { kind: "stream" }>;
    view = { ...nxt, entries: [...prev.entries, ...nxt.entries] };
  }
  return { ...next, view };
}
