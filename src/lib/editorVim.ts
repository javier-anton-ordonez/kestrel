/**
 * The vim core: which mode the editor is in, what a keystroke does to
 * the buffer, and what the status line calls it.
 *
 * It is pure and outside the component because every rule it holds is a
 * transformation, not a drawing: the editor hands over the text and the
 * selection it is showing and takes back the text and the selection it must show
 * next. `CodeEditor.svelte` therefore never asks which mode is active, what a key
 * means or where a motion lands; both of its surfaces (`QueryWorkspace` for SQL
 * and `PythonWorkspace` for Python) inherit the same behaviour without a line of
 * their own, and a keystroke is testable without a webview.
 *
 * It knows no language either. Indentation is `applyTab` (`editorTab.ts`, the
 * KES-42 rule) and the word is `wordAt`/`isWordChar` (`editorLanguage.ts`), both
 * reused rather than restated: a second indentation rule or a second notion of
 * "word" drifts from the first one the day someone edits one of them.
 *
 * The key table it implements, the keyboard's exit door, the pair rules and
 * everything left out of v1 (visual mode, named registers, macros, `:` and `/`)
 * are in `docs/adr-013-editor-vim-core.md`.
 */
import { isWordChar, lineStarts, wordAt } from "./editorLanguage.ts";
import { applyTab } from "./editorTab.ts";
import { isTabKey } from "./tabKey.ts";

export type VimMode = "normal" | "insert";
export type VimOperator = "d" | "y" | "c";
/** Where normal mode sends the focus on Tab/Shift+Tab: the keyboard's way out. */
export type VimFocus = "next" | "previous";

/** The keyboard event, reduced to what the core reads off it. */
export interface VimKey {
  key: string;
  /** The physical key, which `isTabKey` reads when `key` says `Unidentified`. */
  code: string;
  ctrl: boolean;
  meta: boolean;
  shift: boolean;
  alt: boolean;
}

/** The buffer as the editor is showing it: its text and its selection. */
export interface VimBuffer {
  text: string;
  start: number;
  end: number;
}

/** One point the history can return to. */
interface Snapshot {
  text: string;
  caret: number;
}

/** The unnamed register `dd`/`yy`/`x`/`dw` fill and `p` reads back. */
interface Register {
  text: string;
  linewise: boolean;
}

/** The modes, the count and operator in flight, the register and the history. */
export interface VimState {
  mode: VimMode;
  /** A count typed before a motion or an operator; 0 means none. */
  count: number;
  operator: VimOperator | null;
  /** An `i` typed after an operator, waiting for the `w` of `ciw`. */
  inner: boolean;
  /** A `g` typed once, waiting for the `g` of `gg`. */
  g: boolean;
  /**
   * The buffer the insert session started from. An insert session reaches the
   * history as a single undo step, so its snapshot is taken when the session
   * opens and is stored only when the session ends.
   */
  insertBase: Snapshot | null;
  register: Register | null;
  undo: Snapshot[];
  redo: Snapshot[];
}

export interface VimOutcome {
  state: VimState;
  /** Whether the browser must keep its hands off the key. */
  handled: boolean;
  text: string;
  start: number;
  end: number;
  /** Set by normal mode's Tab/Shift+Tab, which leave the editor. */
  focus: VimFocus | null;
}

/** Ctrl+d/Ctrl+u: half a screen, when no count says otherwise. */
const HALF_SCREEN = 10;
/** Bounded so a long session cannot grow the history forever. */
const HISTORY_MAX = 100;

const PAIRS: Record<string, string> = {
  "(": ")",
  "[": "]",
  "{": "}",
  '"': '"',
  "'": "'",
};

const CLOSERS = new Set([")", "]", "}", '"', "'"]);

/** Keys that only move the caret or are modifier presses: normal mode leaves them alone. */
const BROWSER_KEYS = new Set([
  "ArrowUp",
  "ArrowDown",
  "ArrowLeft",
  "ArrowRight",
  "Home",
  "End",
  "PageUp",
  "PageDown",
  "Shift",
  "Control",
  "Alt",
  "Meta",
  "CapsLock",
  "NumLock",
  "ScrollLock",
  "Pause",
  "PrintScreen",
  "ContextMenu",
  "Insert",
  "OS",
]);

export function initialVimState(): VimState {
  return {
    mode: "insert",
    count: 0,
    operator: null,
    inner: false,
    g: false,
    insertBase: null,
    register: null,
    undo: [],
    redo: [],
  };
}

/** Whether the core is in insert mode, which is what the completion popup asks. */
export function inserting(state: VimState): boolean {
  return state.mode === "insert";
}

/** What the status line writes: the mode, plus the count and operator in flight. */
export function vimStatus(state: VimState): string {
  if (state.mode === "insert") return "INSERT";
  const pending = `${state.count > 0 ? state.count : ""}${state.operator ?? (state.g ? "g" : "")}`;
  return pending === "" ? "NORMAL" : `NORMAL ${pending}`;
}

/** The one entry point: the buffer and the keystroke in, the next buffer out. */
export function vimKeydown(state: VimState, buffer: VimBuffer, key: VimKey): VimOutcome {
  return state.mode === "insert"
    ? insertKeydown(state, buffer, key)
    : normalKeydown(state, buffer, key);
}

function outcome(
  state: VimState,
  buffer: VimBuffer,
  handled: boolean,
  focus: VimFocus | null = null,
): VimOutcome {
  return { state, handled, text: buffer.text, start: buffer.start, end: buffer.end, focus };
}

function moved(state: VimState, buffer: VimBuffer, caret: number): VimOutcome {
  return { state, handled: true, text: buffer.text, start: caret, end: caret, focus: null };
}

function edited(state: VimState, text: string, caret: number, end = caret): VimOutcome {
  return { state, handled: true, text, start: caret, end, focus: null };
}

function resolved(state: VimState): VimState {
  return { ...state, count: 0, operator: null, inner: false, g: false };
}

function lineIndexOf(text: string, offset: number): number {
  const starts = lineStarts(text);
  let line = 0;
  for (let index = 1; index < starts.length && (starts[index] ?? 0) <= offset; index += 1) line = index;
  return line;
}

function lineStartOfOffset(text: string, offset: number): number {
  return lineStarts(text)[lineIndexOf(text, offset)] ?? 0;
}

/** The newline offset, so the caret can rest just before the break; end of text on the last line. */
function lineEndOfOffset(text: string, offset: number): number {
  const starts = lineStarts(text);
  return (starts[lineIndexOf(text, offset) + 1] ?? text.length + 1) - 1;
}

function lineStartOfNumber(text: string, line: number): number {
  const starts = lineStarts(text);
  return starts[Math.max(0, Math.min(line, starts.length - 1))] ?? 0;
}

/** The caret `step` lines away, on the same column when the line is long enough. */
function lineStep(text: string, caret: number, step: number): number {
  const starts = lineStarts(text);
  const line = lineIndexOf(text, caret);
  const wanted = Math.max(0, Math.min(line + step, starts.length - 1));
  const column = caret - (starts[line] ?? 0);
  const start = starts[wanted] ?? 0;
  const end = (starts[wanted + 1] ?? text.length + 1) - 1;
  return Math.max(start, Math.min(start + column, end));
}

function isSpaceChar(char: string): boolean {
  return char === " " || char === "\t" || char === "\n";
}

function wordEndOf(text: string, start: number): number {
  let at = start;
  while (at < text.length && isWordChar(text[at] ?? "")) at += 1;
  return at;
}

/**
 * The word the caret is on, as `[start, end)`.
 *
 * With the caret on a word character the run starts where `wordAt` says it does;
 * with the caret off a word it is the word behind it, which is the question
 * `wordAt` answers.
 */
function wordUnder(text: string, caret: number): { start: number; end: number } | null {
  const end = isWordChar(text[caret] ?? "") ? wordEndOf(text, caret) : caret;
  const found = wordAt(text, end);
  return found === null ? null : { start: found.start, end };
}

function nextWordStart(text: string, caret: number): number {
  let at = caret;
  if (isWordChar(text[at] ?? "")) {
    while (at < text.length && isWordChar(text[at] ?? "")) at += 1;
  } else {
    while (at < text.length && !isWordChar(text[at] ?? "") && !isSpaceChar(text[at] ?? "")) at += 1;
  }
  while (at < text.length && isSpaceChar(text[at] ?? "")) at += 1;
  return at;
}

function previousWordStart(text: string, caret: number): number {
  let at = caret;
  while (at > 0 && isSpaceChar(text[at - 1] ?? "")) at -= 1;
  if (at === 0) return 0;
  if (isWordChar(text[at - 1] ?? "")) {
    while (at > 0 && isWordChar(text[at - 1] ?? "")) at -= 1;
  } else {
    while (at > 0 && !isWordChar(text[at - 1] ?? "") && !isSpaceChar(text[at - 1] ?? "")) at -= 1;
  }
  return at;
}

function wordEndMotion(text: string, caret: number): number {
  let at = caret;
  if (isWordChar(text[at] ?? "") && !isWordChar(text[at + 1] ?? "")) at += 1;
  while (at < text.length && isSpaceChar(text[at] ?? "")) at += 1;
  if (at >= text.length) return text.length;
  if (isWordChar(text[at] ?? "")) {
    while (at + 1 < text.length && isWordChar(text[at + 1] ?? "")) at += 1;
  } else {
    while (at + 1 < text.length && !isWordChar(text[at + 1] ?? "") && !isSpaceChar(text[at + 1] ?? "")) {
      at += 1;
    }
  }
  return at;
}

type Motion = (text: string, caret: number) => number;

/**
 * The motions the core moves by, one per key. `gg` and `G` have no count of
 * their own here: a count in front of them means a line number, which the
 * command path resolves before it lands on this table.
 */
function motionFor(key: string): Motion | null {
  switch (key) {
    case "h":
      return (text, caret) => Math.max(lineStartOfOffset(text, caret), caret - 1);
    case "l":
      return (text, caret) => Math.min(lineEndOfOffset(text, caret), caret + 1);
    case "j":
      return (text, caret) => lineStep(text, caret, 1);
    case "k":
      return (text, caret) => lineStep(text, caret, -1);
    case "w":
      return nextWordStart;
    case "b":
      return previousWordStart;
    case "e":
      return wordEndMotion;
    case "0":
      return lineStartOfOffset;
    case "$":
      return lineEndOfOffset;
    case "gg":
      return () => 0;
    case "G":
      return (text) => text.length;
    default:
      return null;
  }
}

function motionCaret(motion: Motion, text: string, caret: number, count: number): number {
  let at = caret;
  for (let step = 0; step < count; step += 1) at = motion(text, at);
  return at;
}

function lineOfCount(text: string, count: number): number {
  return lineStartOfNumber(text, Math.max(0, count - 1));
}

function digitOf(key: string): number | null {
  return key.length === 1 && key >= "0" && key <= "9" ? Number(key) : null;
}

function snapshot(buffer: VimBuffer): Snapshot {
  return { text: buffer.text, caret: buffer.start };
}

function pushUndo(undo: Snapshot[], entry: Snapshot): Snapshot[] {
  return [...undo, entry].slice(-HISTORY_MAX);
}

interface Edit {
  text: string;
  caret: number;
  /** A `c` command's snapshot: its deletion and the insert session are one undo step. */
  insert?: Snapshot | null;
  register?: Register | null;
}

function applyEdit(state: VimState, buffer: VimBuffer, edit: Edit): VimOutcome {
  const opensInsert = edit.insert !== undefined && edit.insert !== null;
  const next: VimState = {
    ...resolved(state),
    mode: opensInsert ? "insert" : "normal",
    insertBase: opensInsert ? (edit.insert ?? null) : null,
    undo: opensInsert ? state.undo : pushUndo(state.undo, snapshot(buffer)),
    redo: [],
    register: edit.register === undefined ? state.register : edit.register,
  };
  return edited(next, edit.text, edit.caret);
}

function insertKeydown(state: VimState, buffer: VimBuffer, key: VimKey): VimOutcome {
  const open = openInsertSession(state, buffer);
  if (key.key === "Escape" || (key.ctrl && key.key === "[")) {
    return edited(leaveInsert(open, buffer), buffer.text, backOne(buffer));
  }
  if (isTabKey(key)) {
    const tab = applyTab(buffer.text, buffer.start, buffer.end, key.shift);
    return { state: open, handled: true, text: tab.text, start: tab.start, end: tab.end, focus: null };
  }
  if (key.key === "Backspace") return insertBackspace(open, buffer);
  if (key.key === "Enter") return insertEnter(open, buffer);
  if (key.ctrl || key.meta || key.alt || key.key.length !== 1) return outcome(open, buffer, false);
  return insertChar(open, buffer, key.key);
}

/**
 * The insert session's starting point, remembered the first time the core sees
 * a keystroke in insert mode.
 *
 * The editor opens in insert mode, so a session can be under way before `i` is
 * ever pressed; the buffer the core is handed is still the one from before that
 * keystroke, which is exactly the point the session started from.
 */
function openInsertSession(state: VimState, buffer: VimBuffer): VimState {
  return state.insertBase === null ? { ...state, insertBase: snapshot(buffer) } : state;
}

/** Vim leaves the caret on the character before the insertion point. */
function backOne(buffer: VimBuffer): number {
  return buffer.start > lineStartOfOffset(buffer.text, buffer.start) ? buffer.start - 1 : buffer.start;
}

function leaveInsert(state: VimState, buffer: VimBuffer): VimState {
  const base = state.insertBase;
  const changed = base !== null && base.text !== buffer.text;
  return {
    ...resolved(state),
    mode: "normal",
    insertBase: null,
    undo: changed && base !== null ? pushUndo(state.undo, base) : state.undo,
    redo: changed ? [] : state.redo,
  };
}

function insertBackspace(state: VimState, buffer: VimBuffer): VimOutcome {
  if (buffer.start !== buffer.end) return outcome(state, buffer, false);
  const before = buffer.text[buffer.start - 1] ?? "";
  const after = buffer.text[buffer.start] ?? "";
  if (before === "" || PAIRS[before] !== after) return outcome(state, buffer, false);
  const text = buffer.text.slice(0, buffer.start - 1) + buffer.text.slice(buffer.start + 1);
  return edited(state, text, buffer.start - 1);
}

function insertEnter(state: VimState, buffer: VimBuffer): VimOutcome {
  if (buffer.start !== buffer.end) return outcome(state, buffer, false);
  const before = buffer.text[buffer.start - 1] ?? "";
  const after = buffer.text[buffer.start] ?? "";
  const opensBlock = (before === "{" && after === "}") || (before === "[" && after === "]");
  if (!opensBlock) return outcome(state, buffer, false);
  const indent = lineIndentAt(buffer.text, buffer.start);
  const opened = `${buffer.text.slice(0, buffer.start)}\n${indent}\n${indent}${buffer.text.slice(buffer.start)}`;
  const middle = buffer.start + 1 + indent.length;
  const tabbed = applyTab(opened, middle, middle, false);
  return edited(state, tabbed.text, tabbed.start);
}

function lineIndentAt(text: string, offset: number): string {
  const line = text.slice(lineStartOfOffset(text, offset)).split("\n")[0] ?? "";
  return /^[ \t]*/.exec(line)?.[0] ?? "";
}

function insertChar(state: VimState, buffer: VimBuffer, char: string): VimOutcome {
  if (buffer.start !== buffer.end) return outcome(state, buffer, false);
  const next = buffer.text[buffer.start] ?? "";
  if (CLOSERS.has(char) && next === char) return moved(state, buffer, buffer.start + 1);
  const closer = PAIRS[char];
  if (closer === undefined) return outcome(state, buffer, false);
  if ((char === '"' || char === "'") && quotesAreProse(buffer.text, buffer.start)) {
    return outcome(state, buffer, false);
  }
  const text = `${buffer.text.slice(0, buffer.start)}${char}${closer}${buffer.text.slice(buffer.start)}`;
  return edited(state, text, buffer.start + 1);
}

/**
 * A quote next to a letter or a digit is punctuation inside prose (`don't`) or
 * inside a name, not the opening of a literal, so its pair is not written.
 */
function quotesAreProse(text: string, caret: number): boolean {
  return /[\p{L}\p{N}]/u.test(text[caret - 1] ?? "") || /[\p{L}\p{N}]/u.test(text[caret] ?? "");
}

function normalKeydown(state: VimState, buffer: VimBuffer, key: VimKey): VimOutcome {
  if (key.key === "Escape" || (key.ctrl && key.key === "[")) {
    return outcome(resolved(state), buffer, true);
  }
  if (isTabKey(key)) {
    return outcome(resolved(state), buffer, true, key.shift ? "previous" : "next");
  }
  if (key.ctrl || key.meta) return controlKeydown(state, buffer, key);
  if (key.alt || BROWSER_KEYS.has(key.key) || /^F\d{1,2}$/.test(key.key)) {
    return outcome(state, buffer, false);
  }
  if (key.key === "u") return historyStep(state, buffer, "undo");
  const digit = digitOf(key.key);
  if (digit !== null && (digit !== 0 || state.count > 0)) {
    return outcome({ ...state, count: state.count * 10 + digit }, buffer, true);
  }
  if (state.operator !== null) return operatorKeydown(state, buffer, key);
  if (state.g) {
    return key.key === "g" ? moveTo(state, buffer, "gg", state.count) : outcome(resolved(state), buffer, true);
  }
  return commandKeydown(state, buffer, key);
}

function controlKeydown(state: VimState, buffer: VimBuffer, key: VimKey): VimOutcome {
  if (key.key === "r") return historyStep(state, buffer, "redo");
  if (key.key !== "d" && key.key !== "u") return outcome(state, buffer, false);
  const lines = state.count > 0 ? state.count : HALF_SCREEN;
  let caret = buffer.start;
  for (let step = 0; step < lines; step += 1) {
    caret = lineStep(buffer.text, caret, key.key === "d" ? 1 : -1);
  }
  return moved(resolved(state), buffer, caret);
}

function commandKeydown(state: VimState, buffer: VimBuffer, key: VimKey): VimOutcome {
  switch (key.key) {
    case "g":
      return outcome({ ...state, g: true }, buffer, true);
    case "d":
    case "y":
    case "c":
      return outcome({ ...state, operator: key.key }, buffer, true);
    case "x":
      return deleteChars(state, buffer, state.count);
    case "p":
      return paste(state, buffer, state.count);
    case "i":
      return openInsert(state, buffer, buffer.start);
    case "a":
      return openInsert(state, buffer, Math.min(buffer.start + 1, buffer.text.length));
    case "I":
      return openInsert(state, buffer, lineStartOfOffset(buffer.text, buffer.start));
    case "A":
      return openInsert(state, buffer, lineEndOfOffset(buffer.text, buffer.start));
    case "o":
      return openLine(state, buffer, false);
    case "O":
      return openLine(state, buffer, true);
    case "G":
      return state.count > 0
        ? moved(resolved(state), buffer, lineOfCount(buffer.text, state.count))
        : moved(resolved(state), buffer, buffer.text.length);
    default:
      return motionFor(key.key) === null
        ? outcome(state, buffer, true)
        : moveTo(state, buffer, key.key, state.count);
  }
}

function moveTo(state: VimState, buffer: VimBuffer, name: string, count: number): VimOutcome {
  const motion = motionFor(name);
  if (motion === null) return outcome(resolved(state), buffer, true);
  if ((name === "gg" || name === "G") && count > 0) {
    return moved(resolved(state), buffer, lineOfCount(buffer.text, count));
  }
  return moved(resolved(state), buffer, motionCaret(motion, buffer.text, buffer.start, Math.max(1, count)));
}

function operatorKeydown(state: VimState, buffer: VimBuffer, key: VimKey): VimOutcome {
  const operator = state.operator;
  if (operator === null) return outcome(state, buffer, true);
  if (state.inner) {
    if (key.key !== "w") return outcome(resolved(state), buffer, true);
    const word = wordUnder(buffer.text, buffer.start);
    return word === null
      ? outcome(resolved(state), buffer, true)
      : applyOperator(state, buffer, operator, word.start, word.end);
  }
  if (key.key === "i") return outcome({ ...state, inner: true }, buffer, true);
  if (key.key === operator) return repeatedOperator(state, buffer, operator, state.count);
  if (key.key === "w") return applyWordOperator(state, buffer, operator);
  if (key.key === "$") {
    return applyOperator(state, buffer, operator, buffer.start, lineEndOfOffset(buffer.text, buffer.start));
  }
  return outcome(resolved(state), buffer, true);
}

function applyWordOperator(
  state: VimState,
  buffer: VimBuffer,
  operator: VimOperator,
): VimOutcome {
  const word = wordUnder(buffer.text, buffer.start);
  const onWord = word !== null && isWordChar(buffer.text[buffer.start] ?? "");
  if (operator === "c" && onWord && state.count <= 1) {
    return applyOperator(state, buffer, "c", buffer.start, word.end);
  }
  const lineEnd = lineEndOfOffset(buffer.text, buffer.start);
  let target = buffer.start;
  for (let step = 0; step < Math.max(1, state.count); step += 1) {
    target = nextWordStart(buffer.text, target);
  }
  return applyOperator(state, buffer, operator, buffer.start, Math.min(target, lineEnd));
}

function repeatedOperator(
  state: VimState,
  buffer: VimBuffer,
  operator: VimOperator,
  count: number,
): VimOutcome {
  if (operator === "c") {
    return applyOperator(
      state,
      buffer,
      "c",
      lineStartOfOffset(buffer.text, buffer.start),
      lineEndOfOffset(buffer.text, buffer.start),
    );
  }
  const block = lineBlock(buffer.text, lineIndexOf(buffer.text, buffer.start), Math.max(1, count));
  const register: Register = { text: block.text, linewise: true };
  if (operator === "y") return outcome({ ...resolved(state), register }, buffer, true);
  return applyEdit(state, buffer, {
    text: buffer.text.slice(0, block.from) + buffer.text.slice(block.to),
    caret: block.from,
    register,
  });
}

interface LineBlock {
  from: number;
  to: number;
  text: string;
}

/**
 * The whole lines from `line` on, as an offset range and as the text a register
 * keeps. A block that reaches the end of the text takes the newline before it
 * too, or deleting the last line would leave an empty one behind.
 */
function lineBlock(text: string, line: number, count: number): LineBlock {
  const starts = lineStarts(text);
  const first = Math.max(0, Math.min(line, starts.length - 1));
  const last = Math.min(first + count - 1, starts.length - 1);
  const end = last + 1 < starts.length ? (starts[last + 1] ?? text.length) : text.length;
  const start = starts[first] ?? 0;
  const from = end === text.length && start > 0 ? start - 1 : start;
  return { from, to: end, text: text.slice(start, end) };
}

function applyOperator(
  state: VimState,
  buffer: VimBuffer,
  operator: VimOperator,
  from: number,
  to: number,
): VimOutcome {
  if (to <= from) return outcome(resolved(state), buffer, true);
  const register: Register = { text: buffer.text.slice(from, to), linewise: false };
  if (operator === "y") return outcome({ ...resolved(state), register }, buffer, true);
  const edit: Edit = {
    text: buffer.text.slice(0, from) + buffer.text.slice(to),
    caret: from,
    register,
  };
  if (operator === "c") edit.insert = snapshot(buffer);
  return applyEdit(state, buffer, edit);
}

function deleteChars(state: VimState, buffer: VimBuffer, count: number): VimOutcome {
  const to = Math.min(buffer.start + Math.max(1, count), lineEndOfOffset(buffer.text, buffer.start));
  if (to <= buffer.start) return outcome(resolved(state), buffer, true);
  return applyEdit(state, buffer, {
    text: buffer.text.slice(0, buffer.start) + buffer.text.slice(to),
    caret: buffer.start,
    register: { text: buffer.text.slice(buffer.start, to), linewise: false },
  });
}

function paste(state: VimState, buffer: VimBuffer, count: number): VimOutcome {
  const register = state.register;
  if (register === null) return outcome(resolved(state), buffer, true);
  let text = buffer.text;
  let caret = buffer.start;
  for (let step = 0; step < Math.max(1, count); step += 1) {
    const pasted = register.linewise
      ? pasteLine(register.text, text, caret)
      : pasteAfter(register.text, text, caret);
    text = pasted.text;
    caret = pasted.caret;
  }
  return applyEdit(state, buffer, { text, caret });
}

function pasteLine(block: string, text: string, caret: number): { text: string; caret: number } {
  const starts = lineStarts(text);
  const line = lineIndexOf(text, caret);
  const at = line < starts.length - 1 ? (starts[line + 1] ?? text.length) : text.length;
  const separator = line === starts.length - 1 && text.length > 0 && !text.endsWith("\n") ? "\n" : "";
  const body = block.endsWith("\n") ? block : `${block}\n`;
  return { text: `${text.slice(0, at)}${separator}${body}${text.slice(at)}`, caret: at + separator.length };
}

function pasteAfter(content: string, text: string, caret: number): { text: string; caret: number } {
  const at = caret < lineEndOfOffset(text, caret) ? caret + 1 : caret;
  return { text: `${text.slice(0, at)}${content}${text.slice(at)}`, caret: at + content.length };
}

function openInsert(state: VimState, buffer: VimBuffer, caret: number): VimOutcome {
  return {
    state: { ...resolved(state), mode: "insert", insertBase: snapshot(buffer) },
    handled: true,
    text: buffer.text,
    start: caret,
    end: caret,
    focus: null,
  };
}

function openLine(state: VimState, buffer: VimBuffer, above: boolean): VimOutcome {
  const indent = lineIndentAt(buffer.text, buffer.start);
  const at = above ? lineStartOfOffset(buffer.text, buffer.start) : lineEndOfOffset(buffer.text, buffer.start);
  const body = above ? `${indent}\n` : `\n${indent}`;
  const caret = at + (above ? indent.length : 1 + indent.length);
  return {
    state: { ...resolved(state), mode: "insert", insertBase: snapshot(buffer) },
    handled: true,
    text: `${buffer.text.slice(0, at)}${body}${buffer.text.slice(at)}`,
    start: caret,
    end: caret,
    focus: null,
  };
}

function historyStep(state: VimState, buffer: VimBuffer, direction: "undo" | "redo"): VimOutcome {
  const from = direction === "undo" ? state.undo : state.redo;
  const entry = from[from.length - 1];
  if (entry === undefined) return outcome(resolved(state), buffer, true);
  const rest = from.slice(0, -1);
  return {
    state: {
      ...resolved(state),
      undo: direction === "undo" ? rest : pushUndo(state.undo, snapshot(buffer)),
      redo: direction === "undo" ? pushUndo(state.redo, snapshot(buffer)) : rest,
    },
    handled: true,
    text: entry.text,
    start: entry.caret,
    end: entry.caret,
    focus: null,
  };
}
