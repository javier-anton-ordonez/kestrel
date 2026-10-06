<script lang="ts">
  // Import flow: pick a file, preview it without writing, map its columns to
  // the table's, then import. Every message raised *before* a row is written
  // stays here so the user can fix it and retry without re-picking the file;
  // once `import_rows` answers, the outcome goes to the workspace through
  // `onLanded`, which closes the panel and shows the notice.
  import { importRows, previewImport } from "../api";
  import {
    errorFeedback,
    formatOf,
    importFeedback,
    suggestMapping,
    type TransferNotice,
  } from "../importExport";
  import type {
    ConnectionEntry,
    FileFormat,
    ImportColumnMap,
    ImportPreview,
    SchemaObject,
  } from "../types";
  import Modal from "./Modal.svelte";
  import NoticeBanner from "./NoticeBanner.svelte";

  let {
    connection,
    table,
    onClose,
    onLanded,
  }: {
    connection: ConnectionEntry;
    table: SchemaObject;
    onClose: () => void;
    onLanded: (notice: TransferNotice) => void;
  } = $props();

  let pick = 0;
  let busy = $state(false);
  let fileName = $state<string | null>(null);
  let format = $state<FileFormat | null>(null);
  let content = $state<string | null>(null);
  let preview = $state<ImportPreview | null>(null);
  let mapping = $state<ImportColumnMap[]>([]);
  let notice = $state<TransferNotice | null>(null);

  const reading = $derived(fileName !== null && preview === null && notice === null);
  const ready = $derived(content !== null && format !== null && preview !== null);

  async function fileChosen(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0] ?? null;
    // The browser compares the picked path against the input's value, so a
    // second choice of the same file would fire no change at all. The `File`
    // object above outlives the value, so the read below still has its bytes.
    input.value = "";
    const chosen = ++pick;
    fileName = file === null ? null : file.name;
    format = null;
    content = null;
    preview = null;
    mapping = [];
    notice = null;
    if (file === null) return;
    const detected = formatOf(file.name);
    if (detected === null) {
      notice = {
        tone: "error",
        message: "Kestrel imports .csv and .json files only.",
        path: null,
      };
      return;
    }
    try {
      const text = await file.text();
      const found = await previewImport(detected, text);
      if (chosen !== pick) return;
      format = detected;
      content = text;
      preview = found;
      mapping = suggestMapping(found.columns, table.columns.map((column) => column.name));
    } catch (err) {
      if (chosen !== pick) return;
      notice = errorFeedback(err);
    }
  }

  function targetChanged(index: number, value: string) {
    mapping = mapping.map((entry, position) =>
      position === index ? { ...entry, target: value === "" ? null : value } : entry,
    );
  }

  async function runImport() {
    if (busy || content === null || format === null) return;
    busy = true;
    try {
      const summary = await importRows(connection, {
        table: table.name,
        format,
        content,
        mapping,
      });
      onLanded(importFeedback(summary));
    } catch (err) {
      notice = errorFeedback(err);
    } finally {
      busy = false;
    }
  }

  function close() {
    if (busy) return;
    onClose();
  }
</script>

<Modal title={`Import into ${table.name}`} onClose={close}>
  <div class="import">
    <label class="import-file">
      <span class="import-file-label">CSV or JSON file</span>
      <input type="file" accept=".csv,.json" onchange={(event) => void fileChosen(event)}
        disabled={busy} />
    </label>

    {#if notice !== null}
      <NoticeBanner {notice} />
    {/if}

    {#if reading}
      <p class="import-note">Reading {fileName}…</p>
    {/if}

    {#if preview !== null}
      <p class="import-note">
        {preview.rowCount} rows · {preview.columns.length} columns in {fileName}
      </p>
      <div class="import-map">
        {#each preview.columns as source, index (source)}
          <div class="map-row">
            <span class="map-source" title={source}>{source}</span>
            <span class="map-arrow" aria-hidden="true">→</span>
            <select
              value={mapping[index]?.target ?? ""}
              onchange={(event) =>
                targetChanged(index, (event.currentTarget as HTMLSelectElement).value)}
              aria-label={`Table column for ${source}`}
              disabled={busy}
            >
              <option value="">Ignore</option>
              {#each table.columns as column (column.name)}
                <option value={column.name}>{column.name}</option>
              {/each}
            </select>
          </div>
        {/each}
      </div>
    {/if}

    <footer class="import-footer">
      <button class="btn btn-ghost" type="button" onclick={close} disabled={busy}>Cancel</button>
      <button class="btn btn-primary" type="button" onclick={() => void runImport()}
        disabled={!ready || busy}>
        {busy ? "Importing…" : `Import into ${table.name}`}
      </button>
    </footer>
  </div>
</Modal>

<style>
  .import {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 14px 16px 16px;
  }

  .import-file {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .import-file-label {
    color: var(--text-secondary);
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-strong);
  }

  .import-file input[type="file"] {
    color: var(--text-primary);
    font-size: var(--font-size-body);
  }

  .import-note {
    margin: 0;
    color: var(--text-muted);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    overflow-wrap: anywhere;
  }

  .import-map {
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: 40vh;
    overflow-y: auto;
  }

  .map-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
    align-items: center;
    gap: 8px;
  }

  .map-source {
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    color: var(--text-primary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .map-arrow {
    color: var(--text-muted);
  }

  .map-row select {
    min-width: 0;
    height: 28px;
    padding: 0 7px;
    color: var(--text-primary);
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    font-family: var(--font-ui);
    font-size: var(--font-size-body);
  }

  .map-row select:focus {
    outline: none;
    border-color: var(--accent);
    box-shadow: var(--focus-ring);
  }

  .import-footer {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
</style>
