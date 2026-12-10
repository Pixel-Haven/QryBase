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
/// dollar-quoting, MSSQL `GO` batch separators, and compound `BEGIN ... END` blocks.
#[must_use]
pub fn split_statements(src: &str, dialect: SqlDialect) -> Vec<StatementSpan> {
    if dialect == SqlDialect::Mssql {
        let mut all = Vec::new();
        for (batch_offset, batch_slice) in split_mssql_go_batches(src) {
            for mut stmt in split_statements_single_batch(batch_slice, dialect) {
                stmt.byte_start += batch_offset;
                stmt.byte_end += batch_offset;
                all.push(stmt);
            }
        }
        return all;
    }
    split_statements_single_batch(src, dialect)
}

fn split_mssql_go_batches(src: &str) -> Vec<(usize, &str)> {
    // Tokenize once so `GO` inside string literals, comments, or brackets never splits a batch.
    let tokens = tokenize(src, SqlDialect::Mssql);
    // Find line byte ranges in `src`.
    let mut line_ranges = Vec::new();
    let mut line_start = 0usize;
    for (idx, b) in src.as_bytes().iter().enumerate() {
        if *b == b'\n' {
            line_ranges.push((line_start, idx + 1));
            line_start = idx + 1;
        }
    }
    if line_start < src.len() {
        line_ranges.push((line_start, src.len()));
    }

    let mut batches = Vec::new();
    let mut batch_start = 0usize;
    for (ls, le) in line_ranges {
        let mut line_toks = Vec::new();
        let mut covered_by_multiline = false;
        for tok in &tokens {
            if tok.byte_end <= ls || tok.byte_start >= le {
                continue;
            }
            if matches!(tok.kind, SqlTokenKind::Whitespace | SqlTokenKind::Comment) {
                if tok.byte_start < ls || tok.byte_end > le {
                    covered_by_multiline = true;
                }
                continue;
            }
            if tok.byte_start < ls || tok.byte_end > le {
                covered_by_multiline = true;
                break;
            }
            line_toks.push(tok);
        }
        if covered_by_multiline {
            continue;
        }
        let is_go_line = match line_toks.as_slice() {
            [only] => {
                matches!(only.kind, SqlTokenKind::Identifier | SqlTokenKind::Keyword)
                    && only.slice(src).eq_ignore_ascii_case("GO")
            }
            [first, count] => {
                matches!(first.kind, SqlTokenKind::Identifier | SqlTokenKind::Keyword)
                    && first.slice(src).eq_ignore_ascii_case("GO")
                    && count.kind == SqlTokenKind::NumberLiteral
            }
            _ => false,
        };
        if is_go_line {
            if ls > batch_start
                && let Some(slice) = src.get(batch_start..ls)
            {
                batches.push((batch_start, slice));
            }
            batch_start = le;
        }
    }
    if batch_start < src.len()
        && let Some(slice) = src.get(batch_start..)
    {
        batches.push((batch_start, slice));
    }
    batches
}

fn split_statements_single_batch(src: &str, dialect: SqlDialect) -> Vec<StatementSpan> {
    let tokens = tokenize(src, dialect);
    let non_ws: Vec<_> = tokens
        .iter()
        .filter(|t| !matches!(t.kind, SqlTokenKind::Whitespace | SqlTokenKind::Comment))
        .collect();
    let mut statements = Vec::new();
    let mut stmt_start: Option<usize> = None;
    let mut stmt_allows_compound_begin = false;
    let mut stmt_first_upper = String::new();
    let mut last_non_ws_end: usize = 0;
    let mut block_depth: usize = 0;
    let mut prev_was_dot = false;

    for (idx, tok) in non_ws.iter().enumerate() {
        match tok.kind {
            SqlTokenKind::Keyword | SqlTokenKind::Identifier => {
                let is_stmt_first = stmt_start.is_none();
                let upper = tok.slice(src).to_ascii_uppercase();
                if is_stmt_first {
                    stmt_start = Some(tok.byte_start);
                    stmt_first_upper.clone_from(&upper);
                    stmt_allows_compound_begin = matches!(upper.as_str(), "DO");
                }
                if !prev_was_dot {
                    if stmt_first_upper == "CREATE"
                        && matches!(
                            upper.as_str(),
                            "TRIGGER" | "PROCEDURE" | "FUNCTION" | "EVENT"
                        )
                    {
                        stmt_allows_compound_begin = true;
                    }
                    if tok.kind == SqlTokenKind::Keyword {
                        // Only treat `BEGIN` as a compound `BEGIN ... END` opener inside routine/trigger
                        // DDL headers (`CREATE TRIGGER/PROCEDURE/FUNCTION/EVENT` or `DO`), never in
                        // `SELECT 1 AS begin; DROP TABLE users;`!
                        if (upper == "BEGIN" && !is_stmt_first && stmt_allows_compound_begin)
                            || upper == "CASE"
                        {
                            block_depth += 1;
                        } else if upper == "END" {
                            // In MySQL/PG routines (`END IF;`, `END LOOP;`, `END WHILE;`, `END REPEAT;`),
                            // `END` followed by a control keyword closes a nested control block rather
                            // than the outer `BEGIN ... END`.
                            let next_upper = non_ws
                                .get(idx + 1)
                                .map(|t| t.slice(src).to_ascii_uppercase());
                            let is_control_end = stmt_allows_compound_begin
                                && matches!(
                                    next_upper.as_deref(),
                                    Some("IF" | "LOOP" | "WHILE" | "REPEAT")
                                );
                            if !is_control_end {
                                block_depth = block_depth.saturating_sub(1);
                            }
                        }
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
                    stmt_allows_compound_begin = false;
                    stmt_first_upper.clear();
                }
                prev_was_dot = false;
            }
            _ => {
                if stmt_start.is_none() {
                    stmt_start = Some(tok.byte_start);
                    stmt_allows_compound_begin = false;
                    stmt_first_upper.clear();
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
        .find(|s| cursor_byte >= s.byte_start && cursor_byte < s.byte_end)
    {
        return Some(found.clone());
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
