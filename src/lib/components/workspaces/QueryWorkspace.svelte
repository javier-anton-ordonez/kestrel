<script lang="ts">
  // SQL workspace: the saved-query explorer on the left, the query's text and the
  // editor that runs it on the right (KES-7).
  //
  // A query the user opens arrives here as a path and its text, which is all the
  // explorer knows: reading the file is the store's job, so the panel never holds
  // content it did not ask for, and this pane never fetches anything to show what
  // was clicked.
  //
  // Running is the workspace's job and not the editor's: the editor owns the text
  // and says which line the caret is on, and it is here that the run is asked for,
  // because the run is a statement about the connection and not about a widget.
  //
  // The history panel on the right lists what this connection has run, newest
  // first, straight from the store, and re-runs an entry through the same path a
  // normal run takes: rows and failure land in the same grid and banner whether
  // or not a query is open in the editor.
  import QueryExplorer from "../QueryExplorer.svelte";
  import CodeEditor from "../CodeEditor.svelte";
  import QueryResults from "../QueryResults.svelte";
  import LineIcon from "../LineIcon.svelte";
  import NoticeBanner from "../NoticeBanner.svelte";
  import {
    deleteHistoryEntry,
    describeInvokeError,
    exportGrid,
    getSchema,
    listHistory,
    lspBind,
    runQuery,
    runQueryPage,
    saveQuery,
  } from "../../api";
  import {
    buildGridExportRequest,
    errorFeedback,
    exportFeedback,
    type TransferNotice,
  } from "../../importExport";
  import { SQL_HELP } from "../../editorHelp";
  import { historyPreview, historyRunsBadge, historyWhen } from "../../queryHistory";
  import { queryPageWithBlock } from "../../queryPage";
  import { sqlLanguage } from "../../sqlLanguage";
  import type { FileFormat, HistoryEntry, QueryRun, SchemaTree } from "../../types";
  import type { WorkspaceProps } from "../../workspaces.svelte";

  let { connection, entry }: WorkspaceProps = $props();

  let open = $state<{ path: string; content: string; saved: string } | null>(null);
  let saving = $state(false);
  let error = $state<string | null>(null);
  let running = $state(false);
  let run = $state<QueryRun | null>(null);
  let runSql = $state<string | null>(null);
  let failure = $state<{ line: number; column: number } | null>(null);
  let activeSet = $state(0);
  let schema = $state<SchemaTree | null>(null);
  let history = $state<HistoryEntry[]>([]);
  let exporting = $state(false);
  let exportNotice = $state<TransferNotice | null>(null);

  const exportable = $derived(
    run !== null && (run.sets[activeSet]?.columns.length ?? 0) > 0,
  );
  const exportContext = $derived(open?.path ?? "history");

  /** A query just created arrives empty, and the pane opens it for writing. */
  function opened(query: { path: string; content: string }) {
    open = { ...query, saved: query.content };
    error = null;
    run = null;
    runSql = null;
    failure = null;
  }

  const dirty = $derived(open !== null && open.content !== open.saved);

  /**
   * The document the editor is editing, as the language server names it: the
   * query's path inside this connection's store. The store hands the pane that
   * path relative to the connection's folder, so there is no absolute file path
   * for the editor to give the server (ADR-014, step 7).
   */
  const lspDocument = $derived(
    open === null ? null : { language: "sql", uri: `kestrel://sql/${open.path}` },
  );

  async function save() {
    if (open === null || saving || !dirty) return;
    saving = true;
    error = null;
    const { path, content } = open;
    try {
      await saveQuery(connection.id, path, content);
      // The saved text becomes the one the store holds, so the dirty mark clears
      // only once the write is known to have landed.
      open = { ...open, saved: content };
    } catch (err) {
      // The typed text stays on screen and unsaved: a failed write must not cost
      // the user what they wrote.
      error = describeInvokeError(err);
    } finally {
      saving = false;
    }
  }

  // The completion popup offers the tables and columns of this connection, and a
  // connection that cannot be introspected costs the popup its schema offers, not
  // the script the user is writing.
  $effect(() => {
    let live = true;
    void lspBind({ connection }).catch(() => undefined);
    void getSchema(connection)
      .then((tree) => {
        if (live) schema = tree;
      })
      .catch(() => {
        if (live) schema = null;
      });
    return () => {
      live = false;
      schema = null;
      void lspBind(null).catch(() => undefined);
    };
  });

  let loadedHistoryConnection: string | null = null;
  let historyVersion = 0;

  $effect(() => {
    const id = connection.id;
    if (id === loadedHistoryConnection) return;
    loadedHistoryConnection = id;
    history = [];
    void loadHistory(id);
  });

  /**
   * The active connection's runs as the store holds them, newest first. The
   * version discards a read that a newer one — another run, another connection —
   * has already superseded, so a slow answer can never land on the wrong panel.
   */
  async function loadHistory(id: string) {
    const version = ++historyVersion;
    try {
      const entries = await listHistory(id);
      if (version !== historyVersion) return;
      history = entries;
    } catch {
      if (version !== historyVersion) return;
      history = [];
    }
  }

  /**
   * The run the editor and the history panel share: `sql` is what executes, and
   * the answer — rows or a failure — lands in the same state a normal execution
   * uses. A transport failure (the connection is gone, the engine refused the
   * socket) arrives here instead of as a failed statement, and it says nothing
   * about a line.
   */
  async function runText(sql: string, onlyLine: number | null) {
    if (running) return;
    running = true;
    error = null;
    failure = null;
    try {
      const answer = await runQuery(connection, sql, onlyLine);
      runSql = sql;
      run = answer;
      activeSet = answer.sets.length > 0 ? answer.sets.length - 1 : 0;
      if (answer.failure !== null) {
        failure = { line: answer.failure.line, column: answer.failure.column };
        error = answer.failure.message;
      }
    } catch (err) {
      error = describeInvokeError(err);
      run = null;
      runSql = null;
    } finally {
      running = false;
      void loadHistory(connection.id);
    }
  }

  async function execute(onlyLine: number | null) {
    if (open === null) return;
    await runText(open.content, onlyLine);
  }

  /**
   * Another block of the statement on screen: the same script, the line the set
   * came from, a window further in. The block swaps into the set it belongs to
   * and nothing is recorded — paging is navigation inside an answer the user
   * already has, not one more run.
   */
  async function page(offset: number) {
    const current = run;
    const setIndex = activeSet;
    const target = current?.sets[setIndex];
    if (current === null || runSql === null || target === undefined) return;
    try {
      const answer = await runQueryPage(connection, runSql, target.line, offset);
      const block = answer.sets[0];
      if (block === undefined || run !== current) return;
      run = queryPageWithBlock(current, setIndex, block);
    } catch (err) {
      error = describeInvokeError(err);
    }
  }

  async function removeEntry(item: HistoryEntry) {
    try {
      await deleteHistoryEntry(item.id);
    } catch {
      return;
    }
    history = history.filter((kept) => kept.id !== item.id);
  }

  /** Writes the active result set to a file; the notice says where it landed. */
  async function runExport(format: FileFormat) {
    const set = run?.sets[activeSet] ?? null;
    if (exporting || set === null || set.columns.length === 0) return;
    exporting = true;
    exportNotice = null;
    try {
      const result = await exportGrid(
        buildGridExportRequest(format, exportContext, set.columns, set.rows),
      );
      exportNotice = exportFeedback(result);
    } catch (err) {
      exportNotice = errorFeedback(err);
    } finally {
      exporting = false;
    }
  }
</script>

<section class="workspace" aria-label={`${entry.label} · ${connection.name}`}>
  {#snippet exportActions()}
    <span class="export-group">
      <button
        class="btn btn-secondary"
        type="button"
        onclick={() => void runExport("csv")}
        disabled={exporting || !exportable}
        title="Export this result set to CSV"
      >
        Export CSV
      </button>
      <button
        class="btn btn-secondary"
        type="button"
        onclick={() => void runExport("json")}
        disabled={exporting || !exportable}
        title="Export this result set to JSON"
      >
        Export JSON
      </button>
    </span>
  {/snippet}
  <QueryExplorer {connection} onOpen={opened} extension="sql" />
  <div class="editor-pane">
    {#if open === null && run === null && error === null}
      <div class="editor-empty">
        <p class="empty-title">No query open</p>
        <p class="empty-copy">
          Pick a saved query in the explorer, or create one, to write and run it here.
        </p>
      </div>
    {:else}
      {#if open !== null}
        <header class="editor-head">
          <span class="editor-name">{open.path}</span>
          {#if dirty}<span class="editor-dirty" title="Unsaved changes">Unsaved</span>{/if}
          <button
            class="btn btn-secondary"
            type="button"
            disabled={!dirty || saving}
            onclick={() => void save()}
          >
            {saving ? "Saving…" : "Save"}
          </button>
          <button
            class="btn btn-primary"
            type="button"
            disabled={running}
            title="Run the whole script (Ctrl/⌘+Enter)"
            onclick={() => void execute(null)}
          >
            {running ? "Running…" : "Run"}
          </button>
        </header>
      {/if}
      {#if error !== null}
        <p class="editor-error" role="alert">
          {#if failure !== null}
            <span class="editor-error-where">Line {failure.line}, column {failure.column}</span>
          {/if}
          {error}
        </p>
      {/if}
      <div class="editor-body">
        {#if open !== null}
          <CodeEditor
            language={sqlLanguage}
            label="SQL script"
            text={open.content}
            help={SQL_HELP}
            statusExtra={exportActions}
            {schema}
            {running}
            lsp={lspDocument}
            onText={(next) => {
              if (open !== null) open = { ...open, content: next };
            }}
            onRun={(onlyLine) => void execute(onlyLine)}
          />
        {/if}
        {#if exportNotice !== null}
          <div class="export-notice">
            <NoticeBanner notice={exportNotice} onDismiss={() => (exportNotice = null)} />
          </div>
        {/if}
        <QueryResults
          sets={run?.sets ?? []}
          active={activeSet}
          exportActions={open === null ? exportActions : undefined}
          onSelect={(index) => (activeSet = index)}
          onPage={page}
        />
      </div>
    {/if}
  </div>
  <aside class="history-panel" aria-label="History">
    <header class="history-head">
      <h2 class="history-title">History</h2>
    </header>
    {#if history.length === 0}
      <p class="history-note">No runs on this connection yet.</p>
    {:else}
      <ul class="history-list">
        {#each history as item (item.id)}
          {@const runsBadge = historyRunsBadge(item.runs)}
          <li class="history-item" class:is-failed={!item.ok}>
            <div class="history-line">
              <span class="history-when">{historyWhen(item.ranAtMs, Date.now())}</span>
              {#if runsBadge !== null}
                <span class="history-runs">{runsBadge}</span>
              {/if}
              {#if !item.ok}
                <span class="history-failed">Failed</span>
              {/if}
              <span class="history-actions">
                <button
                  class="icon-btn-sm history-run"
                  type="button"
                  title="Run again"
                  aria-label="Run again"
                  disabled={running}
                  onclick={() => void runText(item.sql, null)}
                >
                  <LineIcon name="play" size={14} />
                </button>
                <button
                  class="icon-btn-sm history-remove"
                  type="button"
                  title="Remove from history"
                  aria-label="Remove from history"
                  onclick={() => void removeEntry(item)}
                >
                  <LineIcon name="close" size={14} />
                </button>
              </span>
            </div>
            <span class="history-preview">{historyPreview(item.sql)}</span>
          </li>
        {/each}
      </ul>
    {/if}
  </aside>
</section>

<style>
  .workspace {
    display: flex;
    flex: 1;
    min-height: 0;
    min-width: 0;
  }

  .editor-pane {
    display: flex;
    flex: 1;
    min-width: 0;
    flex-direction: column;
  }

  .editor-head {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 12px;
    border-bottom: 1px solid var(--border);
  }

  .editor-name {
    flex: 1;
    font-weight: var(--font-weight-strong);
    font-size: var(--font-size-body);
  }

  .editor-dirty {
    color: var(--text-muted);
    font-size: var(--font-size-body);
  }

  .editor-error {
    display: flex;
    gap: 8px;
    margin: 0;
    padding: 8px 12px;
    color: var(--error-text);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
  }

  .editor-error-where {
    flex: none;
    color: var(--warning);
  }

  .editor-body {
    display: flex;
    flex: 1;
    min-height: 0;
    flex-direction: column;
    gap: 10px;
    padding: 10px 12px;
  }

  .export-group {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .export-group .btn {
    height: 24px;
    padding: 0 10px;
  }

  .export-notice {
    flex: none;
  }

  .editor-empty {
    display: flex;
    flex: 1;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 24px;
    text-align: center;
  }

  .empty-title {
    margin: 0;
    color: var(--text-primary);
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-strong);
  }

  .empty-copy {
    margin: 0;
    color: var(--text-muted);
    font-size: var(--font-size-body);
  }

  .history-panel {
    display: flex;
    flex-direction: column;
    width: 240px;
    min-width: 200px;
    border-left: 1px solid var(--border);
    overflow: hidden;
  }

  .history-head {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 12px;
    border-bottom: 1px solid var(--border);
  }

  .history-title {
    margin: 0;
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-strong);
  }

  .history-list {
    flex: 1;
    margin: 0;
    padding: 4px 0;
    list-style: none;
    overflow-y: auto;
  }

  .history-item {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 6px 10px;
  }

  .history-line {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .history-when {
    flex: 1;
    color: var(--text-muted);
    font-size: var(--font-size-small);
  }

  .history-runs {
    padding: 0 5px;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    color: var(--text-secondary);
    font-size: var(--font-size-small);
    font-weight: var(--font-weight-strong);
  }

  .history-failed {
    color: var(--error-text);
    font-size: var(--font-size-small);
  }

  .history-actions {
    display: flex;
    gap: 2px;
  }

  .history-preview {
    overflow: hidden;
    color: var(--text-primary);
    font-family: var(--font-code);
    font-size: var(--font-size-small);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .history-item.is-failed .history-preview {
    color: var(--error-text);
  }

  .history-note {
    margin: 0;
    padding: 12px;
    color: var(--text-muted);
    font-size: var(--font-size-body);
  }
</style>