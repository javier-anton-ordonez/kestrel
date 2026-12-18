/**
 * Two views of the same status line out of the four states the backend reports
 * for a language server, so the editor paints honesty instead of silence.
 *
 * The backend already decided which state holds; what is left is what to call
 * it where the user reads it. A state with nothing to add says so with a bare
 * phrase (`LSP: running`), and one carrying a note — the program that runs, the
 * reason it is gone or never started — puts it after the colon, so the same
 * functions serve the whole line no matter which fields arrived.
 *
 * The bar shows one line per zone, so a note is a budget, not a dump: the
 * painted text keeps the head of the note on a word boundary and the ellipsis,
 * while `lspStatusDetail` carries the whole line for the tooltip — and only
 * when the paint actually hides something. A note that fits the budget is
 * drawn whole, so a short note and no note alike leave no detail to ask for.
 *
 * Pure by design: no Svelte, no Tauri, so the copy is checked without a webview.
 */
import type { LspStatus } from "./api.ts";

const NOTE_BUDGET = 48;

/** The status line's text, or `null` when there is nothing to say yet. */
export function lspStatusText(status: LspStatus | null): string | null {
  if (status === null) return null;
  const note = status.reason ?? null;
  return note === null ? head(status) : `${head(status)} — ${fit(note)}`;
}

/**
 * The whole line for the `title` of the painted one, or `null` when the line
 * is already complete as painted and a tooltip would only repeat it.
 */
export function lspStatusDetail(status: LspStatus | null): string | null {
  if (status === null) return null;
  const note = status.reason ?? null;
  if (note === null) return null;
  const detail = `${head(status)} — ${note}`;
  return detail === lspStatusText(status) ? null : detail;
}

function head(status: LspStatus): string {
  const server = status.server ?? null;
  if (status.state === "noServer") return "LSP: no language server found";
  if (status.state === "running") return server === null ? "LSP: running" : `LSP: ${server}`;
  if (status.state === "stopped") {
    return server === null ? "LSP: not started" : `LSP: ${server} not started`;
  }
  return "LSP: server gone";
}

function fit(note: string): string {
  if (note.length <= NOTE_BUDGET) return note;
  const cut = note.slice(0, NOTE_BUDGET);
  const boundary = cut.lastIndexOf(" ");
  const kept = boundary > 0 ? cut.slice(0, boundary) : cut;
  return `${kept.trimEnd()}…`;
}
