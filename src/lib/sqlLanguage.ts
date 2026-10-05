/**
 * SQL lexical knowledge the editor needs, with no editor in it: colouring,
 * completion and where the caret is. Both the textarea overlay and the
 * completion popup read these, so what one draws and what the other offers
 * cannot drift apart.
 *
 * This is a tokeniser, not a parser. It knows the three dialects' literals and
 * comment forms because those are what decide whether a word is code, and it
 * stops there: a construct it does not understand is left as ordinary text
 * rather than guessed at, and the engine gets to be the one that reports it.
 */
import type { SchemaTree } from "./types.ts";

export type SqlTokenKind =
  | "keyword"
  | "string"
  | "number"
  | "comment"
  | "punctuation"
  | "identifier";

export interface SqlToken {
  kind: SqlTokenKind;
  /** The token's text, verbatim, so the tokens of a document concatenate back to it. */
  text: string;
  /** Offset of the token's first character. */
  start: number;
}

/** Words the engines reserve. Offered by completion, coloured as keywords. */
export const SQL_KEYWORDS = [
  "add", "all", "alter", "and", "any", "as", "asc", "autoincrement", "begin", "between",
  "by", "case", "cast", "check", "collate", "column", "commit", "constraint", "create",
  "cross", "current_date", "current_time", "current_timestamp", "database", "default",
  "delete", "desc", "distinct", "drop", "else", "end", "escape", "except", "exists",
  "foreign", "from", "full", "group", "having", "if", "ignore", "in", "index", "inner",
  "insert", "intersect", "into", "is", "join", "key", "left", "like", "limit", "not",
  "null", "offset", "on", "or", "order", "outer", "primary", "references", "replace",
  "right", "rollback", "select", "set", "table", "then", "transaction", "trigger",
  "truncate", "union", "unique", "update", "using", "values", "view", "when", "where",
  "with",
] as const;

/** Join or set operators, which read as keywords but are written between operands. */
const OPERATOR_WORDS = new Set([
  "and", "cross", "else", "end", "except", "full", "inner", "intersect", "join", "left",
  "limit", "offset", "on", "or", "outer", "right", "union", "using", "when", "where",
]);

const KEYWORDS = new Set<string>(SQL_KEYWORDS);

function isWordChar(char: string): boolean {
  return /[\p{L}\p{N}_$]/u.test(char);
}

function isDigit(char: string): boolean {
  return char >= "0" && char <= "9";
}

/**
 * Split `text` into tokens that cover it completely and in order.
 *
 * A literal that never closes runs to the end of the text rather than being
 * reported: a half-typed quote is the normal state of a line being written, and
 * the engine's own parse error is a better message than one invented here.
 */
export function tokenize(text: string): SqlToken[] {
  const tokens: SqlToken[] = [];
  let index = 0;
  const push = (kind: SqlTokenKind, start: number, end: number) => {
    if (end > start) tokens.push({ kind, text: text.slice(start, end), start });
  };

  while (index < text.length) {
    const start = index;
    const char = text[index];

    if (/\s/u.test(char)) {
      while (index < text.length && /\s/u.test(text[index])) index += 1;
      push("punctuation", start, index);
      continue;
    }

    // `#` is a line comment in MySQL and Redis; SQLite only treats it as one at
    // the start of a line, which is too subtle to guess at while typing.
    if (char === "#" || (char === "-" && text[index + 1] === "-")) {
      while (index < text.length && text[index] !== "\n") index += 1;
      push("comment", start, index);
      continue;
    }

    if (char === "/" && text[index + 1] === "*") {
      index += 2;
      while (index < text.length && !(text[index] === "*" && text[index + 1] === "/")) index += 1;
      index = Math.min(text.length, index + 2);
      push("comment", start, index);
      continue;
    }

    if (char === "'" || char === '"' || char === "`") {
      index += 1;
      while (index < text.length) {
        if (text[index] === char) {
          if (text[index + 1] === char) {
            index += 2;
            continue;
          }
          index += 1;
          break;
        }
        index += 1;
      }
      push(char === "`" ? "identifier" : "string", start, index);
      continue;
    }

    if (isDigit(char) || (char === "." && isDigit(text[index + 1] ?? ""))) {
      index += 1;
      while (index < text.length && /[\d.eE]/.test(text[index])) {
        if (/[eE]/.test(text[index])) index += 1;
        index += 1;
      }
      push("number", start, index);
      continue;
    }

    if (isWordChar(char)) {
      while (index < text.length && isWordChar(text[index])) index += 1;
      const word = text.slice(start, index);
      const kind: SqlTokenKind =
        KEYWORDS.has(word.toLowerCase()) || OPERATOR_WORDS.has(word.toLowerCase())
          ? "keyword"
          : "identifier";
      push(kind, start, index);
      continue;
    }

    index += 1;
    push("punctuation", start, index);
  }

  return tokens;
}

export type CompletionKind = "keyword" | "table" | "column" | "qualified";

export interface Completion {
  /** What gets inserted, verbatim. */
  label: string;
  kind: CompletionKind;
  /** Where it comes from, for the popup's second column. */
  detail?: string;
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
 * Whether a literal or comment closes itself, as opposed to running because the
 * text ran out.
 *
 * The difference decides what a caret sitting at the token's last offset means:
 * after `'abc'` the next character is code, after `'abc` the next character is
 * still string. A line comment never closes itself, so its end is always inside
 * it, which is what makes a caret at the end of a `--` line a comment.
 */
function closesItself(token: SqlToken): boolean {
  if (token.kind === "string") return token.text.endsWith("'") || token.text.endsWith('"');
  if (token.kind !== "comment") return true;
  return token.text.startsWith("/*") && token.text.endsWith("*/");
}

/** True when `offset` falls inside a literal or a comment, where a word is not a word. */
export function insideLiteral(text: string, offset: number): boolean {
  for (const token of tokenize(text)) {
    if (token.start > offset) break;
    if (token.kind !== "string" && token.kind !== "comment") continue;
    const end = token.start + token.text.length;
    if (offset <= token.start) continue;
    if (offset < end) return true;
    if (offset === end && !closesItself(token)) return true;
  }
  return false;
}

/**
 * What to offer at the caret, from the SQL keywords and from the schema of the
 * live connection.
 *
 * After a dot the offer is that table's columns, qualified, because the user's
 * next characters are a column and not a table. Nothing is offered inside a
 * literal: completing there would edit a string the user is writing.
 */
export function completionAt(text: string, caret: number, schema: SchemaTree | null): Completion[] {
  if (insideLiteral(text, caret)) return [];
  const word = wordAt(text, caret);
  const prefix = (word?.word ?? "").toLowerCase();
  const start = word?.start ?? caret;
  const qualified = start > 0 && text[start - 1] === ".";

  if (qualified) {
    const before = text.slice(0, start - 1);
    const table = /(?:^|[^\w$.])([\p{L}\p{N}_$]+)$/u.exec(before)?.[1] ?? "";
    const object = schema?.objects.find((entry) => entry.name.toLowerCase() === table.toLowerCase());
    if (object === undefined) return [];
    return object.columns
      .filter((column) => column.name.toLowerCase().startsWith(prefix))
      .map((column) => ({
        label: `${object.name}.${column.name}`,
        kind: "qualified" as const,
        detail: column.dataType,
      }));
  }

  const offers: Completion[] = [];
  for (const keyword of SQL_KEYWORDS) {
    if (keyword.startsWith(prefix)) offers.push({ label: keyword, kind: "keyword" });
  }
  for (const object of schema?.objects ?? []) {
    if (!object.name.toLowerCase().startsWith(prefix)) continue;
    offers.push({ label: object.name, kind: "table", detail: object.kind });
    for (const column of object.columns) {
      if (!column.name.toLowerCase().startsWith(prefix)) continue;
      offers.push({
        label: `${object.name}.${column.name}`,
        kind: "qualified",
        detail: column.dataType,
      });
    }
  }
  // A word the user has already finished in full has nothing to complete to, and
  // offering it back is a popup with one entry that changes nothing when accepted.
  return offers
    .filter((offer) => offer.label.toLowerCase() !== prefix)
    .sort((left, right) => left.label.length - right.label.length || left.label.localeCompare(right.label));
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