/**
 * The Tab key under both faces the engine gives it.
 *
 * Unshifted it arrives as `key === "Tab"` and every gate that only reads `key`
 * works. Shifted, the XKB keymap maps the key to ISO Left Tab (keycode 23,
 * level 1) and WebKitGTK does not translate that keysym at all: the keydown
 * arrives with `key === "Unidentified"` and the physical `code` is the only
 * faithful face left. Reading `key` alone therefore makes Shift+Tab do nothing
 * and leaves the keydown unprevented, which lets the engine pull the focus out
 * of the control (the KES-59 root cause, reproduced and documented in that
 * ticket).
 *
 * One definition for every Tab gate — the grid's draft walk (`DataGrid`), the
 * editors' indent/dedent and focus exit (`editorVim`) and the ghost
 * (`editorGhost`) — so the next key-handling surface cannot re-learn the engine
 * fact in a slightly different shape.
 */
export interface TabKeyFace {
  key: string;
  code: string;
}

/** Whether a keydown is the Tab key, on either face the engine delivers. */
export function isTabKey(event: TabKeyFace): boolean {
  return event.key === "Tab" || event.code === "Tab";
}
