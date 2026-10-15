/**
 * The keyboard's way out of the editor (KES-37): where Tab and Shift+Tab send the
 * focus once the editor is in normal mode.
 *
 * The editor swallows keystrokes, so it has to hand the focus on itself or the
 * keyboard is trapped inside it — and it has to hand it on in the document's own
 * tab order, because a second order would be a second answer to a question the
 * browser already answers. Reading that order off the DOM stays in the component;
 * only the index arithmetic lives here, where it is testable without a webview.
 *
 * `null` means nowhere to go: with a single control on the page, or with the
 * editor missing from the list, the caller must leave the key to the browser
 * rather than keep it.
 */
export type FocusStep = "next" | "previous";

export function focusTarget(index: number, count: number, step: FocusStep): number | null {
  if (index < 0 || count < 2) return null;
  return step === "next" ? (index + 1) % count : (index - 1 + count) % count;
}
