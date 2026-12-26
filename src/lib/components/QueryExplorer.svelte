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
  // What the panel shows is decided in `../queryTree`, and what a right-click
  // or a bare key offers in `../explorerMenu`: nesting, order, what is open,
  // what a name may be and the shape of the menu are presentation, so they are
  // tested there without a disk. This component loads the list, draws the rows
  // and owns the pieces of state only a user can produce: which folders are
  // open, the name being typed, the menu on screen and the row under a drag.
  //
  // Every mutation reloads the list instead of patching it in place. The store
  // is the authority on what is on disk, and patching would let the panel show
  // a rename or a move that the filesystem refused.
  //
  // Moving is drag-and-drop only (KES-75, absorbed KES-76): a row dragged onto
  // a folder — or onto the panel's empty background, which is the workspace
  // root — moves there, and the footer keeps only the two actions the context
  // menu and the F2/Delete shortcuts also reach.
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
    contextActions,
    menuHint,
    menuLabel,
    shortcutAction,
    type ExplorerAction,
    type MenuTarget,
  } from "../explorerMenu";
  import {
    buildTree,
    canMoveInto,
    expandTo,
    filterByExtension,
    filterBySubtree,
    nameError,
    normalizeQueryName,
    queryBaseName,
    rowIconFor,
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
  const title = $derived(isScripts ? "Scripts" : "Queries");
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

  let menu = $state<{ x: number; y: number; target: MenuTarget; row: TreeRow } | null>(null);
  let dragging = $state<string | null>(null);
  let dropTarget = $state<string | null>(null);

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

  function startCreate(kind: QueryNodeKind, parent?: string) {
    const fallback = selectedRow?.kind === "folder" ? selectedRow.path : parentOf(selected ?? "");
    const chosen = parent ?? fallback;
    draft = { mode: "create", kind, parent: chosen === "" ? subtree : chosen, path: "", name: "" };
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

  async function moveNode(path: string, target: string) {
    if (busy || !canMoveInto(path, target)) return;
    busy = true;
    error = null;
    try {
      const node = await moveQueryNode(connection.id, path, target);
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

  function openMenu(event: MouseEvent, row: TreeRow) {
    event.preventDefault();
    menu = {
      x: Math.max(4, Math.min(event.clientX, window.innerWidth - 176)),
      y: Math.max(4, Math.min(event.clientY, window.innerHeight - 180)),
      target: row.kind === "folder" ? "folder" : "query",
      row,
    };
  }

  function windowPointer(event: PointerEvent) {
    if (menu === null) return;
    const target = event.target as Element | null;
    if (target !== null && typeof target.closest === "function" && target.closest(".ctx-menu")) {
      return;
    }
    menu = null;
  }

  function windowKeydown(event: KeyboardEvent) {
    if (event.key === "Escape" && menu !== null) menu = null;
  }

  function runAction(action: ExplorerAction) {
    const current = menu;
    menu = null;
    if (current === null) return;
    if (action === "open") void openQuery(current.row.path);
    else if (action === "rename") startRename(current.row);
    else if (action === "delete") askDelete(current.row);
    else if (action === "newFile") startCreate("query", parentForMenu(current.row));
    else startCreate("folder", parentForMenu(current.row));
  }

  function parentForMenu(row: TreeRow): string {
    return row.kind === "folder" ? row.path : parentOf(row.path);
  }

  function rowKeydown(event: KeyboardEvent, row: TreeRow) {
    const action = shortcutAction(event);
    if (action === null) return;
    menu = null;
    event.preventDefault();
    if (action === "rename") startRename(row);
    else askDelete(row);
  }

  function rowAt(target: unknown): HTMLElement | null {
    if (typeof (target as HTMLElement | null)?.closest !== "function") return null;
    return (target as HTMLElement).closest(".tree-row");
  }

  function rowDragstart(event: DragEvent, row: TreeRow) {
    dragging = row.path;
    event.dataTransfer?.setData("text/plain", row.path);
  }

  function rowDragend() {
    dragging = null;
    dropTarget = null;
  }

  function treeDragover(event: DragEvent) {
    if (dragging === null) return;
    const row = rowAt(event.target);
    const candidate =
      row === null ? subtree : row.dataset.kind === "folder" ? row.dataset.path ?? null : null;
    if (candidate === null || !canMoveInto(dragging, candidate)) {
      dropTarget = null;
      return;
    }
    event.preventDefault();
    if (event.dataTransfer !== null) event.dataTransfer.dropEffect = "move";
    dropTarget = candidate;
  }

  function treeDrop(event: DragEvent) {
    const row = rowAt(event.target);
    const path = dragging;
    dragging = null;
    dropTarget = null;
    if (path === null) return;
    const target =
      row === null ? subtree : row.dataset.kind === "folder" ? row.dataset.path ?? null : null;
    if (target === null || !canMoveInto(path, target)) return;
    event.preventDefault();
    void moveNode(path, target);
  }
</script>

<svelte:window onpointerdown={windowPointer} onkeydown={windowKeydown} />

<section class="explorer" aria-label={title}>
  <header class="explorer-head">
    <h2 class="explorer-title">{title}</h2>
    <div class="head-actions">
      <button
        class="icon-btn"
        type="button"
        title="New folder"
        aria-label="New folder"
        onclick={() => startCreate("folder")}
      >
        <LineIcon name="folderPlus" size={14} />
      </button>
      <button
        class="icon-btn"
        type="button"
        title={`New ${fileWord}`}
        aria-label={`New ${fileWord}`}
        onclick={() => startCreate("query")}
      >
        <LineIcon name="plus" size={14} />
      </button>
      <button
        class="icon-btn"
        type="button"
        title="Refresh"
        aria-label="Refresh"
        onclick={() => void load()}
        disabled={loading}
      >
        <span class:spin={loading}><LineIcon name="refresh" size={14} /></span>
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
      <button
        class="icon-btn draft-confirm"
        type="submit"
        title={draft.mode === "create" ? "Create" : "Rename"}
        aria-label={draft.mode === "create" ? "Create" : "Rename"}
        disabled={draftError !== null || busy}
      >
        <LineIcon name="check" size={14} />
      </button>
      <button
        class="icon-btn"
        type="button"
        title="Cancel"
        aria-label="Cancel"
        onclick={cancelDraft}
      >
        <LineIcon name="close" size={14} />
      </button>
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
    <ul
      class="tree"
      class:is-drop-root={dropTarget === subtree}
      ondragover={treeDragover}
      ondrop={treeDrop}
    >
      {#each rows as row (row.path)}
        <li
          class="tree-row"
          class:is-selected={row.path === selected}
          class:is-dragging={dragging === row.path}
          class:is-drop-target={dropTarget === row.path}
          data-path={row.path}
          data-kind={row.kind}
          draggable="true"
          style:padding-left={`${8 + row.depth * 16}px`}
          oncontextmenu={(event) => openMenu(event, row)}
          ondragstart={(event) => rowDragstart(event, row)}
          ondragend={rowDragend}
        >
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
            onkeydown={(event) => rowKeydown(event, row)}
            onclick={() =>
              row.kind === "query" ? void openQuery(row.path) : (selected = row.path)}
          >
            <LineIcon name={rowIconFor(row.kind, row.extension)} size={14} />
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
    </footer>
  {/if}
</section>

{#if menu !== null}
  <div class="ctx-menu" role="menu" style:left={`${menu.x}px`} style:top={`${menu.y}px`}>
    {#each contextActions(menu.target) as entry (entry)}
      {#if entry === "separator"}
        <div class="ctx-sep" role="separator"></div>
      {:else}
        <button class="ctx-item" type="button" role="menuitem" onclick={() => runAction(entry)}>
          <span>{menuLabel(entry)}</span>
          {#if menuHint(entry) !== null}
            <span class="ctx-hint">{menuHint(entry)}</span>
          {/if}
        </button>
      {/if}
    {/each}
  </div>
{/if}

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
    gap: 6px;
    padding: 6px 6px 6px 10px;
    border-bottom: 1px solid var(--border);
  }

  .explorer-title {
    margin: 0;
    color: var(--text-muted);
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-strong);
    letter-spacing: 0.04em;
    text-transform: uppercase;
    user-select: none;
  }

  .head-actions {
    display: flex;
    gap: 2px;
  }

  .head-actions .icon-btn:disabled {
    opacity: 0.45;
    cursor: default;
  }

  .head-actions .icon-btn:disabled:hover {
    background: transparent;
    color: var(--text-muted);
  }

  .head-actions .spin {
    display: flex;
    animation: kestrel-spin 900ms linear infinite;
  }

  .tree {
    flex: 1;
    margin: 0;
    padding: 6px 0;
    list-style: none;
    overflow-y: auto;
  }

  .tree.is-drop-root {
    background: rgba(40, 104, 246, 0.06);
  }

  .tree-row {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 0 8px;
    border-radius: var(--radius-sm);
  }

  .tree-row:hover {
    background: var(--surface-hover);
  }

  .tree-row.is-selected {
    background: var(--surface-selected, rgba(40, 104, 246, 0.1));
  }

  .tree-row.is-dragging {
    opacity: 0.5;
  }

  .tree-row.is-drop-target {
    background: rgba(40, 104, 246, 0.14);
    box-shadow: inset 0 0 0 1px var(--accent);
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
    color: var(--text-secondary);
    cursor: pointer;
  }

  .row-twisty:hover {
    color: var(--text-primary);
  }

  .row-label {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: 1;
    min-width: 0;
    padding: 4px 6px;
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

  .draft-confirm:disabled {
    opacity: 0.45;
    cursor: default;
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
    gap: 6px;
    padding: 10px 12px;
    border-top: 1px solid var(--border);
  }

  .ctx-menu {
    position: fixed;
    z-index: 60;
    min-width: 168px;
    padding: 4px;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    box-shadow: 0 10px 28px rgba(0, 0, 0, 0.35);
  }

  .ctx-item {
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;
    padding: 5px 8px;
    border: none;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--text-primary);
    font-size: var(--font-size-body);
    text-align: left;
    cursor: pointer;
  }

  .ctx-item:hover {
    background: var(--surface-hover);
  }

  .ctx-hint {
    margin-left: auto;
    color: var(--text-muted);
    font-family: var(--font-code);
    font-size: var(--font-size-small);
  }

  .ctx-sep {
    height: 1px;
    margin: 4px 6px;
    background: var(--border);
  }
</style>
