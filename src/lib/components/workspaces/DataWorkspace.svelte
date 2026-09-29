<script lang="ts">
  // Data workspace: the object tree of the connection on the left, the grid of
  // the selected object on the right.
  //
  // The grid stays mounted across selections, so the state it holds — page size,
  // order, filter — survives a change of table. The tree does not set that state
  // from the outside: it hands the grid a request naming the table and the
  // column, and the grid reports back the order the rows on screen are really
  // in, which is the mark the tree shows. A request that failed therefore never
  // leaves a column marked as sorted.
  import DataGrid from "../DataGrid.svelte";
  import SchemaTree from "../SchemaTree.svelte";
  import { NO_SORT, nextSort } from "../../schemaTree";
  import type { GridFilterRequest, GridSortRequest } from "../../gridState";
  import type { SchemaObject, TableSort } from "../../types";
  import type { WorkspaceProps } from "../../workspaces.svelte";

  let { connection, entry }: WorkspaceProps = $props();

  let table = $state<SchemaObject | null>(null);
  let sort = $state<TableSort | null>(null);
  let filterColumn = $state<string | null>(null);
  let sortRequest = $state<GridSortRequest | null>(null);
  let filterRequest = $state<GridFilterRequest | null>(null);

  function select(object: SchemaObject | null) {
    if (object?.name === table?.name) return;
    table = object;
    // The marks describe the table the grid is showing, so a new selection drops
    // them. The grid reports its own order and filter column back once the new
    // table has loaded, so nothing the tree shows is invented here.
    sort = null;
    filterColumn = null;
    // A request left pending for another table would fire if the user came back
    // to it, long after the click that asked for it.
    sortRequest = null;
    filterRequest = null;
  }

  // The tree names the table it clicked in, so a request can never be built from
  // the table the grid was showing a moment ago. A request for a table the grid
  // has already left is ignored by the grid itself.
  function requestSort(tableName: string, column: string) {
    const next = nextSort(
      sort === null ? NO_SORT : { column: sort.column, ascending: sort.ascending },
      column,
    );
    sortRequest = { table: tableName, column: next.column, ascending: next.ascending };
  }

  function requestFilter(tableName: string, column: string) {
    filterRequest = { table: tableName, column };
  }
</script>

<section class="workspace" aria-label={`${entry.label} · ${connection.name}`}>
  <SchemaTree
    {connection}
    selected={table?.name ?? null}
    {sort}
    {filterColumn}
    onSelect={select}
    onSort={requestSort}
    onFilter={requestFilter}
  />
  <div class="grid-pane">
    {#if table !== null}
      <DataGrid
        {connection}
        {table}
        {sortRequest}
        {filterRequest}
        onSortApplied={(next) => (sort = next)}
        onFilterColumnApplied={(next) => (filterColumn = next)}
      />
    {:else if connection.engine === "redis"}
      <div class="grid-empty">
        <p class="empty-title">No keyspace browser yet</p>
        <p class="empty-copy">
          Redis shows its keys, types and TTL in KES-11. Nothing to browse here for now.
        </p>
      </div>
    {:else}
      <div class="grid-empty">
        <p class="empty-title">No table selected</p>
        <p class="empty-copy">Pick a table in the tree to browse its rows.</p>
      </div>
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

  .grid-pane {
    display: flex;
    flex: 1;
    min-width: 0;
  }

  .grid-empty {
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
