<!--
  Redis workspace (KES-11): keyspace browser + per-type inspector/editor and a
  command console that reuses the SQL result renderer.

  The keyspace is never materialized here: the backend hands one bounded page at
  a time and this component only forwards the previous cursor. All pagination,
  filtering, formatting and edit-action building live in `redisBrowser.ts`.
-->
<script lang="ts">
  import { onMount } from "svelte";
  import LineIcon from "../LineIcon.svelte";
  import ConfirmDialog from "../ConfirmDialog.svelte";
  import NoticeBanner from "../NoticeBanner.svelte";
  import QueryResults from "../QueryResults.svelte";
  import {
    describeInvokeError,
    editKey,
    exportGrid,
    inspectKey,
    runQuery,
    runQueryPage,
    scanKeys,
  } from "../../api";
  import {
    buildGridExportRequest,
    errorFeedback,
    exportFeedback,
    type TransferNotice,
  } from "../../importExport";
  import {
    REDIS_PAGE_DEFAULT,
    availableEditActions,
    buildInspectRequest,
    buildScanRequest,
    cliRequiresConfirm,
    formatScalar,
    formatScalarHex,
    hashFieldAnchor,
    collectionTotal,
    isMissing,
    makeAppendItem,
    makeDelete,
    makeDeleteField,
    makeExpire,
    makePersist,
    makeSetField,
    makeSetListItem,
    makeSetString,
    makeAddMember,
    makeRemoveListItem,
    makeRemoveMember,
    mergeInspectPage,
    parseCliCommand,
    ttlLabel,
    viewHasMore,
    viewKindLabel,
  } from "../../redisBrowser";
  import { queryPageWithBlock } from "../../queryPage";
  import type {
    FileFormat,
    RedisEditResult,
    RedisInspectPage,
    RedisScanKey,
    RedisScalar,
  } from "../../types";
  import type { QueryRun } from "../../types";
  import type { WorkspaceProps } from "../../workspaces.svelte";

  let { connection }: WorkspaceProps = $props();

  const LIMIT = REDIS_PAGE_DEFAULT;

  let pattern = $state("");
  let keyType = $state("");
  let keys = $state<RedisScanKey[]>([]);
  let listCursor = $state<string | null>(null);
  let done = $state(false);
  let listing = $state(false);
  let listError = $state<string | null>(null);

  let selected = $state<RedisScanKey | null>(null);
  let page = $state<RedisInspectPage | null>(null);
  let inspectCursor = $state<string | null>(null);
  let inspecting = $state(false);
  let inspectError = $state<string | null>(null);

  let stringEdit = $state("");
  let hashField = $state("");
  let hashValue = $state("");
  let listItemIndex = $state("");
  let listItemValue = $state("");
  let appendValue = $state("");
  let memberValue = $state("");
  let memberScore = $state("");
  let expireSeconds = $state("60");

  let editing = $state(false);
  let editError = $state<string | null>(null);
  let showDeleteKey = $state(false);
  let deleteBusy = $state(false);

  let cliInput = $state("");
  interface CliHistoryEntry {
    id: number;
    command: string;
    run: QueryRun | null;
    error: string | null;
  }
  let cliHistory = $state<CliHistoryEntry[]>([]);
  let cliBusy = $state(false);
  let cliCounter = $state(0);
  let pendingFlushCommand = $state<string | null>(null);
  let cliExporting = $state(false);
  let cliNotice = $state<{ id: number; notice: TransferNotice } | null>(null);

  onMount(() => {
    void loadList(true);
  });

  async function loadList(replace: boolean, cursorOverride: string | null | undefined = undefined) {
    listing = true;
    listError = null;
    const effectiveCursor =
      cursorOverride === undefined ? (replace ? null : listCursor) : cursorOverride;
    try {
      const req = buildScanRequest(effectiveCursor, LIMIT, pattern, keyType);
      const res = await scanKeys(connection, req);
      if (replace) keys = res.keys;
      else keys = [...keys, ...res.keys];
      listCursor = res.done ? null : res.nextCursor;
      done = res.done;
    } catch (err) {
      listError = describeInvokeError(err);
    } finally {
      listing = false;
    }
  }

  async function refreshList() {
    selected = null;
    page = null;
    inspectCursor = null;
    inspectError = null;
    await loadList(true, null);
  }

  async function loadMoreList() {
    if (done || listing) return;
    await loadList(false);
  }

  async function selectKey(key: RedisScanKey) {
    if (selected?.key === key.key) return;
    selected = key;
    page = null;
    inspectCursor = null;
    inspectError = null;
    await loadInspect(null, false);
  }

  async function loadInspect(cursorValue: string | null, append: boolean) {
    if (selected === null) return;
    inspecting = true;
    inspectError = null;
    try {
      const req = buildInspectRequest(selected, cursorValue, LIMIT);
      const res = await inspectKey(connection, req);
      if (append && page !== null) page = mergeInspectPage(page, res);
      else page = res;
      inspectCursor = res.done ? null : res.nextCursor;
    } catch (err) {
      inspectError = describeInvokeError(err);
    } finally {
      inspecting = false;
    }
  }

  async function loadMoreInspect() {
    if (page === null || inspecting || !viewHasMore(page)) return;
    await loadInspect(inspectCursor, true);
  }

  async function runEdit(request: ReturnType<typeof makeSetString>) {
    if (selected === null) return;
    editing = true;
    editError = null;
    try {
      const result: RedisEditResult = await editKey(connection, request);
      page = result.page;
      inspectCursor = result.page.done ? null : result.page.nextCursor;
    } catch (err) {
      editError = describeInvokeError(err);
    } finally {
      editing = false;
    }
  }

  async function doSetString() {
    if (selected === null || page === null || page.view.kind !== "scalar") return;
    await runEdit(makeSetString(selected.key, stringEdit, page.view.value));
  }
  async function doSetField() {
    if (selected === null) return;
    const field: RedisScalar = { kind: "text", text: hashField };
    const anchor = page !== null && page.view.kind === "hash" ? hashFieldAnchor(page, hashField) : null;
    await runEdit(makeSetField(selected.key, field, hashValue, anchor));
  }
  async function doDeleteField(field: RedisScalar, anchor: RedisScalar) {
    if (selected === null) return;
    await runEdit(makeDeleteField(selected.key, field, anchor));
  }
  async function doSetListItem() {
    if (selected === null) return;
    const idx = Number(listItemIndex);
    if (Number.isNaN(idx)) return;
    const anchor: RedisScalar =
      page?.view.kind === "list" && page.view.items[idx] !== undefined
        ? (page.view.items[idx].value as RedisScalar)
        : { kind: "nil" };
    await runEdit(makeSetListItem(selected.key, idx, listItemValue, anchor));
  }
  async function doAppendItem() {
    if (selected === null) return;
    await runEdit(makeAppendItem(selected.key, appendValue));
  }
  async function doRemoveListItem(index: number, anchor: RedisScalar) {
    if (selected === null) return;
    await runEdit(makeRemoveListItem(selected.key, index, anchor));
  }
  async function doAddMember(score: string | null) {
    if (selected === null) return;
    const member: RedisScalar = { kind: "text", text: memberValue };
    await runEdit(makeAddMember(selected.key, member, score));
  }
  async function doRemoveMember(member: RedisScalar, anchor: RedisScalar | null) {
    if (selected === null) return;
    await runEdit(makeRemoveMember(selected.key, member, anchor));
  }
  async function doExpire() {
    if (selected === null) return;
    const secs = Number(expireSeconds);
    if (Number.isNaN(secs)) return;
    await runEdit(makeExpire(selected.key, secs));
  }
  async function doPersist() {
    if (selected === null) return;
    await runEdit(makePersist(selected.key));
  }
  async function confirmDeleteKey() {
    if (selected === null) return;
    deleteBusy = true;
    try {
      await runEdit(makeDelete(selected.key));
      showDeleteKey = false;
      selected = null;
      page = null;
      await loadList(true, null);
    } catch (err) {
      editError = describeInvokeError(err);
    } finally {
      deleteBusy = false;
    }
  }

  async function executeCli(line: string) {
    cliBusy = true;
    const id = cliCounter++;
    try {
      const run = await runQuery(connection, line, null);
      cliHistory = [...cliHistory, { id, command: line, run, error: null }];
    } catch (err) {
      cliHistory = [...cliHistory, { id, command: line, run: null, error: describeInvokeError(err) }];
    } finally {
      cliBusy = false;
      cliInput = "";
    }
  }

  /**
   * The next block of a command's answer: the same command re-run windowed from
   * `offset`, swapped into the entry it belongs to. The console records nothing
   * extra — a page is a look further into an answer, not another command.
   */
  async function pageCli(id: number, offset: number) {
    const entry = cliHistory.find((kept) => kept.id === id);
    const current = entry?.run ?? null;
    const target = current?.sets[0];
    if (entry === undefined || current === null || target === undefined) return;
    try {
      const answer = await runQueryPage(connection, entry.command, target.line, offset);
      const block = answer.sets[0];
      if (block === undefined) return;
      cliHistory = cliHistory.map((kept) =>
        kept.id === id && kept.run !== null
          ? { ...kept, run: queryPageWithBlock(kept.run, 0, block) }
          : kept,
      );
    } catch (err) {
      const message = describeInvokeError(err);
      cliHistory = cliHistory.map((kept) => (kept.id === id ? { ...kept, error: message } : kept));
    }
  }

  function cliExportable(item: CliHistoryEntry): boolean {
    return item.run !== null && (item.run.sets[0]?.columns.length ?? 0) > 0;
  }

  async function exportCli(item: CliHistoryEntry, format: FileFormat) {
    const set = item.run?.sets[0] ?? null;
    if (cliExporting || set === null || set.columns.length === 0) return;
    cliExporting = true;
    cliNotice = null;
    try {
      const result = await exportGrid(
        buildGridExportRequest(format, item.command, set.columns, set.rows),
      );
      cliNotice = { id: item.id, notice: exportFeedback(result) };
    } catch (err) {
      cliNotice = { id: item.id, notice: errorFeedback(err) };
    } finally {
      cliExporting = false;
    }
  }

  async function submitCli() {
    const line = cliInput.trim();
    if (!line || cliBusy) return;
    let tokens: string[] = [];
    try {
      tokens = parseCliCommand(line);
    } catch (err) {
      cliHistory = [...cliHistory, { id: cliCounter++, command: line, run: null, error: String(err instanceof Error ? err.message : err) }];
      cliInput = "";
      return;
    }
    if (tokens.length === 0) return;
    if (cliRequiresConfirm(tokens)) {
      pendingFlushCommand = line;
      return;
    }
    await executeCli(line);
  }

  function confirmFlush() {
    const cmd = pendingFlushCommand;
    pendingFlushCommand = null;
    if (cmd !== null) void executeCli(cmd);
  }

  function cancelFlush() {
    pendingFlushCommand = null;
  }

  function keyLabel(k: RedisScanKey): string {
    const s = k.key;
    if (s.kind === "text") return s.text;
    if (s.kind === "binary") return `<binary ${s.byteLength} bytes>`;
    return "(nil)";
  }

  $effect(() => {
    pattern;
    keyType;
  });
</script>

<section class="redis-workspace">
  <div class="redis-layout">
    <aside class="keys-col">
      <header class="keys-head">
        <input
          class="keys-search"
          type="search"
          placeholder="MATCH pattern"
          bind:value={pattern}
          onkeydown={(e) => { if (e.key === "Enter") void loadList(true, null); }}
        />
        <select class="keys-type" bind:value={keyType} onchange={() => void loadList(true, null)}>
          <option value="">all types</option>
          <option value="string">string</option>
          <option value="hash">hash</option>
          <option value="list">list</option>
          <option value="set">set</option>
          <option value="zset">zset</option>
          <option value="stream">stream</option>
        </select>
        <button class="btn btn-ghost btn-sm" type="button" onclick={() => void refreshList()} disabled={listing}>
          <LineIcon name="search" size={14} />
          Refresh
        </button>
      </header>
      <div class="keys-list">
        {#if listError}
          <p class="list-error">{listError}</p>
        {/if}
        {#each keys as key (key.key)}
          <button
            class="key-row"
            class:is-selected={selected?.key === key.key}
            class:is-missing={isMissing(key)}
            type="button"
            onclick={() => void selectKey(key)}
          >
            <span class="key-name">{keyLabel(key)}</span>
            <span class="key-meta">
              <span class="key-type">{key.type}</span>
              <span class="key-ttl">{ttlLabel(key.ttl)}</span>
            </span>
          </button>
        {/each}
        {#if listing}
          <p class="list-loading">Loading…</p>
        {/if}
      </div>
      <footer class="keys-foot">
        {#if !done}
          <button class="btn btn-secondary btn-sm" type="button" onclick={() => void loadMoreList()} disabled={listing}>
            Load more
          </button>
        {:else}
          <span class="list-done">End of scan</span>
        {/if}
      </footer>
    </aside>

    <main class="value-panel">
      {#if selected === null}
        <div class="empty-state">
          <p>Select a key to inspect its value.</p>
        </div>
      {:else}
        <header class="value-head">
          <h3 class="value-key">{keyLabel(selected)}</h3>
          <span class="value-type">{page ? viewKindLabel(page.view) : selected.type}</span>
          <span class="value-ttl">{page ? ttlLabel(page.ttl) : ttlLabel(selected.ttl)}</span>
        </header>

        {#if inspectError}
          <p class="inspect-error">{inspectError}</p>
        {/if}

        {#if page?.view.kind === "missing"}
          <div class="missing-state">
            <p class="empty-title">la key ya no existe</p>
            <button class="btn btn-secondary btn-sm" type="button" onclick={() => void refreshList()}>
              Refresh
            </button>
          </div>
        {:else if page !== null}
          {@const v = page.view}
          {#if v.kind === "scalar"}
            <div class="scalar-view">
              <pre class="scalar-value">{formatScalar(v.value)}{formatScalarHex(v.value) ? `\n${formatScalarHex(v.value)}` : ""}</pre>
              {#if availableEditActions("scalar").includes("setString")}
                <div class="edit-row">
                  <input class="edit-input" bind:value={stringEdit} placeholder="new value" />
                  <button class="btn btn-primary btn-sm" type="button" onclick={() => void doSetString()} disabled={editing}>
                    SET
                  </button>
                </div>
              {/if}
            </div>
          {:else}
            <div class="collection-view">
              <div class="collection-bar">
                <span class="collection-total">{collectionTotal(v)} total</span>
                {#if viewHasMore(page)}
                  <button class="btn btn-secondary btn-sm" type="button" onclick={() => void loadMoreInspect()} disabled={inspecting}>
                    Load more
                  </button>
                {/if}
              </div>
              {#if v.kind === "hash"}
                <div class="hash-rows">
                  {#each v.entries as entry (entry.field)}
                    <div class="hash-row">
                      <span class="hash-field">{formatScalar(entry.field)}</span>
                      <span class="hash-value">{formatScalar(entry.value)}</span>
                      <button
                        class="btn btn-ghost btn-sm"
                        type="button"
                        onclick={() => void doDeleteField(entry.field, entry.value)}
                      >
                        <LineIcon name="trash" size={14} />
                      </button>
                    </div>
                  {/each}
                </div>
                <div class="edit-row">
                  <input class="edit-input" bind:value={hashField} placeholder="field" />
                  <input class="edit-input" bind:value={hashValue} placeholder="value" />
                  <button class="btn btn-primary btn-sm" type="button" onclick={() => void doSetField()} disabled={editing}>
                    HSET
                  </button>
                </div>
              {:else if v.kind === "list"}
                <div class="list-rows">
                  {#each v.items as item (item.index)}
                    <div class="list-row">
                      <span class="list-index">{item.index}</span>
                      <span class="list-value">{formatScalar(item.value)}</span>
                      <button
                        class="btn btn-ghost btn-sm"
                        type="button"
                        onclick={() => void doRemoveListItem(item.index, item.value)}
                      >
                        <LineIcon name="trash" size={14} />
                      </button>
                    </div>
                  {/each}
                </div>
                <div class="edit-row">
                  <input class="edit-input" bind:value={listItemIndex} placeholder="index" />
                  <input class="edit-input" bind:value={listItemValue} placeholder="value" />
                  <button class="btn btn-primary btn-sm" type="button" onclick={() => void doSetListItem()} disabled={editing}>
                    LSET
                  </button>
                </div>
                <div class="edit-row">
                  <input class="edit-input" bind:value={appendValue} placeholder="value" />
                  <button class="btn btn-secondary btn-sm" type="button" onclick={() => void doAppendItem()} disabled={editing}>
                    RPUSH
                  </button>
                </div>
              {:else if v.kind === "set"}
                <div class="set-rows">
                  {#each v.members as member (member)}
                    <div class="set-row">
                      <span>{formatScalar(member)}</span>
                      <button class="btn btn-ghost btn-sm" type="button" onclick={() => void doRemoveMember(member, null)}>
                        <LineIcon name="trash" size={14} />
                      </button>
                    </div>
                  {/each}
                </div>
                <div class="edit-row">
                  <input class="edit-input" bind:value={memberValue} placeholder="member" />
                  <button class="btn btn-primary btn-sm" type="button" onclick={() => void doAddMember(null)} disabled={editing}>
                    SADD
                  </button>
                </div>
              {:else if v.kind === "zset"}
                <div class="zset-rows">
                  {#each v.members as m (m.member)}
                    <div class="zset-row">
                      <span class="zset-score">{m.score}</span>
                      <span>{formatScalar(m.member)}</span>
                      <button class="btn btn-ghost btn-sm" type="button" onclick={() => void doRemoveMember(m.member, null)}>
                        <LineIcon name="trash" size={14} />
                      </button>
                    </div>
                  {/each}
                </div>
                <div class="edit-row">
                  <input class="edit-input" bind:value={memberValue} placeholder="member" />
                  <input class="edit-input" bind:value={memberScore} placeholder="score" />
                  <button class="btn btn-primary btn-sm" type="button" onclick={() => void doAddMember(memberScore || null)} disabled={editing}>
                    ZADD
                  </button>
                </div>
              {:else if v.kind === "stream"}
                <div class="stream-rows">
                  {#each v.entries as entry (entry.id)}
                    <div class="stream-row">
                      <span class="stream-id">{entry.id}</span>
                      <span class="stream-fields">
                        {#each entry.fields as f (f.field)}
                          {formatScalar(f.field)}={formatScalar(f.value)}{" "}
                        {/each}
                      </span>
                    </div>
                  {/each}
                </div>
              {/if}

              {#if availableEditActions(v.kind).includes("expire")}
                <div class="ttl-row">
                  <input class="edit-input" bind:value={expireSeconds} placeholder="seconds" />
                  <button class="btn btn-secondary btn-sm" type="button" onclick={() => void doExpire()} disabled={editing}>
                    EXPIRE
                  </button>
                  <button class="btn btn-secondary btn-sm" type="button" onclick={() => void doPersist()} disabled={editing}>
                    PERSIST
                  </button>
                </div>
              {/if}
              {#if editError}
                <p class="edit-error">{editError}</p>
              {/if}
              <div class="delete-row">
                <button
                  class="btn btn-danger btn-sm"
                  type="button"
                  onclick={() => (showDeleteKey = true)}
                >
                  Delete key
                </button>
              </div>
            </div>
          {/if}
        {:else if inspecting}
          <p class="inspect-loading">Loading…</p>
        {/if}
      {/if}
    </main>
  </div>

  <section class="cli-console">
    <header class="cli-head">
      <span class="cli-title">CLI</span>
    </header>
    <div class="cli-body">
      {#each cliHistory as item (item.id)}
        <div class="cli-entry">
          <div class="cli-cmd">&gt; {item.command}</div>
          {#if item.error}
            <p class="cli-error">{item.error}</p>
          {:else if item.run}
            {#snippet cliExport()}
              <div class="cli-export">
                <button
                  class="btn btn-secondary"
                  type="button"
                  onclick={() => void exportCli(item, "csv")}
                  disabled={cliExporting || !cliExportable(item)}
                  title="Export this result set to CSV"
                >
                  Export CSV
                </button>
                <button
                  class="btn btn-secondary"
                  type="button"
                  onclick={() => void exportCli(item, "json")}
                  disabled={cliExporting || !cliExportable(item)}
                  title="Export this result set to JSON"
                >
                  Export JSON
                </button>
              </div>
            {/snippet}
            <QueryResults
              sets={item.run.sets}
              active={0}
              onSelect={() => {}}
              exportActions={cliExport}
              onPage={(offset) => pageCli(item.id, offset)}
            />
            {#if cliNotice?.id === item.id}
              <NoticeBanner notice={cliNotice.notice} onDismiss={() => (cliNotice = null)} />
            {/if}
            {#if item.run.failure}
              <p class="cli-error">{item.run.failure.message}</p>
            {/if}
          {/if}
        </div>
      {/each}
    </div>
    <footer class="cli-foot">
      <input
        class="cli-input"
        type="text"
        placeholder="redis command"
        bind:value={cliInput}
        onkeydown={(e) => { if (e.key === "Enter") void submitCli(); }}
        disabled={cliBusy}
      />
      <button class="btn btn-primary btn-sm" type="button" onclick={() => void submitCli()} disabled={cliBusy}>
        Run
      </button>
    </footer>
  </section>
</section>

{#if showDeleteKey && selected !== null}
  <ConfirmDialog
    title="Delete key"
    body={`Delete key "${keyLabel(selected)}"? This cannot be undone.`}
    confirmLabel="Delete"
    busy={deleteBusy}
    onConfirm={() => void confirmDeleteKey()}
    onCancel={() => (showDeleteKey = false)}
  />
{/if}

{#if pendingFlushCommand !== null}
  <ConfirmDialog
    title="Confirm"
    body={`Run ${pendingFlushCommand}? This clears the keyspace.`}
    confirmLabel="Run"
    onConfirm={confirmFlush}
    onCancel={cancelFlush}
  />
{/if}

<style>
  .redis-workspace {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
    min-width: 0;
    gap: 8px;
    padding: 8px;
  }
  .redis-layout {
    display: grid;
    grid-template-columns: 280px 1fr;
    gap: 8px;
    flex: 1;
    min-height: 0;
    min-width: 0;
  }
  .keys-col {
    display: flex;
    flex-direction: column;
    min-height: 0;
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    overflow: hidden;
  }
  .keys-head {
    display: flex;
    gap: 4px;
    padding: 6px;
    flex-wrap: wrap;
    border-bottom: 1px solid var(--border);
  }
  .keys-search { flex: 1 1 120px; }
  .keys-type { width: 110px; }
  .keys-list {
    flex: 1;
    overflow: auto;
    min-height: 0;
  }
  .key-row {
    display: flex;
    flex-direction: column;
    width: 100%;
    text-align: left;
    padding: 6px 8px;
    border: none;
    border-bottom: 1px solid var(--border);
    background: transparent;
    cursor: pointer;
  }
  .key-row.is-selected { background: var(--surface-selected); }
  .key-row.is-missing { opacity: 0.6; }
  .key-name { font-family: var(--font-code); font-size: var(--font-size-body); word-break: break-all; }
  .key-meta { display: flex; justify-content: space-between; font-size: var(--font-size-small); color: var(--text-muted); }
  .list-error, .list-loading, .list-done { padding: 8px; font-size: var(--font-size-body); }
  .keys-foot { padding: 6px; border-top: 1px solid var(--border); }
  .value-panel {
    display: flex;
    flex-direction: column;
    min-height: 0;
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    padding: 8px;
    overflow: auto;
    gap: 8px;
  }
  .value-head { display: flex; gap: 8px; align-items: baseline; }
  .value-key { margin: 0; font-family: var(--font-code); }
  .value-type, .value-ttl { font-size: var(--font-size-body); color: var(--text-muted); }
  .scalar-value {
    background: var(--surface-selected);
    padding: 8px;
    border-radius: var(--radius-sm);
    white-space: pre-wrap;
    word-break: break-all;
    max-height: 240px;
    overflow: auto;
  }
  .edit-row, .ttl-row, .delete-row {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
    align-items: center;
  }
  .edit-input { flex: 1; min-width: 120px; }
  .missing-state, .empty-state { display: flex; flex-direction: column; gap: 8px; }
  .collection-bar { display: flex; justify-content: space-between; align-items: center; }
  .inspect-error, .edit-error, .cli-error { color: var(--error-text); font-size: var(--font-size-body); }
  .cli-console {
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    min-height: 160px;
    display: flex;
    flex-direction: column;
  }
  .cli-head { padding: 6px 10px; border-bottom: 1px solid var(--border); }
  .cli-title { font-weight: var(--font-weight-strong); }
  .cli-body { flex: 1; overflow: auto; padding: 6px; }
  .cli-entry { margin-bottom: 8px; }
  .cli-cmd { font-family: var(--font-code); font-size: var(--font-size-body); }
  .cli-export { display: flex; align-items: center; gap: 6px; }
  .cli-export .btn { height: 28px; padding: 0 10px; }
  .cli-foot { display: flex; gap: 6px; padding: 6px; border-top: 1px solid var(--border); }
  .cli-input { flex: 1; }
  .hash-row, .list-row, .set-row, .zset-row, .stream-row {
    display: flex;
    gap: 8px;
    align-items: center;
    padding: 4px 0;
    border-bottom: 1px solid var(--border);
  }
  .hash-field { font-weight: var(--font-weight-strong); min-width: 100px; }
  .hash-value { flex: 1; word-break: break-all; }
  .list-index { width: 40px; color: var(--text-muted); }
  .list-value { flex: 1; word-break: break-all; }
  .zset-score { width: 60px; color: var(--text-muted); }
  .stream-id { font-family: var(--font-code); }
  .btn-sm { padding: 4px 8px; font-size: var(--font-size-body); }
  @media (max-width: 900px) {
    .redis-layout { grid-template-columns: 1fr; }
  }
</style>
