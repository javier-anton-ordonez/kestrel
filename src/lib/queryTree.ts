import type { QueryNode, QueryNodeKind } from "./types";
import type { LineIconName } from "./icons";

/**
 * The saved-query tree the explorer renders — KES-9.
 *
 * The backend sends a flat list of relative paths (`queries.rs`) because that is
 * what a filesystem walk is. Nesting, ordering, what is expanded and what a name
 * may be are all presentation, so they live here where they can be tested without
 * a disk, a Tauri or a browser. The component draws rows and calls the store.
 */

export type { QueryNode, QueryNodeKind } from "./types";

/** A node placed in its tree, with everything a row needs to draw itself. */
interface TreeNode {
  name: string;
  path: string;
  kind: QueryNodeKind;
  extension: string | null;
  sizeBytes: number | null;
  modifiedMs: number | null;
  /** 0 at the connection root, +1 per folder. */
  depth: number;
  expanded: boolean;
  children: TreeNode[];
}

/** One line of the tree as the panel iterates it. */
export interface TreeRow extends TreeNode {
  hasChildren: boolean;
}

function parentOf(path: string): string {
  const cut = path.lastIndexOf("/");
  return cut < 0 ? "" : path.slice(0, cut);
}

function cleanParent(parent: string): string {
  return parent.trim().replace(/^\/+|\/+$/g, "");
}

/** Sort folders before queries, then by name, case-insensitively. */
function byFolderThenName(a: QueryNode, b: QueryNode): number {
  if (a.kind !== b.kind) return a.kind === "folder" ? -1 : 1;
  const byName = a.name.localeCompare(b.name, undefined, { sensitivity: "base" });
  return byName !== 0 ? byName : a.name.localeCompare(b.name);
}

/**
 * Nest the flat list under its parents.
 *
 * An entry whose folder is missing from the list is kept under the closest folder
 * that *is* there rather than dropped: the backend sends what is on disk, and a
 * tree that quietly loses rows is worse than one row deeper than expected.
 */
export function buildTree(
  nodes: readonly QueryNode[],
  expanded: ReadonlySet<string>,
): TreeNode[] {
  const sorted = [...nodes].sort(byFolderThenName);
  const known = new Set(sorted.map((node) => node.path));

  const byPath = new Map<string, TreeNode>();
  for (const node of sorted) {
    byPath.set(node.path, {
      name: node.name,
      path: node.path,
      kind: node.kind,
      extension: node.extension,
      sizeBytes: node.sizeBytes,
      modifiedMs: node.modifiedMs,
      depth: 0,
      expanded: expanded.has(node.path),
      children: [],
    });
  }

  const roots: TreeNode[] = [];
  for (const node of sorted) {
    const tree = byPath.get(node.path)!;
    const parent = closestKnownParent(parentOf(node.path), known);
    const parentTree = parent === null ? undefined : byPath.get(parent);
    tree.depth = parentTree === undefined ? 0 : parentTree.depth + 1;
    if (parentTree === undefined) roots.push(tree);
    else parentTree.children.push(tree);
  }
  return roots;
}

/**
 * Keep only the files of one extension, plus the folders that still hold one.
 *
 * The subtree filter already hides the other workspace's folder (KES-88), so
 * this is the safety net under it: a file of the other type sitting inside
 * this workspace's own folder — placed there by hand, or left behind by a
 * rehome that could not finish — stays invisible instead of opening in the
 * wrong editor. A folder is dropped only when some folder on the way down to
 * it (itself included) holds files below it and not a single one of that kind:
 * that is the folder of the other workspace, with no row a user could open. A
 * folder holding no file at all never triggers that, so on its own it stays
 * visible in both explorers — an empty folder is where the next file goes, and
 * hiding it would turn New folder into a row nobody can see or use. The
 * decision follows the path downwards, which is also what stops an empty
 * subfolder of a dropped folder from surfacing on its own with a parent the
 * tree no longer has. With no extension the list is passed through — the SQL
 * panel must not pay for a filter it never asked for.
 */
export function filterByExtension(
  nodes: readonly QueryNode[],
  extension?: "sql" | "py",
): QueryNode[] {
  if (extension === undefined) return [...nodes];
  const holders = new Set<string>();
  const matches = new Set<string>();
  for (const node of nodes) {
    if (node.kind !== "query") continue;
    for (let parent = parentOf(node.path); parent !== ""; parent = parentOf(parent)) {
      holders.add(parent);
      if (node.extension === extension) matches.add(parent);
    }
  }
  return nodes.filter((node) => {
    if (node.kind === "query") return node.extension === extension;
    for (let path = node.path; path !== ""; path = parentOf(path)) {
      if (holders.has(path) && !matches.has(path)) return false;
    }
    return true;
  });
}

/**
 * The fixed folder one workspace owns inside a connection (KES-88): every
 * path the explorer lists, creates or moves lives under it.
 */
export function subtreeFor(extension?: "sql" | "py"): string {
  return extension === "py" ? "Python" : "SQL";
}

/**
 * The rows inside one workspace's subtree, without the fixed folder itself.
 *
 * The store answers with the connection's whole tree, so the flat list holds
 * both workspaces plus anything a user left at the root; each explorer keeps
 * only the paths under its own folder, which is what makes a file of the
 * other workspace unreachable from here. The folder itself stays out of the
 * rows: it is structure the app owns — renaming, moving or deleting it would
 * break the layout both explorers share — and its contents are its rows.
 */
export function filterBySubtree(nodes: readonly QueryNode[], subtree: string): QueryNode[] {
  const prefix = `${subtree}/`;
  return nodes.filter((node) => node.path !== subtree && node.path.startsWith(prefix));
}

/** The longest prefix of `parent` that is in `known`, or `null` if there is none. */
function closestKnownParent(parent: string, known: ReadonlySet<string>): string | null {
  let candidate = parent;
  for (;;) {
    if (candidate !== "" && known.has(candidate)) return candidate;
    const cut = candidate.lastIndexOf("/");
    if (cut < 0) return null;
    candidate = candidate.slice(0, cut);
  }
}

/**
 * The rows the panel draws, in order, only as deep as the open folders go.
 *
 * Flat on purpose: a row carries its own depth, so the component never walks the
 * tree to know where a row sits.
 */
export function visibleRows(roots: readonly TreeNode[]): TreeRow[] {
  const rows: TreeRow[] = [];
  const visit = (nodes: readonly TreeNode[]) => {
    for (const node of nodes) {
      rows.push({ ...node, hasChildren: node.children.length > 0 });
      if (node.expanded) visit(node.children);
    }
  };
  visit(roots);
  return rows;
}

/** Toggle a folder open or closed, returning the new set. */
export function toggleExpanded(expanded: ReadonlySet<string>, path: string): Set<string> {
  const next = new Set(expanded);
  if (!next.delete(path)) next.add(path);
  return next;
}

/** Open every folder on the way to `path`, so a query is visible once it is opened. */
export function expandTo(expanded: ReadonlySet<string>, path: string): Set<string> {
  const next = new Set(expanded);
  let parent = parentOf(path);
  while (parent !== "") {
    next.add(parent);
    parent = parentOf(parent);
  }
  return next;
}

/** The paths of every folder in the tree, for "expand all". */
export function allFolders(roots: readonly TreeNode[]): string[] {
  const paths: string[] = [];
  const visit = (nodes: readonly TreeNode[]) => {
    for (const node of nodes) {
      if (node.children.length > 0) paths.push(node.path);
      visit(node.children);
    }
  };
  visit(roots);
  return paths;
}

/**
 * What is wrong with a name, or `null` when it is fine.
 *
 * The same rules as `queries.rs`, so a name the panel accepts is one the store
 * accepts.
 */
export function nameError(
  name: string,
  kind: QueryNodeKind,
  siblings: readonly QueryNode[],
  extension?: string,
): string | null {
  const trimmed = name.trim();
  if (trimmed === "") return "A name is required";
  if (trimmed === "." || trimmed === "..") return "That is not a usable name";
  if (trimmed.length > 120) return "Names are limited to 120 characters";
  const illegal = [...trimmed].some(
    (char) => char === "/" || char === "\\" || char.charCodeAt(0) < 32,
  );
  if (illegal) return "A name cannot contain /, \\ or control characters";
  if (kind === "query") {
    const suffix = extension ?? "sql";
    if (!trimmed.toLowerCase().endsWith(`.${suffix}`)) return `A saved query ends in .${suffix}`;
  }
  // A folder and a file share one namespace on a real filesystem, so the clash is
  // on the name alone: a panel that offered a name the store will refuse on save
  // is a panel that lies about what it accepted.
  const clash = siblings.some((sibling) => sibling.name.toLowerCase() === trimmed.toLowerCase());
  return clash ? `${trimmed} already exists here` : null;
}

/**
 * The final name of a query draft, with this explorer's extension fixed on it.
 *
 * The dialog asks for the name only because the explorer owns the extension:
 * a plain `informe` becomes `informe.sql`, a typed `informe.sql` is kept as it
 * is, and a typed `informe.py` — a file this explorer would never list and the
 * store would rehome to the other workspace — is corrected to `informe.sql`.
 * Every other dot belongs to the name and survives: `informe.2024` becomes
 * `informe.2024.sql`. An empty draft stays empty and `.`/`..` are left alone,
 * so `nameError` still reports them with its own words.
 */
export function normalizeQueryName(name: string, extension: "sql" | "py"): string {
  const trimmed = name.trim();
  if (trimmed === "") return "";
  if (trimmed === "." || trimmed === "..") return trimmed;
  const lower = trimmed.toLowerCase();
  if (lower.endsWith(`.${extension}`)) return trimmed;
  const other = extension === "sql" ? "py" : "sql";
  if (lower.endsWith(`.${other}`)) return `${trimmed.slice(0, -(other.length + 1))}.${extension}`;
  return `${trimmed}.${extension}`;
}

/**
 * The name the rename field starts from: the saved name without its extension,
 * so the user types the name and the explorer keeps owning the suffix.
 */
export function queryBaseName(name: string): string {
  const lower = name.toLowerCase();
  if (lower.endsWith(".sql")) return name.slice(0, -".sql".length);
  if (lower.endsWith(".py")) return name.slice(0, -".py".length);
  return name;
}

/** The relative path a new node would have under `parent`. */
export function childPath(parent: string, name: string): string {
  const clean = cleanParent(parent);
  return clean === "" ? name : `${clean}/${name}`;
}

/** Whether moving `path` into `newParent` is a move at all, or a no-op. */
export function isSameFolder(path: string, newParent: string): boolean {
  return parentOf(path) === cleanParent(newParent);
}

/**
 * Whether a drag-and-drop onto `target` would actually move `path` somewhere.
 *
 * The target has to be a *different* folder that does not sit inside the node
 * being moved: onto itself is not a move, back into its own folder is a no-op,
 * and into its own descendant would fold a folder into itself — the store
 * refuses that anyway, and a drop that is refused after the fact looks like the
 * panel lost the file.
 */
export function canMoveInto(path: string, target: string): boolean {
  const clean = cleanParent(target);
  if (clean === "" || path === clean) return false;
  if (isSameFolder(path, clean)) return false;
  return !clean.startsWith(`${path}/`);
}

/**
 * The icon that names a row's type, from the shared `LineIcon` vocabulary:
 * folders read as folders, and a file reads as the editor it belongs to — the
 * SQL panel's `.sql` files as the database drum, the Python panel's `.py`
 * files as the terminal, with the generic code mark for anything else.
 */
export function rowIconFor(kind: QueryNodeKind, extension: string | null): LineIconName {
  if (kind === "folder") return "folder";
  if (extension === "sql") return "drum";
  if (extension === "py") return "terminal";
  return "code";
}

/**
 * Where a node may be dropped: every folder that is not the node itself and not
 * inside it. Refusing the descendants is what stops a drag from folding a folder
 * into itself, which the store would refuse anyway.
 */
export function moveTargets(roots: readonly TreeNode[], path: string): TreeNode[] {
  const targets: TreeNode[] = [];
  const visit = (nodes: readonly TreeNode[]) => {
    for (const node of nodes) {
      if (node.kind === "folder" && node.path !== path && !node.path.startsWith(`${path}/`)) {
        targets.push(node);
      }
      visit(node.children);
    }
  };
  visit(roots);
  return targets;
}