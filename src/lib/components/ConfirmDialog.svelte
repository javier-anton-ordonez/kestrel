<script lang="ts">
  // Destructive-action confirm (spec §18 — red only on the warning icon, the
  // warning text and the destructive button).
  import Modal from "./Modal.svelte";
  import type { ConnectionEntry } from "../types";

  let {
    connection,
    onCancel,
    onConfirm,
    busy = false,
    error = null,
  }: {
    connection: ConnectionEntry;
    onCancel: () => void;
    onConfirm: () => void;
    busy?: boolean;
    error?: string | null;
  } = $props();
</script>

<Modal title="Delete connection" onClose={onCancel}>
  <div class="confirm">
    <p class="confirm-text">
      Delete <strong class="confirm-name">{connection.name}</strong>? This only removes the saved
      connection — the database itself is not touched.
    </p>
    {#if error}
      <p class="confirm-error" role="alert">{error}</p>
    {/if}
    <footer class="confirm-footer">
      <button class="btn btn-ghost" type="button" onclick={onCancel} disabled={busy}>
        Cancel
      </button>
      <button class="btn btn-danger" type="button" onclick={onConfirm} disabled={busy}>
        {busy ? "Deleting…" : "Delete"}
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
    color: var(--error);
  }
  .confirm-name {
    font-weight: var(--font-weight-strong);
    color: var(--text-primary);
  }
  .confirm-footer {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
</style>