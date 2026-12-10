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
    "ALTER",
    "ANALYZE",
    "AND",
    "AS",
    "ASC",
    "ATTACH",
    "BEGIN",
    "BETWEEN",
    "BY",
    "CALL",
    "CASE",
    "CAST",
    "CHECK",
    "CLUSTER",
    "COALESCE",
    "COLUMN",
    "COMMIT",
    "CONFLICT",
    "CONSTRAINT",
    "COPY",
    "CREATE",
    "CROSS",
    "CURRENT_DATE",
    "CURRENT_TIMESTAMP",
    "DATABASE",
    "DEFAULT",
    "DELETE",
    "DESC",
    "DESCRIBE",
    "DETACH",
    "DISCARD",
    "DISTINCT",
    "DO",
    "DROP",
    "ELSE",
    "END",
    "EXCEPT",
    "EXISTS",
    "EXPLAIN",
    "FALSE",
    "FETCH",
    "FILTER",
    "FOR",
    "FOREIGN",
    "FROM",
    "FULL",
    "FUNCTION",
    "GRANT",
    "GROUP",
    "HAVING",
    "IF",
    "ILIKE",
    "IN",
    "INDEX",
    "INNER",
    "INSERT",
    "INTERSECT",
    "INTO",
    "IS",
    "JOIN",
    "KEY",
    "LEFT",
    "LIKE",
    "LIMIT",
    "MERGE",
    "NOT",
    "NULL",
    "OFFSET",
    "ON",
    "OR",
    "ORDER",
    "OUTER",
    "OVER",
    "PARTITION",
    "PRAGMA",
    "PRIMARY",
    "PROGRAM",
    "RECURSIVE",
    "REFERENCES",
    "REINDEX",
    "RENAME",
    "REPLACE",
    "RETURNING",
    "REVOKE",
    "RIGHT",
    "ROLLBACK",
    "SCHEMA",
    "SELECT",
    "SET",
    "SHOW",
    "TABLE",
    "TEMP",
    "TEMPORARY",
    "THEN",
    "TRANSACTION",
    "TRUE",
    "TRUNCATE",
    "UNION",
    "UNIQUE",
    "UPDATE",
    "USING",
    "VACUUM",
    "VALUES",
    "VIEW",
    "WHEN",
    "WHERE",
    "WINDOW",
    "WITH",
];

const BUILTIN_FUNCTIONS: &[&str] = &[
    "AVG",
    "COUNT",
    "MAX",
    "MIN",
    "SUM",
    "NOW",
    "LOWER",
    "UPPER",
    "TRIM",
    "SUBSTRING",
    "CONCAT",
    "COALESCE",
    "NULLIF",
    "JSON_AGG",
    "JSONB_BUILD_OBJECT",
    "DATE_TRUNC",
    "EXTRACT",
    "ROW_NUMBER",
    "RANK",
    "DENSE_RANK",
    "UUIDV7",
];

/// Tokenize SQL text cleanly with dialect-specific quoting, comments, and UTF-16 spans.
#[must_use]
pub fn tokenize(src: &str, dialect: SqlDialect) -> Vec<SqlToken> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut utf16_pos = 0usize;
    let mut tokens = Vec::new();

    while i < len {
        let start = i;
        let utf16_start = utf16_pos;
        let b = bytes[i];

        let kind = if is_sql_whitespace(b) {
            while i < len && is_sql_whitespace(bytes[i]) {
                i += 1;
            }
            SqlTokenKind::Whitespace
        } else if b == b'-'
            && i + 1 < len
            && bytes[i + 1] == b'-'
            && (dialect != SqlDialect::Mysql
                || i + 2 == len
                || is_sql_whitespace(bytes[i + 2])
                || bytes[i + 2].is_ascii_control())
        {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            SqlTokenKind::Comment
        } else if dialect == SqlDialect::Mysql && b == b'#' {
            i += 1;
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
        } else if (b == b'u' || b == b'U')
            && i + 2 < len
            && bytes[i + 1] == b'&'
            && bytes[i + 2] == b'\''
        {
            i += 3;
            scan_escaped_single_quoted(src, bytes, &mut i, false);
            SqlTokenKind::StringLiteral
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
                if dialect == SqlDialect::Mysql && bytes[i] == b'\\' && i + 1 < len {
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
            } else {
                i += 1;
                SqlTokenKind::Operator
            }
        } else if b == b'$'
            && i + 1 < len
            && (bytes[i + 1].is_ascii_digit() || is_ident_start(bytes[i + 1]))
        {
            i += 1;
            while i < len && is_ident_continue(bytes[i]) {
                i += 1;
            }
            SqlTokenKind::Parameter
        } else if b == b'@'
            && i + 1 < len
            && (is_ident_start(bytes[i + 1])
                || (bytes[i + 1] == b'@' && i + 2 < len && is_ident_start(bytes[i + 2])))
        {
            i += 1;
            if i < len && bytes[i] == b'@' {
                i += 1;
            }
            while i < len && is_ident_continue(bytes[i]) {
                i += 1;
            }
            SqlTokenKind::Parameter
        } else if (b == b'?' && (i + 1 >= len || !matches!(bytes[i + 1], b'&' | b'|')))
            || (b == b':' && i + 1 < len && is_ident_start(bytes[i + 1]))
        {
            i += 1;
            while i < len && is_ident_continue(bytes[i]) {
                i += 1;
            }
            SqlTokenKind::Parameter
        } else if b.is_ascii_digit() {
            if b == b'0' && i + 1 < len && (bytes[i + 1] == b'x' || bytes[i + 1] == b'X') {
                i += 2;
                while i < len && bytes[i].is_ascii_hexdigit() {
                    i += 1;
                }
            } else {
                while i < len && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if i < len && bytes[i] == b'.' && i + 1 < len && bytes[i + 1].is_ascii_digit() {
                    i += 1;
                    while i < len && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                // Scientific notation (`1e5`, `1.5e-3`, `2E+10`).
                if i < len && (bytes[i] == b'e' || bytes[i] == b'E') {
                    let mut exp_idx = i + 1;
                    if exp_idx < len && (bytes[exp_idx] == b'+' || bytes[exp_idx] == b'-') {
                        exp_idx += 1;
                    }
                    if exp_idx < len && bytes[exp_idx].is_ascii_digit() {
                        i = exp_idx + 1;
                        while i < len && bytes[i].is_ascii_digit() {
                            i += 1;
                        }
                    }
                }
            }
            SqlTokenKind::NumberLiteral
        } else if is_ident_start_at(src, i) {
            advance_ident(src, &mut i);
            let word = src.get(start..i).unwrap_or("");
            if word.is_ascii() {
                let upper = word.to_ascii_uppercase();
                if is_keyword(&upper) {
                    SqlTokenKind::Keyword
                } else if is_builtin_function(&upper) && next_non_ws_is_lparen(bytes, i) {
                    SqlTokenKind::Function
                } else {
                    SqlTokenKind::Identifier
                }
            } else {
                SqlTokenKind::Identifier
            }
        } else if matches!(b, b'(' | b')' | b',' | b';' | b'.') {
            i += 1;
            SqlTokenKind::Punctuation
        } else if b.is_ascii() {
            i += 1;
            // Combine common 2- and 3-char SQL operators (`!=`, `<>`, `<=`, `<=>`, `>=`, `||`,
            // `::`, `->`, `->>`, `@>`, `<@`, `#>`, `#>>`, `?&`, `?|`, `~*`, `!~`, `!~*`).
            if i < len
                && matches!(
                    (b, bytes[i]),
                    (b'!', b'=')
                        | (b'!', b'~')
                        | (b'<', b'>')
                        | (b'<', b'=')
                        | (b'<', b'@')
                        | (b'>', b'=')
                        | (b'|', b'|')
                        | (b':', b':')
                        | (b'-', b'>')
                        | (b'@', b'>')
                        | (b'#', b'>')
                        | (b'?', b'&')
                        | (b'?', b'|')
                        | (b'~', b'*')
                )
            {
                let second = bytes[i];
                i += 1;
                if i < len
                    && ((b == b'-' && second == b'>' && bytes[i] == b'>')
                        || (b == b'#' && second == b'>' && bytes[i] == b'>')
                        || (b == b'<' && second == b'=' && bytes[i] == b'>')
                        || (b == b'!' && second == b'~' && bytes[i] == b'*'))
                {
                    i += 1;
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

fn is_sql_whitespace(b: u8) -> bool {
    b.is_ascii_whitespace() || b == 0x0B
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
    let tag = &bytes[start..=j];
    let mut k = j + 1;
    while k + tag.len() <= bytes.len() {
        if &bytes[k..k + tag.len()] == tag {
            return Some(k + tag.len());
        }
        k += 1;
    }
    Some(bytes.len())
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

fn is_ident_start_at(src: &str, i: usize) -> bool {
    let b = src.as_bytes()[i];
    if is_ident_start(b) {
        return true;
    }
    if !b.is_ascii() {
        return src
            .get(i..)
            .and_then(|s| s.chars().next())
            .is_some_and(|ch| ch.is_alphabetic() || ch == '_');
    }
    false
}

fn advance_ident(src: &str, i: &mut usize) {
    let bytes = src.as_bytes();
    while *i < bytes.len() {
        let b = bytes[*i];
        if b.is_ascii() {
            if is_ident_continue(b) {
                *i += 1;
            } else {
                break;
            }
        } else if let Some(ch) = src.get(*i..).and_then(|s| s.chars().next()) {
            if ch.is_alphanumeric() || ch == '_' {
                *i += ch.len_utf8();
            } else {
                break;
            }
        } else {
            break;
        }
    }
}

fn next_non_ws_is_lparen(bytes: &[u8], mut i: usize) -> bool {
    while i < bytes.len() && is_sql_whitespace(bytes[i]) {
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
}
