<script lang="ts">
  // KES-3: one saved connection card. Keeps the KES-14 card styling (engine
  // tile, name, `engine • host` mono line) and adds real-data actions:
  // quick Test (inline spinner → green ok with version / red error) + Edit/Delete.
  import type { ConnectionEntry, ConnectionTestInfo } from "../types";
  import { ENGINE_LABELS, type EngineKind } from "../types";
  import { describeInvokeError, testConnection } from "../api";

  let {
    connection,
    onEdit,
    onDelete,
    onOpen,
  }: {
    connection: ConnectionEntry;
    onEdit: (conn: ConnectionEntry) => void;
    onDelete: (conn: ConnectionEntry) => void;
    /** KES-4: open the schema workspace for this connection. */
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
      <svg
        width="14"
        height="14"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="1.5"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
      >
        <ellipse cx="12" cy="5.5" rx="7.5" ry="2.8" />
        <path d="M4.5 5.5v13c0 1.55 3.36 2.8 7.5 2.8s7.5-1.25 7.5-2.8v-13" />
        <path d="M4.5 12c0 1.55 3.36 2.8 7.5 2.8s7.5-1.25 7.5-2.8" />
      </svg>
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
          <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor"
            stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="m4.5 12.5 5 5 10-11" />
          </svg>
          <span class="test-status-text">{status.detail}</span>
        </span>
      {:else if status.kind === "error"}
        <span class="test-status test-status--err" role="alert">
          <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor"
            stroke-width="1.8" stroke-linecap="round" aria-hidden="true">
            <circle cx="12" cy="12" r="9" />
            <path d="M12 7.5v5.5M12 16.5v.01" />
          </svg>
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
      <svg
        width="14"
        height="14"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="1.5"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
      >
        <path d="M7 17 17 7" />
        <path d="M8 7h9v9" />
      </svg>
    </button>
    <button
      class="icon-btn-sm"
      type="button"
      title="Test connection"
      aria-label="Test connection"
      onclick={runTest}
      disabled={status.kind === "testing"}
    >
      <svg
        width="14"
        height="14"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="1.5"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
      >
        <polygon points="13 2 3 14 12 14 11 22 21 10 12 10 13 2" />
      </svg>
    </button>
    <button
      class="icon-btn-sm"
      type="button"
      title="Edit connection"
      aria-label="Edit connection"
      onclick={() => onEdit(connection)}
    >
      <svg
        width="14"
        height="14"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="1.5"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
      >
        <path d="M12 20h9" />
        <path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z" />
      </svg>
    </button>
    <button
      class="icon-btn-sm card-action-delete"
      type="button"
      title="Delete connection"
      aria-label="Delete connection"
      onclick={() => onDelete(connection)}
    >
      <svg
        width="14"
        height="14"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="1.5"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
      >
        <path d="M3 6h18M8 6V4a1 1 0 0 1 1-1h6a1 1 0 0 1 1 1v2M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6M10 11v6M14 11v6" />
      </svg>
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
    color: var(--error);
  }

  .test-status-text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>