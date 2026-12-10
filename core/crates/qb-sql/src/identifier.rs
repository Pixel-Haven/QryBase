use crate::lexer::SqlDialect;
use qb_core::CellValue;

/// Quote a SQL identifier safely for the target dialect.
#[must_use]
pub fn quote_identifier(ident: &str, dialect: SqlDialect) -> String {
    match dialect {
        SqlDialect::Mysql => format!("`{}`", ident.replace('`', "``")),
        SqlDialect::Mssql => format!("[{}]", ident.replace(']', "]]")),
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
            } else {
                "NULL".to_owned()
            }
        }
        CellValue::Decimal(d) => d.clone(),
        CellValue::Bool(b) => match dialect {
            SqlDialect::Sqlite | SqlDialect::Mssql => if *b { "1" } else { "0" }.to_owned(),
            _ => if *b { "TRUE" } else { "FALSE" }.to_owned(),
        },
        CellValue::Text(s) | CellValue::Timestamp(s) | CellValue::Json(s) => {
            format!("'{}'", s.replace('\'', "''"))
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
                _ => format!("0x{hex}"),
            }
        }
    }
}
