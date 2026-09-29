<script lang="ts">
  // Generic modal shell following spec §18 — elevated surface
  // (#202125), 1px strong border (#34363C), 12px radius, soft deep shadow,
  // slightly darkened + blurred backdrop. Composition via the `children`
  // snippet; optional `title` renders a header with an X close button.
  import type { Snippet } from "svelte";

  let {
    title = "",
    onClose,
    children,
  }: {
    title?: string;
    onClose: () => void;
    children?: Snippet;
  } = $props();

  function onKeydown(event: KeyboardEvent) {
    if (event.key === "Escape") onClose();
  }

  // Close when clicking the backdrop (not the dialog itself).
  function onBackdropPointer(event: PointerEvent) {
    if (event.target === event.currentTarget) onClose();
  }
</script>

<svelte:window onkeydown={onKeydown} />

<div class="overlay" role="presentation" onpointerdown={onBackdropPointer}>
  <div class="dialog" role="dialog" aria-modal="true" aria-label={title || "dialog"}>
    {#if title}
      <header class="dialog-header">
        <h3 class="dialog-title">{title}</h3>
        <button class="icon-btn-sm" type="button" aria-label="Close" onclick={onClose}>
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
            <path d="M6 6l12 12M18 6L6 18" />
          </svg>
        </button>
      </header>
    {/if}
    {@render children?.()}
  </div>
</div>

<style>
  .overlay {
    position: fixed;
    inset: 0;
    z-index: 40;
    display: grid;
    place-items: center;
    background: rgba(0, 0, 0, 0.35);
    backdrop-filter: blur(3px);
  }

  .dialog {
    width: min(480px, calc(100vw - 48px));
    max-height: calc(100vh - 64px);
    overflow-y: auto;
    background: var(--surface-elevated);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-lg);
    box-shadow: 0 18px 50px rgba(0, 0, 0, 0.5);
  }

  .dialog-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 14px 16px 0;
  }

  .dialog-title {
    margin: 0;
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-strong);
    color: var(--text-primary);
  }
</style>