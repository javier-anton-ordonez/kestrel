/**
 * The language-agnostic half of the editing surface: the contract a language
 * plugs into `CodeEditor.svelte`, plus the caret and word arithmetic every
 * language shares.
 *
 * SQL and Python differ in what they colour and what they offer, not in how a
 * word is found or how a completion replaces the text under the caret — so
 * those live here once, and `sqlLanguage.ts` and `pythonLanguage.ts` only
 * carry the knowledge that is theirs. What the editor draws and what its popup
 * offers cannot drift apart, because both read the same `tokenize` and the
 * same `completionAt`.
 */
import type { SchemaTree } from "./types.ts";

/** One span of highlighted text. A document's tokens cover it, in order. */
export interface Token {
  kind: string;
  /** The token's text, verbatim, so the tokens of a document concatenate back to it. */
  text: string;
  /** Offset of the token's first character. */
  start: number;
}

type CompletionKind =
  | "keyword"
  | "builtin"
  | "helper"
  | "member"
  | "table"
  | "column"
  | "qualified";

export interface Completion {
  /** What gets inserted, verbatim. */
  label: string;
  kind: CompletionKind;
  /** Where it comes from, for the popup's second column. */
  detail?: string;
}

/**
 * What the editor needs to know about a language, and all of it: colouring and
 * completion come from one module, so the popup can never offer a name the
 * highlight layer paints as something else.
 */
export interface EditorLanguage {
  /** Split `text` into tokens that cover it completely and in order. */
  tokenize(text: string): Token[];
  /** What to offer at `caret`, from the language and from the live schema. */
  completionAt(text: string, caret: number, schema: SchemaTree | null): Completion[];
  /**
   * Whether the box may open at `caret` on top of `opensCompletionAt`, given
   * whether the editor holds the focus. SQL opens it where a table name is
   * expected, in a SELECT's selection list where a column is expected, and on
   * a focused empty buffer; a language without it keeps the word-and-dot rule
   * alone.
   */
  completionOpensAt?(text: string, caret: number, focused: boolean): boolean;
}

export function isWordChar(char: string): boolean {
  return /[\p{L}\p{N}_$]/u.test(char);
}

/**
 * The word the caret sits at the end of, or `null` when it is not at one.
 *
 * `caret` is an offset; the result is the half-open range the word occupies,
 * which is what both replacement and prefix filtering need.
 */
export function wordAt(text: string, caret: number): { word: string; start: number } | null {
  let start = caret;
  while (start > 0 && isWordChar(text[start - 1])) start -= 1;
  if (start === caret) return null;
  return { word: text.slice(start, caret), start };
}

/**
 * Whether a completion box may open at the caret: at the end of a word, or
 * right after a dot.
 *
 * The dot is not a word character, so the caret sitting on one has no word
 * under it — and that is exactly the moment Python answers with the members of
 * `db` or `kestrel` and SQL with the columns of a table. Anywhere else, with
 * neither a word nor a dot, this rule alone keeps the box closed: offering
 * every keyword at a space would be a box nobody reads. It is the rule every
 * language shares; where a language wants the box open beyond it — SQL, after
 * a table keyword and on a focused empty buffer — it says so through
 * `EditorLanguage.completionOpensAt`.
 */
export function opensCompletionAt(text: string, caret: number): boolean {
  if (wordAt(text, caret) !== null) return true;
  return caret > 0 && text[caret - 1] === ".";
}

/**
 * The range a completion's label writes over: the word under the caret, and
 * also the receiver before a dot when the caret sits on one — accepting
 * `users.id` on `users.` must rewrite the receiver the label names, not write
 * it a second time.
 *
 * With neither a word nor a dot under the caret the span is the caret itself:
 * the label is written where the caret is, which is what an acceptance means
 * where the box opens with nothing typed under it. Whether the box *should*
 * be open there is the opening rule's call, not this arithmetic's.
 */
export function completionSpan(
  text: string,
  caret: number,
  label: string,
): { start: number; end: number } {
  const word = wordAt(text, caret);
  let start = word?.start ?? caret;
  const dot = label.indexOf(".");
  if (dot > 0) {
    const receiver = label.slice(0, dot);
    const before = text.slice(0, start);
    if (before.endsWith(`${receiver}.`)) start -= receiver.length + 1;
    else if (before.endsWith(receiver)) start -= receiver.length;
  }
  return { start, end: caret };
}

/**
 * Whether a token closes itself, as opposed to running because the text ran
 * out.
 *
 * The difference decides what a caret sitting at the token's last offset means:
 * after `'abc'` the next character is code, after `'abc` the next character is
 * still string. A line comment never closes itself, so its end is always inside
 * it, which is what makes a caret at the end of a comment still a comment.
 */
function closesItself(token: Token): boolean {
  if (token.kind === "string") return /['"`]$/.test(token.text);
  if (token.kind !== "comment") return true;
  return token.text.startsWith("/*") && token.text.endsWith("*/");
}

/**
 * The token `offset` sits inside, or `null` when it sits between tokens.
 *
 * A half-typed literal is the normal state of a line being written, so the end
 * of an unclosed token still counts as inside it: the caret is typing the
 * string, not the code that follows a string that was never finished. The
 * token's first offset is not inside it — the caret there sits before the
 * token, in whatever comes next.
 */
export function tokenAt(tokens: readonly Token[], offset: number): Token | null {
  for (const token of tokens) {
    if (token.start > offset) break;
    const end = token.start + token.text.length;
    if (offset > token.start && offset < end) return token;
    if (offset === end && !closesItself(token)) return token;
  }
  return null;
}

/** A 1-based line and column, which is how engines count and how the gutter shows it. */
export function lineColumnAt(text: string, offset: number): { line: number; column: number } {
  const upTo = text.slice(0, Math.max(0, Math.min(offset, text.length)));
  const lineBreaks = upTo.split("\n");
  return { line: lineBreaks.length, column: (lineBreaks[lineBreaks.length - 1]?.length ?? 0) + 1 };
}

/** Every line's start offset, so the gutter can number lines without re-scanning. */
export function lineStarts(text: string): number[] {
  const starts = [0];
  for (let index = 0; index < text.length; index += 1) {
    if (text[index] === "\n") starts.push(index + 1);
  }
  return starts;
}

/**
 * Replace the word at `[start, end)` with `insertion`.
 *
 * Completion replaces the word rather than appending to it: the user asked what
 * matches, so the match they chose takes its place whole.
 */
export function replaceRange(text: string, start: number, end: number, insertion: string): string {
  return text.slice(0, start) + insertion + text.slice(end);
}
