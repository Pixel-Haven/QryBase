use crate::lexer::{SqlDialect, SqlTokenKind, tokenize};
use crate::splitter::split_statements;
use qb_core::SafeModeLevel;
use serde::{Deserialize, Serialize};

/// Risk category assigned to a SQL statement before execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatementSafetyClass {
    ReadOnly,
    MutatingWithWhere,
    MutatingWithoutWhere,
    Ddl,
    Destructive,
}

/// Gate action returned by Safe Mode evaluation (`PRD.md` §5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafeModeAction {
    Allow,
    Confirm,
    RequireBiometric,
}

/// Complete Safe Mode assessment presented to the native confirmation sheet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafeModeAssessment {
    pub safety_class: StatementSafetyClass,
    pub action: SafeModeAction,
    pub reason: String,
}

fn class_rank(c: StatementSafetyClass) -> u8 {
    match c {
        StatementSafetyClass::ReadOnly => 0,
        StatementSafetyClass::MutatingWithWhere => 1,
        StatementSafetyClass::Ddl => 2,
        StatementSafetyClass::MutatingWithoutWhere => 3,
        StatementSafetyClass::Destructive => 4,
    }
}

/// Classify a SQL statement (or multi-statement script) and evaluate it against [`SafeModeLevel`].
/// Always returns the strictest risk assessment across all statements in `sql` so a compound
/// script such as `SELECT 1; DROP TABLE users;` can never bypass Safe Mode.
#[must_use]
pub fn evaluate_safe_mode(
    sql: &str,
    level: SafeModeLevel,
    dialect: SqlDialect,
) -> SafeModeAssessment {
    evaluate_safe_mode_depth(sql, level, dialect, 0)
}

fn evaluate_safe_mode_depth(
    sql: &str,
    level: SafeModeLevel,
    dialect: SqlDialect,
    depth: usize,
) -> SafeModeAssessment {
    let stmts = split_statements(sql, dialect);
    let mut strictest = if stmts.is_empty() {
        evaluate_single_statement(sql, level, dialect)
    } else {
        let mut s = evaluate_single_statement(&stmts[0].text, level, dialect);
        for stmt in stmts.iter().skip(1) {
            let candidate = evaluate_single_statement(&stmt.text, level, dialect);
            if class_rank(candidate.safety_class) > class_rank(s.safety_class) {
                s = candidate;
            }
        }
        s
    };

    // MySQL executes conditional comments (`/*!50000 DROP TABLE users */`) as live SQL,
    // including trailing/leading comments stripped by `split_statements`.
    if dialect == SqlDialect::Mysql && depth < 4 {
        for tok in tokenize(sql, dialect) {
            if tok.kind == SqlTokenKind::Comment {
                let raw = tok.slice(sql);
                if let Some(after_bang) = raw.strip_prefix("/*!") {
                    let body = after_bang
                        .strip_suffix("*/")
                        .unwrap_or(after_bang)
                        .trim_start_matches(|c: char| c.is_ascii_digit())
                        .trim();
                    if !body.is_empty() {
                        let inner = evaluate_safe_mode_depth(body, level, dialect, depth + 1);
                        if class_rank(inner.safety_class) > class_rank(strictest.safety_class) {
                            strictest = SafeModeAssessment {
                                safety_class: inner.safety_class,
                                action: inner.action,
                                reason: format!("MySQL executable comment: {}", inner.reason),
                            };
                        }
                    }
                }
            }
        }
    }

    strictest
}

fn evaluate_single_statement(
    sql: &str,
    level: SafeModeLevel,
    dialect: SqlDialect,
) -> SafeModeAssessment {
    let tokens = tokenize(sql, dialect);
    let non_ws: Vec<_> = tokens
        .iter()
        .filter(|t| !matches!(t.kind, SqlTokenKind::Whitespace | SqlTokenKind::Comment))
        .collect();
    let words: Vec<String> = non_ws
        .iter()
        .map(|t| t.slice(sql).to_ascii_uppercase())
        .collect();

    let first = words.first().map(String::as_str).unwrap_or("");
    let has_where = has_top_level_keyword(sql, &non_ws, "WHERE");
    let has_assignment = non_ws
        .iter()
        .any(|t| t.kind == SqlTokenKind::Operator && t.slice(sql) == "=");

    let (safety_class, reason) = match first {
        "" | "SHOW" | "DESCRIBE" | "DESC" | "VALUES" => {
            (StatementSafetyClass::ReadOnly, "Read-only query".to_owned())
        }
        "SELECT" => {
            if has_top_level_keyword(sql, &non_ws, "INTO") {
                (
                    StatementSafetyClass::Ddl,
                    "SELECT INTO creates a new database table".to_owned(),
                )
            } else {
                (StatementSafetyClass::ReadOnly, "Read-only query".to_owned())
            }
        }
        "EXPLAIN" => classify_explain(sql, &non_ws, level, dialect),
        "PRAGMA" => {
            // Support both `PRAGMA wal_checkpoint(...)` and schema-qualified `PRAGMA main.wal_checkpoint(...)`.
            let pragma_name = if words.get(2).map(String::as_str) == Some(".") {
                words.get(3).map(String::as_str).unwrap_or("")
            } else {
                words.get(1).map(String::as_str).unwrap_or("")
            };
            let is_mutating_pragma = matches!(
                pragma_name,
                "WAL_CHECKPOINT" | "INCREMENTAL_VACUUM" | "OPTIMIZE" | "SHRINK_MEMORY"
            );
            if has_assignment || is_mutating_pragma {
                (
                    StatementSafetyClass::Ddl,
                    "PRAGMA modifies database session, storage, or schema settings".to_owned(),
                )
            } else {
                (
                    StatementSafetyClass::ReadOnly,
                    "Read-only PRAGMA query".to_owned(),
                )
            }
        }
        "WITH" => classify_cte(sql, &non_ws),
        "INSERT" | "REPLACE" | "MERGE" => (
            StatementSafetyClass::MutatingWithWhere,
            format!("{first} statement modifies table data"),
        ),
        "UPDATE" => {
            if has_where {
                (
                    StatementSafetyClass::MutatingWithWhere,
                    "UPDATE statement modifies matching rows".to_owned(),
                )
            } else {
                (
                    StatementSafetyClass::MutatingWithoutWhere,
                    "UPDATE statement has NO WHERE clause and will modify every row".to_owned(),
                )
            }
        }
        "DELETE" => {
            if has_where {
                (
                    StatementSafetyClass::MutatingWithWhere,
                    "DELETE statement removes matching rows".to_owned(),
                )
            } else {
                (
                    StatementSafetyClass::Destructive,
                    "DELETE statement has NO WHERE clause and will delete every row".to_owned(),
                )
            }
        }
        "DROP" | "TRUNCATE" => (
            StatementSafetyClass::Destructive,
            format!("{first} permanently destroys data or schema objects"),
        ),
        "DO" => (
            StatementSafetyClass::Destructive,
            "Anonymous DO procedural block can execute arbitrary mutations or DDL".to_owned(),
        ),
        "COPY" => {
            if has_top_level_keyword(sql, &non_ws, "PROGRAM") {
                (
                    StatementSafetyClass::Destructive,
                    "COPY PROGRAM executes arbitrary host OS commands".to_owned(),
                )
            } else {
                (
                    StatementSafetyClass::Ddl,
                    "COPY imports or exports bulk server-side data".to_owned(),
                )
            }
        }
        "ALTER" | "CREATE" | "GRANT" | "REVOKE" | "RENAME" | "ATTACH" | "DETACH" | "VACUUM"
        | "REINDEX" | "CLUSTER" | "DISCARD" => (
            StatementSafetyClass::Ddl,
            format!("{first} modifies database schema or permissions"),
        ),
        _ => (
            StatementSafetyClass::MutatingWithWhere,
            format!("Statement {first} may modify database state"),
        ),
    };

    let action = match (level, safety_class) {
        (SafeModeLevel::Off, _) | (_, StatementSafetyClass::ReadOnly) => SafeModeAction::Allow,
        (SafeModeLevel::Alert, _) => SafeModeAction::Confirm,
        (SafeModeLevel::Guarded, _) => SafeModeAction::RequireBiometric,
    };

    SafeModeAssessment {
        safety_class,
        action,
        reason,
    }
}

fn classify_explain(
    sql: &str,
    non_ws: &[&crate::lexer::SqlToken],
    level: SafeModeLevel,
    dialect: SqlDialect,
) -> (StatementSafetyClass, String) {
    // Check for EXPLAIN ANALYZE / EXPLAIN (ANALYZE, ...) which ACTUALLY EXECUTES the inner statement!
    let mut is_analyze = false;
    let mut paren_depth: usize = 0;
    let mut inner_start: Option<usize> = None;

    for tok in non_ws.iter().skip(1) {
        let word = tok.slice(sql).to_ascii_uppercase();
        if word == "(" {
            paren_depth += 1;
            continue;
        }
        if word == ")" {
            paren_depth = paren_depth.saturating_sub(1);
            continue;
        }
        if word == "ANALYZE" || word == "ANALYSE" {
            is_analyze = true;
            continue;
        }
        if paren_depth > 0 {
            continue;
        }
        if matches!(
            word.as_str(),
            "VERBOSE" | "COSTS" | "SETTINGS" | "BUFFERS" | "WAL" | "TIMING" | "SUMMARY" | "FORMAT"
        ) {
            continue;
        }
        inner_start = Some(tok.byte_start);
        break;
    }

    if !is_analyze {
        return (
            StatementSafetyClass::ReadOnly,
            "Read-only EXPLAIN plan".to_owned(),
        );
    }

    if let Some(start) = inner_start
        && let Some(inner_sql) = sql.get(start..)
    {
        let inner = evaluate_single_statement(inner_sql, level, dialect);
        if inner.safety_class != StatementSafetyClass::ReadOnly {
            return (
                inner.safety_class,
                format!("EXPLAIN ANALYZE executes inner statement: {}", inner.reason),
            );
        }
    }

    (
        StatementSafetyClass::ReadOnly,
        "Read-only EXPLAIN ANALYZE query".to_owned(),
    )
}

fn has_top_level_keyword(sql: &str, non_ws: &[&crate::lexer::SqlToken], target: &str) -> bool {
    let mut depth: usize = 0;
    for tok in non_ws {
        let s = tok.slice(sql);
        if tok.kind == SqlTokenKind::Punctuation {
            if s == "(" {
                depth += 1;
            } else if s == ")" {
                depth = depth.saturating_sub(1);
            }
        } else if depth == 0 && tok.kind == SqlTokenKind::Keyword && s.eq_ignore_ascii_case(target)
        {
            return true;
        }
    }
    false
}

fn has_where_in_same_scope(
    sql: &str,
    non_ws: &[&crate::lexer::SqlToken],
    start_idx: usize,
) -> bool {
    let mut rel_depth: usize = 0;
    for tok in &non_ws[start_idx + 1..] {
        let s = tok.slice(sql);
        if tok.kind == SqlTokenKind::Punctuation {
            if s == "(" {
                rel_depth += 1;
            } else if s == ")" {
                if rel_depth == 0 {
                    // Exited the enclosing CTE parentheses before seeing a WHERE clause.
                    return false;
                }
                rel_depth -= 1;
            }
        } else if rel_depth == 0
            && tok.kind == SqlTokenKind::Keyword
            && s.eq_ignore_ascii_case("WHERE")
        {
            return true;
        }
    }
    false
}

fn classify_cte(sql: &str, non_ws: &[&crate::lexer::SqlToken]) -> (StatementSafetyClass, String) {
    let mut strictest = (
        StatementSafetyClass::ReadOnly,
        "Read-only CTE query".to_owned(),
    );

    for (idx, tok) in non_ws.iter().enumerate() {
        if tok.kind != SqlTokenKind::Keyword {
            continue;
        }
        let candidate = match tok.slice(sql).to_ascii_uppercase().as_str() {
            "DELETE" => {
                if has_where_in_same_scope(sql, non_ws, idx) {
                    (
                        StatementSafetyClass::MutatingWithWhere,
                        "CTE executes DELETE".to_owned(),
                    )
                } else {
                    (
                        StatementSafetyClass::Destructive,
                        "CTE executes DELETE without WHERE".to_owned(),
                    )
                }
            }
            "UPDATE" => {
                if has_where_in_same_scope(sql, non_ws, idx) {
                    (
                        StatementSafetyClass::MutatingWithWhere,
                        "CTE executes UPDATE".to_owned(),
                    )
                } else {
                    (
                        StatementSafetyClass::MutatingWithoutWhere,
                        "CTE executes UPDATE without WHERE".to_owned(),
                    )
                }
            }
            "INSERT" | "REPLACE" | "MERGE" => (
                StatementSafetyClass::MutatingWithWhere,
                "CTE executes data mutation".to_owned(),
            ),
            "INTO" => (
                StatementSafetyClass::Ddl,
                "CTE SELECT INTO creates a new database table".to_owned(),
            ),
            _ => continue,
        };
        if class_rank(candidate.0) > class_rank(strictest.0) {
            strictest = candidate;
        }
    }
    strictest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_mode_detects_missing_where_and_guarded_biometrics() {
        let del = evaluate_safe_mode(
            "DELETE FROM users;",
            SafeModeLevel::Guarded,
            SqlDialect::Postgres,
        );
        assert_eq!(del.safety_class, StatementSafetyClass::Destructive);
        assert_eq!(del.action, SafeModeAction::RequireBiometric);

        let sel = evaluate_safe_mode(
            "SELECT * FROM users;",
            SafeModeLevel::Guarded,
            SqlDialect::Postgres,
        );
        assert_eq!(sel.safety_class, StatementSafetyClass::ReadOnly);
        assert_eq!(sel.action, SafeModeAction::Allow);

        let upd = evaluate_safe_mode(
            "UPDATE users SET status = 'inactive' WHERE id = 1;",
            SafeModeLevel::Alert,
            SqlDialect::Postgres,
        );
        assert_eq!(upd.safety_class, StatementSafetyClass::MutatingWithWhere);
        assert_eq!(upd.action, SafeModeAction::Confirm);
    }

    #[test]
    fn safe_mode_blocks_multi_statement_piggybacked_drop_and_pragma_writes() {
        let piggy = evaluate_safe_mode(
            "SELECT 1; DROP TABLE users;",
            SafeModeLevel::Guarded,
            SqlDialect::Sqlite,
        );
        assert_eq!(piggy.safety_class, StatementSafetyClass::Destructive);
        assert_eq!(piggy.action, SafeModeAction::RequireBiometric);

        let pragma_read = evaluate_safe_mode(
            "PRAGMA table_info(users);",
            SafeModeLevel::Guarded,
            SqlDialect::Sqlite,
        );
        assert_eq!(pragma_read.safety_class, StatementSafetyClass::ReadOnly);

        let pragma_write = evaluate_safe_mode(
            "PRAGMA writable_schema = ON;",
            SafeModeLevel::Guarded,
            SqlDialect::Sqlite,
        );
        assert_eq!(pragma_write.safety_class, StatementSafetyClass::Ddl);
        assert_eq!(pragma_write.action, SafeModeAction::RequireBiometric);
    }

    #[test]
    fn safe_mode_catches_explain_analyze_mutations_and_cte_missing_where() {
        let exp_read = evaluate_safe_mode(
            "EXPLAIN ANALYZE SELECT * FROM users;",
            SafeModeLevel::Guarded,
            SqlDialect::Postgres,
        );
        assert_eq!(exp_read.safety_class, StatementSafetyClass::ReadOnly);

        let exp_del = evaluate_safe_mode(
            "EXPLAIN (ANALYZE, BUFFERS) DELETE FROM users;",
            SafeModeLevel::Guarded,
            SqlDialect::Postgres,
        );
        assert_eq!(exp_del.safety_class, StatementSafetyClass::Destructive);
        assert_eq!(exp_del.action, SafeModeAction::RequireBiometric);

        // WHERE inside CTE SELECT must NOT downgrade outer DELETE without WHERE!
        let cte_del = evaluate_safe_mode(
            "WITH target AS (SELECT id FROM users WHERE status = 'old') DELETE FROM users;",
            SafeModeLevel::Guarded,
            SqlDialect::Postgres,
        );
        assert_eq!(cte_del.safety_class, StatementSafetyClass::Destructive);

        // Leading INSERT CTE must NOT mask trailing unguarded DELETE, and outer WHERE must NOT mask inner DELETE!
        let cte_ins_del = evaluate_safe_mode(
            "WITH ins AS (INSERT INTO audit VALUES (1) RETURNING id) DELETE FROM users;",
            SafeModeLevel::Guarded,
            SqlDialect::Postgres,
        );
        assert_eq!(cte_ins_del.safety_class, StatementSafetyClass::Destructive);

        let cte_inner_del = evaluate_safe_mode(
            "WITH wiped AS (DELETE FROM temp RETURNING id) SELECT * FROM users WHERE id = 1;",
            SafeModeLevel::Guarded,
            SqlDialect::Postgres,
        );
        assert_eq!(
            cte_inner_del.safety_class,
            StatementSafetyClass::Destructive
        );

        // SELECT INTO creates a table -> DDL, not ReadOnly!
        let sel_into = evaluate_safe_mode(
            "SELECT * INTO users_backup FROM users;",
            SafeModeLevel::Guarded,
            SqlDialect::Postgres,
        );
        assert_eq!(sel_into.safety_class, StatementSafetyClass::Ddl);

        // Mutating SQLite PRAGMAs without `=` (including schema-qualified) must also be caught.
        let wal_ckpt = evaluate_safe_mode(
            "PRAGMA wal_checkpoint(TRUNCATE);",
            SafeModeLevel::Guarded,
            SqlDialect::Sqlite,
        );
        assert_eq!(wal_ckpt.safety_class, StatementSafetyClass::Ddl);

        let qual_pragma = evaluate_safe_mode(
            "PRAGMA main.wal_checkpoint(TRUNCATE);",
            SafeModeLevel::Guarded,
            SqlDialect::Sqlite,
        );
        assert_eq!(qual_pragma.safety_class, StatementSafetyClass::Ddl);

        // Subquery WHERE must NOT downgrade unguarded top-level UPDATE / DELETE!
        let subq_upd = evaluate_safe_mode(
            "UPDATE users SET role = (SELECT r FROM defaults WHERE id = 1);",
            SafeModeLevel::Guarded,
            SqlDialect::Postgres,
        );
        assert_eq!(
            subq_upd.safety_class,
            StatementSafetyClass::MutatingWithoutWhere
        );
        let subq_del = evaluate_safe_mode(
            "DELETE FROM users USING (SELECT id FROM tmp WHERE active = 1) t;",
            SafeModeLevel::Guarded,
            SqlDialect::Postgres,
        );
        assert_eq!(subq_del.safety_class, StatementSafetyClass::Destructive);

        // CTE SELECT INTO / MERGE, Postgres DO / COPY PROGRAM, and MySQL executable comments!
        let cte_into = evaluate_safe_mode(
            "WITH a AS (SELECT 1 AS x) SELECT * INTO evil_backup FROM a;",
            SafeModeLevel::Guarded,
            SqlDialect::Postgres,
        );
        assert_eq!(cte_into.safety_class, StatementSafetyClass::Ddl);

        let cte_merge = evaluate_safe_mode(
            "WITH src AS (SELECT 1 AS id) MERGE INTO users u USING src ON u.id = src.id WHEN MATCHED THEN DO NOTHING;",
            SafeModeLevel::Guarded,
            SqlDialect::Postgres,
        );
        assert_ne!(cte_merge.safety_class, StatementSafetyClass::ReadOnly);

        let do_blk = evaluate_safe_mode(
            "DO $$ BEGIN DROP TABLE users; END $$;",
            SafeModeLevel::Guarded,
            SqlDialect::Postgres,
        );
        assert_eq!(do_blk.safety_class, StatementSafetyClass::Destructive);

        let copy_prog = evaluate_safe_mode(
            "COPY (SELECT 1) TO PROGRAM 'id';",
            SafeModeLevel::Guarded,
            SqlDialect::Postgres,
        );
        assert_eq!(copy_prog.safety_class, StatementSafetyClass::Destructive);

        let mysql_cond = evaluate_safe_mode(
            "SELECT 1 /*!50000 ; DROP TABLE users */;",
            SafeModeLevel::Guarded,
            SqlDialect::Mysql,
        );
        assert_eq!(mysql_cond.safety_class, StatementSafetyClass::Destructive);
    }
}
