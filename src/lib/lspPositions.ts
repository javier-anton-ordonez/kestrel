/**
 * Where a textarea offset sits in the server's own coordinates, and the way
 * back.
 *
 * The editor counts in offsets; LSP asks and answers in `line` / `character`,
 * 0-based and measured in UTF-16 code units. That unit is the one the mapping
 * already has: a JS string is indexed in UTF-16 code units, so a character
 * outside the BMP — an emoji, say — weighs two of them, which is exactly what
 * the protocol means by a character. Nothing is converted here beyond the
 * arithmetic, and both directions walk the same line starts, so a position that
 * came out of an offset returns to it.
 *
 * Two edges are worth naming. Where the text uses CRLF the `\r` belongs to its
 * line, because the terminator is `\r\n`, so a position sitting right on the
 * terminator maps to the raw offset of the `\n`: consistent in both directions,
 * even though a caret never rests there. And a line the document does not have,
 * or a character past the end of its line, land on the closest offset the
 * document offers — its end, that line's end — never outside it.
 *
 * The arithmetic only counts `\n` and adds the character to the line's start, so
 * a position whose character falls **inside** a surrogate pair answers that raw
 * UTF-16 index — an offset in the middle of the pair — instead of rounding it out
 * of the pair. No server should ask for one, and the round trip still holds for
 * every offset a caret can reach.
 */

/** A 0-based line and character, both in UTF-16 code units, as LSP writes them. */
export interface LspPosition {
  line: number;
  character: number;
}

function lineStarts(text: string): number[] {
  const starts = [0];
  for (let index = 0; index < text.length; index += 1) {
    if (text[index] === "\n") starts.push(index + 1);
  }
  return starts;
}

function clampedOffset(text: string, offset: number): number {
  if (!Number.isFinite(offset)) return 0;
  return Math.min(Math.max(Math.floor(offset), 0), text.length);
}

/**
 * Where `offset` sits, as the server's `line` and `character`.
 *
 * The offset is clamped to the document first: what a caret can reach is what
 * the server may be told about.
 */
export function toLspPosition(text: string, offset: number): LspPosition {
  const clamped = clampedOffset(text, offset);
  let line = 0;
  let start = 0;
  for (let index = 0; index < clamped; index += 1) {
    if (text[index] === "\n") {
      line += 1;
      start = index + 1;
    }
  }
  return { line, character: clamped - start };
}

/**
 * The offset a `line` / `character` points at.
 *
 * A line the document does not have is the end of the document; a character
 * past the end of its line is the end of that line, which is the next `\n` or
 * the end of the text. The result is always an offset inside the document.
 */
export function fromLspPosition(text: string, position: LspPosition): number {
  const starts = lineStarts(text);
  const { line } = position;
  if (!Number.isInteger(line) || line < 0 || line >= starts.length) return text.length;
  const start = starts[line];
  const lineEnd = line + 1 < starts.length ? starts[line + 1] - 1 : text.length;
  const character = Number.isFinite(position.character) ? Math.floor(position.character) : 0;
  return start + Math.min(Math.max(character, 0), lineEnd - start);
}
