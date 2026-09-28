<script lang="ts">
  // Workspace shell: window chrome on top, action rail on the left, the active
  // workspace filling the remaining width. The rail and the area are mounted
  // inside the shell, so opening or closing a workspace can never take the drag
  // region or the window controls with it.
  import { onMount } from "svelte";
  import LineIcon from "./LineIcon.svelte";
  import WindowControls from "./WindowControls.svelte";
  import WorkspaceRail from "./WorkspaceRail.svelte";
  import { COMPACT_WIDTH, railPresentation } from "../workspaceShell";
  import {
    DEFAULT_WORKSPACE_ID,
    WORKSPACES,
    type WorkspaceId,
  } from "../workspaces.svelte";
  import { ENGINE_LABELS } from "../types";
  import type { ConnectionEntry } from "../types";

  let {
    connection,
    onClose,
  }: {
    connection: ConnectionEntry;
    onClose: () => void;
  } = $props();

  // Docked until the window reports a narrower width: starting compact would
  // hide the rail for a frame on every open.
  let width = $state(COMPACT_WIDTH + 1);
  let railOpen = $state(false);
  let activeId = $state<WorkspaceId>(DEFAULT_WORKSPACE_ID);
  let visited = $state<WorkspaceId[]>([DEFAULT_WORKSPACE_ID]);

  const presentation = $derived(railPresentation(width, railOpen));
  const engineLabel = $derived(ENGINE_LABELS[connection.engine] ?? connection.engine);
  const target = $derived(
    connection.path?.trim() || connection.host?.trim() || connection.database?.trim() || "-",
  );

  onMount(() => {
    const syncWidth = () => {
      const next = window.innerWidth;
      const crossedBreakpoint =
        (next <= COMPACT_WIDTH) !== (width <= COMPACT_WIDTH);
      width = next;
      // Crossing the breakpoint re-derives the rail from scratch: a rail the
      // user opened as an overlay must not reappear open on the next pass.
      if (crossedBreakpoint) railOpen = false;
    };
    syncWidth();
    window.addEventListener("resize", syncWidth);
    return () => window.removeEventListener("resize", syncWidth);
  });

  function select(id: WorkspaceId) {
    activeId = id;
    if (!visited.includes(id)) visited = [...visited, id];
    railOpen = false;
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key === "Escape" && presentation.mode === "overlay") {
      railOpen = false;
    }
  }
</script>

<svelte:window onkeydown={onKeydown} />

<div class="shell">
  <header class="topbar" data-tauri-drag-region="deep">
    <div class="topbar-main">
      <button
        class="icon-btn"
        type="button"
        title="Back to connections"
        aria-label="Back to connections"
        onclick={onClose}
      >
        <LineIcon name="back" />
      </button>
      <span class="topbar-title">{connection.name}</span>
      <span class="topbar-meta">{engineLabel} • {target}</span>
    </div>

    <div class="topbar-actions">
      {#if presentation.toggleVisible}
        <button
          class="icon-btn"
          type="button"
          title="Show workspaces"
          aria-label="Show workspaces"
          aria-expanded={presentation.mode === "overlay"}
          aria-controls="workspace-rail"
          onclick={() => (railOpen = !railOpen)}
        >
          <LineIcon name="panel" />
        </button>
      {/if}
      <button class="icon-btn" type="button" title="Settings" aria-label="Settings">
        <LineIcon name="gear" />
      </button>
      <WindowControls />
    </div>
  </header>

  <div class="shell-body">
    {#if presentation.mode !== "hidden"}
      <WorkspaceRail {activeId} onSelect={select} overlay={presentation.mode === "overlay"} />
    {/if}

    <!-- A workspace mounts when it is first selected and stays mounted
         afterwards, so switching actions neither tears down the one behind it
         (its state survives) nor runs a workspace nobody asked for. -->
    <div class="shell-area">
      {#each WORKSPACES as entry (entry.id)}
        {#if visited.includes(entry.id)}
          {@const Workspace = entry.component}
          <div class="shell-slot" hidden={entry.id !== activeId}>
            <Workspace {connection} {entry} />
          </div>
        {/if}
      {/each}
    </div>
  </div>
</div>

<style>
  .shell {
    display: flex;
    flex-direction: column;
    height: 100vh;
    background: var(--bg);
  }

  .shell-body {
    position: relative;
    display: flex;
    flex: 1;
    min-height: 0;
  }

  .shell-area {
    position: relative;
    flex: 1;
    min-width: 0;
  }

  .shell-slot {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
  }

  .shell-slot[hidden] {
    display: none;
  }
</style>
