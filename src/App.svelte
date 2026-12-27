<script lang="ts">
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import ConnectionCard from "./lib/components/ConnectionCard.svelte";
  import ConnectionForm from "./lib/components/ConnectionForm.svelte";
  import ConfirmDialog from "./lib/components/ConfirmDialog.svelte";
  import LineIcon from "./lib/components/LineIcon.svelte";
  import NoticeBanner from "./lib/components/NoticeBanner.svelte";
  import VaultDialog from "./lib/components/VaultDialog.svelte";
  import WindowControls from "./lib/components/WindowControls.svelte";
  import WorkspaceShell from "./lib/components/WorkspaceShell.svelte";
  import {
    deleteConnection,
    describeInvokeError,
    importConnection,
    listConnections,
    listRecents,
    touchRecent,
    vaultStatus,
  } from "./lib/api";
  import { filterConnections } from "./lib/connectionFilter";
  import type { TransferNotice } from "./lib/importExport";
  import { openVaultDialog } from "./lib/vaultFlow";
  import type { ConnectionEntry, VaultStatus } from "./lib/types";

  const version = "Version 0.1.0";

  let connections = $state<ConnectionEntry[]>([]);
  let recents = $state<ConnectionEntry[]>([]);
  let loading = $state(true);
  let backendError = $state<string | null>(null);
  let formOpen = $state(false);
  let editing = $state<ConnectionEntry | null>(null);
  let deleting = $state<ConnectionEntry | null>(null);
  let deletingBusy = $state(false);
  let deleteError = $state<string | null>(null);
  let importBusy = $state(false);
  let importNotice = $state<TransferNotice | null>(null);
  let opened = $state<ConnectionEntry | null>(null);
  let vaultPrompt = $state<VaultStatus | null>(null);
  let query = $state("");
  let searchInput = $state<HTMLInputElement | null>(null);
  const filtered = $derived(filterConnections(connections, query, recents));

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

  async function loadRecents() {
    try {
      recents = await listRecents();
    } catch {
      recents = [];
    }
  }

  async function checkVault() {
    try {
      const status = await vaultStatus();
      vaultPrompt = openVaultDialog(status).kind === "hidden" ? null : status;
    } catch {
      vaultPrompt = null;
    }
  }

  async function onVaultDone() {
    vaultPrompt = null;
    await Promise.all([loadConnections(), loadRecents(), checkVault()]);
  }

  async function loadHome() {
    await Promise.all([loadConnections(), loadRecents(), checkVault()]);
  }

  onMount(loadHome);

  /**
   * Open the workspace for a connection and record it as recent. Recording is
   * bookkeeping: if the write fails the workspace stays open and Recents keeps
   * the list the home last loaded.
   */
  function openConnection(conn: ConnectionEntry) {
    opened = conn;
    void touchRecent(conn.id)
      .then((next) => (recents = next))
      .catch(() => {});
  }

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
    await Promise.all([loadConnections(), loadRecents()]);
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
      await Promise.all([loadConnections(), loadRecents()]);
    } catch (err) {
      deleteError = describeInvokeError(err);
    } finally {
      deletingBusy = false;
    }
  }

  function onHomeKeydown(event: KeyboardEvent) {
    if (event.key.toLowerCase() === "k" && event.ctrlKey) {
      event.preventDefault();
      searchInput?.focus();
    }
  }

  function clearSearch() {
    query = "";
    searchInput?.focus();
  }

  async function onImportClick() {
    importNotice = null;
    const selected = await open({
      multiple: false,
      directory: false,
      filters: [{ name: "JSON", extensions: ["json"] }],
    });
    if (typeof selected !== "string") return;
    importBusy = true;
    try {
      const saved = await importConnection(selected);
      importNotice = { tone: "ok", message: `Imported ${saved.name}`, path: null };
      await loadConnections();
    } catch (err) {
      importNotice = { tone: "error", message: describeInvokeError(err), path: null };
    } finally {
      importBusy = false;
    }
  }
</script>

<svelte:window onkeydown={onHomeKeydown} />

{#if opened}
  <WorkspaceShell connection={opened} onClose={() => (opened = null)} />
{:else}
  <div class="home">
    <!-- The whole bar is a deep drag region (brand text + empty space move the
         window, double-click maximizes natively). Buttons are excluded
         automatically by Tauri's isClickableElement check, so they stay
         clickable. -->
    <header class="topbar" data-tauri-drag-region="deep">
      <span class="topbar-brand">Kestrel</span>
      <div class="topbar-actions">
        <button class="icon-btn" type="button" aria-label="Settings" title="Settings">
          <LineIcon name="gear" />
        </button>
        <WindowControls />
      </div>
    </header>

    <div class="home-scroll">
      <main class="home-center">
        <div class="logo-block">
          <div class="logo-tile">
            <!-- Brand mark, not a functional icon: it carries the Kestrel K at
                 32px with a fixed 2.6 stroke and white, deliberately outside
                 the 14-16px line-icon scale, so it stays the only hand-drawn
                 mark left in the app (icons.test.ts exempts it by
                 class="logo-mark"). -->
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

        <div class="search-box" role="search">
          <span class="search-icon"><LineIcon name="search" /></span>
          <input
            class="search-input"
            type="text"
            placeholder="Search connections, pins, and recents..."
            spellcheck="false"
            aria-label="Search connections, pins, and recents"
            bind:value={query}
            bind:this={searchInput}
          />
          {#if query !== ""}
            <button
              class="search-clear"
              type="button"
              aria-label="Clear search"
              title="Clear search"
              onclick={clearSearch}
            >
              <LineIcon name="close" size={14} />
            </button>
          {/if}
          <span class="kbd">Ctrl K</span>
        </div>

        {#if recents.length > 0}
          <section class="home-section">
            <h2 class="section-title">Recents</h2>
            <div class="recents-row">
              {#each recents as recent (recent.id)}
                <button
                  class="recent-card"
                  type="button"
                  title={`Open ${recent.name}`}
                  aria-label={`Open ${recent.name}`}
                  onclick={() => openConnection(recent)}
                >
                  <span class="recent-card-icon"><LineIcon name="drum" /></span>
                  <span class="recent-card-label">{recent.name}</span>
                </button>
              {/each}
            </div>
          </section>
        {/if}

        <section class="home-section">
          <div class="section-header">
            <h2 class="section-title">Saved Connections</h2>
            <div class="section-actions">
              <button
                class="btn btn-secondary"
                type="button"
                onclick={onImportClick}
                disabled={importBusy}
              >
                Import
              </button>
              <button class="btn btn-primary" type="button" onclick={openCreate}>
                <LineIcon name="plus" />
                New
              </button>
            </div>
          </div>

          <div class="filter-row">
            <span class="pill-active">All</span>
            <button class="pill-ghost" type="button">
              <LineIcon name="folder" />
              New folder
            </button>
          </div>

          {#if importNotice}
            <div class="import-notice">
              <NoticeBanner notice={importNotice} />
            </div>
          {/if}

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
                <LineIcon name="plus" />
                New connection
              </button>
            </div>
          {:else if filtered.length === 0}
            <div class="empty-state">
              <p class="empty-title">No connections match</p>
              <p class="empty-copy">Nothing matches “{query}”.</p>
              <button class="btn btn-secondary" type="button" onclick={clearSearch}>
                Clear search
              </button>
            </div>
          {:else}
            <div class="connections-grid">
              {#each filtered as conn (conn.id)}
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
  </div>
{/if}

{#if formOpen}
  <ConnectionForm initial={editing} onClose={closeForm} onSaved={onSaved} />
{/if}

{#if deleting}
  <ConfirmDialog
    title="Delete connection"
    body={`Delete ${deleting.name}? This only removes the saved connection — the database itself is not touched.`}
    confirmLabel="Delete"
    busyLabel="Deleting…"
    error={deleteError}
    busy={deletingBusy}
    onCancel={cancelDelete}
    onConfirm={confirmDelete}
  />
{/if}

{#if vaultPrompt}
  <VaultDialog status={vaultPrompt} onClose={() => (vaultPrompt = null)} onDone={onVaultDone} />
{/if}

<style>
  .backend-error {
    margin: 16px 0 0;
    padding: 10px 12px;
    font-size: var(--font-size-body);
    color: var(--warning);
    background: rgba(217, 164, 65, 0.08);
    border: 1px solid rgba(217, 164, 65, 0.25);
    border-radius: var(--radius-md);
  }
  .backend-error-detail {
    color: var(--text-muted);
  }

  .import-notice {
    margin-top: 12px;
  }

  .grid-note {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 24px 0 0;
    font-size: var(--font-size-body);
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
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-strong);
    color: var(--text-primary);
  }
  .empty-copy {
    margin: 0 0 14px;
    font-size: var(--font-size-body);
    color: var(--text-muted);
  }

  .search-clear {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    width: 20px;
    height: 20px;
    padding: 0;
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
  }
  .search-clear:hover {
    background: var(--surface-hover);
    color: var(--text-primary);
  }
</style>
