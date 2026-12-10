use crate::lexer::{SqlDialect, SqlTokenKind, tokenize};

const NEWLINE_CLAUSES: &[&str] = &[
    "SELECT",
    "FROM",
    "WHERE",
    "GROUP",
    "HAVING",
    "ORDER",
    "LIMIT",
    "OFFSET",
    "JOIN",
    "LEFT",
    "RIGHT",
    "INNER",
    "OUTER",
    "FULL",
    "CROSS",
    "UNION",
    "INTERSECT",
    "EXCEPT",
    "SET",
    "VALUES",
    "RETURNING",
];

/// Format SQL text cleanly (`Beautify ⌘I`), preserving string literals and comments verbatim.
#[must_use]
pub fn beautify_sql(src: &str, dialect: SqlDialect) -> String {
    let tokens = tokenize(src, dialect);
    let mut out = String::with_capacity(src.len() + 32);
    let mut paren_depth: usize = 0;
    let mut prev_was_join_prefix = false;
    let mut prev_was_keyword = false;
    let mut need_space = false;

    for tok in &tokens {
        match tok.kind {
            SqlTokenKind::Whitespace => {
                if !out.is_empty() && !out.ends_with('\n') && !out.ends_with('(') {
                    need_space = true;
                }
            }
            SqlTokenKind::Comment => {
                if need_space && !out.is_empty() && !out.ends_with('\n') {
                    out.push(' ');
                }
                let raw = tok.slice(src);
                out.push_str(raw);
                if raw.starts_with("--") || raw.starts_with('#') {
                    out.push('\n');
                    need_space = false;
                } else {
                    need_space = true;
                }
                prev_was_keyword = false;
            }
            SqlTokenKind::Keyword => {
                // Keywords immediately following `.` (e.g. `u.order`, `t.from`) are identifiers, not clauses.
                if out.ends_with('.') {
                    out.push_str(tok.slice(src));
                    prev_was_join_prefix = false;
                    prev_was_keyword = false;
                    need_space = true;
                    continue;
                }
                let upper = tok.slice(src).to_ascii_uppercase();
                let starts_clause = paren_depth == 0
                    && NEWLINE_CLAUSES.contains(&upper.as_str())
                    && !((upper == "JOIN" || upper == "OUTER") && prev_was_join_prefix);

                if starts_clause && !out.is_empty() {
                    if !out.ends_with('\n') {
                        out.push('\n');
                    }
                } else if need_space && !out.is_empty() && !out.ends_with('\n') {
                    out.push(' ');
                }

                out.push_str(&upper);
                prev_was_join_prefix = matches!(
                    upper.as_str(),
                    "LEFT" | "RIGHT" | "INNER" | "OUTER" | "FULL" | "CROSS"
                );
                prev_was_keyword = true;
                need_space = true;
            }
            SqlTokenKind::Punctuation => {
                let s = tok.slice(src);
                match s {
                    "(" => {
                        if need_space && !out.is_empty() && !out.ends_with('\n') {
                            // Keep function calls like count(id) tight while preserving space after keywords like IN (, VALUES (, AND (.
                            if prev_was_keyword
                                || !out.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
                            {
                                out.push(' ');
                            }
                        }
                        out.push('(');
                        paren_depth += 1;
                        need_space = false;
                    }
                    ")" => {
                        paren_depth = paren_depth.saturating_sub(1);
                        out.push(')');
                        need_space = true;
                    }
                    "," => {
                        out.push(',');
                        need_space = true;
                    }
                    ";" => {
                        out.push(';');
                        out.push('\n');
                        need_space = false;
                    }
                    "." => {
                        out.push('.');
                        need_space = false;
                    }
                    _ => {
                        out.push_str(s);
                        need_space = true;
                    }
                }
                prev_was_join_prefix = false;
                prev_was_keyword = false;
            }
            _ => {
                if need_space
                    && !out.is_empty()
                    && !out.ends_with('\n')
                    && !out.ends_with('(')
                    && !out.ends_with('.')
                {
                    out.push(' ');
                }
                out.push_str(tok.slice(src));
                need_space = true;
                prev_was_join_prefix = false;
                prev_was_keyword = false;
            }
        }
    }

    out.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beautifies_inline_query_into_clauses() {
        let formatted = beautify_sql(
            "select u.email, count(o.id) as orders from users u left join orders o on o.customer_id = u.id where o.status = 'paid' group by u.email order by orders desc;",
            SqlDialect::Postgres,
        );
        assert!(formatted.contains("SELECT u.email, count(o.id) AS orders"));
        assert!(formatted.contains("\nFROM users u"));
        assert!(formatted.contains("\nLEFT JOIN orders o ON o.customer_id = u.id"));
        assert!(formatted.contains("\nWHERE o.status = 'paid'"));
        assert!(formatted.contains("\nGROUP BY u.email"));
        assert!(formatted.contains("\nORDER BY orders DESC;"));
    }

    #[test]
    fn preserves_left_outer_join_and_keyword_paren_spacing() {
        let formatted = beautify_sql(
            "select * from users u left outer join orders o on (o.user_id = u.id) where u.id in (1, 2, 3);",
            SqlDialect::Postgres,
        );
        assert!(formatted.contains("\nLEFT OUTER JOIN orders o ON (o.user_id = u.id)"));
        assert!(formatted.contains("\nWHERE u.id IN (1, 2, 3);"));
    }

    #[test]
    fn preserves_dot_qualified_keyword_columns_and_inline_block_comments() {
        let formatted = beautify_sql(
            "select /*+ hint */ t.order, t.set from items t where t.values > 0;",
            SqlDialect::Postgres,
        );
        assert!(formatted.contains("SELECT /*+ hint */ t.order, t.set"));
        assert!(formatted.contains("\nFROM items t"));
        assert!(formatted.contains("\nWHERE t.values > 0;"));
    }
}
