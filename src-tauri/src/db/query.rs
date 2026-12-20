//! Running a saved query: script splitting, multi-set results and the command.
//!
//! The editor sends a whole script and, when the user pressed Ctrl/Cmd+Enter, the
//! line the caret is on. Splitting happens here rather than in the editor so the
//! one place that decides where a statement ends is the one place both the Run
//! button and the shortcut go through.
//!
//! Splitting is lexical, not a parser: it knows quotes and comments, because a
//! `;` inside either is not a statement end, and it does not know grammar. A
//! stored-procedure body written with `BEGIN … END` therefore splits on the
//! semicolons inside it; run such a body as one statement, or teach the splitter
//! the dialect's delimiters. `split_script` never fails — an unterminated quote
//! or comment runs to the end of the text and the engine reports the error, which
//! is the message the user needs, not one about our scanner.

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::config::{ConnectionEntry, friendly_error};
use crate::db::connect as db_connect;
use crate::db::connector::{Connector, ConnectorError, QueryWindow, TableCell};
use crate::history::HistoryStore;

/// Rows one statement may hand to the UI in a single answer.
///
/// Every read statement runs windowed at this size: `run_query` delivers the
/// first block and `run_query_page` the blocks after it, so no statement can
/// push an unbounded result set across the IPC bridge.
pub const QUERY_PAGE_SIZE: u64 = 1_000;

/// A statement carved out of a script, with the place it started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryStatement {
    /// The statement itself, trimmed of surrounding whitespace.
    pub text: String,
    /// 1-based line where the statement starts.
    pub line: usize,
    /// 1-based column where the statement starts.
    pub column: usize,
}

/// One result set of a run, in the order the engine produced it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuerySet {
    /// Column names; empty for DML/DDL.
    pub columns: Vec<String>,
    pub rows: Vec<Vec<TableCell>>,
    pub affected_rows: u64,
    /// 1-based line of the statement that produced this set.
    pub line: usize,
    /// 1-based column of the statement that produced this set.
    pub column: usize,
    /// 0-based index of the first row of `rows` in the statement's own result.
    pub offset: u64,
    /// Whether the engine holds another row past this window.
    pub has_more: bool,
}

/// The statement that failed, and what the engine said about it.
///
/// The engine reports a message and no position, so `line`/`column` are where the
/// statement *starts* — enough to point at the right block of a script, and named
/// for what they are rather than presented as the offending character.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryFailure {
    pub message: String,
    pub line: usize,
    pub column: usize,
    /// 0-based index of the statement inside the run.
    pub statement_index: usize,
}

/// What one run produced: the sets that worked, and the first one that did not.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryRun {
    pub sets: Vec<QuerySet>,
    /// A run stops at the first failing statement, the way a shell script does.
    pub failure: Option<QueryFailure>,
}

/// Which lexical rules split a script.
///
/// The variant is what the engine calls itself: a Redis command list has no
/// semicolons and one command per line, and splitting it on `;` would corrupt
/// every value that contains one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptDialect {
    Sqlite,
    MySql,
    Redis,
}

impl ScriptDialect {
    /// Map an engine id onto its lexical rules. Unknown ids fall back to SQLite's,
    /// which are the strictest: no backslash escapes, `#` is not a comment.
    pub fn from_engine(engine: &str) -> ScriptDialect {
        match engine {
            "mysql" | "mariadb" => ScriptDialect::MySql,
            "redis" => ScriptDialect::Redis,
            _ => ScriptDialect::Sqlite,
        }
    }
}

/// Split a script into the statements an engine can run one at a time.
///
/// Statements separated by nothing but whitespace or comments are dropped: a
/// trailing `;` does not invent an empty statement, and neither does the comment
/// block a script ends with.
pub fn split_script(dialect: ScriptDialect, sql: &str) -> Vec<QueryStatement> {
    let bytes = sql.as_bytes();
    let mut statements = Vec::new();
    let mut start = 0usize;
    let mut index = 0usize;
    let mut runnable = false;

    while index < bytes.len() {
        if consumes_statement_end(dialect, bytes, index) {
            push_statement(sql, start, index, runnable, &mut statements);
            runnable = false;
            index += 1;
            start = index;
            continue;
        }
        match quoted_or_commented(dialect, bytes, index) {
            Some(end) => {
                // A quoted run is runnable on its own — `'abc'` is a statement in
                // SQLite — while a comment never is.
                runnable |= end > index && !is_comment(dialect, bytes, index);
                index = end;
            }
            None => {
                if !bytes[index].is_ascii_whitespace() {
                    runnable = true;
                }
                index += 1;
            }
        }
    }
    push_statement(sql, start, bytes.len(), runnable, &mut statements);
    statements
}

fn is_comment(dialect: ScriptDialect, bytes: &[u8], index: usize) -> bool {
    match bytes[index] {
        b'-' => true,
        b'/' => true,
        b'#' => matches!(dialect, ScriptDialect::MySql | ScriptDialect::Redis),
        _ => false,
    }
}

/// The statement that owns `line`, or the last one when the line is past them all.
///
/// A caret on the blank line between two statements belongs to the one below it,
/// because that is the statement the user is about to write into.
pub fn statement_on_line(statements: &[QueryStatement], line: usize) -> Option<&QueryStatement> {
    if statements.is_empty() {
        return None;
    }
    // The statement whose own text covers the line owns the caret, which is what
    // makes the shortcut run the statement the caret is sitting inside rather than
    // the one that happens to start next.
    if let Some(owner) = statements.iter().find(|s| owns_line(s, line)) {
        return Some(owner);
    }
    // No statement covers it, so the line is whitespace between statements and the
    // user is writing the next one: pressing the shortcut there means "run what I
    // am about to write". Past the last statement the last one is the best answer,
    // because a trailing blank line still belongs to the script.
    statements
        .iter()
        .find(|statement| statement.line > line)
        .or_else(|| statements.last())
}

/// The statement's text is trimmed of its separators, so its last line is where
/// its own text ends — not where the next statement starts. A blank line between
/// two statements therefore belongs to neither, which is what lets the caller tell
/// "inside the statement" from "about to write the next one" without looking at
/// whether the line happens to be empty.
fn owns_line(statement: &QueryStatement, line: usize) -> bool {
    let last = statement.line + statement.text.lines().count().saturating_sub(1);
    statement.line <= line && line <= last
}

/// Cut `sql[start..end]` into a statement, unless it holds nothing runnable.
fn push_statement(
    sql: &str,
    start: usize,
    end: usize,
    runnable: bool,
    out: &mut Vec<QueryStatement>,
) {
    if !runnable {
        return;
    }
    let raw = &sql[start.min(sql.len())..end.min(sql.len())];
    let offset = start + (raw.len() - raw.trim_start().len());
    let (line, column) = line_column_at(sql, offset);
    out.push(QueryStatement {
        text: raw.trim().to_string(),
        line,
        column,
    });
}

/// True when `index` starts a separator this dialect honours.
fn consumes_statement_end(dialect: ScriptDialect, bytes: &[u8], index: usize) -> bool {
    match dialect {
        ScriptDialect::Redis => bytes[index] == b'\n',
        ScriptDialect::Sqlite | ScriptDialect::MySql => bytes[index] == b';',
    }
}

/// The end of the quoted run or comment starting at `index`, or `None` when the
/// byte starts neither.
///
/// The caller then re-examines the byte after the run, which is what lets a
/// quote-delimited run end with the separator that follows it.
fn quoted_or_commented(dialect: ScriptDialect, bytes: &[u8], index: usize) -> Option<usize> {
    let end = match bytes[index] {
        b'\'' => skip_single_quoted(dialect, bytes, index),
        b'"' => skip_delimited(bytes, index, b'"'),
        b'`' if dialect == ScriptDialect::MySql => skip_delimited(bytes, index, b'`'),
        b'#' if matches!(dialect, ScriptDialect::MySql | ScriptDialect::Redis) => {
            skip_to_line_end(bytes, index)
        }
        b'-' if starts_with(bytes, index, b"--") => skip_to_line_end(bytes, index),
        b'/' if starts_with(bytes, index, b"/*") => skip_block_comment(bytes, index),
        _ => return None,
    };
    Some(end)
}

/// A `'…'` run. SQLite escapes the quote by doubling it; MySQL also accepts a
/// backslash, and treating that backslash as ordinary in MySQL would end the run at
/// the wrong place for every string containing an escaped quote.
fn skip_single_quoted(dialect: ScriptDialect, bytes: &[u8], index: usize) -> usize {
    let backslash = dialect == ScriptDialect::MySql;
    let mut cursor = index + 1;
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'\\' if backslash => cursor += 2,
            b'\'' => {
                if starts_with(bytes, cursor, b"''") {
                    cursor += 2;
                } else {
                    return cursor + 1;
                }
            }
            _ => cursor += 1,
        }
    }
    cursor
}

/// A `"…"` or `` `…` `` run, where the delimiter doubles to escape itself.
fn skip_delimited(bytes: &[u8], index: usize, delimiter: u8) -> usize {
    let mut cursor = index + 1;
    while cursor < bytes.len() {
        if bytes[cursor] == delimiter {
            if starts_with(bytes, cursor, &[delimiter, delimiter]) {
                cursor += 2;
            } else {
                return cursor + 1;
            }
        } else {
            cursor += 1;
        }
    }
    cursor
}

fn skip_to_line_end(bytes: &[u8], index: usize) -> usize {
    let mut cursor = index;
    while cursor < bytes.len() && bytes[cursor] != b'\n' {
        cursor += 1;
    }
    cursor
}

fn skip_block_comment(bytes: &[u8], index: usize) -> usize {
    let mut cursor = index + 2;
    while cursor < bytes.len() {
        if starts_with(bytes, cursor, b"*/") {
            return cursor + 2;
        }
        cursor += 1;
    }
    cursor
}

fn starts_with(bytes: &[u8], index: usize, needle: &[u8]) -> bool {
    bytes.len() >= index + needle.len() && &bytes[index..index + needle.len()] == needle
}

/// 1-based line and column of a byte offset.
fn line_column_at(sql: &str, offset: usize) -> (usize, usize) {
    let mut line = 1;
    let mut line_start = 0;
    for (index, byte) in sql.as_bytes().iter().enumerate().take(offset) {
        if *byte == b'\n' {
            line += 1;
            line_start = index + 1;
        }
    }
    let column = sql
        .get(line_start..offset)
        .map(|text| text.chars().count() + 1)
        .unwrap_or(1);
    (line, column)
}

/// The one function the Tauri command and the tests share: every statement of
/// the script (or the one on `only_line`), each windowed at its first
/// [`QUERY_PAGE_SIZE`] rows.
pub fn run_query_script(
    entry: &ConnectionEntry,
    sql: &str,
    only_line: Option<usize>,
) -> Result<QueryRun, String> {
    run_query_script_window(entry, sql, only_line, 0)
}

/// The block at `offset` of the statement that starts at `line`.
///
/// The statement is re-executed with the driver windowed to
/// [`QUERY_PAGE_SIZE`] rows — never rewritten with `LIMIT`/`OFFSET` — so a
/// query with its own `LIMIT`, a CTE or a stored expression keeps its exact
/// meaning and a DML statement is never handed a clause it rejects. This is
/// navigation inside an answer the user already got: unlike `run_query` it
/// records nothing in history.
pub fn run_query_page_script(
    entry: &ConnectionEntry,
    sql: &str,
    line: usize,
    offset: u64,
) -> Result<QueryRun, String> {
    run_query_script_window(entry, sql, Some(line), offset)
}

fn run_query_script_window(
    entry: &ConnectionEntry,
    sql: &str,
    only_line: Option<usize>,
    offset: u64,
) -> Result<QueryRun, String> {
    let db_config = entry
        .to_db_config()
        .map_err(|err| format!("{}: {err}", entry.engine.as_str()))?;
    let mut connector = db_connect(db_config).map_err(|err| friendly_error(entry, err))?;

    let statements = split_script(ScriptDialect::from_engine(entry.engine.as_str()), sql);
    let selected: Vec<QueryStatement> = match only_line {
        Some(line) => statement_on_line(&statements, line)
            .map(|statement| vec![statement.clone()])
            .unwrap_or_default(),
        None => statements,
    };

    let (results, failure) = execute_statements(connector.as_mut(), &selected, offset);
    let sets = results
        .into_iter()
        .zip(selected.iter())
        .map(|(window, statement)| QuerySet {
            columns: window.result.columns,
            rows: window
                .result
                .rows
                .into_iter()
                .map(|row| row.into_iter().map(TableCell::from).collect())
                .collect(),
            affected_rows: window.result.affected_rows,
            line: statement.line,
            column: statement.column,
            offset,
            has_more: window.has_more,
        })
        .collect();
    let failure = failure.map(|failure| QueryFailure {
        message: friendly_error(entry, failure.error),
        line: failure.line,
        column: failure.column,
        statement_index: failure.index,
    });
    Ok(QueryRun { sets, failure })
}

/// Run a script (or the one statement on a line) and return every set it produced.
///
/// Every answer of this command is recorded in the history store, success or
/// failure — the single funnel both the SQL editor and the Redis CLI run
/// through, so one hook covers them. A history write that fails is logged and
/// never costs the caller its result.
#[tauri::command]
pub async fn run_query(
    history: State<'_, HistoryStore>,
    config: ConnectionEntry,
    sql: String,
    only_line: Option<usize>,
) -> Result<QueryRun, String> {
    let connection_id = config.id.clone();
    let recorded = sql.clone();
    let answer = match tauri::async_runtime::spawn_blocking(move || {
        run_query_script(&config, &sql, only_line)
    })
    .await
    {
        Ok(answer) => answer,
        Err(join_err) => Err(format!("query task failed: {join_err}")),
    };
    let ok = matches!(&answer, Ok(run) if run.failure.is_none());
    if let Err(err) = history.record(&connection_id, &recorded, ok) {
        eprintln!("[kestrel] history not recorded: {err}");
    }
    answer
}

/// Fetch one further block of a statement a previous run already produced.
///
/// The statement named by `line` is re-executed windowed at
/// [`QUERY_PAGE_SIZE`] rows starting at `offset`, and the answer carries the
/// same shape as a run's set, so the frontend can swap it into the result it
/// is showing. Navigation is not a run: nothing here is recorded in history.
#[tauri::command]
pub async fn run_query_page(
    config: ConnectionEntry,
    sql: String,
    line: usize,
    offset: u64,
) -> Result<QueryRun, String> {
    tauri::async_runtime::spawn_blocking(move || run_query_page_script(&config, &sql, line, offset))
        .await
        .map_err(|join_err| format!("query task failed: {join_err}"))?
}

/// A connector running a script statement by statement, stopping at the first error.
///
/// Kept off the trait until an engine needs its own batch semantics: one round
/// trip per statement costs nothing for the handful of statements a person runs
/// from an editor, and it is what makes the failing line exact.
pub(crate) fn execute_statements(
    connector: &mut dyn Connector,
    statements: &[QueryStatement],
    offset: u64,
) -> (Vec<QueryWindow>, Option<StatementFailure>) {
    let mut sets = Vec::new();
    for (index, statement) in statements.iter().enumerate() {
        match connector.execute_window(&statement.text, offset, QUERY_PAGE_SIZE) {
            Ok(window) => sets.push(window),
            Err(error) => {
                return (
                    sets,
                    Some(StatementFailure {
                        error,
                        index,
                        line: statement.line,
                        column: statement.column,
                    }),
                );
            }
        }
    }
    (sets, None)
}

/// A statement that failed, with the place it started and the engine's own message.
#[derive(Debug)]
pub(crate) struct StatementFailure {
    pub error: ConnectorError,
    /// 0-based index of the statement inside the run.
    pub index: usize,
    pub line: usize,
    pub column: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(dialect: ScriptDialect, sql: &str) -> Vec<String> {
        split_script(dialect, sql)
            .into_iter()
            .map(|statement| statement.text)
            .collect()
    }

    fn lines(dialect: ScriptDialect, sql: &str) -> Vec<usize> {
        split_script(dialect, sql)
            .into_iter()
            .map(|statement| statement.line)
            .collect()
    }

    #[test]
    fn a_semicolon_inside_a_string_does_not_end_the_statement() {
        assert_eq!(
            texts(ScriptDialect::Sqlite, "SELECT 'a;b' AS x"),
            vec!["SELECT 'a;b' AS x"]
        );
    }

    #[test]
    fn a_doubled_quote_stays_inside_the_string() {
        assert_eq!(
            texts(ScriptDialect::Sqlite, "SELECT 'it''s; fine'"),
            vec!["SELECT 'it''s; fine'"]
        );
    }

    #[test]
    fn a_backslash_escapes_a_quote_only_in_mysql() {
        let sql = "SELECT 'a\\'; b' AS x; SELECT 2";
        assert_eq!(
            texts(ScriptDialect::MySql, sql),
            vec!["SELECT 'a\\'; b' AS x", "SELECT 2"]
        );
        // SQLite has no backslash escape, so the string ends at the quote the
        // backslash sits in front of, and the `'` in `b'` opens one that runs to
        // the end of the script because nothing closes it.
        assert_eq!(
            texts(ScriptDialect::Sqlite, sql),
            vec!["SELECT 'a\\'", "b' AS x; SELECT 2"]
        );
    }

    #[test]
    fn a_semicolon_inside_a_quoted_identifier_does_not_end_the_statement() {
        assert_eq!(
            texts(ScriptDialect::MySql, "SELECT `a;b` FROM t"),
            vec!["SELECT `a;b` FROM t"]
        );
        assert_eq!(
            texts(ScriptDialect::Sqlite, "SELECT \"a;b\" FROM t"),
            vec!["SELECT \"a;b\" FROM t"]
        );
    }

    #[test]
    fn a_semicolon_inside_a_comment_does_not_end_the_statement() {
        assert_eq!(
            texts(ScriptDialect::Sqlite, "SELECT 1 /* ; */ + 2"),
            vec!["SELECT 1 /* ; */ + 2"]
        );
        assert_eq!(
            texts(ScriptDialect::MySql, "SELECT 1 -- ;\n+ 2"),
            vec!["SELECT 1 -- ;\n+ 2"]
        );
        assert_eq!(
            texts(ScriptDialect::MySql, "SELECT 1 # ;\n+ 2"),
            vec!["SELECT 1 # ;\n+ 2"]
        );
    }

    #[test]
    fn a_trailing_separator_and_empty_gaps_make_no_empty_statements() {
        assert_eq!(texts(ScriptDialect::Sqlite, "SELECT 1;"), vec!["SELECT 1"]);
        assert_eq!(
            texts(ScriptDialect::Sqlite, "SELECT 1;;SELECT 2;"),
            vec!["SELECT 1", "SELECT 2"]
        );
        assert!(split_script(ScriptDialect::Sqlite, "  \n\n ").is_empty());
        assert!(split_script(ScriptDialect::Sqlite, "").is_empty());
    }

    #[test]
    fn a_block_of_only_comments_is_not_a_statement() {
        assert!(split_script(ScriptDialect::Sqlite, "-- just a note\n").is_empty());
        assert!(split_script(ScriptDialect::Sqlite, "/* note */;").is_empty());
        assert_eq!(
            texts(ScriptDialect::Sqlite, "-- lead\nSELECT 1; -- trail"),
            vec!["-- lead\nSELECT 1"]
        );
    }

    #[test]
    fn an_unterminated_quote_runs_to_the_end_and_still_parses() {
        assert_eq!(
            texts(ScriptDialect::Sqlite, "SELECT 'oops; SELECT 2"),
            vec!["SELECT 'oops; SELECT 2"]
        );
        assert_eq!(
            texts(ScriptDialect::Sqlite, "SELECT 1 /* oops"),
            vec!["SELECT 1 /* oops"]
        );
    }

    #[test]
    fn statements_know_the_line_they_start_on() {
        let sql = "SELECT 1;\n\n  SELECT 2;\nSELECT 3";
        assert_eq!(lines(ScriptDialect::Sqlite, sql), vec![1, 3, 4]);
    }

    #[test]
    fn the_column_is_where_the_statement_starts() {
        let sql = "  \n   SELECT 1";
        let statements = split_script(ScriptDialect::Sqlite, sql);
        assert_eq!((statements[0].line, statements[0].column), (2, 4));
    }

    #[test]
    fn the_statement_under_the_caret_is_the_one_that_owns_the_line() {
        let sql = "SELECT 1;\n\nSELECT 2;\nSELECT 3";
        let statements = split_script(ScriptDialect::Sqlite, sql);
        // The blank line belongs to the statement below it.
        assert_eq!(statement_on_line(&statements, 1).unwrap().line, 1);
        assert_eq!(statement_on_line(&statements, 2).unwrap().line, 3);
        assert_eq!(statement_on_line(&statements, 4).unwrap().line, 4);
        // Past the end of the script the last statement is the best answer.
        assert_eq!(statement_on_line(&statements, 99).unwrap().line, 4);
        assert!(statement_on_line(&[], 1).is_none());
    }

    #[test]
    fn a_caret_inside_a_multiline_statement_runs_that_statement_not_the_next_one() {
        let sql = "SELECT\n  id,\n  name\nFROM orders\nWHERE id = 1;\nSELECT 2;";
        let statements = split_script(ScriptDialect::Sqlite, sql);
        assert_eq!(statements.len(), 2);
        assert_eq!(statements[1].line, 6);

        for line in 1..=5 {
            assert_eq!(
                statement_on_line(&statements, line).unwrap().line,
                1,
                "line {line} is inside the first statement, so that is the one to run",
            );
        }
        // The blank line inside the statement is still inside it, which is why the
        // rule asks the text where the statement ends instead of asking whether the
        // line is empty.
        assert_eq!(statement_on_line(&statements, 6).unwrap().line, 6);
    }

    #[test]
    fn a_blank_line_inside_a_statement_is_not_taken_for_the_gap_before_the_next_one() {
        let sql = "SELECT\n\n  id\nFROM orders;";
        let statements = split_script(ScriptDialect::Sqlite, sql);
        assert_eq!(statements.len(), 1);
        assert_eq!(statement_on_line(&statements, 2).unwrap().line, 1);
    }

    #[test]
    fn a_multiline_string_does_not_shift_the_statement_lines() {
        let sql = "SELECT 'line one\nline two';\nSELECT 2";
        assert_eq!(lines(ScriptDialect::Sqlite, sql), vec![1, 3]);
    }

    #[test]
    fn redis_splits_on_lines_and_never_on_a_semicolon() {
        assert_eq!(
            texts(ScriptDialect::Redis, "SET a 1\nSET b 2;\nGET a"),
            vec!["SET a 1", "SET b 2;", "GET a"]
        );
        assert_eq!(texts(ScriptDialect::Redis, "\n\n"), Vec::<String>::new());
        assert_eq!(texts(ScriptDialect::Redis, "# a note\nPING"), vec!["PING"]);
    }

    #[test]
    fn the_dialect_follows_the_engine_name() {
        assert_eq!(ScriptDialect::from_engine("sqlite"), ScriptDialect::Sqlite);
        assert_eq!(ScriptDialect::from_engine("mysql"), ScriptDialect::MySql);
        assert_eq!(ScriptDialect::from_engine("mariadb"), ScriptDialect::MySql);
        assert_eq!(ScriptDialect::from_engine("redis"), ScriptDialect::Redis);
        assert_eq!(
            ScriptDialect::from_engine("postgres"),
            ScriptDialect::Sqlite
        );
    }
}
