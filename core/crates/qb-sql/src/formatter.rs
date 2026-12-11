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
    let mut prev_keyword_is_fn = false;
    let mut prev_was_dot = false;
    let mut prev_kind: Option<SqlTokenKind> = None;
    let mut prev_byte_end: usize = 0;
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
                if raw.starts_with("--") || raw.starts_with('#') || raw.starts_with("//") {
                    out.push('\n');
                    need_space = false;
                } else {
                    need_space = true;
                }
                prev_was_keyword = false;
                prev_keyword_is_fn = false;
                prev_was_dot = false;
                prev_kind = Some(tok.kind);
                prev_byte_end = tok.byte_end;
            }
            SqlTokenKind::Keyword => {
                // Keywords immediately following `.` (e.g. `u.order`, `t.from`) are identifiers, not clauses.
                if prev_was_dot {
                    out.push_str(tok.slice(src));
                    prev_was_join_prefix = false;
                    prev_was_keyword = false;
                    prev_keyword_is_fn = false;
                    prev_was_dot = false;
                    prev_kind = Some(SqlTokenKind::Identifier);
                    prev_byte_end = tok.byte_end;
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
                prev_keyword_is_fn = matches!(upper.as_str(), "CAST" | "COALESCE");
                prev_was_dot = false;
                prev_kind = Some(tok.kind);
                prev_byte_end = tok.byte_end;
                need_space = true;
            }
            SqlTokenKind::Punctuation => {
                let s = tok.slice(src);
                match s {
                    "(" => {
                        let tight_fn_keyword =
                            prev_keyword_is_fn && prev_byte_end == tok.byte_start;
                        if need_space
                            && !tight_fn_keyword
                            && !out.is_empty()
                            && !out.ends_with('\n')
                        {
                            // Keep function calls like count(id) and CAST(x AS TEXT) tight while
                            // preserving space after keywords like IN (, VALUES (, AND (.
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
                prev_keyword_is_fn = false;
                prev_was_dot = s == ".";
                prev_kind = Some(tok.kind);
                prev_byte_end = tok.byte_end;
            }
            _ => {
                let tok_str = tok.slice(src);
                // Never fuse adjacent operators into a SQL comment opener (`1--2` -> `1 - - 2`, not `1 -- 2`).
                let forms_comment = (out.ends_with('-') && tok_str.starts_with('-'))
                    || (out.ends_with('/') && tok_str.starts_with('*'));
                let adjacent_op = !forms_comment
                    && tok.kind == SqlTokenKind::Operator
                    && prev_byte_end == tok.byte_start
                    && matches!(
                        prev_kind,
                        Some(SqlTokenKind::Operator | SqlTokenKind::Parameter)
                    );
                // MySQL `sql_lex.cc` parses `@'var'`, `` @`var` ``, `@"var"`, and `'user'@'host'`
                // strictly without whitespace after `@`; inserting a space breaks syntax or
                // silently turns `@'var'` into an empty variable aliased as `'var'`.
                let mysql_adjacent_at = dialect == SqlDialect::Mysql
                    && prev_byte_end == tok.byte_start
                    && ((prev_kind == Some(SqlTokenKind::Operator)
                        && out.ends_with('@')
                        && !out.ends_with("@@")
                        && matches!(
                            tok.kind,
                            SqlTokenKind::StringLiteral | SqlTokenKind::Identifier
                        )
                        && tok_str.starts_with(['\'', '"', '`']))
                        || (matches!(
                            prev_kind,
                            Some(SqlTokenKind::StringLiteral | SqlTokenKind::Identifier)
                        ) && ((tok.kind == SqlTokenKind::Operator && tok_str == "@")
                            || (tok.kind == SqlTokenKind::Parameter
                                && tok_str.starts_with('@')
                                && !tok_str.starts_with("@@")))));
                if need_space
                    && !adjacent_op
                    && !mysql_adjacent_at
                    && !out.is_empty()
                    && !out.ends_with('\n')
                    && !out.ends_with('(')
                    && !prev_was_dot
                {
                    out.push(' ');
                }
                out.push_str(tok_str);
                need_space = true;
                prev_was_join_prefix = false;
                prev_was_keyword = false;
                prev_keyword_is_fn = false;
                prev_was_dot = false;
                prev_kind = Some(tok.kind);
                prev_byte_end = tok.byte_end;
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

    #[test]
    fn preserves_sqlite_and_postgres_underscore_numeric_literals() {
        let sq = beautify_sql("select 1_000, 0x1_0, .5_5, 1e1_0;", SqlDialect::Sqlite);
        assert!(sq.contains("1_000"));
        assert!(sq.contains("0x1_0"));
        assert!(sq.contains(".5_5"));
        assert!(sq.contains("1e1_0"));

        let pg = beautify_sql("select 0x_1, 0b_1, 0o_7;", SqlDialect::Postgres);
        assert!(pg.contains("0x_1"));
        assert!(pg.contains("0b_1"));
        assert!(pg.contains("0o_7"));
    }

    #[test]
    fn preserves_mysql_quoted_user_variables_and_user_host_literals() {
        assert_eq!(
            beautify_sql("SET @'my-var' = 1;", SqlDialect::Mysql),
            "SET @'my-var' = 1;"
        );
        assert_eq!(
            beautify_sql("SET @`my-var` = 1;", SqlDialect::Mysql),
            "SET @`my-var` = 1;"
        );
        assert_eq!(
            beautify_sql("SET @\"my-var\" = 1;", SqlDialect::Mysql),
            "SET @\"my-var\" = 1;"
        );
        assert_eq!(
            beautify_sql("SELECT @'my-var';", SqlDialect::Mysql),
            "SELECT @'my-var';"
        );
        assert_eq!(
            beautify_sql("CREATE USER 'app'@'localhost';", SqlDialect::Mysql),
            "CREATE USER 'app'@'localhost';"
        );
        assert_eq!(
            beautify_sql("CREATE USER 'app'@localhost;", SqlDialect::Mysql),
            "CREATE USER 'app'@localhost;"
        );
        assert_eq!(
            beautify_sql("CREATE USER app@'127.0.0.1';", SqlDialect::Mysql),
            "CREATE USER app@'127.0.0.1';"
        );
    }

    #[test]
    fn preserves_clickhouse_hex_floating_point_literals() {
        assert_eq!(
            beautify_sql("SELECT 0x1p-2;", SqlDialect::Clickhouse),
            "SELECT 0x1p-2;"
        );
        assert_eq!(
            beautify_sql("SELECT 0x1.8p+1;", SqlDialect::Clickhouse),
            "SELECT 0x1.8p+1;"
        );
        assert_eq!(
            beautify_sql("SELECT 0x1.p-2 + 0x1_a.8_fp+1_0;", SqlDialect::Clickhouse),
            "SELECT 0x1.p-2 + 0x1_a.8_fp+1_0;"
        );
    }

    #[test]
    fn preserves_clickhouse_query_parameters_verbatim() {
        assert_eq!(
            beautify_sql(
                "select {from:String}, {where:Int32}, {key:String}, {p:Tuple(from Int32)};",
                SqlDialect::Clickhouse,
            ),
            "SELECT {from:String}, {where:Int32}, {key:String}, {p:Tuple(from Int32)};"
        );
        assert_eq!(
            beautify_sql(
                "select * from {db:Identifier}.{tbl:Identifier};",
                SqlDialect::Clickhouse,
            ),
            "SELECT *\nFROM {db:Identifier}.{tbl:Identifier};"
        );
    }
}
