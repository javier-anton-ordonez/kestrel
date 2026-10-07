<script lang="ts">
  // Destructive-action confirm (spec §18 — red only on the warning icon, the
  // warning text and the destructive button). The title, the body and the
  // confirm label are the caller's, because the two destructive actions say
  // different things: a connection is named, a row count is not.
  import Modal from "./Modal.svelte";

  let {
    title,
    body,
    confirmLabel,
    busyLabel = "Working…",
    onCancel,
    onConfirm,
    busy = false,
    confirmDisabled = false,
    error = null,
  }: {
    title: string;
    /** The question, with the outcome spelled out (what will be removed, and that it cannot be undone). */
    body: string;
    confirmLabel: string;
    /** What the button reads while the action is in flight. */
    busyLabel?: string;
    onCancel: () => void;
    onConfirm: () => void;
    busy?: boolean;
    /**
     * Set when confirming cannot work — the request was already refused, and
     * asking again would build the same one. Cancel stays available, so the
     * dialog can still be dismissed and the user can change the selection.
     */
    confirmDisabled?: boolean;
    error?: string | null;
  } = $props();
</script>

<Modal {title} onClose={onCancel}>
  <div class="confirm">
    <p class="confirm-text">{body}</p>
    {#if error}
      <p class="confirm-error" role="alert">{error}</p>
    {/if}
    <footer class="confirm-footer">
      <button class="btn btn-ghost" type="button" onclick={onCancel} disabled={busy}>
        Cancel
      </button>
      <button
        class="btn btn-danger"
        type="button"
        onclick={onConfirm}
        disabled={busy || confirmDisabled}
      >
        {busy ? busyLabel : confirmLabel}
      </button>
    </footer>
  </div>
</Modal>

<style>
  .confirm {
    padding: 16px;
  }
  .confirm-text {
    margin: 0 0 20px;
    font-size: var(--font-size-body);
    line-height: 1.5;
    color: var(--text-secondary);
  }
  .confirm-error {
    margin: 0 0 16px;
    font-size: var(--font-size-body);
    color: var(--error-text);
  }
  .confirm-footer {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
</style>