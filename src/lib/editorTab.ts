/**
 * The indentation behind Tab and Shift+Tab in the code editors.
 *
 * It is pure and outside the component because the cases that matter — a caret
 * in the middle of a line, a selection spanning several lines, the first and the
 * last line, an empty line, a line already indented — are text transformations,
 * not DOM behaviour, and can be verified without a webview.
 *
 * An indent is one tab, because the editor is a code editor and a tab is what a
 * code editor inserts; outdent also accepts up to two leading spaces so a line
 * pasted with spaces is still a line Shift+Tab can fix.
 */

export interface TabEdit {
  text: string;
  /** Where the selection's ends land in `text`, ready for `setSelectionRange`. */
  start: number;
  end: number;
}

const INDENT = "\t";
const OUTDENT = /^(?:\t| {1,2})/;

function lineStarts(text: string): number[] {
  const starts = [0];
  for (let index = 0; index < text.length; index++) {
    if (text[index] === "\n") starts.push(index + 1);
  }
  return starts;
}

function lineIndexAt(starts: number[], offset: number): number {
  let line = 0;
  for (let index = 1; index < starts.length && starts[index] <= offset; index++) line = index;
  return line;
}

/**
 * The last offset a selection reaches. Ending exactly at a line start leaves
 * that line out, which is how every editor treats a selection that catches the
 * newline without the text after it.
 */
function lastSelectedOffset(text: string, start: number, end: number): number {
  const atLineStart = end === 0 || text[end - 1] === "\n";
  return end > start && atLineStart ? end - 1 : end;
}

/** Move an offset through the per-line insertions and removals, clamping a
 *  caret that sat inside a removed indent to the line's new start. */
function mapOffset(starts: number[], deltas: number[], offset: number): number {
  let mapped = offset;
  for (let line = 0; line < deltas.length; line++) {
    if (starts[line] > offset) break;
    if (deltas[line] > 0) {
      mapped += deltas[line];
    } else if (deltas[line] < 0) {
      const removed = -deltas[line];
      if (offset >= starts[line] + removed) mapped += deltas[line];
      else if (offset > starts[line]) mapped -= offset - starts[line];
    }
  }
  return mapped;
}

/**
 * One Tab (`outdent` false) or Shift+Tab (`outdent` true) applied to `text`.
 * With the caret collapsed a Tab goes in at the caret; every other case acts on
 * the whole lines the selection touches.
 */
export function applyTab(text: string, start: number, end: number, outdent: boolean): TabEdit {
  if (!outdent && start === end) {
    return {
      text: text.slice(0, start) + INDENT + text.slice(end),
      start: start + INDENT.length,
      end: start + INDENT.length,
    };
  }

  const starts = lineStarts(text);
  const lines = text.split("\n");
  const first = lineIndexAt(starts, start);
  const last = lineIndexAt(starts, lastSelectedOffset(text, start, end));
  const deltas = lines.map(() => 0);

  for (let line = first; line <= last; line++) {
    if (outdent) {
      const removed = lines[line].match(OUTDENT)?.[0] ?? "";
      lines[line] = lines[line].slice(removed.length);
      deltas[line] = -removed.length;
    } else {
      lines[line] = INDENT + lines[line];
      deltas[line] = INDENT.length;
    }
  }

  return {
    text: lines.join("\n"),
    start: mapOffset(starts, deltas, start),
    end: mapOffset(starts, deltas, end),
  };
}