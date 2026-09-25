<script lang="ts">
  // KES-4: workspace view for a saved connection — schema explorer.
  // Left sidebar (#151619, ~300px, per spec §"Vista de base de datos") with a
  // Tables tree (expandable rows → columns) + right details panel showing
  // columns / PK / FKs / indexes of the selected object. Manual refresh
  // re-invokes the backend `get_schema`. Redis (KES-11) shows a placeholder
  // without touching the backend. The KES-5 data grid is opened from the
  // selected object; the SQL editor remains KES-7.
  import { onMount } from "svelte";
  import { describeInvokeError, getSchema } from "../api";
  import DataGrid from "./DataGrid.svelte";
  import WindowControls from "./WindowControls.svelte";
  import { ENGINE_LABELS } from "../types";
  import type {
    ConnectionEntry,
    SchemaColumn,
    SchemaObject,
    SchemaTree,
  } from "../types";

  let {
    connection,
    onClose,
  }: {
    connection: ConnectionEntry;
    onClose: () => void;
  } = $props();

  let tree = $state<SchemaTree | null>(null);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let expanded = $state<Record<string, boolean>>({});
  let selected = $state<string | null>(null);
  let dataView = $state(false);
  let dataTable = $state<SchemaObject | null>(null);

  const isRedis = $derived(connection.engine === "redis");
  const engineLabel = $derived(ENGINE_LABELS[connection.engine] ?? connection.engine);

  const selectedObject = $derived(
    tree?.objects.find((o) => o.name === selected) ?? null,
  );

  async function load() {
    if (isRedis) return; // KES-11 owns the Redis browser.
    loading = true;
    error = null;
    try {
      tree = await getSchema(connection);
      if (!tree.objects.some((o) => o.name === selected) && tree.objects.length > 0) {
        selected = tree.objects[0].name;
      }
    } catch (err) {
      error = describeInvokeError(err);
    } finally {
      loading = false;
    }
  }

  onMount(load);

  /** Manual refresh (KES-4 acceptance #3): re-runs load() on demand. */
  function refresh() {
    load();
  }

  function toggleObject(obj: SchemaObject) {
    expanded[obj.name] = !expanded[obj.name];
    selected = obj.name;
  }

  function selectObject(name: string) {
    selected = name;
  }

  function openData() {
    if (isRedis || !selectedObject) return;
    dataTable = selectedObject;
    dataView = true;
  }

  function closeData() {
    dataView = false;
    dataTable = null;
  }

  /** Spec §15: small data-type glyphs ("A" text, "123" numeric, "#" other). */
  function typeGlyph(col: SchemaColumn): string {
    if (col.dataType.toLowerCase().includes("int") || col.dataType.toLowerCase().includes("num") ||
        col.dataType.toLowerCase().includes("dec") || col.dataType.toLowerCase().includes("real") ||
        col.dataType.toLowerCase().includes("float")) {
      return "123";
    }
    if (col.dataType.toLowerCase().includes("char") || col.dataType.toLowerCase().includes("text") ||
        col.dataType.toLowerCase().includes("str")) {
      return "A";
    }
    return "#";
  }
</script>

  

  {#snippet iconBack()}
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor"
      stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M19 12H5" />
      <path d="m11 6-6 6 6 6" />
    </svg>
  {/snippet}

  {#snippet iconRefresh()}
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor"
      stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M21 12a9 9 0 1 1-2.64-6.36" />
      <path d="M21 3v6h-6" />
    </svg>
  {/snippet}

  {#snippet iconTable()}
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor"
      stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <rect x="3" y="3" width="18" height="18" rx="2" />
      <path d="M3 9h18M9 3v18" />
    </svg>
  {/snippet}

  {#snippet iconView()}
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor"
      stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M2.5 12s3.5-6 9.5-6 9.5 6 9.5 6-3.5 6-9.5 6-9.5-6-9.5-6Z" />
      <circle cx="12" cy="12" r="2.5" />
    </svg>
  {/snippet}

  {#snippet iconKey()}
    <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor"
      stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <circle cx="7.5" cy="15.5" r="4.5" />
      <path d="m10.5 12.5 9-9M18 4.5 21 7.5M14.5 8l2.5 2.5" />
    </svg>
  {/snippet}

  {#snippet iconChevron()}
    <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor"
      stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="m6 9 6 6 6-6" />
    </svg>
  {/snippet}

  {#snippet iconCylinder()}
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor"
      stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <ellipse cx="12" cy="5.5" rx="7.5" ry="2.8" />
      <path d="M4.5 5.5v13c0 1.55 3.36 2.8 7.5 2.8s7.5-1.25 7.5-2.8v-13" />
      <path d="M4.5 12c0 1.55 3.36 2.8 7.5 2.8s7.5-1.25 7.5-2.8" />
    </svg>
  {/snippet}

{#if dataView && dataTable}
  <DataGrid connection={connection} table={dataTable} onBack={closeData} />
{:else}
  <div class="workspace">
  <header class="ws-topbar" data-tauri-drag-region="deep">
    <button class="icon-btn" type="button" title="Back to connections"
      aria-label="Back to connections" onclick={onClose}>
      {@render iconBack()}
    </button>
    <span class="ws-title">{connection.name}</span>
    <span class="ws-meta">{engineLabel} • {connection.path?.trim() || connection.host?.trim() || connection.database?.trim() || "-"}</span>
    <span class="ws-spacer"></span>
    {#if !isRedis}
      <button class="btn btn-ghost" type="button" onclick={refresh} disabled={loading}>
        <span class="btn-icon">{@render iconRefresh()}</span>
        {loading ? "Refreshing…" : "Refresh"}
      </button>
    {/if}
    <!-- KES-16: custom min/max/close cluster (last → flush right; buttons are
         excluded from the deep drag region above by Tauri's drag.js) -->
    <WindowControls />
  </header>

  <div class="ws-body">
    <aside class="sidebar">
      <div class="sidebar-head">
        <span class="sidebar-title">Tables</span>
        {#if !isRedis}
          <button class="icon-btn-sm" type="button" title="Refresh schema"
            aria-label="Refresh schema" onclick={refresh} disabled={loading}>
            {@render iconRefresh()}
          </button>
        {/if}
      </div>

      {#if isRedis}
        <div class="sidebar-note">
          <span class="note-icon">{@render iconCylinder()}</span>
          <span>La vista de Redis (keys, tipos, TTL) se gestiona en KES-11.</span>
        </div>
      {:else if loading && !tree}
        <p class="sidebar-note"><span class="spinner" aria-hidden="true"></span>Loading schema…</p>
      {:else if error && !tree}
        <div class="sidebar-note sidebar-note--error" role="alert">
          <p class="note-error-text">{error}</p>
          <button class="btn btn-ghost" type="button" onclick={refresh}>Retry</button>
        </div>
      {:else if tree && tree.objects.length === 0}
        <p class="sidebar-note">No tables or views.</p>
      {:else if tree}
        <ul class="tree" role="tree" aria-label="Schema objects">
          {#each tree.objects as obj (obj.name)}
            <li role="treeitem" aria-expanded={expanded[obj.name] === true}
                aria-selected={selected === obj.name}>
              <div
                class="tree-row"
                class:tree-row--selected={selected === obj.name}
                role="button"
                tabindex="0"
                onclick={() => toggleObject(obj)}
                onkeydown={(e) => {
                  if (e.key === "Enter" || e.key === " ") {
                    e.preventDefault();
                    toggleObject(obj);
                  }
                }}
              >
                <span class="row-chevron" class:row-chevron--open={expanded[obj.name] === true}>
                  {@render iconChevron()}
                </span>
                <span class={"obj-icon " + (obj.kind === "view" ? "obj-icon--view" : "")}>
                  {#if obj.kind === "view"}{@render iconView()}{:else}{@render iconTable()}{/if}
                </span>
                <span class="obj-name">{obj.name}</span>
              </div>
              {#if expanded[obj.name] === true}
                <ul class="tree-children" role="group">
                  {#each obj.columns as col (col.name)}
                    <li
                      role="treeitem"
                      class="tree-col"
                      class:tree-col--active={selected === obj.name}
                      aria-selected={selected === obj.name}
                      onclick={() => selectObject(obj.name)}
                      onkeydown={(e) => {
                        if (e.key === "Enter" || e.key === " ") {
                          e.preventDefault();
                          selectObject(obj.name);
                        }
                      }}
                    >
                      <span class="col-glyph">
                        {#if obj.primaryKey.includes(col.name)}
                          <span class="col-glyph-key">{@render iconKey()}</span>
                        {:else}
                          <span class="col-glyph-type">{typeGlyph(col)}</span>
                        {/if}
                      </span>
                      <span class="col-name">{col.name}</span>
                      <span class="col-type">{col.dataType}</span>
                    </li>
                  {/each}
                </ul>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
    </aside>

    <main class="details">
      {#if isRedis}
        <div class="details-empty">
          <span class="empty-icon">{@render iconCylinder()}</span>
          <h2 class="empty-title">Vista Redis</h2>
          <p class="empty-copy">
            El navegador especial de Redis (scaneo de keys, tipos, TTL) se
            implementa en KES-11.
          </p>
        </div>
      {:else if loading && !tree}
        <div class="details-empty">
          <p class="empty-copy"><span class="spinner" aria-hidden="true"></span>Loading schema…</p>
        </div>
      {:else if error && !tree}
        <div class="details-empty" role="alert">
          <p class="empty-copy empty-copy--error">{error}</p>
          <button class="btn btn-ghost" type="button" onclick={refresh}>Retry</button>
        </div>
      {:else if !selectedObject}
        <div class="details-empty">
          <p class="empty-title">No selection</p>
          <p class="empty-copy">Select a table or view on the left to inspect it.</p>
        </div>
      {:else}
        {@const obj = selectedObject}
        <header class="details-head">
          <span class={"details-icon " + (obj.kind === "view" ? "details-icon--view" : "")}>
            {#if obj.kind === "view"}{@render iconView()}{:else}{@render iconTable()}{/if}
          </span>
          <h1 class="details-title">{obj.name}</h1>
          <span class="kind-badge">{obj.kind === "view" ? "VIEW" : "TABLE"}</span>
          {#if tree}
            <span class="details-db">{tree.database}</span>
          {/if}
          <button class="btn btn-primary open-data-button" type="button" onclick={openData}>
            Open data
          </button>
        </header>

        <section class="detail-section">
          <h3 class="detail-heading">
            Columns
            <span class="detail-count">{obj.columns.length}</span>
          </h3>
          <div class="columns-grid columns-grid--head" aria-hidden="true">
            <span class="colh">Name</span>
            <span class="colh">Type</span>
            <span class="colh">Nullable</span>
          </div>
          {#each obj.columns as col (col.name)}
            <div
              class="columns-grid columns-grid--row"
              class:columns-grid--pk={obj.primaryKey.includes(col.name)}
            >
              <span class="cell-name">
                {#if obj.primaryKey.includes(col.name)}
                  <span class="cell-key">{@render iconKey()}</span>
                {/if}
                {col.name}
              </span>
              <span class="cell-type">{col.dataType}</span>
              <span class={"cell-null " + (col.nullable ? "cell-null--yes" : "")}>
                {col.nullable ? "yes" : "not null"}
              </span>
            </div>
          {/each}
        </section>

        <section class="detail-section">
          <h3 class="detail-heading">Primary key</h3>
          {#if obj.primaryKey.length === 0}
            <p class="detail-none">None</p>
          {:else}
            <div class="detail-list">
              {#each obj.primaryKey as name (name)}
                <span class="detail-chip">
                  <span class="chip-key">{@render iconKey()}</span>
                  {name}
                </span>
              {/each}
            </div>
          {/if}
        </section>

        <section class="detail-section">
          <h3 class="detail-heading">
            Foreign keys
            <span class="detail-count">{obj.foreignKeys.length}</span>
          </h3>
          {#if obj.foreignKeys.length === 0}
            <p class="detail-none">None</p>
          {:else}
            <ul class="fk-list">
              {#each obj.foreignKeys as fk, i (i)}
                <li class="fk-row">
                  {#if fk.name}
                    <span class="fk-name">{fk.name}</span>
                    <span class="fk-sep">·</span>
                  {/if}
                  <code class="fk-code">{fk.column}</code>
                  <span class="fk-arrow">→</span>
                  <code class="fk-code">{fk.referencedTable}.{fk.referencedColumn}</code>
                </li>
              {/each}
            </ul>
          {/if}
        </section>

        <section class="detail-section">
          <h3 class="detail-heading">
            Indexes
            <span class="detail-count">{obj.indexes.length}</span>
          </h3>
          {#if obj.indexes.length === 0}
            <p class="detail-none">None</p>
          {:else}
            <ul class="idx-list">
              {#each obj.indexes as index (index.name)}
                <li class="idx-row">
                  <code class="fk-code idx-name">{index.name}</code>
                  {#if index.unique}
                    <span class="idx-badge">unique</span>
                  {/if}
                  <span class="idx-cols">({index.columns.join(", ")})</span>
                </li>
              {/each}
            </ul>
          {/if}
        </section>
      {/if}
    </main>
  </div>
</div>
{/if}

<style>
  .workspace {
    display: flex;
    flex-direction: column;
    height: 100vh;
    background: var(--bg);
  }

  /* --- top bar (spec: same dark style, thin dividers, compact controls) --- */
  .ws-topbar {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-shrink: 0;
    height: 40px;
    padding: 0 12px;
    background: var(--bg-topbar);
    border-bottom: 1px solid var(--divider);
  }

  .ws-title {
    font-size: 13px;
    font-weight: 500;
    color: var(--text-primary);
    white-space: nowrap;
  }

  .ws-meta {
    font-family: var(--font-code);
    font-size: 11px;
    color: var(--text-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .ws-spacer {
    flex: 1;
  }

  .btn-icon {
    display: grid;
    place-items: center;
  }

  /* --- body: sidebar + details --- */
  .ws-body {
    display: flex;
    flex: 1;
    min-height: 0;
  }

  .sidebar {
    display: flex;
    flex-direction: column;
    width: 300px;
    flex-shrink: 0;
    background: var(--bg-sidebar);
    border-right: 1px solid var(--border);
    overflow-y: auto;
    padding: 8px;
  }

  .sidebar-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 2px 6px 8px;
  }

  .sidebar-title {
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--text-muted);
    user-select: none;
  }

  .sidebar-note {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    margin: 4px 6px;
    padding: 10px 12px;
    font-size: 12px;
    line-height: 1.5;
    color: var(--text-secondary);
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
  }

  .sidebar-note--error {
    flex-direction: column;
    color: var(--error);
  }

  .note-icon {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    color: var(--text-muted);
    margin-top: 1px;
  }

  .note-error-text {
    margin: 0;
    font-size: 12px;
    overflow-wrap: anywhere;
  }

  /* --- tree --- */
  .tree,
  .tree-children {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  .tree-row {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 28px;
    padding: 0 6px;
    border-radius: var(--radius-sm);
    color: var(--text-secondary);
    cursor: pointer;
    user-select: none;
    transition:
      background-color var(--transition),
      color var(--transition);
  }
  .tree-row:hover {
    background: var(--surface-hover);
    color: var(--text-primary);
  }
  .tree-row--selected {
    background: var(--surface-selected);
    color: var(--text-primary);
  }

  .row-chevron {
    display: grid;
    place-items: center;
    width: 13px;
    height: 13px;
    flex-shrink: 0;
    color: var(--text-muted);
    transition: transform var(--transition);
  }
  .row-chevron--open {
    transform: rotate(180deg);
  }

  .obj-icon {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    color: var(--text-secondary);
  }
  .obj-icon--view {
    color: var(--green);
  }

  .obj-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12px;
    font-weight: 500;
  }

  .tree-children {
    margin-left: 13px;
    padding-left: 9px;
    border-left: 1px solid var(--divider);
  }

  .tree-col {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 24px;
    padding: 0 6px;
    border-radius: var(--radius-sm);
    color: var(--text-secondary);
    cursor: pointer;
    user-select: none;
  }
  .tree-col:hover {
    background: var(--surface-hover);
  }
  .tree-col--active .col-name {
    color: var(--text-primary);
  }

  .col-glyph {
    display: grid;
    place-items: center;
    width: 14px;
    height: 14px;
    flex-shrink: 0;
  }

  .col-glyph-key {
    display: grid;
    place-items: center;
    color: var(--accent);
  }

  .col-glyph-type {
    font-family: var(--font-code);
    font-size: 9px;
    color: var(--text-muted);
  }

  .col-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12px;
  }

  .col-type {
    margin-left: auto;
    font-family: var(--font-code);
    font-size: 10px;
    color: var(--text-disabled);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 90px;
  }

  /* --- details panel --- */
  .details {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
    padding: 20px 24px 40px;
  }

  .details-head {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-bottom: 20px;
  }

  .details-icon {
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    flex-shrink: 0;
    border-radius: var(--radius-md);
    background: var(--surface);
    border: 1px solid var(--border);
    color: var(--text-secondary);
  }
  .details-icon--view {
    color: var(--green);
  }

  .details-title {
    margin: 0;
    font-size: 16px;
    font-weight: 600;
    color: var(--text-primary);
    overflow-wrap: anywhere;
  }

  .kind-badge {
    flex-shrink: 0;
    padding: 2px 8px;
    border-radius: var(--radius-sm);
    background: rgba(37, 201, 138, 0.1);
    border: 1px solid rgba(37, 201, 138, 0.28);
    color: var(--green);
    font-size: 10px;
    font-weight: 600;
    letter-spacing: 0.05em;
    user-select: none;
  }

  .details-db {
    font-family: var(--font-code);
    font-size: 11px;
    color: var(--text-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }

  .open-data-button {
    height: 30px;
    flex-shrink: 0;
    margin-left: auto;
    padding: 0 10px;
    font-size: 11px;
  }

  /* --- detail sections --- */
  .detail-section {
    max-width: 860px;
    margin-bottom: 26px;
  }

  .detail-heading {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0 0 8px;
    font-size: 12px;
    font-weight: 600;
    color: var(--text-primary);
  }

  .detail-count {
    padding: 1px 7px;
    border-radius: var(--radius-sm);
    background: var(--surface-hover);
    color: var(--text-muted);
    font-size: 10px;
    font-weight: 500;
  }

  .detail-none {
    margin: 0;
    font-size: 12px;
    color: var(--text-disabled);
  }

  /* columns grid: flat, compact (spec §15 table of data) */
  .columns-grid {
    display: grid;
    grid-template-columns: minmax(180px, 240px) 1fr 90px;
    gap: 12px;
    align-items: center;
    padding: 6px 10px;
    font-size: 12px;
  }
  .columns-grid--head {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm) var(--radius-sm) 0 0;
    border-bottom: none;
  }
  .columns-grid--row {
    border: 1px solid var(--border);
    border-top: none;
    color: var(--text-secondary);
    transition: background-color var(--transition);
  }
  .columns-grid--row:hover {
    background: var(--surface-hover);
  }
  .columns-grid--row:last-of-type {
    border-radius: 0 0 var(--radius-sm) var(--radius-sm);
  }

  .colh {
    font-size: 11px;
    font-weight: 500;
    color: var(--text-muted);
    user-select: none;
  }

  .cell-name {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--text-primary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .columns-grid--pk .cell-name {
    color: var(--accent);
  }
  .cell-key {
    display: grid;
    place-items: center;
    flex-shrink: 0;
  }
  .cell-type {
    font-family: var(--font-code);
    font-size: 11px;
    color: var(--text-secondary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .cell-null {
    font-size: 11px;
    color: var(--text-muted);
  }
  .cell-null--yes {
    color: var(--text-disabled);
  }

  /* chips / lists */
  .detail-list {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .detail-chip {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 3px 10px;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    font-family: var(--font-code);
    font-size: 11px;
    color: var(--text-primary);
  }
  .chip-key {
    display: grid;
    place-items: center;
    color: var(--accent);
  }

  .fk-list,
  .idx-list {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  .fk-row,
  .idx-row {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    padding: 6px 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    font-size: 12px;
    color: var(--text-secondary);
  }
  .fk-row + .fk-row,
  .idx-row + .idx-row {
    margin-top: 6px;
  }

  .fk-name {
    font-size: 11px;
    color: var(--text-muted);
  }
  .fk-sep {
    color: var(--text-disabled);
  }
  .fk-code {
    font-family: var(--font-code);
    font-size: 11px;
    color: var(--text-primary);
  }
  .fk-arrow {
    color: var(--accent);
  }

  .idx-name {
    color: var(--text-primary);
  }
  .idx-badge {
    padding: 1px 6px;
    border-radius: var(--radius-sm);
    background: rgba(40, 104, 246, 0.12);
    border: 1px solid rgba(40, 104, 246, 0.3);
    color: var(--accent);
    font-size: 10px;
    font-weight: 500;
  }
  .idx-cols {
    font-family: var(--font-code);
    font-size: 11px;
    color: var(--text-muted);
  }

  /* --- empty / placeholder states --- */
  .details-empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    max-width: 420px;
    margin: 80px auto 0;
    padding: 32px 24px;
    border: 1px dashed var(--border);
    border-radius: var(--radius-lg);
    text-align: center;
  }

  .empty-icon {
    display: grid;
    place-items: center;
    width: 40px;
    height: 40px;
    border-radius: var(--radius-card);
    background: var(--surface);
    border: 1px solid var(--border);
    color: var(--text-muted);
  }

  .empty-title {
    margin: 6px 0 0;
    font-size: 13px;
    font-weight: 600;
    color: var(--text-primary);
  }

  .empty-copy {
    margin: 0;
    font-size: 12px;
    line-height: 1.5;
    color: var(--text-muted);
  }
  .empty-copy--error {
    color: var(--error);
    overflow-wrap: anywhere;
  }
</style>