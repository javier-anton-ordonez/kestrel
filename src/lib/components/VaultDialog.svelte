<script lang="ts">
  // Credential-vault flow (KES-13, ADR-016): the three questions the app owes
  // the user on startup — migrate the passwords still stored in clear, unlock
  // a master-password vault, or recover from a dead keychain by picking a
  // method that works. The decisions (which step, which methods, how a failure
  // reads) live in `vaultFlow.ts` so node:test covers them without a webview;
  // this component only renders them and drives the api calls.
  import {
    vaultAvailableMethods,
    vaultMigrate,
    vaultSetMethod,
    vaultUnlock,
  } from "../api";
  import {
    methodOptions,
    openVaultDialog,
    vaultFailureMessage,
  } from "../vaultFlow";
  import type { VaultMethod, VaultStatus } from "../types";
  import Modal from "./Modal.svelte";

  let {
    status,
    onClose,
    onDone,
  }: {
    status: VaultStatus;
    onClose: () => void;
    onDone: () => void;
  } = $props();

  const dialog = $derived(openVaultDialog(status));
  const MIN_MASTER = 8;

  let available = $state<VaultMethod[]>(["master-password"]);
  let chosen = $state<VaultMethod | null>(null);
  let masterPassword = $state("");
  let masterConfirm = $state("");
  let unlockPassword = $state("");
  let busy = $state(false);
  let error = $state<string | null>(null);

  const selected = $derived(chosen ?? available[0] ?? null);
  const options = $derived(methodOptions(available, selected));
  const needsMaster = $derived(
    selected === "master-password" && !status.masterSet,
  );
  const title = $derived(
    dialog.kind === "unlock"
      ? "Unlock your credential vault"
      : dialog.kind === "recover"
        ? "Storage method unavailable"
        : "Protect your saved passwords",
  );

  vaultAvailableMethods()
    .then((methods) => {
      available = methods;
    })
    .catch(() => {
      available = ["master-password"];
    });

  function dismiss() {
    if (!busy) onClose();
  }

  function methodChosen(value: VaultMethod) {
    chosen = value;
    error = null;
  }

  function masterFieldsValid(): boolean {
    if (!needsMaster) return true;
    if (masterPassword.length < MIN_MASTER) {
      error = `The master password must be at least ${MIN_MASTER} characters.`;
      return false;
    }
    if (masterPassword !== masterConfirm) {
      error = "The two master passwords do not match.";
      return false;
    }
    return true;
  }

  async function confirmMigrate() {
    if (busy || !masterFieldsValid()) return;
    busy = true;
    error = null;
    try {
      if (status.method === null) {
        if (selected === null) throw new Error("No storage method is available.");
        await vaultSetMethod(
          selected,
          selected === "master-password" ? masterPassword : undefined,
        );
      }
      await vaultMigrate();
      onDone();
    } catch (err) {
      error = vaultFailureMessage(err);
    } finally {
      busy = false;
    }
  }

  async function confirmRecover() {
    if (busy || !masterFieldsValid()) return;
    busy = true;
    error = null;
    try {
      if (selected === null) throw new Error("No storage method is available.");
      await vaultSetMethod(
        selected,
        selected === "master-password" ? masterPassword : undefined,
      );
      onDone();
    } catch (err) {
      error = vaultFailureMessage(err);
    } finally {
      busy = false;
    }
  }

  async function confirmUnlock() {
    if (busy || unlockPassword === "") return;
    busy = true;
    error = null;
    try {
      await vaultUnlock(unlockPassword);
      unlockPassword = "";
      onDone();
    } catch (err) {
      error = vaultFailureMessage(err);
    } finally {
      busy = false;
    }
  }
</script>

<Modal {title} onClose={dismiss}>
  <div class="vault">
    {#if dialog.kind === "unlock"}
      <p class="vault-text">
        Your saved passwords are sealed with your master password. Enter it to
        unlock them for this session.
      </p>
      <p class="vault-warning">
        If you have forgotten it there is no way to recover it: without the
        master password the stored passwords cannot be decrypted.
      </p>
      <label class="field">
        <span class="field-label">Master password</span>
        <input
          class="field-input"
          type="password"
          autocomplete="current-password"
          spellcheck="false"
          bind:value={unlockPassword}
        />
      </label>
    {:else}
      {#if dialog.kind === "migrate"}
        <p class="vault-text">
          {dialog.pending}
          {dialog.pending === 1 ? "connection still stores" : "connections still store"}
          their password in plain text in connections.json. Move them into
          protected storage now — the file keeps only a flag from then on.
        </p>
      {:else}
        <p class="vault-text">
          {status.error} Passwords must be stored somewhere that works, so pick
          a storage method for this machine.
        </p>
      {/if}

      {#if dialog.needsMethod}
        <fieldset class="vault-methods">
          <legend class="field-label">Storage method</legend>
          {#each options as option (option.value)}
            <label class="vault-method">
              <input
                type="radio"
                name="vault-method"
                value={option.value}
                checked={option.selected}
                onchange={() => methodChosen(option.value)}
              />
              <span class="vault-method-copy">
                <span class="vault-method-label">{option.label}</span>
                <span class="vault-method-hint">{option.hint}</span>
              </span>
            </label>
          {/each}
        </fieldset>

        {#if needsMaster}
          <p class="vault-warning">
            Choose a master password of at least {MIN_MASTER} characters. There is
            no way to recover it — if you forget it, the stored passwords are gone.
          </p>
          <label class="field">
            <span class="field-label">Master password</span>
            <input
              class="field-input"
              type="password"
              autocomplete="new-password"
              spellcheck="false"
              bind:value={masterPassword}
            />
          </label>
          <label class="field">
            <span class="field-label">Repeat master password</span>
            <input
              class="field-input"
              type="password"
              autocomplete="new-password"
              spellcheck="false"
              bind:value={masterConfirm}
            />
          </label>
        {/if}
      {/if}
    {/if}

    {#if error}
      <p class="vault-error" role="alert">{error}</p>
    {/if}

    <footer class="vault-footer">
      <button class="btn btn-ghost" type="button" onclick={dismiss} disabled={busy}>
        {dialog.kind === "unlock" ? "Not now" : "Cancel"}
      </button>
      <button
        class="btn btn-primary"
        type="button"
        onclick={dialog.kind === "unlock"
          ? confirmUnlock
          : dialog.kind === "recover"
            ? confirmRecover
            : confirmMigrate}
        disabled={busy}
      >
        {#if busy}
          Working…
        {:else if dialog.kind === "unlock"}
          Unlock
        {:else if dialog.kind === "recover"}
          Save method
        {:else}
          Move passwords
        {/if}
      </button>
    </footer>
  </div>
</Modal>

<style>
  .vault {
    padding: 16px;
  }
  .vault-text {
    margin: 0 0 12px;
    font-size: var(--font-size-body);
    line-height: 1.5;
    color: var(--text-secondary);
  }
  .vault-warning {
    margin: 0 0 16px;
    padding: 10px 12px;
    font-size: var(--font-size-body);
    line-height: 1.5;
    color: var(--warning);
    background: rgba(217, 164, 65, 0.08);
    border: 1px solid rgba(217, 164, 65, 0.25);
    border-radius: var(--radius-md);
  }
  .vault-methods {
    margin: 0 0 16px;
    padding: 0;
    border: none;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .vault-method {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 10px 12px;
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    cursor: pointer;
  }
  .vault-method:hover {
    background: var(--surface-hover);
  }
  .vault-method-copy {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .vault-method-label {
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-strong);
    color: var(--text-primary);
  }
  .vault-method-hint {
    font-size: var(--font-size-small);
    color: var(--text-muted);
  }
  .vault-error {
    margin: 0 0 16px;
    font-size: var(--font-size-body);
    color: var(--error-text);
  }
  .vault-footer {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
</style>
