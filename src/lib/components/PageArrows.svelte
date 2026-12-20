<!--
  The pair of arrows a pager steps with: previous and next, each disabled when
  there is nothing to step to, or while the block it asked for is still on its
  way. The table viewer and the query results both render this component, so
  the two pagers look alike and answer to the same labels and titles.

  Disabled state comes from the caller rather than from a page count, because
  the two callers count differently: the viewer counts pages of a table, the
  results count the blocks of one answer.
-->
<script lang="ts">
  import LineIcon from "./LineIcon.svelte";

  let {
    canPrevious,
    canNext,
    busy = false,
    onPrevious,
    onNext,
  }: {
    canPrevious: boolean;
    canNext: boolean;
    busy?: boolean;
    onPrevious: () => void;
    onNext: () => void;
  } = $props();
</script>

<div class="page-buttons">
  <button
    type="button"
    aria-label="Previous page"
    title="Previous page"
    disabled={busy || !canPrevious}
    onclick={onPrevious}
  >
    <LineIcon name="chevronLeft" size={13} />
  </button>
  <button
    type="button"
    aria-label="Next page"
    title="Next page"
    disabled={busy || !canNext}
    onclick={onNext}
  >
    <LineIcon name="chevronRight" size={13} />
  </button>
</div>

<style>
  .page-buttons {
    display: flex;
    gap: 4px;
    margin-left: 3px;
  }

  .page-buttons button {
    display: grid;
    place-items: center;
    width: 27px;
    height: 27px;
    padding: 0;
    color: var(--text-secondary);
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    cursor: pointer;
  }

  .page-buttons button:hover:not(:disabled) {
    color: var(--text-primary);
    background: var(--surface-hover);
    border-color: var(--border-strong);
  }

  .page-buttons button:disabled {
    color: var(--text-disabled);
    cursor: default;
    opacity: 0.55;
  }
</style>
