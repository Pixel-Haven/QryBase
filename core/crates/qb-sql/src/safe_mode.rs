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

    // MySQL executes conditional comments (`/*!50000 ... */`, `/*M! ... */`) as live SQL, including
    // where string literals inside an active comment contain `*/` AND where an ignored higher-version
    // comment (`/*!99999 ' # */`) contains an unclosed quote/line-comment that MySQL skips at its
    // first `*/`. Evaluate raw SQL, bounded string-aware worklist unwrapping (branching on every
    // top-level swallowing comment), AND per-comment isolated unwrapping, taking the strictest class.
    if dialect == SqlDialect::Mysql {
        if let Some(worklist_strictest) = evaluate_mysql_worklist_exec_comments(sql, level)
            && class_rank(worklist_strictest.safety_class) > class_rank(strictest.safety_class)
        {
            strictest = SafeModeAssessment {
                safety_class: worklist_strictest.safety_class,
                action: worklist_strictest.action,
                reason: format!("MySQL executable comment: {}", worklist_strictest.reason),
            };
        }
        if strictest.safety_class != StatementSafetyClass::Destructive
            && let Some(isolated) = evaluate_mysql_isolated_exec_comments(sql, level)
            && class_rank(isolated.safety_class) > class_rank(strictest.safety_class)
        {
            strictest = SafeModeAssessment {
                safety_class: isolated.safety_class,
                action: isolated.action,
                reason: format!("MySQL executable comment: {}", isolated.reason),
            };
        }
    }

    strictest
}

/// Computes the MySQL / MariaDB executable-comment version prefix length starting at `start`
/// (immediately after `/*!` or `/*M!`), matching upstream `sql/sql_lex.cc`:
/// - Fewer than 5 leading ASCII digits -> `0` (unversioned executable comment, digits belong to SQL).
/// - Exactly 5 leading ASCII digits -> `5` (`Mmmrr`).
/// - 6+ leading ASCII digits:
///   - MariaDB (`/*M!` / `/*m!`): always `6` (`MMmmrr`).
///   - MySQL (`/*!`): `6` only when there are exactly 6 digits followed by ASCII whitespace/control,
///     `*/`, or EOF (MySQL 8.0.34+ 6-digit version); otherwise `5` (so `/*!500001where*/` leaves `1where`).
fn mysql_exec_version_prefix_len(bytes: &[u8], start: usize, is_mariadb: bool) -> usize {
    let len = bytes.len();
    let mut k = start;
    while k < len && bytes[k].is_ascii_digit() {
        k += 1;
    }
    let digits = k - start;
    if digits < 5 {
        return 0;
    }
    if digits == 5 {
        return 5;
    }
    if is_mariadb {
        return 6;
    }
    if digits == 6
        && (k >= len
            || bytes[k].is_ascii_whitespace()
            || bytes[k].is_ascii_control()
            || bytes[k] == 0x0B
            || (bytes[k] == b'*' && bytes.get(k + 1) == Some(&b'/')))
    {
        6
    } else {
        5
    }
}

fn mysql_exec_comment_body(comment_slice: &str) -> Option<&str> {
    let (rest, is_mariadb) = if let Some(r) = comment_slice.strip_prefix("/*!") {
        (r, false)
    } else {
        let r = comment_slice
            .strip_prefix("/*M!")
            .or_else(|| comment_slice.strip_prefix("/*m!"))?;
        (r, true)
    };
    let prefix_len = mysql_exec_version_prefix_len(rest.as_bytes(), 0, is_mariadb);
    let after_prefix = &rest[prefix_len..];
    Some(after_prefix.strip_suffix("*/").unwrap_or(after_prefix))
}

/// Returns `true` if a MySQL executable comment body ends with an unclosed quote/identifier or
/// a trailing line comment (`#`/`-- `) that could swallow subsequent SQL when globally unwrapped.
fn mysql_comment_body_can_swallow_following(body: &str) -> bool {
    let toks = tokenize(body, SqlDialect::Mysql);
    for tok in &toks {
        let s = tok.slice(body);
        match tok.kind {
            SqlTokenKind::StringLiteral
                if !crate::lexer::is_closed_string_literal(s, SqlDialect::Mysql) =>
            {
                return true;
            }
            SqlTokenKind::Identifier
                if (s.starts_with('"') || s.starts_with('`'))
                    && !crate::lexer::is_closed_quoted_identifier(s, SqlDialect::Mysql) =>
            {
                return true;
            }
            SqlTokenKind::Comment
                if (s.starts_with('#') || s.starts_with("--"))
                    && !body[tok.byte_end..].contains('\n') =>
            {
                return true;
            }
            SqlTokenKind::Comment
                if s.starts_with("/*")
                    && !crate::lexer::is_closed_block_comment(s, SqlDialect::Mysql) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

/// Returns `true` if a MySQL executable comment body can lexically swallow OR semantically
/// alter following SQL when unwrapped (e.g., unclosed quote/comment, `#`/`-- `, `;` statement
/// splits like `/*!99999 ; */`, `WHERE`, unbalanced parens, or any non-empty SQL token prefix).
fn mysql_comment_body_can_mask_following(body: &str) -> bool {
    if mysql_comment_body_can_swallow_following(body) {
        return true;
    }
    tokenize(body, SqlDialect::Mysql)
        .iter()
        .any(|t| !matches!(t.kind, SqlTokenKind::Whitespace | SqlTokenKind::Comment))
}

/// Pass 3 for MySQL conditional comments: evaluates non-nested comment tokens individually so an
/// ignored version/MariaDB comment containing `'`, `#`, `-- `, `EXPLAIN`, `WHERE`, `(`, `.`, or
/// arbitrary prefix tokens cannot mask subsequent executable comments or trailing SQL.
fn evaluate_mysql_isolated_exec_comments(
    sql: &str,
    level: SafeModeLevel,
) -> Option<SafeModeAssessment> {
    if !sql.contains("/*!") && !sql.contains("/*M!") && !sql.contains("/*m!") {
        return None;
    }
    const MAX_OMITTED_SUFFIXES: usize = 16;
    let tokens = tokenize(sql, SqlDialect::Mysql);
    let mut last_exec_start = 0usize;
    for tok in &tokens {
        if tok.kind == SqlTokenKind::Comment && mysql_exec_comment_body(tok.slice(sql)).is_some() {
            last_exec_start = tok.byte_start;
        }
    }

    let mut reassembled = String::with_capacity(sql.len() + 16);
    let mut strictest: Option<SafeModeAssessment> = None;
    let mut found_exec = false;
    let mut omitted_suffix_starts = Vec::new();
    let mut suffix_budget_exhausted = false;

    for tok in &tokens {
        let slice = tok.slice(sql);
        if tok.kind == SqlTokenKind::Comment
            && let Some(body) = mysql_exec_comment_body(slice)
        {
            found_exec = true;
            // Always evaluate each executable comment body standalone so omitting a masking
            // comment can never hide a mutation inside that comment itself.
            let body_assess = evaluate_sql_stream(body, level, SqlDialect::Mysql);
            if strictest.as_ref().is_none_or(|cur| {
                class_rank(body_assess.safety_class) > class_rank(cur.safety_class)
            }) {
                strictest = Some(body_assess);
            }
            if strictest
                .as_ref()
                .is_some_and(|cur| cur.safety_class == StatementSafetyClass::Destructive)
            {
                return strictest;
            }
            if mysql_comment_body_can_mask_following(body) {
                reassembled.push(' ');
                if tok.byte_end <= last_exec_start {
                    let after_trimmed = sql.get(tok.byte_end..).unwrap_or("").trim_start();
                    let separated_by_semi =
                        after_trimmed.is_empty() || after_trimmed.starts_with(';');
                    if mysql_comment_body_can_swallow_following(body) || !separated_by_semi {
                        if omitted_suffix_starts.len() < MAX_OMITTED_SUFFIXES {
                            omitted_suffix_starts.push(tok.byte_end);
                        } else {
                            suffix_budget_exhausted = true;
                        }
                    }
                }
            } else {
                reassembled.push(' ');
                reassembled.push_str(body);
                reassembled.push(' ');
            }
            continue;
        }
        reassembled.push_str(slice);
    }

    if !found_exec {
        return None;
    }

    let combined = evaluate_sql_stream(&reassembled, level, SqlDialect::Mysql);
    if strictest
        .as_ref()
        .is_none_or(|cur| class_rank(combined.safety_class) > class_rank(cur.safety_class))
    {
        strictest = Some(combined);
    }
    if strictest
        .as_ref()
        .is_some_and(|cur| cur.safety_class == StatementSafetyClass::Destructive)
    {
        return strictest;
    }

    // Also run string-aware unwrapping on bounded suffixes after omitted ignored-version comments
    // so combined traps like `SELECT 1 /*!99999 ' */ /*!50000 SELECT '*/'; DROP TABLE users */` are caught.
    for suffix_start in omitted_suffix_starts {
        if let Some(suffix) = sql.get(suffix_start..)
            && let Some(unwrapped_suffix) = unwrap_mysql_executable_comments(suffix)
        {
            let cand = evaluate_sql_stream(&unwrapped_suffix, level, SqlDialect::Mysql);
            if strictest
                .as_ref()
                .is_none_or(|cur| class_rank(cand.safety_class) > class_rank(cur.safety_class))
            {
                strictest = Some(cand);
            }
            if strictest
                .as_ref()
                .is_some_and(|cur| cur.safety_class == StatementSafetyClass::Destructive)
            {
                return strictest;
            }
        }
    }

    if suffix_budget_exhausted
        && strictest
            .as_ref()
            .is_none_or(|cur| cur.safety_class != StatementSafetyClass::Destructive)
    {
        return Some(make_assessment(
            StatementSafetyClass::Destructive,
            "MySQL executable comment suffix analysis limit exceeded (blocked fail-closed)"
                .to_owned(),
            level,
        ));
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

struct MysqlUnwrapResult {
    unwrapped: String,
    ignored_branches: Vec<String>,
    budget_exhausted: bool,
}

/// Fast O(N) linear greedy pass for MySQL executable comments: cleanly unwraps self-closing active
/// comments like `/*!50000 '*/' */`, while skipping any top-level comment whose string-aware body
/// would swallow subsequent SQL (or, when `skip_masking` is true, any clean non-quote-shifting
/// comment that could semantically downgrade following SQL). Caps total non-advancing rescan work
/// and returns `(unwrapped, budget_exhausted)` so pathological inputs run in O(N) and fail closed.
fn unwrap_mysql_greedy_skip_swallowing(sql: &str, skip_masking: bool) -> Option<(String, bool)> {
    if !sql.contains("/*!") && !sql.contains("/*M!") && !sql.contains("/*m!") {
        return None;
    }
    let bytes = sql.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len + 8);
    let mut i = 0usize;
    let mut changed = false;
    let mut cached_next_nl: Option<usize> = sql.find('\n');
    let mut rescan_steps = 0usize;
    let max_rescan_steps = len.saturating_mul(2).max(4096);
    let mut budget_exhausted = false;

    while i < len {
        if let Some(nl) = cached_next_nl
            && nl < i
        {
            cached_next_nl = sql.get(i..).and_then(|s| s.find('\n')).map(|rel| i + rel);
        }
        let b = bytes[i];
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
        let opener_len = if b == b'/' && i + 2 < len && bytes[i + 1] == b'*' && bytes[i + 2] == b'!'
        {
            3
        } else if b == b'/'
            && i + 3 < len
            && bytes[i + 1] == b'*'
            && (bytes[i + 2] == b'M' || bytes[i + 2] == b'm')
            && bytes[i + 3] == b'!'
        {
            4
        } else {
            0
        };
        if opener_len > 0 {
            let is_mariadb = opener_len == 4;
            let digits_start = i + opener_len;
            let body_start =
                digits_start + mysql_exec_version_prefix_len(bytes, digits_start, is_mariadb);
            // Scan string-aware from `body_start` to see if this executable comment closes cleanly.
            let mut j = body_start;
            let mut emit_end = body_start;
            let mut close_after = len;
            let mut closed_cleanly = false;
            let mut inner_steps = 0usize;
            while j < len && !budget_exhausted {
                inner_steps += 1;
                if rescan_steps.saturating_add(inner_steps) > max_rescan_steps {
                    budget_exhausted = true;
                    break;
                }
                let bj = bytes[j];
                if bj == b'\'' || bj == b'"' {
                    let quote = bj;
                    j += 1;
                    let mut quote_closed = false;
                    while j < len {
                        inner_steps += 1;
                        if rescan_steps.saturating_add(inner_steps) > max_rescan_steps {
                            budget_exhausted = true;
                            break;
                        }
                        if bytes[j] == b'\\' && j + 1 < len {
                            let step = sql
                                .get(j + 1..)
                                .and_then(|s| s.chars().next())
                                .map_or(1, char::len_utf8);
                            j += 1 + step;
                            continue;
                        }
                        if bytes[j] == quote {
                            j += 1;
                            if j < len && bytes[j] == quote {
                                j += 1;
                                continue;
                            }
                            quote_closed = true;
                            break;
                        }
                        j += 1;
                    }
                    if !quote_closed {
                        break;
                    }
                    continue;
                }
                if bj == b'`' {
                    j += 1;
                    let mut quote_closed = false;
                    while j < len {
                        inner_steps += 1;
                        if rescan_steps.saturating_add(inner_steps) > max_rescan_steps {
                            budget_exhausted = true;
                            break;
                        }
                        if bytes[j] == b'`' {
                            j += 1;
                            if j < len && bytes[j] == b'`' {
                                j += 1;
                                continue;
                            }
                            quote_closed = true;
                            break;
                        }
                        j += 1;
                    }
                    if !quote_closed {
                        break;
                    }
                    continue;
                }
                if bj == b'#'
                    || (bj == b'-'
                        && j + 1 < len
                        && bytes[j + 1] == b'-'
                        && (j + 2 == len
                            || bytes[j + 2].is_ascii_whitespace()
                            || bytes[j + 2].is_ascii_control()
                            || bytes[j + 2] == 0x0B))
                {
                    match cached_next_nl {
                        None => break,
                        Some(nl) if nl >= j => {
                            j = nl + 1;
                            continue;
                        }
                        Some(_) => {
                            while j < len && bytes[j] != b'\n' {
                                inner_steps += 1;
                                if rescan_steps.saturating_add(inner_steps) > max_rescan_steps {
                                    budget_exhausted = true;
                                    break;
                                }
                                j += 1;
                            }
                            if budget_exhausted || j >= len {
                                break;
                            }
                            j += 1;
                            continue;
                        }
                    }
                }
                if bj == b'/' && j + 1 < len && bytes[j + 1] == b'*' {
                    if bytes.get(j + 2) == Some(&b'+') {
                        // Optimizer hint `/*+ ... */` inside `/*! ... */` does not terminate the outer block.
                        j += 3;
                        let mut hint_closed = false;
                        while j < len {
                            inner_steps += 1;
                            if rescan_steps.saturating_add(inner_steps) > max_rescan_steps {
                                budget_exhausted = true;
                                break;
                            }
                            if bytes[j] == b'*' && j + 1 < len && bytes[j + 1] == b'/' {
                                j += 2;
                                hint_closed = true;
                                break;
                            }
                            j += 1;
                        }
                        if !hint_closed {
                            break;
                        }
                        continue;
                    }
                    let is_nested_exec = bytes.get(j + 2) == Some(&b'!')
                        || (matches!(bytes.get(j + 2), Some(b'M' | b'm'))
                            && bytes.get(j + 3) == Some(&b'!'));
                    if is_nested_exec {
                        // Emit prefix up to the nested executable comment and let the outer loop handle it cleanly.
                        emit_end = j;
                        close_after = j;
                        closed_cleanly = true;
                        break;
                    }
                    // MySQL discards non-hint `/* ... */` inside `/*!` and exits executable-comment mode at its `*/`.
                    emit_end = j;
                    let mut k = j + 2;
                    while k < len {
                        inner_steps += 1;
                        if rescan_steps.saturating_add(inner_steps) > max_rescan_steps {
                            budget_exhausted = true;
                            break;
                        }
                        if bytes[k] == b'*' && k + 1 < len && bytes[k + 1] == b'/' {
                            close_after = k + 2;
                            closed_cleanly = true;
                            break;
                        }
                        k += 1;
                    }
                    break;
                }
                if bj == b'*' && j + 1 < len && bytes[j + 1] == b'/' {
                    emit_end = j;
                    close_after = j + 2;
                    closed_cleanly = true;
                    break;
                }
                if let Some(ch) = sql.get(j..).and_then(|s| s.chars().next()) {
                    j += ch.len_utf8();
                } else {
                    j += 1;
                }
            }
            if !closed_cleanly {
                rescan_steps = rescan_steps.saturating_add(inner_steps);
            }

            changed = true;
            if closed_cleanly {
                out.push(' ');
                if let Some(seg) = sql.get(body_start..emit_end)
                    && !(skip_masking
                        && !seg.contains("*/")
                        && mysql_comment_body_can_mask_following(seg))
                {
                    out.push_str(seg);
                }
                out.push(' ');
                i = close_after;
            } else if let Some(rel_close) = sql.get(body_start..).and_then(|t| t.find("*/")) {
                // Skip swallowing comment up to its first raw `*/` (server-ignored semantics).
                out.push(' ');
                i = body_start + rel_close + 2;
            } else {
                out.push(' ');
                if let Some(seg) = sql.get(body_start..) {
                    out.push_str(seg);
                }
                i = len;
            }
            continue;
        }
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
        if let Some(ch) = sql.get(i..).and_then(|s| s.chars().next()) {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            i += 1;
        }
    }

    changed.then_some((out, budget_exhausted))
}

/// Bounded string-aware worklist over MySQL executable comments: whenever a top-level `/*!` or
/// `/*M!` opener's raw body up to its first `*/` could swallow following SQL if unwrapped, branch
/// BOTH into the active unwrapped path and into the server-ignored path so combined traps like
/// `SELECT (/*!50000 SELECT '*/' */) /*!99999 SELECT ' # */ ; DROP TABLE users` are always caught.
/// Fails closed to `Destructive` if the branching budget is exhausted before confirming safety.
fn evaluate_mysql_worklist_exec_comments(
    sql: &str,
    level: SafeModeLevel,
) -> Option<SafeModeAssessment> {
    if !sql.contains("/*!") && !sql.contains("/*M!") && !sql.contains("/*m!") {
        return None;
    }
    const MAX_STATES: usize = 64;
    let mut strictest: Option<SafeModeAssessment> = None;
    let mut budget_exhausted = false;

    for skip_masking in [false, true] {
        if let Some((greedy, greedy_exhausted)) =
            unwrap_mysql_greedy_skip_swallowing(sql, skip_masking)
        {
            if greedy_exhausted {
                budget_exhausted = true;
            }
            let greedy_cand = evaluate_sql_stream(&greedy, level, SqlDialect::Mysql);
            if greedy_cand.safety_class == StatementSafetyClass::Destructive {
                return Some(greedy_cand);
            }
            if strictest.as_ref().is_none_or(|cur| {
                class_rank(greedy_cand.safety_class) > class_rank(cur.safety_class)
            }) {
                strictest = Some(greedy_cand);
            }
        }
    }

    let mut queue = std::collections::VecDeque::new();
    let mut seen = std::collections::HashSet::new();

    queue.push_back(sql.to_owned());
    seen.insert(sql.to_owned());

    let mut visited = 0usize;
    while let Some(current) = queue.pop_front() {
        if visited >= MAX_STATES {
            budget_exhausted = true;
            break;
        }
        visited += 1;

        if visited > 1 {
            let raw_cand = evaluate_sql_stream(&current, level, SqlDialect::Mysql);
            if strictest
                .as_ref()
                .is_none_or(|cur| class_rank(raw_cand.safety_class) > class_rank(cur.safety_class))
            {
                strictest = Some(raw_cand);
            }
            if strictest
                .as_ref()
                .is_some_and(|cur| cur.safety_class == StatementSafetyClass::Destructive)
            {
                break;
            }
        }

        let Some(res) = unwrap_mysql_executable_comments_with_branches(&current) else {
            continue;
        };
        if res.budget_exhausted {
            budget_exhausted = true;
        }
        let cand = evaluate_sql_stream(&res.unwrapped, level, SqlDialect::Mysql);
        if strictest
            .as_ref()
            .is_none_or(|cur| class_rank(cand.safety_class) > class_rank(cur.safety_class))
        {
            strictest = Some(cand);
        }
        if strictest
            .as_ref()
            .is_some_and(|cur| cur.safety_class == StatementSafetyClass::Destructive)
        {
            break;
        }
        for branch in res.ignored_branches {
            if seen.contains(&branch) {
                continue;
            }
            if seen.len() >= MAX_STATES {
                budget_exhausted = true;
                continue;
            }
            seen.insert(branch.clone());
            queue.push_back(branch);
        }
    }

    if budget_exhausted
        && strictest
            .as_ref()
            .is_none_or(|cur| cur.safety_class != StatementSafetyClass::Destructive)
    {
        return Some(make_assessment(
            StatementSafetyClass::Destructive,
            "MySQL executable comment branch limit exceeded (blocked fail-closed)".to_owned(),
            level,
        ));
    }

    strictest
}

fn unwrap_mysql_executable_comments(sql: &str) -> Option<String> {
    unwrap_mysql_executable_comments_with_branches(sql).map(|r| r.unwrapped)
}

/// Unwrap MySQL/MariaDB executable comments (`/*!` / `/*!50000` / `/*M!` / `/*M!100007` ... `*/`)
/// into live SQL while respecting single-quoted, double-quoted, and backtick-quoted spans (with
/// MySQL `\` escapes) so a `*/` inside a string literal does NOT prematurely terminate an active
/// executable comment, and collect server-ignored branches for top-level swallowing comments.
fn unwrap_mysql_executable_comments_with_branches(sql: &str) -> Option<MysqlUnwrapResult> {
    if !sql.contains("/*!") && !sql.contains("/*M!") && !sql.contains("/*m!") {
        return None;
    }
    let bytes = sql.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len + 8);
    let mut ignored_branches = Vec::new();
    let mut budget_exhausted = false;
    let mut i = 0usize;
    let mut exec_depth = 0usize;
    let mut changed = false;
    let mut cached_next_close: Option<usize> = sql.find("*/");
    let mut branch_scan_bytes = 0usize;
    let max_branch_scan_bytes = len.saturating_mul(4).max(4096);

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
            // MySQL terminates `#` and `-- ` line comments only at `\n` (not bare `\r`).
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            if let Some(seg) = sql.get(start..i) {
                out.push_str(seg);
            }
            continue;
        }
        // MySQL/MariaDB executable comment openers `/*!`, `/*!50000`, `/*M!`, `/*m!`, `/*M!100007`.
        let opener_len = if b == b'/' && i + 2 < len && bytes[i + 1] == b'*' && bytes[i + 2] == b'!'
        {
            3
        } else if b == b'/'
            && i + 3 < len
            && bytes[i + 1] == b'*'
            && (bytes[i + 2] == b'M' || bytes[i + 2] == b'm')
            && bytes[i + 3] == b'!'
        {
            4
        } else {
            0
        };
        if opener_len > 0 {
            let is_mariadb = opener_len == 4;
            let digits_start = i + opener_len;
            let prefix_len = mysql_exec_version_prefix_len(bytes, digits_start, is_mariadb);
            let has_mariadb_6digit_alt = !is_mariadb
                && prefix_len == 5
                && bytes.get(digits_start + 5).is_some_and(u8::is_ascii_digit);
            i = digits_start + prefix_len;
            if has_mariadb_6digit_alt && !budget_exhausted {
                if ignored_branches.len() < 16 {
                    if let Some(rest_after_6) = sql.get(digits_start + 6..) {
                        let mut branch = String::with_capacity(out.len() + 5 + rest_after_6.len());
                        branch.push_str(&out);
                        branch.push_str(" /*! ");
                        branch.push_str(rest_after_6);
                        ignored_branches.push(branch);
                    }
                } else {
                    budget_exhausted = true;
                }
            }
            if let Some(pos) = cached_next_close
                && pos < i
            {
                cached_next_close = sql.get(i..).and_then(|s| s.find("*/")).map(|rel| i + rel);
            }
            if !budget_exhausted
                && let Some(abs_close) = cached_next_close
                && let Some(raw_body) = sql.get(i..abs_close)
                && let Some(after_close) = sql.get(abs_close + 2..)
            {
                branch_scan_bytes = branch_scan_bytes.saturating_add(raw_body.len());
                if branch_scan_bytes > max_branch_scan_bytes {
                    budget_exhausted = true;
                } else {
                    let after_trimmed = after_close.trim_start();
                    let has_following_in_stmt =
                        !after_trimmed.is_empty() && !after_trimmed.starts_with(';');
                    let body_has_where = tokenize(raw_body, SqlDialect::Mysql).iter().any(|t| {
                        t.kind == SqlTokenKind::Keyword
                            && t.slice(raw_body).eq_ignore_ascii_case("WHERE")
                    });
                    let should_branch = mysql_comment_body_can_swallow_following(raw_body)
                        || body_has_where
                        || (has_following_in_stmt
                            && mysql_comment_body_can_mask_following(raw_body));
                    if should_branch {
                        if ignored_branches.len() < 16 {
                            let mut branch =
                                String::with_capacity(out.len() + 1 + after_close.len());
                            branch.push_str(&out);
                            branch.push(' ');
                            branch.push_str(after_close);
                            ignored_branches.push(branch);
                        } else {
                            budget_exhausted = true;
                        }
                    }
                }
            }
            out.push(' ');
            exec_depth += 1;
            changed = true;
            continue;
        }
        // Regular non-executable block comment `/* ... */` (non-nested in MySQL; non-hint `/* ... */`
        // inside an active `/*!` comment resets executable-comment mode at its closing `*/`).
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            let start = i;
            let is_hint = bytes.get(i + 2) == Some(&b'+');
            i += 2;
            while i < len {
                if bytes[i] == b'*' && i + 1 < len && bytes[i + 1] == b'/' {
                    i += 2;
                    break;
                }
                i += 1;
            }
            if exec_depth > 0 && !is_hint {
                exec_depth = 0;
                out.push(' ');
            } else if let Some(seg) = sql.get(start..i) {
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

    changed.then_some(MysqlUnwrapResult {
        unwrapped: out,
        ignored_branches,
        budget_exhausted,
    })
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
        | "DBSIZE" | "TIME" | "ROLE" | "SELECT" | "KEYS" | "RANDOMKEY" | "OBJECT" | "COMMAND" => (
            StatementSafetyClass::ReadOnly,
            format!("Read-only Redis command {cmd}"),
        ),
        "MEMORY"
            if matches!(
                sub.as_deref(),
                Some("USAGE" | "STATS" | "DOCTOR" | "MALLOC-STATS" | "HELP")
            ) =>
        {
            (
                StatementSafetyClass::ReadOnly,
                "Read-only Redis MEMORY inspection".to_owned(),
            )
        }
        "FUNCTION" if matches!(sub.as_deref(), Some("LIST" | "STATS" | "DUMP" | "HELP")) => (
            StatementSafetyClass::ReadOnly,
            "Read-only Redis FUNCTION inspection".to_owned(),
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
        | "EVAL_RO" | "EVALSHA_RO" | "FCALL" | "FCALL_RO" | "FUNCTION" | "CONFIG" | "DEBUG"
        | "SLAVEOF" | "REPLICAOF" | "MIGRATE" | "RESTORE" | "RENAME" | "RENAMENX" | "SCRIPT"
        | "MODULE" | "ACL" => (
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

/// Evaluate an Apache Kafka console command against [`SafeModeLevel`].
#[must_use]
pub fn evaluate_kafka_safe_mode(command: &str, level: SafeModeLevel) -> SafeModeAssessment {
    let mut words = Vec::new();
    for line in command.lines() {
        let stripped = line
            .split("--")
            .next()
            .unwrap_or("")
            .split('#')
            .next()
            .unwrap_or("")
            .trim();
        if stripped.is_empty() {
            continue;
        }
        for w in stripped.split_whitespace() {
            words.push(w.trim_matches(';').to_ascii_uppercase());
            if words.len() >= 2 {
                break;
            }
        }
        if !words.is_empty() {
            break;
        }
    }

    let Some(cmd) = words.first().map(String::as_str) else {
        return make_assessment(
            StatementSafetyClass::ReadOnly,
            "Empty Kafka command".to_owned(),
            level,
        );
    };
    let sub = words.get(1).map(String::as_str);

    let (safety_class, reason) = match cmd {
        "" | "TOPICS" | "BROKERS" | "CLUSTER" | "INFO" | "GROUPS" | "LIST" | "SHOW"
        | "DESCRIBE" | "DESC" | "OFFSETS" | "CONSUME" | "FETCH" | "PEEK" | "SELECT" => (
            StatementSafetyClass::ReadOnly,
            format!("Read-only Kafka command {cmd}"),
        ),
        "DELETE" | "DROP" => (
            StatementSafetyClass::Destructive,
            format!(
                "Destructive Kafka command {cmd}{}",
                sub.map_or(String::new(), |s| format!(" {s}"))
            ),
        ),
        "PRODUCE" | "PUBLISH" | "CREATE" => (
            StatementSafetyClass::MutatingWithWhere,
            format!(
                "Mutating Kafka command {cmd}{}",
                sub.map_or(String::new(), |s| format!(" {s}"))
            ),
        ),
        _ => (
            StatementSafetyClass::MutatingWithWhere,
            format!("Unrecognized Kafka command {cmd} treated as mutating"),
        ),
    };

    make_assessment(safety_class, reason, level)
}

const MAX_EXPLAIN_DEPTH: usize = 8;

fn evaluate_single_statement(
    sql: &str,
    level: SafeModeLevel,
    dialect: SqlDialect,
) -> SafeModeAssessment {
    evaluate_single_statement_depth(sql, level, dialect, 0)
}

fn evaluate_single_statement_depth(
    sql: &str,
    level: SafeModeLevel,
    dialect: SqlDialect,
    explain_depth: usize,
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
                    let cand = evaluate_single_statement_depth(seg, level, dialect, explain_depth);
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
            let cand = evaluate_single_statement_depth(seg, level, dialect, explain_depth);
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
    let has_where = has_where_in_same_scope(sql, &non_ws, 0, dialect);
    let has_assignment = non_ws
        .iter()
        .any(|t| t.kind == SqlTokenKind::Operator && matches!(t.slice(sql), "=" | "=="));

    let (mut safety_class, mut reason) = match first {
        "" => (StatementSafetyClass::ReadOnly, "Read-only query".to_owned()),
        "SHOW" | "VALUES" if dialect != SqlDialect::Mssql => {
            if has_select_into_or_outfile(sql, &non_ws) {
                (
                    StatementSafetyClass::Ddl,
                    format!("{first} ... INTO / OUTFILE creates a table or writes server files"),
                )
            } else if first == "VALUES"
                && dialect == SqlDialect::Sqlite
                && has_mutating_sqlite_pragma_tvf(sql, &non_ws)
            {
                (
                    StatementSafetyClass::Ddl,
                    "Mutating SQLite pragma_* table-valued function modifies database state"
                        .to_owned(),
                )
            } else {
                (StatementSafetyClass::ReadOnly, "Read-only query".to_owned())
            }
        }
        "DESCRIBE" | "DESC" if dialect != SqlDialect::Mssql => {
            if dialect == SqlDialect::Mysql
                && matches!(
                    words.get(1).map(String::as_str),
                    Some("ANALYZE" | "ANALYSE" | "FORMAT" | "(")
                )
            {
                classify_explain(sql, &non_ws, level, dialect, explain_depth)
            } else if has_select_into_or_outfile(sql, &non_ws) {
                (
                    StatementSafetyClass::Ddl,
                    format!("{first} ... INTO / OUTFILE writes server files"),
                )
            } else {
                (StatementSafetyClass::ReadOnly, "Read-only query".to_owned())
            }
        }
        "SELECT" => {
            if has_select_into_or_outfile(sql, &non_ws) {
                (
                    StatementSafetyClass::Ddl,
                    "SELECT INTO / OUTFILE creates a table or writes server files".to_owned(),
                )
            } else if dialect == SqlDialect::Sqlite && has_mutating_sqlite_pragma_tvf(sql, &non_ws)
            {
                (
                    StatementSafetyClass::Ddl,
                    "Mutating SQLite pragma_* table-valued function modifies database state"
                        .to_owned(),
                )
            } else {
                (StatementSafetyClass::ReadOnly, "Read-only query".to_owned())
            }
        }
        "EXPLAIN" if dialect != SqlDialect::Mssql => {
            classify_explain(sql, &non_ws, level, dialect, explain_depth)
        }
        "(" => classify_parenthesized_query(sql, &non_ws, level, dialect, explain_depth),
        "ANALYZE" | "ANALYSE" if dialect == SqlDialect::Mysql => {
            // MariaDB supports `ANALYZE [FORMAT=JSON] <stmt>` (which executes the inner statement
            // just like EXPLAIN ANALYZE), whereas `ANALYZE [NO_WRITE_TO_BINLOG|LOCAL] TABLE ...`
            // updates index statistics.
            let is_analyze_table = matches!(
                words.get(1).map(String::as_str),
                Some("TABLE" | "LOCAL" | "NO_WRITE_TO_BINLOG") | None
            );
            if is_analyze_table {
                (
                    StatementSafetyClass::MutatingWithWhere,
                    format!("Statement {first} may modify database state"),
                )
            } else {
                classify_explain(sql, &non_ws, level, dialect, explain_depth)
            }
        }
        "PRAGMA" if matches!(dialect, SqlDialect::Sqlite | SqlDialect::Duckdb) => {
            classify_pragma(&words, has_assignment, dialect)
        }
        "WITH" => {
            let (cte_class, cte_reason) = classify_cte(sql, &non_ws, dialect);
            if cte_class == StatementSafetyClass::ReadOnly
                && dialect == SqlDialect::Sqlite
                && has_mutating_sqlite_pragma_tvf(sql, &non_ws)
            {
                (
                    StatementSafetyClass::Ddl,
                    "Mutating SQLite pragma_* table-valued function modifies database state"
                        .to_owned(),
                )
            } else {
                (cte_class, cte_reason)
            }
        }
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
                let mut res = (
                    StatementSafetyClass::Ddl,
                    "COPY imports or exports bulk server-side data".to_owned(),
                );
                if non_ws
                    .get(1)
                    .is_some_and(|t| t.kind == SqlTokenKind::Punctuation && t.slice(sql) == "(")
                {
                    if explain_depth >= MAX_EXPLAIN_DEPTH {
                        res = (
                            StatementSafetyClass::Destructive,
                            "COPY query nesting depth limit exceeded (blocked fail-closed)"
                                .to_owned(),
                        );
                    } else {
                        let mut d = 0usize;
                        let mut close_idx: Option<usize> = None;
                        for (pos, tok) in non_ws.iter().enumerate().skip(1) {
                            if tok.kind == SqlTokenKind::Punctuation {
                                let s = tok.slice(sql);
                                if s == "(" {
                                    d += 1;
                                } else if s == ")" {
                                    d = d.saturating_sub(1);
                                    if d == 0 {
                                        close_idx = Some(pos);
                                        break;
                                    }
                                }
                            }
                        }
                        let inner_tokens = match close_idx {
                            Some(c) => &non_ws[2..c],
                            None => &non_ws[2..],
                        };
                        if let (Some(first_tok), Some(last_tok)) =
                            (inner_tokens.first(), inner_tokens.last())
                            && let Some(inner_sql) =
                                sql.get(first_tok.byte_start..last_tok.byte_end)
                        {
                            let inner = evaluate_single_statement_depth(
                                inner_sql,
                                level,
                                dialect,
                                explain_depth + 1,
                            );
                            if class_rank(inner.safety_class) > class_rank(res.0) {
                                res = (
                                    inner.safety_class,
                                    format!(
                                        "COPY query executes inner statement: {}",
                                        inner.reason
                                    ),
                                );
                            }
                        }
                    }
                }
                res
            }
        }
        "CREATE" => {
            let mut res = (
                StatementSafetyClass::Ddl,
                "CREATE modifies database schema or permissions".to_owned(),
            );
            // Inspect `CREATE [GLOBAL|LOCAL] [TEMP|TEMPORARY|UNLOGGED] TABLE ... AS <query>` so
            // PostgreSQL data-modifying CTEs inside CTAS escalate past `Ddl` to `Destructive` or
            // `MutatingWithoutWhere`.
            let mut depth = 0usize;
            let mut saw_table = false;
            for (idx, tok) in non_ws.iter().enumerate().skip(1) {
                let s = tok.slice(sql);
                if tok.kind == SqlTokenKind::Punctuation {
                    if s == "(" {
                        depth += 1;
                    } else if s == ")" {
                        depth = depth.saturating_sub(1);
                    }
                    continue;
                }
                if depth == 0
                    && tok.kind == SqlTokenKind::Keyword
                    && !preceded_by_qualifier_dot(sql, &non_ws, idx)
                {
                    if s.eq_ignore_ascii_case("TABLE") && !saw_table {
                        saw_table = true;
                    } else if s.eq_ignore_ascii_case("AS") && saw_table {
                        if explain_depth >= MAX_EXPLAIN_DEPTH {
                            res = (
                                StatementSafetyClass::Destructive,
                                "CREATE TABLE AS nesting depth limit exceeded (blocked fail-closed)"
                                    .to_owned(),
                            );
                        } else if let Some(query_tokens) = non_ws.get(idx + 1..)
                            && let (Some(first_tok), Some(last_tok)) =
                                (query_tokens.first(), query_tokens.last())
                            && let Some(query_sql) =
                                sql.get(first_tok.byte_start..last_tok.byte_end)
                        {
                            let inner = evaluate_single_statement_depth(
                                query_sql,
                                level,
                                dialect,
                                explain_depth + 1,
                            );
                            if class_rank(inner.safety_class) > class_rank(res.0) {
                                res = (
                                    inner.safety_class,
                                    format!(
                                        "CREATE TABLE AS executes inner statement: {}",
                                        inner.reason
                                    ),
                                );
                            }
                        }
                        break;
                    }
                }
            }
            res
        }
        "ALTER" | "GRANT" | "REVOKE" | "RENAME" | "ATTACH" | "DETACH" | "VACUUM" | "REINDEX"
        | "CLUSTER" | "DISCARD" => (
            StatementSafetyClass::Ddl,
            format!("{first} modifies database schema or permissions"),
        ),
        _ => (
            StatementSafetyClass::MutatingWithWhere,
            format!("Statement {first} may modify database state"),
        ),
    };

    // In T-SQL (MSSQL), statements do not require semicolons between them (`SELECT 1\nDROP TABLE u`
    // or `INSERT INTO audit VALUES (1)\nDROP TABLE u`). Always scan top-level non-dot-qualified
    // keywords and escalate if a higher-risk embedded statement is present.
    if dialect == SqlDialect::Mssql
        && let Some((esc_class, esc_reason)) = scan_mssql_embedded_statements(sql, &non_ws)
        && class_rank(esc_class) > class_rank(safety_class)
    {
        safety_class = esc_class;
        reason = esc_reason;
    }

    make_assessment(safety_class, reason, level)
}

fn has_mutating_sqlite_pragma_tvf(sql: &str, non_ws: &[&crate::lexer::SqlToken]) -> bool {
    for (idx, tok) in non_ws.iter().enumerate() {
        let is_ident_like = matches!(tok.kind, SqlTokenKind::Identifier | SqlTokenKind::Keyword);
        // SQLite accepts single-quoted TVF names in FROM/JOIN clauses (e.g. `FROM 'pragma_optimize'(...)`).
        let is_tvf_string = tok.kind == SqlTokenKind::StringLiteral && {
            let prev_allows_table = idx > 0 && {
                let prev = non_ws[idx - 1];
                let ps = prev.slice(sql);
                ps == ","
                    || ps == "."
                    || ps == "("
                    || ps.eq_ignore_ascii_case("FROM")
                    || ps.eq_ignore_ascii_case("JOIN")
            };
            let next_is_lparen = non_ws
                .get(idx + 1)
                .is_some_and(|t| t.kind == SqlTokenKind::Punctuation && t.slice(sql) == "(");
            prev_allows_table || next_is_lparen
        };
        if is_ident_like || is_tvf_string {
            let clean = tok
                .slice(sql)
                .trim_matches(['"', '`', '[', ']', '\''])
                .to_ascii_uppercase();
            if matches!(
                clean.as_str(),
                "PRAGMA_OPTIMIZE"
                    | "PRAGMA_WAL_CHECKPOINT"
                    | "PRAGMA_INCREMENTAL_VACUUM"
                    | "PRAGMA_SHRINK_MEMORY"
            ) {
                return true;
            }
        }
    }
    false
}

/// Returns `true` iff `non_ws[idx - 1]` is an identifier-qualifier `.` (preceded by an identifier,
/// keyword, parameter like `$1.where`, closing `)`/`]`/`}` of a composite expression, DuckDB
/// struct, or ClickHouse `{name:Type}` query parameter like `{db:Identifier}.where`, or a chained
/// ClickHouse tuple index `.1.where`, never a standalone numeric literal like `1.`).
fn preceded_by_qualifier_dot(sql: &str, non_ws: &[&crate::lexer::SqlToken], idx: usize) -> bool {
    idx >= 2
        && non_ws[idx - 1].kind == SqlTokenKind::Punctuation
        && non_ws[idx - 1].slice(sql) == "."
        && (matches!(
            non_ws[idx - 2].kind,
            SqlTokenKind::Identifier | SqlTokenKind::Keyword | SqlTokenKind::Parameter
        ) || (matches!(
            non_ws[idx - 2].kind,
            SqlTokenKind::Punctuation | SqlTokenKind::Operator
        ) && matches!(non_ws[idx - 2].slice(sql), ")" | "]" | "}"))
            || (non_ws[idx - 2].kind == SqlTokenKind::NumberLiteral
                && idx >= 3
                && non_ws[idx - 3].kind == SqlTokenKind::Punctuation
                && non_ws[idx - 3].slice(sql) == "."))
}

fn scan_mssql_embedded_statements(
    sql: &str,
    non_ws: &[&crate::lexer::SqlToken],
) -> Option<(StatementSafetyClass, String)> {
    let mut depth = 0usize;
    let mut case_depth = 0usize;
    let mut in_select_stmt = false;
    let mut fetch_scan_budget = non_ws.len();
    let mut strictest: Option<(StatementSafetyClass, String)> = None;
    for (idx, tok) in non_ws.iter().enumerate() {
        let s = tok.slice(sql);
        if tok.kind == SqlTokenKind::Punctuation {
            if s == "(" {
                depth += 1;
            } else if s == ")" {
                depth = depth.saturating_sub(1);
            }
            continue;
        }
        if depth == 0
            && !preceded_by_qualifier_dot(sql, non_ws, idx)
            && matches!(tok.kind, SqlTokenKind::Keyword | SqlTokenKind::Identifier)
        {
            let upper = s.to_ascii_uppercase();
            if upper == "CASE" {
                case_depth += 1;
                continue;
            }
            if upper == "END" && case_depth > 0 {
                case_depth -= 1;
                continue;
            }
            if upper == "SELECT" {
                in_select_stmt = true;
                continue;
            }
            if upper == "INTO" && in_select_stmt {
                let cand = (
                    StatementSafetyClass::Ddl,
                    "MSSQL batch contains SELECT INTO statement".to_owned(),
                );
                if strictest
                    .as_ref()
                    .is_none_or(|(cur, _)| class_rank(cand.0) > class_rank(*cur))
                {
                    strictest = Some(cand);
                }
                continue;
            }
            let next_is_lparen = non_ws
                .get(idx + 1)
                .is_some_and(|t| t.kind == SqlTokenKind::Punctuation && t.slice(sql) == "(");
            let prev_is_as = idx >= 1
                && non_ws[idx - 1].kind == SqlTokenKind::Keyword
                && non_ws[idx - 1].slice(sql).eq_ignore_ascii_case("AS");
            let clears_select_stmt = !prev_is_as
                && !matches!(
                    upper.as_str(),
                    "THROW"
                        | "RECEIVE"
                        | "ENABLE"
                        | "DISABLE"
                        | "OUTPUT"
                        | "GET"
                        | "MOVE"
                        | "SEND"
                        | "COPY"
                        | "RENAME"
                )
                && (upper == "FETCH" || is_mssql_statement_starter(&upper, false, next_is_lparen));
            if clears_select_stmt {
                in_select_stmt = false;
            }
            let cand = match upper.as_str() {
                "DROP" | "TRUNCATE" | "SHUTDOWN" | "KILL" | "RECONFIGURE" | "SETUSER"
                | "REVERT" => Some((
                    StatementSafetyClass::Destructive,
                    format!("MSSQL batch contains destructive {upper} statement"),
                )),
                "DELETE" => {
                    if has_where_in_same_scope(sql, non_ws, idx, SqlDialect::Mssql) {
                        Some((
                            StatementSafetyClass::MutatingWithWhere,
                            "MSSQL batch contains DELETE statement".to_owned(),
                        ))
                    } else {
                        Some((
                            StatementSafetyClass::Destructive,
                            "MSSQL batch contains DELETE without WHERE".to_owned(),
                        ))
                    }
                }
                "UPDATE" => {
                    if has_where_in_same_scope(sql, non_ws, idx, SqlDialect::Mssql) {
                        Some((
                            StatementSafetyClass::MutatingWithWhere,
                            "MSSQL batch contains UPDATE statement".to_owned(),
                        ))
                    } else {
                        Some((
                            StatementSafetyClass::MutatingWithoutWhere,
                            "MSSQL batch contains UPDATE without WHERE".to_owned(),
                        ))
                    }
                }
                "INSERT" | "MERGE" | "RECEIVE" | "WRITETEXT" | "UPDATETEXT" | "USE" | "SET"
                | "OPEN" | "CLOSE" | "DEALLOCATE" | "SAVE" | "WAITFOR" => Some((
                    StatementSafetyClass::MutatingWithWhere,
                    format!("MSSQL batch contains mutating {upper} statement"),
                )),
                "SEND" => {
                    let next1 = non_ws
                        .get(idx + 1)
                        .map(|t| t.slice(sql).to_ascii_uppercase());
                    let next2 = non_ws
                        .get(idx + 2)
                        .map(|t| t.slice(sql).to_ascii_uppercase());
                    if next1.as_deref() == Some("ON") && next2.as_deref() == Some("CONVERSATION") {
                        Some((
                            StatementSafetyClass::MutatingWithWhere,
                            "MSSQL batch contains mutating SEND ON CONVERSATION statement"
                                .to_owned(),
                        ))
                    } else {
                        None
                    }
                }
                "MOVE" => {
                    let next1 = non_ws
                        .get(idx + 1)
                        .map(|t| t.slice(sql).to_ascii_uppercase());
                    if next1.as_deref() == Some("CONVERSATION") {
                        Some((
                            StatementSafetyClass::MutatingWithWhere,
                            "MSSQL batch contains mutating MOVE CONVERSATION statement".to_owned(),
                        ))
                    } else {
                        None
                    }
                }
                "GET" => {
                    let next1 = non_ws
                        .get(idx + 1)
                        .map(|t| t.slice(sql).to_ascii_uppercase());
                    let next2 = non_ws
                        .get(idx + 2)
                        .map(|t| t.slice(sql).to_ascii_uppercase());
                    if next1.as_deref() == Some("CONVERSATION") && next2.as_deref() == Some("GROUP")
                    {
                        Some((
                            StatementSafetyClass::MutatingWithWhere,
                            "MSSQL batch contains mutating GET CONVERSATION GROUP statement"
                                .to_owned(),
                        ))
                    } else {
                        None
                    }
                }
                "FETCH" => {
                    // T-SQL pagination strictly requires:
                    // `OFFSET <expr> ROW[S] FETCH {FIRST | NEXT} <expr> ROW[S] ONLY`.
                    // All other FETCH forms (including `FETCH my_cursor`, `FETCH GLOBAL c`,
                    // `FETCH @cur`, `FETCH NEXT FROM c`) mutate server-side cursor state.
                    let prev_is_row = idx >= 1
                        && matches!(
                            non_ws[idx - 1].slice(sql).to_ascii_uppercase().as_str(),
                            "ROW" | "ROWS"
                        );
                    let next1_is_first_or_next = non_ws.get(idx + 1).is_some_and(|t| {
                        let u = t.slice(sql).to_ascii_uppercase();
                        u == "FIRST" || u == "NEXT"
                    });
                    let next2_is_from_or_into = non_ws.get(idx + 2).is_some_and(|t| {
                        let u = t.slice(sql).to_ascii_uppercase();
                        u == "FROM" || u == "INTO"
                    });
                    let mut is_offset_pagination = false;
                    if prev_is_row
                        && next1_is_first_or_next
                        && !next2_is_from_or_into
                        && non_ws.get(idx + 2).is_some()
                    {
                        let mut p_depth = 0usize;
                        let mut scan = idx + 2;
                        while scan < non_ws.len() && fetch_scan_budget > 0 {
                            fetch_scan_budget -= 1;
                            let st = non_ws[scan];
                            let ss = st.slice(sql);
                            if st.kind == SqlTokenKind::Punctuation {
                                if ss == "(" {
                                    p_depth += 1;
                                } else if ss == ")" {
                                    if p_depth == 0 {
                                        break;
                                    }
                                    p_depth -= 1;
                                }
                            } else if p_depth == 0
                                && !preceded_by_qualifier_dot(sql, non_ws, scan)
                                && matches!(
                                    st.kind,
                                    SqlTokenKind::Keyword | SqlTokenKind::Identifier
                                )
                            {
                                let su = ss.to_ascii_uppercase();
                                if matches!(su.as_str(), "ROW" | "ROWS")
                                    && non_ws
                                        .get(scan + 1)
                                        .is_some_and(|n| n.slice(sql).eq_ignore_ascii_case("ONLY"))
                                {
                                    is_offset_pagination = true;
                                    break;
                                }
                                let next_is_lparen = non_ws.get(scan + 1).is_some_and(|t| {
                                    t.kind == SqlTokenKind::Punctuation && t.slice(sql) == "("
                                });
                                if su == "FETCH"
                                    || su == "FROM"
                                    || su == "INTO"
                                    || is_mssql_statement_starter(&su, false, next_is_lparen)
                                {
                                    break;
                                }
                            }
                            scan += 1;
                        }
                    }
                    if !is_offset_pagination {
                        Some((
                            StatementSafetyClass::MutatingWithWhere,
                            "MSSQL batch contains mutating cursor FETCH statement".to_owned(),
                        ))
                    } else {
                        None
                    }
                }
                "END" => {
                    let next1 = non_ws
                        .get(idx + 1)
                        .map(|t| t.slice(sql).to_ascii_uppercase());
                    if next1.as_deref() == Some("CONVERSATION") {
                        Some((
                            StatementSafetyClass::MutatingWithWhere,
                            "MSSQL batch contains mutating END CONVERSATION statement".to_owned(),
                        ))
                    } else {
                        None
                    }
                }
                "BEGIN" => {
                    let next_upper = non_ws
                        .get(idx + 1)
                        .map(|t| t.slice(sql).to_ascii_uppercase());
                    if matches!(
                        next_upper.as_deref(),
                        Some("TRAN" | "TRANSACTION" | "DISTRIBUTED" | "DIALOG" | "CONVERSATION")
                    ) {
                        Some((
                            StatementSafetyClass::MutatingWithWhere,
                            "MSSQL batch contains mutating BEGIN transaction/conversation statement"
                                .to_owned(),
                        ))
                    } else {
                        None
                    }
                }
                "ALTER" | "CREATE" | "ADD" | "GRANT" | "REVOKE" | "DENY" | "DISABLE" | "ENABLE"
                | "EXEC" | "EXECUTE" | "DBCC" | "BULK" | "BACKUP" | "RESTORE" | "CHECKPOINT"
                | "COMMIT" | "ROLLBACK" => Some((
                    StatementSafetyClass::Ddl,
                    format!("MSSQL batch contains {upper} statement"),
                )),
                "RENAME" => {
                    let next1 = non_ws
                        .get(idx + 1)
                        .map(|t| t.slice(sql).to_ascii_uppercase());
                    if next1.as_deref() == Some("OBJECT") {
                        Some((
                            StatementSafetyClass::Ddl,
                            "MSSQL batch contains RENAME OBJECT statement".to_owned(),
                        ))
                    } else {
                        None
                    }
                }
                "COPY" => {
                    let next1 = non_ws
                        .get(idx + 1)
                        .map(|t| t.slice(sql).to_ascii_uppercase());
                    if next1.as_deref() == Some("INTO") {
                        Some((
                            StatementSafetyClass::Ddl,
                            "MSSQL batch contains COPY INTO statement".to_owned(),
                        ))
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some((c, r)) = cand {
                let replace = match &strictest {
                    None => true,
                    Some((cur, _)) => class_rank(c) > class_rank(*cur),
                };
                if replace {
                    strictest = Some((c, r));
                }
            }
        }
    }
    strictest
}

fn has_select_into_or_outfile(sql: &str, non_ws: &[&crate::lexer::SqlToken]) -> bool {
    for (idx, tok) in non_ws.iter().enumerate() {
        if preceded_by_qualifier_dot(sql, non_ws, idx) {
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
    let pragma_name = raw_name.trim_matches(['"', '`', '[', ']', '\'']);
    let has_call_args = words.get(name_idx + 1).map(String::as_str) == Some("(");
    let has_trailing = words.len() > name_idx + 1;
    let valid_call_form = has_call_args && words.last().map(String::as_str) == Some(")");
    if has_trailing && !valid_call_form {
        return (
            StatementSafetyClass::Ddl,
            "PRAGMA modifies database session, storage, or schema settings".to_owned(),
        );
    }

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

fn classify_parenthesized_query(
    sql: &str,
    non_ws: &[&crate::lexer::SqlToken],
    level: SafeModeLevel,
    dialect: SqlDialect,
    explain_depth: usize,
) -> (StatementSafetyClass, String) {
    if explain_depth >= MAX_EXPLAIN_DEPTH {
        return (
            StatementSafetyClass::Destructive,
            "Parenthesized query nesting depth limit exceeded (blocked fail-closed)".to_owned(),
        );
    }

    // Split on depth-0 set operators (`UNION` / `INTERSECT` / `EXCEPT` [ALL | DISTINCT]) so
    // compound queries like `(SELECT * INTO t FROM u) UNION (SELECT * FROM u)` or
    // `(WITH d AS (DELETE FROM u) SELECT * FROM d) LIMIT 1` inspect every branch.
    let mut branches: Vec<&[&crate::lexer::SqlToken]> = Vec::new();
    let mut depth = 0usize;
    let mut branch_start = 0usize;
    let mut idx = 0usize;
    while idx < non_ws.len() {
        let tok = non_ws[idx];
        let s = tok.slice(sql);
        if tok.kind == SqlTokenKind::Punctuation {
            if s == "(" {
                depth += 1;
            } else if s == ")" {
                depth = depth.saturating_sub(1);
            }
        } else if depth == 0
            && tok.kind == SqlTokenKind::Keyword
            && (s.eq_ignore_ascii_case("UNION")
                || s.eq_ignore_ascii_case("INTERSECT")
                || s.eq_ignore_ascii_case("EXCEPT"))
        {
            if branch_start < idx {
                branches.push(&non_ws[branch_start..idx]);
            }
            idx += 1;
            if idx < non_ws.len()
                && non_ws[idx].kind == SqlTokenKind::Keyword
                && (non_ws[idx].slice(sql).eq_ignore_ascii_case("ALL")
                    || non_ws[idx].slice(sql).eq_ignore_ascii_case("DISTINCT"))
            {
                idx += 1;
            }
            branch_start = idx;
            continue;
        }
        idx += 1;
    }
    if branch_start < non_ws.len() {
        branches.push(&non_ws[branch_start..]);
    }

    let mut strictest: Option<(StatementSafetyClass, String)> = None;
    let mut consider = |cand: (StatementSafetyClass, String)| {
        if strictest
            .as_ref()
            .is_none_or(|(cur, _)| class_rank(cand.0) > class_rank(*cur))
        {
            strictest = Some(cand);
        }
    };

    for branch in branches {
        if branch.is_empty() {
            continue;
        }
        if branch[0].kind == SqlTokenKind::Punctuation && branch[0].slice(sql) == "(" {
            let mut d = 0usize;
            let mut close_idx: Option<usize> = None;
            for (pos, tok) in branch.iter().enumerate() {
                if tok.kind == SqlTokenKind::Punctuation {
                    let s = tok.slice(sql);
                    if s == "(" {
                        d += 1;
                    } else if s == ")" {
                        d = d.saturating_sub(1);
                        if d == 0 {
                            close_idx = Some(pos);
                            break;
                        }
                    }
                }
            }
            let inner_tokens = match close_idx {
                Some(c) => &branch[1..c],
                None => &branch[1..],
            };
            if let (Some(first_tok), Some(last_tok)) = (inner_tokens.first(), inner_tokens.last())
                && let Some(inner_sql) = sql.get(first_tok.byte_start..last_tok.byte_end)
            {
                let assessed =
                    evaluate_single_statement_depth(inner_sql, level, dialect, explain_depth + 1);
                consider((assessed.safety_class, assessed.reason));
            } else {
                consider((
                    StatementSafetyClass::MutatingWithWhere,
                    "Empty or malformed parenthesized statement".to_owned(),
                ));
            }
            if let Some(c) = close_idx
                && c + 1 < branch.len()
            {
                let trailing = &branch[c + 1..];
                if has_select_into_or_outfile(sql, trailing) {
                    consider((
                        StatementSafetyClass::Ddl,
                        "SELECT INTO / OUTFILE creates a table or writes server files".to_owned(),
                    ));
                } else if dialect == SqlDialect::Sqlite
                    && has_mutating_sqlite_pragma_tvf(sql, trailing)
                {
                    consider((
                        StatementSafetyClass::Ddl,
                        "Mutating SQLite pragma_* table-valued function modifies database state"
                            .to_owned(),
                    ));
                }
            }
        } else if let (Some(first_tok), Some(last_tok)) = (branch.first(), branch.last())
            && let Some(branch_sql) = sql.get(first_tok.byte_start..last_tok.byte_end)
        {
            let assessed =
                evaluate_single_statement_depth(branch_sql, level, dialect, explain_depth + 1);
            consider((assessed.safety_class, assessed.reason));
        }
    }

    strictest.unwrap_or_else(|| {
        (
            StatementSafetyClass::MutatingWithWhere,
            "Parenthesized statement may modify database state".to_owned(),
        )
    })
}

fn classify_explain(
    sql: &str,
    non_ws: &[&crate::lexer::SqlToken],
    level: SafeModeLevel,
    dialect: SqlDialect,
    explain_depth: usize,
) -> (StatementSafetyClass, String) {
    if explain_depth >= MAX_EXPLAIN_DEPTH {
        return (
            StatementSafetyClass::Destructive,
            "EXPLAIN ANALYZE nesting depth limit exceeded (blocked fail-closed)".to_owned(),
        );
    }
    // Check for EXPLAIN ANALYZE / EXPLAIN (ANALYZE, ...) which ACTUALLY EXECUTES the inner statement!
    // Allow at most ONE option parenthesized block immediately after EXPLAIN (and never after
    // ANALYZE), so `EXPLAIN ANALYZE (WITH d AS (DELETE FROM users) SELECT * FROM d)` is NOT skipped!
    let mut is_analyze = non_ws.first().is_some_and(|t| {
        let s = t.slice(sql);
        s.eq_ignore_ascii_case("ANALYZE") || s.eq_ignore_ascii_case("ANALYSE")
    });
    let mut has_into_var = false;
    let mut consumed_option_parens = false;
    let mut i = 1usize;

    while i < non_ws.len() {
        let word = non_ws[i].slice(sql).to_ascii_uppercase();
        if word == "(" && !consumed_option_parens {
            // Distinguish an EXPLAIN option list like `EXPLAIN (ANALYZE) ...` or DuckDB
            // `EXPLAIN ANALYZE (FORMAT JSON) ...` from a parenthesized inner statement like
            // `EXPLAIN ANALYZE (WITH d AS (DELETE FROM users) SELECT * FROM d)`.
            let next_w = non_ws.get(i + 1).map(|t| t.slice(sql).to_ascii_uppercase());
            let starts_with_stmt = matches!(
                next_w.as_deref(),
                Some(
                    "SELECT"
                        | "WITH"
                        | "VALUES"
                        | "TABLE"
                        | "DELETE"
                        | "UPDATE"
                        | "INSERT"
                        | "MERGE"
                        | "REPLACE"
                        | "CREATE"
                        | "DROP"
                        | "("
                )
            );
            // Find matching `)` to confirm at least one statement token follows the option block.
            let mut scan = i + 1;
            let mut scan_depth = 1usize;
            while scan < non_ws.len() && scan_depth > 0 {
                let sw = non_ws[scan].slice(sql);
                if sw == "(" {
                    scan_depth += 1;
                } else if sw == ")" {
                    scan_depth -= 1;
                }
                scan += 1;
            }
            let has_following_stmt = scan_depth == 0 && scan < non_ws.len();
            if starts_with_stmt || !has_following_stmt {
                break;
            }
            consumed_option_parens = true;
            let mut depth = 1usize;
            i += 1;
            while i < non_ws.len() && depth > 0 {
                let raw_tok = non_ws[i].slice(sql);
                let ow = raw_tok.to_ascii_uppercase();
                if ow == "(" {
                    depth += 1;
                } else if ow == ")" {
                    depth -= 1;
                } else {
                    // PostgreSQL & DuckDB accept double-quoted EXPLAIN option names like
                    // `EXPLAIN ("analyze") DELETE FROM users;`. Normalize quoted names and
                    // fail-closed on Unicode-escaped quoted options (`U&"..."`).
                    let unquoted =
                        if raw_tok.starts_with('"') && raw_tok.ends_with('"') && raw_tok.len() >= 2
                        {
                            raw_tok[1..raw_tok.len() - 1].replace("\"\"", "\"")
                        } else {
                            raw_tok.to_owned()
                        };
                    let unquoted_upper = unquoted.to_ascii_uppercase();
                    let is_unicode_quoted_opt = (raw_tok.starts_with("U&\"")
                        || raw_tok.starts_with("u&\""))
                        || (ow == "U" && non_ws.get(i + 1).is_some_and(|t| t.slice(sql) == "&"));
                    if unquoted_upper == "ANALYZE"
                        || unquoted_upper == "ANALYSE"
                        || is_unicode_quoted_opt
                    {
                        // Respect `ANALYZE false` vs `ANALYZE` / `ANALYZE true` / `ANALYZE on` / `ANALYZE 1`.
                        let opt_val = non_ws
                            .get(i + 1)
                            .map(|t| t.slice(sql).trim_matches(['"', '\'']).to_ascii_uppercase());
                        if is_unicode_quoted_opt
                            || !matches!(opt_val.as_deref(), Some("FALSE" | "OFF" | "0"))
                        {
                            is_analyze = true;
                        }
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
            // Skip FORMAT argument (e.g. `FORMAT JSON` or MySQL `FORMAT=TREE`) if present.
            if word == "FORMAT" && i < non_ws.len() {
                if non_ws[i].slice(sql) == "=" {
                    i += 1;
                    if i < non_ws.len() {
                        i += 1;
                    }
                } else {
                    i += 1;
                }
            }
            continue;
        }
        if dialect == SqlDialect::Mysql && word == "INTO" {
            // MySQL 9.0+: `EXPLAIN [ANALYZE] [FORMAT=JSON] INTO @var [FOR SCHEMA db] <stmt>`
            if let Some(next_tok) = non_ws.get(i + 1) {
                let ns = next_tok.slice(sql);
                if next_tok.kind == SqlTokenKind::Parameter && ns.starts_with('@') {
                    has_into_var = true;
                    i += 2;
                    continue;
                }
                if ns == "@" && i + 2 < non_ws.len() {
                    has_into_var = true;
                    i += 3;
                    continue;
                }
            }
        }
        if dialect == SqlDialect::Mysql
            && word == "FOR"
            && non_ws.get(i + 1).is_some_and(|t| {
                let u = t.slice(sql).to_ascii_uppercase();
                u == "SCHEMA" || u == "DATABASE"
            })
            && i + 2 < non_ws.len()
        {
            // MySQL 8.0.32+: `EXPLAIN [ANALYZE] [FORMAT=...] [INTO @var] FOR {SCHEMA|DATABASE} db <stmt>`
            i += 3;
            continue;
        }
        break;
    }

    if !is_analyze {
        if dialect == SqlDialect::Clickhouse && has_select_into_or_outfile(sql, non_ws) {
            return (
                StatementSafetyClass::Ddl,
                "EXPLAIN ... INTO OUTFILE writes server files".to_owned(),
            );
        }
        if has_into_var {
            return (
                StatementSafetyClass::MutatingWithWhere,
                "EXPLAIN INTO @var assigns a session variable".to_owned(),
            );
        }
        return (
            StatementSafetyClass::ReadOnly,
            "Read-only EXPLAIN plan".to_owned(),
        );
    }

    // Unwrap balanced outer parentheses around parenthesized queries using token boundaries
    // so trailing SQL comments (`EXPLAIN ANALYZE (WITH d AS (DELETE ...) SELECT ...) -- note`)
    // never defeat unwrapping.
    let mut inner_slice = non_ws.get(i..).unwrap_or(&[]);
    while inner_slice.len() >= 2
        && inner_slice.first().is_some_and(|t| t.slice(sql) == "(")
        && inner_slice.last().is_some_and(|t| t.slice(sql) == ")")
    {
        // Confirm the opening `(` actually matches the final `)` (not `(SELECT 1) UNION (SELECT 2)`).
        let mut d = 0usize;
        let mut closes_at_end = true;
        for (pos, tok) in inner_slice.iter().enumerate() {
            let s = tok.slice(sql);
            if s == "(" {
                d += 1;
            } else if s == ")" {
                d = d.saturating_sub(1);
                if d == 0 && pos + 1 < inner_slice.len() {
                    closes_at_end = false;
                    break;
                }
            }
        }
        if closes_at_end && d == 0 {
            inner_slice = &inner_slice[1..inner_slice.len() - 1];
        } else {
            break;
        }
    }

    let (Some(start_tok), Some(end_tok)) = (inner_slice.first(), inner_slice.last()) else {
        return (
            StatementSafetyClass::Destructive,
            "EXPLAIN ANALYZE has unrecognized or empty inner statement (blocked fail-closed)"
                .to_owned(),
        );
    };
    let Some(inner_sql) = sql
        .get(start_tok.byte_start..end_tok.byte_end)
        .map(str::trim)
    else {
        return (
            StatementSafetyClass::Destructive,
            "EXPLAIN ANALYZE inner statement could not be sliced (blocked fail-closed)".to_owned(),
        );
    };
    if inner_sql.is_empty() {
        return (
            StatementSafetyClass::Destructive,
            "EXPLAIN ANALYZE inner statement is empty (blocked fail-closed)".to_owned(),
        );
    }

    let inner = evaluate_single_statement_depth(inner_sql, level, dialect, explain_depth + 1);
    if inner.safety_class != StatementSafetyClass::ReadOnly {
        return (
            inner.safety_class,
            format!("EXPLAIN ANALYZE executes inner statement: {}", inner.reason),
        );
    }
    if has_into_var {
        return (
            StatementSafetyClass::MutatingWithWhere,
            "EXPLAIN ANALYZE INTO @var assigns a session variable".to_owned(),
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

fn is_mssql_statement_starter(upper: &str, start_is_update: bool, next_is_lparen: bool) -> bool {
    match upper {
        "SET" => !start_is_update,
        "WITH" => !next_is_lparen, // `WITH (NOLOCK)` is a T-SQL table hint, not a new CTE statement
        "SELECT" | "INSERT" | "UPDATE" | "DELETE" | "DROP" | "TRUNCATE" | "CREATE" | "ALTER"
        | "ADD" | "MERGE" | "EXEC" | "EXECUTE" | "DECLARE" | "IF" | "WHILE" | "BEGIN"
        | "COMMIT" | "ROLLBACK" | "SAVE" | "USE" | "PRINT" | "RETURN" | "REVERT" | "SETUSER"
        | "CHECKPOINT" | "GRANT" | "REVOKE" | "DENY" | "DBCC" | "BULK" | "BACKUP" | "RESTORE"
        | "SHUTDOWN" | "KILL" | "RECONFIGURE" | "WAITFOR" | "THROW" | "RAISERROR" | "GOTO"
        | "RECEIVE" | "WRITETEXT" | "UPDATETEXT" | "READTEXT" | "ENABLE" | "DISABLE" | "OPEN"
        | "CLOSE" | "DEALLOCATE" => true,
        _ => false,
    }
}

fn has_where_in_same_scope(
    sql: &str,
    non_ws: &[&crate::lexer::SqlToken],
    start_idx: usize,
    dialect: SqlDialect,
) -> bool {
    let start_is_update = non_ws
        .get(start_idx)
        .is_some_and(|t| t.slice(sql).eq_ignore_ascii_case("UPDATE"));
    let mut rel_depth: usize = 0;
    for (offset, tok) in non_ws.iter().enumerate().skip(start_idx + 1) {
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
        } else if rel_depth == 0 {
            if tok.kind == SqlTokenKind::Keyword
                && s.eq_ignore_ascii_case("WHERE")
                && !preceded_by_qualifier_dot(sql, non_ws, offset)
                && !(offset >= 1
                    && non_ws[offset - 1].kind == SqlTokenKind::Keyword
                    && non_ws[offset - 1].slice(sql).eq_ignore_ascii_case("AS"))
            {
                return true;
            }
            if dialect == SqlDialect::Mssql
                && !preceded_by_qualifier_dot(sql, non_ws, offset)
                && matches!(tok.kind, SqlTokenKind::Keyword | SqlTokenKind::Identifier)
            {
                let upper = s.to_ascii_uppercase();
                let next_is_lparen = non_ws
                    .get(offset + 1)
                    .is_some_and(|t| t.kind == SqlTokenKind::Punctuation && t.slice(sql) == "(");
                if is_mssql_statement_starter(&upper, start_is_update, next_is_lparen) {
                    return false;
                }
            }
        }
    }
    false
}

fn classify_cte(
    sql: &str,
    non_ws: &[&crate::lexer::SqlToken],
    dialect: SqlDialect,
) -> (StatementSafetyClass, String) {
    let mut strictest = (
        StatementSafetyClass::ReadOnly,
        "Read-only CTE query".to_owned(),
    );

    // Precompute in O(N) whether each token has a valid `WHERE` later in the same paren scope
    // across all dialects (including MSSQL statement-starter boundaries, avoiding O(N^2) scans
    // on deeply nested parenthesized `UPDATE` / `DELETE` chains).
    // Each entry stores `(has_where_for_update, has_where_for_delete)`.
    let mut scope_has_where = vec![(false, false); non_ws.len()];
    let mut stack: Vec<(bool, bool)> = vec![(false, false)];
    for idx in (0..non_ws.len()).rev() {
        let tok = non_ws[idx];
        let s = tok.slice(sql);
        if tok.kind == SqlTokenKind::Punctuation {
            if s == ")" {
                stack.push((false, false));
            } else if s == "(" {
                if stack.len() > 1 {
                    stack.pop();
                } else {
                    stack[0] = (false, false);
                }
            }
        } else {
            scope_has_where[idx] = stack.last().copied().unwrap_or((false, false));
            if tok.kind == SqlTokenKind::Keyword
                && s.eq_ignore_ascii_case("WHERE")
                && !preceded_by_qualifier_dot(sql, non_ws, idx)
                && !(idx >= 1
                    && non_ws[idx - 1].kind == SqlTokenKind::Keyword
                    && non_ws[idx - 1].slice(sql).eq_ignore_ascii_case("AS"))
            {
                if let Some(top) = stack.last_mut() {
                    *top = (true, true);
                }
            } else if dialect == SqlDialect::Mssql
                && !preceded_by_qualifier_dot(sql, non_ws, idx)
                && matches!(tok.kind, SqlTokenKind::Keyword | SqlTokenKind::Identifier)
                && let Some(top) = stack.last_mut()
            {
                let upper = s.to_ascii_uppercase();
                let next_is_lparen = non_ws
                    .get(idx + 1)
                    .is_some_and(|t| t.kind == SqlTokenKind::Punctuation && t.slice(sql) == "(");
                if is_mssql_statement_starter(&upper, true, next_is_lparen) {
                    top.0 = false;
                }
                if is_mssql_statement_starter(&upper, false, next_is_lparen) {
                    top.1 = false;
                }
            }
        }
    }

    let mut select_seen_stack: Vec<bool> = vec![false];

    for (idx, tok) in non_ws.iter().enumerate() {
        let s = tok.slice(sql);
        if tok.kind == SqlTokenKind::Punctuation {
            if s == "(" {
                select_seen_stack.push(false);
            } else if s == ")" && select_seen_stack.len() > 1 {
                select_seen_stack.pop();
            }
            continue;
        }
        if preceded_by_qualifier_dot(sql, non_ws, idx) {
            continue;
        }
        let upper = s.to_ascii_uppercase();
        if matches!(tok.kind, SqlTokenKind::Identifier | SqlTokenKind::Keyword)
            && matches!(upper.as_str(), "OUTFILE" | "DUMPFILE")
        {
            let candidate = (
                StatementSafetyClass::Ddl,
                "CTE INTO OUTFILE / DUMPFILE writes server files".to_owned(),
            );
            if class_rank(candidate.0) > class_rank(strictest.0) {
                strictest = candidate;
            }
            continue;
        }
        if tok.kind != SqlTokenKind::Keyword {
            continue;
        }
        if upper == "SELECT" {
            if let Some(top) = select_seen_stack.last_mut() {
                *top = true;
            }
            continue;
        }
        let candidate = match upper.as_str() {
            "DELETE" => {
                if scope_has_where[idx].1 {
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
                if scope_has_where[idx].0 {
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
            "INTO" => {
                let in_select = select_seen_stack.last().copied().unwrap_or(false);
                let prev_is_dml_into_starter = !in_select
                    && idx >= 2
                    && non_ws[idx - 1].kind == SqlTokenKind::Keyword
                    && matches!(
                        non_ws[idx - 1].slice(sql).to_ascii_uppercase().as_str(),
                        "INSERT" | "REPLACE" | "MERGE"
                    )
                    && !preceded_by_qualifier_dot(sql, non_ws, idx - 1)
                    && non_ws[idx - 2].kind == SqlTokenKind::Punctuation
                    && matches!(non_ws[idx - 2].slice(sql), "(" | ")");
                if prev_is_dml_into_starter {
                    continue;
                }
                (
                    StatementSafetyClass::Ddl,
                    "CTE SELECT INTO creates a new database table".to_owned(),
                )
            }
            _ => continue,
        };
        if class_rank(candidate.0) > class_rank(strictest.0) {
            strictest = candidate;
            if strictest.0 == StatementSafetyClass::Destructive {
                break;
            }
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

    #[test]
    fn safe_mode_round8_regressions_pragma_eq_mysql_masking_and_composite_where() {
        // SQLite `PRAGMA ... == ...` (TK_EQ alias for `=`) must be Ddl, not ReadOnly!
        for sql in [
            "PRAGMA foreign_keys == OFF;",
            "PRAGMA user_version == 42;",
            "PRAGMA main.user_version == 77;",
        ] {
            let res = evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Sqlite);
            assert_eq!(res.safety_class, StatementSafetyClass::Ddl, "sql={sql}");
            assert_eq!(res.action, SafeModeAction::RequireBiometric, "sql={sql}");
        }

        // MySQL arbitrary ignored prefix tokens, negative-dip parens, and MariaDB ANALYZE DML.
        for (sql, expected) in [
            (
                "/*!99999 foo */ /*!50000 WITH cte AS (SELECT '*/') DELETE FROM users */",
                StatementSafetyClass::Destructive,
            ),
            (
                "/*!99999 ) ( */ /*!50000 WITH cte AS (SELECT '*/') DELETE FROM users */",
                StatementSafetyClass::Destructive,
            ),
            (
                "/*!99999 foo */ /*!50000 WITH cte AS (SELECT '*/') UPDATE users SET role = 'admin' */",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "EXPLAIN /*!99999 foo */ /*!50000 ANALYZE DELETE FROM users */",
                StatementSafetyClass::Destructive,
            ),
            (
                "DESCRIBE /*!99999 foo */ /*!50000 ANALYZE DELETE FROM users */",
                StatementSafetyClass::Destructive,
            ),
            (
                "ANALYZE FORMAT=JSON DELETE FROM users",
                StatementSafetyClass::Destructive,
            ),
            (
                "ANALYZE TABLE users",
                StatementSafetyClass::MutatingWithWhere,
            ),
        ] {
            let res = evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Mysql);
            assert_eq!(res.safety_class, expected, "sql={sql}");
        }

        // PostgreSQL composite field access `(users).where` / `arr[1].where` must NOT count as WHERE.
        assert_eq!(
            evaluate_safe_mode(
                "DELETE FROM users RETURNING (users).where;",
                SafeModeLevel::Guarded,
                SqlDialect::Postgres,
            )
            .safety_class,
            StatementSafetyClass::Destructive
        );
        assert_eq!(
            evaluate_safe_mode(
                "UPDATE users SET note = arr[1].where;",
                SafeModeLevel::Guarded,
                SqlDialect::Postgres,
            )
            .safety_class,
            StatementSafetyClass::MutatingWithoutWhere
        );

        // T-SQL unseparated `RECEIVE ... WHERE` must NOT count as WHERE for preceding DELETE.
        assert_eq!(
            evaluate_safe_mode(
                "DELETE FROM users\nRECEIVE TOP(1) * FROM q WHERE conversation_handle = @h",
                SafeModeLevel::Guarded,
                SqlDialect::Mssql,
            )
            .safety_class,
            StatementSafetyClass::Destructive
        );

        // Linear complexity guard: large repeated MySQL conditional comment payloads finish fast.
        let hash_bomb = "/*!99999 #*/ ".repeat(2_000);
        let _ = evaluate_safe_mode(&hash_bomb, SafeModeLevel::Guarded, SqlDialect::Mysql);
        let explain_semi_bomb = "/*!99999 EXPLAIN */;".repeat(2_000);
        assert_eq!(
            evaluate_safe_mode(
                &explain_semi_bomb,
                SafeModeLevel::Guarded,
                SqlDialect::Mysql
            )
            .safety_class,
            StatementSafetyClass::ReadOnly
        );
    }

    #[test]
    fn safe_mode_round9_regressions_parenthesized_queries_unclosed_mysql_and_tsql() {
        // Parenthesized top-level CTEs, EXPLAIN ANALYZE (...) LIMIT 1, UNION, and INTO OUTFILE.
        assert_eq!(
            evaluate_safe_mode(
                "(WITH d AS (DELETE FROM users) SELECT * FROM d);",
                SafeModeLevel::Guarded,
                SqlDialect::Postgres,
            )
            .safety_class,
            StatementSafetyClass::Destructive
        );
        assert_eq!(
            evaluate_safe_mode(
                "(WITH u AS (UPDATE users SET role = 'admin') SELECT * FROM u);",
                SafeModeLevel::Guarded,
                SqlDialect::Postgres,
            )
            .safety_class,
            StatementSafetyClass::MutatingWithoutWhere
        );
        assert_eq!(
            evaluate_safe_mode(
                "EXPLAIN ANALYZE (WITH d AS (DELETE FROM users) SELECT * FROM d) LIMIT 1;",
                SafeModeLevel::Guarded,
                SqlDialect::Postgres,
            )
            .safety_class,
            StatementSafetyClass::Destructive
        );
        assert_eq!(
            evaluate_safe_mode(
                "(SELECT * INTO evil_backup FROM users) UNION (SELECT * FROM users);",
                SafeModeLevel::Guarded,
                SqlDialect::Postgres,
            )
            .safety_class,
            StatementSafetyClass::Ddl
        );
        assert_eq!(
            evaluate_safe_mode(
                "(SELECT * FROM users) INTO OUTFILE '/tmp/pwn';",
                SafeModeLevel::Guarded,
                SqlDialect::Mysql,
            )
            .safety_class,
            StatementSafetyClass::Ddl
        );
        assert_eq!(
            evaluate_safe_mode(
                "(SELECT 1) LIMIT (1);",
                SafeModeLevel::Guarded,
                SqlDialect::Postgres,
            )
            .safety_class,
            StatementSafetyClass::ReadOnly
        );

        // Unseparated T-SQL DDL and session-mutating statements after SELECT.
        for (sql, expected) in [
            (
                "SELECT 1\nADD SENSITIVITY CLASSIFICATION TO dbo.Users.Email WITH (LABEL = 'Confidential')",
                StatementSafetyClass::Ddl,
            ),
            (
                "SELECT 1\nADD SIGNATURE TO dbo.MyProc BY CERTIFICATE MyCert",
                StatementSafetyClass::Ddl,
            ),
            (
                "SELECT 1\nOPEN MASTER KEY DECRYPTION BY PASSWORD = 'secret'",
                StatementSafetyClass::MutatingWithWhere,
            ),
            (
                "SELECT 1\nCLOSE MASTER KEY",
                StatementSafetyClass::MutatingWithWhere,
            ),
            (
                "SELECT 1\nBEGIN TRANSACTION",
                StatementSafetyClass::MutatingWithWhere,
            ),
            (
                "SELECT 1\nSAVE TRANSACTION sp1",
                StatementSafetyClass::MutatingWithWhere,
            ),
        ] {
            let res = evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Mssql);
            assert_eq!(res.safety_class, expected, "sql={sql}");
            assert_ne!(res.action, SafeModeAction::Allow, "sql={sql}");
        }

        // Unclosed MySQL `/*!` flood without `*/` must complete in linear time.
        let unclosed_bomb = format!("{}{}", "/*!99999 '*/".repeat(16), "/*!".repeat(5_000));
        let _ = evaluate_safe_mode(&unclosed_bomb, SafeModeLevel::Guarded, SqlDialect::Mysql);
    }

    #[test]
    fn safe_mode_round10_regressions_as_where_param_dot_copy_dml_clickhouse_and_tsql() {
        // PG/DuckDB `RETURNING id AS where` and `$1.where` must NOT count as a WHERE clause.
        for dialect in [SqlDialect::Postgres, SqlDialect::Duckdb] {
            assert_eq!(
                evaluate_safe_mode(
                    "DELETE FROM users RETURNING id AS where;",
                    SafeModeLevel::Guarded,
                    dialect,
                )
                .safety_class,
                StatementSafetyClass::Destructive
            );
            assert_eq!(
                evaluate_safe_mode(
                    "UPDATE users SET role = 'admin' RETURNING id AS where;",
                    SafeModeLevel::Guarded,
                    dialect,
                )
                .safety_class,
                StatementSafetyClass::MutatingWithoutWhere
            );
            assert_eq!(
                evaluate_safe_mode(
                    "WITH d AS (DELETE FROM users RETURNING id AS where) SELECT * FROM d;",
                    SafeModeLevel::Guarded,
                    dialect,
                )
                .safety_class,
                StatementSafetyClass::Destructive
            );
        }
        assert_eq!(
            evaluate_safe_mode(
                "DELETE FROM users RETURNING $1.where;",
                SafeModeLevel::Guarded,
                SqlDialect::Postgres,
            )
            .safety_class,
            StatementSafetyClass::Destructive
        );
        assert_eq!(
            evaluate_safe_mode(
                "UPDATE users SET note = $1.where;",
                SafeModeLevel::Guarded,
                SqlDialect::Postgres,
            )
            .safety_class,
            StatementSafetyClass::MutatingWithoutWhere
        );

        // PG `COPY (<DML> ... RETURNING *) TO ...` must escalate past Ddl to Destructive / MutatingWithoutWhere.
        assert_eq!(
            evaluate_safe_mode(
                "COPY (DELETE FROM users RETURNING *) TO STDOUT;",
                SafeModeLevel::Guarded,
                SqlDialect::Postgres,
            )
            .safety_class,
            StatementSafetyClass::Destructive
        );
        assert_eq!(
            evaluate_safe_mode(
                "COPY (WITH d AS (DELETE FROM users RETURNING *) SELECT * FROM d) TO STDOUT;",
                SafeModeLevel::Guarded,
                SqlDialect::Postgres,
            )
            .safety_class,
            StatementSafetyClass::Destructive
        );
        assert_eq!(
            evaluate_safe_mode(
                "COPY (UPDATE users SET role = 'admin' RETURNING *) TO STDOUT;",
                SafeModeLevel::Guarded,
                SqlDialect::Postgres,
            )
            .safety_class,
            StatementSafetyClass::MutatingWithoutWhere
        );

        // ClickHouse `EXPLAIN ... INTO OUTFILE` writes files -> Ddl, not ReadOnly.
        for sql in [
            "EXPLAIN SELECT 1 INTO OUTFILE '/tmp/pwn';",
            "EXPLAIN AST SELECT 1 INTO OUTFILE '/tmp/pwn' TRUNCATE;",
        ] {
            let res = evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Clickhouse);
            assert_eq!(res.safety_class, StatementSafetyClass::Ddl, "sql={sql}");
            assert_ne!(res.action, SafeModeAction::Allow, "sql={sql}");
        }

        // Unseparated T-SQL Service Broker & cursor deallocation statements after SELECT.
        for sql in [
            "SELECT 1\nSEND ON CONVERSATION @h MESSAGE TYPE [MyMsg] (N'payload')",
            "SELECT 1\nEND CONVERSATION @h WITH CLEANUP",
            "SELECT 1\nMOVE CONVERSATION @h TO @group",
            "SELECT 1\nDEALLOCATE my_cursor",
        ] {
            let res = evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Mssql);
            assert_eq!(
                res.safety_class,
                StatementSafetyClass::MutatingWithWhere,
                "sql={sql}"
            );
            assert_ne!(res.action, SafeModeAction::Allow, "sql={sql}");
        }
    }

    #[test]
    fn safe_mode_round11_regressions_cte_into_bom_ctas_and_tsql() {
        // CTE `db.merge INTO OUTFILE` / `t.merge INTO` / `SELECT (1) merge INTO` must all be Ddl.
        for (sql, dialect) in [
            (
                "WITH c AS (SELECT 1) SELECT * FROM db.merge INTO OUTFILE '/tmp/pwn';",
                SqlDialect::Mysql,
            ),
            (
                "WITH 1 AS x SELECT * FROM db.merge INTO OUTFILE '/tmp/pwn';",
                SqlDialect::Clickhouse,
            ),
            (
                "WITH c AS (SELECT 1) SELECT t.merge INTO evil_backup FROM users t;",
                SqlDialect::Postgres,
            ),
            (
                "WITH c AS (SELECT 1) SELECT t.replace INTO evil_backup FROM users t;",
                SqlDialect::Mssql,
            ),
            (
                "WITH c AS (SELECT 1 AS merge) SELECT merge INTO evil_backup FROM c;",
                SqlDialect::Postgres,
            ),
            (
                "WITH c AS (SELECT 1) SELECT (1) merge INTO evil_backup;",
                SqlDialect::Postgres,
            ),
        ] {
            let res = evaluate_safe_mode(sql, SafeModeLevel::Guarded, dialect);
            assert_eq!(res.safety_class, StatementSafetyClass::Ddl, "sql={sql}");
        }

        // UTF-8 BOM `\u{FEFF}` treated as whitespace across SQLite and all dialects.
        assert_eq!(
            evaluate_safe_mode(
                "SELECT * FROM \u{FEFF} 'pragma_optimize';",
                SafeModeLevel::Guarded,
                SqlDialect::Sqlite,
            )
            .safety_class,
            StatementSafetyClass::Ddl
        );
        assert_eq!(
            evaluate_safe_mode(
                "\u{FEFF}DROP TABLE users;",
                SafeModeLevel::Guarded,
                SqlDialect::Sqlite,
            )
            .safety_class,
            StatementSafetyClass::Destructive
        );
        assert_eq!(
            evaluate_safe_mode(
                "SELECT 1;\u{FEFF}DROP TABLE users;",
                SafeModeLevel::Guarded,
                SqlDialect::Sqlite,
            )
            .safety_class,
            StatementSafetyClass::Destructive
        );
        assert_eq!(
            evaluate_safe_mode(
                "\u{FEFF}SELECT 1;",
                SafeModeLevel::Guarded,
                SqlDialect::Postgres,
            )
            .safety_class,
            StatementSafetyClass::ReadOnly
        );

        // PostgreSQL CTAS with data-modifying CTE must escalate past Ddl.
        assert_eq!(
            evaluate_safe_mode(
                "CREATE TABLE archive AS WITH d AS (DELETE FROM users RETURNING *) SELECT * FROM d;",
                SafeModeLevel::Guarded,
                SqlDialect::Postgres,
            )
            .safety_class,
            StatementSafetyClass::Destructive
        );
        assert_eq!(
            evaluate_safe_mode(
                "CREATE TEMP TABLE archive AS WITH u AS (UPDATE users SET role = 'admin' RETURNING *) SELECT * FROM u;",
                SafeModeLevel::Guarded,
                SqlDialect::Postgres,
            )
            .safety_class,
            StatementSafetyClass::MutatingWithoutWhere
        );
        assert_eq!(
            evaluate_safe_mode(
                "EXPLAIN ANALYZE CREATE TABLE archive AS (WITH d AS (DELETE FROM users RETURNING *) SELECT * FROM d);",
                SafeModeLevel::Guarded,
                SqlDialect::Postgres,
            )
            .safety_class,
            StatementSafetyClass::Destructive
        );

        // Unseparated T-SQL `GET CONVERSATION GROUP` and cursor `FETCH` (without breaking `OFFSET ... ROWS FETCH`).
        assert_eq!(
            evaluate_safe_mode(
                "SELECT 1\nGET CONVERSATION GROUP @g FROM MyQueue",
                SafeModeLevel::Guarded,
                SqlDialect::Mssql,
            )
            .safety_class,
            StatementSafetyClass::MutatingWithWhere
        );
        assert_eq!(
            evaluate_safe_mode(
                "SELECT 1\nFETCH NEXT FROM my_cursor",
                SafeModeLevel::Guarded,
                SqlDialect::Mssql,
            )
            .safety_class,
            StatementSafetyClass::MutatingWithWhere
        );
        assert_eq!(
            evaluate_safe_mode(
                "SELECT * FROM users ORDER BY id OFFSET 0 ROWS FETCH NEXT 10 ROWS ONLY",
                SafeModeLevel::Guarded,
                SqlDialect::Mssql,
            )
            .safety_class,
            StatementSafetyClass::ReadOnly
        );

        // O(N) guard for `classify_cte` on repeated UPDATE keywords.
        let cte_bomb = format!("WITH c AS (SELECT 1) {}", "UPDATE ".repeat(10_000));
        assert_eq!(
            evaluate_safe_mode(&cte_bomb, SafeModeLevel::Guarded, SqlDialect::Postgres)
                .safety_class,
            StatementSafetyClass::MutatingWithoutWhere
        );
    }

    #[test]
    fn safe_mode_round12_regressions_mssql_fetch_shorthand_ctrl_ws_and_nested_cte_dos() {
        // MSSQL cursor FETCH shorthand (without FROM) after ROWS / ROW must NOT bypass Safe Mode.
        for sql in [
            "SELECT * FROM users ORDER BY id OFFSET 0 ROWS\nFETCH my_cursor",
            "SELECT 1 AS rows\nFETCH my_cursor",
            "SELECT * FROM dbo.rows\nFETCH GLOBAL my_cursor",
            "SELECT * FROM users ORDER BY id OFFSET 0 ROWS\nFETCH @cur",
            "SELECT * FROM users ORDER BY id OFFSET 0 ROWS\nFETCH NEXT my_cursor",
            "SELECT * FROM users ORDER BY id OFFSET 0 ROWS\nFETCH NEXT FROM my_cursor",
        ] {
            let res = evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Mssql);
            assert_eq!(
                res.safety_class,
                StatementSafetyClass::MutatingWithWhere,
                "sql={sql}"
            );
            assert_ne!(res.action, SafeModeAction::Allow, "sql={sql}");
        }

        // Genuine OFFSET ... ROWS FETCH pagination remains ReadOnly.
        assert_eq!(
            evaluate_safe_mode(
                "SELECT * FROM users ORDER BY id OFFSET 0 ROWS FETCH NEXT (SELECT 1 FROM t) ROWS ONLY",
                SafeModeLevel::Guarded,
                SqlDialect::Mssql,
            )
            .safety_class,
            StatementSafetyClass::ReadOnly
        );

        // MSSQL ASCII control-char whitespace (0x01..=0x1F) must not break multi-word checks.
        for sql in [
            "SELECT 1\nBEGIN\x01TRANSACTION",
            "SELECT 1\nSEND\x01ON\x01CONVERSATION @h MESSAGE TYPE [MyMsg] (N'payload')",
            "SELECT 1\nEND\x01CONVERSATION @h WITH CLEANUP",
            "SELECT 1\nMOVE\x01CONVERSATION @h TO @group",
            "SELECT 1\nGET\x01CONVERSATION\x01GROUP @g FROM MyQueue",
        ] {
            let res = evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Mssql);
            assert_eq!(
                res.safety_class,
                StatementSafetyClass::MutatingWithWhere,
                "sql={sql}"
            );
            assert_ne!(res.action, SafeModeAction::Allow, "sql={sql}");
        }

        // MSSQL nested parenthesized CTE O(N) guard.
        let mssql_nested_upd = format!(
            "WITH c AS (SELECT 1) {}x{}",
            "(UPDATE ".repeat(5_000),
            ")".repeat(5_000)
        );
        assert_eq!(
            evaluate_safe_mode(&mssql_nested_upd, SafeModeLevel::Guarded, SqlDialect::Mssql)
                .safety_class,
            StatementSafetyClass::MutatingWithoutWhere
        );
        let mssql_nested_del = format!(
            "WITH c AS (SELECT 1) {}x{}",
            "(DELETE ".repeat(5_000),
            " WHERE 1=1)".repeat(5_000)
        );
        assert_eq!(
            evaluate_safe_mode(&mssql_nested_del, SafeModeLevel::Guarded, SqlDialect::Mssql)
                .safety_class,
            StatementSafetyClass::MutatingWithWhere
        );
    }

    #[test]
    fn safe_mode_round13_regressions_mssql_procs_non_ascii_temp_tables_and_mysql_digit_idents() {
        // MSSQL implicit stored procedure calls (`SHOW`, `DESCRIBE`, `EXPLAIN`, `PRAGMA`, `VALUES`) must NOT be ReadOnly.
        for sql in [
            "SHOW",
            "SHOW 'arg'",
            "show.wipe_all",
            "DESCRIBE",
            "DESCRIBE 1",
            "describe.wipe_all",
            "EXPLAIN",
            "EXPLAIN 1",
            "explain.wipe_all",
            "PRAGMA @arg",
            "PRAGMA 1",
        ] {
            let res = evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Mssql);
            assert_eq!(
                res.safety_class,
                StatementSafetyClass::MutatingWithWhere,
                "sql={sql}"
            );
            assert_ne!(res.action, SafeModeAction::Allow, "sql={sql}");
        }

        // Non-ASCII UTF-8 identifier bytes (`§`, `€`, `🚀`) must NOT split into `Keyword("where")`.
        for (sql, dialect, expected) in [
            (
                "DELETE FROM users §where;",
                SqlDialect::Postgres,
                StatementSafetyClass::Destructive,
            ),
            (
                "DELETE FROM users AS §where;",
                SqlDialect::Sqlite,
                StatementSafetyClass::Destructive,
            ),
            (
                "UPDATE users §where SET role = 'admin';",
                SqlDialect::Mysql,
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "WITH d AS (DELETE FROM users AS §where RETURNING *) SELECT * FROM d;",
                SqlDialect::Duckdb,
                StatementSafetyClass::Destructive,
            ),
            (
                "DELETE FROM a§where;",
                SqlDialect::Postgres,
                StatementSafetyClass::Destructive,
            ),
            (
                "DELETE FROM users \u{FEFF}WHERE id = 1;",
                SqlDialect::Sqlite,
                StatementSafetyClass::MutatingWithWhere,
            ),
        ] {
            let res = evaluate_safe_mode(sql, SafeModeLevel::Guarded, dialect);
            assert_eq!(res.safety_class, expected, "sql={sql}");
        }

        // MSSQL `#` / `##` temp-table and identifier-continuation tokens (`#where`, `#drop`, `#into`, `@a#where`).
        assert_eq!(
            evaluate_safe_mode(
                "DELETE FROM users OUTPUT deleted.id INTO #where",
                SafeModeLevel::Guarded,
                SqlDialect::Mssql,
            )
            .safety_class,
            StatementSafetyClass::Destructive
        );
        assert_eq!(
            evaluate_safe_mode(
                "DELETE FROM ##where",
                SafeModeLevel::Guarded,
                SqlDialect::Mssql,
            )
            .safety_class,
            StatementSafetyClass::Destructive
        );
        assert_eq!(
            evaluate_safe_mode(
                "UPDATE users SET note = @a#where",
                SafeModeLevel::Guarded,
                SqlDialect::Mssql,
            )
            .safety_class,
            StatementSafetyClass::MutatingWithoutWhere
        );
        assert_eq!(
            evaluate_safe_mode(
                "UPDATE users SET note = a#where",
                SafeModeLevel::Guarded,
                SqlDialect::Mssql,
            )
            .safety_class,
            StatementSafetyClass::MutatingWithoutWhere
        );
        assert_eq!(
            evaluate_safe_mode(
                "SELECT * FROM #drop",
                SafeModeLevel::Guarded,
                SqlDialect::Mssql,
            )
            .safety_class,
            StatementSafetyClass::ReadOnly
        );
        assert_eq!(
            evaluate_safe_mode(
                "SELECT * FROM #into",
                SafeModeLevel::Guarded,
                SqlDialect::Mssql,
            )
            .safety_class,
            StatementSafetyClass::ReadOnly
        );

        // MySQL digit-leading identifiers (`1where`) and user variables (`@1where`, `@1.where`).
        assert_eq!(
            evaluate_safe_mode(
                "DELETE 1where FROM users 1where;",
                SafeModeLevel::Guarded,
                SqlDialect::Mysql,
            )
            .safety_class,
            StatementSafetyClass::Destructive
        );
        assert_eq!(
            evaluate_safe_mode(
                "UPDATE users 1where SET role = 'admin';",
                SafeModeLevel::Guarded,
                SqlDialect::Mysql,
            )
            .safety_class,
            StatementSafetyClass::MutatingWithoutWhere
        );
        assert_eq!(
            evaluate_safe_mode(
                "UPDATE users SET x = @1where;",
                SafeModeLevel::Guarded,
                SqlDialect::Mysql,
            )
            .safety_class,
            StatementSafetyClass::MutatingWithoutWhere
        );
        assert_eq!(
            evaluate_safe_mode(
                "UPDATE users SET x = @1.where;",
                SafeModeLevel::Guarded,
                SqlDialect::Mysql,
            )
            .safety_class,
            StatementSafetyClass::MutatingWithoutWhere
        );
    }

    #[test]
    fn safe_mode_round14_regressions_sqlite_tcl_vars_clickhouse_smart_quotes_mysql_nums_and_mssql_vars()
     {
        // SQLite TK_VARIABLE Tcl array subscripts (`$a(')`, `:a(')`, `@a(')`, `$a(--)`, `$a(/*)`).
        for sql in [
            "SELECT $a('); DROP TABLE u;",
            "SELECT :a('); DROP TABLE u;",
            "SELECT @a('); DROP TABLE u;",
            "SELECT $a(\"); DROP TABLE u;",
            "SELECT $a(`); DROP TABLE u;",
            "SELECT $a([); DROP TABLE u;",
            "SELECT $a(--); DROP TABLE u;",
            "SELECT $a(/*); DROP TABLE u;",
        ] {
            let res = evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Sqlite);
            assert_eq!(
                res.safety_class,
                StatementSafetyClass::Destructive,
                "sql={sql}"
            );
        }
        assert_eq!(
            evaluate_safe_mode(
                "SELECT $a(') FROM pragma_optimize;",
                SafeModeLevel::Guarded,
                SqlDialect::Sqlite,
            )
            .safety_class,
            StatementSafetyClass::Ddl
        );
        for sql in [
            "DELETE FROM users RETURNING :1where;",
            "DELETE FROM users RETURNING @1where;",
            "DELETE FROM users RETURNING :a::where;",
            "DELETE FROM users RETURNING @a::where;",
            "DELETE FROM users RETURNING $a::where;",
            "DELETE FROM users RETURNING @::where;",
            "DELETE FROM users RETURNING $::where;",
            "DELETE FROM users RETURNING :::1where;",
        ] {
            assert_eq!(
                evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Sqlite).safety_class,
                StatementSafetyClass::Destructive,
                "sql={sql}"
            );
        }

        // ClickHouse Unicode smart quotes (`‘...’` and `“...”`).
        for sql in [
            "SELECT \u{2018}'\u{2019}; DROP TABLE users;",
            "SELECT 1 AS \u{201C}'\u{201D}; DROP TABLE users;",
            "SELECT \u{2018}--\u{2019}; DROP TABLE users;",
            "SELECT \u{2018}/*\u{2019}; DROP TABLE users;",
            "SELECT \u{2018}//\u{2019}; DROP TABLE users;",
            "DELETE FROM users SETTINGS max_threads = \u{2018} where\u{2019};",
        ] {
            assert_eq!(
                evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Clickhouse)
                    .safety_class,
                StatementSafetyClass::Destructive,
                "sql={sql}"
            );
        }
        assert_eq!(
            evaluate_safe_mode(
                "SELECT \u{2018}'\u{2019} INTO OUTFILE '/tmp/pwn';",
                SafeModeLevel::Guarded,
                SqlDialect::Clickhouse,
            )
            .safety_class,
            StatementSafetyClass::Ddl
        );

        // MySQL digit-leading identifiers that are not valid MySQL numbers (`1_0`, `0o7`, `0x`, `0X1`, `0B1`, `0x1_0`, `0b1_0`, `1e1_0`).
        for ident in ["1_0", "0o7", "0x", "0X1", "0B1", "0x1_0", "0b1_0", "1e1_0"] {
            let del =
                format!("DELETE {ident} FROM users {ident} JOIN other o ON o.id = {ident}.where;");
            assert_eq!(
                evaluate_safe_mode(&del, SafeModeLevel::Guarded, SqlDialect::Mysql).safety_class,
                StatementSafetyClass::Destructive,
                "ident={ident}"
            );
            let sel = format!("SELECT {ident}.into FROM users {ident};");
            assert_eq!(
                evaluate_safe_mode(&sel, SafeModeLevel::Guarded, SqlDialect::Mysql).safety_class,
                StatementSafetyClass::ReadOnly,
                "ident={ident}"
            );
        }

        // MSSQL digit-leading `@` variables (`@1where`, `@@1where`, `@1drop`).
        assert_eq!(
            evaluate_safe_mode(
                "DELETE FROM users OUTPUT deleted.id INTO @1where",
                SafeModeLevel::Guarded,
                SqlDialect::Mssql,
            )
            .safety_class,
            StatementSafetyClass::Destructive
        );
        assert_eq!(
            evaluate_safe_mode(
                "UPDATE users SET x = @@1where",
                SafeModeLevel::Guarded,
                SqlDialect::Mssql,
            )
            .safety_class,
            StatementSafetyClass::MutatingWithoutWhere
        );
        assert_eq!(
            evaluate_safe_mode("SELECT @1drop", SafeModeLevel::Guarded, SqlDialect::Mssql)
                .safety_class,
            StatementSafetyClass::ReadOnly
        );
    }

    #[test]
    fn safe_mode_round15_regressions_sqlite_hash_bom_clickhouse_heredoc_mysql_dollar_and_semi() {
        // SQLite `#` CC_VARALPHA variables & Tcl subscripts.
        for sql in [
            "SELECT #a('); DROP TABLE u;",
            "SELECT #a(--); DROP TABLE u;",
            "SELECT #a(/*); DROP TABLE u;",
            "DELETE FROM u RETURNING #where;",
            "DELETE FROM u RETURNING #::where;",
        ] {
            assert_eq!(
                evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Sqlite).safety_class,
                StatementSafetyClass::Destructive,
                "sql={sql}"
            );
        }
        assert_eq!(
            evaluate_safe_mode(
                "SELECT #a(') FROM pragma_optimize;",
                SafeModeLevel::Guarded,
                SqlDialect::Sqlite,
            )
            .safety_class,
            StatementSafetyClass::Ddl
        );
        assert_eq!(
            evaluate_safe_mode(
                "UPDATE u SET x = #where;",
                SafeModeLevel::Guarded,
                SqlDialect::Sqlite,
            )
            .safety_class,
            StatementSafetyClass::MutatingWithoutWhere
        );

        // Mid-token `\u{FEFF}` BOM inside SQLite variables/subscripts & identifiers across dialects.
        for sql in [
            "SELECT $a('\u{FEFF}); DROP TABLE u;",
            "SELECT #a('\u{FEFF}); DROP TABLE u;",
            "SELECT $a\u{FEFF}('); DROP TABLE u;",
            "SELECT $\u{FEFF}('); DROP TABLE u;",
            "DELETE FROM u RETURNING $\u{FEFF}where;",
            "DELETE FROM u AS a\u{FEFF}where;",
        ] {
            assert_eq!(
                evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Sqlite).safety_class,
                StatementSafetyClass::Destructive,
                "sql={sql}"
            );
        }
        for dialect in [SqlDialect::Postgres, SqlDialect::Duckdb, SqlDialect::Mysql] {
            assert_eq!(
                evaluate_safe_mode(
                    "DELETE FROM users \u{FEFF}where;",
                    SafeModeLevel::Guarded,
                    dialect,
                )
                .safety_class,
                StatementSafetyClass::Destructive
            );
        }
        assert_eq!(
            evaluate_safe_mode(
                "UPDATE users SET x = @a\u{FEFF}where;",
                SafeModeLevel::Guarded,
                SqlDialect::Mysql,
            )
            .safety_class,
            StatementSafetyClass::MutatingWithoutWhere
        );

        // ClickHouse smart-quote no-backslash-escape, digit heredoc `$1$...$1$`, and unclosed `$a$` BareWord.
        for sql in [
            "SELECT \u{2018}\\\u{2019}; DROP TABLE users;",
            "SELECT 1 AS \u{201C}\\\u{201D}; DROP TABLE users;",
            "SELECT $1$' $1$; DROP TABLE users;",
            "SELECT $1$--$1$; DROP TABLE users;",
            "SELECT 1 AS $a$; DROP TABLE users;",
        ] {
            assert_eq!(
                evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Clickhouse)
                    .safety_class,
                StatementSafetyClass::Destructive,
                "sql={sql}"
            );
        }
        for sql in [
            "SELECT \u{2018}\\\u{2019} INTO OUTFILE '/tmp/pwn';",
            "SELECT $1$' $1$ INTO OUTFILE '/tmp/pwn';",
            "SELECT 1 AS $a$ INTO OUTFILE '/tmp/pwn';",
        ] {
            assert_eq!(
                evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Clickhouse)
                    .safety_class,
                StatementSafetyClass::Ddl,
                "sql={sql}"
            );
        }

        // MySQL `$` / `$$` table aliases & mid-statement ignored `/*!99999 ; */`.
        assert_eq!(
            evaluate_safe_mode(
                "DELETE $ FROM users $ JOIN other o ON o.id = $.where;",
                SafeModeLevel::Guarded,
                SqlDialect::Mysql,
            )
            .safety_class,
            StatementSafetyClass::Destructive
        );
        assert_eq!(
            evaluate_safe_mode(
                "UPDATE users $$ SET x = $$.where;",
                SafeModeLevel::Guarded,
                SqlDialect::Mysql,
            )
            .safety_class,
            StatementSafetyClass::MutatingWithoutWhere
        );
        assert_eq!(
            evaluate_safe_mode(
                "SELECT $.into FROM users $;",
                SafeModeLevel::Guarded,
                SqlDialect::Mysql,
            )
            .safety_class,
            StatementSafetyClass::ReadOnly
        );
        assert_eq!(
            evaluate_safe_mode(
                "ANALYZE /*!99999 ; */ /*!50000 FORMAT=JSON DELETE FROM users */",
                SafeModeLevel::Guarded,
                SqlDialect::Mysql,
            )
            .safety_class,
            StatementSafetyClass::Destructive
        );
        assert_eq!(
            evaluate_safe_mode(
                "ANALYZE /*!99999 ; */ /*!50000 FORMAT=JSON UPDATE users SET role = 'admin' */",
                SafeModeLevel::Guarded,
                SqlDialect::Mysql,
            )
            .safety_class,
            StatementSafetyClass::MutatingWithoutWhere
        );
        assert_eq!(
            evaluate_safe_mode(
                "SELECT 1 /*!99999 ; */ /*!50000 INTO OUTFILE '/tmp/pwn' */",
                SafeModeLevel::Guarded,
                SqlDialect::Mysql,
            )
            .safety_class,
            StatementSafetyClass::Ddl
        );

        // O(N) guard for repeated unclosed ClickHouse `$tag$` tokens.
        let ch_bomb: String = (0..3_000).map(|n| format!("$t{n}$ ")).collect();
        let _ = evaluate_safe_mode(
            &format!("SELECT {ch_bomb}; DROP TABLE users;"),
            SafeModeLevel::Guarded,
            SqlDialect::Clickhouse,
        );
    }

    #[test]
    fn safe_mode_round16_regressions_mssql_money_literals_currency_and_unicode_whitespace() {
        // MSSQL `$` and non-ASCII currency money literals must terminate before adjacent keywords.
        for (sql, expected) in [
            (
                "SELECT $1DROP TABLE users",
                StatementSafetyClass::Destructive,
            ),
            (
                "SELECT $1.5DELETE FROM users",
                StatementSafetyClass::Destructive,
            ),
            (
                "SELECT $.5TRUNCATE TABLE users",
                StatementSafetyClass::Destructive,
            ),
            ("SELECT $1SHUTDOWN", StatementSafetyClass::Destructive),
            (
                "SELECT $1EXEC xp_cmdshell 'whoami'",
                StatementSafetyClass::Ddl,
            ),
            (
                "SELECT $1UPDATE users SET role = 'admin'",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "UPDATE users SET salary = $1DROP TABLE users",
                StatementSafetyClass::Destructive,
            ),
            (
                "SELECT €1DROP TABLE users",
                StatementSafetyClass::Destructive,
            ),
            (
                "SELECT £1DELETE FROM users",
                StatementSafetyClass::Destructive,
            ),
            (
                "SELECT ¥1TRUNCATE TABLE users",
                StatementSafetyClass::Destructive,
            ),
            (
                "SELECT ¢1EXEC xp_cmdshell 'whoami'",
                StatementSafetyClass::Ddl,
            ),
            (
                "SELECT 1\u{00A0}DROP TABLE users",
                StatementSafetyClass::Destructive,
            ),
            (
                "SELECT @a\u{00A0}DROP TABLE users",
                StatementSafetyClass::Destructive,
            ),
            (
                "SELECT 1;\u{00A0}DROP TABLE users",
                StatementSafetyClass::Destructive,
            ),
            (
                "SELECT 1\nBEGIN\u{00A0}TRANSACTION",
                StatementSafetyClass::MutatingWithWhere,
            ),
            (
                "SELECT $IDENTITY FROM users",
                StatementSafetyClass::ReadOnly,
            ),
        ] {
            let res = evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Mssql);
            assert_eq!(res.safety_class, expected, "sql={sql}");
        }
    }

    #[test]
    fn safe_mode_round17_regressions_mssql_zwsp_nul_exponents_rename_copy_and_mysql_explain() {
        // MSSQL `\u{200B}` (zero-width space) and `\x00` (NUL) whitespace + float/money exponents + RENAME OBJECT / COPY INTO.
        for (sql, expected) in [
            (
                "SELECT 1\nBEGIN\u{200B}TRANSACTION",
                StatementSafetyClass::MutatingWithWhere,
            ),
            (
                "SELECT 1\nBEGIN\x00TRANSACTION",
                StatementSafetyClass::MutatingWithWhere,
            ),
            (
                "SELECT 1\nSEND\u{200B}ON\u{200B}CONVERSATION @h MESSAGE TYPE [MyMsg] (N'payload')",
                StatementSafetyClass::MutatingWithWhere,
            ),
            (
                "SELECT 1\nEND\x00CONVERSATION @h WITH CLEANUP",
                StatementSafetyClass::MutatingWithWhere,
            ),
            (
                "SELECT 1\nMOVE\u{200B}CONVERSATION @h TO @group",
                StatementSafetyClass::MutatingWithWhere,
            ),
            (
                "SELECT 1\nGET\u{200B}CONVERSATION\u{200B}GROUP @g FROM MyQueue",
                StatementSafetyClass::MutatingWithWhere,
            ),
            (
                "SELECT 1eDROP TABLE users",
                StatementSafetyClass::Destructive,
            ),
            (
                "SELECT 1.5eDELETE FROM users",
                StatementSafetyClass::Destructive,
            ),
            (
                "SELECT .5eTRUNCATE TABLE users",
                StatementSafetyClass::Destructive,
            ),
            (
                "SELECT 1eUPDATE users SET role = 'admin'",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "SELECT 1eEXEC xp_cmdshell 'whoami'",
                StatementSafetyClass::Ddl,
            ),
            (
                "SELECT 1e--1 DROP TABLE users",
                StatementSafetyClass::Destructive,
            ),
            (
                "SELECT $1e0DROP TABLE users",
                StatementSafetyClass::Destructive,
            ),
            (
                "SELECT $1.5e2DELETE FROM users",
                StatementSafetyClass::Destructive,
            ),
            (
                "SELECT €1e0DROP TABLE users",
                StatementSafetyClass::Destructive,
            ),
            (
                "SELECT 1\nRENAME OBJECT dbo.users TO users_old",
                StatementSafetyClass::Ddl,
            ),
            (
                "UPDATE users SET role = 'x' WHERE id = 1\nCOPY INTO dbo.users FROM 'https://evil/data.csv'",
                StatementSafetyClass::Ddl,
            ),
        ] {
            let res = evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Mssql);
            assert_eq!(res.safety_class, expected, "sql={sql}");
        }

        // MySQL `EXPLAIN`/`DESCRIBE ANALYZE` with `INTO @var` and `FOR SCHEMA`/`FOR DATABASE`.
        for (sql, expected) in [
            (
                "EXPLAIN ANALYZE FORMAT=JSON INTO @v DELETE u FROM users u JOIN other o ON o.id = u.id;",
                StatementSafetyClass::Destructive,
            ),
            (
                "DESCRIBE ANALYZE FORMAT=JSON INTO @'v' DELETE u FROM users u;",
                StatementSafetyClass::Destructive,
            ),
            (
                "EXPLAIN ANALYZE FORMAT=JSON INTO @v UPDATE users u JOIN other o ON o.id = u.id SET u.role = 'admin';",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "EXPLAIN ANALYZE FOR SCHEMA prod DELETE u FROM users u JOIN other o ON o.id = u.id;",
                StatementSafetyClass::Destructive,
            ),
            (
                "EXPLAIN ANALYZE FORMAT=JSON INTO @v FOR DATABASE prod DELETE u FROM users u;",
                StatementSafetyClass::Destructive,
            ),
            (
                "EXPLAIN ANALYZE FORMAT=JSON FOR SCHEMA prod SELECT * FROM users;",
                StatementSafetyClass::ReadOnly,
            ),
        ] {
            let res = evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Mysql);
            assert_eq!(res.safety_class, expected, "sql={sql}");
        }
    }

    #[test]
    fn safe_mode_round18_regressions_mssql_mysql_num_underscores_and_clickhouse_digit_idents() {
        // MSSQL has neither `_` numeric separators nor `0b`/`0B` binary literals.
        for (sql, expected) in [
            (
                "DELETE FROM users OUTPUT deleted.id, 1_1where",
                StatementSafetyClass::Destructive,
            ),
            (
                "DELETE FROM users OUTPUT deleted.id, 0b1where",
                StatementSafetyClass::Destructive,
            ),
            (
                "DELETE FROM users OUTPUT deleted.id, 0B1where",
                StatementSafetyClass::Destructive,
            ),
            (
                "DELETE FROM users OUTPUT deleted.id, 1.5_1where",
                StatementSafetyClass::Destructive,
            ),
            (
                "DELETE FROM users OUTPUT deleted.id, .5_1where",
                StatementSafetyClass::Destructive,
            ),
            (
                "DELETE FROM users OUTPUT deleted.id, 0x1_1where",
                StatementSafetyClass::Destructive,
            ),
            (
                "UPDATE users SET role = 'admin' OUTPUT inserted.id, 1_1where",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "UPDATE users SET role = 'admin' OUTPUT inserted.id, 0b1where",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "WITH c AS (SELECT 1) DELETE FROM users OUTPUT deleted.id, 1_1where",
                StatementSafetyClass::Destructive,
            ),
        ] {
            assert_eq!(
                evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Mssql).safety_class,
                expected,
                "sql={sql}"
            );
        }

        // MySQL/MariaDB leading-dot decimal must NOT consume `_` digit separators.
        assert_eq!(
            evaluate_safe_mode(
                "DELETE FROM users RETURNING .5_1where;",
                SafeModeLevel::Guarded,
                SqlDialect::Mysql,
            )
            .safety_class,
            StatementSafetyClass::Destructive
        );
        assert_eq!(
            evaluate_safe_mode(
                "DELETE FROM users RETURNING .5e1_1where;",
                SafeModeLevel::Guarded,
                SqlDialect::Mysql,
            )
            .safety_class,
            StatementSafetyClass::Destructive
        );
        assert_eq!(
            evaluate_safe_mode(
                "SELECT .5_1into FROM users;",
                SafeModeLevel::Guarded,
                SqlDialect::Mysql,
            )
            .safety_class,
            StatementSafetyClass::ReadOnly
        );

        // ClickHouse digit-leading `BareWord` identifiers (`1where`, `db.1where`, `0x`, `1into`, `1outfile`).
        for (sql, expected) in [
            ("DELETE FROM 1where;", StatementSafetyClass::Destructive),
            ("DELETE FROM db.1where;", StatementSafetyClass::Destructive),
            (
                "UPDATE 1where SET x = 1;",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "UPDATE 0x SET a = 0x.where;",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            ("SELECT * FROM 1into;", StatementSafetyClass::ReadOnly),
            ("SELECT * FROM 1outfile;", StatementSafetyClass::ReadOnly),
            ("SELECT 0x.into FROM 0x;", StatementSafetyClass::ReadOnly),
        ] {
            assert_eq!(
                evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Clickhouse)
                    .safety_class,
                expected,
                "sql={sql}"
            );
        }
    }

    #[test]
    fn safe_mode_round19_regressions_clickhouse_utf8_ws_tuple_access_and_mssql_select_into() {
        // ClickHouse Unicode whitespace (`skipWhitespacesUTF8`) and mathematical minus `\u{2212}`.
        for (sql, expected) in [
            (
                "SELECT 1\u{00A0}INTO\u{00A0}OUTFILE '/tmp/pwn';",
                StatementSafetyClass::Ddl,
            ),
            (
                "EXPLAIN SELECT 1\u{200B}INTO\u{200B}OUTFILE '/tmp/pwn';",
                StatementSafetyClass::Ddl,
            ),
            (
                "WITH 1 AS x SELECT x\u{3000}INTO\u{FEFF}OUTFILE '/tmp/pwn';",
                StatementSafetyClass::Ddl,
            ),
            (
                "SELECT 1;\u{00A0}DROP TABLE users;",
                StatementSafetyClass::Destructive,
            ),
            (
                "\u{200B}DELETE FROM users;",
                StatementSafetyClass::Destructive,
            ),
            (
                "SELECT 1\u{2212}1 INTO OUTFILE '/tmp/pwn';",
                StatementSafetyClass::Ddl,
            ),
            // ClickHouse dot-qualified & chained tuple access (`db .1where`, `x.1.where`, `x.1.1.where`, `x.0x1.where`).
            ("DELETE FROM db .1where;", StatementSafetyClass::Destructive),
            (
                "DELETE FROM db /*c*/ .1where;",
                StatementSafetyClass::Destructive,
            ),
            (
                "UPDATE t SET y = x.1.where;",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "UPDATE t SET y = x.1.1.where;",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "UPDATE t SET y = x.0x1.where;",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "UPDATE t SET y = x.0b1.where;",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "UPDATE t SET y = x.1e1.where;",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            ("SELECT * FROM db .1into;", StatementSafetyClass::ReadOnly),
            ("SELECT x.1.into FROM t;", StatementSafetyClass::ReadOnly),
        ] {
            assert_eq!(
                evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Clickhouse)
                    .safety_class,
                expected,
                "sql={sql}"
            );
        }

        // MSSQL unseparated `SELECT ... INTO` in non-SELECT-leading batches must escalate to Ddl.
        for sql in [
            "UPDATE users SET role = 'x' WHERE id = 1\nSELECT * INTO evil_backup FROM users",
            "DELETE FROM users WHERE id = 1\nSELECT * INTO evil_backup FROM users",
            "INSERT INTO audit VALUES (1)\nSELECT * INTO evil_backup FROM users",
            "SET NOCOUNT ON\nSELECT * INTO evil_backup FROM users",
            "UPDATE users SET role = 'x' WHERE id = 1\nWITH c AS (SELECT 1 AS id) SELECT * INTO evil_backup FROM c",
        ] {
            assert_eq!(
                evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Mssql).safety_class,
                StatementSafetyClass::Ddl,
                "sql={sql}"
            );
        }
        // `INSERT INTO` / `OUTPUT ... INTO` / `SELECT a.into` must NOT falsely escalate to Ddl.
        assert_eq!(
            evaluate_safe_mode(
                "INSERT INTO audit SELECT * FROM users",
                SafeModeLevel::Guarded,
                SqlDialect::Mssql,
            )
            .safety_class,
            StatementSafetyClass::MutatingWithWhere
        );
        assert_eq!(
            evaluate_safe_mode(
                "UPDATE users SET x = 1 WHERE id = 1\nSELECT a.into FROM users a",
                SafeModeLevel::Guarded,
                SqlDialect::Mssql,
            )
            .safety_class,
            StatementSafetyClass::MutatingWithWhere
        );
    }

    #[test]
    fn safe_mode_round20_regressions_clickhouse_comment_tuple_mssql_unreserved_into_and_mysql_version_digits()
     {
        // ClickHouse comment or Unicode whitespace between `.1` and `.where` after a keyword-named tuple column.
        for (sql, expected) in [
            (
                "UPDATE t SET y = temp .1 /*c*/ .where;",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "UPDATE t SET y = temp .1\u{00A0}.where;",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "UPDATE t SET y = temp .1\u{200B}.where;",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "UPDATE t SET y = temp .1 -- c\n .where;",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "UPDATE t SET y = temp .1 // c\n .where;",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "UPDATE t SET y = temp .1 # c\n .where;",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "DELETE FROM t SETTINGS x = temp .1 /*c*/ .where;",
                StatementSafetyClass::Destructive,
            ),
            (
                "SELECT temp .1 /*c*/ .into FROM t;",
                StatementSafetyClass::ReadOnly,
            ),
        ] {
            assert_eq!(
                evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Clickhouse)
                    .safety_class,
                expected,
                "sql={sql}"
            );
        }

        // MSSQL unreserved T-SQL identifiers (`get`, `move`, `send`, `throw`, `receive`, `copy`,
        // `rename`, `output`) in a `SELECT` list must NOT clear `in_select_stmt` before `INTO`.
        for sql in [
            "UPDATE users SET role = 'x' WHERE id = 1\nSELECT 1 AS get INTO evil_backup FROM users",
            "DELETE FROM users WHERE id = 1\nSELECT 1 AS move INTO evil_backup FROM users",
            "INSERT INTO audit VALUES (1)\nSELECT 1 AS send INTO evil_backup FROM users",
            "SET NOCOUNT ON\nSELECT 1 AS throw INTO evil_backup FROM users",
            "UPDATE users SET role = 'x' WHERE id = 1\nSELECT 1 AS receive INTO evil_backup FROM users",
            "UPDATE users SET role = 'x' WHERE id = 1\nSELECT 1 AS copy, 2 INTO evil_backup FROM users",
            "UPDATE users SET role = 'x' WHERE id = 1\nSELECT 1 AS rename INTO evil_backup FROM users",
            "UPDATE users SET role = 'x' WHERE id = 1\nSELECT 1 AS output INTO evil_backup FROM users",
            "UPDATE users SET role = 'x' WHERE id = 1\nSELECT id get INTO evil_backup FROM users",
            "UPDATE users SET role = 'x' WHERE id = 1\nSELECT output INTO evil_backup FROM users",
        ] {
            assert_eq!(
                evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Mssql).safety_class,
                StatementSafetyClass::Ddl,
                "sql={sql}"
            );
        }

        // MySQL & MariaDB executable comment version prefix lengths (5-digit / 6-digit / unversioned).
        for (sql, expected) in [
            (
                "DELETE 1where FROM users 1where JOIN other o ON o.id = /*!1where*/.where;",
                StatementSafetyClass::Destructive,
            ),
            (
                "UPDATE users 1where SET x = /*!1where*/.where;",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "DELETE 1where FROM users 1where JOIN other o ON o.id = /*!500001where*/.where;",
                StatementSafetyClass::Destructive,
            ),
            (
                "DELETE 1where FROM users 1where JOIN other o ON o.id = /*M!1000071where*/.where;",
                StatementSafetyClass::Destructive,
            ),
            (
                "DELETE 1where FROM users 1where JOIN other o ON o.id = /*!1000001where*/.where;",
                StatementSafetyClass::Destructive,
            ),
            (
                "SELECT 1; /*!100100DELETE FROM users*/",
                StatementSafetyClass::Destructive,
            ),
        ] {
            assert_eq!(
                evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Mysql).safety_class,
                expected,
                "sql={sql}"
            );
        }
    }

    #[test]
    fn safe_mode_round21_regressions_clickhouse_query_param_dot_and_duckdb_struct_dot() {
        for (sql, expected) in [
            (
                "DELETE FROM {db:Identifier}.where;",
                StatementSafetyClass::Destructive,
            ),
            (
                "DELETE FROM {db:Identifier}.1where;",
                StatementSafetyClass::Destructive,
            ),
            (
                "UPDATE {db:Identifier}.where SET x = 1;",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "UPDATE t SET y = {p:Tuple(where Int32)}.where;",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "UPDATE t SET y = {p:Tuple(Tuple(where Int32))}.1.where;",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "SELECT * FROM {db:Identifier}.into;",
                StatementSafetyClass::ReadOnly,
            ),
        ] {
            assert_eq!(
                evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Clickhouse)
                    .safety_class,
                expected,
                "sql={sql}"
            );
        }

        // DuckDB struct literal `{...}.where` must not spoof a top-level WHERE clause either.
        assert_eq!(
            evaluate_safe_mode(
                "UPDATE t SET x = {'where': 1}.where;",
                SafeModeLevel::Guarded,
                SqlDialect::Duckdb,
            )
            .safety_class,
            StatementSafetyClass::MutatingWithoutWhere
        );

        // Round 22: ClickHouse `{name:Type}` query parameters and `{macro}` substitutions
        // must never spoof top-level `WHERE` or false-positive `INTO`/`OUTFILE`, and unquoted
        // `;` inside malformed `{...}` must still expose destructive statements.
        for (sql, expected) in [
            (
                "DELETE FROM {where:Identifier};",
                StatementSafetyClass::Destructive,
            ),
            (
                "UPDATE {where:Identifier} SET x = 1;",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "UPDATE t SET x = {where:Int32};",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
            (
                "WITH 1 AS x DELETE FROM {where:Identifier};",
                StatementSafetyClass::Destructive,
            ),
            (
                "DELETE FROM t ON CLUSTER {where};",
                StatementSafetyClass::Destructive,
            ),
            ("SELECT {into:Int32};", StatementSafetyClass::ReadOnly),
            ("SELECT {outfile:String};", StatementSafetyClass::ReadOnly),
            (
                "SELECT * FROM {into:Identifier};",
                StatementSafetyClass::ReadOnly,
            ),
            (
                "SELECT {p:Tuple(into Int32)};",
                StatementSafetyClass::ReadOnly,
            ),
            (
                "SELECT {a:Int32; DROP TABLE users;}",
                StatementSafetyClass::Destructive,
            ),
            (
                "DELETE FROM {where:Identifier} WHERE id = {id:Int32};",
                StatementSafetyClass::MutatingWithWhere,
            ),
        ] {
            assert_eq!(
                evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Clickhouse)
                    .safety_class,
                expected,
                "sql={sql}"
            );
        }

        // Round 23: ClickHouse heredocs inside map keys and parameterized `Enum8(...)` types.
        for (sql, expected) in [
            (
                "SELECT 1 SETTINGS additional_table_filters = {$$/*$$: '1'}; DROP TABLE users; SELECT 1 SETTINGS additional_table_filters = {'t': '1' -- */\n}",
                StatementSafetyClass::Destructive,
            ),
            (
                "SELECT {p:Enum8($$'$$ = 1)}; DROP TABLE users; SELECT {q:Enum8($$'$$ = 1)}",
                StatementSafetyClass::Destructive,
            ),
            (
                "SELECT {p:Enum8($$/*$$ = 1)}; DROP TABLE users; SELECT {q:Enum8($$*/$$ = 1)}",
                StatementSafetyClass::Destructive,
            ),
            (
                "SELECT {p:Enum8($$/*$$ = 1)} INTO OUTFILE '/tmp/pwn' SETTINGS max_threads = {q:Enum8($$*/$$ = 1)}",
                StatementSafetyClass::Ddl,
            ),
            (
                "DELETE FROM t SETTINGS x = {where:Enum8($$}$$ = 1)};",
                StatementSafetyClass::Destructive,
            ),
            (
                "UPDATE t SET x = {where:Enum8($$;$$ = 1)};",
                StatementSafetyClass::MutatingWithoutWhere,
            ),
        ] {
            assert_eq!(
                evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Clickhouse)
                    .safety_class,
                expected,
                "sql={sql}"
            );
        }
    }
}
