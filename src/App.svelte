<script lang="ts">
  /* KES-14 home screen (DB Pro aesthetic) + KES-3 real connection data
     + KES-12 Python panel.
     App.svelte only composes: ConnectionForm / ConnectionCard / ConfirmDialog /
     PythonPanel live under src/lib/components/ and talk to the Rust config and
     python modules via the typed wrappers in src/lib/api.ts. The topbar strip
     (brand + gear) is shared with KES-12 — not modified here. */
  import { onMount } from "svelte";
  import ConnectionCard from "./lib/components/ConnectionCard.svelte";
  import ConnectionForm from "./lib/components/ConnectionForm.svelte";
  import SchemaViewer from "./lib/components/SchemaViewer.svelte";
  import ConfirmDialog from "./lib/components/ConfirmDialog.svelte";
  import PythonPanel from "./lib/components/python/PythonPanel.svelte";
  import WindowControls from "./lib/components/WindowControls.svelte";
  import { deleteConnection, describeInvokeError, listConnections } from "./lib/api";
  import type { ConnectionEntry } from "./lib/types";

  interface RecentItem {
    label: string;
    kind: "query" | "connection" | "table";
  }

  const recents: RecentItem[] = [
    { label: "Sample: Export orders by sta...", kind: "query" },
    { label: "Demo Database", kind: "connection" },
    { label: "users", kind: "table" },
    { label: "user_skills", kind: "table" },
    { label: "skills", kind: "table" },
  ];

  const version = "Version 0.1.0";

  let connections = $state<ConnectionEntry[]>([]);
  let loading = $state(true);
  let backendError = $state<string | null>(null);
  let formOpen = $state(false);
  let editing = $state<ConnectionEntry | null>(null);
  let deleting = $state<ConnectionEntry | null>(null);
  let deletingBusy = $state(false);
  let deleteError = $state<string | null>(null);

  async function loadConnections() {
    loading = true;
    try {
      connections = await listConnections();
      backendError = null;
    } catch (err) {
      connections = [];
      backendError = describeInvokeError(err);
    } finally {
      loading = false;
    }
  }

  onMount(loadConnections);

function openCreate() {
    editing = null;
    formOpen = true;
  }

  function openEdit(conn: ConnectionEntry) {
    editing = conn;
    formOpen = true;
  }

  function closeForm() {
    formOpen = false;
    editing = null;
  }

  async function onSaved() {
    closeForm();
    await loadConnections();
  }

  function cancelDelete() {
    deleting = null;
    deleteError = null;
  }

  async function confirmDelete() {
    if (!deleting) return;
    deletingBusy = true;
    deleteError = null;
    try {
      await deleteConnection(deleting.id);
      deleting = null;
      await loadConnections();
    } catch (err) {
      deleteError = describeInvokeError(err);
    } finally {
      deletingBusy = false;
    }
  }

  /* KES-12: visibilidad del panel Python (un único punto de montaje). */
  let pythonOpen = $state(false);

  /* KES-4: conexión abierta en el workspace (explorador de esquema). */
  let opened = $state<ConnectionEntry | null>(null);

  function openConnection(conn: ConnectionEntry) {
    opened = conn;
  }
</script>

{#snippet iconSearch()}
  <svg
    width="15"
    height="15"
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    stroke-width="1.5"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
  >
    <circle cx="11" cy="11" r="7" />
    <path d="m20 20-3.4-3.4" />
  </svg>
{/snippet}

{#snippet iconPlus()}
  <svg
    width="14"
    height="14"
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    stroke-width="1.5"
    stroke-linecap="round"
    aria-hidden="true"
  >
    <path d="M12 5v14M5 12h14" />
  </svg>
{/snippet}

{#snippet iconChevron()}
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
    <path d="m6 9 6 6 6-6" />
  </svg>
{/snippet}

{#snippet iconFolder()}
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
    <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7Z" />
  </svg>
{/snippet}

{#snippet iconGear()}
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
    <circle cx="12" cy="12" r="3" />
    <path
      d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z"
    />
  </svg>
{/snippet}

{#snippet iconPython()}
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
    <rect x="3" y="4" width="18" height="14" rx="2" />
    <path d="m8 9 3 2.5L8 14" />
    <path d="M12.5 14.5H16" />
  </svg>
{/snippet}

{#snippet iconTable()}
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
    <rect x="3" y="3" width="18" height="18" rx="2" />
    <path d="M3 9h18M3 15h18M9 3v18M15 3v18" />
  </svg>
{/snippet}

{#snippet iconQuery()}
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
    <circle cx="6" cy="6" r="2.5" />
    <circle cx="18" cy="8" r="2.5" />
    <circle cx="9" cy="18" r="2.5" />
    <path d="m8 7.5 8-.5M7.2 8.4 10 15.9M17.5 10.4 11 16.6" />
  </svg>
{/snippet}

{#snippet iconCylinder()}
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
{/snippet}

{#if opened}
  <SchemaViewer connection={opened} onClose={() => (opened = null)} />
{:else}
<div class="home">
  <!-- Thin app title bar (--bg-topbar; shared with KES-12 — tokens untouched).
       KES-16: whole bar is a deep drag region (brand text + empty space move
       the window, double-click maximizes natively via Tauri's drag.js on
       Linux). Buttons below (Python, gear, WindowControls) are excluded
       automatically by Tauri's isClickableElement check, so they stay clickable. -->
  <header class="topbar" data-tauri-drag-region="deep">
    <span class="topbar-brand">Kestrel</span>
    <div class="topbar-actions">
      <button
        class="icon-btn"
        type="button"
        aria-label="Python scripts"
        title="Python scripts"
        class:is-active={pythonOpen}
        onclick={() => (pythonOpen = !pythonOpen)}
      >
        {@render iconPython()}
      </button>
      <button class="icon-btn" type="button" aria-label="Settings" title="Settings">
        {@render iconGear()}
      </button>
      <!-- KES-16: window controls cluster (min/max/close) — always last in the
           right-hand group so it sits flush at the topbar's right edge. -->
      <WindowControls />
    </div>
  </header>

  <div class="home-scroll">
    <main class="home-center">
      <!-- Logo tile (dark-gray gradient — the only gradient — + white "K") -->
      <div class="logo-block">
        <div class="logo-tile">
          <svg
            class="logo-mark"
            width="32"
            height="32"
            viewBox="0 0 24 24"
            fill="none"
            aria-hidden="true"
          >
            <path
              d="M8.2 4.5v15M8.2 12.2 15.6 4.5M8.2 12.2l7.4 7.3"
              stroke="#ffffff"
              stroke-width="2.6"
              stroke-linecap="round"
              stroke-linejoin="round"
            />
          </svg>
        </div>
        <span class="version-label">{version}</span>
      </div>

      <!-- Commander search (visual only, non-functional) -->
      <div class="search-box" role="search">
        <span class="search-icon">{@render iconSearch()}</span>
        <input
          class="search-input"
          type="text"
          placeholder="Search connections, pins, and recents..."
          spellcheck="false"
          aria-label="Search connections, pins, and recents"
        />
        <span class="kbd">Ctrl K</span>
      </div>

      <!-- Recents -->
      <section class="home-section">
        <h2 class="section-title">Recents</h2>
        <div class="recents-row">
          {#each recents as item (item.label)}
            <button class="recent-card" type="button">
              <span
                class="recent-card-icon {item.kind === 'table'
                  ? 'recent-card-icon--table'
                  : ''}"
              >
                {#if item.kind === "table"}
                  {@render iconTable()}
                {:else if item.kind === "query"}
                  {@render iconQuery()}
                {:else}
                  {@render iconCylinder()}
                {/if}
              </span>
              <span class="recent-card-label">{item.label}</span>
            </button>
          {/each}
        </div>
      </section>

      <!-- Saved Connections (KES-3: real data from the local config) -->
      <section class="home-section">
        <div class="section-header">
          <h2 class="section-title">Saved Connections</h2>
          <div class="section-actions">
            <button class="btn btn-secondary" type="button">
              Import / Export
              {@render iconChevron()}
            </button>
            <button class="btn btn-primary" type="button" onclick={openCreate}>
              {@render iconPlus()}
              New
            </button>
          </div>
        </div>

        <div class="filter-row">
          <span class="pill-active">All</span>
          <button class="pill-ghost" type="button">
            {@render iconFolder()}
            New folder
          </button>
        </div>

        {#if backendError}
          <p class="backend-error" role="alert">
            Backend unavailable — run inside the Tauri app.
            <span class="backend-error-detail">({backendError})</span>
          </p>
        {/if}

        {#if loading}
          <p class="grid-note" aria-live="polite">
            <span class="spinner" aria-hidden="true"></span>
            Loading connections…
          </p>
        {:else if connections.length === 0}
          <div class="empty-state">
            <p class="empty-title">No saved connections</p>
            <p class="empty-copy">Save your first connection to start exploring databases.</p>
            <button class="btn btn-primary" type="button" onclick={openCreate}>
              {@render iconPlus()}
              New connection
            </button>
          </div>
        {:else}
          <div class="connections-grid">
            {#each connections as conn (conn.id)}
              <ConnectionCard
                connection={conn}
                onOpen={openConnection}
                onEdit={openEdit}
                onDelete={(del) => {
                  deleting = del;
                  deleteError = null;
                }}
              />
            {/each}
          </div>
        {/if}
      </section>
    </main>
  </div>
<!-- KES-12: panel Python (único punto de montaje; overlay sobre la home). -->
  <PythonPanel open={pythonOpen} onclose={() => (pythonOpen = false)} />
  </div>
{/if}

{#if formOpen}
  <ConnectionForm initial={editing} onClose={closeForm} onSaved={onSaved} />
{/if}

{#if deleting}
  <ConfirmDialog
    connection={deleting}
    error={deleteError}
    busy={deletingBusy}
    onCancel={cancelDelete}
    onConfirm={confirmDelete}
  />
{/if}

<style>
  .backend-error {
    margin: 16px 0 0;
    padding: 10px 12px;
    font-size: 12px;
    color: var(--warning);
    background: rgba(217, 164, 65, 0.08);
    border: 1px solid rgba(217, 164, 65, 0.25);
    border-radius: var(--radius-md);
  }
  .backend-error-detail {
    color: var(--text-muted);
  }

  .grid-note {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 24px 0 0;
    font-size: 12px;
    color: var(--text-muted);
  }

  .empty-state {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    margin-top: 16px;
    padding: 36px 16px;
    border: 1px dashed var(--border);
    border-radius: var(--radius-card);
    text-align: center;
  }
  .empty-title {
    margin: 0;
    font-size: 13px;
    font-weight: 600;
    color: var(--text-primary);
  }
  .empty-copy {
    margin: 0 0 14px;
    font-size: 12px;
    color: var(--text-muted);
  }

  /* KES-12: clúster derecho de la topbar (botón Python añadido junto al gear). */
  .topbar-actions {
    display: flex;
    align-items: center;
    gap: 4px;
  }

  .icon-btn.is-active {
    background: var(--surface-selected);
    color: var(--text-primary);
  }
</style>