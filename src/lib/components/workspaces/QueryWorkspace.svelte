<script lang="ts">
  // SQL workspace: the saved-query explorer on the left, the query's text on the
  // right — KES-9; the editor that runs what is written here arrives with KES-7.
  //
  // A query the user opens arrives here as a path and its text, which is all the
  // explorer knows: reading the file is the store's job, so the panel never holds
  // content it did not ask for, and this pane never fetches anything to show what
  // was clicked.
  //
  // The textarea is not an editor and does not pretend to be one. It is here so
  // that creating a query and filling it in is a complete loop today; KES-7
  // replaces this pane, and keeps the save the loop already has.
  import QueryExplorer from "../QueryExplorer.svelte";
  import { describeInvokeError, saveQuery } from "../../api";
  import type { WorkspaceProps } from "../../workspaces.svelte";

  let { connection, entry }: WorkspaceProps = $props();

  let open = $state<{ path: string; content: string; saved: string } | null>(null);
  let saving = $state(false);
  let error = $state<string | null>(null);

  /** A query just created arrives empty, and the pane opens it for writing. */
  function opened(query: { path: string; content: string }) {
    open = { ...query, saved: query.content };
    error = null;
  }

  const dirty = $derived(open !== null && open.content !== open.saved);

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
</script>

<section class="workspace" aria-label={`${entry.label} · ${connection.name}`}>
  <QueryExplorer {connection} onOpen={opened} />
  <div class="text-pane">
    {#if open === null}
      <div class="text-empty">
        <p class="empty-title">No query open</p>
        <p class="empty-copy">
          Pick a saved query in the explorer to see its text here. Writing and running
          queries lands in KES-7.
        </p>
      </div>
    {:else}
      <header class="text-head">
        <span class="text-name">{open.path}</span>
        {#if dirty}<span class="text-dirty" title="Unsaved changes">Unsaved</span>{/if}
        <button class="btn" type="button" disabled={!dirty || saving} onclick={() => void save()}>
          {saving ? "Saving…" : "Save"}
        </button>
      </header>
      {#if error !== null}
        <p class="text-error" role="alert">{error}</p>
      {/if}
      <textarea
        class="text-body"
        aria-label={`Text of ${open.path}`}
        spellcheck="false"
        bind:value={open.content}
      ></textarea>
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

  .text-pane {
    display: flex;
    flex: 1;
    min-width: 0;
    flex-direction: column;
  }

  .text-head {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 12px;
    border-bottom: 1px solid var(--border);
  }

  .text-name {
    flex: 1;
    font-weight: var(--font-weight-strong);
    font-size: var(--font-size-body);
  }

  .text-dirty {
    color: var(--text-muted);
    font-size: var(--font-size-small);
  }

  .text-error {
    margin: 0;
    padding: 8px 12px;
    color: var(--danger, #d14343);
    font-size: var(--font-size-body);
  }

  .text-body {
    flex: 1;
    width: 100%;
    padding: 12px;
    border: none;
    resize: none;
    font-family: var(--font-mono, monospace);
    font-size: var(--font-size-body);
    background: transparent;
    color: var(--text-primary);
  }

  .text-body:focus-visible {
    outline: none;
  }

  .text-empty {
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