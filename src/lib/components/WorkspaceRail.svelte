<script lang="ts">
  // Left action rail: one button per registry entry, icon only. The active
  // action is marked with the solid blue accent, so the accent always means
  // "this is what the workspace area is showing".
  import LineIcon from "./LineIcon.svelte";
  import { WORKSPACES, type WorkspaceId } from "../workspaces.svelte";

  let {
    activeId,
    onSelect,
    overlay = false,
  }: {
    activeId: WorkspaceId;
    onSelect: (id: WorkspaceId) => void;
    /** Floats over the workspace area instead of docking beside it. */
    overlay?: boolean;
  } = $props();

  function caption(label: string, plannedIn: string | undefined): string {
    return plannedIn ? `${label} · coming in ${plannedIn}` : label;
  }
</script>

<nav id="workspace-rail" class="rail" class:rail--overlay={overlay} aria-label="Workspaces">
  {#each WORKSPACES as entry (entry.id)}
    <button
      class="rail-btn"
      class:rail-btn--active={entry.id === activeId}
      type="button"
      title={caption(entry.label, entry.plannedIn)}
      aria-label={caption(entry.label, entry.plannedIn)}
      aria-current={entry.id === activeId ? "page" : undefined}
      onclick={() => onSelect(entry.id)}
    >
      <LineIcon name={entry.icon} size={16} />
    </button>
  {/each}
</nav>

<style>
  .rail {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
    width: 48px;
    padding: 8px 0;
    background: var(--bg-sidebar);
    border-right: 1px solid var(--border);
    overflow-y: auto;
  }

  .rail--overlay {
    position: absolute;
    top: 0;
    bottom: 0;
    left: 0;
    z-index: 30;
    box-shadow: 0 0 24px rgba(0, 0, 0, 0.45);
  }

  .rail-btn {
    position: relative;
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    flex-shrink: 0;
    padding: 0;
    border: none;
    border-radius: var(--radius-md);
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
    transition:
      background-color var(--transition),
      color var(--transition);
  }

  .rail-btn:hover {
    background: var(--surface-hover);
    color: var(--text-secondary);
  }

  .rail-btn--active {
    background: var(--surface-selected);
    color: var(--accent-text);
  }

  /* Solid accent bar, the only active marker: no gradient, no glow. */
  .rail-btn--active::before {
    content: "";
    position: absolute;
    top: 8px;
    bottom: 8px;
    left: -6px;
    width: 2px;
    border-radius: 999px;
    background: var(--accent);
  }
</style>
