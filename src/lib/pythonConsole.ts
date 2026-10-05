/**
 * Console state of the Python workspace, with no console in it: the shape of a
 * line, the cap that keeps a chatty script from eating the window, and the
 * status text the header draws.
 *
 * The workspace pushes the lines (it is the one that knows when a run starts
 * and why an invoke failed), and `PythonConsole.svelte` only wires the Tauri
 * events and draws them — so what fills the console is decided here, where a
 * test can reach it without a webview.
 */

export type ConsoleStream = "stdout" | "stderr" | "system";

export interface ConsoleLine {
  stream: ConsoleStream;
  text: string;
}

/**
 * How many lines the console keeps. A script in a loop prints forever, and an
 * unbounded array of strings is memory that grows while the UI does nothing
 * with it: the oldest lines are dropped, never the newest.
 */
export const MAX_CONSOLE_LINES = 5000;

/** `lines` with `line` appended, dropping the oldest lines past the cap. */
export function appendLine(lines: readonly ConsoleLine[], line: ConsoleLine): ConsoleLine[] {
  const next = [...lines, line];
  return next.length > MAX_CONSOLE_LINES ? next.slice(next.length - MAX_CONSOLE_LINES) : next;
}

/** The header's status line, from what the runner has reported so far. */
export function consoleStatus(
  running: boolean,
  pid: number | null,
  exitCode: number | null,
): { text: string; failed: boolean } {
  if (running) return { text: pid === null ? "Running…" : `Running (PID ${pid})`, failed: false };
  if (exitCode === null) return { text: "Ready", failed: false };
  return exitCode === 0
    ? { text: "Finished · exit 0", failed: false }
    : { text: `Failed · exit ${exitCode}`, failed: true };
}
