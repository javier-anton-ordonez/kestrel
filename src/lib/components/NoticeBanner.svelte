<script lang="ts">
  import type { TransferNotice } from "../importExport";

  let {
    notice,
    onDismiss = null,
  }: {
    notice: TransferNotice;
    onDismiss?: (() => void) | null;
  } = $props();
</script>

<div
  class="notice"
  class:notice--error={notice.tone === "error"}
  role={notice.tone === "error" ? "alert" : "status"}
>
  <span class="notice-message">{notice.message}</span>
  {#if notice.path !== null}
    <code class="notice-path">{notice.path}</code>
  {/if}
  {#if onDismiss !== null}
    <button class="btn btn-ghost notice-dismiss" type="button" onclick={onDismiss}>
      Dismiss
    </button>
  {/if}
</div>

<style>
  .notice {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 6px 10px;
    padding: 7px 9px;
    color: var(--green);
    background: rgba(37, 201, 138, 0.08);
    border: 1px solid rgba(37, 201, 138, 0.28);
    border-radius: var(--radius-md);
    font-size: var(--font-size-body);
  }

  .notice--error {
    color: var(--error-text);
    background: rgba(227, 75, 82, 0.08);
    border-color: rgba(227, 75, 82, 0.28);
  }

  .notice-message {
    min-width: 0;
  }

  .notice-path {
    font-family: var(--font-code);
    user-select: all;
    overflow-wrap: anywhere;
  }

  .notice-dismiss {
    height: 24px;
    margin-left: auto;
    padding: 0 6px;
    flex-shrink: 0;
    font-size: var(--font-size-body);
  }
</style>
