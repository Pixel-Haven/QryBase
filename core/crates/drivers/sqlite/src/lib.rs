//! Built-in clean-room SQLite Tier-1 driver (`rusqlite` bundled, WAL-safe).

use qb_core::{
    CellValue, ColumnInfo, ColumnMeta, ColumnType, ColumnarResultSet, DataModel, DatabaseInfo,
    DriverCapabilities, ErrorCode, ForeignKeyInfo, IndexInfo, QbError, QbResult, SchemaInfo,
    TableInfo, TableStats, ViewInfo,
};
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::limits::Limit;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

/// Active SQLite database session.
pub struct SqliteDriver {
    conn: Mutex<Connection>,
    interrupt: Arc<rusqlite::InterruptHandle>,
    db_name: String,
    read_only: bool,
}

impl std::fmt::Debug for SqliteDriver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SqliteDriver")
            .field("db_name", &self.db_name)
            .field("read_only", &self.read_only)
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
        let interrupt = Arc::new(conn.get_interrupt_handle());
        Ok(Self {
            conn: Mutex::new(conn),
            interrupt,
            db_name,
            read_only: false,
        })
    }

    /// Open a SQLite database file strictly read-only (`SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`
    /// + engine-level C authorizer enforced on every query and transaction).
    pub fn open_file_read_only(path: &Path) -> QbResult<Self> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(path, flags).map_err(|e| {
            QbError::new(ErrorCode::TransportFailed, format!("open sqlite ro: {e}"))
        })?;
        let _ = conn.execute_batch("PRAGMA busy_timeout = 5000; PRAGMA query_only = ON;");
        let db_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("main")
            .to_owned();
        let interrupt = Arc::new(conn.get_interrupt_handle());
        Ok(Self {
            conn: Mutex::new(conn),
            interrupt,
            db_name,
            read_only: true,
        })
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
        let interrupt = Arc::new(conn.get_interrupt_handle());
        Ok(Self {
            conn: Mutex::new(conn),
            interrupt,
            db_name: "main".to_owned(),
            read_only: false,
        })
    }

    /// Open an in-memory SQLite database in strict read-only mode (`PRAGMA query_only = ON`
    /// + engine-level C authorizer enforced on every query and transaction).
    pub fn open_in_memory_read_only() -> QbResult<Self> {
        let mut drv = Self::open_in_memory()?;
        if let Ok(conn) = drv.conn.lock() {
            let _ = conn.execute_batch("PRAGMA query_only = ON;");
        }
        drv.read_only = true;
        Ok(drv)
    }

    fn lock_conn(&self) -> QbResult<MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| QbError::new(ErrorCode::Internal, "sqlite connection mutex poisoned"))
    }

    /// Returns true if this handle was opened in strict read-only mode.
    #[must_use]
    pub const fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Return a thread-safe SQLite interrupt handle for query cancellation & timeouts.
    #[must_use]
    pub fn interrupt_handle(&self) -> Arc<rusqlite::InterruptHandle> {
        Arc::clone(&self.interrupt)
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
        let conn = self.lock_conn()?;
        let mut tables = Vec::new();
        let mut views = Vec::new();

        let mut stmt = conn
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

            let columns = Self::introspect_columns(&conn, &name)?;
            let indexes = Self::introspect_indexes(&conn, &name)?;
            let foreign_keys = Self::introspect_foreign_keys(&conn, &name)?;
            let escaped = name.replace('"', "\"\"");
            let est_rows: Option<u64> = conn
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

    fn introspect_columns(conn: &Connection, table: &str) -> QbResult<Vec<ColumnInfo>> {
        let escaped = table.replace('"', "\"\"");
        // Use `table_xinfo` so generated columns (`hidden = 2` virtual, `hidden = 3` stored) are included.
        let mut stmt = conn
            .prepare(&format!("PRAGMA table_xinfo(\"{escaped}\")"))
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
        let rows = stmt
            .query_map([], |r| {
                let name: String = r.get(1)?;
                let data_type: String = r.get(2)?;
                let not_null: i32 = r.get(3)?;
                let dflt: Option<String> = r.get(4)?;
                let pk: i32 = r.get(5)?;
                let hidden: i32 = r.get(6)?;
                Ok((name, data_type, not_null, dflt, pk, hidden))
            })
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;

        let mut out = Vec::new();
        for r in rows {
            let (name, data_type, not_null, dflt, pk, hidden) =
                r.map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
            if hidden == 1 {
                // Internal SQLite hidden virtual-table column.
                continue;
            }
            let extra = match hidden {
                2 => Some("GENERATED VIRTUAL".to_owned()),
                3 => Some("GENERATED STORED".to_owned()),
                _ => None,
            };
            out.push(ColumnInfo {
                name,
                data_type: if data_type.is_empty() {
                    "TEXT".to_owned()
                } else {
                    data_type
                },
                nullable: not_null == 0,
                default_expr: dflt,
                is_primary_key: pk > 0,
                extra,
                comment: None,
            });
        }
        Ok(out)
    }

    fn introspect_indexes(conn: &Connection, table: &str) -> QbResult<Vec<IndexInfo>> {
        let escaped = table.replace('"', "\"\"");
        let mut stmt = conn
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
            let mut col_stmt = conn
                .prepare(&format!("PRAGMA index_info(\"{esc_idx}\")"))
                .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
            let cols: Vec<String> = col_stmt
                .query_map([], |r| {
                    let cname: Option<String> = r.get(2)?;
                    Ok(cname.unwrap_or_else(|| "<expr>".to_owned()))
                })
                .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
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

    fn introspect_foreign_keys(conn: &Connection, table: &str) -> QbResult<Vec<ForeignKeyInfo>> {
        let escaped = table.replace('"', "\"\"");
        let mut stmt = conn
            .prepare(&format!("PRAGMA foreign_key_list(\"{escaped}\")"))
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
        let rows = stmt
            .query_map([], |r| {
                let id: i64 = r.get(0)?;
                let seq: usize = r.get::<_, i64>(1).unwrap_or(0).max(0) as usize;
                let ref_table: String = r.get(2)?;
                let column: String = r.get(3)?;
                let ref_column: Option<String> = r.get(4)?;
                let on_update: Option<String> = r.get(5)?;
                let on_delete: Option<String> = r.get(6)?;
                Ok((id, seq, ref_table, column, ref_column, on_update, on_delete))
            })
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;

        let mut out = Vec::new();
        for r in rows {
            let (id, seq, ref_table, column, ref_col_opt, on_update, on_delete) =
                r.map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
            let ref_column = match ref_col_opt {
                Some(c) if !c.is_empty() => c,
                _ => {
                    // SQLite shorthand `REFERENCES parent_table` targets the parent's PK column(s)
                    // ordered strictly by SQLite's `pk` ordinal (`1, 2, ...`), NOT table column order!
                    let ref_esc = ref_table.replace('"', "\"\"");
                    let mut pk_cols: Vec<(i64, String)> = conn
                        .prepare(&format!("PRAGMA table_xinfo(\"{ref_esc}\")"))
                        .and_then(|mut s| {
                            let mapped = s.query_map([], |r| {
                                let name: String = r.get(1)?;
                                let pk: i64 = r.get(5)?;
                                Ok((pk, name))
                            })?;
                            mapped.collect::<Result<Vec<_>, _>>()
                        })
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|(pk, _)| *pk > 0)
                        .collect();
                    pk_cols.sort_by_key(|(pk, _)| *pk);
                    pk_cols
                        .get(seq)
                        .or_else(|| pk_cols.first())
                        .map(|(_, name)| name.clone())
                        .unwrap_or_default()
                }
            };
            out.push(ForeignKeyInfo {
                name: format!("fk_{table}_{id}"),
                column,
                ref_schema: "main".to_owned(),
                ref_table,
                ref_column,
                on_delete,
                on_update,
            });
        }
        Ok(out)
    }

    /// Execute a SQL query and stream rows into typed columnar lanes.
    pub fn execute_query(&self, sql: &str, max_rows: Option<usize>) -> QbResult<ColumnarResultSet> {
        self.execute_query_bounded(sql, max_rows, None, false)
    }

    /// Execute a SQL query with optional streaming byte budget (`max_bytes` + `SQLITE_LIMIT_LENGTH`)
    /// and optional engine-level SQLite read-only authorizer (blocks `PRAGMA`, `ATTACH`, writes,
    /// and `load_extension` even inside `SELECT * FROM pragma_optimize(...)`).
    pub fn execute_query_bounded(
        &self,
        sql: &str,
        max_rows: Option<usize>,
        max_bytes: Option<usize>,
        read_only_authorizer: bool,
    ) -> QbResult<ColumnarResultSet> {
        struct QueryGuard<'a> {
            conn: MutexGuard<'a, Connection>,
            restore_limit: Option<i32>,
            clear_authorizer: bool,
        }
        impl Drop for QueryGuard<'_> {
            fn drop(&mut self) {
                if self.clear_authorizer {
                    let _ = self
                        .conn
                        .authorizer(None::<fn(AuthContext<'_>) -> Authorization>);
                }
                if let Some(prev) = self.restore_limit {
                    let _ = self.conn.set_limit(Limit::SQLITE_LIMIT_LENGTH, prev);
                }
            }
        }

        let mut conn = self.lock_conn()?;
        let restore_limit = max_bytes.and_then(|cap| {
            let cap_i32 = i32::try_from(cap.clamp(1024, i32::MAX as usize)).unwrap_or(i32::MAX);
            conn.set_limit(Limit::SQLITE_LIMIT_LENGTH, cap_i32).ok()
        });
        let enforce_ro = read_only_authorizer || self.read_only;
        if enforce_ro {
            conn.authorizer(Some(|ctx: AuthContext<'_>| match ctx.action {
                AuthAction::Select | AuthAction::Read { .. } | AuthAction::Recursive => {
                    Authorization::Allow
                }
                AuthAction::Function { function_name }
                    if !function_name.eq_ignore_ascii_case("load_extension") =>
                {
                    Authorization::Allow
                }
                _ => Authorization::Deny,
            }))
            .map_err(|e| QbError::new(ErrorCode::Internal, format!("sqlite authorizer: {e}")))?;
        }
        let guard = QueryGuard {
            conn,
            restore_limit,
            clear_authorizer: enforce_ro,
        };

        let start = Instant::now();
        let mut stmt = guard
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
                    .nth(i)
                    .and_then(|c| c.decl_type().map(str::to_owned))
                    .unwrap_or_else(|| "TEXT".to_owned());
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
        let mut approx_bytes = 0usize;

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
            let mut row_bytes = 0usize;
            for i in 0..col_count {
                let cell = match row
                    .get_ref(i)
                    .map_err(|e| QbError::new(ErrorCode::Internal, e.to_string()))?
                {
                    ValueRef::Null => CellValue::Null,
                    ValueRef::Integer(v) => CellValue::Int64(v),
                    ValueRef::Real(v) => CellValue::Float64(v),
                    ValueRef::Text(bytes) => {
                        if let Some(byte_cap) = max_bytes
                            && approx_bytes
                                .saturating_add(row_bytes)
                                .saturating_add(bytes.len())
                                > byte_cap
                        {
                            return Err(QbError::new(
                                ErrorCode::InvalidArgument,
                                format!("query result exceeds {byte_cap}-byte memory budget"),
                            ));
                        }
                        CellValue::Text(String::from_utf8_lossy(bytes).into_owned())
                    }
                    ValueRef::Blob(bytes) => {
                        if let Some(byte_cap) = max_bytes
                            && approx_bytes
                                .saturating_add(row_bytes)
                                .saturating_add(bytes.len())
                                > byte_cap
                        {
                            return Err(QbError::new(
                                ErrorCode::InvalidArgument,
                                format!("query result exceeds {byte_cap}-byte memory budget"),
                            ));
                        }
                        CellValue::Binary(bytes.to_vec())
                    }
                };
                row_bytes = row_bytes.saturating_add(cell.approx_bytes());
                vals.push(cell);
            }
            approx_bytes = approx_bytes.saturating_add(row_bytes);
            if let Some(byte_cap) = max_bytes
                && approx_bytes > byte_cap
            {
                return Err(QbError::new(
                    ErrorCode::InvalidArgument,
                    format!("query result exceeds {byte_cap}-byte memory budget"),
                ));
            }
            rs.push_row(vals);
        }

        rs.execution_time_ms = start.elapsed().as_millis() as u64;
        Ok(rs)
    }

    /// Execute staged commit statements inside a single atomic SQLite transaction
    /// (supporting `RETURNING` clauses and reporting statement index instead of raw SQL literals).
    pub fn execute_transaction(&mut self, statements: &[String]) -> QbResult<u64> {
        if self.read_only {
            return Err(QbError::new(
                ErrorCode::PermissionDenied,
                "cannot execute write transaction on a read-only SQLite connection",
            ));
        }
        let mut conn = self.lock_conn()?;
        let tx = conn
            .transaction()
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
        let mut total_affected = 0u64;
        for (idx, sql) in statements.iter().enumerate() {
            let mut stmt = tx.prepare(sql).map_err(|e| {
                QbError::new(
                    ErrorCode::InvalidArgument,
                    format!("statement #{} prepare failed: {e}", idx + 1),
                )
            })?;
            if stmt.column_count() == 0 {
                let n = stmt.execute([]).map_err(|e| {
                    QbError::new(
                        ErrorCode::InvalidArgument,
                        format!("statement #{} failed: {e}", idx + 1),
                    )
                })?;
                total_affected += n as u64;
            } else {
                let before = tx.total_changes();
                let mut rows = stmt.query([]).map_err(|e| {
                    QbError::new(
                        ErrorCode::InvalidArgument,
                        format!("statement #{} failed: {e}", idx + 1),
                    )
                })?;
                while rows
                    .next()
                    .map_err(|e| {
                        QbError::new(
                            ErrorCode::InvalidArgument,
                            format!("statement #{} failed: {e}", idx + 1),
                        )
                    })?
                    .is_some()
                {}
                total_affected += tx.total_changes().saturating_sub(before);
            }
        }
        tx.commit()
            .map_err(|e| QbError::new(ErrorCode::StorageFailed, e.to_string()))?;
        Ok(total_affected)
    }
}

fn map_sqlite_type(decl: &str) -> ColumnType {
    // Strip parenthesized precision/scale (`NUMERIC(10,2)` -> `NUMERIC`) and split words so
    // non-matching types like `POINT`, `INTERVAL`, or `ENUM` never hit `INT`/`NUM` substrings.
    let base = decl.split('(').next().unwrap_or(decl).to_ascii_uppercase();
    let words: Vec<&str> = base.split_whitespace().collect();
    if words.iter().any(|w| {
        matches!(
            *w,
            "INT"
                | "INT2"
                | "INT4"
                | "INT8"
                | "INTEGER"
                | "TINYINT"
                | "SMALLINT"
                | "MEDIUMINT"
                | "BIGINT"
                | "UNSIGNED"
                | "SERIAL"
                | "BIGSERIAL"
                | "SMALLSERIAL"
        )
    }) {
        ColumnType::Int64
    } else if words
        .iter()
        .any(|w| matches!(*w, "DECIMAL" | "DEC" | "NUMERIC" | "MONEY"))
    {
        ColumnType::Decimal
    } else if words
        .iter()
        .any(|w| matches!(*w, "REAL" | "FLOAT" | "FLOAT4" | "FLOAT8" | "DOUBLE"))
    {
        ColumnType::Float64
    } else if words.iter().any(|w| matches!(*w, "BOOL" | "BOOLEAN")) {
        ColumnType::Bool
    } else if words
        .iter()
        .any(|w| matches!(*w, "BLOB" | "BINARY" | "VARBINARY" | "BYTEA"))
    {
        ColumnType::Binary
    } else if words.iter().any(|w| matches!(*w, "JSON" | "JSONB")) {
        ColumnType::Json
    } else if words.iter().any(|w| {
        matches!(
            *w,
            "DATE" | "TIME" | "DATETIME" | "TIMESTAMP" | "TIMESTAMPTZ"
        )
    }) {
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
