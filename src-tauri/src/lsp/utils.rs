//! SQL vocabulary shared by the LSP handlers — KES-51.
//!
//! [`SQL_KEYWORDS`] is spelled the way the editor's own completion already
//! offers it (`src/lib/sqlLanguage.ts`), lowercase, so a server item and a
//! builtin item for the same word carry the same label: the merge rule ("the
//! server wins on equal label") then replaces a row instead of showing two.

/// Words any SQL statement of the v1 engines may use, in the order they are
/// offered. This is a completion vocabulary, not a grammar: the parser decides
/// what is legal, this list decides what is convenient to type.
pub const SQL_KEYWORDS: &[&str] = &[
    "add",
    "all",
    "alter",
    "and",
    "any",
    "as",
    "asc",
    "autoincrement",
    "begin",
    "between",
    "by",
    "case",
    "cast",
    "check",
    "collate",
    "column",
    "commit",
    "constraint",
    "create",
    "cross",
    "current_date",
    "current_time",
    "current_timestamp",
    "database",
    "default",
    "delete",
    "desc",
    "distinct",
    "drop",
    "else",
    "end",
    "escape",
    "except",
    "exists",
    "false",
    "foreign",
    "from",
    "full",
    "group",
    "having",
    "if",
    "ignore",
    "in",
    "index",
    "inner",
    "insert",
    "intersect",
    "into",
    "is",
    "join",
    "key",
    "left",
    "like",
    "limit",
    "not",
    "null",
    "offset",
    "on",
    "or",
    "order",
    "outer",
    "primary",
    "references",
    "replace",
    "right",
    "rollback",
    "select",
    "set",
    "table",
    "then",
    "transaction",
    "trigger",
    "true",
    "truncate",
    "union",
    "unique",
    "update",
    "using",
    "values",
    "view",
    "when",
    "where",
    "with",
];

/// Whether `word` is one of [`SQL_KEYWORDS`], ignoring case: the tokenizer hands
/// words back verbatim, so the comparison cannot assume one spelling.
pub fn is_keyword(word: &str) -> bool {
    SQL_KEYWORDS
        .iter()
        .any(|keyword| keyword.eq_ignore_ascii_case(word))
}
