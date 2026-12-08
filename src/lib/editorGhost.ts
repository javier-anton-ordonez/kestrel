/**
 * The suggestion as text nobody wrote: what the ghost says, where the highlight
 * layer draws it and which keystroke takes it.
 *
 * The ghost is drawn, never typed. It follows the caret on its right, inside the
 * highlight layer's own flow, which is what lines it up with the caret without
 * measuring a character; the real text is untouched while it is on screen, what
 * the editor reports outwards does not change, and only a keystroke or a click
 * that takes it turns it into text. Being drawn in that flow, it is also the only
 * thing on the line that moves: what follows the caret on that line travels right
 * by the ghost's width while the suggestion is showing.
 *
 * The rule that takes it away is the same rule that puts it there: the
 * suggestion has to keep what is written up to the span it completes — the word
 * under the caret, the receiver before a dot, or nothing at all where the box
 * opened with no word under the caret. A letter that breaks the match drops the
 * ghost without the component asking anyone.
 */
import { completionSpan, replaceRange, type Token } from "./editorLanguage.ts";
import { isTabKey } from "./tabKey.ts";

/** The kind the highlight layer paints the ghost with. */
export const GHOST_KIND = "ghost";

/** One piece of the highlight layer: a token, or the ghost between them. */
export interface LayerPiece {
  /** Distinct within one layer, so the list can be keyed. */
  key: string;
  /** What the piece is coloured by: a token kind, or `GHOST_KIND`. */
  kind: string;
  text: string;
}

interface Edit {
  text: string;
  /** Where the caret lands in `text`, ready for `setSelectionRange`. */
  caret: number;
}

/**
 * The rest of `label` once what the completion span already covers is set
 * aside, or `null` when there is nothing to suggest.
 *
 * A suggestion that no longer starts with what is written under the span is not
 * a suggestion any more, and one already typed out in full would draw nothing.
 * Where the span is the caret itself — the box opened with nothing typed under
 * it — the whole label is what is missing, so the whole label is drawn.
 */
export function ghostText(text: string, caret: number, label: string | null): string | null {
  if (label === null) return null;
  const span = completionSpan(text, caret, label);
  const written = text.slice(span.start, caret);
  if (!label.toLowerCase().startsWith(written.toLowerCase())) return null;
  const rest = label.slice(written.length);
  return rest === "" ? null : rest;
}

/**
 * Whether the keystroke takes the ghost. Tab does, under either face of the
 * key, and only unshifted: Shift+Tab is the way back out of an indent
 * `applyTab` wrote and is never a second way into a suggestion.
 */
export function acceptsGhost(
  key: { key: string; code: string; shift: boolean },
  ghost: string | null,
): boolean {
  return ghost !== null && isTabKey(key) && !key.shift;
}

/** What taking a suggestion writes: the label in place of the span it completes. */
export function completionEdit(text: string, caret: number, label: string): Edit {
  const span = completionSpan(text, caret, label);
  return {
    text: replaceRange(text, span.start, span.end, label),
    caret: span.start + label.length,
  };
}

/**
 * The tokens of the text, split at the caret so the ghost can be drawn between
 * them.
 *
 * The piece the caret splits keeps its colour on both sides, the ghost becomes a
 * piece of its own — a bit of suggested text sharing a piece with real text could
 * not be coloured without colouring that text with it — and a caret on a token
 * boundary puts the ghost before the token that starts there, or after the last
 * token when the caret is at the end of the text.
 */
export function layerPieces(tokens: Token[], caret: number, ghost: string | null): LayerPiece[] {
  if (ghost === null || ghost === "") {
    return tokens.map((token) => ({
      key: `token:${token.start}`,
      kind: token.kind,
      text: token.text,
    }));
  }
  const pieces: LayerPiece[] = [];
  let placed = false;
  for (const token of tokens) {
    if (!placed && caret <= token.start) {
      pieces.push({ key: "ghost", kind: GHOST_KIND, text: ghost });
      placed = true;
    }
    const split = caret - token.start;
    if (!placed && split > 0 && split < token.text.length) {
      pieces.push({
        key: `head:${token.start}`,
        kind: token.kind,
        text: token.text.slice(0, split),
      });
      pieces.push({ key: "ghost", kind: GHOST_KIND, text: ghost });
      pieces.push({
        key: `tail:${token.start}`,
        kind: token.kind,
        text: token.text.slice(split),
      });
      placed = true;
      continue;
    }
    pieces.push({ key: `token:${token.start}`, kind: token.kind, text: token.text });
  }
  if (!placed) pieces.push({ key: "ghost", kind: GHOST_KIND, text: ghost });
  return pieces;
}
