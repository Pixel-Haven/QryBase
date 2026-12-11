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
    // Find line byte ranges in `src` (handling `\r\n`, `\n`, and standalone `\r`).
    let mut line_ranges = Vec::new();
    let bytes = src.as_bytes();
    let mut line_start = 0usize;
    let mut idx = 0usize;
    while idx < bytes.len() {
        if bytes[idx] == b'\r' {
            let end = if idx + 1 < bytes.len() && bytes[idx + 1] == b'\n' {
                idx + 2
            } else {
                idx + 1
            };
            line_ranges.push((line_start, end));
            line_start = end;
            idx = end;
        } else if bytes[idx] == b'\n' {
            line_ranges.push((line_start, idx + 1));
            line_start = idx + 1;
            idx += 1;
        } else {
            idx += 1;
        }
    }
    if line_start < src.len() {
        line_ranges.push((line_start, src.len()));
    }

    let mut batches = Vec::new();
    let mut batch_start = 0usize;
    let mut tok_idx = 0usize;
    for (ls, le) in line_ranges {
        while tok_idx < tokens.len() && tokens[tok_idx].byte_end <= ls {
            tok_idx += 1;
        }
        let mut line_toks = Vec::new();
        let mut covered_by_multiline = false;
        let mut j = tok_idx;
        while j < tokens.len() && tokens[j].byte_start < le {
            let tok = &tokens[j];
            j += 1;
            if tok.kind == SqlTokenKind::Whitespace {
                continue;
            }
            if tok.kind == SqlTokenKind::Comment {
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum BlockKind {
    Begin,
    CaseExpr,
    MysqlCaseStmt,
}

fn is_mysql_single_stmt_starter(upper: &str, prev_upper: &str, next_upper: Option<&str>) -> bool {
    if matches!(
        prev_upper,
        "TRIGGER" | "PROCEDURE" | "FUNCTION" | "EVENT" | "EXISTS" | "FOLLOWS" | "PRECEDES" | "ON"
    ) {
        return false;
    }
    if matches!(upper, "INSERT" | "UPDATE" | "DELETE") && matches!(prev_upper, "BEFORE" | "AFTER") {
        return false;
    }
    if upper == "SET"
        && (matches!(prev_upper, "CHARACTER" | "CHAR" | "RETURNS") || next_upper == Some("("))
    {
        return false;
    }
    matches!(
        upper,
        "SELECT"
            | "UPDATE"
            | "DELETE"
            | "INSERT"
            | "REPLACE"
            | "WITH"
            | "CALL"
            | "SET"
            | "RETURN"
            | "TRUNCATE"
            | "DROP"
            | "ALTER"
            | "GRANT"
            | "REVOKE"
            | "LOAD"
            | "SHOW"
            | "DESCRIBE"
            | "EXPLAIN"
            | "LOCK"
            | "UNLOCK"
            | "START"
            | "COMMIT"
            | "ROLLBACK"
            | "SAVEPOINT"
            | "RELEASE"
            | "PREPARE"
            | "EXECUTE"
            | "DEALLOCATE"
            | "HANDLER"
            | "SIGNAL"
            | "RESIGNAL"
            | "LEAVE"
            | "ITERATE"
            | "OPEN"
            | "FETCH"
            | "CLOSE"
    )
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
    let mut stmt_is_do = false;
    let mut ddl_header_open = false;
    let mut in_definer = false;
    let mut in_mysql_declare = false;
    let mut in_mysql_handler = false;
    let mut paren_depth: usize = 0;
    let mut last_non_ws_end: usize = 0;
    let mut block_stack: Vec<BlockKind> = Vec::new();
    let mut prev_was_dot = false;
    let mut prev_upper = String::new();

    for (idx, tok) in non_ws.iter().enumerate() {
        match tok.kind {
            SqlTokenKind::Keyword | SqlTokenKind::Identifier => {
                let is_stmt_first = stmt_start.is_none();
                let upper = tok.slice(src).to_ascii_uppercase();
                let prev_tok = idx.checked_sub(1).and_then(|p| non_ws.get(p).copied());
                let next_tok = non_ws.get(idx + 1).copied();
                let next_upper = next_tok.map(|t| t.slice(src).to_ascii_uppercase());
                let prev_is_semi = prev_tok
                    .is_some_and(|t| t.kind == SqlTokenKind::Punctuation && t.slice(src) == ";");
                let has_begin = block_stack.contains(&BlockKind::Begin);

                if is_stmt_first {
                    stmt_start = Some(tok.byte_start);
                    stmt_is_do = !matches!(dialect, SqlDialect::Clickhouse | SqlDialect::Mysql)
                        && upper == "DO";
                    stmt_allows_compound_begin = stmt_is_do;
                    ddl_header_open = dialect != SqlDialect::Clickhouse
                        && matches!(upper.as_str(), "CREATE" | "ALTER");
                    in_definer = false;
                    in_mysql_declare = false;
                    in_mysql_handler = false;
                } else if ddl_header_open && !prev_was_dot {
                    // Only inspect the DDL target object keyword immediately following
                    // `CREATE [OR REPLACE|ALTER] [TEMP|TEMPORARY] [DEFINER = user@host|CURRENT_USER()]`
                    // or `ALTER`, stopping as soon as a non-routine target (`TABLE`, `VIEW`, `INDEX`, etc.)
                    // or body token appears.
                    if matches!(
                        upper.as_str(),
                        "TRIGGER" | "PROCEDURE" | "FUNCTION" | "EVENT"
                    ) || (dialect == SqlDialect::Mssql && upper == "PROC")
                    {
                        stmt_allows_compound_begin = true;
                        ddl_header_open = false;
                        in_definer = false;
                    } else if upper == "DEFINER" && prev_upper != "SECURITY" {
                        in_definer = true;
                    } else if in_definer {
                        // Consume `user`, `host` (including hyphenated/IP parts), or `CURRENT_USER()` in `DEFINER = ...`.
                        let next_continues = non_ws.get(idx + 1).is_some_and(|t| {
                            let ns = t.slice(src);
                            ns == "@"
                                || ns.starts_with('@')
                                || matches!(ns, "." | "-" | ":" | "::")
                                || (upper == "CURRENT_USER" && ns == "(")
                        });
                        if !next_continues {
                            in_definer = false;
                        }
                    } else if matches!(
                        upper.as_str(),
                        "OR" | "REPLACE"
                            | "ALTER"
                            | "TEMP"
                            | "TEMPORARY"
                            | "UNIQUE"
                            | "CONSTRAINT"
                            | "AGGREGATE"
                            | "ALGORITHM"
                            | "SQL"
                            | "SECURITY"
                            | "INVOKER"
                            | "DEFINER"
                            | "CURRENT_USER"
                    ) || prev_upper == "ALGORITHM"
                    {
                        // Still inside optional DDL header modifiers before target object keyword.
                    } else {
                        ddl_header_open = false;
                    }
                } else if dialect == SqlDialect::Mysql
                    && stmt_allows_compound_begin
                    && block_stack.is_empty()
                    && !ddl_header_open
                    && paren_depth == 0
                    && !prev_was_dot
                    && is_mysql_single_stmt_starter(&upper, &prev_upper, next_upper.as_deref())
                {
                    // Single-statement MySQL routine/trigger/event body (e.g.
                    // `CREATE PROCEDURE p() UPDATE t begin SET x = 1;`): no compound `BEGIN`
                    // can follow, so unreserved `begin` aliases must not open a block.
                    stmt_allows_compound_begin = false;
                }

                if dialect == SqlDialect::Mysql && has_begin && !prev_was_dot {
                    if in_mysql_handler
                        && (upper == "DO"
                            || is_mysql_single_stmt_starter(
                                &upper,
                                &prev_upper,
                                next_upper.as_deref(),
                            ))
                    {
                        // Single-statement `DECLARE ... HANDLER FOR <cond> UPDATE t begin SET ...;`
                        // entered its body without opening a `BEGIN ... END` block.
                        in_mysql_handler = false;
                    } else if upper == "DECLARE"
                        && (prev_is_semi
                            || matches!(
                                prev_upper.as_str(),
                                "BEGIN" | "THEN" | "ELSE" | "DO" | "REPEAT" | "LOOP"
                            ))
                    {
                        in_mysql_declare = true;
                    } else if in_mysql_declare
                        && upper == "HANDLER"
                        && matches!(prev_upper.as_str(), "CONTINUE" | "EXIT" | "UNDO")
                    {
                        in_mysql_handler = true;
                        in_mysql_declare = false;
                    }
                }

                if !prev_was_dot && tok.kind == SqlTokenKind::Keyword {
                    let prev_is_expr_prefix = prev_tok.is_some_and(|t| {
                        let ps = t.slice(src);
                        (t.kind == SqlTokenKind::Operator && !matches!(ps, ":" | "]" | "}"))
                            || (t.kind == SqlTokenKind::Punctuation && matches!(ps, "," | "("))
                            || matches!(
                                prev_upper.as_str(),
                                "SELECT"
                                    | "DISTINCT"
                                    | "ALL"
                                    | "FROM"
                                    | "JOIN"
                                    | "WHERE"
                                    | "AND"
                                    | "OR"
                                    | "ON"
                                    | "SET"
                                    | "BY"
                                    | "HAVING"
                                    | "VALUES"
                                    | "INTO"
                                    | "RETURN"
                                    | "RETURNING"
                                    | "NOT"
                                    | "BETWEEN"
                                    | "LIKE"
                                    | "ILIKE"
                                    | "RLIKE"
                                    | "REGEXP"
                                    | "DIV"
                                    | "MOD"
                                    | "XOR"
                                    | "IS"
                            )
                    });
                    let next_is_expr_suffix = next_tok.is_some_and(|t| {
                        t.kind == SqlTokenKind::Operator
                            || (t.kind == SqlTokenKind::Punctuation && t.slice(src) == ".")
                            || matches!(
                                next_upper.as_deref(),
                                Some(
                                    "," | ")"
                                        | ";"
                                        | "FROM"
                                        | "WHERE"
                                        | "GROUP"
                                        | "ORDER"
                                        | "HAVING"
                                        | "LIMIT"
                                        | "OFFSET"
                                        | "WINDOW"
                                        | "UNION"
                                        | "INTERSECT"
                                        | "EXCEPT"
                                        | "INTO"
                                        | "RETURNING"
                                        | "AS"
                                        | "JOIN"
                                        | "LEFT"
                                        | "RIGHT"
                                        | "INNER"
                                        | "OUTER"
                                        | "FULL"
                                        | "CROSS"
                                        | "NATURAL"
                                        | "STRAIGHT_JOIN"
                                        | "ON"
                                        | "USING"
                                        | "WHEN"
                                        | "ELSE"
                                        | "THEN"
                                        | "AND"
                                        | "OR"
                                        | "IS"
                                        | "IN"
                                        | "LIKE"
                                        | "ILIKE"
                                        | "BETWEEN"
                                        | "DIV"
                                        | "MOD"
                                        | "XOR"
                                        | "REGEXP"
                                        | "RLIKE"
                                        | "SOUNDS"
                                        | "COLLATE"
                                        | "ASC"
                                        | "DESC"
                                        | "ESCAPE"
                                        | "GLOB"
                                        | "MATCH"
                                        | "ISNULL"
                                        | "NOTNULL"
                                )
                            )
                    });

                    let mysql_stmt_boundary = prev_tok
                        .is_some_and(|t| matches!(t.slice(src), ";" | ":"))
                        || matches!(
                            prev_upper.as_str(),
                            "BEGIN" | "THEN" | "ELSE" | "DO" | "REPEAT" | "LOOP"
                        );
                    let mysql_nested_begin_ok = dialect != SqlDialect::Mysql
                        || !has_begin
                        || in_mysql_handler
                        || mysql_stmt_boundary;

                    if upper == "BEGIN"
                        && !is_stmt_first
                        && stmt_allows_compound_begin
                        && block_stack.last() != Some(&BlockKind::CaseExpr)
                        && !(dialect == SqlDialect::Sqlite && has_begin)
                        && mysql_nested_begin_ok
                        && (prev_upper != "AS" || dialect == SqlDialect::Mssql)
                        && !prev_is_expr_prefix
                        && !next_is_expr_suffix
                        && !matches!(
                            next_upper.as_deref(),
                            Some(
                                "TRAN"
                                    | "TRANSACTION"
                                    | "WORK"
                                    | "DISTRIBUTED"
                                    | "DIALOG"
                                    | "CONVERSATION"
                                    | "IMMEDIATE"
                                    | "DEFERRED"
                                    | "EXCLUSIVE"
                            )
                        )
                        && (dialect != SqlDialect::Postgres
                            || stmt_is_do
                            || next_upper.as_deref() == Some("ATOMIC"))
                    {
                        block_stack.push(BlockKind::Begin);
                        in_mysql_declare = false;
                        in_mysql_handler = false;
                    } else if upper == "CASE"
                        && stmt_allows_compound_begin
                        && prev_upper != "END"
                        && prev_upper != "AS"
                        && !matches!(
                            next_upper.as_deref(),
                            Some(
                                "," | ")"
                                    | ";"
                                    | "FROM"
                                    | "WHERE"
                                    | "GROUP"
                                    | "ORDER"
                                    | "HAVING"
                                    | "LIMIT"
                                    | "AS"
                            )
                        )
                    {
                        let is_mysql_case_stmt = dialect == SqlDialect::Mysql
                            && paren_depth == 0
                            && block_stack.last() != Some(&BlockKind::CaseExpr)
                            && !prev_is_expr_prefix
                            && (block_stack.is_empty() || in_mysql_handler || mysql_stmt_boundary);
                        if is_mysql_case_stmt {
                            block_stack.push(BlockKind::MysqlCaseStmt);
                            in_mysql_declare = false;
                            in_mysql_handler = false;
                        } else {
                            block_stack.push(BlockKind::CaseExpr);
                        }
                    } else if upper == "END" && prev_upper != "AS" {
                        // In MySQL routines (`END IF;`, `END LOOP;`, `END WHILE;`, `END REPEAT;`)
                        // and T-SQL (`END CONVERSATION @h;`), `END` followed by a control keyword
                        // does not close the outer `BEGIN ... END` block, while scalar `CASE ... END`
                        // aliases like `END loop` / `END conversation` still close `CaseExpr`.
                        let is_control_end = stmt_allows_compound_begin
                            && ((dialect == SqlDialect::Mysql
                                && prev_is_semi
                                && matches!(
                                    next_upper.as_deref(),
                                    Some("IF" | "LOOP" | "WHILE" | "REPEAT")
                                ))
                                || (dialect == SqlDialect::Mssql
                                    && block_stack.last() != Some(&BlockKind::CaseExpr)
                                    && next_upper.as_deref() == Some("CONVERSATION")));
                        if !is_control_end {
                            match block_stack.last().copied() {
                                Some(BlockKind::MysqlCaseStmt) => {
                                    if prev_is_semi && next_upper.as_deref() == Some("CASE") {
                                        block_stack.pop();
                                    }
                                }
                                Some(BlockKind::CaseExpr) => {
                                    // Ignore unreserved column/expression operand `end` inside `CASE`
                                    // (e.g. `CASE WHEN id = 1 THEN end ELSE 0 END`, `CASE end WHEN ...`).
                                    let prev_is_case_operand = prev_is_expr_prefix
                                        || matches!(
                                            prev_upper.as_str(),
                                            "CASE" | "WHEN" | "THEN" | "ELSE"
                                        );
                                    if !prev_is_case_operand {
                                        block_stack.pop();
                                    }
                                }
                                Some(BlockKind::Begin) => {
                                    // In SQLite, MySQL, and PostgreSQL, statements inside a compound
                                    // `BEGIN ... END` block must be terminated by `;` (or empty
                                    // `BEGIN END` / `BEGIN ATOMIC END`), preventing bare aliases like
                                    // `SELECT 1 end;` from prematurely closing `Begin`.
                                    // In T-SQL (MSSQL), semicolons are optional and `END` is reserved.
                                    let prev_allows_block_end = if dialect == SqlDialect::Mssql {
                                        !prev_is_expr_prefix
                                    } else {
                                        prev_is_semi
                                            || matches!(prev_upper.as_str(), "BEGIN" | "ATOMIC")
                                    };
                                    let next_forbids_block_end = next_tok.is_some_and(|t| {
                                        t.kind == SqlTokenKind::Operator
                                            || matches!(
                                                next_upper.as_deref(),
                                                Some(
                                                    "," | ")"
                                                        | "FROM"
                                                        | "WHERE"
                                                        | "GROUP"
                                                        | "ORDER"
                                                        | "HAVING"
                                                        | "LIMIT"
                                                        | "UNION"
                                                        | "INTERSECT"
                                                        | "EXCEPT"
                                                        | "INTO"
                                                        | "AS"
                                                        | "CASE"
                                                )
                                            )
                                    });
                                    if prev_allows_block_end && !next_forbids_block_end {
                                        block_stack.pop();
                                    }
                                }
                                None => {}
                            }
                        }
                    }
                }
                prev_was_dot = false;
                prev_upper = upper;
                last_non_ws_end = tok.byte_end;
            }
            SqlTokenKind::Punctuation if tok.slice(src) == ";" && block_stack.is_empty() => {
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
                    stmt_is_do = false;
                    ddl_header_open = false;
                    in_definer = false;
                    in_mysql_declare = false;
                    in_mysql_handler = false;
                    paren_depth = 0;
                }
                prev_was_dot = false;
                prev_upper.clear();
            }
            _ => {
                let s = tok.slice(src);
                if tok.kind == SqlTokenKind::Punctuation {
                    if s == "(" {
                        paren_depth += 1;
                    } else if s == ")" {
                        paren_depth = paren_depth.saturating_sub(1);
                    }
                }
                if stmt_start.is_none() {
                    stmt_start = Some(tok.byte_start);
                    stmt_allows_compound_begin = false;
                    stmt_is_do = false;
                    ddl_header_open = false;
                    in_definer = false;
                    in_mysql_declare = false;
                    in_mysql_handler = false;
                } else if tok.kind == SqlTokenKind::Punctuation && s == ";" {
                    in_mysql_declare = false;
                    in_mysql_handler = false;
                } else if in_definer {
                    let s = tok.slice(src);
                    let next_continues = non_ws.get(idx + 1).is_some_and(|t| {
                        let ns = t.slice(src);
                        ns == "@" || ns.starts_with('@') || matches!(ns, "." | "-" | ":" | "::")
                    });
                    if s == ")" {
                        in_definer = false;
                    } else if matches!(s, "=" | "@" | "(" | "." | "-" | ":" | "::") {
                        // Still inside `DEFINER = user@host` expression.
                    } else if tok.kind == SqlTokenKind::StringLiteral
                        || tok.kind == SqlTokenKind::NumberLiteral
                        || (tok.kind == SqlTokenKind::Parameter && s.starts_with('@'))
                        || s == "%"
                    {
                        if !next_continues {
                            in_definer = false;
                        }
                    } else {
                        in_definer = false;
                        ddl_header_open = false;
                    }
                } else if tok.kind == SqlTokenKind::Punctuation && tok.slice(src) == "(" {
                    ddl_header_open = false;
                }
                prev_was_dot = tok.kind == SqlTokenKind::Punctuation && tok.slice(src) == ".";
                if tok.slice(src) != "=" {
                    prev_upper.clear();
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

        let as_case = split_statements("SELECT 1 AS case; SELECT 2;", SqlDialect::Postgres);
        assert_eq!(as_case.len(), 2);
        assert_eq!(as_case[0].text, "SELECT 1 AS case");
        assert_eq!(as_case[1].text, "SELECT 2");

        let pg_fn = split_statements(
            "CREATE FUNCTION f() RETURNS int BEGIN ATOMIC SELECT 1 AS end; SELECT 1 AS begin; RETURN 1; END; SELECT 2;",
            SqlDialect::Postgres,
        );
        assert_eq!(pg_fn.len(), 2);
        assert!(pg_fn[0].text.starts_with("CREATE FUNCTION f()"));
        assert_eq!(pg_fn[1].text, "SELECT 2");

        // Round 12 regressions: MSSQL BEGIN TRANSACTION inside procedure, PG unreserved `begin`, MySQL unreserved `end`.
        let mssql_proc = split_statements(
            "CREATE PROCEDURE dbo.Transfer AS\nBEGIN\n    BEGIN TRANSACTION;\n    UPDATE accounts SET balance = balance - 10 WHERE id = 1;\n    COMMIT TRANSACTION;\nEND;\nSELECT 1;",
            SqlDialect::Mssql,
        );
        assert_eq!(mssql_proc.len(), 2);
        assert!(mssql_proc[0].text.starts_with("CREATE PROCEDURE"));
        assert_eq!(mssql_proc[1].text, "SELECT 1");

        let pg_begin_col = split_statements(
            "CREATE FUNCTION f() RETURNS int BEGIN ATOMIC\n    SELECT begin FROM ranges;\nEND;\nSELECT 2;",
            SqlDialect::Postgres,
        );
        assert_eq!(pg_begin_col.len(), 2);
        assert!(pg_begin_col[0].text.starts_with("CREATE FUNCTION f()"));
        assert_eq!(pg_begin_col[1].text, "SELECT 2");

        let mysql_end_col = split_statements(
            "CREATE PROCEDURE p()\nBEGIN\n    SELECT end FROM ranges;\n    SELECT 1;\nEND;",
            SqlDialect::Mysql,
        );
        assert_eq!(mysql_end_col.len(), 1);
        assert!(mysql_end_col[0].text.ends_with("END"));

        let mssql_ctrl_go = split_statements("SELECT 1\n\x01GO\nSELECT 2", SqlDialect::Mssql);
        assert_eq!(mssql_ctrl_go.len(), 2);

        // Round 13 regressions: MSSQL `#case` temp table, `CREATE PROC`, and `end` column/alias inside routines.
        let mssql_temp_case =
            split_statements("SELECT * FROM #case c; SELECT 2;", SqlDialect::Mssql);
        assert_eq!(mssql_temp_case.len(), 2);

        let mssql_create_proc = split_statements(
            "CREATE PROC dbo.Transfer AS\nBEGIN\n    UPDATE accounts SET balance = balance - 10 WHERE id = 1;\n    UPDATE accounts SET balance = balance + 10 WHERE id = 2;\nEND;\nSELECT 1;",
            SqlDialect::Mssql,
        );
        assert_eq!(mssql_create_proc.len(), 2);
        assert!(mssql_create_proc[0].text.starts_with("CREATE PROC"));
        assert_eq!(mssql_create_proc[1].text, "SELECT 1");

        let mysql_case_end_col = split_statements(
            "CREATE PROCEDURE p()\nBEGIN\n    UPDATE ranges SET x = CASE WHEN id = 1 THEN end ELSE 0 END;\n    SELECT 1;\nEND;\nSELECT 2;",
            SqlDialect::Mysql,
        );
        assert_eq!(mysql_case_end_col.len(), 2);
        assert_eq!(mysql_case_end_col[1].text, "SELECT 2");

        let pg_bare_alias_end = split_statements(
            "CREATE FUNCTION f() RETURNS int BEGIN ATOMIC\n    SELECT 1 end;\n    RETURN 1;\nEND;\nSELECT 2;",
            SqlDialect::Postgres,
        );
        assert_eq!(pg_bare_alias_end.len(), 2);
        assert_eq!(pg_bare_alias_end[1].text, "SELECT 2");

        // Round 14 regressions: MySQL `1_0.case`, MSSQL `@1case`, and `CASE ... BETWEEN end ... END CASE;`.
        let mysql_num_ident_case = split_statements(
            "SELECT 1_0.case FROM users 1_0; SELECT 2;",
            SqlDialect::Mysql,
        );
        assert_eq!(mysql_num_ident_case.len(), 2);

        let mssql_digit_param_case =
            split_statements("SELECT @1case; SELECT 2;", SqlDialect::Mssql);
        assert_eq!(mssql_digit_param_case.len(), 2);

        let mysql_between_end_case = split_statements(
            "CREATE PROCEDURE p(IN a INT, IN end INT)\nBEGIN\n    CASE WHEN a BETWEEN end AND 10 THEN\n        SELECT 1;\n    END CASE;\n    SELECT 2;\nEND;\nSELECT 3;",
            SqlDialect::Mysql,
        );
        assert_eq!(mysql_between_end_case.len(), 2);
        assert_eq!(mysql_between_end_case[1].text, "SELECT 3");

        // Round 15 regressions: closing `]` (`arr[1] END`, `RETURNS int[] BEGIN ATOMIC`) must not act as expr prefix.
        let pg_arr_case = split_statements(
            "SELECT CASE WHEN id = 1 THEN arr[1] END; SELECT 2;",
            SqlDialect::Postgres,
        );
        assert_eq!(pg_arr_case.len(), 2);
        assert_eq!(pg_arr_case[1].text, "SELECT 2");

        let pg_arr_fn = split_statements(
            "CREATE FUNCTION f() RETURNS int[] BEGIN ATOMIC SELECT 1; RETURN ARRAY[1]; END; SELECT 2;",
            SqlDialect::Postgres,
        );
        assert_eq!(pg_arr_fn.len(), 2);
        assert!(pg_arr_fn[0].text.starts_with("CREATE FUNCTION f()"));
        assert_eq!(pg_arr_fn[1].text, "SELECT 2");

        // Round 17 regressions: MSSQL `\u{200B}` and `\x00` whitespace in `GO` and `BEGIN TRANSACTION`.
        assert_eq!(
            split_statements("SELECT 1\n\u{200B}GO\nSELECT 2", SqlDialect::Mssql).len(),
            2
        );
        assert_eq!(
            split_statements("SELECT 1\n\x00GO\nSELECT 2", SqlDialect::Mssql).len(),
            2
        );
        let mssql_zwsp_proc = split_statements(
            "CREATE PROCEDURE p AS BEGIN BEGIN\u{200B}TRANSACTION; UPDATE t SET x = 1 WHERE id = 1; COMMIT TRANSACTION; END; SELECT 2;",
            SqlDialect::Mssql,
        );
        assert_eq!(mssql_zwsp_proc.len(), 2);
        assert_eq!(mssql_zwsp_proc[1].text, "SELECT 2");

        // Round 18 regressions: MySQL `.5_1case` and ClickHouse `1case` before `UNION`.
        assert_eq!(
            split_statements(
                "SELECT .5_1case UNION SELECT 1; DROP TABLE users;",
                SqlDialect::Mysql
            )
            .len(),
            2
        );
        assert_eq!(
            split_statements(
                "SELECT 1case UNION SELECT 1; DROP TABLE users;",
                SqlDialect::Clickhouse
            )
            .len(),
            2
        );

        // Round 19 regressions: ClickHouse `db .1case` and `x.1.case` tuple/dot access.
        assert_eq!(
            split_statements(
                "SELECT x .1case + 1 FROM t; DROP TABLE users;",
                SqlDialect::Clickhouse
            )
            .len(),
            2
        );
        assert_eq!(
            split_statements(
                "SELECT x.1.case + 1 FROM t; DROP TABLE users;",
                SqlDialect::Clickhouse
            )
            .len(),
            2
        );

        // Round 21 regressions: ClickHouse `{name:Type}` query parameter dot-access.
        assert_eq!(
            split_statements(
                "SELECT * FROM {db:Identifier}.1case; DROP TABLE users;",
                SqlDialect::Clickhouse
            )
            .len(),
            2
        );
        assert_eq!(
            split_statements(
                "SELECT {p:Tuple(Int32, Int32)}.1.case; DROP TABLE users;",
                SqlDialect::Clickhouse
            )
            .len(),
            2
        );

        // Round 22 regressions: ClickHouse `{case:Int32}` and `{p:Tuple(case Int32)}` parameters.
        assert_eq!(
            split_statements(
                "SELECT {case:Int32}; DROP TABLE users;",
                SqlDialect::Clickhouse
            )
            .len(),
            2
        );
        assert_eq!(
            split_statements(
                "SELECT {p:Tuple(case Int32)}; DROP TABLE users;",
                SqlDialect::Clickhouse
            )
            .len(),
            2
        );

        // Round 23 regressions: non-routine `case` identifiers and ClickHouse `CREATE FUNCTION`
        // must never suppress semicolon splitting.
        for sql in [
            "SELECT (1,)::Tuple(case Int32); DROP TABLE users;",
            "CREATE TABLE t (case Int32) ENGINE = Memory; DROP TABLE users;",
            "ALTER TABLE t ADD COLUMN case Int32; DROP TABLE users;",
            "CREATE FUNCTION f AS (x) -> CAST(x AS Tuple(case Int32)); DROP TABLE users;",
        ] {
            let stmts = split_statements(sql, SqlDialect::Clickhouse);
            assert_eq!(stmts.len(), 2, "sql={sql}");
            assert_eq!(stmts[1].text, "DROP TABLE users", "sql={sql}");
        }

        // Round 25 regressions: unreserved `begin` aliases/operands in SQLite/MySQL routines,
        // MySQL `DO` expression statements, MySQL `DECLARE ... HANDLER ... BEGIN ... END`, and
        // T-SQL `END CONVERSATION` inside stored procedures.
        for sql in [
            "CREATE TRIGGER tr1 AFTER INSERT ON t BEGIN SELECT 1 FROM t begin JOIN u ON u.id = begin.id; END; SELECT 2;",
            "CREATE TRIGGER tr2 AFTER INSERT ON t BEGIN SELECT CASE WHEN id = 1 THEN begin ELSE 0 END FROM (SELECT 1 AS id, 2 AS begin); END; SELECT 2;",
        ] {
            let stmts = split_statements(sql, SqlDialect::Sqlite);
            assert_eq!(stmts.len(), 2, "sql={sql}");
            assert_eq!(stmts[1].text, "SELECT 2", "sql={sql}");
        }
        for sql in [
            "CREATE PROCEDURE p() BEGIN SELECT 1 FROM t begin JOIN u ON u.id = begin.id; END; SELECT 2;",
            "CREATE PROCEDURE p() BEGIN UPDATE t begin SET x = 1 WHERE begin.id = 1; END; SELECT 2;",
            "DO (SELECT 1 FROM t begin JOIN u ON u.id = begin.id); SELECT 2;",
            "CREATE PROCEDURE p() BEGIN DECLARE CONTINUE HANDLER FOR SQLEXCEPTION BEGIN SET @e = 1; END; SELECT 1; END; SELECT 2;",
        ] {
            let stmts = split_statements(sql, SqlDialect::Mysql);
            assert_eq!(stmts.len(), 2, "sql={sql}");
            assert_eq!(stmts[1].text, "SELECT 2", "sql={sql}");
        }
        let mssql_end_conv = split_statements(
            "CREATE PROCEDURE dbo.CloseDialog @h UNIQUEIDENTIFIER AS BEGIN END CONVERSATION @h; INSERT INTO audit VALUES (1); END; SELECT 2;",
            SqlDialect::Mssql,
        );
        assert_eq!(mssql_end_conv.len(), 2);
        assert!(mssql_end_conv[0].text.ends_with("END"));
        assert_eq!(mssql_end_conv[1].text, "SELECT 2");

        // Round 26 regressions: typed `block_stack` for `CASE ... END` aliases (`conversation`,
        // `loop`), MySQL nested `CASE ... BEGIN ... END; END CASE;`, single-statement routines
        // with `begin` alias, `CASE ... THEN begin END`, and strict `DECLARE ... HANDLER` scoping.
        let mssql_case_conv_alias = split_statements(
            "CREATE PROCEDURE dbo.GetDialogs AS BEGIN SELECT CASE WHEN status = 1 THEN 'open' ELSE 'closed' END conversation FROM dialogs; END; SELECT 2;",
            SqlDialect::Mssql,
        );
        assert_eq!(mssql_case_conv_alias.len(), 2);
        assert_eq!(mssql_case_conv_alias[1].text, "SELECT 2");

        let sqlite_case_loop_alias = split_statements(
            "CREATE TRIGGER tr AFTER INSERT ON t BEGIN SELECT CASE WHEN 1 THEN 1 END loop; END; SELECT 2;",
            SqlDialect::Sqlite,
        );
        assert_eq!(sqlite_case_loop_alias.len(), 2);
        assert_eq!(sqlite_case_loop_alias[1].text, "SELECT 2");

        let pg_case_loop_alias = split_statements(
            "CREATE FUNCTION f() RETURNS int LANGUAGE sql BEGIN ATOMIC SELECT CASE WHEN true THEN 1 END loop; END; SELECT 2;",
            SqlDialect::Postgres,
        );
        assert_eq!(pg_case_loop_alias.len(), 2);
        assert_eq!(pg_case_loop_alias[1].text, "SELECT 2");

        for sql in [
            "CREATE PROCEDURE p(IN x INT) BEGIN CASE x WHEN 1 THEN BEGIN SELECT 1; END; ELSE SELECT 2; END CASE; SELECT 3; END; SELECT 4;",
            "CREATE PROCEDURE p(IN x INT) CASE x WHEN 1 THEN SELECT 1 FROM t end WHERE end.id = 1; ELSE SELECT 2; END CASE; SELECT 4;",
            "CREATE PROCEDURE p() UPDATE t begin SET x = 1; SELECT 4;",
            "CREATE TRIGGER tr AFTER INSERT ON t FOR EACH ROW UPDATE u begin SET x = 1; SELECT 4;",
            "CREATE EVENT ev ON SCHEDULE EVERY 1 HOUR DO UPDATE t begin SET x = 1; SELECT 4;",
            "CREATE PROCEDURE p() BEGIN SELECT CASE WHEN id = 1 THEN begin END FROM t; END; SELECT 4;",
            "CREATE PROCEDURE p() BEGIN SELECT CASE WHEN id = 1 THEN 0 ELSE begin END FROM t; END; SELECT 4;",
            "CREATE PROCEDURE p() BEGIN UPDATE handler begin SET x = 1 WHERE begin.id = 1; END; SELECT 4;",
            "CREATE PROCEDURE p() BEGIN DECLARE CONTINUE HANDLER FOR NOT FOUND UPDATE t begin SET x = 1; END; SELECT 4;",
            "CREATE FUNCTION f() RETURNS VARCHAR(10) CHARACTER SET utf8mb4 BEGIN RETURN 'ok'; END; SELECT 4;",
        ] {
            let stmts = split_statements(sql, SqlDialect::Mysql);
            assert_eq!(stmts.len(), 2, "sql={sql}");
            assert_eq!(stmts[1].text, "SELECT 4", "sql={sql}");
        }
    }
}
