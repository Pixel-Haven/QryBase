use qb_core::EngineKind;
use serde::{Deserialize, Serialize};

/// SQL dialect affecting quoting, comments, and batch delimiters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SqlDialect {
    #[default]
    Postgres,
    Mysql,
    Sqlite,
    Duckdb,
    Mssql,
    Clickhouse,
}

impl From<EngineKind> for SqlDialect {
    fn from(engine: EngineKind) -> Self {
        match engine {
            EngineKind::Mysql => Self::Mysql,
            EngineKind::Sqlite => Self::Sqlite,
            EngineKind::Duckdb => Self::Duckdb,
            EngineKind::Mssql => Self::Mssql,
            EngineKind::Clickhouse => Self::Clickhouse,
            _ => Self::Postgres,
        }
    }
}

/// Syntax-highlighting token category mapped directly to native editors (`window_abi`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
#[serde(rename_all = "snake_case")]
pub enum SqlTokenKind {
    Whitespace = 0,
    Keyword = 1,
    Function = 2,
    Identifier = 3,
    StringLiteral = 4,
    NumberLiteral = 5,
    Comment = 6,
    Operator = 7,
    Punctuation = 8,
    Parameter = 9,
}

/// Token with both UTF-8 byte offsets and UTF-16 code-unit spans (for AppKit/Direct2D).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SqlToken {
    pub kind: SqlTokenKind,
    pub byte_start: usize,
    pub byte_end: usize,
    pub utf16_start: usize,
    pub utf16_len: usize,
}

impl SqlToken {
    #[must_use]
    pub fn slice<'a>(&self, src: &'a str) -> &'a str {
        src.get(self.byte_start..self.byte_end).unwrap_or("")
    }
}

const KEYWORDS: &[&str] = &[
    "ADD",
    "ALL",
    "ALLOW",
    "ALTER",
    "ANALYZE",
    "AND",
    "ANY",
    "ARRAY",
    "AS",
    "ASC",
    "ATTACH",
    "AUTO_INCREMENT",
    "BEGIN",
    "BETWEEN",
    "BIGINT",
    "BOOL",
    "BOOLEAN",
    "BY",
    "CALL",
    "CASCADE",
    "CASE",
    "CAST",
    "CHAR",
    "CHARACTER",
    "CHARSET",
    "CHECK",
    "CLUSTER",
    "COALESCE",
    "COLLATE",
    "COLUMN",
    "COMMIT",
    "CONCURRENTLY",
    "CONFLICT",
    "CONSTRAINT",
    "COPY",
    "CREATE",
    "CROSS",
    "CURRENT_DATE",
    "CURRENT_TIME",
    "CURRENT_TIMESTAMP",
    "CURRENT_USER",
    "DATABASE",
    "DATABASES",
    "DATE",
    "DATETIME",
    "DECIMAL",
    "DECLARE",
    "DEFAULT",
    "DELETE",
    "DESC",
    "DESCRIBE",
    "DETACH",
    "DISCARD",
    "DISTINCT",
    "DO",
    "DOUBLE",
    "DROP",
    "ELSE",
    "END",
    "ENGINE",
    "ENUM",
    "EXCEPT",
    "EXEC",
    "EXECUTE",
    "EXISTS",
    "EXPLAIN",
    "FALSE",
    "FETCH",
    "FILTER",
    "FILTERING",
    "FINAL",
    "FLOAT",
    "FOR",
    "FOREIGN",
    "FORMAT",
    "FROM",
    "FULL",
    "FUNCTION",
    "GLOBAL",
    "GO",
    "GRANT",
    "GROUP",
    "HAVING",
    "IF",
    "ILIKE",
    "IN",
    "INDEX",
    "INNER",
    "INSERT",
    "INSTALL",
    "INT",
    "INTEGER",
    "INTERSECT",
    "INTERVAL",
    "INTO",
    "IS",
    "JOIN",
    "JSON",
    "JSONB",
    "KEY",
    "KEYSPACE",
    "LATERAL",
    "LEFT",
    "LIKE",
    "LIMIT",
    "LOAD",
    "MATERIALIZED",
    "MERGE",
    "NATURAL",
    "NOT",
    "NULL",
    "NUMERIC",
    "NVARCHAR",
    "OFFSET",
    "ON",
    "ONLY",
    "OR",
    "ORDER",
    "OUTER",
    "OVER",
    "PARTITION",
    "PIVOT",
    "PRAGMA",
    "PREWHERE",
    "PRIMARY",
    "PROCEDURE",
    "PROGRAM",
    "QUALIFY",
    "RECURSIVE",
    "REFERENCES",
    "REGEXP",
    "REINDEX",
    "RENAME",
    "REPLACE",
    "RESTRICT",
    "RETURNING",
    "REVOKE",
    "RIGHT",
    "ROLLBACK",
    "ROW",
    "ROWS",
    "SAMPLE",
    "SCHEMA",
    "SELECT",
    "SERIAL",
    "SET",
    "SETTINGS",
    "SHOW",
    "SIMILAR",
    "SMALLINT",
    "SOME",
    "START",
    "STRICT",
    "SUMMARIZE",
    "TABLE",
    "TABLES",
    "TEMP",
    "TEMPORARY",
    "TEXT",
    "THEN",
    "TIME",
    "TIMESTAMP",
    "TIMESTAMPTZ",
    "TOP",
    "TRANSACTION",
    "TRIGGER",
    "TRUE",
    "TRUNCATE",
    "TTL",
    "UNION",
    "UNIQUE",
    "UNPIVOT",
    "UNSIGNED",
    "UPDATE",
    "UPSERT",
    "USE",
    "USING",
    "UUID",
    "VACUUM",
    "VALUES",
    "VARCHAR",
    "VIEW",
    "WHEN",
    "WHERE",
    "WINDOW",
    "WITH",
    "WITHOUT",
];

const BUILTIN_FUNCTIONS: &[&str] = &[
    "ABS",
    "ARRAY_AGG",
    "AVG",
    "CEIL",
    "CEILING",
    "COALESCE",
    "CONCAT",
    "CONCAT_WS",
    "COUNT",
    "CURDATE",
    "DATE_ADD",
    "DATE_DIFF",
    "DATE_FORMAT",
    "DATE_PART",
    "DATE_TRUNC",
    "DECODE",
    "DENSE_RANK",
    "EXTRACT",
    "FIRST_VALUE",
    "FLOOR",
    "GENERATE_SERIES",
    "GETDATE",
    "GREATEST",
    "GROUP_CONCAT",
    "IFNULL",
    "ISNULL",
    "JSON_AGG",
    "JSON_EXTRACT",
    "JSON_OBJECT",
    "JSONB_BUILD_OBJECT",
    "LAG",
    "LAST_VALUE",
    "LEAD",
    "LEAST",
    "LEFT",
    "LENGTH",
    "LOWER",
    "LPAD",
    "LTRIM",
    "MAX",
    "MIN",
    "NOW",
    "NULLIF",
    "NVL",
    "RANK",
    "READ_CSV",
    "READ_PARQUET",
    "REGEXP_MATCHES",
    "REGEXP_REPLACE",
    "REPLACE",
    "RIGHT",
    "ROUND",
    "ROW_NUMBER",
    "RPAD",
    "RTRIM",
    "SPLIT_PART",
    "STRING_AGG",
    "SUBSTR",
    "SUBSTRING",
    "SUM",
    "SYSDATE",
    "TO_CHAR",
    "TO_DATE",
    "TO_JSON",
    "TO_TIMESTAMP",
    "TRIM",
    "UNNEST",
    "UPPER",
    "UUIDV7",
    "VERSION",
];

/// Tokenize SQL text cleanly with dialect-specific quoting, comments, and UTF-16 spans.
#[must_use]
pub fn tokenize(src: &str, dialect: SqlDialect) -> Vec<SqlToken> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut utf16_pos = 0usize;
    let mut tokens = Vec::new();
    let mut prev_sig_kind: Option<SqlTokenKind> = None;
    let mut prev_sig_slice = "";
    let mut ch_heredoc_last_pos: Option<std::collections::HashMap<&str, usize>> = None;
    let mut ch_heredoc_misses = 0usize;
    let mut sqlite_var_no_close_until = 0usize;
    let mut sqlite_colon_no_var_until = [0usize; 2];

    while i < len {
        let start = i;
        let utf16_start = utf16_pos;
        let b = bytes[i];

        let is_bom_ws = is_utf8_bom_at(bytes, i) && (dialect == SqlDialect::Sqlite || i == 0);
        let is_unicode_ws = matches!(dialect, SqlDialect::Mssql | SqlDialect::Clickhouse)
            && !b.is_ascii()
            && src
                .get(i..)
                .and_then(|s| s.chars().next())
                .is_some_and(|ch| is_dialect_unicode_whitespace(ch, dialect));
        let kind = if is_sql_whitespace(b, dialect) || is_bom_ws || is_unicode_ws {
            while i < len {
                if is_sql_whitespace(bytes[i], dialect) {
                    i += 1;
                } else if is_utf8_bom_at(bytes, i) && (dialect == SqlDialect::Sqlite || i == 0) {
                    i += 3;
                } else if matches!(dialect, SqlDialect::Mssql | SqlDialect::Clickhouse)
                    && !bytes[i].is_ascii()
                    && let Some(ch) = src.get(i..).and_then(|s| s.chars().next())
                    && is_dialect_unicode_whitespace(ch, dialect)
                {
                    i += ch.len_utf8();
                } else {
                    break;
                }
            }
            SqlTokenKind::Whitespace
        } else if b == b'-'
            && i + 1 < len
            && bytes[i + 1] == b'-'
            && (dialect != SqlDialect::Mysql
                || i + 2 == len
                || is_sql_whitespace(bytes[i + 2], dialect)
                || bytes[i + 2].is_ascii_control())
        {
            i += 2;
            // SQLite, MySQL, and ClickHouse terminate line comments only at `\n` (not bare `\r`).
            let cr_terminates = matches!(
                dialect,
                SqlDialect::Postgres | SqlDialect::Duckdb | SqlDialect::Mssql
            );
            while i < len && bytes[i] != b'\n' && (!cr_terminates || bytes[i] != b'\r') {
                i += 1;
            }
            SqlTokenKind::Comment
        } else if matches!(dialect, SqlDialect::Mysql | SqlDialect::Clickhouse) && b == b'#' {
            i += 1;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            SqlTokenKind::Comment
        } else if dialect == SqlDialect::Clickhouse
            && b == b'/'
            && i + 1 < len
            && bytes[i + 1] == b'/'
        {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            SqlTokenKind::Comment
        } else if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            // Only PostgreSQL, DuckDB, MSSQL, and ClickHouse support nested `/* /* */ */`.
            // SQLite and MySQL terminate at the first `*/` (treating nested `/*` as comment body).
            let supports_nested = matches!(
                dialect,
                SqlDialect::Postgres
                    | SqlDialect::Duckdb
                    | SqlDialect::Mssql
                    | SqlDialect::Clickhouse
            );
            let mut depth = 1usize;
            while i < len && depth > 0 {
                if supports_nested && bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && i + 1 < len && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            SqlTokenKind::Comment
        } else if matches!(dialect, SqlDialect::Postgres | SqlDialect::Duckdb)
            && (b == b'e' || b == b'E')
            && i + 1 < len
            && bytes[i + 1] == b'\''
        {
            i += 2;
            scan_escaped_single_quoted(src, bytes, &mut i, true);
            SqlTokenKind::StringLiteral
        } else if matches!(b, b'x' | b'X' | b'b' | b'B' | b'n' | b'N')
            && i + 1 < len
            && bytes[i + 1] == b'\''
        {
            i += 2;
            scan_escaped_single_quoted(
                src,
                bytes,
                &mut i,
                matches!(dialect, SqlDialect::Mysql | SqlDialect::Clickhouse),
            );
            SqlTokenKind::StringLiteral
        } else if matches!(dialect, SqlDialect::Postgres | SqlDialect::Duckdb)
            && (b == b'u' || b == b'U')
            && i + 2 < len
            && bytes[i + 1] == b'&'
            && bytes[i + 2] == b'\''
        {
            i += 3;
            scan_escaped_single_quoted(src, bytes, &mut i, false);
            SqlTokenKind::StringLiteral
        } else if matches!(dialect, SqlDialect::Postgres | SqlDialect::Duckdb)
            && (b == b'u' || b == b'U')
            && i + 2 < len
            && bytes[i + 1] == b'&'
            && bytes[i + 2] == b'"'
        {
            i += 3;
            while i < len {
                if bytes[i] == b'"' {
                    i += 1;
                    if i < len && bytes[i] == b'"' {
                        i += 1;
                        continue;
                    }
                    break;
                }
                i += 1;
            }
            SqlTokenKind::Identifier
        } else if b == b'\'' {
            i += 1;
            scan_escaped_single_quoted(
                src,
                bytes,
                &mut i,
                matches!(dialect, SqlDialect::Mysql | SqlDialect::Clickhouse),
            );
            SqlTokenKind::StringLiteral
        } else if b == b'"' {
            i += 1;
            while i < len {
                if matches!(dialect, SqlDialect::Mysql | SqlDialect::Clickhouse)
                    && bytes[i] == b'\\'
                    && i + 1 < len
                {
                    let step = src
                        .get(i + 1..)
                        .and_then(|s| s.chars().next())
                        .map_or(1, char::len_utf8);
                    i += 1 + step;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    if i < len && bytes[i] == b'"' {
                        i += 1;
                        continue;
                    }
                    break;
                }
                i += 1;
            }
            SqlTokenKind::Identifier
        } else if matches!(
            dialect,
            SqlDialect::Mysql | SqlDialect::Sqlite | SqlDialect::Clickhouse
        ) && b == b'`'
        {
            i += 1;
            while i < len {
                if dialect == SqlDialect::Clickhouse && bytes[i] == b'\\' && i + 1 < len {
                    let step = src
                        .get(i + 1..)
                        .and_then(|s| s.chars().next())
                        .map_or(1, char::len_utf8);
                    i += 1 + step;
                    continue;
                }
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
            SqlTokenKind::Identifier
        } else if matches!(dialect, SqlDialect::Mssql | SqlDialect::Sqlite) && b == b'[' {
            i += 1;
            while i < len {
                if bytes[i] == b']' {
                    i += 1;
                    // Only MSSQL escapes `]` as `]]`; SQLite closes at the first `]`.
                    if dialect == SqlDialect::Mssql && i < len && bytes[i] == b']' {
                        i += 1;
                        continue;
                    }
                    break;
                }
                i += 1;
            }
            SqlTokenKind::Identifier
        } else if dialect == SqlDialect::Clickhouse && src[i..].starts_with('\u{2018}') {
            // ClickHouse `quotedStringWithUnicodeQuotes` (`Lexer.cpp`): closes strictly at the
            // first `\u{2019}` (`’`) with no `\` escape and no doubled-quote escape.
            i += '\u{2018}'.len_utf8();
            if let Some(rel) = src[i..].find('\u{2019}') {
                i += rel + '\u{2019}'.len_utf8();
            } else {
                i = len;
            }
            SqlTokenKind::StringLiteral
        } else if dialect == SqlDialect::Clickhouse && src[i..].starts_with('\u{201C}') {
            // ClickHouse Unicode smart-quoted identifier `“...”` (`Lexer.cpp`): closes strictly
            // at the first `\u{201D}` (`”`) with no `\` escape and no doubled-quote escape.
            i += '\u{201C}'.len_utf8();
            if let Some(rel) = src[i..].find('\u{201D}') {
                i += rel + '\u{201D}'.len_utf8();
            } else {
                i = len;
            }
            SqlTokenKind::Identifier
        } else if dialect == SqlDialect::Clickhouse && src[i..].starts_with('\u{2212}') {
            // ClickHouse `Lexer.cpp` lexes Unicode minus `\u{2212}` (`−`) as `TokenType::Minus`.
            i += '\u{2212}'.len_utf8();
            SqlTokenKind::Operator
        } else if dialect == SqlDialect::Clickhouse && b == b'{' {
            if let Some(end_idx) = scan_clickhouse_query_param(
                src,
                i,
                &mut ch_heredoc_last_pos,
                &mut ch_heredoc_misses,
            ) {
                i = end_idx;
                SqlTokenKind::Parameter
            } else {
                i += 1;
                SqlTokenKind::Operator
            }
        } else if dialect == SqlDialect::Clickhouse && b == b'$' {
            if let Some(end_idx) = scan_clickhouse_heredoc(
                src,
                bytes,
                i,
                &mut ch_heredoc_last_pos,
                &mut ch_heredoc_misses,
            ) {
                i = end_idx;
                SqlTokenKind::StringLiteral
            } else {
                // ClickHouse `Lexer.cpp` falls back to `BareWord` (`[A-Za-z0-9_$]+`) on `$` when
                // no matching closing heredoc tag exists (e.g. `SELECT 1 AS $a$; DROP TABLE u;`).
                i += 1;
                while i < len
                    && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'$'))
                {
                    i += 1;
                }
                SqlTokenKind::Identifier
            }
        } else if matches!(dialect, SqlDialect::Postgres | SqlDialect::Duckdb) && b == b'$' {
            if let Some(end_idx) = scan_dollar_quote(src, bytes, i) {
                i = end_idx;
                SqlTokenKind::StringLiteral
            } else if i + 1 < len && bytes[i + 1].is_ascii_digit() {
                i += 1;
                while i < len && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                SqlTokenKind::Parameter
            } else if dialect == SqlDialect::Duckdb && i + 1 < len && is_ident_start(bytes[i + 1]) {
                i += 1;
                while i < len && is_ident_continue(bytes[i]) {
                    i += 1;
                }
                SqlTokenKind::Parameter
            } else {
                i += 1;
                SqlTokenKind::Operator
            }
        } else if dialect == SqlDialect::Sqlite && matches!(b, b':' | b'@' | b'$' | b'#') {
            if let Some(end_idx) = scan_sqlite_variable(
                src,
                bytes,
                i,
                &mut sqlite_var_no_close_until,
                &mut sqlite_colon_no_var_until,
            ) {
                i = end_idx;
                SqlTokenKind::Parameter
            } else {
                i += 1;
                if i < len && b == b':' && matches!(bytes[i], b':' | b'=') {
                    i += 1;
                }
                SqlTokenKind::Operator
            }
        } else if dialect == SqlDialect::Mssql && b == b'$' {
            // T-SQL `$` starts either a `money` numeric constant (`$1`, `$12.34`, `$.5`, stopping
            // strictly before any following keyword like `$1DROP`) or a pseudocolumn identifier
            // (`$IDENTITY`, `$ACTION`, `$ROWGUID`, `$PARTITION`).
            if let Some(end_idx) = scan_mssql_money_number(bytes, i + 1) {
                i = end_idx;
                SqlTokenKind::NumberLiteral
            } else if i + 1 < len && is_ident_start(bytes[i + 1]) {
                i += 1;
                advance_ident(src, &mut i, dialect);
                SqlTokenKind::Identifier
            } else {
                i += 1;
                SqlTokenKind::Operator
            }
        } else if dialect == SqlDialect::Mssql
            && !b.is_ascii()
            && let Some(ch) = src.get(i..).and_then(|s| s.chars().next())
            && is_mssql_currency_symbol(ch)
        {
            // T-SQL Unicode currency symbols (`€`, `£`, `¥`, `¢`, etc.) start `money` literals
            // when followed by digits (or `.digits`), never unquoted identifiers.
            let after_sym = i + ch.len_utf8();
            if let Some(end_idx) = scan_mssql_money_number(bytes, after_sym) {
                i = end_idx;
                SqlTokenKind::NumberLiteral
            } else {
                i = after_sym;
                SqlTokenKind::Operator
            }
        } else if matches!(dialect, SqlDialect::Mysql | SqlDialect::Mssql)
            && b == b'@'
            && i + 1 < len
            && ((dialect == SqlDialect::Mysql
                && (is_ident_start_at(src, i + 1, dialect)
                    || bytes[i + 1].is_ascii_digit()
                    || matches!(bytes[i + 1], b'$' | b'.')
                    || (bytes[i + 1] == b'@'
                        && i + 2 < len
                        && is_ident_start_at(src, i + 2, dialect))))
                || (dialect == SqlDialect::Mssql
                    && ((bytes[i + 1] != b'@' && is_ident_continue_at(src, i + 1, dialect))
                        || (bytes[i + 1] == b'@'
                            && i + 2 < len
                            && is_ident_continue_at(src, i + 2, dialect)))))
        {
            i += 1;
            let is_double_at = i < len && bytes[i] == b'@';
            if is_double_at {
                i += 1;
            }
            while i < len {
                let c = bytes[i];
                if dialect == SqlDialect::Mysql && !is_double_at && c == b'.' {
                    i += 1;
                } else if c.is_ascii() {
                    if is_ident_continue_for(c, dialect) {
                        i += 1;
                    } else {
                        break;
                    }
                } else if let Some(ch) = src.get(i..).and_then(|s| s.chars().next()) {
                    if is_non_ascii_ident_char(ch, dialect, false) {
                        i += ch.len_utf8();
                    } else {
                        break;
                    }
                } else {
                    break;
                }
            }
            SqlTokenKind::Parameter
        } else if b == b'?'
            && (dialect != SqlDialect::Postgres
                || i + 1 >= len
                || !matches!(bytes[i + 1], b'&' | b'|' | b'#' | b'-')
                || (bytes[i + 1] == b'-' && bytes.get(i + 2) == Some(&b'-')))
        {
            i += 1;
            // Only SQLite supports numbered `?NNN` placeholders; never swallow alphabetic keywords like `?WHERE`/`?INTO`.
            if dialect == SqlDialect::Sqlite {
                while i < len && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
            SqlTokenKind::Parameter
        } else if b.is_ascii_digit() {
            if dialect == SqlDialect::Clickhouse
                && prev_sig_kind == Some(SqlTokenKind::Punctuation)
                && prev_sig_slice == "."
            {
                // ClickHouse `Lexer.cpp` after `.`: tuple indices (`x.1.where`, `x.1.1.where`)
                // and digit-leading qualified identifiers (`db.1where`, `x.0x1.where`,
                // `x.0b1.where`, `x.1e1.where`) never consume a second `.` or radix/exponent
                // suffixes before checking for ASCII identifier continuation.
                while i < len
                    && (bytes[i].is_ascii_digit()
                        || (bytes[i] == b'_' && i + 1 < len && bytes[i + 1].is_ascii_digit()))
                {
                    i += 1;
                }
                if i < len && bytes[i].is_ascii() && is_ident_continue(bytes[i]) {
                    while i < len && bytes[i].is_ascii() && is_ident_continue(bytes[i]) {
                        i += 1;
                    }
                    SqlTokenKind::Identifier
                } else {
                    SqlTokenKind::NumberLiteral
                }
            } else {
                let allow_num_underscore = matches!(
                    dialect,
                    SqlDialect::Postgres
                        | SqlDialect::Duckdb
                        | SqlDialect::Clickhouse
                        | SqlDialect::Sqlite
                );
                let mut saw_dot = false;
                let mut saw_exp_sign = false;
                let is_hex_prefix = b == b'0'
                    && i + 1 < len
                    && match dialect {
                        SqlDialect::Mysql => {
                            bytes[i + 1] == b'x' && i + 2 < len && bytes[i + 2].is_ascii_hexdigit()
                        }
                        SqlDialect::Mssql => bytes[i + 1] == b'x' || bytes[i + 1] == b'X',
                        SqlDialect::Postgres | SqlDialect::Duckdb => {
                            (bytes[i + 1] == b'x' || bytes[i + 1] == b'X')
                                && ((i + 2 < len && bytes[i + 2].is_ascii_hexdigit())
                                    || (i + 3 < len
                                        && bytes[i + 2] == b'_'
                                        && bytes[i + 3].is_ascii_hexdigit()))
                        }
                        SqlDialect::Clickhouse | SqlDialect::Sqlite => {
                            (bytes[i + 1] == b'x' || bytes[i + 1] == b'X')
                                && i + 2 < len
                                && bytes[i + 2].is_ascii_hexdigit()
                        }
                    };
                let is_bin_prefix = b == b'0'
                    && i + 2 < len
                    && match dialect {
                        SqlDialect::Mysql => {
                            bytes[i + 1] == b'b' && matches!(bytes[i + 2], b'0' | b'1')
                        }
                        SqlDialect::Postgres | SqlDialect::Duckdb => {
                            (bytes[i + 1] == b'b' || bytes[i + 1] == b'B')
                                && (matches!(bytes[i + 2], b'0' | b'1')
                                    || (i + 3 < len
                                        && bytes[i + 2] == b'_'
                                        && matches!(bytes[i + 3], b'0' | b'1')))
                        }
                        SqlDialect::Clickhouse => {
                            (bytes[i + 1] == b'b' || bytes[i + 1] == b'B')
                                && matches!(bytes[i + 2], b'0' | b'1')
                        }
                        SqlDialect::Mssql | SqlDialect::Sqlite => false,
                    };
                let is_oct_prefix = matches!(dialect, SqlDialect::Postgres | SqlDialect::Duckdb)
                    && b == b'0'
                    && i + 2 < len
                    && (bytes[i + 1] == b'o' || bytes[i + 1] == b'O')
                    && (matches!(bytes[i + 2], b'0'..=b'7')
                        || (i + 3 < len
                            && bytes[i + 2] == b'_'
                            && matches!(bytes[i + 3], b'0'..=b'7')));
                if is_hex_prefix {
                    i += 2;
                    while i < len
                        && (bytes[i].is_ascii_hexdigit()
                            || (allow_num_underscore
                                && bytes[i] == b'_'
                                && i + 1 < len
                                && bytes[i + 1].is_ascii_hexdigit()))
                    {
                        i += 1;
                    }
                    // ClickHouse `Lexer.cpp` parses C99-style hexadecimal floating-point literals
                    // (`0x1p-2`, `0x1.8p+1`, `0x1.p-2`, `0x1_a.8_fp+1_0`) when a mandatory `p`/`P`
                    // decimal exponent follows optional `.hex` digits.
                    if dialect == SqlDialect::Clickhouse {
                        let mut p = i;
                        let mut hex_has_dot = false;
                        if p < len && bytes[p] == b'.' && !(p + 1 < len && bytes[p + 1] == b'.') {
                            hex_has_dot = true;
                            p += 1;
                            if p < len && bytes[p].is_ascii_hexdigit() {
                                p += 1;
                                while p < len
                                    && (bytes[p].is_ascii_hexdigit()
                                        || (bytes[p] == b'_'
                                            && p + 1 < len
                                            && bytes[p + 1].is_ascii_hexdigit()))
                                {
                                    p += 1;
                                }
                            }
                        }
                        if p < len && (bytes[p] == b'p' || bytes[p] == b'P') {
                            let mut exp_idx = p + 1;
                            let mut has_sign = false;
                            if exp_idx < len && (bytes[exp_idx] == b'+' || bytes[exp_idx] == b'-') {
                                exp_idx += 1;
                                has_sign = true;
                            }
                            if exp_idx < len && bytes[exp_idx].is_ascii_digit() {
                                i = exp_idx + 1;
                                while i < len
                                    && (bytes[i].is_ascii_digit()
                                        || (bytes[i] == b'_'
                                            && i + 1 < len
                                            && bytes[i + 1].is_ascii_digit()))
                                {
                                    i += 1;
                                }
                                saw_dot = hex_has_dot;
                                saw_exp_sign = has_sign;
                            }
                        }
                    }
                } else if is_bin_prefix {
                    i += 2;
                    while i < len
                        && (matches!(bytes[i], b'0' | b'1')
                            || (allow_num_underscore
                                && bytes[i] == b'_'
                                && i + 1 < len
                                && matches!(bytes[i + 1], b'0' | b'1')))
                    {
                        i += 1;
                    }
                } else if is_oct_prefix {
                    i += 2;
                    while i < len
                        && (matches!(bytes[i], b'0'..=b'7')
                            || (bytes[i] == b'_'
                                && i + 1 < len
                                && matches!(bytes[i + 1], b'0'..=b'7')))
                    {
                        i += 1;
                    }
                } else {
                    while i < len
                        && (bytes[i].is_ascii_digit()
                            || (allow_num_underscore
                                && bytes[i] == b'_'
                                && i + 1 < len
                                && bytes[i + 1].is_ascii_digit()))
                    {
                        i += 1;
                    }
                    // Consume decimal point including trailing-dot literals (`1.`, `1.e2`) while preserving `..` range tokens.
                    if i < len && bytes[i] == b'.' && !(i + 1 < len && bytes[i + 1] == b'.') {
                        saw_dot = true;
                        i += 1;
                        if i < len && bytes[i].is_ascii_digit() {
                            i += 1;
                            while i < len
                                && (bytes[i].is_ascii_digit()
                                    || (allow_num_underscore
                                        && bytes[i] == b'_'
                                        && i + 1 < len
                                        && bytes[i + 1].is_ascii_digit()))
                            {
                                i += 1;
                            }
                        }
                    }
                    // Scientific notation (`1e5`, `1.5e-3`, `2E+10`, `1_000e1_0`; in MSSQL T-SQL
                    // `TSql170.g`, `Exponent : ('e'|'E') ('+'|'-')? Digit*` permits 0 exponent digits).
                    if i < len && (bytes[i] == b'e' || bytes[i] == b'E') {
                        if dialect == SqlDialect::Mssql {
                            if let Some((end_idx, has_sign)) = scan_mssql_exponent(bytes, i) {
                                saw_exp_sign = has_sign;
                                i = end_idx;
                            }
                        } else {
                            let mut exp_idx = i + 1;
                            let mut has_sign = false;
                            if exp_idx < len && (bytes[exp_idx] == b'+' || bytes[exp_idx] == b'-') {
                                exp_idx += 1;
                                has_sign = true;
                            }
                            if exp_idx < len && bytes[exp_idx].is_ascii_digit() {
                                saw_exp_sign = has_sign;
                                i = exp_idx + 1;
                                while i < len
                                    && (bytes[i].is_ascii_digit()
                                        || (allow_num_underscore
                                            && bytes[i] == b'_'
                                            && i + 1 < len
                                            && bytes[i + 1].is_ascii_digit()))
                                {
                                    i += 1;
                                }
                            }
                        }
                    }
                }
                // MySQL and ClickHouse allow unquoted identifiers starting with digits when followed
                // immediately by identifier characters (`1where`, `1_0`, `0o7`, `0x`, `1case`).
                if dialect == SqlDialect::Mysql
                    && !saw_dot
                    && !saw_exp_sign
                    && i < len
                    && is_ident_continue_at(src, i, dialect)
                {
                    advance_ident(src, &mut i, dialect);
                    SqlTokenKind::Identifier
                } else if dialect == SqlDialect::Clickhouse
                    && !saw_dot
                    && !saw_exp_sign
                    && i < len
                    && bytes[i].is_ascii()
                    && is_ident_continue(bytes[i])
                {
                    while i < len && bytes[i].is_ascii() && is_ident_continue(bytes[i]) {
                        i += 1;
                    }
                    SqlTokenKind::Identifier
                } else {
                    SqlTokenKind::NumberLiteral
                }
            }
        } else if dialect == SqlDialect::Mssql
            && b == b'#'
            && i + 1 < len
            && is_ident_continue_at(src, i + 1, dialect)
        {
            // T-SQL local/global temporary-table identifiers (`#where`, `##where`, `#drop`).
            i += 1;
            advance_ident(src, &mut i, dialect);
            SqlTokenKind::Identifier
        } else if is_ident_start_at(src, i, dialect) {
            advance_ident(src, &mut i, dialect);
            let word = src.get(start..i).unwrap_or("");
            if word.is_ascii() {
                let upper = word.to_ascii_uppercase();
                if is_keyword(&upper) {
                    SqlTokenKind::Keyword
                } else if is_builtin_function(&upper) && next_non_ws_is_lparen(bytes, i, dialect) {
                    SqlTokenKind::Function
                } else {
                    SqlTokenKind::Identifier
                }
            } else {
                SqlTokenKind::Identifier
            }
        } else if b == b'.'
            && i + 1 < len
            && bytes[i + 1].is_ascii_digit()
            && !(i > 0 && bytes[i - 1] == b'.')
            && if dialect == SqlDialect::Clickhouse {
                !matches!(
                    prev_sig_kind,
                    Some(
                        SqlTokenKind::Identifier
                            | SqlTokenKind::NumberLiteral
                            | SqlTokenKind::Parameter
                    )
                ) && !matches!(prev_sig_slice, ")" | "]" | "}")
                    && (prev_sig_kind != Some(SqlTokenKind::Keyword)
                        || (tokens
                            .last()
                            .is_none_or(|t: &SqlToken| t.kind != SqlTokenKind::Keyword)
                            && clickhouse_dot_is_float_literal(src, i)))
            } else {
                tokens.last().is_none_or(|t: &SqlToken| {
                    !matches!(
                        t.kind,
                        SqlTokenKind::Identifier
                            | SqlTokenKind::Keyword
                            | SqlTokenKind::NumberLiteral
                    ) && !(t.byte_end == i && matches!(t.slice(src), ")" | "]" | "}"))
                })
            }
        {
            let allow_num_underscore = matches!(
                dialect,
                SqlDialect::Postgres
                    | SqlDialect::Duckdb
                    | SqlDialect::Clickhouse
                    | SqlDialect::Sqlite
            );
            i += 2;
            while i < len
                && (bytes[i].is_ascii_digit()
                    || (allow_num_underscore
                        && bytes[i] == b'_'
                        && i + 1 < len
                        && bytes[i + 1].is_ascii_digit()))
            {
                i += 1;
            }
            if i < len && (bytes[i] == b'e' || bytes[i] == b'E') {
                if dialect == SqlDialect::Mssql {
                    if let Some((end_idx, _)) = scan_mssql_exponent(bytes, i) {
                        i = end_idx;
                    }
                } else {
                    let mut exp_idx = i + 1;
                    if exp_idx < len && (bytes[exp_idx] == b'+' || bytes[exp_idx] == b'-') {
                        exp_idx += 1;
                    }
                    if exp_idx < len && bytes[exp_idx].is_ascii_digit() {
                        i = exp_idx + 1;
                        while i < len
                            && (bytes[i].is_ascii_digit()
                                || (allow_num_underscore
                                    && bytes[i] == b'_'
                                    && i + 1 < len
                                    && bytes[i + 1].is_ascii_digit()))
                        {
                            i += 1;
                        }
                    }
                }
            }
            SqlTokenKind::NumberLiteral
        } else if matches!(b, b'(' | b')' | b',' | b';' | b'.') {
            i += 1;
            SqlTokenKind::Punctuation
        } else if b.is_ascii() {
            i += 1;
            // Combine common 2-, 3-, and 4-char SQL operators across supported dialects while NEVER
            // consuming a trailing byte that opens a SQL comment (`/*`, `--`, `#`, or ClickHouse `//`)
            // or stealing `@` from `@var` in MySQL/MSSQL/SQLite.
            let starts_comment_at = |pos: usize| -> bool {
                if pos >= len {
                    return false;
                }
                let c = bytes[pos];
                (c == b'/' && bytes.get(pos + 1) == Some(&b'*'))
                    || (dialect == SqlDialect::Clickhouse
                        && c == b'/'
                        && bytes.get(pos + 1) == Some(&b'/'))
                    || (c == b'-'
                        && bytes.get(pos + 1) == Some(&b'-')
                        && (dialect != SqlDialect::Mysql
                            || pos + 2 >= len
                            || bytes[pos + 2].is_ascii_whitespace()
                            || bytes[pos + 2].is_ascii_control()
                            || bytes[pos + 2] == 0x0B))
                    || (matches!(dialect, SqlDialect::Mysql | SqlDialect::Clickhouse) && c == b'#')
            };
            let is_pg_only_pair = |a: u8, c: u8| -> bool {
                matches!(
                    (a, c),
                    (b'?', b'&') | (b'?', b'|') | (b'?', b'#') | (b'?', b'-')
                )
            };
            let steals_at_var = |a: u8, c: u8| -> bool {
                matches!((a, c), (b'<', b'@') | (b'^', b'@'))
                    && matches!(
                        dialect,
                        SqlDialect::Mysql | SqlDialect::Mssql | SqlDialect::Sqlite
                    )
            };
            if i < len
                && !starts_comment_at(i)
                && (!is_pg_only_pair(b, bytes[i]) || dialect == SqlDialect::Postgres)
                && !steals_at_var(b, bytes[i])
                && matches!(
                    (b, bytes[i]),
                    (b'!', b'=')
                        | (b'!', b'~')
                        | (b'<', b'>')
                        | (b'<', b'=')
                        | (b'<', b'@')
                        | (b'<', b'<')
                        | (b'<', b'-')
                        | (b'<', b'#')
                        | (b'>', b'=')
                        | (b'>', b'>')
                        | (b'=', b'=')
                        | (b'=', b'>')
                        | (b'|', b'|')
                        | (b'|', b'/')
                        | (b'|', b'=')
                        | (b'&', b'&')
                        | (b'&', b'=')
                        | (b':', b':')
                        | (b':', b'=')
                        | (b'-', b'>')
                        | (b'-', b'=')
                        | (b'+', b'=')
                        | (b'*', b'*')
                        | (b'*', b'=')
                        | (b'/', b'/')
                        | (b'/', b'=')
                        | (b'%', b'=')
                        | (b'^', b'=')
                        | (b'^', b'@')
                        | (b'@', b'>')
                        | (b'@', b'?')
                        | (b'@', b'@')
                        | (b'#', b'>')
                        | (b'#', b'-')
                        | (b'?', b'&')
                        | (b'?', b'|')
                        | (b'?', b'#')
                        | (b'?', b'-')
                        | (b'~', b'*')
                        | (b'~', b'~')
                )
            {
                let second = bytes[i];
                // Only merge `<-` / `<#` when completed by `>` (`<->`, `<#>`).
                if (b == b'<' && matches!(second, b'-' | b'#'))
                    && !(i + 1 < len && bytes[i + 1] == b'>')
                {
                    // Leave `<` single so `x <- 1` keeps `<` and `-` separate.
                } else {
                    i += 1;
                    if i < len
                        && !starts_comment_at(i)
                        && ((b == b'-' && second == b'>' && bytes[i] == b'>')
                            || (b == b'#' && second == b'>' && bytes[i] == b'>')
                            || (b == b'<' && second == b'=' && bytes[i] == b'>')
                            || (b == b'<' && second == b'-' && bytes[i] == b'>')
                            || (b == b'<' && second == b'#' && bytes[i] == b'>')
                            || (b == b'|' && second == b'|' && bytes[i] == b'/')
                            || (b == b'~' && second == b'~' && bytes[i] == b'*')
                            || (b == b'!' && second == b'~' && bytes[i] == b'*'))
                    {
                        i += 1;
                    } else if i < len && b == b'!' && second == b'~' && bytes[i] == b'~' {
                        i += 1;
                        if i < len && bytes[i] == b'*' {
                            i += 1;
                        }
                    }
                }
            }
            SqlTokenKind::Operator
        } else {
            // Advance safely over multi-byte non-identifier UTF-8 character boundary.
            if let Some(ch) = src.get(i..).and_then(|s| s.chars().next()) {
                i += ch.len_utf8();
            } else {
                i += 1;
            }
            SqlTokenKind::Identifier
        };

        let slice = src.get(start..i).unwrap_or("");
        let utf16_len = slice.encode_utf16().count();
        utf16_pos += utf16_len;

        if !matches!(kind, SqlTokenKind::Whitespace | SqlTokenKind::Comment) {
            prev_sig_kind = Some(kind);
            prev_sig_slice = slice;
        }

        tokens.push(SqlToken {
            kind,
            byte_start: start,
            byte_end: i,
            utf16_start,
            utf16_len,
        });
    }

    tokens
}

fn is_sql_whitespace(b: u8, dialect: SqlDialect) -> bool {
    if dialect == SqlDialect::Mssql {
        matches!(b, 0x00..=0x20)
    } else {
        b.is_ascii_whitespace() || b == 0x0B
    }
}

fn is_dialect_unicode_whitespace(ch: char, dialect: SqlDialect) -> bool {
    match dialect {
        SqlDialect::Mssql => ch.is_whitespace() || ch == '\u{200B}',
        SqlDialect::Clickhouse => {
            ch.is_whitespace() || matches!(ch, '\u{180E}' | '\u{200B}' | '\u{2060}' | '\u{FEFF}')
        }
        _ => false,
    }
}

fn skip_clickhouse_trivia(src: &str, j: &mut usize) {
    let bytes = src.as_bytes();
    let len = bytes.len();
    while *j < len {
        let bj = bytes[*j];
        if is_sql_whitespace(bj, SqlDialect::Clickhouse) {
            *j += 1;
        } else if !bj.is_ascii()
            && let Some(ch) = src.get(*j..).and_then(|s| s.chars().next())
            && is_dialect_unicode_whitespace(ch, SqlDialect::Clickhouse)
        {
            *j += ch.len_utf8();
        } else if bj == b'#'
            || (bj == b'-' && *j + 1 < len && bytes[*j + 1] == b'-')
            || (bj == b'/' && *j + 1 < len && bytes[*j + 1] == b'/')
        {
            *j += if bj == b'#' { 1 } else { 2 };
            while *j < len && bytes[*j] != b'\n' {
                *j += 1;
            }
        } else if bj == b'/' && *j + 1 < len && bytes[*j + 1] == b'*' {
            *j += 2;
            let mut depth = 1usize;
            while *j < len && depth > 0 {
                if bytes[*j] == b'/' && *j + 1 < len && bytes[*j + 1] == b'*' {
                    depth += 1;
                    *j += 2;
                } else if bytes[*j] == b'*' && *j + 1 < len && bytes[*j + 1] == b'/' {
                    depth -= 1;
                    *j += 2;
                } else {
                    *j += 1;
                }
            }
        } else {
            break;
        }
    }
}

fn scan_clickhouse_quoted(src: &str, j: &mut usize, quote: u8) -> bool {
    let bytes = src.as_bytes();
    let len = bytes.len();
    *j += 1;
    while *j < len {
        if bytes[*j] == b'\\' && *j + 1 < len {
            let step = src
                .get(*j + 1..)
                .and_then(|s| s.chars().next())
                .map_or(1, char::len_utf8);
            *j += 1 + step;
            continue;
        }
        if bytes[*j] == quote {
            *j += 1;
            if *j < len && bytes[*j] == quote {
                *j += 1;
                continue;
            }
            return true;
        }
        *j += 1;
    }
    false
}

/// Scans ClickHouse `{name:DataType}` query parameters (`ParserSubstitution`) and `{macro}`
/// distributed DDL substitutions in O(N) total across `tokenize`. Shares the exact ClickHouse
/// trivia, quote, heredoc (`$tag$...$tag$`), and ASCII `BareWord` boundaries with `tokenize`,
/// rejecting map literals (`{'k': v}`, `{$$k$$: v}`), top-level commas, unquoted `{` or `;`,
/// unmatched `)`, empty types, and unclosed quotes/braces.
fn scan_clickhouse_query_param<'a>(
    src: &'a str,
    start: usize,
    ch_heredoc_last_pos: &mut Option<std::collections::HashMap<&'a str, usize>>,
    ch_heredoc_misses: &mut usize,
) -> Option<usize> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut j = start + 1;
    skip_clickhouse_trivia(src, &mut j);
    if j >= len {
        return None;
    }
    // Parameter/macro name: ClickHouse `BareWord` (`[A-Za-z0-9_$]+`) or quoted identifier.
    // A `$` starting a closed heredoc (`{$$k$$: v}`) is a string literal (map key), not a param name.
    if bytes[j] == b'$' {
        if scan_clickhouse_heredoc(src, bytes, j, ch_heredoc_last_pos, ch_heredoc_misses).is_some()
        {
            return None;
        }
        j += 1;
        while j < len && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b'_' | b'$')) {
            j += 1;
        }
    } else if bytes[j].is_ascii() && is_ident_continue(bytes[j]) {
        while j < len && bytes[j].is_ascii() && is_ident_continue(bytes[j]) {
            j += 1;
        }
    } else if matches!(bytes[j], b'"' | b'`') {
        let quote = bytes[j];
        if !scan_clickhouse_quoted(src, &mut j, quote) {
            return None;
        }
    } else if src.get(j..).is_some_and(|s| s.starts_with('\u{201C}')) {
        j += '\u{201C}'.len_utf8();
        let rel = src.get(j..)?.find('\u{201D}')?;
        j += rel + '\u{201D}'.len_utf8();
    } else {
        return None;
    }

    skip_clickhouse_trivia(src, &mut j);
    if j >= len {
        return None;
    }
    if bytes[j] == b'}' {
        return Some(j + 1);
    }
    if bytes[j] != b':' {
        return None;
    }
    j += 1;

    let mut paren_depth = 0usize;
    let mut has_type_token = false;
    while j < len {
        let before = j;
        skip_clickhouse_trivia(src, &mut j);
        if j >= len {
            return None;
        }
        if j > before {
            continue;
        }
        let bj = bytes[j];
        if matches!(bj, b'\'' | b'"' | b'`') {
            has_type_token = true;
            if !scan_clickhouse_quoted(src, &mut j, bj) {
                return None;
            }
            continue;
        }
        if bj == b'$' {
            has_type_token = true;
            if let Some(end_idx) =
                scan_clickhouse_heredoc(src, bytes, j, ch_heredoc_last_pos, ch_heredoc_misses)
            {
                j = end_idx;
            } else {
                j += 1;
                while j < len
                    && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b'_' | b'$'))
                {
                    j += 1;
                }
            }
            continue;
        }
        if bj.is_ascii() && is_ident_continue(bj) {
            // Consume full ASCII `BareWord` (`[A-Za-z0-9_$]+`) so embedded `$` inside an
            // identifier like `Tuple(x$a$ Int32)` is never misread as opening a heredoc.
            has_type_token = true;
            while j < len && bytes[j].is_ascii() && is_ident_continue(bytes[j]) {
                j += 1;
            }
            continue;
        }
        if !bj.is_ascii() {
            if src.get(j..).is_some_and(|s| s.starts_with('\u{2018}')) {
                has_type_token = true;
                j += '\u{2018}'.len_utf8();
                let rel = src.get(j..)?.find('\u{2019}')?;
                j += rel + '\u{2019}'.len_utf8();
                continue;
            }
            if src.get(j..).is_some_and(|s| s.starts_with('\u{201C}')) {
                has_type_token = true;
                j += '\u{201C}'.len_utf8();
                let rel = src.get(j..)?.find('\u{201D}')?;
                j += rel + '\u{201D}'.len_utf8();
                continue;
            }
            has_type_token = true;
            j += src
                .get(j..)
                .and_then(|s| s.chars().next())
                .map_or(1, char::len_utf8);
            continue;
        }
        match bj {
            b'(' => {
                paren_depth += 1;
                has_type_token = true;
                j += 1;
            }
            b')' => {
                if paren_depth == 0 {
                    return None;
                }
                paren_depth -= 1;
                has_type_token = true;
                j += 1;
            }
            b'{' | b';' => return None,
            b',' if paren_depth == 0 => return None,
            b'}' => {
                return (paren_depth == 0 && has_type_token).then_some(j + 1);
            }
            _ => {
                has_type_token = true;
                j += 1;
            }
        }
    }
    None
}

/// In ClickHouse, `.digits` after a whitespace-separated keyword (like `SELECT .5` vs
/// `DELETE FROM temp .1where` or `UPDATE t SET y = temp .1 /*c*/ .where`) is a leading-dot float
/// literal only when scanning digits/exponent does not hit an ASCII identifier char or a
/// following `.` tuple/member qualifier (skipping ClickHouse ASCII/Unicode whitespace and
/// ClickHouse comments in O(N) total across the input).
fn clickhouse_dot_is_float_literal(src: &str, dot_idx: usize) -> bool {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut j = dot_idx + 1;
    if j >= len || !bytes[j].is_ascii_digit() {
        return false;
    }
    j += 1;
    while j < len
        && (bytes[j].is_ascii_digit()
            || (bytes[j] == b'_' && j + 1 < len && bytes[j + 1].is_ascii_digit()))
    {
        j += 1;
    }
    if j < len && (bytes[j] == b'e' || bytes[j] == b'E') {
        let mut exp_idx = j + 1;
        if exp_idx < len && (bytes[exp_idx] == b'+' || bytes[exp_idx] == b'-') {
            exp_idx += 1;
        }
        if exp_idx < len && bytes[exp_idx].is_ascii_digit() {
            j = exp_idx + 1;
            while j < len
                && (bytes[j].is_ascii_digit()
                    || (bytes[j] == b'_' && j + 1 < len && bytes[j + 1].is_ascii_digit()))
            {
                j += 1;
            }
        }
    }
    if j < len && (bytes[j] == b'.' || (bytes[j].is_ascii() && is_ident_continue(bytes[j]))) {
        return false;
    }
    skip_clickhouse_trivia(src, &mut j);
    !(j < len && bytes[j] == b'.')
}

fn is_utf8_bom_at(bytes: &[u8], idx: usize) -> bool {
    idx + 2 < bytes.len() && bytes[idx] == 0xEF && bytes[idx + 1] == 0xBB && bytes[idx + 2] == 0xBF
}

/// Returns `true` iff `slice` is a properly closed block comment (`/* ... */`) for `dialect`
/// (rejecting overlapping `/*/` and unclosed nested comments in PG/DuckDB/MSSQL/ClickHouse).
#[must_use]
pub fn is_closed_block_comment(slice: &str, dialect: SqlDialect) -> bool {
    let bytes = slice.as_bytes();
    if bytes.len() < 4 || bytes[0] != b'/' || bytes[1] != b'*' {
        return false;
    }
    let supports_nested = matches!(
        dialect,
        SqlDialect::Postgres | SqlDialect::Duckdb | SqlDialect::Mssql | SqlDialect::Clickhouse
    );
    let mut i = 2usize;
    let mut depth = 1usize;
    while i < bytes.len() {
        if supports_nested && bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            depth += 1;
            i += 2;
        } else if bytes[i] == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            depth -= 1;
            i += 2;
            if depth == 0 {
                return i == bytes.len();
            }
        } else {
            i += 1;
        }
    }
    false
}

/// Returns `true` iff `slice` is a properly terminated SQL string literal for `dialect`,
/// handling dialect-specific prefixes (`E'...'`, `U&'...'`, `N'...'`, `X'...'`, `B'...'`),
/// dollar-quotes (`$$...$$` / `$tag$...$tag$` in PG/DuckDB/ClickHouse), doubled `''`, and
/// backslash escapes (`\'` in MySQL/ClickHouse/`E'...'`).
#[must_use]
pub fn is_closed_string_literal(slice: &str, dialect: SqlDialect) -> bool {
    if dialect == SqlDialect::Clickhouse
        && let Some(rest) = slice.strip_prefix('\u{2018}')
    {
        return is_closed_unicode_quoted(rest, '\u{2019}');
    }

    if matches!(
        dialect,
        SqlDialect::Postgres | SqlDialect::Duckdb | SqlDialect::Clickhouse
    ) && slice.starts_with('$')
    {
        if let Some(end_tag) = slice[1..].find('$') {
            let tag = &slice[..=end_tag + 1];
            if slice.len() >= tag.len() * 2 && slice.ends_with(tag) {
                // Ensure the closing tag is the first occurrence after the opening tag.
                return slice[tag.len()..].find(tag) == Some(slice.len() - tag.len() * 2);
            }
        }
        return false;
    }

    let (rest, allow_backslash) = if matches!(dialect, SqlDialect::Postgres | SqlDialect::Duckdb)
        && (slice.starts_with("E'") || slice.starts_with("e'"))
    {
        (&slice[2..], true)
    } else if matches!(dialect, SqlDialect::Postgres | SqlDialect::Duckdb)
        && (slice.starts_with("U&'") || slice.starts_with("u&'"))
    {
        (&slice[3..], false)
    } else if slice.len() >= 2
        && matches!(slice.as_bytes()[0], b'x' | b'X' | b'b' | b'B' | b'n' | b'N')
        && slice.as_bytes()[1] == b'\''
    {
        (
            &slice[2..],
            matches!(dialect, SqlDialect::Mysql | SqlDialect::Clickhouse),
        )
    } else if let Some(after) = slice.strip_prefix('\'') {
        (
            after,
            matches!(dialect, SqlDialect::Mysql | SqlDialect::Clickhouse),
        )
    } else {
        return false;
    };

    let bytes = rest.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if allow_backslash && bytes[i] == b'\\' {
            if i + 1 >= bytes.len() {
                return false;
            }
            let step = rest
                .get(i + 1..)
                .and_then(|s| s.chars().next())
                .map_or(1, char::len_utf8);
            i += 1 + step;
            continue;
        }
        if bytes[i] == b'\'' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                i += 2;
                continue;
            }
            return i + 1 == bytes.len();
        }
        i += 1;
    }
    false
}

/// Returns `true` iff `slice` is a properly closed quoted identifier (`"..."`, `` `...` ``, or `[...]`)
/// for `dialect` (rejecting unclosed doubled quotes like `"""`, `` ``` ``, `[]]`, or trailing `\"`).
#[must_use]
pub fn is_closed_quoted_identifier(slice: &str, dialect: SqlDialect) -> bool {
    let double_quoted = slice.strip_prefix('"').or_else(|| {
        if matches!(dialect, SqlDialect::Postgres | SqlDialect::Duckdb) {
            slice
                .strip_prefix("U&\"")
                .or_else(|| slice.strip_prefix("u&\""))
        } else {
            None
        }
    });
    if let Some(rest) = double_quoted {
        let allow_backslash = matches!(dialect, SqlDialect::Mysql | SqlDialect::Clickhouse);
        let bytes = rest.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if allow_backslash && bytes[i] == b'\\' {
                if i + 1 >= bytes.len() {
                    return false;
                }
                let step = rest
                    .get(i + 1..)
                    .and_then(|s| s.chars().next())
                    .map_or(1, char::len_utf8);
                i += 1 + step;
                continue;
            }
            if bytes[i] == b'"' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                    i += 2;
                    continue;
                }
                return i + 1 == bytes.len();
            }
            i += 1;
        }
        return false;
    }
    if matches!(
        dialect,
        SqlDialect::Mysql | SqlDialect::Sqlite | SqlDialect::Clickhouse
    ) && let Some(rest) = slice.strip_prefix('`')
    {
        let allow_backslash = dialect == SqlDialect::Clickhouse;
        let bytes = rest.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if allow_backslash && bytes[i] == b'\\' {
                if i + 1 >= bytes.len() {
                    return false;
                }
                let step = rest
                    .get(i + 1..)
                    .and_then(|s| s.chars().next())
                    .map_or(1, char::len_utf8);
                i += 1 + step;
                continue;
            }
            if bytes[i] == b'`' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'`' {
                    i += 2;
                    continue;
                }
                return i + 1 == bytes.len();
            }
            i += 1;
        }
        return false;
    }
    if matches!(dialect, SqlDialect::Mssql | SqlDialect::Sqlite)
        && let Some(rest) = slice.strip_prefix('[')
    {
        let bytes = rest.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b']' {
                if dialect == SqlDialect::Mssql && i + 1 < bytes.len() && bytes[i + 1] == b']' {
                    i += 2;
                    continue;
                }
                return i + 1 == bytes.len();
            }
            i += 1;
        }
        return false;
    }
    if dialect == SqlDialect::Clickhouse
        && let Some(rest) = slice.strip_prefix('\u{201C}')
    {
        return is_closed_unicode_quoted(rest, '\u{201D}');
    }
    false
}

fn is_closed_unicode_quoted(rest: &str, close_ch: char) -> bool {
    // ClickHouse `quotedStringWithUnicodeQuotes` closes strictly on the first closing smart quote
    // with no `\` escape and no doubled-quote escape.
    rest.find(close_ch)
        .is_some_and(|pos| pos + close_ch.len_utf8() == rest.len())
}

/// Scans ClickHouse heredocs (`$tag$...$tag$`) matching `ClickHouse/src/Parsers/Lexer.cpp`:
/// allows ASCII digits in tags (`[A-Za-z0-9_]*`), returns `None` when unclosed (so the caller
/// falls back to `BareWord`), and indexes `$tag$` occurrences on repeated misses for O(N) safety.
fn scan_clickhouse_heredoc<'a>(
    src: &'a str,
    bytes: &[u8],
    start: usize,
    last_pos_cache: &mut Option<std::collections::HashMap<&'a str, usize>>,
    misses: &mut usize,
) -> Option<usize> {
    let mut j = start + 1;
    while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
        j += 1;
    }
    if j >= bytes.len() || bytes[j] != b'$' {
        return None;
    }
    let tag = src.get(start..=j)?;
    if let Some(cache) = last_pos_cache.as_ref() {
        let last_start = cache.get(tag).copied().unwrap_or(0);
        if last_start <= j {
            return None;
        }
        return src
            .get(j + 1..)
            .and_then(|tail| tail.find(tag))
            .map(|rel| j + 1 + rel + tag.len());
    }
    if let Some(rel) = src.get(j + 1..).and_then(|tail| tail.find(tag)) {
        return Some(j + 1 + rel + tag.len());
    }
    *misses += 1;
    if *misses >= 2 {
        let mut map = std::collections::HashMap::new();
        let mut pos = 0usize;
        while let Some(rel_d) = src.get(pos..).and_then(|s| s.find('$')) {
            let d = pos + rel_d;
            let mut end = d + 1;
            while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
                end += 1;
            }
            if end < bytes.len() && bytes[end] == b'$' {
                if let Some(t) = src.get(d..=end) {
                    map.insert(t, d);
                }
                pos = end;
            } else {
                pos = end;
            }
        }
        *last_pos_cache = Some(map);
    }
    None
}

/// Scans SQLite `TK_VARIABLE` (`:`, `@`, `$`, `#`) matching SQLite `tokenize.c`:
/// consumes `IdChar` (ASCII alphanumeric, `_`, `$`, all non-ASCII bytes including `\u{FEFF}`)
/// and Tcl `::`, and when `n > 0` followed by `(` consumes non-ASCII-whitespace chars through `)`.
/// Uses monotonic failure watermarks (`no_close_until`, `colon_no_var_until`) for strict O(N) time.
fn scan_sqlite_variable(
    src: &str,
    bytes: &[u8],
    start: usize,
    no_close_until: &mut usize,
    colon_no_var_until: &mut [usize; 2],
) -> Option<usize> {
    if start < colon_no_var_until[start & 1] {
        return None;
    }
    let len = bytes.len();
    let mut i = start + 1;
    let mut id_chars = 0usize;
    while i < len {
        let b = bytes[i];
        if b.is_ascii() {
            if is_ident_continue(b) {
                i += 1;
                id_chars += 1;
            } else if b == b'(' && id_chars > 0 {
                if i >= *no_close_until {
                    let mut sub = i + 1;
                    while sub < len
                        && !is_sql_whitespace(bytes[sub], SqlDialect::Sqlite)
                        && bytes[sub] != b')'
                    {
                        let step = src
                            .get(sub..)
                            .and_then(|s| s.chars().next())
                            .map_or(1, char::len_utf8);
                        sub += step;
                    }
                    if sub < len && bytes[sub] == b')' {
                        i = sub + 1;
                    } else {
                        *no_close_until = sub;
                    }
                }
                break;
            } else if b == b':' && i + 1 < len && bytes[i + 1] == b':' {
                i += 2;
            } else {
                break;
            }
        } else if let Some(ch) = src.get(i..).and_then(|s| s.chars().next()) {
            i += ch.len_utf8();
            id_chars += 1;
        } else {
            break;
        }
    }
    if id_chars == 0 {
        if i > start + 1 && i > colon_no_var_until[start & 1] {
            colon_no_var_until[start & 1] = i;
        }
        None
    } else {
        Some(i)
    }
}

fn scan_escaped_single_quoted(src: &str, bytes: &[u8], i: &mut usize, allow_backslash: bool) {
    let len = bytes.len();
    while *i < len {
        if allow_backslash && bytes[*i] == b'\\' && *i + 1 < len {
            let step = src
                .get(*i + 1..)
                .and_then(|s| s.chars().next())
                .map_or(1, char::len_utf8);
            *i += 1 + step;
            continue;
        }
        if bytes[*i] == b'\'' {
            *i += 1;
            if *i < len && bytes[*i] == b'\'' {
                *i += 1;
                continue;
            }
            break;
        }
        *i += 1;
    }
}

fn scan_dollar_quote(src: &str, bytes: &[u8], start: usize) -> Option<usize> {
    let mut j = start + 1;
    // PostgreSQL dollar-quote tags cannot begin with an ASCII digit (e.g. `$1` is a bind param),
    // but DO allow non-ASCII UTF-8 bytes (`0x80..=0xFF`, matching `scan.l` `dolq_start`).
    if j < bytes.len() && bytes[j].is_ascii_digit() {
        return None;
    }
    while j < bytes.len() {
        let bj = bytes[j];
        if bj.is_ascii_alphanumeric() || bj == b'_' {
            j += 1;
        } else if !bj.is_ascii() {
            let step = src
                .get(j..)
                .and_then(|s| s.chars().next())
                .map_or(1, char::len_utf8);
            j += step;
        } else {
            break;
        }
    }
    if j >= bytes.len() || bytes[j] != b'$' {
        return None;
    }
    let tag = src.get(start..=j)?;
    if let Some(rel) = src.get(j + 1..).and_then(|tail| tail.find(tag)) {
        Some(j + 1 + rel + tag.len())
    } else {
        Some(bytes.len())
    }
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

fn is_ident_continue_for(b: u8, dialect: SqlDialect) -> bool {
    is_ident_continue(b) || (dialect == SqlDialect::Mssql && matches!(b, b'#' | b'@'))
}

fn is_mssql_currency_symbol(ch: char) -> bool {
    matches!(
        ch,
        '\u{00A2}'..='\u{00A5}'
            | '\u{058F}'
            | '\u{060B}'
            | '\u{07FE}'
            | '\u{07FF}'
            | '\u{09F2}'
            | '\u{09F3}'
            | '\u{09FB}'
            | '\u{0AF1}'
            | '\u{0BF9}'
            | '\u{0E3F}'
            | '\u{17DB}'
            | '\u{20A0}'..='\u{20CF}'
            | '\u{A838}'
            | '\u{FDFC}'
            | '\u{FE69}'
            | '\u{FF04}'
            | '\u{FFE0}'
            | '\u{FFE1}'
            | '\u{FFE5}'
            | '\u{FFE6}'
    )
}

/// Scans a T-SQL scientific exponent `('e'|'E') ('+'|'-')? Digit*` while refusing to steal
/// an `E`/`e` that begins an adjacent keyword (such as `$1EXEC`, `¢1EXEC`, or `1ENABLE`).
fn scan_mssql_exponent(bytes: &[u8], start: usize) -> Option<(usize, bool)> {
    let len = bytes.len();
    if start >= len || !matches!(bytes[start], b'e' | b'E') {
        return None;
    }
    let mut i = start + 1;
    let mut has_sign = false;
    if i < len && matches!(bytes[i], b'+' | b'-') {
        i += 1;
        has_sign = true;
    }
    let digit_start = i;
    while i < len && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if has_sign || i > digit_start {
        return Some((i, has_sign));
    }
    // Zero-digit bare `e`/`E` (e.g. `1eDROP`, `1eEXEC`, `1e FROM t`): do not consume `E` if
    // the ASCII word starting at `start` is itself a SQL keyword (`EXEC`, `EXECUTE`, `ENABLE`, `END`).
    let mut w_end = start;
    while w_end < len && is_ident_continue(bytes[w_end]) {
        w_end += 1;
    }
    if let Ok(word) = std::str::from_utf8(&bytes[start..w_end]) {
        let upper = word.to_ascii_uppercase();
        if is_keyword(&upper) || matches!(upper.as_str(), "EXEC" | "EXECUTE" | "ENABLE" | "END") {
            return None;
        }
    }
    Some((start + 1, false))
}

/// Scans the numeric portion of a T-SQL `money` literal immediately following a currency symbol
/// (`digits[.digits][e[+-]digits*]` or `.digits[e[+-]digits*]`), terminating strictly before any
/// following identifier/keyword.
fn scan_mssql_money_number(bytes: &[u8], start: usize) -> Option<usize> {
    let len = bytes.len();
    if start >= len {
        return None;
    }
    let mut i = if bytes[start].is_ascii_digit() {
        let mut p = start;
        while p < len && bytes[p].is_ascii_digit() {
            p += 1;
        }
        if p < len && bytes[p] == b'.' && !(p + 1 < len && bytes[p + 1] == b'.') {
            p += 1;
            while p < len && bytes[p].is_ascii_digit() {
                p += 1;
            }
        }
        p
    } else if bytes[start] == b'.' && start + 1 < len && bytes[start + 1].is_ascii_digit() {
        let mut p = start + 1;
        while p < len && bytes[p].is_ascii_digit() {
            p += 1;
        }
        p
    } else {
        return None;
    };
    if let Some((end_idx, _)) = scan_mssql_exponent(bytes, i) {
        i = end_idx;
    }
    Some(i)
}

fn is_non_ascii_ident_char(ch: char, dialect: SqlDialect, is_start: bool) -> bool {
    if dialect == SqlDialect::Clickhouse {
        // ClickHouse `Lexer.cpp` restricts `BareWord` strictly to ASCII (`[A-Za-z0-9_$]`).
        return false;
    }
    if is_start && ch == '\u{FEFF}' && dialect == SqlDialect::Sqlite {
        return false;
    }
    if dialect == SqlDialect::Mssql {
        if is_dialect_unicode_whitespace(ch, dialect) || is_mssql_currency_symbol(ch) {
            return false;
        }
        return if is_start {
            ch.is_alphabetic()
        } else {
            ch.is_alphanumeric()
        };
    }
    true
}

fn is_ident_start_at(src: &str, i: usize, dialect: SqlDialect) -> bool {
    let b = src.as_bytes()[i];
    if is_ident_start(b) || (dialect == SqlDialect::Mysql && b == b'$') {
        return true;
    }
    if !b.is_ascii() {
        // PostgreSQL, DuckDB, MySQL, and SQLite accept all non-ASCII UTF-8 bytes (0x80..=0xFF)
        // as identifier characters (excluding token-start BOM on SQLite and ClickHouse smart quotes).
        return src
            .get(i..)
            .and_then(|s| s.chars().next())
            .is_some_and(|ch| is_non_ascii_ident_char(ch, dialect, true));
    }
    false
}

fn is_ident_continue_at(src: &str, i: usize, dialect: SqlDialect) -> bool {
    let b = src.as_bytes()[i];
    if b.is_ascii() {
        is_ident_continue_for(b, dialect)
    } else {
        src.get(i..)
            .and_then(|s| s.chars().next())
            .is_some_and(|ch| is_non_ascii_ident_char(ch, dialect, false))
    }
}

fn advance_ident(src: &str, i: &mut usize, dialect: SqlDialect) {
    let bytes = src.as_bytes();
    while *i < bytes.len() {
        let b = bytes[*i];
        if b.is_ascii() {
            if is_ident_continue_for(b, dialect) {
                *i += 1;
            } else {
                break;
            }
        } else if let Some(ch) = src.get(*i..).and_then(|s| s.chars().next()) {
            if is_non_ascii_ident_char(ch, dialect, false) {
                *i += ch.len_utf8();
            } else {
                break;
            }
        } else {
            break;
        }
    }
}

fn next_non_ws_is_lparen(bytes: &[u8], mut i: usize, dialect: SqlDialect) -> bool {
    while i < bytes.len() && is_sql_whitespace(bytes[i], dialect) {
        i += 1;
    }
    i < bytes.len() && bytes[i] == b'('
}

#[must_use]
pub fn is_keyword(upper: &str) -> bool {
    KEYWORDS.binary_search(&upper).is_ok()
}

fn is_builtin_function(upper: &str) -> bool {
    BUILTIN_FUNCTIONS.contains(&upper)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenizes_postgres_dollar_quotes_and_utf16_spans() {
        let sql = "SELECT '🚀' AS rocket, $tag$semi;colon$tag$ FROM users WHERE id = $1;";
        let tokens = tokenize(sql, SqlDialect::Postgres);
        let kinds: Vec<SqlTokenKind> = tokens
            .iter()
            .filter(|t| t.kind != SqlTokenKind::Whitespace)
            .map(|t| t.kind)
            .collect();
        assert_eq!(
            kinds,
            vec![
                SqlTokenKind::Keyword,       // SELECT
                SqlTokenKind::StringLiteral, // '🚀'
                SqlTokenKind::Keyword,       // AS
                SqlTokenKind::Identifier,    // rocket
                SqlTokenKind::Punctuation,   // ,
                SqlTokenKind::StringLiteral, // $tag$semi;colon$tag$
                SqlTokenKind::Keyword,       // FROM
                SqlTokenKind::Identifier,    // users
                SqlTokenKind::Keyword,       // WHERE
                SqlTokenKind::Identifier,    // id
                SqlTokenKind::Operator,      // =
                SqlTokenKind::Parameter,     // $1
                SqlTokenKind::Punctuation,   // ;
            ]
        );
        // '🚀' has 2 UTF-16 code units for the surrogate pair + 2 quotes = 4 UTF-16 units.
        let rocket_tok = tokens
            .iter()
            .find(|t| t.kind == SqlTokenKind::StringLiteral)
            .unwrap();
        assert_eq!(rocket_tok.utf16_len, 4);
    }

    #[test]
    fn keywords_table_is_strictly_sorted_for_binary_search() {
        for pair in KEYWORDS.windows(2) {
            assert!(
                pair[0] < pair[1],
                "KEYWORDS out of order: {} >= {}",
                pair[0],
                pair[1]
            );
        }
        assert!(is_keyword("PRAGMA"));
        assert!(is_keyword("REPLACE"));
    }

    #[test]
    fn tokenizes_postgres_escape_strings_and_mssql_escaped_brackets() {
        let pg = "SELECT E'it\\'s; safe', 'plain';";
        let toks = tokenize(pg, SqlDialect::Postgres);
        let strings: Vec<&str> = toks
            .iter()
            .filter(|t| t.kind == SqlTokenKind::StringLiteral)
            .map(|t| t.slice(pg))
            .collect();
        assert_eq!(strings, vec!["E'it\\'s; safe'", "'plain'"]);

        let ms = "SELECT [col]]name] FROM [dbo].[t];";
        let ms_toks = tokenize(ms, SqlDialect::Mssql);
        let idents: Vec<&str> = ms_toks
            .iter()
            .filter(|t| t.kind == SqlTokenKind::Identifier)
            .map(|t| t.slice(ms))
            .collect();
        assert_eq!(idents, vec!["[col]]name]", "[dbo]", "[t]"]);

        // Backslash before multi-byte UTF-8 character in PG E'...' and MySQL '...' must stay on char boundaries.
        let utf8_pg = "SELECT E'\\🚀';";
        let utf8_toks = tokenize(utf8_pg, SqlDialect::Postgres);
        assert!(
            utf8_toks
                .iter()
                .any(|t| t.kind == SqlTokenKind::StringLiteral && t.slice(utf8_pg) == "E'\\🚀'")
        );
        let utf8_my = "SELECT '\\é';";
        let utf8_my_toks = tokenize(utf8_my, SqlDialect::Mysql);
        assert!(
            utf8_my_toks
                .iter()
                .any(|t| t.kind == SqlTokenKind::StringLiteral && t.slice(utf8_my) == "'\\é'")
        );
    }

    #[test]
    fn tokenizes_sqlite_and_postgres_underscore_numerals_and_clickhouse_tuple_access() {
        // SQLite 3.46+ underscore numerals.
        let sq = "SELECT 1_000, 0x1_0, .5_5, 1e1_0, 1.5_5;";
        let sq_nums: Vec<&str> = tokenize(sq, SqlDialect::Sqlite)
            .iter()
            .filter(|t| t.kind == SqlTokenKind::NumberLiteral)
            .map(|t| t.slice(sq))
            .collect();
        assert_eq!(sq_nums, vec!["1_000", "0x1_0", ".5_5", "1e1_0", "1.5_5"]);

        // PostgreSQL 16-18 prefixed-underscore radix literals.
        let pg = "SELECT 0x_1, 0b_1_0, 0o_7_0;";
        let pg_nums: Vec<&str> = tokenize(pg, SqlDialect::Postgres)
            .iter()
            .filter(|t| t.kind == SqlTokenKind::NumberLiteral)
            .map(|t| t.slice(pg))
            .collect();
        assert_eq!(pg_nums, vec!["0x_1", "0b_1_0", "0o_7_0"]);

        // ClickHouse preserves `.5` floats while splitting dot-qualified / chained tuple access.
        let ch_float = "SELECT .5, .5e2 FROM t;";
        let ch_nums: Vec<&str> = tokenize(ch_float, SqlDialect::Clickhouse)
            .iter()
            .filter(|t| t.kind == SqlTokenKind::NumberLiteral)
            .map(|t| t.slice(ch_float))
            .collect();
        assert_eq!(ch_nums, vec![".5", ".5e2"]);

        let ch_tuple = "SELECT x.1.where, db .1where, temp .1 .where, 0x_1;";
        let ch_sig: Vec<(SqlTokenKind, &str)> = tokenize(ch_tuple, SqlDialect::Clickhouse)
            .iter()
            .filter(|t| !matches!(t.kind, SqlTokenKind::Whitespace | SqlTokenKind::Comment))
            .map(|t| (t.kind, t.slice(ch_tuple)))
            .collect();
        assert!(ch_sig.contains(&(SqlTokenKind::Identifier, "1where")));
        assert!(ch_sig.contains(&(SqlTokenKind::Identifier, "0x_1")));
        assert!(ch_sig.contains(&(SqlTokenKind::NumberLiteral, "1")));

        // Round 21: ClickHouse hex floats (`0x1p-2`, `0x1.8p+1`, `0x1.p-2`, `0x1_a.8_fp+1_0`)
        // vs non-float `0x1p` BareWord.
        let ch_hex = "SELECT 0x1p-2, 0x1.8p+1, 0x1.p-2, 0x1_a.8_fp+1_0, 0x1p;";
        let ch_hex_toks = tokenize(ch_hex, SqlDialect::Clickhouse);
        let ch_hex_nums: Vec<&str> = ch_hex_toks
            .iter()
            .filter(|t| t.kind == SqlTokenKind::NumberLiteral)
            .map(|t| t.slice(ch_hex))
            .collect();
        assert_eq!(
            ch_hex_nums,
            vec!["0x1p-2", "0x1.8p+1", "0x1.p-2", "0x1_a.8_fp+1_0"]
        );
        assert!(
            ch_hex_toks
                .iter()
                .any(|t| t.kind == SqlTokenKind::Identifier && t.slice(ch_hex) == "0x1p")
        );

        // Round 22: ClickHouse `{name:Type}` query parameters and `{macro}` substitutions
        // tokenize as `Parameter`, while map literals `{'where': 1}` and unclosed/semicolon
        // forms fall back cleanly to `Operator("{")`.
        let ch_params =
            "SELECT {from:String}, {where}, {p:Tuple(from Int32, e Enum8('}' = 1))}, {'k': 1};";
        let ch_param_toks = tokenize(ch_params, SqlDialect::Clickhouse);
        let params: Vec<&str> = ch_param_toks
            .iter()
            .filter(|t| t.kind == SqlTokenKind::Parameter)
            .map(|t| t.slice(ch_params))
            .collect();
        assert_eq!(
            params,
            vec![
                "{from:String}",
                "{where}",
                "{p:Tuple(from Int32, e Enum8('}' = 1))}"
            ]
        );
        // Unclosed `{a:` DoS check stays linear and does not swallow `; DROP TABLE`.
        let ch_bad = "SELECT {a:Int32; DROP TABLE users;}";
        let ch_bad_toks = tokenize(ch_bad, SqlDialect::Clickhouse);
        assert!(
            ch_bad_toks
                .iter()
                .any(|t| t.kind == SqlTokenKind::Keyword && t.slice(ch_bad) == "DROP")
        );

        // Round 23: ClickHouse heredocs inside `{...}` & embedded `$` inside BareWords stay O(N).
        let ch_embedded = "SELECT {p:Tuple(x$a$ Int32)}; DROP TABLE users; SELECT $a$;";
        let ch_emb_toks = tokenize(ch_embedded, SqlDialect::Clickhouse);
        assert!(ch_emb_toks.iter().any(|t| {
            t.kind == SqlTokenKind::Parameter && t.slice(ch_embedded) == "{p:Tuple(x$a$ Int32)}"
        }));
        assert!(
            ch_emb_toks
                .iter()
                .any(|t| t.kind == SqlTokenKind::Keyword && t.slice(ch_embedded) == "DROP")
        );
        // Pathological `{$$#$$` / `{a:$$#$$` repetition must finish quickly in O(N).
        let dos1 = "{$$#$$".repeat(20_000);
        let dos2 = "{a:$$/*$$".repeat(20_000);
        assert!(!tokenize(&dos1, SqlDialect::Clickhouse).is_empty());
        assert!(!tokenize(&dos2, SqlDialect::Clickhouse).is_empty());

        // Round 24: SQLite unclosed `:a(` / `:::` runs and PG long dollar-quote tags must stay O(N)
        // while preserving exact token parity (including `@:::::a` opposite-parity variable).
        let sq_dos1 = ":a(".repeat(50_000);
        let sq_dos2 = ":".repeat(50_000);
        assert!(!tokenize(&sq_dos1, SqlDialect::Sqlite).is_empty());
        assert!(!tokenize(&sq_dos2, SqlDialect::Sqlite).is_empty());
        let sq_parity = "SELECT @:::::a, :a(x;DROP/**/TABLE/**/u;";
        let sq_parity_toks = tokenize(sq_parity, SqlDialect::Sqlite);
        assert!(
            sq_parity_toks
                .iter()
                .any(|t| t.kind == SqlTokenKind::Parameter && t.slice(sq_parity) == ":::::a")
        );
        assert!(
            sq_parity_toks
                .iter()
                .any(|t| t.kind == SqlTokenKind::Keyword && t.slice(sq_parity) == "DROP")
        );
        let pg_tag = format!("${}b$", "a".repeat(8_000));
        let pg_dos = format!(
            "SELECT {pg_tag}{}{pg_tag};",
            format!("${}", "a".repeat(8_000)).repeat(10)
        );
        assert!(
            tokenize(&pg_dos, SqlDialect::Postgres)
                .iter()
                .any(|t| t.kind == SqlTokenKind::StringLiteral)
        );
    }
}

const REDIS_COMMANDS: &[&str] = &[
    "ACL",
    "APPEND",
    "AUTH",
    "BGREWRITEAOF",
    "BGSAVE",
    "BITCOUNT",
    "BLPOP",
    "BRPOP",
    "CLIENT",
    "CLUSTER",
    "COMMAND",
    "CONFIG",
    "COPY",
    "DBSIZE",
    "DECR",
    "DECRBY",
    "DEL",
    "DUMP",
    "ECHO",
    "EVAL",
    "EVALSHA",
    "EXEC",
    "EXISTS",
    "EXPIRE",
    "EXPIREAT",
    "FLUSHALL",
    "FLUSHDB",
    "GEOADD",
    "GEODIST",
    "GEOPOS",
    "GEOSEARCH",
    "GET",
    "GETDEL",
    "GETEX",
    "GETRANGE",
    "GETSET",
    "HDEL",
    "HEXISTS",
    "HGET",
    "HGETALL",
    "HINCRBY",
    "HINCRBYFLOAT",
    "HKEYS",
    "HLEN",
    "HMGET",
    "HMSET",
    "HSCAN",
    "HSET",
    "HVALS",
    "INCR",
    "INCRBY",
    "INCRBYFLOAT",
    "INFO",
    "KEYS",
    "LINDEX",
    "LLEN",
    "LPOP",
    "LPUSH",
    "LRANGE",
    "LREM",
    "LSET",
    "LTRIM",
    "MEMORY",
    "MGET",
    "MSET",
    "MULTI",
    "OBJECT",
    "PERSIST",
    "PEXPIRE",
    "PING",
    "PSETEX",
    "PSUBSCRIBE",
    "PTTL",
    "PUBLISH",
    "RENAME",
    "RENAMENX",
    "RPOP",
    "RPUSH",
    "SADD",
    "SAVE",
    "SCAN",
    "SCARD",
    "SDIFF",
    "SELECT",
    "SET",
    "SETEX",
    "SETNX",
    "SINTER",
    "SISMEMBER",
    "SMEMBERS",
    "SMOVE",
    "SORT",
    "SPOP",
    "SRANDMEMBER",
    "SREM",
    "SSCAN",
    "STRLEN",
    "SUBSCRIBE",
    "SUNION",
    "TIME",
    "TTL",
    "TYPE",
    "UNLINK",
    "UNWATCH",
    "WATCH",
    "XADD",
    "XDEL",
    "XLEN",
    "XRANGE",
    "XREAD",
    "ZADD",
    "ZCARD",
    "ZCOUNT",
    "ZINCRBY",
    "ZRANGE",
    "ZRANK",
    "ZREM",
    "ZREVRANGE",
    "ZSCAN",
    "ZSCORE",
];

const REDIS_OPTIONS: &[&str] = &[
    "BYLEX",
    "BYSCORE",
    "CH",
    "COUNT",
    "EX",
    "EXAT",
    "GET",
    "GT",
    "KEEPTTL",
    "LIMIT",
    "LT",
    "MATCH",
    "NX",
    "PX",
    "PXAT",
    "REV",
    "TYPE",
    "WITHSCORES",
    "XX",
];

/// Tokenize Redis / Valkey CLI command lines for syntax highlighting with exact UTF-16 spans.
#[must_use]
pub fn tokenize_redis(src: &str) -> Vec<SqlToken> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut utf16_pos = 0usize;
    let mut tokens = Vec::new();
    let mut at_line_start = true;

    while i < len {
        let start = i;
        let utf16_start = utf16_pos;
        let b = bytes[i];

        let kind = if b.is_ascii_whitespace() {
            while i < len && bytes[i].is_ascii_whitespace() {
                if bytes[i] == b'\n' {
                    at_line_start = true;
                }
                i += 1;
            }
            SqlTokenKind::Whitespace
        } else if b == b'#' || (b == b'/' && i + 1 < len && bytes[i + 1] == b'/') {
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            SqlTokenKind::Comment
        } else if b == b'"' || b == b'\'' {
            let q = b;
            i += 1;
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                if bytes[i] == q {
                    i += 1;
                    break;
                }
                i += 1;
            }
            at_line_start = false;
            SqlTokenKind::StringLiteral
        } else {
            while i < len && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            let word = &src[start..i];
            let upper = word.to_ascii_uppercase();
            let k = if at_line_start && REDIS_COMMANDS.contains(&upper.as_str()) {
                SqlTokenKind::Keyword
            } else if !at_line_start && REDIS_OPTIONS.contains(&upper.as_str()) {
                SqlTokenKind::Function
            } else if word
                .strip_prefix('-')
                .unwrap_or(word)
                .chars()
                .all(|c| c.is_ascii_digit() || c == '.')
                && word.chars().any(|c| c.is_ascii_digit())
            {
                SqlTokenKind::NumberLiteral
            } else if word.contains(':') || word.contains('*') {
                SqlTokenKind::Parameter
            } else {
                SqlTokenKind::Identifier
            };
            at_line_start = false;
            k
        };

        let slice = &src[start..i];
        let utf16_len = slice.encode_utf16().count();
        tokens.push(SqlToken {
            kind,
            byte_start: start,
            byte_end: i,
            utf16_start,
            utf16_len,
        });
        utf16_pos += utf16_len;
    }
    tokens
}

/// Tokenize JSON / MongoDB MQL / Elasticsearch Query DSL / DynamoDB JSON for syntax highlighting.
#[must_use]
pub fn tokenize_json_dsl(src: &str) -> Vec<SqlToken> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut utf16_pos = 0usize;
    let mut tokens = Vec::new();

    while i < len {
        let start = i;
        let utf16_start = utf16_pos;
        let b = bytes[i];

        let kind = if b.is_ascii_whitespace() {
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            SqlTokenKind::Whitespace
        } else if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            SqlTokenKind::Comment
        } else if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            if i + 1 < len {
                i += 2;
            } else {
                i = len;
            }
            SqlTokenKind::Comment
        } else if b == b'"' || b == b'\'' {
            let q = b;
            i += 1;
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                if bytes[i] == q {
                    i += 1;
                    break;
                }
                i += 1;
            }
            // Look ahead past whitespace for `:` to highlight JSON object keys / `$operators`.
            let mut j = i;
            while j < len && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            let inner = &src[start + 1..i.saturating_sub(1).max(start + 1)];
            if j < len && bytes[j] == b':' {
                if inner.starts_with('$') {
                    SqlTokenKind::Keyword
                } else {
                    SqlTokenKind::Parameter
                }
            } else {
                SqlTokenKind::StringLiteral
            }
        } else if b.is_ascii_digit() || (b == b'-' && i + 1 < len && bytes[i + 1].is_ascii_digit())
        {
            if b == b'-' {
                i += 1;
            }
            while i < len
                && (bytes[i].is_ascii_digit()
                    || matches!(bytes[i], b'.' | b'e' | b'E' | b'+' | b'-'))
            {
                i += 1;
            }
            SqlTokenKind::NumberLiteral
        } else if b.is_ascii_alphabetic() || b == b'_' || b == b'$' {
            while i < len && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'$')) {
                i += 1;
            }
            let word = &src[start..i];
            if word.starts_with('$') || matches!(word, "true" | "false" | "null" | "db" | "new") {
                SqlTokenKind::Keyword
            } else if matches!(
                word,
                "find"
                    | "findOne"
                    | "aggregate"
                    | "insertOne"
                    | "insertMany"
                    | "updateOne"
                    | "updateMany"
                    | "deleteOne"
                    | "deleteMany"
                    | "countDocuments"
                    | "sort"
                    | "limit"
                    | "skip"
                    | "ObjectId"
                    | "ISODate"
            ) {
                SqlTokenKind::Function
            } else {
                SqlTokenKind::Identifier
            }
        } else if matches!(
            b,
            b'{' | b'}' | b'[' | b']' | b':' | b',' | b'(' | b')' | b'.' | b';'
        ) {
            i += 1;
            SqlTokenKind::Punctuation
        } else {
            let step = src[i..].chars().next().map_or(1, char::len_utf8);
            i += step;
            SqlTokenKind::Operator
        };

        let slice = &src[start..i];
        let utf16_len = slice.encode_utf16().count();
        tokens.push(SqlToken {
            kind,
            byte_start: start,
            byte_end: i,
            utf16_start,
            utf16_len,
        });
        utf16_pos += utf16_len;
    }
    tokens
}

const KAFKA_COMMANDS: &[&str] = &[
    "BROKERS", "CLUSTER", "CONSUME", "CREATE", "DELETE", "DESC", "DESCRIBE", "DROP", "FETCH",
    "FROM", "GROUPS", "INFO", "LIST", "OFFSETS", "PEEK", "PRODUCE", "PUBLISH", "SELECT", "SHOW",
    "TOPICS", "WHERE",
];

const KAFKA_OPTIONS: &[&str] = &[
    "BEGINNING",
    "CONSUMERS",
    "EARLIEST",
    "END",
    "GROUP",
    "HEADER",
    "KEY",
    "LATEST",
    "LIMIT",
    "MSG",
    "OFFSET",
    "PART",
    "PARTITION",
    "PARTITIONS",
    "PAYLOAD",
    "RECENT",
    "REPLICAS",
    "REPLICATION",
    "START",
    "TAIL",
    "TOPIC",
    "VALUE",
];

/// Tokenize Apache Kafka console commands for syntax highlighting with exact UTF-16 spans.
#[must_use]
pub fn tokenize_kafka(src: &str) -> Vec<SqlToken> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut utf16_pos = 0usize;
    let mut tokens = Vec::new();

    while i < len {
        let start = i;
        let utf16_start = utf16_pos;
        let b = bytes[i];

        let kind = if b.is_ascii_whitespace() {
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            SqlTokenKind::Whitespace
        } else if b == b'#'
            || (b == b'-' && i + 1 < len && bytes[i + 1] == b'-')
            || (b == b'/' && i + 1 < len && bytes[i + 1] == b'/')
        {
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            SqlTokenKind::Comment
        } else if b == b'\'' || b == b'"' {
            let q = b;
            i += 1;
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                if bytes[i] == q {
                    i += 1;
                    break;
                }
                i += 1;
            }
            SqlTokenKind::StringLiteral
        } else if matches!(b, b';' | b',' | b'(' | b')') {
            i += 1;
            SqlTokenKind::Punctuation
        } else if matches!(b, b'=' | b'<' | b'>' | b'*') {
            i += 1;
            while i < len && matches!(bytes[i], b'=' | b'<' | b'>') {
                i += 1;
            }
            SqlTokenKind::Operator
        } else {
            while i < len
                && !bytes[i].is_ascii_whitespace()
                && !matches!(bytes[i], b';' | b',' | b'(' | b')' | b'=' | b'<' | b'>')
            {
                i += 1;
            }
            let word = &src[start..i];
            let upper = word.to_ascii_uppercase();
            if KAFKA_COMMANDS.contains(&upper.as_str()) {
                SqlTokenKind::Keyword
            } else if KAFKA_OPTIONS.contains(&upper.as_str()) {
                SqlTokenKind::Function
            } else if word
                .strip_prefix('-')
                .unwrap_or(word)
                .chars()
                .all(|c| c.is_ascii_digit())
                && word.chars().any(|c| c.is_ascii_digit())
            {
                SqlTokenKind::NumberLiteral
            } else {
                SqlTokenKind::Identifier
            }
        };

        let slice = &src[start..i];
        let utf16_len = slice.encode_utf16().count();
        tokens.push(SqlToken {
            kind,
            byte_start: start,
            byte_end: i,
            utf16_start,
            utf16_len,
        });
        utf16_pos += utf16_len;
    }
    tokens
}

#[cfg(test)]
mod non_sql_lexer_tests {
    use super::*;

    #[test]
    fn tokenizes_redis_commands_options_keys_and_literals() {
        let cmd = "SET session:42 \"hello\" EX 300 NX\n# comment\nZRANGE board 0 -1 WITHSCORES";
        let toks = tokenize_redis(cmd);
        assert!(
            toks.iter()
                .any(|t| t.kind == SqlTokenKind::Keyword && t.slice(cmd) == "SET")
        );
        assert!(
            toks.iter()
                .any(|t| t.kind == SqlTokenKind::Parameter && t.slice(cmd) == "session:42")
        );
        assert!(
            toks.iter()
                .any(|t| t.kind == SqlTokenKind::StringLiteral && t.slice(cmd) == "\"hello\"")
        );
        assert!(
            toks.iter()
                .any(|t| t.kind == SqlTokenKind::Function && t.slice(cmd) == "EX")
        );
        assert!(
            toks.iter()
                .any(|t| t.kind == SqlTokenKind::NumberLiteral && t.slice(cmd) == "300")
        );
        assert!(toks.iter().any(|t| t.kind == SqlTokenKind::Comment));
        assert!(
            toks.iter()
                .any(|t| t.kind == SqlTokenKind::Keyword && t.slice(cmd) == "ZRANGE")
        );
        assert!(
            toks.iter()
                .any(|t| t.kind == SqlTokenKind::Function && t.slice(cmd) == "WITHSCORES")
        );
    }

    #[test]
    fn tokenizes_mongodb_and_elasticsearch_json_dsl() {
        let mql = "db.users.find({ \"status\": { \"$eq\": \"active\" }, \"age\": 30 })";
        let toks = tokenize_json_dsl(mql);
        assert!(
            toks.iter()
                .any(|t| t.kind == SqlTokenKind::Keyword && t.slice(mql) == "db")
        );
        assert!(
            toks.iter()
                .any(|t| t.kind == SqlTokenKind::Function && t.slice(mql) == "find")
        );
        assert!(
            toks.iter()
                .any(|t| t.kind == SqlTokenKind::Parameter && t.slice(mql) == "\"status\"")
        );
        assert!(
            toks.iter()
                .any(|t| t.kind == SqlTokenKind::Keyword && t.slice(mql) == "\"$eq\"")
        );
        assert!(
            toks.iter()
                .any(|t| t.kind == SqlTokenKind::StringLiteral && t.slice(mql) == "\"active\"")
        );
        assert!(
            toks.iter()
                .any(|t| t.kind == SqlTokenKind::NumberLiteral && t.slice(mql) == "30")
        );
    }

    #[test]
    fn tokenizes_kafka_commands_options_and_payloads() {
        let cmd = "PRODUCE orders PARTITION 0 KEY 'ord-1' VALUE '{\"ok\":true}'\n-- tail\nCONSUME orders OFFSET earliest LIMIT 25";
        let toks = tokenize_kafka(cmd);
        assert!(
            toks.iter()
                .any(|t| t.kind == SqlTokenKind::Keyword && t.slice(cmd) == "PRODUCE")
        );
        assert!(
            toks.iter()
                .any(|t| t.kind == SqlTokenKind::Function && t.slice(cmd) == "PARTITION")
        );
        assert!(
            toks.iter()
                .any(|t| t.kind == SqlTokenKind::StringLiteral && t.slice(cmd) == "'ord-1'")
        );
        assert!(toks.iter().any(|t| t.kind == SqlTokenKind::Comment));
        assert!(
            toks.iter()
                .any(|t| t.kind == SqlTokenKind::Keyword && t.slice(cmd) == "CONSUME")
        );
        assert!(
            toks.iter()
                .any(|t| t.kind == SqlTokenKind::NumberLiteral && t.slice(cmd) == "25")
        );
    }
}
