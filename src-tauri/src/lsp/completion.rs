//! Kestrel's own SQL completion source — KES-51 (`docs/adr-014-lsp-client.md`).
//!
//! Pure logic, no state and no process: this is the source Kestrel serves *on
//! its own*, with no language server involved, because a generic SQL server
//! cannot know the schema of the connection being edited. The caller reads the
//! document and the schema snapshot out of [`state`] and calls [`completions`].
//! What is decided here:
//!
//! 1. **What is being completed.** A word after `FROM`/`JOIN`/`UPDATE`/`INSERT
//!    INTO`/`CREATE TABLE` is a table reference; a word after a `.` is a column
//!    of the qualifier on its left; anything else is a column expression. The
//!    answer comes from tokenizing the text *before* the caret, so it works while
//!    the statement is still incomplete — the normal state of a line being typed.
//! 2. **Which tables are in scope.** The statement under the caret is parsed with
//!    `sqlparser`; when the parse fails (again: incomplete SQL) a token scan
//!    recovers the names after those keywords and their aliases, and a parsed
//!    statement that yields no tables is re-scanned too.
//! 3. **What to offer.** Table context lists the cached tables and views; column
//!    context lists the columns of the tables in scope, resolving aliases, and
//!    the aliases themselves; a qualifier (`u.`) narrows to that relation. SQL
//!    keywords close the list, except after a dot, where a keyword would be
//!    syntactically wrong.
//!
//! Nothing is offered inside a string or a comment: completing there would edit
//! text the user is writing, not code.
//!
//! The list is bounded by [`MAX_COMPLETION_ITEMS`] and deduplicated by label, so
//! one column reached through two tables appears once. The prefix already typed
//! filters the list at the source (the editor filters too; doing it here keeps
//! the payload small). No `textEdit` is returned, so the frontend's position
//! mapping (`src/lib/lspPositions.ts`) stays the single place that decides what
//! text a chosen item replaces.
//!
//! [`state`]: crate::lsp::state

use std::collections::HashSet;

use lsp_types::{CompletionItem, CompletionItemKind};
use sqlparser::ast::{
    FromTable, Ident, ObjectName, Query, SetExpr, Statement, TableFactor, TableObject,
    TableWithJoins, UpdateTableFromKind,
};
use sqlparser::dialect::{Dialect, GenericDialect, MySqlDialect, SQLiteDialect};
use sqlparser::keywords::Keyword;
use sqlparser::parser::Parser;
use sqlparser::tokenizer::{Token, Tokenizer};

use crate::config::EngineKind;
use crate::db::schema::SchemaObjectKind;

use super::state::{CachedObject, SchemaCache, SchemaSnapshot};
use super::utils::SQL_KEYWORDS;

/// Upper bound on the items returned for one request. Large schemas are
/// common, so the list is capped and the client is told it was truncated.
pub const MAX_COMPLETION_ITEMS: usize = 100;

/// What the caret position asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Requested {
    /// A table reference: after `FROM`, `JOIN`, `UPDATE`, `INSERT INTO`, ...
    Tables,
    /// A column expression, optionally narrowed to the relation before a dot.
    Columns { qualifier: Option<String> },
}

/// One relation the statement under the caret reads from or writes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopedTable {
    pub name: String,
    pub alias: Option<String>,
}

/// The items for one request, plus whether the cap dropped some.
#[derive(Debug)]
pub struct Completions {
    pub items: Vec<CompletionItem>,
    pub truncated: bool,
}

/// The dialect `sqlparser` parses and tokenizes the editor's text with. Redis
/// has no SQL schema (its browser is KES-11), so the generic dialect keeps the
/// lexer permissive for that case.
pub fn dialect_for(engine: EngineKind) -> Box<dyn Dialect> {
    match engine {
        EngineKind::Sqlite => Box::new(SQLiteDialect {}),
        EngineKind::MySql | EngineKind::MariaDb => Box::new(MySqlDialect {}),
        EngineKind::Redis => Box::new(GenericDialect),
    }
}

/// Byte offset of an LSP position: `character` counts UTF-16 code units of the
/// line, not bytes and not Unicode scalars. A position past the end of a line or
/// of the text clamps to the next boundary instead of failing.
pub fn offset_at(text: &str, line: u32, character: u32) -> usize {
    let mut remaining_lines = line;
    let mut line_start = 0;
    for (index, ch) in text.char_indices() {
        if remaining_lines == 0 {
            break;
        }
        if ch == '\n' {
            remaining_lines -= 1;
            line_start = index + 1;
        }
    }
    if remaining_lines > 0 {
        return text.len();
    }
    let line_end = text[line_start..]
        .find('\n')
        .map(|offset| line_start + offset)
        .unwrap_or(text.len());
    let mut units = 0;
    for (index, ch) in text[line_start..line_end].char_indices() {
        if units >= character {
            return floor_char_boundary(text, line_start + index);
        }
        units += ch.len_utf16() as u32;
    }
    let line_end = if text[line_start..line_end].ends_with('\r') {
        line_end - 1
    } else {
        line_end
    };
    floor_char_boundary(text, line_end)
}

/// Whether the caret sits inside a string literal or a comment.
pub fn inside_literal(text: &str, offset: usize) -> bool {
    literal_spans(text).iter().any(|span| {
        span.start <= offset && (offset < span.end || (!span.closed && offset == span.end))
    })
}

/// The words to complete at `prefix` (the document text before the caret).
pub fn requested(prefix: &str, dialect: &dyn Dialect) -> Requested {
    let Some(tokens) = significant_tokens(prefix, dialect) else {
        return Requested::Columns { qualifier: None };
    };
    match tokens.last() {
        Some(Token::Period) => Requested::Columns {
            qualifier: qualifier_before_period(&tokens),
        },
        Some(Token::Word(word)) if is_table_anchor(word.keyword) => Requested::Tables,
        _ => match last_clause(&tokens) {
            Some(keyword) if is_table_anchor(keyword) => Requested::Tables,
            _ => Requested::Columns { qualifier: None },
        },
    }
}

/// The relations the statement under the caret reads from or writes to, with
/// the alias each one was given. `sqlparser` answers for a statement complete
/// enough to parse; the token scan answers for the rest.
pub fn tables_in_scope(text: &str, offset: usize, dialect: &dyn Dialect) -> Vec<ScopedTable> {
    let statement = statement_at(text, offset);
    if let Some(tables) = parsed_tables(statement, dialect)
        && !tables.is_empty()
    {
        return dedupe_scope(tables);
    }
    dedupe_scope(scanned_tables(statement, dialect))
}

/// The completion items for `offset`, filtered by the prefix already typed.
pub fn completions(text: &str, offset: usize, snapshot: &SchemaSnapshot) -> Completions {
    let offset = floor_char_boundary(text, offset.min(text.len()));
    if inside_literal(text, offset) {
        return Completions {
            items: Vec::new(),
            truncated: false,
        };
    }
    let dialect = match snapshot.engine {
        Some(engine) => dialect_for(engine),
        None => Box::new(GenericDialect),
    };
    let prefix = &text[..offset];
    let requested = requested(prefix, dialect.as_ref());
    let scope = tables_in_scope(text, offset, dialect.as_ref());
    let mut builder = Builder::new(typed_word(prefix));

    match &requested {
        Requested::Tables => builder.tables(snapshot.cache.as_ref()),
        Requested::Columns { qualifier } => {
            builder.columns(snapshot.cache.as_ref(), &scope, qualifier.as_deref());
        }
    }
    if !matches!(requested, Requested::Columns { qualifier: Some(_) }) {
        builder.keywords();
    }
    builder.finish()
}

struct Builder {
    typed: String,
    seen: HashSet<String>,
    items: Vec<CompletionItem>,
    truncated: bool,
}

impl Builder {
    fn new(typed: String) -> Self {
        Self {
            typed,
            seen: HashSet::new(),
            items: Vec::new(),
            truncated: false,
        }
    }

    fn push(&mut self, label: String, kind: CompletionItemKind, detail: Option<String>) {
        if !self.typed.is_empty() && !label.to_lowercase().starts_with(&self.typed) {
            return;
        }
        if !self.seen.insert(label.to_lowercase()) {
            return;
        }
        if self.items.len() >= MAX_COMPLETION_ITEMS {
            self.truncated = true;
            return;
        }
        self.items.push(CompletionItem {
            label,
            kind: Some(kind),
            detail,
            ..Default::default()
        });
    }

    fn tables(&mut self, cache: Option<&SchemaCache>) {
        let Some(cache) = cache else {
            return;
        };
        for object in &cache.objects {
            let detail = match object.kind {
                SchemaObjectKind::Table => "table",
                SchemaObjectKind::View => "view",
            };
            self.push(
                object.name.clone(),
                CompletionItemKind::CLASS,
                Some(detail.to_string()),
            );
        }
    }

    fn columns(
        &mut self,
        cache: Option<&SchemaCache>,
        scope: &[ScopedTable],
        qualifier: Option<&str>,
    ) {
        let Some(cache) = cache else {
            return;
        };
        if let Some(qualifier) = qualifier {
            if let Some((object, reference)) = resolve_qualifier(cache, scope, qualifier) {
                push_object_columns(self, object, &reference);
            }
            return;
        }
        for scoped in scope {
            let Some(object) = find_object(cache, &scoped.name) else {
                continue;
            };
            push_object_columns(self, object, &scoped.reference_name());
        }
        for scoped in scope {
            if let Some(alias) = &scoped.alias {
                self.push(
                    alias.clone(),
                    CompletionItemKind::VARIABLE,
                    Some(scoped.name.clone()),
                );
            }
        }
    }

    fn keywords(&mut self) {
        for keyword in SQL_KEYWORDS {
            self.push((*keyword).to_string(), CompletionItemKind::KEYWORD, None);
        }
    }

    fn finish(self) -> Completions {
        Completions {
            items: self.items,
            truncated: self.truncated,
        }
    }
}

impl ScopedTable {
    /// The name the statement refers to the relation by: its alias when it has
    /// one, its own name otherwise. Used for the `relation.column` detail.
    fn reference_name(&self) -> String {
        self.alias.clone().unwrap_or_else(|| self.name.clone())
    }
}

fn push_object_columns(builder: &mut Builder, object: &CachedObject, reference: &str) {
    for column in &object.columns {
        let detail = format!("{reference}.{} · {}", column.name, column.data_type);
        builder.push(column.name.clone(), CompletionItemKind::FIELD, Some(detail));
    }
}

fn find_object<'a>(cache: &'a SchemaCache, name: &str) -> Option<&'a CachedObject> {
    cache.objects.iter().find(|object| {
        object.name.eq_ignore_ascii_case(name)
            || object
                .name
                .rsplit('.')
                .next()
                .is_some_and(|tail| tail.eq_ignore_ascii_case(name))
    })
}

/// The table a qualifier refers to, and the name the statement refers to it by:
/// the alias when the qualifier is one, otherwise the relation's own name.
fn resolve_qualifier<'a>(
    cache: &'a SchemaCache,
    scope: &[ScopedTable],
    qualifier: &str,
) -> Option<(&'a CachedObject, String)> {
    if let Some(scoped) = scope.iter().find(|scoped| {
        scoped.reference_name().eq_ignore_ascii_case(qualifier)
            || scoped.name.eq_ignore_ascii_case(qualifier)
    }) {
        return find_object(cache, &scoped.name).map(|object| (object, scoped.reference_name()));
    }
    find_object(cache, qualifier).map(|object| (object, object.name.clone()))
}

fn qualifier_before_period(tokens: &[Token]) -> Option<String> {
    tokens
        .len()
        .checked_sub(2)
        .and_then(|index| match &tokens[index] {
            Token::Word(word) => Some(word),
            _ => None,
        })
        .filter(|word| !is_clause_keyword(word.keyword))
        .map(|word| word.value.clone())
}

fn last_clause(tokens: &[Token]) -> Option<Keyword> {
    tokens.iter().rev().find_map(|token| match token {
        Token::Word(word) if is_clause_keyword(word.keyword) => Some(word.keyword),
        _ => None,
    })
}

fn is_table_anchor(keyword: Keyword) -> bool {
    matches!(
        keyword,
        Keyword::FROM
            | Keyword::JOIN
            | Keyword::INTO
            | Keyword::UPDATE
            | Keyword::TABLE
            | Keyword::VIEW
    )
}

fn is_clause_keyword(keyword: Keyword) -> bool {
    is_table_anchor(keyword)
        || matches!(
            keyword,
            Keyword::SELECT
                | Keyword::WHERE
                | Keyword::ON
                | Keyword::HAVING
                | Keyword::GROUP
                | Keyword::ORDER
                | Keyword::BY
                | Keyword::SET
                | Keyword::VALUES
                | Keyword::RETURNING
                | Keyword::USING
                | Keyword::DELETE
                | Keyword::INSERT
                | Keyword::DISTINCT
                | Keyword::LIMIT
                | Keyword::OFFSET
                | Keyword::UNION
                | Keyword::AS
                | Keyword::CASE
                | Keyword::WHEN
                | Keyword::THEN
                | Keyword::ELSE
                | Keyword::END
                | Keyword::AND
                | Keyword::OR
                | Keyword::NOT
                | Keyword::IS
                | Keyword::IN
                | Keyword::LIKE
                | Keyword::BETWEEN
                | Keyword::EXISTS
        )
}

fn significant_tokens(sql: &str, dialect: &dyn Dialect) -> Option<Vec<Token>> {
    let tokens = Tokenizer::new(dialect, sql).tokenize().ok()?;
    Some(
        tokens
            .into_iter()
            .filter(|token| !matches!(token, Token::Whitespace(_)))
            .collect(),
    )
}

fn parsed_tables(sql: &str, dialect: &dyn Dialect) -> Option<Vec<ScopedTable>> {
    let statements = Parser::parse_sql(dialect, sql).ok()?;
    let mut tables = Vec::new();
    for statement in &statements {
        collect_statement_tables(statement, &mut tables);
    }
    Some(tables)
}

fn collect_statement_tables(statement: &Statement, out: &mut Vec<ScopedTable>) {
    match statement {
        Statement::Query(query) => collect_query_tables(query, out),
        Statement::Update { table, from, .. } => {
            collect_table_with_joins(table, out);
            match from {
                Some(UpdateTableFromKind::BeforeSet(items))
                | Some(UpdateTableFromKind::AfterSet(items)) => {
                    for item in items {
                        collect_table_with_joins(item, out);
                    }
                }
                None => {}
            }
        }
        Statement::Insert(insert) => {
            if let TableObject::TableName(name) = &insert.table {
                push_object_name(name, insert.table_alias.as_ref(), out);
            }
        }
        Statement::Delete(delete) => {
            let items = match &delete.from {
                FromTable::WithFromKeyword(items) | FromTable::WithoutKeyword(items) => items,
            };
            for item in items {
                collect_table_with_joins(item, out);
            }
        }
        _ => {}
    }
}

fn collect_query_tables(query: &Query, out: &mut Vec<ScopedTable>) {
    collect_set_expr_tables(&query.body, out);
}

fn collect_set_expr_tables(body: &SetExpr, out: &mut Vec<ScopedTable>) {
    match body {
        SetExpr::Select(select) => {
            for item in &select.from {
                collect_table_with_joins(item, out);
            }
        }
        SetExpr::Query(inner) => collect_query_tables(inner, out),
        SetExpr::SetOperation { left, right, .. } => {
            collect_set_expr_tables(left, out);
            collect_set_expr_tables(right, out);
        }
        _ => {}
    }
}

fn collect_table_with_joins(item: &TableWithJoins, out: &mut Vec<ScopedTable>) {
    collect_table_factor(&item.relation, out);
    for join in &item.joins {
        collect_table_factor(&join.relation, out);
    }
}

fn collect_table_factor(factor: &TableFactor, out: &mut Vec<ScopedTable>) {
    match factor {
        TableFactor::Table { name, alias, .. } => {
            push_object_name(name, alias.as_ref().map(|alias| &alias.name), out)
        }
        TableFactor::Derived {
            subquery, alias, ..
        } => {
            if let Some(alias) = alias {
                out.push(ScopedTable {
                    name: alias.name.value.clone(),
                    alias: None,
                });
            }
            collect_query_tables(subquery, out);
        }
        _ => {}
    }
}

fn push_object_name(name: &ObjectName, alias: Option<&Ident>, out: &mut Vec<ScopedTable>) {
    let Some(tail) = name.0.last().and_then(|part| part.as_ident()) else {
        return;
    };
    let alias = alias.map(|alias| alias.value.clone());
    out.push(ScopedTable {
        name: tail.value.clone(),
        alias: alias.filter(|alias| !alias.eq_ignore_ascii_case(&tail.value)),
    });
}

fn scanned_tables(sql: &str, dialect: &dyn Dialect) -> Vec<ScopedTable> {
    let Some(tokens) = significant_tokens(sql, dialect) else {
        return Vec::new();
    };
    let mut tables = Vec::new();
    let mut in_from_list = false;
    let mut depth = 0usize;
    let mut index = 0;
    while index < tokens.len() {
        match &tokens[index] {
            Token::LParen => {
                depth += 1;
                index += 1;
            }
            Token::RParen => {
                depth = depth.saturating_sub(1);
                index += 1;
            }
            Token::Comma if in_from_list && depth == 0 => {
                if let Some((table, alias, next)) = read_reference(&tokens, index + 1) {
                    tables.push(ScopedTable { name: table, alias });
                    index = next;
                } else {
                    index += 1;
                }
            }
            Token::Word(word) => {
                if is_table_anchor(word.keyword) {
                    in_from_list = true;
                    if let Some((table, alias, next)) = read_reference(&tokens, index + 1) {
                        tables.push(ScopedTable { name: table, alias });
                        index = next;
                        continue;
                    }
                } else if is_clause_keyword(word.keyword) {
                    in_from_list = false;
                }
                index += 1;
            }
            _ => index += 1,
        }
    }
    tables
}

/// Read one relation reference at `start`: the name (the last segment of a
/// dotted name, which is what the schema tree keys on) and the alias it is
/// bound to, either explicit (`AS x`) or implicit (`x`). Returns the index of
/// the first token after the reference.
fn read_reference(tokens: &[Token], start: usize) -> Option<(String, Option<String>, usize)> {
    let mut index = start;
    let mut name = None;
    loop {
        match tokens.get(index) {
            Some(Token::Word(word)) if !is_table_anchor(word.keyword) => {
                name = Some(word.value.clone());
                index += 1;
            }
            _ => break,
        }
        if matches!(tokens.get(index), Some(Token::Period)) {
            index += 1;
        } else {
            break;
        }
    }
    let name = name?;
    let mut alias = None;
    if let Some(Token::Word(word)) = tokens.get(index) {
        if word.keyword == Keyword::AS {
            if let Some(Token::Word(alias_word)) = tokens.get(index + 1)
                && !is_clause_keyword(alias_word.keyword)
            {
                alias = Some(alias_word.value.clone());
                index += 2;
            }
        } else if !is_clause_keyword(word.keyword) && !is_table_anchor(word.keyword) {
            alias = Some(word.value.clone());
            index += 1;
        }
    }
    let alias = alias.filter(|alias| !alias.eq_ignore_ascii_case(&name));
    Some((name, alias, index))
}

fn dedupe_scope(tables: Vec<ScopedTable>) -> Vec<ScopedTable> {
    let mut seen = HashSet::new();
    tables
        .into_iter()
        .filter(|table| {
            seen.insert((
                table.name.to_lowercase(),
                table.alias.as_deref().map(str::to_lowercase),
            ))
        })
        .collect()
}

/// The substring of `text` that holds one `;`-separated statement: the one the
/// caret is in. Splitting is quote- and comment-aware, so a `;` inside a literal
/// does not cut a statement in half.
fn statement_at(text: &str, offset: usize) -> &str {
    let offset = offset.min(text.len());
    let spans = literal_spans(text);
    let in_code = |index: usize| {
        !spans
            .iter()
            .any(|span| span.start <= index && index < span.end)
    };
    let mut start = 0;
    let mut end = text.len();
    let mut closed = false;
    for (index, ch) in text.char_indices() {
        if ch != ';' || !in_code(index) {
            continue;
        }
        if index < offset {
            start = index + 1;
        } else if !closed {
            end = index;
            closed = true;
        }
    }
    text[start..end].trim()
}

struct LiteralSpan {
    start: usize,
    end: usize,
    closed: bool,
}

fn literal_spans(text: &str) -> Vec<LiteralSpan> {
    let mut spans = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((start, ch)) = chars.next() {
        match ch {
            '\'' | '"' | '`' => {
                let (end, closed) = scan_quoted(&mut chars, ch, text.len());
                spans.push(LiteralSpan { start, end, closed });
            }
            '-' if matches!(chars.peek(), Some(&(_, '-'))) => {
                chars.next();
                let (end, closed) = scan_until_newline(&mut chars, text.len());
                spans.push(LiteralSpan { start, end, closed });
            }
            '/' if matches!(chars.peek(), Some(&(_, '*'))) => {
                chars.next();
                let (end, closed) = scan_block_comment(&mut chars, text.len());
                spans.push(LiteralSpan { start, end, closed });
            }
            _ => {}
        }
    }
    spans
}

fn scan_quoted(
    chars: &mut std::iter::Peekable<std::str::CharIndices>,
    quote: char,
    fallback: usize,
) -> (usize, bool) {
    while let Some((index, ch)) = chars.next() {
        if ch == quote {
            if matches!(chars.peek(), Some(&(_, next)) if next == quote) {
                chars.next();
                continue;
            }
            return (index + ch.len_utf8(), true);
        }
    }
    (fallback, false)
}

fn scan_until_newline(
    chars: &mut std::iter::Peekable<std::str::CharIndices>,
    fallback: usize,
) -> (usize, bool) {
    for (index, ch) in chars.by_ref() {
        if ch == '\n' {
            return (index, true);
        }
    }
    (fallback, false)
}

fn scan_block_comment(
    chars: &mut std::iter::Peekable<std::str::CharIndices>,
    fallback: usize,
) -> (usize, bool) {
    let mut previous_star = false;
    for (index, ch) in chars.by_ref() {
        if previous_star && ch == '/' {
            return (index + ch.len_utf8(), true);
        }
        previous_star = ch == '*';
    }
    (fallback, false)
}

fn typed_word(prefix: &str) -> String {
    let mut word: Vec<char> = prefix
        .chars()
        .rev()
        .take_while(|ch| is_word_char(*ch))
        .collect();
    word.reverse();
    word.into_iter().collect::<String>().to_lowercase()
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || ch == '$'
}

fn floor_char_boundary(text: &str, mut offset: usize) -> usize {
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lsp::state::{CachedColumn, ConnectionKey};

    fn column(name: &str, data_type: &str) -> CachedColumn {
        CachedColumn {
            name: name.to_string(),
            data_type: data_type.to_string(),
        }
    }

    fn object(name: &str, kind: SchemaObjectKind, columns: Vec<CachedColumn>) -> CachedObject {
        CachedObject {
            name: name.to_string(),
            kind,
            columns,
        }
    }

    fn cache() -> SchemaCache {
        SchemaCache {
            key: ConnectionKey {
                id: "c1".to_string(),
                catalog: "main".to_string(),
                schema: String::new(),
            },
            version: 1,
            objects: vec![
                object(
                    "users",
                    SchemaObjectKind::Table,
                    vec![column("id", "INTEGER"), column("email", "TEXT")],
                ),
                object(
                    "orders",
                    SchemaObjectKind::Table,
                    vec![
                        column("id", "INTEGER"),
                        column("user_id", "INTEGER"),
                        column("total", "REAL"),
                    ],
                ),
                object(
                    "active_users",
                    SchemaObjectKind::View,
                    vec![column("id", "INTEGER")],
                ),
            ],
        }
    }

    fn snapshot(cache: Option<SchemaCache>) -> SchemaSnapshot {
        SchemaSnapshot {
            cache,
            loading: false,
            engine: Some(EngineKind::Sqlite),
        }
    }

    fn labels(items: &[CompletionItem]) -> Vec<String> {
        items.iter().map(|item| item.label.clone()).collect()
    }

    fn detail(items: &[CompletionItem], label: &str) -> Option<String> {
        items
            .iter()
            .find(|item| item.label == label)
            .and_then(|item| item.detail.clone())
    }

    fn sqlite() -> Box<dyn Dialect> {
        dialect_for(EngineKind::Sqlite)
    }

    #[test]
    fn an_offset_counts_utf16_units_and_clamps_to_the_line() {
        let text = "select 1\r\nselect 'á😀'";
        assert_eq!(offset_at(text, 0, 6), 6);
        assert_eq!(offset_at(text, 1, 0), 10);
        assert_eq!(offset_at(text, 1, 7), 17);
        assert_eq!(offset_at(text, 1, 9), 20, "á is one UTF-16 unit");
        assert_eq!(offset_at(text, 1, 11), 24, "the emoji is two UTF-16 units");
        assert_eq!(offset_at(text, 1, 99), text.len());
        assert_eq!(offset_at(text, 9, 0), text.len());
    }

    #[test]
    fn an_open_literal_or_comment_has_no_completion_inside_it() {
        assert!(inside_literal("select 'abc", 11));
        assert!(inside_literal("select /* abc", 13));
        assert!(!inside_literal("select 'abc' ", 14));
        assert!(!inside_literal("select /* abc */ ", 17));
        assert!(!inside_literal("select 'ab''cd' ", 16));
    }

    #[test]
    fn what_is_requested_follows_the_word_before_the_caret() {
        let dialect = sqlite();
        assert_eq!(
            requested("select * from ", dialect.as_ref()),
            Requested::Tables
        );
        assert_eq!(
            requested("select * from us", dialect.as_ref()),
            Requested::Tables
        );
        assert_eq!(
            requested("insert into ", dialect.as_ref()),
            Requested::Tables
        );
        assert_eq!(requested("update ", dialect.as_ref()), Requested::Tables);
        assert_eq!(
            requested("select ", dialect.as_ref()),
            Requested::Columns { qualifier: None }
        );
        assert_eq!(
            requested("select * from users u where ", dialect.as_ref()),
            Requested::Columns { qualifier: None }
        );
        assert_eq!(
            requested("select u.", dialect.as_ref()),
            Requested::Columns {
                qualifier: Some("u".to_string())
            }
        );
        assert_eq!(
            requested("select .", dialect.as_ref()),
            Requested::Columns { qualifier: None }
        );
        assert_eq!(
            requested("select * from users, ", dialect.as_ref()),
            Requested::Tables
        );
        assert_eq!(
            requested("select id, ", dialect.as_ref()),
            Requested::Columns { qualifier: None }
        );
    }

    #[test]
    fn a_parsable_statement_yields_its_tables_and_aliases() {
        let dialect = sqlite();
        let text = "select u.email from users u join orders o on u.id = o.user_id";
        let scope = tables_in_scope(text, 20, dialect.as_ref());
        assert_eq!(
            scope,
            vec![
                ScopedTable {
                    name: "users".to_string(),
                    alias: Some("u".to_string())
                },
                ScopedTable {
                    name: "orders".to_string(),
                    alias: Some("o".to_string())
                },
            ]
        );
    }

    #[test]
    fn an_incomplete_statement_falls_back_to_the_token_scan() {
        let dialect = sqlite();
        let text = "select * from users u where u.";
        let scope = tables_in_scope(text, text.len(), dialect.as_ref());
        assert_eq!(
            scope,
            vec![ScopedTable {
                name: "users".to_string(),
                alias: Some("u".to_string())
            }]
        );

        let text = "select * from users, orders where ";
        let scope = tables_in_scope(text, text.len(), dialect.as_ref());
        assert_eq!(
            scope
                .iter()
                .map(|table| table.name.as_str())
                .collect::<Vec<_>>(),
            vec!["users", "orders"]
        );

        let text = "insert into orders (id, total) values ";
        let scope = tables_in_scope(text, text.len(), dialect.as_ref());
        assert_eq!(
            scope
                .iter()
                .map(|table| table.name.as_str())
                .collect::<Vec<_>>(),
            vec!["orders"]
        );
    }

    #[test]
    fn only_the_statement_under_the_caret_sets_the_scope() {
        let dialect = sqlite();
        let text = "select * from users; select * from orders where ";
        let scope = tables_in_scope(text, text.len(), dialect.as_ref());
        assert_eq!(
            scope
                .iter()
                .map(|table| table.name.as_str())
                .collect::<Vec<_>>(),
            vec!["orders"]
        );
    }

    #[test]
    fn a_table_reference_lists_tables_and_views_with_their_kind() {
        let text = "select * from ";
        let outcome = completions(text, text.len(), &snapshot(Some(cache())));
        let labels = labels(&outcome.items);
        assert!(labels.contains(&"users".to_string()));
        assert!(labels.contains(&"orders".to_string()));
        assert!(labels.contains(&"active_users".to_string()));
        assert!(labels.contains(&"select".to_string()));
        assert_eq!(detail(&outcome.items, "users").as_deref(), Some("table"));
        assert_eq!(
            detail(&outcome.items, "active_users").as_deref(),
            Some("view")
        );
        assert!(!outcome.truncated);
    }

    #[test]
    fn a_table_reference_is_filtered_by_what_is_already_typed() {
        let text = "select * from us";
        let outcome = completions(text, text.len(), &snapshot(Some(cache())));
        let labels = labels(&outcome.items);
        assert!(labels.contains(&"users".to_string()));
        assert!(!labels.contains(&"orders".to_string()));
        assert!(!labels.contains(&"active_users".to_string()));
    }

    #[test]
    fn a_column_expression_lists_the_columns_of_the_tables_in_scope() {
        let text = "select id, email from users where ";
        let outcome = completions(text, text.len(), &snapshot(Some(cache())));
        let labels = labels(&outcome.items);
        assert!(labels.contains(&"email".to_string()));
        assert!(!labels.contains(&"total".to_string()));
        assert_eq!(
            detail(&outcome.items, "email").as_deref(),
            Some("users.email · TEXT")
        );
        assert!(labels.contains(&"where".to_string()));
    }

    #[test]
    fn a_qualifier_narrows_to_that_relation_and_drops_the_keywords() {
        let text = "select u. from users u";
        let outcome = completions(text, 9, &snapshot(Some(cache())));
        let labels = labels(&outcome.items);
        assert_eq!(labels, vec!["id".to_string(), "email".to_string()]);
        assert_eq!(
            detail(&outcome.items, "id").as_deref(),
            Some("u.id · INTEGER")
        );
        assert!(!labels.contains(&"select".to_string()));
    }

    #[test]
    fn aliases_are_offered_beside_the_columns_they_stand_for() {
        let text = "select * from users u, orders o where ";
        let outcome = completions(text, text.len(), &snapshot(Some(cache())));
        let labels = labels(&outcome.items);
        assert!(labels.contains(&"u".to_string()));
        assert!(labels.contains(&"o".to_string()));
        assert_eq!(detail(&outcome.items, "u").as_deref(), Some("users"));
    }

    #[test]
    fn one_missing_column_is_offered_once_however_many_tables_have_it() {
        let text = "select  from users, orders where ";
        let outcome = completions(text, text.len(), &snapshot(Some(cache())));
        let ids = labels(&outcome.items)
            .into_iter()
            .filter(|label| label == "id")
            .count();
        assert_eq!(ids, 1);
    }

    #[test]
    fn without_a_schema_only_keywords_are_offered() {
        let text = "select * from ";
        let outcome = completions(text, text.len(), &snapshot(None));
        let labels = labels(&outcome.items);
        assert!(labels.contains(&"select".to_string()));
        assert!(!labels.contains(&"users".to_string()));
    }

    #[test]
    fn a_literal_offers_nothing() {
        let text = "select * from '";
        let outcome = completions(text, text.len(), &snapshot(Some(cache())));
        assert!(outcome.items.is_empty());
    }

    #[test]
    fn the_list_is_capped_and_says_so() {
        let many: Vec<CachedColumn> = (0..(MAX_COMPLETION_ITEMS + 20))
            .map(|index| column(&format!("column_{index:03}"), "TEXT"))
            .collect();
        let big = SchemaCache {
            key: cache().key,
            version: 1,
            objects: vec![object("wide", SchemaObjectKind::Table, many)],
        };
        let text = "select * from wide where ";
        let outcome = completions(text, text.len(), &snapshot(Some(big)));
        assert_eq!(outcome.items.len(), MAX_COMPLETION_ITEMS);
        assert!(outcome.truncated);
    }
}
