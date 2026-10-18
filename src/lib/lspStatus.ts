/**
 * One status line out of the four states the backend reports for a language
 * server, so the editor paints honesty instead of silence.
 *
 * The backend already decided which state holds; what is left is what to call
 * it where the user reads it. A state with nothing to add says so with a bare
 * phrase (`LSP: running`), and one carrying a name — the program that runs, the
 * reason it is gone — puts it after the colon, so the same function serves the
 * whole line no matter which fields arrived.
 *
 * Pure by design: no Svelte, no Tauri, so the copy is checked without a webview.
 */
import type { LspStatus } from "./api.ts";

/** The status line's text, or `null` when there is nothing to say yet. */
export function lspStatusText(status: LspStatus | null): string | null {
  if (status === null) return null;
  const server = status.server ?? null;
  if (status.state === "noServer") return "LSP: no language server found";
  if (status.state === "running") {
    return server === null ? "LSP: running" : `LSP: ${server}`;
  }
  if (status.state === "stopped") {
    return server === null ? "LSP: not started" : `LSP: ${server} not started`;
  }
  const reason = status.reason ?? null;
  return reason === null ? "LSP: server gone" : `LSP: server gone — ${reason}`;
}
