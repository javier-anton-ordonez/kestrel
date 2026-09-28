/**
 * Rail layout rule of the workspace shell, kept out of the component so it can
 * be checked without a webview (`workspaceShell.test.ts`).
 */

/** At or below this window width the rail stops being docked beside the area. */
export const COMPACT_WIDTH = 959;

export type RailMode = "docked" | "hidden" | "overlay";

export interface RailPresentation {
  mode: RailMode;
  /**
   * The topbar toggle is what keeps every action reachable while the rail is
   * hidden, so it is on exactly when the rail is not docked.
   */
  toggleVisible: boolean;
}

export function railPresentation(width: number, open: boolean): RailPresentation {
  if (width > COMPACT_WIDTH) {
    return { mode: "docked", toggleVisible: false };
  }
  return open
    ? { mode: "overlay", toggleVisible: true }
    : { mode: "hidden", toggleVisible: true };
}
