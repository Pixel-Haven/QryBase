use serde::{Deserialize, Serialize};

/// Canonical column data category for typed columnar storage and grid formatting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColumnType {
    Int64,
    Float64,
    Decimal,
    Text,
    Bool,
    Timestamp,
    Json,
    Binary,
}

/// Result column header metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnMeta {
    pub name: String,
    pub type_name: String,
    pub col_type: ColumnType,
    pub is_primary_key: bool,
    pub foreign_key_table: Option<String>,
}

/// Typed cell value used at API/diff boundaries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum CellValue {
    Null,
    Int64(i64),
    Float64(f64),
    Decimal(String),
    Text(String),
    Bool(bool),
    Timestamp(String),
    Json(String),
    Binary(Vec<u8>),
}

impl CellValue {
    /// Format a cell for compact tabular grid display (`NULL` rendered as muted placeholder by UI).
    #[must_use]
    pub fn display_text(&self) -> String {
        match self {
            Self::Null => "NULL".to_owned(),
            Self::Int64(v) => v.to_string(),
            Self::Float64(v) => v.to_string(),
            Self::Decimal(s) | Self::Text(s) | Self::Timestamp(s) | Self::Json(s) => s.clone(),
            Self::Bool(b) => if *b { "true" } else { "false" }.to_owned(),
            Self::Binary(bytes) => format!("\\x{} ({} B)", hex_preview(bytes, 16), bytes.len()),
        }
    }

    #[must_use]
    pub const fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }
}

fn hex_preview(bytes: &[u8], max_bytes: usize) -> String {
    let take = bytes.len().min(max_bytes);
    let mut out = String::with_capacity(take * 2);
    for &b in &bytes[..take] {
        use core::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    if bytes.len() > max_bytes {
        out.push_str("...");
    }
    out
}

/// Typed columnar lane avoiding per-cell heap boxing (`ARCHITECTURE.md` §4.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TypedColumnLane {
    Int64 {
        values: Vec<i64>,
        nulls: Vec<bool>,
    },
    Float64 {
        values: Vec<f64>,
        nulls: Vec<bool>,
    },
    Bool {
        values: Vec<bool>,
        nulls: Vec<bool>,
    },
    Text {
        values: Vec<String>,
        nulls: Vec<bool>,
    },
    Binary {
        values: Vec<Vec<u8>>,
        nulls: Vec<bool>,
    },
}

impl TypedColumnLane {
    #[must_use]
    pub fn empty(col_type: ColumnType) -> Self {
        match col_type {
            ColumnType::Int64 => Self::Int64 {
                values: Vec::new(),
                nulls: Vec::new(),
            },
            ColumnType::Float64 => Self::Float64 {
                values: Vec::new(),
                nulls: Vec::new(),
            },
            ColumnType::Bool => Self::Bool {
                values: Vec::new(),
                nulls: Vec::new(),
            },
            ColumnType::Binary => Self::Binary {
                values: Vec::new(),
                nulls: Vec::new(),
            },
            ColumnType::Decimal | ColumnType::Text | ColumnType::Timestamp | ColumnType::Json => {
                Self::Text {
                    values: Vec::new(),
                    nulls: Vec::new(),
                }
            }
        }
    }

    /// Push a [`CellValue`] into this typed column lane.
    pub fn push(&mut self, cell: CellValue) {
        match (self, cell) {
            (Self::Int64 { values, nulls }, CellValue::Int64(v)) => {
                values.push(v);
                nulls.push(false);
            }
            (Self::Int64 { values, nulls }, CellValue::Null) => {
                values.push(0);
                nulls.push(true);
            }
            (Self::Float64 { values, nulls }, CellValue::Float64(v)) => {
                values.push(v);
                nulls.push(false);
            }
            (Self::Float64 { values, nulls }, CellValue::Null) => {
                values.push(0.0);
                nulls.push(true);
            }
            (Self::Bool { values, nulls }, CellValue::Bool(v)) => {
                values.push(v);
                nulls.push(false);
            }
            (Self::Bool { values, nulls }, CellValue::Null) => {
                values.push(false);
                nulls.push(true);
            }
            (Self::Binary { values, nulls }, CellValue::Binary(v)) => {
                values.push(v);
                nulls.push(false);
            }
            (Self::Binary { values, nulls }, CellValue::Null) => {
                values.push(Vec::new());
                nulls.push(true);
            }
            (Self::Text { values, nulls }, CellValue::Null) => {
                values.push(String::new());
                nulls.push(true);
            }
            (Self::Text { values, nulls }, other) => {
                values.push(other.display_text());
                nulls.push(false);
            }
            (lane, other) => {
                // Graceful fallback if driver emits mixed-type SQLite value into a typed column.
                match lane {
                    Self::Int64 { values, nulls } => {
                        values.push(other.display_text().parse::<i64>().unwrap_or(0));
                        nulls.push(other.is_null());
                    }
                    Self::Float64 { values, nulls } => {
                        values.push(other.display_text().parse::<f64>().unwrap_or(0.0));
                        nulls.push(other.is_null());
                    }
                    Self::Bool { values, nulls } => {
                        let truthy = match &other {
                            CellValue::Bool(v) => *v,
                            CellValue::Int64(v) => *v != 0,
                            CellValue::Float64(v) => *v != 0.0 && !v.is_nan(),
                            CellValue::Text(s) | CellValue::Decimal(s) => matches!(
                                s.trim().to_ascii_lowercase().as_str(),
                                "true" | "t" | "1" | "yes"
                            ),
                            _ => false,
                        };
                        values.push(truthy);
                        nulls.push(other.is_null());
                    }
                    Self::Binary { values, nulls } => {
                        values.push(other.display_text().into_bytes());
                        nulls.push(other.is_null());
                    }
                    Self::Text { values, nulls } => {
                        values.push(other.display_text());
                        nulls.push(other.is_null());
                    }
                }
            }
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        match self {
            Self::Int64 { nulls, .. }
            | Self::Float64 { nulls, .. }
            | Self::Bool { nulls, .. }
            | Self::Text { nulls, .. }
            | Self::Binary { nulls, .. } => nulls.len(),
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[must_use]
    pub fn get(&self, row: usize, col_type: ColumnType) -> Option<CellValue> {
        match self {
            Self::Int64 { values, nulls } => {
                if *nulls.get(row)? {
                    Some(CellValue::Null)
                } else {
                    Some(CellValue::Int64(*values.get(row)?))
                }
            }
            Self::Float64 { values, nulls } => {
                if *nulls.get(row)? {
                    Some(CellValue::Null)
                } else {
                    Some(CellValue::Float64(*values.get(row)?))
                }
            }
            Self::Bool { values, nulls } => {
                if *nulls.get(row)? {
                    Some(CellValue::Null)
                } else {
                    Some(CellValue::Bool(*values.get(row)?))
                }
            }
            Self::Binary { values, nulls } => {
                if *nulls.get(row)? {
                    Some(CellValue::Null)
                } else {
                    Some(CellValue::Binary(values.get(row)?.clone()))
                }
            }
            Self::Text { values, nulls } => {
                if *nulls.get(row)? {
                    Some(CellValue::Null)
                } else {
                    let s = values.get(row)?.clone();
                    Some(match col_type {
                        ColumnType::Decimal => CellValue::Decimal(s),
                        ColumnType::Timestamp => CellValue::Timestamp(s),
                        ColumnType::Json => CellValue::Json(s),
                        _ => CellValue::Text(s),
                    })
                }
            }
        }
    }

    /// Approximate heap byte usage for `ByteLimitSink` accounting.
    #[must_use]
    pub fn approx_bytes(&self) -> usize {
        match self {
            Self::Int64 { values, nulls } => values.len() * 8 + nulls.len(),
            Self::Float64 { values, nulls } => values.len() * 8 + nulls.len(),
            Self::Bool { values, nulls } => values.len() + nulls.len(),
            Self::Text { values, nulls } => {
                values.iter().map(String::len).sum::<usize>() + nulls.len()
            }
            Self::Binary { values, nulls } => {
                values.iter().map(Vec::len).sum::<usize>() + nulls.len()
            }
        }
    }
}

/// Columnar result set produced by any Tier-1 or Tier-2 driver.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColumnarResultSet {
    pub columns: Vec<ColumnMeta>,
    pub lanes: Vec<TypedColumnLane>,
    pub row_count: usize,
    pub affected_rows: Option<u64>,
    pub execution_time_ms: u64,
    pub truncated: bool,
    pub spilled_to_disk: bool,
}

impl ColumnarResultSet {
    #[must_use]
    pub fn new(columns: Vec<ColumnMeta>) -> Self {
        let lanes = columns
            .iter()
            .map(|c| TypedColumnLane::empty(c.col_type))
            .collect();
        Self {
            columns,
            lanes,
            row_count: 0,
            affected_rows: None,
            execution_time_ms: 0,
            truncated: false,
            spilled_to_disk: false,
        }
    }

    pub fn push_row(&mut self, row: Vec<CellValue>) {
        for (idx, lane) in self.lanes.iter_mut().enumerate() {
            let val = row.get(idx).cloned().unwrap_or(CellValue::Null);
            lane.push(val);
        }
        self.row_count += 1;
    }

    #[must_use]
    pub fn cell(&self, row: usize, col: usize) -> Option<CellValue> {
        let meta = self.columns.get(col)?;
        self.lanes.get(col)?.get(row, meta.col_type)
    }

    #[must_use]
    pub fn approx_bytes(&self) -> usize {
        self.lanes.iter().map(TypedColumnLane::approx_bytes).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bool_lane_coerces_sqlite_integer_and_text_booleans() {
        let mut lane = TypedColumnLane::empty(ColumnType::Bool);
        lane.push(CellValue::Int64(1));
        lane.push(CellValue::Int64(0));
        lane.push(CellValue::Text("true".to_owned()));
        lane.push(CellValue::Text("false".to_owned()));
        lane.push(CellValue::Null);

        assert_eq!(lane.get(0, ColumnType::Bool), Some(CellValue::Bool(true)));
        assert_eq!(lane.get(1, ColumnType::Bool), Some(CellValue::Bool(false)));
        assert_eq!(lane.get(2, ColumnType::Bool), Some(CellValue::Bool(true)));
        assert_eq!(lane.get(3, ColumnType::Bool), Some(CellValue::Bool(false)));
        assert_eq!(lane.get(4, ColumnType::Bool), Some(CellValue::Null));
    }
}
