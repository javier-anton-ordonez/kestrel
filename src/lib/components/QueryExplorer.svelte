<script lang="ts">
  // Saved-query explorer shared by the SQL and Python workspaces — KES-9,
  // scoped to one workspace's own folder by KES-88: the store answers with
  // the connection's whole tree, and `filterBySubtree` keeps only the rows
  // under `SQL/` or `Python/`, so every row, name and move target below lives
  // inside this workspace's subtree.
  //
  // The dialog is where a name is born, and the explorer owns its extension
  // (KES-90): the field asks for the name only, the fixed suffix sits next to
  // it, and `normalizeQueryName` puts this workspace's extension on whatever
  // is typed — in create and in rename alike, so no dialog can produce a file
  // its own explorer would not list.
  //
  // What the panel shows is decided in `../queryTree`: the backend answers a flat
  // list of relative paths, and nesting, order, what is open and what a name may
  // be are presentation, so they are tested there without a disk. This component
  // loads the list, draws the rows and owns the two pieces of state only a user
  // can produce: which folders are open, and the name being typed.
  //
  // Every mutation reloads the list instead of patching it in place. The store is
  // the authority on what is on disk, and patching would let the panel show a
  // rename or a move that the filesystem refused.
  import { untrack } from "svelte";
  import {
    createQueryNode,
    deleteQueryNode,
    describeInvokeError,
    listQueries,
    moveQueryNode,
    readQuery,
    renameQueryNode,
  } from "../api";
  import ConfirmDialog from "./ConfirmDialog.svelte";
  import LineIcon from "./LineIcon.svelte";
  import {
    buildTree,
    expandTo,
    filterByExtension,
    filterBySubtree,
    isSameFolder,
    moveTargets,
    nameError,
    normalizeQueryName,
    queryBaseName,
    subtreeFor,
    toggleExpanded,
    visibleRows,
    type QueryNode,
    type TreeRow,
  } from "../queryTree";
  import type { ConnectionEntry, QueryNodeKind } from "../types";

  let {
    connection,
    onOpen,
    extension,
  }: {
    connection: ConnectionEntry;
    /** A query the user chose: its path and its text, as the store returned them. */
    onOpen: (query: { path: string; content: string }) => void;
    /** Only files of this extension are listed, and only inside this
     *  workspace's own folder: one store serves both workspaces, so the
     *  Python panel asks for `py` and gets the `Python/` subtree. */
    extension?: "sql" | "py";
  } = $props();

  const isScripts = $derived(extension === "py");
  const subtree = $derived(subtreeFor(extension));
  const defaultExtension = $derived(extension ?? "sql");
  const title = $derived(isScripts ? "Saved scripts" : "Saved queries");
  const fileWord = $derived(isScripts ? "script" : "query");
  const filesWord = $derived(isScripts ? "scripts" : "queries");

  let nodes = $state<QueryNode[]>([]);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let expanded = $state<ReadonlySet<string>>(new Set<string>());
  let selected = $state<string | null>(null);
  let opening = $state<string | null>(null);
  let busy = $state(false);

  /** The name being typed, and what it is for. */
  let draft = $state<{
    mode: "create" | "rename";
    kind: QueryNodeKind;
    /** The folder a new node goes into, or the node being renamed. */
    parent: string;
    /** The path being renamed, empty when creating. */
    path: string;
    name: string;
  } | null>(null);

  let draftInput = $state<HTMLInputElement | null>(null);

  // The name is the whole point of the draft form, so the field takes the focus
  // when the form appears. Reading only the element and whether a draft is open
  // keeps it from stealing the focus back while the user types.
  $effect(() => {
    const input = draftInput;
    if (draft !== null && input !== null) input.focus();
  });

  let pendingDelete = $state<{ path: string; name: string; isFolder: boolean } | null>(null);
  let moveTo = $state<string>("");

  const tree = $derived(
    buildTree(filterByExtension(filterBySubtree(nodes, subtree), extension), expanded),
  );
  const rows = $derived(visibleRows(tree));
  const selectedRow = $derived(rows.find((row) => row.path === selected) ?? null);
  const draftFinalName = $derived(
    draft === null
      ? ""
      : draft.kind === "query"
        ? normalizeQueryName(draft.name, defaultExtension)
        : draft.name.trim(),
  );
  const draftSiblings = $derived.by(() => {
    if (draft === null) return [];
    const current = draft;
    const siblings = siblingsOf(current.mode === "create" ? current.parent : parentOf(current.path));
    return current.mode === "rename"
      ? siblings.filter((node) => node.path !== current.path)
      : siblings;
  });
  const draftError = $derived(
    draft === null
      ? null
      : nameError(
          draftFinalName,
          draft.kind,
          draftSiblings,
          draft.kind === "query" ? defaultExtension : undefined,
        ),
  );
  const targets = $derived(selected === null ? [] : moveTargets(tree, selected));

  function parentOf(path: string): string {
    const cut = path.lastIndexOf("/");
    return cut < 0 ? "" : path.slice(0, cut);
  }

  function siblingsOf(parent: string): QueryNode[] {
    return nodes.filter((node) => parentOf(node.path) === parent);
  }

  // The list is per connection, so it is loaded when this mounts and again on
  // every change of connection. A refresh that hands over the same connection
  // does not re-read.
  let loadedConnection: string | null = null;

  $effect(() => {
    const id = connection.id;
    untrack(() => {
      if (id === loadedConnection) return;
      loadedConnection = id;
      // Another database's queries are not a stale read of this one's, so the
      // panel starts empty rather than showing names that may not exist here.
      nodes = [];
      expanded = new Set();
      selected = null;
      void load();
    });
  });

  // Two Refresh clicks leave two reads in flight and the slower one would land
  // last, showing an older tree and clearing `loading` while the newer read is
  // still on its way.
  let loadVersion = 0;

  async function load() {
    const version = ++loadVersion;
    loading = true;
    error = null;
    try {
      const next = await listQueries(connection.id);
      if (version !== loadVersion) return;
      nodes = next;
      if (selected !== null && !next.some((node) => node.path === selected)) selected = null;
    } catch (err) {
      if (version !== loadVersion) return;
      error = describeInvokeError(err);
    } finally {
      if (version === loadVersion) loading = false;
    }
  }

  function toggle(path: string) {
    expanded = toggleExpanded(expanded, path);
  }

  function startCreate(kind: QueryNodeKind) {
    const parent = selectedRow?.kind === "folder" ? selectedRow.path : parentOf(selected ?? "");
    draft = { mode: "create", kind, parent: parent === "" ? subtree : parent, path: "", name: "" };
  }

  function startRename(row: TreeRow) {
    draft = {
      mode: "rename",
      kind: row.kind,
      parent: "",
      path: row.path,
      name: row.kind === "query" ? queryBaseName(row.name) : row.name,
    };
  }

  async function commitDraft() {
    if (draft === null || draftError !== null || busy) return;
    const name = draftFinalName;
    busy = true;
    error = null;
    try {
      if (draft.mode === "create") {
        const node = await createQueryNode(connection.id, draft.parent, name, draft.kind);
        await load();
        // A folder the user just made is opened: they made it to put something in
        // it, and an explorer that leaves the new folder closed looks broken.
        if (node.kind === "folder") expanded = toggleExpanded(expanded, node.path);
        selected = node.path;
        // A query the user just made is empty; opening it is what lets them fill it
        // in, and the store is the one that reads it back.
        if (node.kind === "query") await openQuery(node.path);
      } else {
        const node = await renameQueryNode(connection.id, draft.path, name);
        await load();
        expanded = renameIn(expanded, draft.path, node.path);
        selected = node.path;
      }
      draft = null;
    } catch (err) {
      error = describeInvokeError(err);
    } finally {
      busy = false;
    }
  }

  /** Keep the folders that were open open, under the node's new path. */
  function renameIn(open: ReadonlySet<string>, from: string, to: string): Set<string> {
    return new Set([...open].map((path) => (path === from ? to : path)));
  }

  function cancelDraft() {
    draft = null;
  }

  function askDelete(row: TreeRow) {
    moveTo = "";
    pendingDelete = {
      path: row.path,
      name: row.name,
      isFolder: row.kind === "folder",
    };
  }

  async function confirmDelete() {
    if (pendingDelete === null || busy) return;
    busy = true;
    error = null;
    try {
      await deleteQueryNode(connection.id, pendingDelete.path);
      pendingDelete = null;
      selected = null;
      await load();
    } catch (err) {
      error = describeInvokeError(err);
    } finally {
      busy = false;
    }
  }

  function cancelDelete() {
    pendingDelete = null;
  }

  async function performMove() {
    if (selected === null || moveTo === "" || busy) return;
    if (isSameFolder(selected, moveTo)) return;
    busy = true;
    error = null;
    try {
      const node = await moveQueryNode(connection.id, selected, moveTo);
      await load();
      // The node just landed somewhere; opening the way to it is what shows the
      // user where it went, instead of watching it vanish from the tree.
      expanded = expandTo(expanded, node.path);
      selected = node.path;
    } catch (err) {
      error = describeInvokeError(err);
    } finally {
      busy = false;
    }
  }

  async function openQuery(path: string) {
    if (busy || opening !== null) return;
    selected = path;
    opening = path;
    error = null;
    try {
      const query = await readQuery(connection.id, path);
      onOpen({ path: query.path, content: query.content });
    } catch (err) {
      error = describeInvokeError(err);
    } finally {
      opening = null;
    }
  }
</script>

<section class="explorer" aria-label={title}>
  <header class="explorer-head">
    <h2 class="explorer-title">{title}</h2>
    <div class="head-actions">
      <button
        class="btn btn-ghost"
        type="button"
        title="New folder"
        onclick={() => startCreate("folder")}
      >
        New folder
      </button>
      <button
        class="btn btn-ghost"
        type="button"
        title={`New ${fileWord}`}
        onclick={() => startCreate("query")}
      >
        New {fileWord}
      </button>
      <button
        class="btn btn-ghost"
        type="button"
        title="Refresh"
        onclick={() => void load()}
        disabled={loading}
      >
        {loading ? "Refreshing…" : "Refresh"}
      </button>
    </div>
  </header>

  {#if draft !== null}
    <form
      class="draft"
      onsubmit={(event) => {
        event.preventDefault();
        void commitDraft();
      }}
    >
      <input
        class="field-input draft-input"
        type="text"
        bind:this={draftInput}
        bind:value={draft.name}
        placeholder={draft.kind === "query" ? "name" : "folder name"}
        aria-label={draft.mode === "create" ? "New name" : "New name for the rename"}
      />
      {#if draft.kind === "query"}
        <span class="draft-suffix">.{defaultExtension}</span>
      {/if}
      <button class="btn btn-primary" type="submit" disabled={draftError !== null || busy}>
        {draft.mode === "create" ? "Create" : "Rename"}
      </button>
      <button class="btn btn-ghost" type="button" onclick={cancelDraft}>Cancel</button>
      {#if draftError !== null}
        <p class="draft-error">{draftError}</p>
      {/if}
    </form>
  {/if}

  {#if error !== null}
    <p class="tree-error" role="alert">{error}</p>
  {/if}

  {#if loading && nodes.length === 0}
    <p class="tree-note">Loading saved {filesWord}…</p>
  {:else if rows.length === 0}
    <p class="tree-note">
      Nothing saved yet. A {fileWord} you save lands here, in this connection's own folder.
    </p>
  {:else}
    <ul class="tree">
      {#each rows as row (row.path)}
        <li class="tree-row" class:is-selected={row.path === selected}>
          <button
            class="row-twisty"
            type="button"
            tabindex={row.hasChildren ? 0 : -1}
            aria-label={row.expanded ? `Collapse ${row.name}` : `Expand ${row.name}`}
            onclick={() => toggle(row.path)}
          >
            {#if row.hasChildren}
              <span class="chevron" class:chevron--open={row.expanded} aria-hidden="true">
                <LineIcon name="chevronDown" size={14} />
              </span>
            {/if}
          </button>
          <button
            class="row-label"
            type="button"
            style:padding-left={`${row.depth * 12}px`}
            onclick={() =>
              row.kind === "query" ? void openQuery(row.path) : (selected = row.path)}
          >
            <LineIcon name={row.kind === "folder" ? "folder" : "code"} size={14} />
            <span class="row-name">{row.name}</span>
          </button>
          {#if opening === row.path}
            <span class="row-note">Opening…</span>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}

  {#if selectedRow !== null}
    <footer class="row-actions">
      <button class="btn btn-ghost" type="button" onclick={() => startRename(selectedRow)}>
        Rename
      </button>
      <button class="btn btn-ghost" type="button" onclick={() => askDelete(selectedRow)}>
        Delete
      </button>
      <select
        class="field-input move-select"
        aria-label="Move into folder"
        bind:value={moveTo}
        onchange={() => void performMove()}
      >
        <option value="">Move to…</option>
        <option value={subtree}>root</option>
        {#each targets as target (target.path)}
          <option value={target.path}>{target.path === "" ? "root" : target.path}</option>
        {/each}
      </select>
      <button
        class="btn btn-ghost"
        type="button"
        disabled={moveTo === "" || isSameFolder(selectedRow.path, moveTo)}
        onclick={() => void performMove()}
      >
        Move
      </button>
    </footer>
  {/if}
</section>

{#if pendingDelete !== null}
  <ConfirmDialog
    title={pendingDelete.isFolder ? "Delete folder" : `Delete ${fileWord}`}
    body={
      pendingDelete.isFolder
        ? `Delete "${pendingDelete.name}" and everything inside it? This cannot be undone.`
        : `Delete "${pendingDelete.name}"? This cannot be undone.`
    }
    confirmLabel="Delete"
    busyLabel="Deleting…"
    busy={busy}
    error={error}
    onCancel={cancelDelete}
    onConfirm={() => void confirmDelete()}
  />
{/if}

<style>
  .explorer {
    display: flex;
    flex-direction: column;
    width: 260px;
    min-width: 200px;
    border-right: 1px solid var(--border);
    overflow: hidden;
  }

  .explorer-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 10px 12px;
    border-bottom: 1px solid var(--border);
  }

  .explorer-title {
    margin: 0;
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-strong);
  }

  .head-actions {
    display: flex;
    gap: 2px;
  }

  .tree {
    flex: 1;
    margin: 0;
    padding: 4px 0;
    list-style: none;
    overflow-y: auto;
  }

  .tree-row {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 0 8px;
  }

  .tree-row.is-selected {
    background: var(--surface-selected, rgba(40, 104, 246, 0.1));
  }

  .row-twisty {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 18px;
    height: 24px;
    padding: 0;
    border: none;
    background: none;
    color: var(--text-muted);
    cursor: pointer;
  }

  .row-label {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: 1;
    min-width: 0;
    padding: 3px 4px;
    border: none;
    background: none;
    color: var(--text-primary);
    font-size: var(--font-size-body);
    text-align: left;
    cursor: pointer;
  }

  .row-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .chevron {
    display: flex;
    transition: transform 120ms ease;
    transform: rotate(-90deg);
  }

  .chevron--open {
    transform: none;
  }

  .row-note {
    color: var(--text-muted);
    font-size: var(--font-size-small);
  }

  .tree-note,
  .tree-error {
    margin: 0;
    padding: 12px;
    color: var(--text-muted);
    font-size: var(--font-size-body);
  }

  .tree-error {
    color: var(--error-text);
  }

  .draft {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px;
    padding: 8px 12px;
    border-bottom: 1px solid var(--border);
  }

  .draft-input {
    flex: 1;
    width: auto;
    min-width: 80px;
  }

  .draft-suffix {
    color: var(--text-muted);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
  }

  .draft-error {
    flex-basis: 100%;
    margin: 0;
    color: var(--error-text);
    font-size: var(--font-size-body);
  }

  .row-actions {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 8px 12px;
    border-top: 1px solid var(--border);
  }

  .move-select {
    flex: 1;
    width: auto;
    min-width: 0;
  }
</style>