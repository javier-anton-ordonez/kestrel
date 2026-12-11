/**
 * SQL lexical knowledge the editor needs, with no editor in it: colouring,
 * completion, when SQL wants the completion box open and where the caret is.
 * Both the textarea overlay and the completion popup read these, so what one
 * draws and what the other offers cannot drift apart.
 *
 * This is a tokeniser, not a parser. It knows the three dialects' literals and
 * comment forms because those are what decide whether a word is code, and it
 * stops there: a construct it does not understand is left as ordinary text
 * rather than guessed at, and the engine gets to be the one that reports it.
 *
 * The caret arithmetic and the `EditorLanguage` contract live in
 * `editorLanguage.ts`, which SQL shares with Python; the order the offers are
 * ranked in lives in `completionRank.ts`.
 */
import type { Completion, EditorLanguage } from "./editorLanguage.ts";
import { matchesTyped, rankCompletions } from "./completionRank.ts";
import { isWordChar, tokenAt, wordAt } from "./editorLanguage.ts";
import type { SchemaTree } from "./types.ts";

export { lineColumnAt, lineStarts, replaceRange, wordAt } from "./editorLanguage.ts";

type SqlTokenKind =
  | "keyword"
  | "string"
  | "number"
  | "comment"
  | "punctuation"
  | "identifier";

interface SqlToken {
  kind: SqlTokenKind;
  /** The token's text, verbatim, so the tokens of a document concatenate back to it. */
  text: string;
  /** Offset of the token's first character. */
  start: number;
}

/** Words the engines reserve. Offered by completion, coloured as keywords. */
const SQL_KEYWORDS = [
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

/**
 * The ways a statement commonly begins, in the order they lead an empty
 * buffer: with nothing typed there is no match to rank by, so these come
 * first and the rest of the list follows the ordinary ranks.
 */
const STATEMENT_STARTERS = [
  "select",
  "insert",
  "update",
  "delete",
  "create",
  "with",
  "drop",
  "alter",
  "truncate",
  "replace",
] as const;

/**
 * The text before the caret naming a table: one of the keywords that take a
 * table, then whitespace, then the name possibly half-typed — `select * from `,
 * `left join ord`. Nothing else opens the box: a keyword's own space is not a
 * licence for every space to open one.
 */
const TABLE_CLAUSE = /(?:^|[^\p{L}\p{N}_$])(?:from|join|update|into)\s+[\p{L}\p{N}_$]*$/iu;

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

/**
 * Whether a literal or comment closes itself, as opposed to running because the
 * text ran out: a caret at the end of `'abc` is still inside the string, a
 * caret at the end of `'abc'` is already in the code after it.
 */
export function insideLiteral(text: string, offset: number): boolean {
  const token = tokenAt(tokenize(text), offset);
  return token !== null && (token.kind === "string" || token.kind === "comment");
}

/** The statement holding the caret, and the caret's offset inside that slice. */
interface StatementSlice {
  text: string;
  caret: number;
}

/**
 * The statement holding `caret`: from right after the previous `;` to the next
 * one, or to the end of the buffer when none follows.
 *
 * Both ends are read from the tokeniser, not from the raw character, so a `;`
 * written inside a literal or a comment — part of that token, never a token of
 * its own — neither starts a statement nor closes the one being written. The
 * slice stops at the following `;` because only the statement under the caret
 * is being typed: a statement written later in the buffer must not feed its
 * tables or columns into this one's completion.
 */
function statementAt(text: string, caret: number): StatementSlice {
  let start = 0;
  let end = text.length;
  for (const token of tokenize(text)) {
    if (token.kind !== "punctuation" || token.text !== ";") continue;
    if (token.start < caret) {
      start = token.start + 1;
      continue;
    }
    end = token.start;
    break;
  }
  return { text: text.slice(start, end), caret: caret - start };
}

function parenDepth(tokens: readonly SqlToken[], upto: number): number {
  let depth = 0;
  for (const token of tokens) {
    if (token.start >= upto) break;
    if (token.text === "(") depth += 1;
    else if (token.text === ")") depth -= 1;
  }
  return depth;
}

/**
 * Whether `caret` sits in the selection list of the statement's SELECT: the
 * statement opens with the keyword, the caret is past `select` and before the
 * `from` that answers it — the one at the caret's own parenthesis depth, so a
 * completed subquery or a WHERE clause behind the caret keeps the box closed
 * instead of reopening it on an ordinary space. The FROM may lie anywhere
 * after the caret: while the list is being written, the table clause has not
 * been typed yet.
 */
function inSelectList(text: string, caret: number): boolean {
  const statement = statementAt(text, caret);
  const tokens = tokenize(statement.text);
  const offset = statement.caret;
  const first = tokens.find((token) => token.kind === "keyword");
  if (first?.text.toLowerCase() !== "select") return false;
  const depth = parenDepth(tokens, offset);
  let select: SqlToken | null = null;
  for (const token of tokens) {
    if (token.kind !== "keyword" || token.text.toLowerCase() !== "select") continue;
    if (token.start + token.text.length >= offset) continue;
    if (parenDepth(tokens, token.start) !== depth) continue;
    select = token;
  }
  if (select === null) return false;
  for (const token of tokens) {
    if (token.kind !== "keyword" || token.text.toLowerCase() !== "from") continue;
    if (token.start <= select.start) continue;
    if (parenDepth(tokens, token.start) !== depth) continue;
    return token.start >= offset;
  }
  return true;
}

/**
 * Whether SQL wants the completion box open where the shared word-and-dot
 * rule does not open it: on a focused editor holding an empty buffer, with the
 * common statement starts; after a table keyword, where the next thing to
 * write is a table name; and in a SELECT's selection list, where the next
 * thing to write is a column. An ordinary space elsewhere and a literal keep
 * the box closed — an ordinary space is not a place to complete, and a
 * literal is a string the user is writing.
 */
export function completionOpensAt(text: string, caret: number, focused: boolean): boolean {
  if (focused && text.trim() === "") return true;
  if (insideLiteral(text, caret)) return false;
  if (TABLE_CLAUSE.test(text.slice(0, caret))) return true;
  return inSelectList(text, caret);
}

/**
 * The first token at or after `start` that is neither whitespace nor a
 * comment — what actually follows in the text.
 */
function skipTrivia(tokens: readonly SqlToken[], start: number): number {
  let cursor = start;
  let token = tokens[cursor];
  while (
    token !== undefined &&
    (token.kind === "comment" || (token.kind === "punctuation" && /^\s+$/u.test(token.text)))
  ) {
    cursor += 1;
    token = tokens[cursor];
  }
  return cursor;
}

/**
 * The table name starting at `start`, walking past a schema qualifier, and
 * where it ends; `null` when no name is written there.
 */
function tableNameAt(
  tokens: readonly SqlToken[],
  start: number,
): { name: string; end: number } | null {
  let cursor = skipTrivia(tokens, start);
  let name = tokens[cursor];
  if (name?.kind !== "identifier") return null;
  while (true) {
    const dot = skipTrivia(tokens, cursor + 1);
    if (tokens[dot]?.text !== ".") break;
    const part = skipTrivia(tokens, dot + 1);
    if (tokens[part]?.kind !== "identifier") break;
    cursor = part;
    name = tokens[cursor];
  }
  if (name === undefined) return null;
  return { name: name.text, end: cursor };
}

/**
 * The index of the optional table alias after `end` — a bare identifier or
 * `as identifier` — or `end` itself when no alias follows, so a comma list
 * keeps walking instead of stopping at the first table's alias.
 */
function skipAlias(tokens: readonly SqlToken[], end: number): number {
  const at = skipTrivia(tokens, end + 1);
  const token = tokens[at];
  if (token?.kind === "identifier") return at;
  if (token?.kind === "keyword" && token.text.toLowerCase() === "as") {
    const name = skipTrivia(tokens, at + 1);
    if (tokens[name]?.kind === "identifier") return name;
  }
  return end;
}

/**
 * The tables the statement names, wherever it names them: after `from` or
 * `join`, in a comma list, before the caret or after it.
 */
function statementTables(statement: string): string[] {
  const tokens = tokenize(statement);
  const names: string[] = [];
  for (let index = 0; index < tokens.length; index += 1) {
    const token = tokens[index];
    if (token?.kind !== "keyword") continue;
    const word = token.text.toLowerCase();
    if (word !== "from" && word !== "join") continue;
    const first = tableNameAt(tokens, index + 1);
    if (first === null) continue;
    names.push(first.name);
    let cursor = skipAlias(tokens, first.end);
    while (true) {
      const comma = skipTrivia(tokens, cursor + 1);
      if (tokens[comma]?.text !== ",") break;
      const next = tableNameAt(tokens, comma + 1);
      if (next === null) break;
      names.push(next.name);
      cursor = skipAlias(tokens, next.end);
    }
    index = cursor;
  }
  return names;
}

/**
 * The columns of the tables the statement names, alphabetical by column name
 * with the qualified label as the tie-break; while the statement names no
 * table at all, every column of the schema in that same order.
 */
function selectListColumns(text: string, caret: number, schema: SchemaTree | null): Completion[] {
  const tables = statementTables(statementAt(text, caret).text);
  const objects = schema?.objects ?? [];
  const named =
    tables.length === 0
      ? objects
      : objects.filter((object) =>
          tables.some((table) => table.toLowerCase() === object.name.toLowerCase()),
        );
  const entries: { column: string; offer: Completion }[] = [];
  for (const object of named) {
    for (const column of object.columns) {
      entries.push({
        column: column.name.toLowerCase(),
        offer: {
          label: `${object.name}.${column.name}`,
          kind: "qualified",
          detail: column.dataType,
        },
      });
    }
  }
  entries.sort((left, right) => {
    if (left.column !== right.column) return left.column.localeCompare(right.column);
    return left.offer.label.toLowerCase().localeCompare(right.offer.label.toLowerCase());
  });
  return entries.map((entry) => entry.offer);
}

/**
 * What to offer at the caret, from the SQL keywords and from the schema of the
 * live connection, best match first.
 *
 * After a dot the offer is that table's columns, qualified, because the user's
 * next characters are a column and not a table. Inside a table clause — after
 * `from `, `join `, `update `, `into ` — the offer is the connection's tables
 * and views and nothing else: a keyword there would be a name the engine
 * cannot parse. In a SELECT's selection list the columns of the tables the
 * statement names come first, alphabetical and qualified, and no other table's
 * columns are offered; keywords and tables follow with their ordinary ranking,
 * so a typed letter still brings `from` up. Nothing is offered inside a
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
  if (TABLE_CLAUSE.test(text.slice(0, caret))) {
    for (const object of schema?.objects ?? []) {
      offers.push({ label: object.name, kind: "table", detail: object.kind });
    }
    return rankCompletions(offers, prefix, []);
  }

  if (inSelectList(text, caret)) {
    const columns = selectListColumns(text, caret, schema).filter((offer) =>
      matchesTyped(offer.label, prefix),
    );
    const rest: Completion[] = [];
    for (const keyword of SQL_KEYWORDS) rest.push({ label: keyword, kind: "keyword" });
    for (const object of schema?.objects ?? []) {
      rest.push({ label: object.name, kind: "table", detail: object.kind });
    }
    return [...columns, ...rankCompletions(rest, prefix, STATEMENT_STARTERS)];
  }

  for (const keyword of SQL_KEYWORDS) offers.push({ label: keyword, kind: "keyword" });
  for (const object of schema?.objects ?? []) {
    offers.push({ label: object.name, kind: "table", detail: object.kind });
    for (const column of object.columns) {
      offers.push({
        label: `${object.name}.${column.name}`,
        kind: "qualified",
        detail: column.dataType,
      });
    }
  }
  return rankCompletions(offers, prefix, STATEMENT_STARTERS);
}

export const sqlLanguage: EditorLanguage = { tokenize, completionAt, completionOpensAt };
