<script lang="ts">
  // SQL workspace: the saved-query explorer on the left, the query editor on the
  // right — KES-9 ships the explorer; the editor arrives with KES-7.
  //
  // A query the user opens arrives here as a path and its text, which is all the
  // explorer knows: reading the file is the store's job, so the panel never holds
  // content it did not ask for, and the editor does not have to fetch anything to
  // show what was clicked.
  import QueryExplorer from "../QueryExplorer.svelte";
  import type { WorkspaceProps } from "../../workspaces.svelte";

  let { connection, entry }: WorkspaceProps = $props();

  let open = $state<{ path: string; content: string } | null>(null);
</script>

<section class="workspace" aria-label={`${entry.label} · ${connection.name}`}>
  <QueryExplorer {connection} onOpen={(query) => (open = query)} />
  <div class="editor-pane">
    {#if open === null}
      <div class="editor-empty">
        <p class="empty-title">No query open</p>
        <p class="empty-copy">
          Pick a saved query in the explorer to see its text here. Writing and running
          queries lands in KES-7.
        </p>
      </div>
    {:else}
      <header class="editor-head">
        <span class="editor-name">{open.path}</span>
      </header>
      <pre class="editor-text">{open.content}</pre>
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
    padding: 10px 12px;
    border-bottom: 1px solid var(--border);
  }

  .editor-name {
    font-weight: var(--font-weight-strong);
    font-size: var(--font-size-body);
  }

  .editor-text {
    flex: 1;
    margin: 0;
    padding: 12px;
    overflow: auto;
    font-family: var(--font-mono, monospace);
    font-size: var(--font-size-body);
    white-space: pre;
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