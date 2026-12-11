use crate::lexer::SqlDialect;
use qb_core::CellValue;

/// Quote a SQL identifier safely for the target dialect.
#[must_use]
pub fn quote_identifier(ident: &str, dialect: SqlDialect) -> String {
    match dialect {
        SqlDialect::Mysql => format!("`{}`", ident.replace('`', "``")),
        SqlDialect::Mssql => format!("[{}]", ident.replace(']', "]]")),
        // ClickHouse interprets backslash escapes (`\"`, `\\`) inside double-quoted identifiers.
        SqlDialect::Clickhouse => {
            format!("\"{}\"", ident.replace('\\', "\\\\").replace('"', "\\\""))
        }
        _ => format!("\"{}\"", ident.replace('"', "\"\"")),
    }
}

/// Format a [`CellValue`] as a dialect-escaped SQL literal for deterministic SQL Preview (`👁`).
#[must_use]
pub fn quote_literal(val: &CellValue, dialect: SqlDialect) -> String {
    match val {
        CellValue::Null => "NULL".to_owned(),
        CellValue::Int64(v) => v.to_string(),
        CellValue::Float64(v) => {
            if v.is_finite() {
                v.to_string()
            } else if v.is_nan() {
                match dialect {
                    SqlDialect::Postgres => "'NaN'::double precision".to_owned(),
                    SqlDialect::Duckdb => "'NaN'::DOUBLE".to_owned(),
                    SqlDialect::Clickhouse => "nan".to_owned(),
                    _ => "NULL".to_owned(),
                }
            } else if v.is_sign_positive() {
                match dialect {
                    SqlDialect::Postgres => "'Infinity'::double precision".to_owned(),
                    SqlDialect::Duckdb => "'Infinity'::DOUBLE".to_owned(),
                    SqlDialect::Clickhouse => "inf".to_owned(),
                    SqlDialect::Sqlite => "9e999".to_owned(),
                    _ => "NULL".to_owned(),
                }
            } else {
                match dialect {
                    SqlDialect::Postgres => "'-Infinity'::double precision".to_owned(),
                    SqlDialect::Duckdb => "'-Infinity'::DOUBLE".to_owned(),
                    SqlDialect::Clickhouse => "-inf".to_owned(),
                    SqlDialect::Sqlite => "-9e999".to_owned(),
                    _ => "NULL".to_owned(),
                }
            }
        }
        CellValue::Decimal(d) => {
            if is_plain_decimal(d) {
                d.clone()
            } else {
                quote_string_literal(d, dialect)
            }
        }
        CellValue::Bool(b) => match dialect {
            SqlDialect::Sqlite | SqlDialect::Mssql => if *b { "1" } else { "0" }.to_owned(),
            _ => if *b { "TRUE" } else { "FALSE" }.to_owned(),
        },
        CellValue::Text(s) | CellValue::Timestamp(s) | CellValue::Json(s) => {
            quote_string_literal(s, dialect)
        }
        CellValue::Binary(bytes) => {
            let mut hex = String::with_capacity(bytes.len() * 2);
            for b in bytes {
                use core::fmt::Write;
                let _ = write!(&mut hex, "{b:02x}");
            }
            match dialect {
                SqlDialect::Postgres => format!("'\\x{hex}'::bytea"),
                SqlDialect::Sqlite | SqlDialect::Mysql => format!("X'{hex}'"),
                SqlDialect::Duckdb => format!("from_hex('{hex}')"),
                SqlDialect::Clickhouse => format!("unhex('{hex}')"),
                SqlDialect::Mssql => {
                    if hex.is_empty() {
                        "0x".to_owned()
                    } else {
                        format!("0x{hex}")
                    }
                }
            }
        }
    }
}

fn quote_string_literal(s: &str, dialect: SqlDialect) -> String {
    if matches!(dialect, SqlDialect::Mysql | SqlDialect::Clickhouse) {
        format!("'{}'", s.replace('\\', "\\\\").replace('\'', "''"))
    } else {
        format!("'{}'", s.replace('\'', "''"))
    }
}

fn is_plain_decimal(s: &str) -> bool {
    let body = s
        .strip_prefix('+')
        .or_else(|| s.strip_prefix('-'))
        .unwrap_or(s);
    if body.is_empty() {
        return false;
    }
    let mut seen_dot = false;
    let mut digits = 0usize;
    for ch in body.chars() {
        if ch.is_ascii_digit() {
            digits += 1;
        } else if ch == '.' && !seen_dot {
            seen_dot = true;
        } else {
            return false;
        }
    }
    digits > 0 && !body.starts_with('.') && !body.ends_with('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_non_numeric_decimals_and_mysql_backslashes() {
        assert_eq!(
            quote_literal(
                &CellValue::Decimal("-123.45".to_owned()),
                SqlDialect::Postgres
            ),
            "-123.45"
        );
        assert_eq!(
            quote_literal(&CellValue::Decimal("NaN".to_owned()), SqlDialect::Postgres),
            "'NaN'"
        );
        assert_eq!(
            quote_literal(
                &CellValue::Decimal("Infinity".to_owned()),
                SqlDialect::Postgres
            ),
            "'Infinity'"
        );
        assert_eq!(
            quote_literal(
                &CellValue::Text(r"C:\tmp\it's".to_owned()),
                SqlDialect::Mysql
            ),
            r"'C:\\tmp\\it''s'"
        );
        assert_eq!(
            quote_literal(
                &CellValue::Text(r"C:\tmp\it's".to_owned()),
                SqlDialect::Postgres
            ),
            r"'C:\tmp\it''s'"
        );
    }
}
