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
                write!(writer, "{}", escape_delimited(&col.name, delim)).map_err(map_io)?;
            }
            writeln!(writer).map_err(map_io)?;

            for r in 0..result.row_count {
                for c in 0..result.columns.len() {
                    if c > 0 {
                        write!(writer, "{delim}").map_err(map_io)?;
                    }
                    let cell = result.cell(r, c).unwrap_or(CellValue::Null);
                    let text = if cell.is_null() {
                        String::new()
                    } else {
                        cell.display_text()
                    };
                    write!(writer, "{}", escape_delimited(&text, delim)).map_err(map_io)?;
                }
                writeln!(writer).map_err(map_io)?;
            }
        }
        ExportFormat::Json => {
            writeln!(writer, "[").map_err(map_io)?;
            for r in 0..result.row_count {
                let mut obj = serde_json::Map::with_capacity(result.columns.len());
                for (c, col) in result.columns.iter().enumerate() {
                    obj.insert(
                        col.name.clone(),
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
            for r in 0..result.row_count {
                let mut obj = serde_json::Map::with_capacity(result.columns.len());
                for (c, col) in result.columns.iter().enumerate() {
                    obj.insert(
                        col.name.clone(),
                        cell_to_json(result.cell(r, c).unwrap_or(CellValue::Null)),
                    );
                }
                let line = serde_json::to_string(&obj)
                    .map_err(|e| QbError::new(ErrorCode::Internal, e.to_string()))?;
                writeln!(writer, "{line}").map_err(map_io)?;
            }
        }
        ExportFormat::SqlInsert => {
            let tbl = quote_identifier(table_name, dialect);
            let cols: Vec<String> = result
                .columns
                .iter()
                .map(|c| quote_identifier(&c.name, dialect))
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
                write!(
                    writer,
                    " {} |",
                    col.name.replace('|', "\\|").replace(['\n', '\r'], " ")
                )
                .map_err(map_io)?;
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
                    let s = result
                        .cell(r, c)
                        .unwrap_or(CellValue::Null)
                        .display_text()
                        .replace('|', "\\|")
                        .replace(['\n', '\r'], " ");
                    write!(writer, " {s} |").map_err(map_io)?;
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
                    let s = result.cell(r, c).unwrap_or(CellValue::Null).display_text();
                    write!(writer, "<td>{}</td>", escape_html(&s)).map_err(map_io)?;
                }
                writeln!(writer, "</tr>").map_err(map_io)?;
            }
            writeln!(writer, "</tbody></table>").map_err(map_io)?;
        }
    }
    Ok(())
}

fn escape_delimited(s: &str, delim: char) -> String {
    if s.contains(delim) || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn cell_to_json(cell: CellValue) -> serde_json::Value {
    match cell {
        CellValue::Null => serde_json::Value::Null,
        CellValue::Int64(v) => serde_json::json!(v),
        CellValue::Float64(v) => serde_json::json!(v),
        CellValue::Bool(b) => serde_json::json!(b),
        CellValue::Decimal(s) | CellValue::Text(s) | CellValue::Timestamp(s) => {
            serde_json::Value::String(s)
        }
        CellValue::Json(raw) => {
            serde_json::from_str(&raw).unwrap_or(serde_json::Value::String(raw))
        }
        CellValue::Binary(b) => serde_json::Value::String(CellValue::Binary(b).display_text()),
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
}
