<script lang="ts">
  // Object tree of the Data workspace: the navigation, the order and the filter
  // entry point for the grid beside it.
  //
  // What a row means — expanded or not, ascending or descending, primary key or
  // foreign key — is decided by `../schemaTree`, so the markup below only lays
  // out rows the module produced. Manual refresh re-invokes `get_schema` for
  // this panel alone; a Redis connection shows the honest placeholder instead,
  // since its browser arrives in KES-11.
  import { untrack } from "svelte";
  import { describeInvokeError, getSchema } from "../api";
  import LineIcon from "./LineIcon.svelte";
  import SchemaDetail from "./SchemaDetail.svelte";
  import {
    NO_SORT,
    sortGlyph,
    toggleExpanded,
    treeRows,
    type Expanded,
    type SchemaTreeRow,
  } from "../schemaTree";
  import type {
    ConnectionEntry,
    SchemaObject,
    SchemaTree,
    TableSort,
  } from "../types";

  let {
    connection,
    selected,
    sort,
    filterColumn,
    onSelect,
    onSort,
    onFilter,
  }: {
    connection: ConnectionEntry;
    /** Name of the object whose rows the grid is showing. */
    selected: string | null;
    /** The order the grid is really in, which the grid reports back. */
    sort: TableSort | null;
    /** Column the grid's filter is set to, which the grid reports back. */
    filterColumn: string | null;
    /** The object the grid should show, or null when the tree has none. */
    onSelect: (object: SchemaObject | null) => void;
    /** Order the grid by a column, selecting the column's table first. */
    onSort: (table: string, column: string) => void;
    /** Point the grid's filter at a column, selecting the table first. */
    onFilter: (table: string, column: string) => void;
  } = $props();

  let tree = $state<SchemaTree | null>(null);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let expanded = $state<Expanded>({});

  const isRedis = $derived(connection.engine === "redis");

  const selectedObject = $derived(
    tree?.objects.find((object) => object.name === selected) ?? null,
  );

  const rows = $derived(
    treeRows(tree?.objects ?? [], {
      expanded,
      selectedTable: selected,
      sort:
        sort === null ? NO_SORT : { column: sort.column, ascending: sort.ascending },
      filterColumn,
    }),
  );

  // The tree of one connection, loaded when it mounts and again whenever the
  // connection changes. Keyed by connection id, so a refresh that hands over the
  // same tree is not a second request.
  let loadedConnection: string | null = null;

  $effect(() => {
    const id = connection.id;
    untrack(() => {
      if (id === loadedConnection) return;
      loadedConnection = id;
      // Another database's objects are not a stale read of this one's, so the
      // panel starts empty instead of keeping a list the new read may not have.
      tree = null;
      expanded = {};
      void load();
    });
  });

  // Two Refresh clicks in a row leave two reads in flight, and the slower one
  // would otherwise land last: the panel would show the older schema and clear
  // `loading` while the newer read is still on its way.
  let loadVersion = 0;

  async function load() {
    if (isRedis) return;
    const version = ++loadVersion;
    loading = true;
    error = null;
    try {
      const next = await getSchema(connection);
      if (version !== loadVersion) return;
      tree = next;
      // A refresh after the selected table was dropped must not leave the grid
      // pointing at an object the schema no longer reports.
      if (selected !== null && !tree.objects.some((object) => object.name === selected)) {
        onSelect(null);
      }
    } catch (err) {
      if (version !== loadVersion) return;
      error = describeInvokeError(err);
    } finally {
      if (version === loadVersion) loading = false;
    }
  }

  function toggleObject(name: string) {
    expanded = toggleExpanded(expanded, name);
  }

  function objectByName(name: string): SchemaObject | null {
    return tree?.objects.find((object) => object.name === name) ?? null;
  }

  // A column row may belong to a table the grid is not showing, so ordering or
  // filtering by it starts by putting the grid on that table: the request names
  // the table, and a request for a table the grid left is ignored.
  function orderBy(table: string, column: string) {
    onSelect(objectByName(table));
    onSort(table, column);
  }

  function filterBy(table: string, column: string) {
    onSelect(objectByName(table));
    onFilter(table, column);
  }

  function rowKey(row: SchemaTreeRow): string {
    return row.kind === "object" ? `o:${row.name}` : `c:${row.table}.${row.name}`;
  }

  function keyTitle(key: "primary" | "foreign" | null, references: string[]): string {
    if (key === "primary") return "Primary key";
    if (key === "foreign") return `Foreign key → ${references.join(", ")}`;
    return "No key";
  }

  function typeTitle(dataType: string, nullable: boolean): string {
    return `${dataType} · ${nullable ? "nullable" : "not null"}`;
  }

  function orderTitle(name: string, direction: "ascending" | "descending" | "none"): string {
    if (direction === "ascending") return `Sorted by ${name}, ascending`;
    return direction === "descending"
      ? `Sorted by ${name}, descending`
      : `Sort by ${name}`;
  }
</script>

<aside class="tree-panel" aria-label="Schema objects">
  <div class="panel-head">
    <span class="panel-title">Tables &amp; views</span>
    {#if !isRedis}
      <button
        class="btn btn-ghost refresh-button"
        type="button"
        onclick={load}
        disabled={loading}
      >
        {loading ? "Refreshing…" : "Refresh"}
      </button>
    {/if}
  </div>

  <div class="tree-scroll">
    {#if isRedis}
      <p class="panel-note">
        <span class="note-icon"><LineIcon name="drum" size={15} /></span>
        La vista de Redis (keys, tipos, TTL) se gestiona en KES-11.
      </p>
    {:else}
      {#if error !== null && tree === null}
        <div class="panel-note panel-note--error" role="alert">
          <p class="note-text">{error}</p>
          <button class="btn btn-ghost retry-button" type="button" onclick={load}>Retry</button>
        </div>
      {:else if error !== null}
        <div class="panel-note panel-note--error" role="alert">
          <p class="note-text">Showing the schema as of the last successful read — {error}</p>
        </div>
      {/if}

      {#if tree === null && loading}
        <p class="panel-note">
          <span class="spinner" aria-hidden="true"></span>
          Loading schema…
        </p>
      {:else if tree !== null && tree.objects.length === 0}
        <p class="panel-note">No tables or views.</p>
      {:else if tree !== null}
        <ul class="tree" aria-label="Schema objects">
          {#each rows as row (rowKey(row))}
            {#if row.kind === "object"}
              <li>
                <button
                  class="object-row"
                  class:object-row--selected={row.selected}
                  type="button"
                  aria-expanded={row.expanded}
                  aria-pressed={row.selected}
                  onclick={() => {
                    toggleObject(row.name);
                    onSelect(objectByName(row.name));
                  }}
                >
                  <span class="chevron" class:chevron--open={row.expanded} aria-hidden="true">
                    <LineIcon name="chevronDown" size={14} />
                  </span>
                  <span
                    class="object-icon"
                    class:object-icon--view={row.objectKind === "view"}
                    aria-hidden="true"
                  >
                    <LineIcon name={row.objectKind === "view" ? "eye" : "table"} size={14} />
                  </span>
                  <span class="object-name">{row.name}</span>
                  <span class="object-count">{row.columnCount}</span>
                </button>
              </li>
            {:else}
              <li>
                <div class="column-row">
                  <button
                    class="column-order"
                    class:column-order--on={row.sort !== "none"}
                    type="button"
                    onclick={() => orderBy(row.table, row.name)}
                    aria-label={orderTitle(row.name, row.sort)}
                  >
                    <span
                      class="column-key"
                      class:column-key--primary={row.key === "primary"}
                      class:column-key--foreign={row.key === "foreign"}
                      title={keyTitle(row.key, row.references)}
                    >
                      {#if row.key === "primary"}
                        <LineIcon name="key" size={14} />
                      {:else if row.key === "foreign"}
                        <LineIcon name="link" size={14} />
                      {:else}
                        <span class="column-glyph" aria-hidden="true">{row.glyph}</span>
                      {/if}
                    </span>
                    <span class="column-name">{row.name}</span>
                    <span class="column-type" title={typeTitle(row.dataType, row.nullable)}>
                      {row.dataType}
                    </span>
                    <span
                      class="column-glyph-mark"
                      title={orderTitle(row.name, row.sort)}
                      aria-hidden="true"
                    >
                      {sortGlyph(row.sort)}
                    </span>
                  </button>
                  <button
                    class="column-filter"
                    class:column-filter--on={row.filtered}
                    type="button"
                    onclick={() => filterBy(row.table, row.name)}
                    title={`Filter by ${row.name}`}
                    aria-label={`Filter by ${row.name}`}
                  >
                    <LineIcon name="filter" size={14} />
                  </button>
                </div>
              </li>
            {/if}
          {/each}
        </ul>
      {/if}
    {/if}
  </div>

  {#if tree !== null && selectedObject !== null}
    <SchemaDetail object={selectedObject} database={tree.database} />
  {/if}
</aside>

<style>
  .tree-panel {
    display: flex;
    flex-direction: column;
    flex-shrink: 0;
    width: 260px;
    min-height: 0;
    background: var(--bg-sidebar);
    border-right: 1px solid var(--border);
  }

  .panel-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-shrink: 0;
    padding: 6px 6px 6px 10px;
    border-bottom: 1px solid var(--divider);
  }

  .panel-title {
    color: var(--text-muted);
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-strong);
    letter-spacing: 0.04em;
    text-transform: uppercase;
    user-select: none;
  }

  .refresh-button,
  .retry-button {
    height: 24px;
    padding: 0 8px;
    font-size: var(--font-size-body);
  }

  .tree-scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }

  .panel-note {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    margin: 8px;
    color: var(--text-secondary);
    font-size: var(--font-size-body);
    line-height: 1.5;
  }

  .panel-note--error {
    flex-direction: column;
    color: var(--error-text);
  }

  .note-icon {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    color: var(--text-muted);
  }

  .note-text {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .tree {
    margin: 0;
    padding: 4px 6px 8px;
    list-style: none;
  }

  .object-row {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    height: 26px;
    min-width: 0;
    padding: 0 6px;
    color: var(--text-secondary);
    background: transparent;
    border: 0;
    border-radius: var(--radius-sm);
    font-size: var(--font-size-body);
    text-align: left;
    cursor: pointer;
  }

  .object-row:hover {
    background: var(--surface-hover);
    color: var(--text-primary);
  }

  .object-row--selected {
    background: var(--surface-selected);
    color: var(--text-primary);
  }

  .chevron {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    color: var(--text-muted);
    transition: transform var(--transition);
  }

  .chevron--open {
    transform: rotate(180deg);
  }

  .object-icon {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    color: var(--text-secondary);
  }

  .object-icon--view {
    color: var(--green);
  }

  .object-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .object-count {
    margin-left: auto;
    flex-shrink: 0;
    color: var(--text-muted);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
  }

  .column-row {
    display: flex;
    align-items: center;
    gap: 2px;
    min-width: 0;
    padding-left: 20px;
  }

  .column-order {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: 1;
    min-width: 0;
    height: 24px;
    padding: 0 6px;
    color: var(--text-secondary);
    background: transparent;
    border: 0;
    border-radius: var(--radius-sm);
    font-size: var(--font-size-body);
    text-align: left;
    cursor: pointer;
  }

  .column-order:hover {
    background: var(--surface-hover);
    color: var(--text-primary);
  }

  .column-order--on {
    color: var(--accent-text);
  }

  .column-key {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    color: var(--text-muted);
  }

  .column-key--primary {
    color: var(--warning);
  }

  .column-key--foreign {
    color: var(--accent-text);
  }

  .column-glyph {
    font-family: var(--font-code);
    font-size: var(--font-size-body);
  }

  .column-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .column-type {
    min-width: 0;
    margin-left: auto;
    color: var(--text-muted);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .column-glyph-mark {
    flex-shrink: 0;
    color: var(--text-muted);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
  }

  .column-order--on .column-glyph-mark {
    color: var(--accent-text);
  }

  .column-filter {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    width: 24px;
    height: 24px;
    padding: 0;
    color: var(--text-muted);
    background: transparent;
    border: 0;
    border-radius: var(--radius-sm);
    cursor: pointer;
    opacity: 0;
  }

  .column-row:hover .column-filter,
  .column-filter:focus-visible,
  .column-filter--on {
    opacity: 1;
  }

  .column-filter:hover {
    background: var(--surface-hover);
    color: var(--text-primary);
  }

  .column-filter--on {
    color: var(--accent-text);
  }
</style>
