<script lang="ts">
  // Workspace body for an action whose real workspace is not shipped yet: it
  // says so, and which ticket delivers it, instead of faking functionality.
  import LineIcon from "../LineIcon.svelte";
  import type { WorkspaceProps } from "../../workspaces.svelte";

  let { connection, entry }: WorkspaceProps = $props();
</script>

<section class="placeholder" aria-label={`${entry.label} · ${connection.name}`}>
  <span class="placeholder-icon">
    <LineIcon name={entry.icon} />
  </span>
  <h2 class="placeholder-title">{entry.label}</h2>
  {#if entry.summary}
    <p class="placeholder-copy">{entry.summary}</p>
  {/if}
  {#if entry.plannedIn}
    <p class="placeholder-ticket">Coming in {entry.plannedIn}</p>
  {/if}
</section>

<style>
  .placeholder {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    flex: 1;
    padding: 24px;
    text-align: center;
  }

  .placeholder-icon {
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    margin-bottom: 8px;
    border: 1px solid var(--border);
    border-radius: var(--radius-card);
    background: var(--surface);
    color: var(--text-muted);
  }

  .placeholder-title {
    margin: 0;
    font-size: var(--font-size-title);
    font-weight: var(--font-weight-strong);
    color: var(--text-primary);
  }

  .placeholder-copy {
    margin: 0;
    max-width: 360px;
    color: var(--text-secondary);
  }

  .placeholder-ticket {
    margin: 4px 0 0;
    padding: 3px 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface);
    color: var(--text-muted);
    font-family: var(--font-code);
  }
</style>
