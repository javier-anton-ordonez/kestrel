<script lang="ts">
  // What the tree panel leaves out to stay narrow: nullability, the primary key,
  // the foreign keys with what they point at, and the indexes of the selected
  // object, under the tree instead of beside it.
  import LineIcon from "./LineIcon.svelte";
  import { columnKey, typeGlyph } from "../schemaTree";
  import type { SchemaColumn, SchemaObject } from "../types";

  let {
    object,
    database = null,
  }: {
    object: SchemaObject;
    /** Database (file path on SQLite) the schema was read from. */
    database?: string | null;
  } = $props();

  function nullabilityOf(column: SchemaColumn): string {
    return column.nullable ? "nullable" : "not null";
  }
</script>

<section class="detail" aria-label={`${object.name} details`}>
  <h2 class="detail-title">
    {object.name}
    <span class="kind-badge">{object.kind === "view" ? "VIEW" : "TABLE"}</span>
  </h2>

  {#if database}
    <p class="detail-database">{database}</p>
  {/if}

  <div class="detail-group">
    <h3 class="group-title">
      Columns
      <span class="group-count">{object.columns.length}</span>
    </h3>
    <ul class="column-list">
      {#each object.columns as column (column.name)}
        {@const key = columnKey(object, column)}
        <li class="column-item" title={`${column.dataType} · ${nullabilityOf(column)}`}>
          <span
            class="column-key"
            class:column-key--primary={key === "primary"}
            class:column-key--foreign={key === "foreign"}
            aria-label={key === null ? "no key" : `${key} key`}
          >
            {#if key === "primary"}
              <LineIcon name="key" size={14} />
            {:else if key === "foreign"}
              <LineIcon name="link" size={14} />
            {:else}
              <span class="column-glyph" aria-hidden="true">{typeGlyph(column.dataType)}</span>
            {/if}
          </span>
          <span class="column-name">{column.name}</span>
          <span class="column-type">{column.dataType}</span>
          <span class="column-null">{column.nullable ? "null" : "not null"}</span>
        </li>
      {/each}
    </ul>
  </div>

  <div class="detail-group">
    <h3 class="group-title">
      Primary key
      <span class="group-count">{object.primaryKey.length}</span>
    </h3>
    {#if object.primaryKey.length === 0}
      <p class="group-none">None</p>
    {:else}
      <ul class="chip-list">
        {#each object.primaryKey as name (name)}
          <li class="chip chip--primary">
            <span class="chip-key"><LineIcon name="key" size={14} /></span>
            {name}
          </li>
        {/each}
      </ul>
    {/if}
  </div>

  <div class="detail-group">
    <h3 class="group-title">
      Foreign keys
      <span class="group-count">{object.foreignKeys.length}</span>
    </h3>
    {#if object.foreignKeys.length === 0}
      <p class="group-none">None</p>
    {:else}
      <ul class="item-list">
        {#each object.foreignKeys as fk, index (index)}
          <li class="item">
            {#if fk.name}
              <span class="item-fk-name">{fk.name}</span>
              <span class="item-sep" aria-hidden="true">·</span>
            {/if}
            <span class="item-column">{fk.column}</span>
            <span class="item-arrow" aria-hidden="true">→</span>
            <span class="item-target">{fk.referencedTable}.{fk.referencedColumn}</span>
          </li>
        {/each}
      </ul>
    {/if}
  </div>

  <div class="detail-group">
    <h3 class="group-title">
      Indexes
      <span class="group-count">{object.indexes.length}</span>
    </h3>
    {#if object.indexes.length === 0}
      <p class="group-none">None</p>
    {:else}
      <ul class="item-list">
        {#each object.indexes as index (index.name)}
          <li class="item">
            <span class="item-index">{index.name}</span>
            {#if index.unique}
              <span class="item-badge">unique</span>
            {/if}
            <span class="item-target">({index.columns.join(", ")})</span>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</section>

<style>
  .detail {
    flex-shrink: 0;
    max-height: 46%;
    padding: 8px 10px 10px;
    overflow-y: auto;
    border-top: 1px solid var(--border);
    background: var(--bg-sidebar);
  }

  .detail-title {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0 0 8px;
    color: var(--text-primary);
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-strong);
    overflow-wrap: anywhere;
  }

  .detail-database {
    margin: 0 0 8px;
    color: var(--text-muted);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    overflow-wrap: anywhere;
  }

  .kind-badge {
    flex-shrink: 0;
    padding: 1px 6px;
    color: var(--green);
    background: rgba(37, 201, 138, 0.1);
    border: 1px solid rgba(37, 201, 138, 0.28);
    border-radius: var(--radius-sm);
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-strong);
    letter-spacing: 0.04em;
  }

  .detail-group + .detail-group {
    margin-top: 10px;
  }

  .group-title {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0 0 4px;
    color: var(--text-muted);
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-strong);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }

  .group-count {
    color: var(--text-disabled);
    font-family: var(--font-code);
    font-weight: var(--font-weight-regular);
  }

  .group-none {
    margin: 0;
    color: var(--text-disabled);
    font-size: var(--font-size-body);
  }

  .column-list,
  .chip-list,
  .item-list {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .column-item {
    display: flex;
    align-items: center;
    gap: 5px;
    min-width: 0;
    padding: 1px 0;
    color: var(--text-secondary);
    font-size: var(--font-size-body);
  }

  .column-key {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    color: var(--text-disabled);
  }

  .column-key--primary {
    color: var(--warning);
  }

  .column-key--foreign {
    color: var(--accent);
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
    margin-left: auto;
    min-width: 0;
    color: var(--text-muted);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .column-null {
    flex-shrink: 0;
    color: var(--text-disabled);
    font-size: var(--font-size-body);
  }

  .chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    margin: 0 4px 4px 0;
    padding: 1px 6px;
    color: var(--text-secondary);
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
  }

  .chip-key {
    display: grid;
    place-items: center;
    color: var(--warning);
  }

  .item {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 4px;
    padding: 2px 0;
    color: var(--text-secondary);
    font-size: var(--font-size-body);
  }

  .item-column,
  .item-index,
  .item-target {
    min-width: 0;
    color: var(--text-primary);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    overflow-wrap: anywhere;
  }

  .item-fk-name {
    min-width: 0;
    color: var(--text-muted);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    overflow-wrap: anywhere;
  }

  .item-sep {
    flex-shrink: 0;
    color: var(--text-disabled);
  }

  .item-arrow {
    color: var(--text-disabled);
  }

  .item-badge {
    flex-shrink: 0;
    padding: 0 5px;
    color: var(--accent);
    background: rgba(40, 104, 246, 0.12);
    border: 1px solid rgba(40, 104, 246, 0.3);
    border-radius: var(--radius-sm);
    font-size: var(--font-size-body);
  }
</style>
