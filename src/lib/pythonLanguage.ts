/**
 * Python lexical knowledge the editor needs, with no editor in it: colouring,
 * completion and where the caret is — the Python half of `editorLanguage.ts`.
 *
 * The script a user writes here runs with the runner's context already
 * mounted: `kestrel` (the helper) and `db` (the active connection) are in its
 * globals, never imported and never written by hand. Completion mirrors that —
 * it offers the helper's API behind `kestrel.`, the connection's methods behind
 * `db.`, and the live schema's tables *inside* the string a `db.query` call is
 * being written with.
 */
import type { Completion, EditorLanguage, Token } from "./editorLanguage.ts";
import { isWordChar, tokenAt, wordAt } from "./editorLanguage.ts";
import type { EngineKind, SchemaTree } from "./types.ts";

const PYTHON_KEYWORDS = [
  "False", "None", "True", "and", "as", "assert", "async", "await", "break",
  "class", "continue", "def", "del", "elif", "else", "except", "finally",
  "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal",
  "not", "or", "pass", "raise", "return", "try", "while", "with", "yield",
] as const;

const PYTHON_BUILTINS = [
  "abs", "all", "any", "bool", "bytes", "callable", "chr", "dict", "dir",
  "enumerate", "filter", "float", "format", "frozenset", "getattr", "globals",
  "hasattr", "hash", "help", "id", "input", "int", "isinstance", "issubclass",
  "iter", "len", "list", "locals", "map", "max", "memoryview", "min", "next",
  "object", "open", "ord", "pow", "print", "property", "range", "repr",
  "reversed", "round", "set", "setattr", "slice", "sorted", "str", "sum",
  "super", "tuple", "type", "vars", "zip",
] as const;

/** The globals the launcher puts in the script's namespace (`python.rs`, LAUNCHER). */
export const CONTEXT_GLOBALS = ["db", "kestrel"] as const;

/**
 * The helper's public surface, mirroring `__all__` of
 * `src-tauri/src/python/kestrel.py`. A name added to the helper and not here
 * (or the other way round) fails `pythonLanguage.test.ts`, which reads the
 * file: the popup must never go quiet on an API that exists, nor offer one
 * that does not.
 */
export const KEYSTREL_MEMBERS = [
  "config_path",
  "connections",
  "find_connection",
  "connect",
  "sqlite",
  "mysql",
  "redis",
] as const;

/** The methods every `db` handle exposes in `kestrel.py` (`query`/`execute`/`close`). */
export const DB_MEMBERS = ["query", "execute", "close"] as const;

/**
 * What a Redis handle exposes instead: commands, not SQL plus parameters, so
 * there is no `execute` to offer — the same split `kestrel_api.rs` answers
 * with on the backend side.
 */
export const REDIS_DB_MEMBERS = ["query", "close"] as const;

/** The `db` members of a connection's engine; no engine known → the SQL set. */
export function dbMembersFor(engine: EngineKind | null | undefined): readonly string[] {
  return engine === "redis" ? REDIS_DB_MEMBERS : DB_MEMBERS;
}

const KEYWORDS = new Set<string>(PYTHON_KEYWORDS);
const COLOURED = new Set<string>([...PYTHON_BUILTINS, ...CONTEXT_GLOBALS]);

const GLOBAL_OFFERS: readonly Completion[] = [
  { label: "db", kind: "builtin", detail: "active connection" },
  { label: "kestrel", kind: "builtin", detail: "helper" },
];

/**
 * Prefix filter, exact-match drop and shortest-first order, in one place: the
 * same rule has to hold for every branch of `completionAt`, or two branches of
 * one popup would disagree about what matches.
 */
function fit(offers: Completion[], prefix: string): Completion[] {
  const lower = prefix.toLowerCase();
  return offers
    .filter((offer) => offer.label.toLowerCase().startsWith(lower))
    .filter((offer) => offer.label.toLowerCase() !== lower)
    .sort((left, right) => left.label.length - right.label.length || left.label.localeCompare(right.label));
}

function isDigit(char: string): boolean {
  return char >= "0" && char <= "9";
}

function scanString(text: string, start: number, quote: string): number {
  const triple = text.startsWith(quote.repeat(3), start);
  const closer = triple ? quote.repeat(3) : quote;
  let index = start + (triple ? 3 : 1);
  while (index < text.length) {
    if (text.startsWith(closer, index)) return index + closer.length;
    if (text[index] === "\\") {
      index += 2;
      continue;
    }
    // An unclosed single-quoted literal ends at the newline, as Python's own
    // grammar does: running to the end of the document would paint every line
    // after a half-typed quote green.
    if (!triple && text[index] === "\n") return index;
    index += 1;
  }
  return text.length;
}

function scanNumber(text: string, start: number): number {
  let index = start + 1;
  while (index < text.length) {
    const char = text[index];
    if (/[\p{L}\p{N}_]/u.test(char) || char === ".") {
      index += 1;
      continue;
    }
    if ((char === "+" || char === "-") && /[eE]/.test(text[index - 1] ?? "")) {
      index += 1;
      continue;
    }
    break;
  }
  return index;
}

/**
 * Split `text` into tokens that cover it completely and in order.
 *
 * Keywords are matched case-sensitively, because Python's are: `If` is a name,
 * not a keyword, and colouring it as one would be a lie about the grammar.
 */
export function tokenize(text: string): Token[] {
  const tokens: Token[] = [];
  let index = 0;
  const push = (kind: string, start: number, end: number) => {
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

    if (char === "#") {
      while (index < text.length && text[index] !== "\n") index += 1;
      push("comment", start, index);
      continue;
    }

    if (char === "'" || char === '"') {
      index = scanString(text, index, char);
      push("string", start, index);
      continue;
    }

    if (isDigit(char) || (char === "." && isDigit(text[index + 1] ?? ""))) {
      index = scanNumber(text, index);
      push("number", start, index);
      continue;
    }

    if (isWordChar(char)) {
      while (index < text.length && isWordChar(text[index])) index += 1;
      const word = text.slice(start, index);
      const kind = KEYWORDS.has(word) ? "keyword" : COLOURED.has(word) ? "builtin" : "identifier";
      push(kind, start, index);
      continue;
    }

    index += 1;
    push("punctuation", start, index);
  }

  return tokens;
}

const QUERY_OPENING = /\bdb\s*\.\s*(?:query|execute)\s*\(\s*$/u;
const RECEIVER = /(?:^|[^\w$.])([\p{L}\p{N}_$]+)$/u;

/**
 * What to offer at the caret.
 *
 * Three contexts, in order: inside a comment nothing is code; inside a string
 * only the tables of the connection are offered, and only when the string is
 * the argument of a `db.query`/`db.execute` being written; everywhere else the
 * keywords, the builtins and — after a dot — the members of `db` or `kestrel`.
 */
export function completionAt(text: string, caret: number, schema: SchemaTree | null): Completion[] {
  return completionAtFor(null, text, caret, schema);
}

/** `completionAt` of the language of a connection's engine. */
export function completionAtFor(
  engine: EngineKind | null | undefined,
  text: string,
  caret: number,
  schema: SchemaTree | null,
): Completion[] {
  const token = tokenAt(tokenize(text), caret);
  if (token?.kind === "comment") return [];

  const word = wordAt(text, caret);
  const prefix = word?.word ?? "";
  const start = word?.start ?? caret;

  if (token?.kind === "string") {
    if (!QUERY_OPENING.test(text.slice(0, token.start))) return [];
    const tables = (schema?.objects ?? []).map((object) => ({
      label: object.name,
      kind: "table" as const,
      detail: object.kind,
    }));
    return fit(tables, prefix);
  }

  if (start > 0 && text[start - 1] === ".") {
    const receiver = RECEIVER.exec(text.slice(0, start - 1))?.[1] ?? "";
    if (receiver === "db") {
      return fit(
        dbMembersFor(engine).map((name) => ({ label: name, kind: "member" as const, detail: "db" })),
        prefix,
      );
    }
    if (receiver === "kestrel") {
      return fit(
        KEYSTREL_MEMBERS.map((name) => ({ label: name, kind: "helper" as const, detail: "kestrel" })),
        prefix,
      );
    }
    return [];
  }

  if (word === null) return [];
  const offers: Completion[] = [];
  for (const keyword of PYTHON_KEYWORDS) offers.push({ label: keyword, kind: "keyword" });
  for (const builtin of PYTHON_BUILTINS) {
    offers.push({ label: builtin, kind: "builtin", detail: "built-in" });
  }
  offers.push(...GLOBAL_OFFERS);
  return fit(offers, prefix);
}

export const pythonLanguage: EditorLanguage = { tokenize, completionAt };

/** The Python language for a connection's engine: `db.` offers what its handle has. */
export function pythonLanguageFor(engine: EngineKind | null | undefined): EditorLanguage {
  return { tokenize, completionAt: (text, caret, schema) => completionAtFor(engine, text, caret, schema) };
}
