/**
 * The saved-query explorer's context menu and row shortcuts — KES-75
 * (absorbed KES-76).
 *
 * Which actions a right-click offers, what each one reads, which key triggers
 * it and the fact that a modifier kills the shortcut are decisions with no DOM,
 * so they live here and the component only draws the menu and forwards events.
 * The panel keeps its essential controls at the top level of the menu (Zed
 * style) and carries the keyboard hint on the right of the two actions a
 * shortcut reaches.
 */

/** One entry of the context menu: an action, or the rule between groups. */
export type ExplorerAction = "open" | "rename" | "delete" | "newFile" | "newFolder";
export type MenuEntry = ExplorerAction | "separator";

/** The kind of row the right-click landed on. */
export type MenuTarget = "query" | "folder";

const LABELS: Record<ExplorerAction, string> = {
  open: "Open",
  rename: "Rename",
  delete: "Delete",
  newFile: "New File",
  newFolder: "New Folder",
};

const HINTS: Partial<Record<ExplorerAction, string>> = {
  rename: "F2",
  delete: "Del",
};

/**
 * What a right-click on `target` offers, in order.
 *
 * A file can be opened, a folder is opened by clicking it; both are renamed,
 * deleted and given a new sibling. The creations sit behind a rule so the
 * destructive pair does not run into them.
 */
export function contextActions(target: MenuTarget): MenuEntry[] {
  const manage: MenuEntry[] = ["rename", "delete", "separator", "newFile", "newFolder"];
  return target === "query" ? ["open", ...manage] : manage;
}

export function menuLabel(action: ExplorerAction): string {
  return LABELS[action];
}

/** The shortcut shown next to an action, or `null` when it has none. */
export function menuHint(action: ExplorerAction): string | null {
  return HINTS[action] ?? null;
}

/** What a bare keypress on a focused row runs, or `null` when it runs nothing. */
export function shortcutAction(event: {
  key: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}): ExplorerAction | null {
  if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return null;
  if (event.key === "F2") return "rename";
  if (event.key === "Delete") return "delete";
  return null;
}
