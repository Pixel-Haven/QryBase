use crate::lexer::{SqlDialect, SqlTokenKind, tokenize};
use serde::{Deserialize, Serialize};

/// Byte span of a single executable SQL statement inside a multi-statement script.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatementSpan {
    pub byte_start: usize,
    pub byte_end: usize,
    pub text: String,
}

/// Split a SQL script into individual statements, respecting quotes, comments,
/// dollar-quoting, and `BEGIN ... END` compound blocks.
#[must_use]
pub fn split_statements(src: &str, dialect: SqlDialect) -> Vec<StatementSpan> {
    let tokens = tokenize(src, dialect);
    let mut statements = Vec::new();
    let mut stmt_start: Option<usize> = None;
    let mut last_non_ws_end: usize = 0;
    let mut block_depth: usize = 0;
    let mut prev_was_dot = false;

    for tok in &tokens {
        match tok.kind {
            SqlTokenKind::Whitespace | SqlTokenKind::Comment => continue,
            SqlTokenKind::Keyword => {
                let is_stmt_first = stmt_start.is_none();
                if is_stmt_first {
                    stmt_start = Some(tok.byte_start);
                }
                if !prev_was_dot {
                    let upper = tok.slice(src).to_ascii_uppercase();
                    // Standalone `BEGIN;` / `BEGIN TRANSACTION;` starts a SQL transaction (not a compound END block).
                    if (upper == "BEGIN" && !is_stmt_first) || upper == "CASE" {
                        block_depth += 1;
                    } else if upper == "END" {
                        block_depth = block_depth.saturating_sub(1);
                    }
                }
                prev_was_dot = false;
                last_non_ws_end = tok.byte_end;
            }
            SqlTokenKind::Punctuation if tok.slice(src) == ";" && block_depth == 0 => {
                if let Some(start) = stmt_start {
                    let text = src.get(start..last_non_ws_end).unwrap_or("").trim();
                    if !text.is_empty() {
                        statements.push(StatementSpan {
                            byte_start: start,
                            byte_end: tok.byte_end,
                            text: text.to_owned(),
                        });
                    }
                    stmt_start = None;
                }
                prev_was_dot = false;
            }
            _ => {
                if stmt_start.is_none() {
                    stmt_start = Some(tok.byte_start);
                }
                prev_was_dot = tok.kind == SqlTokenKind::Punctuation && tok.slice(src) == ".";
                last_non_ws_end = tok.byte_end;
            }
        }
    }

    if let Some(start) = stmt_start {
        let text = src.get(start..last_non_ws_end).unwrap_or("").trim();
        if !text.is_empty() {
            statements.push(StatementSpan {
                byte_start: start,
                byte_end: last_non_ws_end,
                text: text.to_owned(),
            });
        }
    }

    statements
}

/// Return the statement enclosing `cursor_byte` for `Run Current (⌘↩)`.
#[must_use]
pub fn statement_at_cursor(
    src: &str,
    cursor_byte: usize,
    dialect: SqlDialect,
) -> Option<StatementSpan> {
    let stmts = split_statements(src, dialect);
    if stmts.is_empty() {
        return None;
    }
    if let Some(found) = stmts
        .iter()
        .find(|s| cursor_byte >= s.byte_start && cursor_byte <= s.byte_end)
    {
        return Some(found.clone());
    }
    // If cursor is on trailing whitespace after a statement, pick the nearest preceding one.
    stmts
        .iter()
        .rev()
        .find(|s| s.byte_start <= cursor_byte)
        .or_else(|| stmts.first())
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_multiple_statements_without_breaking_dollar_quotes() {
        let sql = "SELECT 'a;b'; -- comment ;\nSELECT $body$x;y;$body$;\nUPDATE users SET status = 'active' WHERE id = 1;";
        let stmts = split_statements(sql, SqlDialect::Postgres);
        assert_eq!(stmts.len(), 3);
        assert_eq!(stmts[0].text, "SELECT 'a;b'");
        assert_eq!(stmts[1].text, "SELECT $body$x;y;$body$");
        assert!(stmts[2].text.starts_with("UPDATE users"));

        let cur = statement_at_cursor(sql, stmts[1].byte_start + 5, SqlDialect::Postgres).unwrap();
        assert_eq!(cur.text, stmts[1].text);
    }

    #[test]
    fn splits_transaction_begin_commit_while_preserving_trigger_begin_end() {
        let tx_sql = "BEGIN; UPDATE users SET role = 'admin' WHERE id = 1; COMMIT;";
        let tx_stmts = split_statements(tx_sql, SqlDialect::Postgres);
        assert_eq!(tx_stmts.len(), 3);
        assert_eq!(tx_stmts[0].text, "BEGIN");
        assert_eq!(tx_stmts[2].text, "COMMIT");

        let trig_sql = "CREATE TRIGGER t AFTER INSERT ON users BEGIN INSERT INTO audit VALUES (1); END; SELECT 1;";
        let trig_stmts = split_statements(trig_sql, SqlDialect::Sqlite);
        assert_eq!(trig_stmts.len(), 2);
        assert!(trig_stmts[0].text.ends_with("END"));
        assert_eq!(trig_stmts[1].text, "SELECT 1");
    }

    #[test]
    fn dot_qualified_case_and_begin_columns_do_not_swallow_semicolons() {
        let sql = "SELECT t.case, t.begin FROM tickets t; SELECT 2;";
        let stmts = split_statements(sql, SqlDialect::Postgres);
        assert_eq!(stmts.len(), 2);
        assert_eq!(stmts[0].text, "SELECT t.case, t.begin FROM tickets t");
        assert_eq!(stmts[1].text, "SELECT 2");
    }
}
