/**
 * What the server complains about, brought onto the text on screen.
 *
 * The message itself is not this module's business — the popup shows it, or it
 * is logged — but where the complaint sits is: the diagnostics' own `line` /
 * `character` become offsets in the document, and those offsets mark the pieces
 * the highlight layer already has, so the underline follows the same tokens the
 * colour follows.
 *
 * The underline covers the whole piece a diagnostic touches, not the exact
 * range the server sent. Splitting a token in half to underline part of it
 * would leave the layer with a piece the tokenizer never produced — a piece
 * with no colour of its own — so v1 marks the token and leaves the finer
 * rectangle for when something needs it. That is a decision, not an oversight.
 *
 * A response is untrusted like any other: a diagnostic without a full range,
 * upside down, empty or pointing past the text is dropped without a word, and
 * one that only partly fits is kept as far as the text goes.
 */
import { GHOST_KIND, type LayerPiece } from "./editorGhost.ts";
import { fromLspPosition } from "./lspPositions.ts";

/** A half-open span of the document, in offsets, that a diagnostic covers. */
export interface DiagnosticRange {
  start: number;
  end: number;
}

interface Coordinates {
  line: number;
  character: number;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function coordinatesOf(value: unknown): Coordinates | null {
  if (!isRecord(value)) return null;
  const { line, character } = value;
  if (typeof line !== "number" || typeof character !== "number") return null;
  if (!Number.isFinite(line) || !Number.isFinite(character)) return null;
  return { line, character };
}

function rangeOf(text: string, diagnostic: unknown): DiagnosticRange | null {
  if (!isRecord(diagnostic)) return null;
  const { range } = diagnostic;
  if (!isRecord(range)) return null;
  const start = coordinatesOf(range.start);
  const end = coordinatesOf(range.end);
  if (start === null || end === null) return null;
  const from = fromLspPosition(text, start);
  const to = fromLspPosition(text, end);
  return from < to ? { start: from, end: to } : null;
}

function merged(ranges: DiagnosticRange[]): DiagnosticRange[] {
  const result: DiagnosticRange[] = [];
  for (const range of ranges) {
    const last = result[result.length - 1];
    if (last !== undefined && range.start <= last.end) {
      last.end = Math.max(last.end, range.end);
      continue;
    }
    result.push({ start: range.start, end: range.end });
  }
  return result;
}

/**
 * The document spans the diagnostics cover, sorted and disjoint.
 *
 * Touching or overlapping diagnostics come out as one span, so the overlay
 * paints each underlined stretch once and the caller never has to wonder
 * whether two ranges are the same complaint twice.
 */
export function underlineRanges(text: string, diagnostics: unknown): DiagnosticRange[] {
  const ranges: DiagnosticRange[] = [];
  if (Array.isArray(diagnostics)) {
    for (const diagnostic of diagnostics) {
      const range = rangeOf(text, diagnostic);
      if (range !== null) ranges.push(range);
    }
  }
  ranges.sort((left, right) => left.start - right.start);
  return merged(ranges);
}

/**
 * The layer's pieces, each one saying whether it carries an underline.
 *
 * The pieces are walked in order accumulating offsets, so nothing measures a
 * piece twice. The ghost is not text of the document and so does not move the
 * offset along — the same reason it does not in the layer that draws it — which
 * is what keeps everything after it where the real text put it.
 */
export function markUnderlined(
  pieces: LayerPiece[],
  ranges: DiagnosticRange[],
): (LayerPiece & { underlined: boolean })[] {
  const marked: (LayerPiece & { underlined: boolean })[] = [];
  const spans = [...ranges].sort((left, right) => left.start - right.start);
  let offset = 0;
  let next = 0;
  for (const piece of pieces) {
    const end = offset + piece.text.length;
    while (next < spans.length && spans[next].end <= offset) next += 1;
    const span = spans[next];
    marked.push({ ...piece, underlined: span !== undefined && span.start < end });
    if (piece.kind !== GHOST_KIND) offset = end;
  }
  return marked;
}
