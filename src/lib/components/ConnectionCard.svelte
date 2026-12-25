<script lang="ts">
  // One saved connection card: engine tile, name, `engine • host` mono line,
  // plus the real-data actions — quick Test (inline spinner → green ok with
  // version / red error) + Open/Edit/Delete.
  import type { ConnectionEntry, ConnectionTestInfo } from "../types";
  import { ENGINE_LABELS, type EngineKind } from "../types";
  import { describeInvokeError, testConnection } from "../api";
  import LineIcon from "./LineIcon.svelte";

  let {
    connection,
    onEdit,
    onDelete,
    onOpen,
  }: {
    connection: ConnectionEntry;
    onEdit: (conn: ConnectionEntry) => void;
    onDelete: (conn: ConnectionEntry) => void;
    /** Open the workspace for this connection. */
    onOpen: (conn: ConnectionEntry) => void;
  } = $props();

  type TestStatus =
    | { kind: "idle" }
    | { kind: "testing" }
    | { kind: "ok"; detail: string }
    | { kind: "error"; message: string };

  let status = $state<TestStatus>({ kind: "idle" });

  // Second line "engine • host" (spec §14): sqlite shows its path, the rest
  // show host (with port when set).
  const metaLine = $derived.by(() => {
    const engine = connection.engine;
    if (engine === "sqlite") {
      return `sqlite • ${connection.path?.trim() || "local"}`;
    }
    const port = connection.port != null ? `:${connection.port}` : "";
    return `${engine} • ${connection.host?.trim() || "-"}${port}`;
  });

  async function runTest() {
    status = { kind: "testing" };
    try {
      const info: ConnectionTestInfo = await testConnection(connection);
      const label = ENGINE_LABELS[info.engine as EngineKind] ?? info.engine;
      status = {
        kind: "ok",
        detail: `Connected · ${label} ${info.version ?? ""}`.trim(),
      };
    } catch (err) {
      status = { kind: "error", message: describeInvokeError(err) };
    }
  }
</script>

<div class="connection-card">
  <button class="card-main" type="button" title="Open schema explorer" aria-label="Open schema explorer" onclick={() => onOpen(connection)}>
    <span class="engine-tile engine-{connection.engine}">
      <LineIcon name="drum" size={14} />
    </span>
    <span class="connection-info">
      <span class="connection-name">{connection.name}</span>
      <span class="connection-meta">{metaLine}</span>
      {#if status.kind === "testing"}
        <span class="test-status" aria-live="polite">
          <span class="spinner" aria-hidden="true"></span>Testing…
        </span>
      {:else if status.kind === "ok"}
        <span class="test-status test-status--ok" aria-live="polite">
          <LineIcon name="check" size={14} />
          <span class="test-status-text">{status.detail}</span>
        </span>
      {:else if status.kind === "error"}
        <span class="test-status test-status--err" role="alert">
          <LineIcon name="alert" size={14} />
          <span class="test-status-text">{status.message}</span>
        </span>
      {/if}
    </span>
  </button>

  <span class="card-actions">
    <button
      class="icon-btn-sm"
      type="button"
      title="Open schema explorer"
      aria-label="Open schema explorer"
      onclick={() => onOpen(connection)}
    >
      <LineIcon name="openExternal" size={14} />
    </button>
    <button
      class="icon-btn-sm"
      type="button"
      title="Test connection"
      aria-label="Test connection"
      onclick={runTest}
      disabled={status.kind === "testing"}
    >
      <LineIcon name="bolt" size={14} />
    </button>
    <button
      class="icon-btn-sm"
      type="button"
      title="Edit connection"
      aria-label="Edit connection"
      onclick={() => onEdit(connection)}
    >
      <LineIcon name="pencil" size={14} />
    </button>
    <button
      class="icon-btn-sm card-action-delete"
      type="button"
      title="Delete connection"
      aria-label="Delete connection"
      onclick={() => onDelete(connection)}
    >
      <LineIcon name="trash" size={14} />
    </button>
  </span>
</div>

<style>
  .connection-card {
    position: relative;
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
    padding: 12px 14px;
    border: 1px solid var(--border);
    border-radius: var(--radius-card);
    background: var(--surface);
    transition:
      background-color var(--transition),
      border-color var(--transition);
  }
  .connection-card:hover {
    background: var(--surface-hover);
    border-color: var(--border-strong);
  }

  .card-main {
    display: flex;
    align-items: center;
    gap: 12px;
    flex: 1;
    min-width: 0;
    padding: 0;
    border: none;
    background: transparent;
    text-align: left;
    cursor: pointer;
  }

  .card-actions {
    display: flex;
    align-items: center;
    gap: 2px;
    flex-shrink: 0;
    opacity: 0;
    transition: opacity var(--transition);
  }
  .connection-card:hover .card-actions,
  .connection-card:focus-within .card-actions {
    opacity: 1;
  }

  .card-action-delete:hover {
    background: rgba(227, 75, 82, 0.14);
    color: var(--error-text);
  }

  .test-status-text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>