//! Kestrel's own Python completion source — KES-51 (`docs/adr-014-lsp-client.md`).
//!
//! Pure logic, no state and no process: a script run by Kestrel (KES-12/KES-18)
//! starts with the `kestrel` helper module and a `db` global the launcher
//! injects, and no external language server knows either of them. What is
//! offered here is what that runtime really provides:
//!
//! - `kestrel.` lists the helper's public names, `__all__` of
//!   `src-tauri/src/python/kestrel.py`, with the signatures of that file;
//! - `db.` lists the methods of the object the *active* connection produces:
//!   `query`, `execute` and `close`, or `query` and `close` on Redis, whose
//!   `query` takes the command text instead of SQL plus parameters;
//! - a line with no dot at all lists the module and the global;
//! - a dot on anything else answers nothing — that object is not ours to
//!   describe, and the external server or the keyword floor takes over.
//!
//! The word after the dot filters the list by label, case-insensitively; an
//! empty prefix does not filter. No item carries `textEdit` or `insert_text`:
//! the frontend maps the position and replaces the prefix already typed, and it
//! is also where the merge with the external server happens (equal label → the
//! server wins). Nothing is offered inside strings or comments — the source
//! only looks at the text before the caret and does not parse Python.
//!
//! A test contrasts every offered signature against `python/kestrel.py` itself,
//! so the day the helper grows a function or renames a parameter this module
//! fails its test instead of quietly lying.

use lsp_types::{CompletionItem, CompletionItemKind};

use crate::config::EngineKind;

/// One name offered for completion, with the signature the helper documents.
struct Signature {
    label: &'static str,
    detail: &'static str,
    kind: CompletionItemKind,
}

const MODULE_FUNCTIONS: [Signature; 7] = [
    Signature {
        label: "config_path",
        detail: "config_path()",
        kind: CompletionItemKind::FUNCTION,
    },
    Signature {
        label: "connections",
        detail: "connections()",
        kind: CompletionItemKind::FUNCTION,
    },
    Signature {
        label: "find_connection",
        detail: "find_connection(name_or_id)",
        kind: CompletionItemKind::FUNCTION,
    },
    Signature {
        label: "connect",
        detail: "connect(conn)",
        kind: CompletionItemKind::FUNCTION,
    },
    Signature {
        label: "sqlite",
        detail: "sqlite(path)",
        kind: CompletionItemKind::FUNCTION,
    },
    Signature {
        label: "mysql",
        detail: "mysql(host, port, user, password, database)",
        kind: CompletionItemKind::FUNCTION,
    },
    Signature {
        label: "redis",
        detail: "redis(host, port, password, db)",
        kind: CompletionItemKind::FUNCTION,
    },
];

const SQL_CONNECTION_METHODS: [Signature; 3] = [
    Signature {
        label: "query",
        detail: "query(sql, params=None)",
        kind: CompletionItemKind::FUNCTION,
    },
    Signature {
        label: "execute",
        detail: "execute(sql, params=None)",
        kind: CompletionItemKind::FUNCTION,
    },
    Signature {
        label: "close",
        detail: "close()",
        kind: CompletionItemKind::FUNCTION,
    },
];

const REDIS_CONNECTION_METHODS: [Signature; 2] = [
    Signature {
        label: "query",
        detail: "query(command)",
        kind: CompletionItemKind::FUNCTION,
    },
    Signature {
        label: "close",
        detail: "close()",
        kind: CompletionItemKind::FUNCTION,
    },
];

const RUNTIME_GLOBALS: [Signature; 2] = [
    Signature {
        label: "kestrel",
        detail: "kestrel module",
        kind: CompletionItemKind::MODULE,
    },
    Signature {
        label: "db",
        detail: "active connection",
        kind: CompletionItemKind::VARIABLE,
    },
];

const MODULE_NAME: &str = "kestrel";
const RUNTIME_GLOBAL: &str = "db";

/// The methods the object of the active connection really has: Redis answers
/// commands, not SQL plus parameters, so it has no `execute`.
fn connection_methods(engine: Option<EngineKind>) -> &'static [Signature] {
    if engine == Some(EngineKind::Redis) {
        &REDIS_CONNECTION_METHODS
    } else {
        &SQL_CONNECTION_METHODS
    }
}

/// The items for the line being typed, from its start up to the caret.
///
/// `engine` is the active connection's engine, `None` when there is none: it
/// only decides which methods `db` offers, because a Redis connection object
/// has no `execute`. The prefix after the dot filters by label.
pub fn completions(line_prefix: &str, engine: Option<EngineKind>) -> Vec<CompletionItem> {
    let Some((qualifier, prefix)) = member_access(line_prefix) else {
        return offer(&RUNTIME_GLOBALS, "");
    };
    let signatures = match qualifier.to_ascii_lowercase().as_str() {
        MODULE_NAME => &MODULE_FUNCTIONS,
        RUNTIME_GLOBAL => connection_methods(engine),
        _ => return Vec::new(),
    };
    offer(signatures, prefix)
}

/// The qualifier and the prefix typed after the dot, or `None` when the line
/// carries no dot at all.
fn member_access(line_prefix: &str) -> Option<(&str, &str)> {
    let dot = line_prefix.rfind('.')?;
    let qualifier = trailing_identifier(&line_prefix[..dot]);
    Some((qualifier, &line_prefix[dot + 1..]))
}

/// The identifier the given text ends with, empty when it ends in none.
fn trailing_identifier(text: &str) -> &str {
    text.rsplit(|c: char| !(c.is_alphanumeric() || c == '_'))
        .next()
        .unwrap_or("")
}

fn offer(signatures: &[Signature], prefix: &str) -> Vec<CompletionItem> {
    signatures
        .iter()
        .filter(|signature| starts_with_label(signature.label, prefix))
        .map(|signature| {
            let mut item = CompletionItem::new_simple(
                signature.label.to_string(),
                signature.detail.to_string(),
            );
            item.kind = Some(signature.kind);
            item
        })
        .collect()
}

fn starts_with_label(label: &str, prefix: &str) -> bool {
    label
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KESTREL_HELPER: &str = include_str!("../python/kestrel.py");

    fn labels(items: &[CompletionItem]) -> Vec<String> {
        let mut labels: Vec<String> = items.iter().map(|item| item.label.clone()).collect();
        labels.sort();
        labels
    }

    fn offered_parameters(detail: &str) -> Vec<String> {
        let open = detail.find('(').expect("every offer carries a signature");
        let close = detail.rfind(')').expect("every signature closes");
        parameter_names(&detail[open + 1..close])
    }

    fn parameter_names(list: &str) -> Vec<String> {
        top_level_parts(list)
            .into_iter()
            .map(|part| {
                let head = part.split([':', '=']).next().unwrap_or("").trim();
                head.trim_start_matches('*').trim().to_string()
            })
            .filter(|name| !name.is_empty() && name != "self")
            .collect()
    }

    fn top_level_parts(list: &str) -> Vec<&str> {
        let mut parts = Vec::new();
        let mut depth = 0usize;
        let mut start = 0usize;
        for (index, character) in list.char_indices() {
            match character {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth = depth.saturating_sub(1),
                ',' if depth == 0 => {
                    parts.push(&list[start..index]);
                    start = index + 1;
                }
                _ => {}
            }
        }
        parts.push(&list[start..]);
        parts.retain(|part| !part.trim().is_empty());
        parts
    }

    /// Every `def <name>(...)` of the helper, as parameter names without `self`.
    fn helper_signatures(name: &str) -> Vec<Vec<String>> {
        let marker = format!("def {name}(");
        let mut signatures = Vec::new();
        let mut offset = 0;
        while let Some(index) = KESTREL_HELPER[offset..].find(&marker) {
            let open = offset + index + marker.len() - 1;
            signatures.push(parameter_names(call_arguments(&KESTREL_HELPER[open..])));
            offset = open + 1;
        }
        signatures
    }

    /// The text between the first `(` and the `)` that closes it, parentheses
    /// inside annotations included.
    fn call_arguments(call: &str) -> &str {
        let mut depth = 0usize;
        for (index, character) in call.char_indices() {
            match character {
                '(' => depth += 1,
                ')' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return &call[1..index];
                    }
                }
                _ => {}
            }
        }
        &call[1..]
    }

    fn helper_exports() -> Vec<String> {
        let marker = "__all__ = [";
        let start = KESTREL_HELPER.find(marker).expect("__all__ in the helper") + marker.len();
        let rest = &KESTREL_HELPER[start..];
        let end = rest.find(']').expect("__all__ closes");
        let mut exports: Vec<String> = rest[..end]
            .lines()
            .flat_map(|line| line.split(','))
            .map(|entry| entry.trim().trim_matches('"').to_string())
            .filter(|entry| !entry.is_empty())
            .collect();
        exports.sort();
        exports
    }

    fn offered_for_module() -> Vec<CompletionItem> {
        completions("kestrel.", None)
    }

    fn offered_connection_items() -> Vec<CompletionItem> {
        [
            None,
            Some(EngineKind::Sqlite),
            Some(EngineKind::MySql),
            Some(EngineKind::MariaDb),
            Some(EngineKind::Redis),
        ]
        .into_iter()
        .flat_map(|engine| completions("db.", engine))
        .collect()
    }

    #[test]
    fn the_module_offers_exactly_the_helpers_public_names() {
        assert_eq!(labels(&offered_for_module()), helper_exports());
    }

    #[test]
    fn every_offered_signature_matches_a_def_of_the_helper() {
        let items: Vec<CompletionItem> = offered_for_module()
            .into_iter()
            .chain(offered_connection_items())
            .collect();
        assert!(!items.is_empty());
        for item in &items {
            let detail = item.detail.as_deref().expect("every offer has a detail");
            let offered = offered_parameters(detail);
            let signatures = helper_signatures(&item.label);
            assert!(
                !signatures.is_empty(),
                "{} is not a def of python/kestrel.py",
                item.label
            );
            assert!(
                signatures.contains(&offered),
                "{} does not match any def of {} in python/kestrel.py: {signatures:?}",
                detail,
                item.label
            );
        }
    }

    #[test]
    fn redis_connections_offer_query_and_close_only() {
        let items = completions("db.", Some(EngineKind::Redis));
        assert_eq!(labels(&items), vec!["close", "query"]);
        assert!(
            items
                .iter()
                .all(|item| item.kind == Some(CompletionItemKind::FUNCTION))
        );
    }

    #[test]
    fn sql_connections_offer_execute() {
        for engine in [
            None,
            Some(EngineKind::Sqlite),
            Some(EngineKind::MySql),
            Some(EngineKind::MariaDb),
        ] {
            let items = completions("db.", engine);
            assert_eq!(labels(&items), vec!["close", "execute", "query"]);
        }
    }

    #[test]
    fn an_unknown_qualifier_offers_nothing() {
        for line in ["algo.", "algo.co", "connection.", "row[0]."] {
            assert!(completions(line, None).is_empty(), "line: {line:?}");
        }
    }

    #[test]
    fn a_line_without_a_dot_offers_the_module_and_the_global() {
        for line in ["", "im", "db = ", "print("] {
            assert_eq!(labels(&completions(line, None)), vec!["db", "kestrel"]);
        }
        let items = completions("", None);
        assert_eq!(items[0].kind, Some(CompletionItemKind::MODULE));
        assert_eq!(items[1].kind, Some(CompletionItemKind::VARIABLE));
    }

    #[test]
    fn the_typed_prefix_filters_by_label_ignoring_case() {
        assert_eq!(labels(&completions("db.qu", None)), vec!["query"]);
        assert_eq!(
            labels(&completions("kestrel.co", None)),
            vec!["config_path", "connect", "connections"]
        );
        assert_eq!(
            labels(&completions("kestrel.conf", None)),
            vec!["config_path"]
        );
        assert_eq!(labels(&completions("KESTREL.", None)), helper_exports());
        assert_eq!(labels(&completions("DB.C", None)), vec!["close"]);
        assert!(completions("db.execute_many", None).is_empty());
    }

    #[test]
    fn every_offer_has_a_detail_and_a_unique_label() {
        for line in ["", "kestrel.", "kestrel.", "db.", "db.qu"] {
            let items = completions(line, Some(EngineKind::Redis));
            let labels = labels(&items);
            let unique: std::collections::HashSet<&String> = labels.iter().collect();
            assert_eq!(unique.len(), labels.len(), "line: {line:?}");
            for item in &items {
                assert!(!item.detail.as_deref().unwrap_or("").is_empty());
                assert!(item.insert_text.is_none());
                assert!(item.text_edit.is_none());
            }
        }
    }

    #[test]
    fn the_last_line_alone_decides_the_suggestion() {
        let script = "import kestrel\n\ndb = kestrel.sqlite(\"/tmp/ventas.db\")\n\
                      row = db.query(\"SELECT 1\")\nprint(kestrel.conn";
        let last_line = script.lines().next_back().expect("the script has lines");
        assert_eq!(last_line, "print(kestrel.conn");
        assert_eq!(
            labels(&completions(last_line, None)),
            labels(&completions("print(kestrel.conn", None))
        );
        assert_eq!(
            labels(&completions(last_line, None)),
            vec!["connect", "connections"]
        );
    }

    #[test]
    fn a_connection_completion_does_not_depend_on_the_rest_of_the_line() {
        let line = "        resultado = db.exe";
        assert_eq!(
            labels(&completions(line, None)),
            labels(&completions("db.exe", None))
        );
        assert_eq!(labels(&completions(line, None)), vec!["execute"]);
    }
}
