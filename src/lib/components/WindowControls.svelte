<script lang="ts">
  /* KES-16: custom window chrome — min / max-restore / close buttons cluster.
     Rendered at the right edge of the topbar in BOTH views (home topbar and
     schema `ws-topbar`) so the window stays controllable with decorations:false.
     Uses Tauri v2 native window API (@tauri-apps/api/window). Double-click on
     the topbar drag region to maximize is handled natively by Tauri's
     drag.js on Linux (internal_toggle_maximize) — no handler needed here;
     we only render the cluster and keep the max/restore icon in sync via the
     window's resized event. */
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { onMount } from "svelte";

  const win = getCurrentWindow();

  let isMaximized = $state(false);

  /** Refresh maximize state both after clicks and on external changes
   *  (native double-click maximize via drag region). */
  async function refreshMaximized() {
    try {
      isMaximized = await win.isMaximized();
    } catch {
      /* ignore — worst case the icon is stale until the next toggle */
    }
  }

  let unlisten: (() => void) | null = null;

  // onMount must return a SYNCHRONOUS cleanup fn (an async callback returns a
  // Promise, which Svelte would not use as teardown) — so the async wiring runs
  // inside an IIFE and dispose() is returned here. Race-safe: if the component
  // unmounts before onResized resolves, the late unlisten fn is called immediately.
  onMount(() => {
    let disposed = false;
    void (async () => {
      await refreshMaximized();
      if (disposed) return;
      try {
        // Keep icon in sync when the native dblclick on the drag region (or the
        // WM) maximizes/restores — core:event:allow-listen is part of core:default.
        const off = await win.onResized(refreshMaximized);
        if (disposed) off();
        else unlisten = off;
      } catch {
        /* ignore — icon may go stale, window controls still work */
      }
    })();
    return () => {
      disposed = true;
      unlisten?.();
      unlisten = null;
    };
  });
</script>

<div class="wc" role="group" aria-label="Window controls">
  <button
    class="wc-btn"
    type="button"
    aria-label="Minimize"
    title="Minimize"
    onclick={() => win.minimize()}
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
      <path d="M5 12h14" />
    </svg>
  </button>

  <button
    class="wc-btn"
    type="button"
    aria-label={isMaximized ? "Restore" : "Maximize"}
    title={isMaximized ? "Restore" : "Maximize"}
    onclick={() => {
      win.toggleMaximize();
      // Reflect immediately; onResized keeps it honest for native dblclick.
      isMaximized = !isMaximized;
    }}
  >
    {#if isMaximized}
      <!-- restore (two overlapping squares) -->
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
        <rect x="3.5" y="8.5" width="12" height="12" rx="2" />
        <path d="M8.5 8.5V5.5a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-3" />
      </svg>
    {:else}
      <!-- maximize (single square) -->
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
        <rect x="5" y="5" width="14" height="14" rx="2" />
      </svg>
    {/if}
  </button>

  <button
    class="wc-btn wc-btn--close"
    type="button"
    aria-label="Close"
    title="Close"
    onclick={() => win.close()}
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
      <path d="M6 6l12 12M18 6 6 18" />
    </svg>
  </button>
</div>

<style>
  .wc {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    /* tokens DBPro: line icons 14-16px stroke 1.5; hover surfaces */
  }

  .wc-btn {
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    padding: 0;
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
    transition:
      background-color var(--transition),
      color var(--transition);
  }
  .wc-btn:hover {
    background: var(--surface-hover);
    color: var(--text-primary);
  }
  .wc-btn:active {
    background: var(--surface-selected);
  }

  /* close gets primary red hover (DBPro window-chrome convention) */
  .wc-btn--close:hover {
    background: var(--error);
    color: #ffffff;
  }
  .wc-btn--close:active {
    background: #c23a41;
    color: #ffffff;
  }
</style>
