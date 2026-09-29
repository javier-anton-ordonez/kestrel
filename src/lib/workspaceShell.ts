/**
 * Rail layout rule of the workspace shell, kept out of the component so it can
 * be checked without a webview (`workspaceShell.test.ts`).
 */

/** At or below this window width the rail stops being docked beside the area. */
export const COMPACT_WIDTH = 959;

export type RailMode = "docked" | "hidden" | "overlay";

/**
 * How the rail has to be presented at a window width: docked beside the area
 * when there is room for it, otherwise an overlay the topbar toggle opens and
 * closes. The toggle is what keeps every action reachable while the rail is
 * hidden, so the shell renders it on every mode but `docked`.
 */
export function railMode(width: number, open: boolean): RailMode {
  if (width > COMPACT_WIDTH) return "docked";
  return open ? "overlay" : "hidden";
}
