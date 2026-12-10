//! Built-in clean-room SQLite Tier-1 driver (`rusqlite` bundled, WAL-safe).

use qb_core::{
    CellValue, ColumnInfo, ColumnMeta, ColumnType, ColumnarResultSet, DataModel, DatabaseInfo,
    DriverCapabilities, ErrorCode, ForeignKeyInfo, IndexInfo, QbError, QbResult, SchemaInfo,
    TableInfo, TableStats, ViewInfo,
};
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use std::path::Path;
use std::time::Instant;

/// Active SQLite database session.
pub struct SqliteDriver {
    conn: Connection,
    db_name: String,
}

impl std::fmt::Debug for SqliteDriver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SqliteDriver")
            .field("db_name", &self.db_name)
            .finish()
    }
}

impl SqliteDriver {
    /// Open a SQLite database file cleanly (enforcing foreign keys & busy timeout).
    pub fn open_file(path: &Path) -> QbResult<Self> {
        let conn = Connection::open(path)
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, format!("open sqlite: {e}")))?;
        let _ = conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;");
        let db_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("main")
            .to_owned();
        Ok(Self { conn, db_name })
    }

    /// Open an in-memory SQLite database.
    pub fn open_in_memory() -> QbResult<Self> {
        let conn = Connection::open_in_memory().map_err(|e| {
            QbError::new(
                ErrorCode::TransportFailed,
                format!("open memory sqlite: {e}"),
            )
        })?;
        let _ = conn.execute_batch("PRAGMA foreign_keys = ON;");
        Ok(Self {
            conn,
            db_name: "main".to_owned(),
        })
    }

    #[must_use]
    pub const fn capabilities() -> DriverCapabilities {
        DriverCapabilities {
            data_model: DataModel::Sql,
            supports_schemas: false,
            supports_transactions: true,
            supports_ddl_preview: true,
            supports_explain: true,
            supports_cancel: true,
        }
    }

    pub fn list_databases(&self) -> QbResult<Vec<DatabaseInfo>> {
        Ok(vec![DatabaseInfo {
            name: self.db_name.clone(),
            size_bytes: None,
            is_default: true,
        }])
    }

    /// Introspect tables, inline columns, primary keys, indexes, foreign keys, and views.
    pub fn introspect_schema(&self) -> QbResult<SchemaInfo> {
        let mut tables = Vec::new();
        let mut views = Vec::new();

        let mut stmt = self
            .conn
            .prepare(
                "SELECT name, type, sql FROM sqlite_master
                 WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%'
                 ORDER BY name ASC",
            )
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;

        let objs: Vec<(String, String, Option<String>)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;

        for (name, obj_type, sql_def) in objs {
            if obj_type == "view" {
                views.push(ViewInfo {
                    schema: "main".to_owned(),
                    name,
                    definition: sql_def,
                });
                continue;
            }

            let columns = self.introspect_columns(&name)?;
            let indexes = self.introspect_indexes(&name)?;
            let foreign_keys = self.introspect_foreign_keys(&name)?;
            let escaped = name.replace('"', "\"\"");
            let est_rows: Option<u64> = self
                .conn
                .query_row(&format!("SELECT COUNT(*) FROM \"{escaped}\""), [], |r| {
                    r.get::<_, i64>(0)
                })
                .ok()
                .and_then(|v| u64::try_from(v).ok());

            tables.push(TableInfo {
                schema: "main".to_owned(),
                name,
                estimated_rows: est_rows,
                columns,
                indexes,
                foreign_keys,
                stats: Some(TableStats {
                    data_size_bytes: est_rows.unwrap_or(0) * 128,
                    index_size_bytes: 0,
                    total_size_bytes: est_rows.unwrap_or(0) * 128,
                    comment: None,
                }),
            });
        }

        Ok(SchemaInfo {
            name: "main".to_owned(),
            tables,
            views,
            functions: Vec::new(),
        })
    }

    fn introspect_columns(&self, table: &str) -> QbResult<Vec<ColumnInfo>> {
        let escaped = table.replace('"', "\"\"");
        let mut stmt = self
            .conn
            .prepare(&format!("PRAGMA table_info(\"{escaped}\")"))
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
        let rows = stmt
            .query_map([], |r| {
                let name: String = r.get(1)?;
                let data_type: String = r.get(2)?;
                let not_null: i32 = r.get(3)?;
                let dflt: Option<String> = r.get(4)?;
                let pk: i32 = r.get(5)?;
                Ok(ColumnInfo {
                    name,
                    data_type: if data_type.is_empty() {
                        "TEXT".to_owned()
                    } else {
                        data_type
                    },
                    nullable: not_null == 0,
                    default_expr: dflt,
                    is_primary_key: pk > 0,
                    extra: None,
                    comment: None,
                })
            })
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;

        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?);
        }
        Ok(out)
    }

    fn introspect_indexes(&self, table: &str) -> QbResult<Vec<IndexInfo>> {
        let escaped = table.replace('"', "\"\"");
        let mut stmt = self
            .conn
            .prepare(&format!("PRAGMA index_list(\"{escaped}\")"))
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
        let idx_rows: Vec<(String, bool, String)> = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(1)?,
                    r.get::<_, i32>(2)? != 0,
                    r.get::<_, String>(3)?,
                ))
            })
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;

        let mut out = Vec::new();
        for (idx_name, is_unique, origin) in idx_rows {
            let esc_idx = idx_name.replace('"', "\"\"");
            let mut col_stmt = self
                .conn
                .prepare(&format!("PRAGMA index_info(\"{esc_idx}\")"))
                .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
            let cols: Vec<String> = col_stmt
                .query_map([], |r| r.get::<_, Option<String>>(2))
                .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?
                .filter_map(|r| r.ok().flatten())
                .collect();
            out.push(IndexInfo {
                name: idx_name,
                columns: cols,
                is_unique,
                is_primary: origin == "pk",
                index_type: "BTREE".to_owned(),
            });
        }
        Ok(out)
    }

    fn introspect_foreign_keys(&self, table: &str) -> QbResult<Vec<ForeignKeyInfo>> {
        let escaped = table.replace('"', "\"\"");
        let mut stmt = self
            .conn
            .prepare(&format!("PRAGMA foreign_key_list(\"{escaped}\")"))
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
        let rows = stmt
            .query_map([], |r| {
                let id: i64 = r.get(0)?;
                let ref_table: String = r.get(2)?;
                let column: String = r.get(3)?;
                let ref_column: String = r.get::<_, Option<String>>(4)?.unwrap_or_default();
                let on_update: Option<String> = r.get(5)?;
                let on_delete: Option<String> = r.get(6)?;
                Ok(ForeignKeyInfo {
                    name: format!("fk_{table}_{id}"),
                    column,
                    ref_schema: "main".to_owned(),
                    ref_table,
                    ref_column,
                    on_delete,
                    on_update,
                })
            })
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;

        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?);
        }
        Ok(out)
    }

    /// Execute a SQL query and stream rows into typed columnar lanes.
    pub fn execute_query(&self, sql: &str, max_rows: Option<usize>) -> QbResult<ColumnarResultSet> {
        let start = Instant::now();
        let mut stmt = self
            .conn
            .prepare(sql)
            .map_err(|e| QbError::new(ErrorCode::InvalidArgument, e.to_string()))?;

        let col_count = stmt.column_count();
        if col_count == 0 {
            let affected = stmt
                .execute([])
                .map_err(|e| QbError::new(ErrorCode::InvalidArgument, e.to_string()))?;
            let mut rs = ColumnarResultSet::new(Vec::new());
            rs.affected_rows = Some(affected as u64);
            rs.execution_time_ms = start.elapsed().as_millis() as u64;
            return Ok(rs);
        }

        let columns: Vec<ColumnMeta> = (0..col_count)
            .map(|i| {
                let name = stmt.column_name(i).unwrap_or("col").to_owned();
                let decl = stmt
                    .columns()
                    .get(i)
                    .and_then(|c| c.decl_type())
                    .unwrap_or("TEXT")
                    .to_owned();
                let col_type = map_sqlite_type(&decl);
                ColumnMeta {
                    name,
                    type_name: decl,
                    col_type,
                    is_primary_key: false,
                    foreign_key_table: None,
                }
            })
            .collect();

        let mut rs = ColumnarResultSet::new(columns);
        let mut rows = stmt
            .query([])
            .map_err(|e| QbError::new(ErrorCode::InvalidArgument, e.to_string()))?;

        while let Some(row) = rows
            .next()
            .map_err(|e| QbError::new(ErrorCode::Internal, e.to_string()))?
        {
            if let Some(limit) = max_rows
                && rs.row_count >= limit
            {
                rs.truncated = true;
                break;
            }
            let mut vals = Vec::with_capacity(col_count);
            for i in 0..col_count {
                let cell = match row
                    .get_ref(i)
                    .map_err(|e| QbError::new(ErrorCode::Internal, e.to_string()))?
                {
                    ValueRef::Null => CellValue::Null,
                    ValueRef::Integer(v) => CellValue::Int64(v),
                    ValueRef::Real(v) => CellValue::Float64(v),
                    ValueRef::Text(bytes) => {
                        CellValue::Text(String::from_utf8_lossy(bytes).into_owned())
                    }
                    ValueRef::Blob(bytes) => CellValue::Binary(bytes.to_vec()),
                };
                vals.push(cell);
            }
            rs.push_row(vals);
        }

        rs.execution_time_ms = start.elapsed().as_millis() as u64;
        Ok(rs)
    }

    /// Execute staged commit statements inside a single atomic SQLite transaction.
    pub fn execute_transaction(&mut self, statements: &[String]) -> QbResult<u64> {
        let tx = self
            .conn
            .transaction()
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
        let mut total_affected = 0u64;
        for sql in statements {
            let n = tx.execute(sql, []).map_err(|e| {
                QbError::new(ErrorCode::InvalidArgument, format!("{e} (SQL: {sql})"))
            })?;
            total_affected += n as u64;
        }
        tx.commit()
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
        Ok(total_affected)
    }
}

fn map_sqlite_type(decl: &str) -> ColumnType {
    let up = decl.to_ascii_uppercase();
    if up.contains("INT") {
        ColumnType::Int64
    } else if up.contains("DEC") || up.contains("NUM") {
        ColumnType::Decimal
    } else if up.contains("REAL") || up.contains("FLOA") || up.contains("DOUB") {
        ColumnType::Float64
    } else if up.contains("BOOL") {
        ColumnType::Bool
    } else if up.contains("BLOB") {
        ColumnType::Binary
    } else if up.contains("JSON") {
        ColumnType::Json
    } else if up.contains("DATE") || up.contains("TIME") {
        ColumnType::Timestamp
    } else {
        ColumnType::Text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_driver_introspects_and_commits_atomically() {
        let mut drv = SqliteDriver::open_in_memory().unwrap();
        drv.execute_transaction(&[
            "CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT NOT NULL, role TEXT NOT NULL)"
                .to_owned(),
            "INSERT INTO users (id, email, role) VALUES (1, 'maya@pixelhaven.dev', 'owner')"
                .to_owned(),
            "INSERT INTO users (id, email, role) VALUES (2, 'liam@pixelhaven.dev', 'admin')"
                .to_owned(),
        ])
        .unwrap();

        let schema = drv.introspect_schema().unwrap();
        assert_eq!(schema.tables.len(), 1);
        assert_eq!(schema.tables[0].name, "users");
        assert_eq!(schema.tables[0].columns.len(), 3);
        assert!(schema.tables[0].columns[0].is_primary_key);

        let rs = drv
            .execute_query("SELECT id, email, role FROM users ORDER BY id", None)
            .unwrap();
        assert_eq!(rs.row_count, 2);
        assert_eq!(
            rs.cell(0, 1),
            Some(CellValue::Text("maya@pixelhaven.dev".to_owned()))
        );
    }

    #[test]
    fn introspects_shorthand_foreign_keys_with_null_target_column() {
        let mut drv = SqliteDriver::open_in_memory().unwrap();
        drv.execute_transaction(&[
            "CREATE TABLE parents (id INTEGER PRIMARY KEY)".to_owned(),
            "CREATE TABLE children (id INTEGER PRIMARY KEY, parent_id INTEGER REFERENCES parents)"
                .to_owned(),
        ])
        .unwrap();

        let schema = drv.introspect_schema().unwrap();
        let children = schema
            .tables
            .iter()
            .find(|t| t.name == "children")
            .expect("children table introspected");
        assert_eq!(children.foreign_keys.len(), 1);
        assert_eq!(children.foreign_keys[0].ref_table, "parents");

        // SQLite BOOLEAN columns store integers (1/0) and must decode accurately as true/false.
        drv.execute_transaction(&[
            "CREATE TABLE flags (id INTEGER PRIMARY KEY, active BOOLEAN NOT NULL)".to_owned(),
            "INSERT INTO flags VALUES (1, 1), (2, 0)".to_owned(),
        ])
        .unwrap();
        let rs = drv
            .execute_query("SELECT id, active FROM flags ORDER BY id", None)
            .unwrap();
        assert_eq!(rs.cell(0, 1), Some(CellValue::Bool(true)));
        assert_eq!(rs.cell(1, 1), Some(CellValue::Bool(false)));
    }
}
