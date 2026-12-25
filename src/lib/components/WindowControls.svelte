<script lang="ts">
  /* Custom window chrome — min / max-restore / close buttons cluster.
     Rendered at the right edge of the topbar (home and workspace shell) so the
     window stays controllable with decorations:false.
     Uses Tauri v2 native window API (@tauri-apps/api/window). Double-click on
     the topbar drag region to maximize is handled natively by Tauri's
     drag.js on Linux (internal_toggle_maximize) — no handler needed here;
     we only render the cluster and keep the max/restore icon in sync via the
     window's resized event. */
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { onMount } from "svelte";

  import LineIcon from "./LineIcon.svelte";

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
    <LineIcon name="minimize" size={14} />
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
      <LineIcon name="restore" size={14} />
    {:else}
      <LineIcon name="maximize" size={14} />
    {/if}
  </button>

  <button
    class="wc-btn wc-btn--close"
    type="button"
    aria-label="Close"
    title="Close"
    onclick={() => win.close()}
  >
    <LineIcon name="close" size={14} />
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
    color: var(--on-fill);
  }
  .wc-btn--close:active {
    background: var(--error-active);
    color: var(--on-fill);
  }
</style>
