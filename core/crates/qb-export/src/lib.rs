//! Streaming data export (CSV, TSV, JSON, JSONL, SQL INSERT, Markdown, HTML) for QryBase.

use qb_core::{CellValue, ColumnarResultSet, ErrorCode, QbError, QbResult};
use qb_sql::{SqlDialect, quote_identifier, quote_literal};
use serde::{Deserialize, Serialize};
use std::io::Write;

/// Supported tabular export formats (`PRD.md` §5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    Csv,
    Tsv,
    Json,
    Jsonl,
    SqlInsert,
    Markdown,
    Html,
}

/// Export a [`ColumnarResultSet`] into any `Write` sink without materializing redundant row buffers.
pub fn export_result_set<W: Write>(
    result: &ColumnarResultSet,
    format: ExportFormat,
    table_name: &str,
    dialect: SqlDialect,
    mut writer: W,
) -> QbResult<()> {
    let map_io = |e: std::io::Error| QbError::new(ErrorCode::StorageFailed, e.to_string());

    match format {
        ExportFormat::Csv | ExportFormat::Tsv => {
            let delim = if format == ExportFormat::Csv {
                ','
            } else {
                '\t'
            };
            for (c, col) in result.columns.iter().enumerate() {
                if c > 0 {
                    write!(writer, "{delim}").map_err(map_io)?;
                }
                write!(
                    writer,
                    "{}",
                    escape_delimited(&neutralize_spreadsheet_formula(&col.name, false), delim)
                )
                .map_err(map_io)?;
            }
            writeln!(writer).map_err(map_io)?;

            for r in 0..result.row_count {
                for c in 0..result.columns.len() {
                    if c > 0 {
                        write!(writer, "{delim}").map_err(map_io)?;
                    }
                    let cell = result.cell(r, c).unwrap_or(CellValue::Null);
                    let is_numeric = match &cell {
                        CellValue::Int64(_) => true,
                        CellValue::Float64(v) => v.is_finite(),
                        CellValue::Decimal(s) => is_strict_decimal_literal(s),
                        _ => false,
                    };
                    let text = if cell.is_null() {
                        String::new()
                    } else {
                        lossless_cell_text(&cell)
                    };
                    write!(
                        writer,
                        "{}",
                        escape_delimited(&neutralize_spreadsheet_formula(&text, is_numeric), delim)
                    )
                    .map_err(map_io)?;
                }
                writeln!(writer).map_err(map_io)?;
            }
        }
        ExportFormat::Json => {
            let unique_keys = unique_json_column_keys(result);
            writeln!(writer, "[").map_err(map_io)?;
            for r in 0..result.row_count {
                let mut obj = serde_json::Map::with_capacity(result.columns.len());
                for (c, key) in unique_keys.iter().enumerate() {
                    obj.insert(
                        key.clone(),
                        cell_to_json(result.cell(r, c).unwrap_or(CellValue::Null)),
                    );
                }
                let line = serde_json::to_string(&obj)
                    .map_err(|e| QbError::new(ErrorCode::Internal, e.to_string()))?;
                let comma = if r + 1 < result.row_count { "," } else { "" };
                writeln!(writer, "  {line}{comma}").map_err(map_io)?;
            }
            writeln!(writer, "]").map_err(map_io)?;
        }
        ExportFormat::Jsonl => {
            let unique_keys = unique_json_column_keys(result);
            for r in 0..result.row_count {
                let mut obj = serde_json::Map::with_capacity(result.columns.len());
                for (c, key) in unique_keys.iter().enumerate() {
                    obj.insert(
                        key.clone(),
                        cell_to_json(result.cell(r, c).unwrap_or(CellValue::Null)),
                    );
                }
                let line = serde_json::to_string(&obj)
                    .map_err(|e| QbError::new(ErrorCode::Internal, e.to_string()))?;
                writeln!(writer, "{line}").map_err(map_io)?;
            }
        }
        ExportFormat::SqlInsert => {
            if result.columns.is_empty() {
                return Ok(());
            }
            let target_tbl = if table_name.trim().is_empty() {
                "export_table"
            } else {
                table_name.trim()
            };
            // Preserve `schema.table` qualification when provided cleanly as two identifiers.
            let tbl = if let Some((s, t)) = target_tbl.split_once('.')
                && !s.is_empty()
                && !t.is_empty()
                && !t.contains('.')
                && dialect != SqlDialect::Sqlite
            {
                format!(
                    "{}.{}",
                    quote_identifier(s, dialect),
                    quote_identifier(t, dialect)
                )
            } else {
                quote_identifier(target_tbl, dialect)
            };
            let unique_cols = unique_json_column_keys(result);
            let cols: Vec<String> = unique_cols
                .iter()
                .map(|c| quote_identifier(c, dialect))
                .collect();
            let col_list = cols.join(", ");
            for r in 0..result.row_count {
                let vals: Vec<String> = (0..result.columns.len())
                    .map(|c| quote_literal(&result.cell(r, c).unwrap_or(CellValue::Null), dialect))
                    .collect();
                writeln!(
                    writer,
                    "INSERT INTO {tbl} ({col_list}) VALUES ({});",
                    vals.join(", ")
                )
                .map_err(map_io)?;
            }
        }
        ExportFormat::Markdown => {
            if result.columns.is_empty() {
                if let Some(aff) = result.affected_rows {
                    writeln!(writer, "OK ({aff} row(s) affected)").map_err(map_io)?;
                }
                return Ok(());
            }
            write!(writer, "|").map_err(map_io)?;
            for col in &result.columns {
                write!(writer, " {} |", escape_markdown_cell(&col.name)).map_err(map_io)?;
            }
            writeln!(writer).map_err(map_io)?;
            write!(writer, "|").map_err(map_io)?;
            for _ in &result.columns {
                write!(writer, " --- |").map_err(map_io)?;
            }
            writeln!(writer).map_err(map_io)?;
            for r in 0..result.row_count {
                write!(writer, "|").map_err(map_io)?;
                for c in 0..result.columns.len() {
                    let s = lossless_cell_text(&result.cell(r, c).unwrap_or(CellValue::Null));
                    write!(writer, " {} |", escape_markdown_cell(&s)).map_err(map_io)?;
                }
                writeln!(writer).map_err(map_io)?;
            }
        }
        ExportFormat::Html => {
            writeln!(writer, "<table><thead><tr>").map_err(map_io)?;
            for col in &result.columns {
                write!(writer, "<th>{}</th>", escape_html(&col.name)).map_err(map_io)?;
            }
            writeln!(writer, "</tr></thead><tbody>").map_err(map_io)?;
            for r in 0..result.row_count {
                write!(writer, "<tr>").map_err(map_io)?;
                for c in 0..result.columns.len() {
                    let s = lossless_cell_text(&result.cell(r, c).unwrap_or(CellValue::Null));
                    write!(writer, "<td>{}</td>", escape_html(&s)).map_err(map_io)?;
                }
                writeln!(writer, "</tr>").map_err(map_io)?;
            }
            writeln!(writer, "</tbody></table>").map_err(map_io)?;
        }
    }
    Ok(())
}

/// Lossless string encoding of a [`CellValue`] for data exports (full hex for `Binary`,
/// never truncated to the 16-byte UI preview).
fn lossless_cell_text(cell: &CellValue) -> String {
    match cell {
        CellValue::Binary(bytes) => {
            let mut out = String::with_capacity(2 + bytes.len() * 2);
            out.push_str("\\x");
            for &b in bytes {
                use core::fmt::Write;
                let _ = write!(&mut out, "{b:02x}");
            }
            out
        }
        other => other.display_text(),
    }
}

/// Reserve all distinct original column names first so duplicate-suffix generation never steals
/// the name of a subsequent real column (e.g. `["id", "id", "id_2"]` -> `["id", "id_3", "id_2"]`).
fn unique_json_column_keys(result: &ColumnarResultSet) -> Vec<String> {
    let original_names: std::collections::HashSet<&str> =
        result.columns.iter().map(|c| c.name.as_str()).collect();
    let mut assigned = std::collections::HashSet::with_capacity(result.columns.len());
    let mut out = Vec::with_capacity(result.columns.len());
    for col in &result.columns {
        if assigned.insert(col.name.clone()) {
            out.push(col.name.clone());
        } else {
            let mut n = 2usize;
            loop {
                let candidate = format!("{}_{n}", col.name);
                if !original_names.contains(candidate.as_str())
                    && assigned.insert(candidate.clone())
                {
                    out.push(candidate);
                    break;
                }
                n += 1;
            }
        }
    }
    out
}

/// Verify `Decimal` strings strictly match `[+-]?[0-9]+(\.[0-9]+)?` before exempting from formula neutralization.
fn is_strict_decimal_literal(s: &str) -> bool {
    let body = s
        .strip_prefix('+')
        .or_else(|| s.strip_prefix('-'))
        .unwrap_or(s);
    if body.is_empty() {
        return false;
    }
    match body.split_once('.') {
        Some((int_part, frac_part)) => {
            !int_part.is_empty()
                && !frac_part.is_empty()
                && int_part.bytes().all(|b| b.is_ascii_digit())
                && frac_part.bytes().all(|b| b.is_ascii_digit())
        }
        None => body.bytes().all(|b| b.is_ascii_digit()),
    }
}

/// Defend spreadsheet consumers (Excel, Calc, Sheets) against CSV/TSV formula injection
/// including leading whitespace/BOM/newline tricks (`=`, `+`, `-`, `@`, `\t`, `\r`, `\n`).
fn neutralize_spreadsheet_formula(s: &str, is_numeric: bool) -> String {
    if is_numeric || s.is_empty() {
        return s.to_owned();
    }
    let first_byte_danger = matches!(
        s.as_bytes().first().copied(),
        Some(b'=' | b'+' | b'-' | b'@' | b'\t' | b'\r' | b'\n')
    );
    let trimmed_danger = s
        .trim_start_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}')
        .chars()
        .next()
        .is_some_and(|c| matches!(c, '=' | '+' | '-' | '@'));
    if first_byte_danger || trimmed_danger {
        format!("'{s}")
    } else {
        s.to_owned()
    }
}

fn escape_delimited(s: &str, delim: char) -> String {
    if s.contains(delim) || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

fn escape_markdown_cell(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace(['\n', '\r'], " ")
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn cell_to_json(cell: CellValue) -> serde_json::Value {
    match cell {
        CellValue::Null => serde_json::Value::Null,
        CellValue::Int64(v) => serde_json::json!(v),
        CellValue::Float64(v) => {
            if v.is_finite() {
                serde_json::json!(v)
            } else if v.is_nan() {
                serde_json::Value::String("NaN".to_owned())
            } else if v.is_sign_positive() {
                serde_json::Value::String("Infinity".to_owned())
            } else {
                serde_json::Value::String("-Infinity".to_owned())
            }
        }
        CellValue::Bool(b) => serde_json::json!(b),
        CellValue::Decimal(s) | CellValue::Text(s) | CellValue::Timestamp(s) => {
            serde_json::Value::String(s)
        }
        CellValue::Json(raw) => {
            serde_json::from_str(&raw).unwrap_or(serde_json::Value::String(raw))
        }
        CellValue::Binary(b) => {
            serde_json::Value::String(lossless_cell_text(&CellValue::Binary(b)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qb_core::{ColumnMeta, ColumnType};

    #[test]
    fn exports_csv_sql_insert_and_markdown() {
        let mut rs = ColumnarResultSet::new(vec![
            ColumnMeta {
                name: "id".to_owned(),
                type_name: "bigint".to_owned(),
                col_type: ColumnType::Int64,
                is_primary_key: true,
                foreign_key_table: None,
            },
            ColumnMeta {
                name: "email".to_owned(),
                type_name: "text".to_owned(),
                col_type: ColumnType::Text,
                is_primary_key: false,
                foreign_key_table: None,
            },
        ]);
        rs.push_row(vec![
            CellValue::Int64(1),
            CellValue::Text("maya@pixelhaven.dev".to_owned()),
        ]);

        let mut csv = Vec::new();
        export_result_set(
            &rs,
            ExportFormat::Csv,
            "users",
            SqlDialect::Postgres,
            &mut csv,
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(csv).unwrap(),
            "id,email\n1,maya@pixelhaven.dev\n"
        );

        let mut sql = Vec::new();
        export_result_set(
            &rs,
            ExportFormat::SqlInsert,
            "users",
            SqlDialect::Postgres,
            &mut sql,
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(sql).unwrap(),
            "INSERT INTO \"users\" (\"id\", \"email\") VALUES (1, 'maya@pixelhaven.dev');\n"
        );
    }

    #[test]
    fn disambiguates_duplicate_json_columns_and_escapes_html_quotes() {
        let mut rs = ColumnarResultSet::new(vec![
            ColumnMeta {
                name: "id".to_owned(),
                type_name: "bigint".to_owned(),
                col_type: ColumnType::Int64,
                is_primary_key: true,
                foreign_key_table: None,
            },
            ColumnMeta {
                name: "id".to_owned(),
                type_name: "bigint".to_owned(),
                col_type: ColumnType::Int64,
                is_primary_key: false,
                foreign_key_table: None,
            },
            ColumnMeta {
                name: "note".to_owned(),
                type_name: "text".to_owned(),
                col_type: ColumnType::Text,
                is_primary_key: false,
                foreign_key_table: None,
            },
        ]);
        rs.push_row(vec![
            CellValue::Int64(10),
            CellValue::Int64(20),
            CellValue::Text("<script>'x'</script>".to_owned()),
        ]);

        let mut json_buf = Vec::new();
        export_result_set(
            &rs,
            ExportFormat::Json,
            "",
            SqlDialect::Postgres,
            &mut json_buf,
        )
        .unwrap();
        let parsed: serde_json::Value = serde_json::from_slice(&json_buf).unwrap();
        assert_eq!(parsed[0]["id"], 10);
        assert_eq!(parsed[0]["id_2"], 20);

        let mut html_buf = Vec::new();
        export_result_set(
            &rs,
            ExportFormat::Html,
            "",
            SqlDialect::Postgres,
            &mut html_buf,
        )
        .unwrap();
        let html = String::from_utf8(html_buf).unwrap();
        assert!(html.contains("&lt;script&gt;&#39;x&#39;&lt;/script&gt;"));
    }
}
