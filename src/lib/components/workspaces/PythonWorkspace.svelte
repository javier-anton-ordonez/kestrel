<!--
  Python workspace (KES-18): the saved `.py` explorer on the left, the script
  and the console that runs it on the right.

  The script carries no setup. The runner mounts `kestrel` and — only when it
  is sent a connection — `db`, so the same file runs against a different
  database by being sent with a different connection, and the file on disk
  never has to change. That is why Run sends `{ script, connection }` on every
  click instead of the workspace keeping a context of its own.

  Nothing here parses Python: `pythonLanguage.ts` colours and completes it,
  exactly as `sqlLanguage.ts` does for the SQL workspace.
-->
<script lang="ts">
  import { untrack } from "svelte";
  import CodeEditor from "../CodeEditor.svelte";
  import PythonConsole from "../python/PythonConsole.svelte";
  import QueryExplorer from "../QueryExplorer.svelte";
  import {
    describeInvokeError,
    getSchema,
    lspBind,
    runPythonScript,
    saveQuery,
    stopPython,
  } from "../../api";
  import { appendLine, type ConsoleLine } from "../../pythonConsole";
  import { pythonLanguageFor } from "../../pythonLanguage";
  import type { SchemaTree } from "../../types";
  import type { WorkspaceProps } from "../../workspaces.svelte";

  let { connection, entry }: WorkspaceProps = $props();

  let open = $state<{ path: string; content: string; saved: string } | null>(null);
  let saving = $state(false);
  let error = $state<string | null>(null);
  let running = $state(false);
  let lines = $state<ConsoleLine[]>([]);
  let schema = $state<SchemaTree | null>(null);

  const dirty = $derived(open !== null && open.content !== open.saved);

  /**
   * The document the editor is editing, as the language server names it: the
   * script's path inside this connection's store. The store hands the pane that
   * path relative to the connection's folder, so there is no absolute file path
   * for the editor to give the server (ADR-014, step 7).
   */
  const lspDocument = $derived(
    open === null ? null : { language: "python", uri: `kestrel://python/${open.path}` },
  );

  /** `db` is mounted from the connection's id, so with none there is nothing
   *  to mount and Run would start a script missing a global it is written
   *  against. */
  const hasContext = $derived(connection.id.trim() !== "");

  function opened(script: { path: string; content: string }) {
    open = { ...script, saved: script.content };
    error = null;
  }

  async function save() {
    if (open === null || saving || !dirty) return;
    saving = true;
    error = null;
    const { path, content } = open;
    try {
      await saveQuery(connection.id, path, content);
      open = { ...open, saved: content };
    } catch (err) {
      error = describeInvokeError(err);
    } finally {
      saving = false;
    }
  }

  async function run() {
    if (running || open === null || !hasContext) return;
    running = true;
    lines = [];
    try {
      await runPythonScript(open.content, connection);
    } catch (err) {
      running = false;
      lines = appendLine(lines, { stream: "system", text: describeInvokeError(err) });
    }
  }

  async function stop() {
    try {
      const stopped = await stopPython();
      if (!stopped) {
        lines = appendLine(lines, { stream: "system", text: "No script is running." });
      }
    } catch (err) {
      lines = appendLine(lines, { stream: "system", text: describeInvokeError(err) });
    }
  }

  // The popup offers this connection's tables inside `db.query("…")`, so the
  // schema is read when the workspace mounts and again for each connection it
  // is remounted with. A connection that cannot be introspected costs the
  // popup its table offers, not the script.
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

  // Scripts live in the connection's own folder, so a file opened under one
  // connection is not a file of the next one. The shell remounts the workspace
  // on a connection change today; closing here is what keeps that true if it
  // ever stops.
  let mountedFor: string | null = null;
  $effect(() => {
    const id = connection.id;
    untrack(() => {
      if (id === mountedFor) return;
      mountedFor = id;
      open = null;
      error = null;
    });
  });
</script>

<section class="workspace" aria-label={`${entry.label} · ${connection.name}`}>
  <QueryExplorer {connection} onOpen={opened} extension="py" />
  <div class="editor-pane">
    <header class="editor-head">
      <span class="editor-conn" title="The connection every run mounts as `db`">
        {connection.name}
      </span>
      {#if open !== null}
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
      {/if}
      <button
        class="btn btn-primary"
        type="button"
        disabled={running || open === null || !hasContext}
        title={hasContext ? "Run the script (Ctrl/⌘+Enter)" : "No active connection to run against"}
        onclick={() => void run()}
      >
        {running ? "Running…" : "Run"}
      </button>
      <button
        class="btn btn-danger"
        type="button"
        disabled={!running}
        title="Stop the running script"
        onclick={() => void stop()}
      >
        Stop
      </button>
    </header>

    {#if !hasContext}
      <p class="editor-notice" role="status">
        No active connection: the script would run without db, so Run stays disabled.
      </p>
    {/if}
    {#if error !== null}
      <p class="editor-error" role="alert">{error}</p>
    {/if}

    <div class="editor-body">
      <div class="editor-slot">
        {#if open === null}
          <div class="editor-empty">
            <p class="empty-title">No script open</p>
            <p class="empty-copy">
              Pick a saved script in the explorer, or create one, to write and run it here.
            </p>
          </div>
        {:else}
          <CodeEditor
            language={pythonLanguageFor(connection.engine)}
            label="Python script"
            hint="Ctrl/⌘+Enter runs the script, Ctrl/⌘+S saves it. Tab indents while inserting and moves the focus out of the editor in normal mode."
            text={open.content}
            {schema}
            {running}
            lsp={lspDocument}
            onText={(next) => {
              if (open !== null) open = { ...open, content: next };
            }}
            onRun={() => void run()}
            onSave={() => void save()}
          />
        {/if}
      </div>
      <div class="console-slot">
        <PythonConsole bind:lines bind:running />
      </div>
    </div>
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

  .editor-conn {
    flex: none;
    padding: 2px 8px;
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    color: var(--text-secondary);
    font-size: var(--font-size-small);
  }

  .editor-name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    font-weight: var(--font-weight-strong);
    font-size: var(--font-size-body);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .editor-dirty {
    color: var(--text-muted);
    font-size: var(--font-size-body);
  }

  .editor-notice,
  .editor-error {
    margin: 0;
    padding: 8px 12px;
    font-size: var(--font-size-body);
  }

  .editor-notice {
    color: var(--text-muted);
  }

  .editor-error {
    color: var(--error-text);
    font-family: var(--font-code);
  }

  .editor-body {
    display: flex;
    flex: 1;
    min-height: 0;
    flex-direction: column;
    gap: 10px;
    padding: 10px 12px;
  }

  .editor-slot {
    display: flex;
    flex: 1;
    min-height: 0;
    min-width: 0;
    flex-direction: column;
  }

  .console-slot {
    display: flex;
    flex: 0 0 38%;
    min-height: 140px;
    min-width: 0;
    flex-direction: column;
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
