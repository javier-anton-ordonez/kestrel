// Typed wrappers around the Tauri commands: connection management
// (src-tauri/src/config.rs), the schema command, the bounded data-grid page
// command, the three row-writing commands and the language-server commands
// (src-tauri/src/lsp/bridge.rs).
import { invoke } from "@tauri-apps/api/core";
import type {
  ConnectionEntry,
  ConnectionTestInfo,
  DeleteRowsRequest,
  ExportResult,
  FileFormat,
  GridExportRequest,
  HistoryEntry,
  ImportPreview,
  ImportRequest,
  ImportSummary,
  InsertRowRequest,
  QueryContent,
  QueryNode,
  QueryNodeKind,
  QueryRun,
  SchemaTree,
  TableExportRequest,
  TablePage,
  TablePageRequest,
  UpdateRowRequest,
  RedisEditRequest,
  RedisEditResult,
  RedisInspectPage,
  RedisInspectRequest,
  RedisScanPage,
  RedisScanRequest,
  VaultMethod,
  VaultStatus,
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

/** Import a connection from a JSON file the user picked; resolves with the
 *  persisted entry (fresh uuid). Backend: `config::import_connection`. */
export function importConnection(path: string): Promise<ConnectionEntry> {
  return invoke("import_connection", { path });
}

/** The recently opened connections, most-recent-first. The backend caps the
 *  list, drops repeats and skips an id with no saved connection. */
export function listRecents(): Promise<ConnectionEntry[]> {
  return invoke("list_recents");
}

/** Mark a connection as just opened: it moves to the front of Recents.
 *  Resolves with the list as it now stands. */
export function touchRecent(id: string): Promise<ConnectionEntry[]> {
  return invoke("touch_recent", { id });
}

/** Credential-vault status: method, lock state, pending migration, the ids
 *  holding a secret, and any session error (e.g. a dead keychain). */
export function vaultStatus(): Promise<VaultStatus> {
  return invoke("vault_status");
}

/** The storage methods this session can really offer — the keychain is
 *  probed, so a machine without one never sees the option. */
export function vaultAvailableMethods(): Promise<VaultMethod[]> {
  return invoke("vault_available_methods");
}

/** Open the master-password store. Rejects with a `VaultFailure`. */
export function vaultUnlock(password: string): Promise<void> {
  return invoke("vault_unlock", { password });
}

/** Drop the derived key and every secret from memory. */
export function vaultLock(): Promise<void> {
  return invoke("vault_lock");
}

/** Seal a fresh master password; refused while one already exists. */
export function vaultSetMasterPassword(password: string): Promise<void> {
  return invoke("vault_set_master_password", { password });
}

/** Switch storage method, moving the stored secrets with it. The master
 *  password is only needed when the target method does not have one yet. */
export function vaultSetMethod(
  method: VaultMethod,
  masterPassword?: string,
): Promise<void> {
  return invoke("vault_set_method", {
    method,
    masterPassword: masterPassword ?? null,
  });
}

/** Move every plaintext password out of `connections.json` into the vault.
 *  Resolves with how many were moved (0 when there was nothing to do). */
export function vaultMigrate(): Promise<number> {
  return invoke("vault_migrate");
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

/** Every folder and saved query of a connection, as flat relative paths. */
export function listQueries(connectionId: string): Promise<QueryNode[]> {
  return invoke("list_queries", { connectionId });
}

/** The text of one saved query. */
export function readQuery(connectionId: string, path: string): Promise<QueryContent> {
  return invoke("read_query", { connectionId, path });
}

/** Write a query's text, creating it when it is new. */
export function saveQuery(
  connectionId: string,
  path: string,
  content: string,
): Promise<QueryNode> {
  return invoke("save_query", { connectionId, path, content });
}

/** Create an empty folder or an empty query. */
export function createQueryNode(
  connectionId: string,
  parent: string,
  name: string,
  kind: QueryNodeKind,
): Promise<QueryNode> {
  return invoke("create_query_node", { connectionId, parent, name, kind });
}

/** Rename a folder or a query where it is. */
export function renameQueryNode(
  connectionId: string,
  path: string,
  name: string,
): Promise<QueryNode> {
  return invoke("rename_query_node", { connectionId, path, name });
}

/** Move a folder or a query under another folder of the same connection. */
export function moveQueryNode(
  connectionId: string,
  path: string,
  newParent: string,
): Promise<QueryNode> {
  return invoke("move_query_node", { connectionId, path, newParent });
}

/** Delete a query, or a folder with its contents. */
export function deleteQueryNode(connectionId: string, path: string): Promise<void> {
  return invoke("delete_query_node", { connectionId, path });
}

/** Run a SQL script against a connection. The backend splits it into
 *  statements, stops at the first one that fails and reports the line where it
 *  began, so `onlyLine` is a line number (1-based) and not a flag. */
export function runQuery(
  config: ConnectionEntry,
  sql: string,
  onlyLine: number | null,
): Promise<QueryRun> {
  return invoke("run_query", { config, sql, onlyLine });
}

/** Fetch one further block of a statement a previous run produced. The
 *  statement named by `line` is re-executed windowed at `QUERY_PAGE_SIZE` rows
 *  from `offset`, and — unlike `runQuery` — nothing is recorded in history:
 *  paging is navigation inside an answer the user already has. */
export function runQueryPage(
  config: ConnectionEntry,
  sql: string,
  line: number,
  offset: number,
): Promise<QueryRun> {
  return invoke("run_query_page", { config, sql, line, offset });
}

/** The recorded runs of one connection, newest first. The backend records every
 *  `run_query` answer, so the list only needs re-reading after a run. */
export function listHistory(connectionId: string): Promise<HistoryEntry[]> {
  return invoke("list_history", { connectionId });
}

/** Remove one history entry by id (idempotent). */
export function deleteHistoryEntry(entryId: string): Promise<void> {
  return invoke("delete_history_entry", { entryId });
}

/** Run a Python script with the active connection already mounted. The script
 *  carries no setup of its own — the backend injects `kestrel` and, when
 *  `connection` is given, `db` — so every run re-mounts the context of the
 *  connection it is sent, without the file ever changing. */
export function runPythonScript(
  script: string,
  connection: ConnectionEntry | null,
): Promise<void> {
  return invoke("run_python_script", { script, connection });
}

/** Ask the Python runner to kill the current script; false when none runs. */
export function stopPython(): Promise<boolean> {
  return invoke("stop_python");
}

/** The four states the editor's status line can paint: a live session, a server
 *  that was not started (or was ended), one that died or failed to start, and
 *  nothing to start at all. `server` names the program and `reason` says why the
 *  state is not `running`; both are absent when there is nothing to say. */
export interface LspStatus {
  state: "running" | "stopped" | "gone" | "noServer";
  server?: string | null;
  reason?: string | null;
}

/** One completion answer, split by source: `own` are Kestrel's items (typed
 *  `label`/`kind`/`detail`) and `server` the language server's items exactly as
 *  it sent them. */
export interface LspReply {
  status: LspStatus;
  own: unknown[];
  server: unknown[];
}

/** Open (or re-open) a document in the server of its language, starting it when
 *  it is not up yet; resolves with the status the editor should paint. */
export function lspOpen(language: string, uri: string, text: string): Promise<LspStatus> {
  return invoke("lsp_open", { language, uri, text });
}

/** The completion items at a position: Kestrel's own and, when there is a
 *  server, the server's, each kept in its own list for the frontend to merge. */
export function lspCompletion(
  language: string,
  uri: string,
  text: string,
  line: number,
  character: number,
): Promise<LspReply> {
  return invoke("lsp_completion", { language, uri, text, line, character });
}

/** Close a document in the server and forget its text. */
export function lspClose(language: string, uri: string): Promise<void> {
  return invoke("lsp_close", { language, uri });
}

/** End the language server of a language, child included. */
export function lspStop(language: string): Promise<void> {
  return invoke("lsp_stop", { language });
}

/** Bind the editor to the active connection (what Kestrel's own SQL completion
 *  reads), or unbind it with `null`. */
export function lspBind(
  binding: { connection: ConnectionEntry; catalog?: string | null; schema?: string | null } | null,
): Promise<void> {
  return invoke("lsp_bind", { binding });
}

/** Write the rows the webview holds (a grid page or a query result) to
 *  `<config dir>/exports/`, resolving with the absolute path it wrote. */
export function exportGrid(request: GridExportRequest): Promise<ExportResult> {
  return invoke("export_grid", { request });
}

/** Read a whole table back through bounded pages and write it out, keeping
 *  the grid's sort/filter when given. */
export function exportTable(
  config: ConnectionEntry,
  request: TableExportRequest,
): Promise<ExportResult> {
  return invoke("export_table", { config, request });
}

/** Parse a file's text without writing anything, for the mapping UI. */
export function previewImport(format: FileFormat, content: string): Promise<ImportPreview> {
  return invoke("preview_import", { format, content });
}

/** Insert a file's rows through the grid's write path, one row at a time. */
export function importRows(
  config: ConnectionEntry,
  request: ImportRequest,
): Promise<ImportSummary> {
  return invoke("import_rows", { config, request });
}

/** Scan one bounded page of keys for a connection. */
export function scanKeys(
  config: ConnectionEntry,
  request: RedisScanRequest,
): Promise<RedisScanPage> {
  return invoke("scan_keys", { config, request });
}

/** Inspect one key's typed value, one bounded page at a time. */
export function inspectKey(
  config: ConnectionEntry,
  request: RedisInspectRequest,
): Promise<RedisInspectPage> {
  return invoke("inspect_key", { config, request });
}

/** Apply one edit to a key and resolve with the server's re-read page. */
export function editKey(
  config: ConnectionEntry,
  request: RedisEditRequest,
): Promise<RedisEditResult> {
  return invoke("edit_key", { config, request });
}

/** Normalize a rejected invoke into a readable message. A rejected command
 *  carries either a string or, for the vault (KES-13), the serialized
 *  `VaultError` pair — the message alone is what the user should read. */
export function describeInvokeError(err: unknown): string {
  if (err instanceof Error) return err.message;
  if (err && typeof err === "object" && "message" in err) {
    const message = (err as { message: unknown }).message;
    if (typeof message === "string") return message;
  }
  return String(err);
}
