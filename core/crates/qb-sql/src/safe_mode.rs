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
    let mut strictest = evaluate_sql_stream(sql, level, dialect);

    // MySQL executes conditional comments (`/*!50000 ... */`) as live SQL, including where
    // string literals inside the comment contain `*/` or where the comment wraps keywords like
    // `EXPLAIN /*!50000 ANALYZE */ DELETE FROM users;`. Unwrap them string-aware and evaluate the
    // resulting live SQL stream so both outer and unwrapped forms are bounded by the strictest class.
    if dialect == SqlDialect::Mysql
        && let Some(unwrapped) = unwrap_mysql_executable_comments(sql)
    {
        let inner = evaluate_sql_stream(&unwrapped, level, dialect);
        if class_rank(inner.safety_class) > class_rank(strictest.safety_class) {
            strictest = SafeModeAssessment {
                safety_class: inner.safety_class,
                action: inner.action,
                reason: format!("MySQL executable comment: {}", inner.reason),
            };
        }
    }

    strictest
}

fn evaluate_sql_stream(sql: &str, level: SafeModeLevel, dialect: SqlDialect) -> SafeModeAssessment {
    let stmts = split_statements(sql, dialect);
    if stmts.is_empty() {
        return evaluate_single_statement(sql, level, dialect);
    }
    let mut strictest = evaluate_single_statement(&stmts[0].text, level, dialect);
    for stmt in stmts.iter().skip(1) {
        let candidate = evaluate_single_statement(&stmt.text, level, dialect);
        if class_rank(candidate.safety_class) > class_rank(strictest.safety_class) {
            strictest = candidate;
        }
    }
    strictest
}

/// Unwrap MySQL executable comments (`/*!` / `/*!50000` ... `*/`) into live SQL while respecting
/// single-quoted, double-quoted, and backtick-quoted spans (with MySQL `\` escapes) so a `*/`
/// inside a string literal does NOT prematurely terminate an active executable comment.
fn unwrap_mysql_executable_comments(sql: &str) -> Option<String> {
    if !sql.contains("/*!") {
        return None;
    }
    let bytes = sql.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len + 8);
    let mut i = 0usize;
    let mut exec_depth = 0usize;
    let mut changed = false;

    while i < len {
        let b = bytes[i];
        // Respect strings & quoted identifiers so `/*!` or `*/` inside quotes are left untouched.
        if b == b'\'' || b == b'"' {
            let quote = b;
            let start = i;
            i += 1;
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    let step = sql
                        .get(i + 1..)
                        .and_then(|s| s.chars().next())
                        .map_or(1, char::len_utf8);
                    i += 1 + step;
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    if i < len && bytes[i] == quote {
                        i += 1;
                        continue;
                    }
                    break;
                }
                i += 1;
            }
            if let Some(seg) = sql.get(start..i) {
                out.push_str(seg);
            }
            continue;
        }
        if b == b'`' {
            let start = i;
            i += 1;
            while i < len {
                if bytes[i] == b'`' {
                    i += 1;
                    if i < len && bytes[i] == b'`' {
                        i += 1;
                        continue;
                    }
                    break;
                }
                i += 1;
            }
            if let Some(seg) = sql.get(start..i) {
                out.push_str(seg);
            }
            continue;
        }
        // Line comments (`#` or `-- `).
        if b == b'#'
            || (b == b'-'
                && i + 1 < len
                && bytes[i + 1] == b'-'
                && (i + 2 == len
                    || bytes[i + 2].is_ascii_whitespace()
                    || bytes[i + 2].is_ascii_control()
                    || bytes[i + 2] == 0x0B))
        {
            let start = i;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            if let Some(seg) = sql.get(start..i) {
                out.push_str(seg);
            }
            continue;
        }
        // MySQL executable comment opener `/*!` or `/*!50000`.
        if b == b'/' && i + 2 < len && bytes[i + 1] == b'*' && bytes[i + 2] == b'!' {
            i += 3;
            while i < len && bytes[i].is_ascii_digit() {
                i += 1;
            }
            out.push(' ');
            exec_depth += 1;
            changed = true;
            continue;
        }
        // Regular non-executable block comment `/* ... */` (non-nested in MySQL).
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            let start = i;
            i += 2;
            while i < len {
                if bytes[i] == b'*' && i + 1 < len && bytes[i + 1] == b'/' {
                    i += 2;
                    break;
                }
                i += 1;
            }
            if let Some(seg) = sql.get(start..i) {
                out.push_str(seg);
            }
            continue;
        }
        // Unquoted `*/` closing an active executable comment.
        if exec_depth > 0 && b == b'*' && i + 1 < len && bytes[i + 1] == b'/' {
            exec_depth -= 1;
            out.push(' ');
            i += 2;
            continue;
        }
        if let Some(ch) = sql.get(i..).and_then(|s| s.chars().next()) {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            i += 1;
        }
    }

    changed.then_some(out)
}

/// Strict allowlist of read-only SQLite inspection PRAGMAs that do not mutate session or file state.
const READ_ONLY_SQLITE_PRAGMAS: &[&str] = &[
    "COLLATION_LIST",
    "COMPILE_OPTIONS",
    "DATA_VERSION",
    "DATABASE_LIST",
    "FOREIGN_KEY_CHECK",
    "FOREIGN_KEY_LIST",
    "FREELIST_COUNT",
    "FUNCTION_LIST",
    "INDEX_INFO",
    "INDEX_LIST",
    "INDEX_XINFO",
    "INTEGRITY_CHECK",
    "MODULE_LIST",
    "PAGE_COUNT",
    "PRAGMA_LIST",
    "QUICK_CHECK",
    "TABLE_INFO",
    "TABLE_LIST",
    "TABLE_XINFO",
];

fn make_assessment(
    safety_class: StatementSafetyClass,
    reason: String,
    level: SafeModeLevel,
) -> SafeModeAssessment {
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

/// Evaluate a Redis/Valkey command against [`SafeModeLevel`].
#[must_use]
pub fn evaluate_redis_safe_mode(args: &[&str], level: SafeModeLevel) -> SafeModeAssessment {
    let Some(cmd) = args.first().map(|s| s.trim().to_ascii_uppercase()) else {
        return make_assessment(
            StatementSafetyClass::ReadOnly,
            "Empty Redis command".to_owned(),
            level,
        );
    };
    let sub = args.get(1).map(|s| s.trim().to_ascii_uppercase());

    let (safety_class, reason) = match cmd.as_str() {
        "" | "PING" | "ECHO" | "GET" | "MGET" | "STRLEN" | "GETRANGE" | "EXISTS" | "TYPE"
        | "TTL" | "PTTL" | "EXPIRETIME" | "PEXPIRETIME" | "SCAN" | "HGET" | "HMGET" | "HGETALL"
        | "HKEYS" | "HVALS" | "HLEN" | "HEXISTS" | "HSCAN" | "LRANGE" | "LLEN" | "LINDEX"
        | "SMEMBERS" | "SISMEMBER" | "SCARD" | "SSCAN" | "ZRANGE" | "ZREVRANGE" | "ZSCORE"
        | "ZCARD" | "ZCOUNT" | "ZRANK" | "ZSCAN" | "XLEN" | "XRANGE" | "XREVRANGE" | "INFO"
        | "DBSIZE" | "TIME" | "ROLE" | "SELECT" | "KEYS" | "RANDOMKEY" | "OBJECT" | "MEMORY"
        | "COMMAND" => (
            StatementSafetyClass::ReadOnly,
            format!("Read-only Redis command {cmd}"),
        ),
        "CONFIG" if matches!(sub.as_deref(), Some("GET")) => (
            StatementSafetyClass::ReadOnly,
            "Read-only Redis CONFIG GET".to_owned(),
        ),
        "ACL"
            if matches!(
                sub.as_deref(),
                Some("LIST" | "WHOAMI" | "USERS" | "GETUSER")
            ) =>
        {
            (
                StatementSafetyClass::ReadOnly,
                "Read-only Redis ACL inspection".to_owned(),
            )
        }
        "CLIENT" if matches!(sub.as_deref(), Some("LIST" | "INFO" | "ID" | "GETNAME")) => (
            StatementSafetyClass::ReadOnly,
            "Read-only Redis CLIENT inspection".to_owned(),
        ),
        "CLUSTER" if matches!(sub.as_deref(), Some("INFO" | "NODES" | "SLOTS" | "SHARDS")) => (
            StatementSafetyClass::ReadOnly,
            "Read-only Redis CLUSTER inspection".to_owned(),
        ),
        "FLUSHALL" | "FLUSHDB" | "DEL" | "UNLINK" | "SHUTDOWN" | "SWAPDB" | "EVAL" | "EVALSHA"
        | "EVAL_RO" | "FCALL" | "CONFIG" | "DEBUG" | "SLAVEOF" | "REPLICAOF" | "MIGRATE"
        | "RESTORE" | "RENAME" | "RENAMENX" | "SCRIPT" | "MODULE" | "ACL" => (
            StatementSafetyClass::Destructive,
            format!("Destructive or privileged Redis command {cmd}"),
        ),
        _ => (
            StatementSafetyClass::MutatingWithWhere,
            format!("Mutating Redis command {cmd}"),
        ),
    };

    make_assessment(safety_class, reason, level)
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

    // Defense-in-depth: if an unquoted `;` still remains inside a single statement (e.g., an
    // unbalanced `BEGIN`/`CASE`), evaluate every `;`-delimited slice and take the strictest class.
    if non_ws
        .iter()
        .any(|t| t.kind == SqlTokenKind::Punctuation && t.slice(sql) == ";")
    {
        let mut strictest = make_assessment(
            StatementSafetyClass::ReadOnly,
            "Read-only query".to_owned(),
            level,
        );
        let mut seg_start = 0usize;
        for tok in &non_ws {
            if tok.kind == SqlTokenKind::Punctuation && tok.slice(sql) == ";" {
                if let Some(seg) = sql.get(seg_start..tok.byte_start)
                    && !seg.trim().is_empty()
                {
                    let cand = evaluate_single_statement(seg, level, dialect);
                    if class_rank(cand.safety_class) > class_rank(strictest.safety_class) {
                        strictest = cand;
                    }
                }
                seg_start = tok.byte_end;
            }
        }
        if let Some(seg) = sql.get(seg_start..)
            && !seg.trim().is_empty()
        {
            let cand = evaluate_single_statement(seg, level, dialect);
            if class_rank(cand.safety_class) > class_rank(strictest.safety_class) {
                strictest = cand;
            }
        }
        return strictest;
    }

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
            if has_select_into_or_outfile(sql, &non_ws) {
                (
                    StatementSafetyClass::Ddl,
                    "SELECT INTO / OUTFILE creates a table or writes server files".to_owned(),
                )
            } else {
                (StatementSafetyClass::ReadOnly, "Read-only query".to_owned())
            }
        }
        "EXPLAIN" => classify_explain(sql, &non_ws, level, dialect),
        "PRAGMA" => classify_pragma(&words, has_assignment, dialect),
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

    make_assessment(safety_class, reason, level)
}

fn has_select_into_or_outfile(sql: &str, non_ws: &[&crate::lexer::SqlToken]) -> bool {
    for (idx, tok) in non_ws.iter().enumerate() {
        let prev_is_dot = idx > 0
            && non_ws[idx - 1].kind == SqlTokenKind::Punctuation
            && non_ws[idx - 1].slice(sql) == ".";
        if prev_is_dot {
            continue;
        }
        let upper = tok.slice(sql).to_ascii_uppercase();
        if matches!(upper.as_str(), "OUTFILE" | "DUMPFILE") {
            return true;
        }
        if tok.kind == SqlTokenKind::Keyword && upper == "INTO" {
            return true;
        }
    }
    false
}

fn classify_pragma(
    words: &[String],
    has_assignment: bool,
    dialect: SqlDialect,
) -> (StatementSafetyClass, String) {
    if has_assignment {
        return (
            StatementSafetyClass::Ddl,
            "PRAGMA assignment modifies database session, storage, or schema settings".to_owned(),
        );
    }
    // Support both `PRAGMA name(...)` and schema-qualified `PRAGMA main.name(...)`, stripping quotes.
    let (name_idx, raw_name) = if words.get(2).map(String::as_str) == Some(".") {
        (3usize, words.get(3).map(String::as_str).unwrap_or(""))
    } else {
        (1usize, words.get(1).map(String::as_str).unwrap_or(""))
    };
    let pragma_name = raw_name.trim_matches(['"', '`', '[', ']']);
    let has_call_args = words.get(name_idx + 1).map(String::as_str) == Some("(");

    // On DuckDB, unknown PRAGMAs (like `PRAGMA force_checkpoint` or `PRAGMA copy_database(...)`)
    // mutate state without `=`, so fail closed unless strictly on the inspection allowlist.
    if dialect == SqlDialect::Duckdb {
        if READ_ONLY_SQLITE_PRAGMAS.contains(&pragma_name) {
            return (
                StatementSafetyClass::ReadOnly,
                "Read-only PRAGMA query".to_owned(),
            );
        }
        return (
            StatementSafetyClass::Ddl,
            "DuckDB PRAGMA may modify database or session state".to_owned(),
        );
    }

    // In SQLite, `PRAGMA name(value)` is identical to `PRAGMA name = value`. Only allowlisted
    // inspection PRAGMAs may take arguments (e.g., `PRAGMA table_info('users')`), and any action
    // PRAGMA (`wal_checkpoint`, `incremental_vacuum`, `optimize`, `shrink_memory`) is always Ddl.
    let is_action_pragma = matches!(
        pragma_name,
        "WAL_CHECKPOINT" | "INCREMENTAL_VACUUM" | "OPTIMIZE" | "SHRINK_MEMORY"
    );
    if is_action_pragma
        || (has_call_args && !READ_ONLY_SQLITE_PRAGMAS.contains(&pragma_name))
        || pragma_name.is_empty()
    {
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

fn classify_explain(
    sql: &str,
    non_ws: &[&crate::lexer::SqlToken],
    level: SafeModeLevel,
    dialect: SqlDialect,
) -> (StatementSafetyClass, String) {
    // Check for EXPLAIN ANALYZE / EXPLAIN (ANALYZE, ...) which ACTUALLY EXECUTES the inner statement!
    // Allow at most ONE option parenthesized block immediately after EXPLAIN (and never after
    // ANALYZE), so `EXPLAIN ANALYZE (WITH d AS (DELETE FROM users) SELECT * FROM d)` is NOT skipped!
    let mut is_analyze = false;
    let mut consumed_option_parens = false;
    let mut i = 1usize;

    while i < non_ws.len() {
        let word = non_ws[i].slice(sql).to_ascii_uppercase();
        if word == "(" && !is_analyze && !consumed_option_parens {
            // Check whether this parenthesized block is an EXPLAIN option list vs a parenthesized
            // inner query (`EXPLAIN (SELECT ...)`).
            let next_w = non_ws.get(i + 1).map(|t| t.slice(sql).to_ascii_uppercase());
            if matches!(
                next_w.as_deref(),
                Some("SELECT" | "WITH" | "VALUES" | "TABLE")
            ) {
                break;
            }
            consumed_option_parens = true;
            let mut depth = 1usize;
            i += 1;
            while i < non_ws.len() && depth > 0 {
                let ow = non_ws[i].slice(sql).to_ascii_uppercase();
                if ow == "(" {
                    depth += 1;
                } else if ow == ")" {
                    depth -= 1;
                } else if ow == "ANALYZE" || ow == "ANALYSE" {
                    // Respect `ANALYZE false` vs `ANALYZE` / `ANALYZE true` / `ANALYZE on` / `ANALYZE 1`.
                    let opt_val = non_ws.get(i + 1).map(|t| t.slice(sql).to_ascii_uppercase());
                    if !matches!(opt_val.as_deref(), Some("FALSE" | "OFF" | "0")) {
                        is_analyze = true;
                    }
                }
                i += 1;
            }
            continue;
        }
        if word == "ANALYZE" || word == "ANALYSE" {
            is_analyze = true;
            i += 1;
            continue;
        }
        if matches!(
            word.as_str(),
            "VERBOSE" | "COSTS" | "SETTINGS" | "BUFFERS" | "WAL" | "TIMING" | "SUMMARY" | "FORMAT"
        ) {
            i += 1;
            // Skip FORMAT argument (e.g. `FORMAT JSON`) if present.
            if word == "FORMAT" && i < non_ws.len() {
                i += 1;
            }
            continue;
        }
        break;
    }

    if !is_analyze {
        return (
            StatementSafetyClass::ReadOnly,
            "Read-only EXPLAIN plan".to_owned(),
        );
    }

    let Some(start_tok) = non_ws.get(i) else {
        return (
            StatementSafetyClass::Destructive,
            "EXPLAIN ANALYZE has unrecognized or empty inner statement (blocked fail-closed)"
                .to_owned(),
        );
    };
    let Some(mut inner_sql) = sql.get(start_tok.byte_start..) else {
        return (
            StatementSafetyClass::Destructive,
            "EXPLAIN ANALYZE inner statement could not be sliced (blocked fail-closed)".to_owned(),
        );
    };
    // Unwrap outer parentheses around parenthesized queries like `EXPLAIN ANALYZE (WITH d AS (DELETE ...) SELECT ...)`.
    loop {
        let trimmed = inner_sql.trim();
        if trimmed.starts_with('(')
            && trimmed.ends_with(')')
            && let Some(unwrapped) = trimmed.get(1..trimmed.len() - 1)
        {
            inner_sql = unwrapped;
            continue;
        }
        inner_sql = trimmed;
        break;
    }
    if inner_sql.is_empty() {
        return (
            StatementSafetyClass::Destructive,
            "EXPLAIN ANALYZE inner statement is empty (blocked fail-closed)".to_owned(),
        );
    }

    let inner = evaluate_single_statement(inner_sql, level, dialect);
    if inner.safety_class != StatementSafetyClass::ReadOnly {
        return (
            inner.safety_class,
            format!("EXPLAIN ANALYZE executes inner statement: {}", inner.reason),
        );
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
        let prev_is_dot = idx > 0
            && non_ws[idx - 1].kind == SqlTokenKind::Punctuation
            && non_ws[idx - 1].slice(sql) == ".";
        if prev_is_dot {
            continue;
        }
        let prev_upper = if idx > 0 {
            non_ws[idx - 1].slice(sql).to_ascii_uppercase()
        } else {
            String::new()
        };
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
            "INTO" if !matches!(prev_upper.as_str(), "INSERT" | "REPLACE" | "MERGE") => (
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
