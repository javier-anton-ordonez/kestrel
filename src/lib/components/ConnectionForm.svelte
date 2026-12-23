<script lang="ts">
  // Create/edit connection form (modal content). Fields depend on the
  // selected engine (CONTRACT):
  //   sqlite      → name + path
  //   mysql/maria → name + host/port/username/password/database
  //   redis       → name + host/port/password/database (logical db index)
  // "Test connection" runs the backend `test_connection` command (spawn_blocking
  // in Rust — the UI never freezes) and shows inline spinner → ok/error.
  // Puerto: `type="number"` binds `number | null` (Svelte coerces on every
  // input event), so buildEntry converts the value defensively instead of
  // calling string methods on it.
  import type { ConnectionEntry, EngineKind, ConnectionTestInfo } from "../types";
  import { ENGINE_LABELS, ENGINE_ORDER } from "../types";
  import { describeInvokeError, saveConnection, testConnection } from "../api";
  import Modal from "./Modal.svelte";

  let {
    initial = null,
    onClose,
    onSaved,
  }: {
    initial?: ConnectionEntry | null;
    onClose: () => void;
    onSaved: (saved: ConnectionEntry) => void;
  } = $props();

  type TestStatus =
    | { kind: "idle" }
    | { kind: "testing" }
    | { kind: "ok"; detail: string }
    | { kind: "error"; message: string };

  function emptyDraft(engine: EngineKind): ConnectionEntry {
    return {
      id: "",
      name: "",
      engine,
      host: "",
      port: null,
      username: "",
      password: "",
      database: "",
      path: "",
      passwordStored: false,
    };
  }

  function normalize(initial: ConnectionEntry | null): ConnectionEntry {
    if (!initial) return emptyDraft("sqlite");
    // Input-bound fields are always strings; nulls (CONTRACT "not set") become
    // empty inputs and are converted back to null on save (see buildEntry).
    return {
      ...initial,
      username: initial.username ?? "",
      password: initial.password ?? "",
      database: initial.database ?? "",
      path: initial.path ?? "",
    };
  }

  // svelte-ignore state_referenced_locally — App.svelte mounts this component
  // fresh per open ({#if}) with a fixed `initial`, so capturing it once is
  // exactly the desired behavior (no need for a reactive derived here).
  let draft = $state<ConnectionEntry>(normalize(initial));
  // svelte-ignore state_referenced_locally
  let portStr = $state<string | number | null>(initial?.port != null ? String(initial.port) : "");
  let status = $state<TestStatus>({ kind: "idle" });
  let saveError = $state<string | null>(null);
  let busy = $state(false);

  const isEditing = $derived(initial !== null);

  function toTrimmed(value: string | null | undefined): string | null {
    const trimmed = (value ?? "").trim();
    return trimmed === "" ? null : trimmed;
  }

  function buildEntry(): ConnectionEntry {
    const rawPort = String(portStr ?? "").trim();
    const port = rawPort === "" ? null : Number(rawPort);
    return {
      id: draft.id,
      name: draft.name.trim(),
      engine: draft.engine,
      host: draft.host.trim(),
      port: Number.isFinite(port) ? port : null,
      username: toTrimmed(draft.username),
      password: toTrimmed(draft.password),
      database: toTrimmed(draft.database),
      path: toTrimmed(draft.path),
      passwordStored: draft.passwordStored,
    };
  }

  async function runTest() {
    try {
      const entry = buildEntry();
      if (!entry.name) {
        status = { kind: "error", message: "connection name is required" };
        return;
      }
      status = { kind: "testing" };
      const info: ConnectionTestInfo = await testConnection(entry);
      const label = ENGINE_LABELS[info.engine as EngineKind] ?? info.engine;
      status = {
        kind: "ok",
        detail: `Connected · ${label} ${info.version ?? ""}`.trim(),
      };
    } catch (err) {
      status = { kind: "error", message: describeInvokeError(err) };
    }
  }

  async function submit() {
    saveError = null;
    try {
      const entry = buildEntry();
      if (!entry.name) {
        saveError = "connection name is required";
        return;
      }
      busy = true;
      const saved = await saveConnection(entry);
      onSaved(saved);
    } catch (err) {
      saveError = describeInvokeError(err);
    } finally {
      busy = false;
    }
  }
</script>

<Modal title={isEditing ? "Edit connection" : "New connection"} onClose={onClose}>
  <form class="form" onsubmit={(event) => event.preventDefault()}>
    <!-- Engine selector -->
    <span class="field-label">Engine</span>
    <div class="engine-tabs" role="group" aria-label="Database engine">
      {#each ENGINE_ORDER as engine (engine)}
        <button
          type="button"
          class="engine-tab {draft.engine === engine ? 'engine-tab--active' : ''}"
          class:engine-tab--active={draft.engine === engine}
          onclick={() => (draft.engine = engine)}
        >
          {ENGINE_LABELS[engine]}
        </button>
      {/each}
    </div>

    <!-- Name -->
    <label class="field">
      <span class="field-label">Name</span>
      <input
        class="field-input"
        type="text"
        bind:value={draft.name}
        placeholder="e.g. Production MySQL"
        spellcheck="false"
      />
    </label>

    {#if draft.engine === "sqlite"}
      <label class="field">
        <span class="field-label">Database file</span>
        <input
          class="field-input field-input--mono"
          type="text"
          bind:value={draft.path}
          placeholder="/home/you/data/app.db"
          spellcheck="false"
        />
      </label>
    {:else}
      <div class="form-row">
        <label class="field">
          <span class="field-label">Host</span>
          <input
            class="field-input field-input--mono"
            type="text"
            bind:value={draft.host}
            placeholder="127.0.0.1"
            spellcheck="false"
          />
        </label>
        <label class="field field--narrow">
          <span class="field-label">Port</span>
          <input
            class="field-input field-input--mono"
            type="number"
            min="1"
            max="65535"
            bind:value={portStr}
            placeholder={draft.engine === "redis" ? "6379" : "3306"}
          />
        </label>
      </div>

      {#if draft.engine === "mysql" || draft.engine === "mariadb"}
        <div class="form-row">
          <label class="field">
            <span class="field-label">Username</span>
            <input class="field-input" type="text" bind:value={draft.username} spellcheck="false" />
          </label>
          <label class="field">
            <span class="field-label">Password</span>
            <input class="field-input" type="password" bind:value={draft.password} spellcheck="false" />
          </label>
        </div>
        <label class="field">
          <span class="field-label">Database</span>
          <input
            class="field-input field-input--mono"
            type="text"
            bind:value={draft.database}
            placeholder="schema name"
            spellcheck="false"
          />
        </label>
      {/if}

      {#if draft.engine === "redis"}
        <div class="form-row">
          <label class="field">
            <span class="field-label">Password</span>
            <input class="field-input" type="password" bind:value={draft.password} spellcheck="false" />
          </label>
          <label class="field field--narrow">
            <span class="field-label">Database</span>
            <input
              class="field-input field-input--mono"
              type="text"
              bind:value={draft.database}
              placeholder="0"
              spellcheck="false"
            />
          </label>
        </div>
        <p class="field-hint">Redis logical database index (default 0).</p>
      {/if}
    {/if}

    {#if saveError}
      <p class="form-error" role="alert">{saveError}</p>
    {/if}

    <div class="test-area">
      <button
        class="btn btn-secondary"
        type="button"
        onclick={runTest}
        disabled={status.kind === "testing"}
      >
        Test connection
      </button>
      {#if status.kind === "testing"}
        <span class="test-status" aria-live="polite">
          <span class="spinner" aria-hidden="true"></span>
          Testing…
        </span>
      {:else if status.kind === "ok"}
        <span class="test-status test-status--ok" aria-live="polite">
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor"
            stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="m4.5 12.5 5 5 10-11" />
          </svg>
          {status.detail}
        </span>
      {:else if status.kind === "error"}
        <span class="test-status test-status--err" role="alert">
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor"
            stroke-width="1.8" stroke-linecap="round" aria-hidden="true">
            <circle cx="12" cy="12" r="9" />
            <path d="M12 7.5v5.5M12 16.5v.01" />
          </svg>
          <span class="test-status-text">{status.message}</span>
        </span>
      {/if}
    </div>

    <footer class="form-footer">
      <button class="btn btn-ghost" type="button" onclick={onClose} disabled={busy}>Cancel</button>
      <button class="btn btn-primary" type="submit" onclick={submit} disabled={busy}>
        {isEditing ? "Save changes" : "Save connection"}
      </button>
    </footer>
  </form>
</Modal>

<style>
  .form {
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 16px;
  }

  .engine-tabs {
    display: flex;
    gap: 4px;
    padding: 3px;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
  }

  .engine-tab {
    flex: 1;
    height: 26px;
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-muted);
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-regular);
    cursor: pointer;
    transition:
      background-color var(--transition),
      color var(--transition);
  }
  .engine-tab:hover {
    color: var(--text-secondary);
    background: var(--surface-hover);
  }
  .engine-tab--active {
    background: var(--surface-selected);
    color: var(--text-primary);
  }

  .field {
    display: block;
    min-width: 0;
  }

  .form-row {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
  }

  .field--narrow {
    max-width: 110px;
  }

  .field-hint {
    margin: -6px 0 0;
    font-size: var(--font-size-body);
    color: var(--text-muted);
  }

  .form-error {
    margin: 0;
    font-size: var(--font-size-body);
    color: var(--error-text);
  }

  .test-area {
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 32px;
  }

  .test-status-text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .form-footer {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
    padding-top: 4px;
  }
</style>