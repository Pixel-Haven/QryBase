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

    for tok in &tokens {
        match tok.kind {
            SqlTokenKind::Whitespace | SqlTokenKind::Comment => continue,
            SqlTokenKind::Keyword => {
                if stmt_start.is_none() {
                    stmt_start = Some(tok.byte_start);
                }
                let upper = tok.slice(src).to_ascii_uppercase();
                if upper == "BEGIN" || upper == "CASE" {
                    block_depth += 1;
                } else if upper == "END" {
                    block_depth = block_depth.saturating_sub(1);
                }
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
            }
            _ => {
                if stmt_start.is_none() {
                    stmt_start = Some(tok.byte_start);
                }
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
}
