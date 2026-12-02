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
  import QueryExplorer from "../QueryExplorer.svelte";
  import CodeEditor from "../CodeEditor.svelte";
  import QueryResults from "../QueryResults.svelte";
  import { describeInvokeError, getSchema, lspBind, runQuery, saveQuery } from "../../api";
  import { sqlLanguage } from "../../sqlLanguage";
  import type { QueryRun, SchemaTree } from "../../types";
  import type { WorkspaceProps } from "../../workspaces.svelte";

  let { connection, entry }: WorkspaceProps = $props();

  let open = $state<{ path: string; content: string; saved: string } | null>(null);
  let saving = $state(false);
  let error = $state<string | null>(null);
  let running = $state(false);
  let run = $state<QueryRun | null>(null);
  let failure = $state<{ line: number; column: number } | null>(null);
  let activeSet = $state(0);
  let schema = $state<SchemaTree | null>(null);

  /** A query just created arrives empty, and the pane opens it for writing. */
  function opened(query: { path: string; content: string }) {
    open = { ...query, saved: query.content };
    error = null;
    run = null;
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

  async function execute(onlyLine: number | null) {
    if (running || open === null) return;
    running = true;
    error = null;
    failure = null;
    const sql = open.content;
    try {
      const answer = await runQuery(connection, sql, onlyLine);
      run = answer;
      activeSet = answer.sets.length > 0 ? answer.sets.length - 1 : 0;
      if (answer.failure !== null) {
        failure = { line: answer.failure.line, column: answer.failure.column };
        error = answer.failure.message;
      }
    } catch (err) {
      // A transport failure (the connection is gone, the engine refused the
      // socket) arrives here instead of as a failed statement, and it says
      // nothing about a line.
      error = describeInvokeError(err);
      run = null;
    } finally {
      running = false;
    }
  }
</script>

<section class="workspace" aria-label={`${entry.label} · ${connection.name}`}>
  <QueryExplorer {connection} onOpen={opened} extension="sql" />
  <div class="editor-pane">
    {#if open === null}
      <div class="editor-empty">
        <p class="empty-title">No query open</p>
        <p class="empty-copy">
          Pick a saved query in the explorer, or create one, to write and run it here.
        </p>
      </div>
    {:else}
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
      {#if error !== null}
        <p class="editor-error" role="alert">
          {#if failure !== null}
            <span class="editor-error-where">Line {failure.line}, column {failure.column}</span>
          {/if}
          {error}
        </p>
      {/if}
      <div class="editor-body">
        <CodeEditor
          language={sqlLanguage}
          label="SQL script"
          hint="Ctrl/⌘+Enter runs the script, Ctrl/⌘+Shift+Enter the statement on this line. Escape leaves insert mode; Tab indents while inserting and moves the focus out of the editor in normal mode."
          text={open.content}
          {schema}
          {running}
          lsp={lspDocument}
          onText={(next) => {
            if (open !== null) open = { ...open, content: next };
          }}
          onRun={(onlyLine) => void execute(onlyLine)}
        />
        <QueryResults
          sets={run?.sets ?? []}
          active={activeSet}
          context={open.path}
          onSelect={(index) => (activeSet = index)}
        />
      </div>
    {/if}
  </div>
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
</style>