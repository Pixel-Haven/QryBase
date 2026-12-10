//! Built-in clean-room PostgreSQL Tier-1 driver (`tokio-postgres`).
//!
//! Introspects databases, schemas, tables, inline expandable columns + PKs,
//! indexes, foreign keys, and exact `data_size` / `index_size` / `total_size`
//! table stats displayed in the right-hand `Details` inspector.

use qb_core::{
    CellValue, ColumnInfo, ColumnMeta, ColumnType, ColumnarResultSet, DataModel, DatabaseInfo,
    DriverCapabilities, ErrorCode, ForeignKeyInfo, FunctionInfo, IndexInfo, QbError, QbResult,
    SchemaInfo, TableInfo, TableStats, ViewInfo,
};
use std::collections::BTreeMap;
use std::time::Instant;
use tokio_postgres::types::Type;
use tokio_postgres::{Client, NoTls};

/// Active PostgreSQL database session.
pub struct PostgresDriver {
    client: Client,
    server_version: String,
    database: String,
}

impl std::fmt::Debug for PostgresDriver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PostgresDriver")
            .field("database", &self.database)
            .field("server_version", &self.server_version)
            .finish()
    }
}

impl PostgresDriver {
    /// Connect to a PostgreSQL server via TCP connection string (credentials never logged).
    pub async fn connect_tcp(
        host: &str,
        port: u16,
        user: &str,
        password: Option<&str>,
        database: &str,
    ) -> QbResult<Self> {
        let mut cfg = tokio_postgres::Config::new();
        cfg.host(host).port(port).user(user).dbname(database);
        if let Some(pw) = password {
            cfg.password(pw);
        }

        let (client, connection) = cfg.connect(NoTls).await.map_err(|e| {
            QbError::new(
                ErrorCode::TransportFailed,
                format!("postgres connect failed: {e}"),
            )
        })?;

        tokio::spawn(async move {
            let _ = connection.await;
        });

        let version_row = client
            .query_one("SHOW server_version", &[])
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        let server_version: String = version_row.get(0);

        Ok(Self {
            client,
            server_version,
            database: database.to_owned(),
        })
    }

    #[must_use]
    pub const fn capabilities() -> DriverCapabilities {
        DriverCapabilities {
            data_model: DataModel::Sql,
            supports_schemas: true,
            supports_transactions: true,
            supports_ddl_preview: true,
            supports_explain: true,
            supports_cancel: true,
        }
    }

    #[must_use]
    pub fn server_version(&self) -> &str {
        &self.server_version
    }

    /// List accessible PostgreSQL databases for the far-left vertical DB rail & `⌘K` switcher.
    pub async fn list_databases(&self) -> QbResult<Vec<DatabaseInfo>> {
        let rows = self
            .client
            .query(
                "SELECT datname, pg_database_size(oid)::bigint
                 FROM pg_database
                 WHERE datistemplate = false
                 ORDER BY datname ASC",
                &[],
            )
            .await
            .map_err(|e| QbError::new(ErrorCode::Internal, e.to_string()))?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let name: String = row.get(0);
            let size: i64 = row.get(1);
            out.push(DatabaseInfo {
                is_default: name == self.database,
                name,
                size_bytes: u64::try_from(size).ok(),
            });
        }
        Ok(out)
    }

    /// Introspect tables, inline columns, primary keys, indexes, foreign keys, views, functions, and sizes.
    pub async fn introspect_schema(&self, schema_name: &str) -> QbResult<SchemaInfo> {
        let table_rows = self
            .client
            .query(
                "SELECT c.relname,
                        GREATEST(c.reltuples::bigint, 0)::bigint,
                        pg_relation_size(c.oid)::bigint,
                        pg_indexes_size(c.oid)::bigint,
                        pg_total_relation_size(c.oid)::bigint,
                        obj_description(c.oid, 'pg_class')
                 FROM pg_class c
                 JOIN pg_namespace n ON n.oid = c.relnamespace
                 WHERE n.nspname = $1 AND c.relkind IN ('r', 'p')
                 ORDER BY c.relname ASC",
                &[&schema_name],
            )
            .await
            .map_err(|e| QbError::new(ErrorCode::Internal, e.to_string()))?;

        let col_rows = self
            .client
            .query(
                "SELECT c.table_name,
                        c.column_name,
                        c.udt_name,
                        (c.is_nullable = 'YES') AS is_nullable,
                        c.column_default,
                        EXISTS (
                            SELECT 1
                            FROM information_schema.table_constraints tc
                            JOIN information_schema.key_column_usage kcu
                              ON tc.constraint_name = kcu.constraint_name
                             AND tc.table_schema = kcu.table_schema
                            WHERE tc.constraint_type = 'PRIMARY KEY'
                              AND tc.table_schema = c.table_schema
                              AND tc.table_name = c.table_name
                              AND kcu.column_name = c.column_name
                        ) AS is_pk
                 FROM information_schema.columns c
                 WHERE c.table_schema = $1
                 ORDER BY c.table_name ASC, c.ordinal_position ASC",
                &[&schema_name],
            )
            .await
            .map_err(|e| QbError::new(ErrorCode::Internal, e.to_string()))?;

        let mut cols_by_table: BTreeMap<String, Vec<ColumnInfo>> = BTreeMap::new();
        for row in col_rows {
            let tbl: String = row.get(0);
            cols_by_table.entry(tbl).or_default().push(ColumnInfo {
                name: row.get(1),
                data_type: row.get(2),
                nullable: row.get(3),
                default_expr: row.get(4),
                is_primary_key: row.get(5),
                extra: None,
                comment: None,
            });
        }

        let fk_rows = self
            .client
            .query(
                "SELECT tc.table_name,
                        tc.constraint_name,
                        kcu.column_name,
                        ccu.table_schema,
                        ccu.table_name,
                        ccu.column_name
                 FROM information_schema.table_constraints tc
                 JOIN information_schema.key_column_usage kcu
                   ON tc.constraint_name = kcu.constraint_name
                  AND tc.table_schema = kcu.table_schema
                 JOIN information_schema.constraint_column_usage ccu
                   ON ccu.constraint_name = tc.constraint_name
                  AND ccu.table_schema = tc.table_schema
                 WHERE tc.constraint_type = 'FOREIGN KEY' AND tc.table_schema = $1",
                &[&schema_name],
            )
            .await
            .map_err(|e| QbError::new(ErrorCode::Internal, e.to_string()))?;

        let mut fks_by_table: BTreeMap<String, Vec<ForeignKeyInfo>> = BTreeMap::new();
        for row in fk_rows {
            let tbl: String = row.get(0);
            fks_by_table.entry(tbl).or_default().push(ForeignKeyInfo {
                name: row.get(1),
                column: row.get(2),
                ref_schema: row.get(3),
                ref_table: row.get(4),
                ref_column: row.get(5),
                on_delete: None,
                on_update: None,
            });
        }

        let idx_rows = self
            .client
            .query(
                "SELECT t.relname,
                        i.relname,
                        ix.indisunique,
                        ix.indisprimary,
                        am.amname,
                        ARRAY(
                            SELECT a.attname
                            FROM unnest(ix.indkey) WITH ORDINALITY AS k(attnum, ord)
                            JOIN pg_attribute a ON a.attrelid = t.oid AND a.attnum = k.attnum
                            ORDER BY k.ord
                        )
                 FROM pg_index ix
                 JOIN pg_class t ON t.oid = ix.indrelid
                 JOIN pg_class i ON i.oid = ix.indexrelid
                 JOIN pg_am am ON am.oid = i.relam
                 JOIN pg_namespace n ON n.oid = t.relnamespace
                 WHERE n.nspname = $1",
                &[&schema_name],
            )
            .await
            .map_err(|e| QbError::new(ErrorCode::Internal, e.to_string()))?;

        let mut idxs_by_table: BTreeMap<String, Vec<IndexInfo>> = BTreeMap::new();
        for row in idx_rows {
            let tbl: String = row.get(0);
            idxs_by_table.entry(tbl).or_default().push(IndexInfo {
                name: row.get(1),
                is_unique: row.get(2),
                is_primary: row.get(3),
                index_type: row.get(4),
                columns: row.get(5),
            });
        }

        let mut tables = Vec::with_capacity(table_rows.len());
        for row in table_rows {
            let name: String = row.get(0);
            let est: i64 = row.get(1);
            let data_sz: i64 = row.get(2);
            let idx_sz: i64 = row.get(3);
            let tot_sz: i64 = row.get(4);
            let comment: Option<String> = row.get(5);
            tables.push(TableInfo {
                schema: schema_name.to_owned(),
                columns: cols_by_table.remove(&name).unwrap_or_default(),
                indexes: idxs_by_table.remove(&name).unwrap_or_default(),
                foreign_keys: fks_by_table.remove(&name).unwrap_or_default(),
                estimated_rows: u64::try_from(est).ok(),
                stats: Some(TableStats {
                    data_size_bytes: u64::try_from(data_sz).unwrap_or(0),
                    index_size_bytes: u64::try_from(idx_sz).unwrap_or(0),
                    total_size_bytes: u64::try_from(tot_sz).unwrap_or(0),
                    comment,
                }),
                name,
            });
        }

        let view_rows = self
            .client
            .query(
                "SELECT table_name, view_definition FROM information_schema.views WHERE table_schema = $1 ORDER BY table_name",
                &[&schema_name],
            )
            .await
            .map_err(|e| QbError::new(ErrorCode::Internal, e.to_string()))?;
        let views = view_rows
            .into_iter()
            .map(|r| ViewInfo {
                schema: schema_name.to_owned(),
                name: r.get(0),
                definition: r.get(1),
            })
            .collect();

        let fn_rows = self
            .client
            .query(
                "SELECT p.proname, pg_get_function_identity_arguments(p.oid), pg_get_function_result(p.oid)
                 FROM pg_proc p
                 JOIN pg_namespace n ON n.oid = p.pronamespace
                 WHERE n.nspname = $1
                 ORDER BY p.proname ASC",
                &[&schema_name],
            )
            .await
            .map_err(|e| QbError::new(ErrorCode::Internal, e.to_string()))?;
        let functions = fn_rows
            .into_iter()
            .map(|r| FunctionInfo {
                schema: schema_name.to_owned(),
                name: r.get(0),
                arguments: r.get(1),
                return_type: r.get(2),
            })
            .collect();

        Ok(SchemaInfo {
            name: schema_name.to_owned(),
            tables,
            views,
            functions,
        })
    }

    /// Execute a SQL query and stream rows into typed columnar lanes.
    pub async fn execute_query(
        &self,
        sql: &str,
        max_rows: Option<usize>,
    ) -> QbResult<ColumnarResultSet> {
        let start = Instant::now();
        let stmt = self
            .client
            .prepare(sql)
            .await
            .map_err(|e| QbError::new(ErrorCode::InvalidArgument, e.to_string()))?;

        if stmt.columns().is_empty() {
            let affected = self
                .client
                .execute(&stmt, &[])
                .await
                .map_err(|e| QbError::new(ErrorCode::InvalidArgument, e.to_string()))?;
            let mut rs = ColumnarResultSet::new(Vec::new());
            rs.affected_rows = Some(affected);
            rs.execution_time_ms = start.elapsed().as_millis() as u64;
            return Ok(rs);
        }

        let columns: Vec<ColumnMeta> = stmt
            .columns()
            .iter()
            .map(|c| ColumnMeta {
                name: c.name().to_owned(),
                type_name: c.type_().name().to_owned(),
                col_type: map_pg_type(c.type_()),
                is_primary_key: false,
                foreign_key_table: None,
            })
            .collect();

        let rows = self
            .client
            .query(&stmt, &[])
            .await
            .map_err(|e| QbError::new(ErrorCode::InvalidArgument, e.to_string()))?;

        let mut rs = ColumnarResultSet::new(columns);
        for row in rows {
            if let Some(limit) = max_rows
                && rs.row_count >= limit
            {
                rs.truncated = true;
                break;
            }
            let mut cells = Vec::with_capacity(stmt.columns().len());
            for (idx, col) in stmt.columns().iter().enumerate() {
                cells.push(extract_pg_cell(&row, idx, col.type_()));
            }
            rs.push_row(cells);
        }

        rs.execution_time_ms = start.elapsed().as_millis() as u64;
        Ok(rs)
    }

    /// Execute staged commit statements inside a single atomic PostgreSQL transaction.
    pub async fn execute_transaction(&mut self, statements: &[String]) -> QbResult<u64> {
        let tx = self
            .client
            .transaction()
            .await
            .map_err(|e| QbError::new(ErrorCode::Internal, e.to_string()))?;
        let mut total = 0u64;
        for sql in statements {
            let n = tx.execute(sql, &[]).await.map_err(|e| {
                QbError::new(ErrorCode::InvalidArgument, format!("{e} (SQL: {sql})"))
            })?;
            total += n;
        }
        tx.commit()
            .await
            .map_err(|e| QbError::new(ErrorCode::Internal, e.to_string()))?;
        Ok(total)
    }
}

fn map_pg_type(ty: &Type) -> ColumnType {
    match *ty {
        Type::INT2 | Type::INT4 | Type::INT8 => ColumnType::Int64,
        Type::FLOAT4 | Type::FLOAT8 => ColumnType::Float64,
        Type::BOOL => ColumnType::Bool,
        Type::BYTEA => ColumnType::Binary,
        Type::JSON | Type::JSONB => ColumnType::Json,
        Type::TIMESTAMP | Type::TIMESTAMPTZ | Type::DATE => ColumnType::Timestamp,
        Type::NUMERIC => ColumnType::Decimal,
        _ => ColumnType::Text,
    }
}

fn extract_pg_cell(row: &tokio_postgres::Row, idx: usize, ty: &Type) -> CellValue {
    match *ty {
        Type::BOOL => row
            .try_get::<_, Option<bool>>(idx)
            .ok()
            .flatten()
            .map_or(CellValue::Null, CellValue::Bool),
        Type::INT2 => row
            .try_get::<_, Option<i16>>(idx)
            .ok()
            .flatten()
            .map_or(CellValue::Null, |v| CellValue::Int64(i64::from(v))),
        Type::INT4 => row
            .try_get::<_, Option<i32>>(idx)
            .ok()
            .flatten()
            .map_or(CellValue::Null, |v| CellValue::Int64(i64::from(v))),
        Type::INT8 => row
            .try_get::<_, Option<i64>>(idx)
            .ok()
            .flatten()
            .map_or(CellValue::Null, CellValue::Int64),
        Type::FLOAT4 => row
            .try_get::<_, Option<f32>>(idx)
            .ok()
            .flatten()
            .map_or(CellValue::Null, |v| CellValue::Float64(f64::from(v))),
        Type::FLOAT8 => row
            .try_get::<_, Option<f64>>(idx)
            .ok()
            .flatten()
            .map_or(CellValue::Null, CellValue::Float64),
        Type::UUID => row
            .try_get::<_, Option<uuid::Uuid>>(idx)
            .ok()
            .flatten()
            .map_or(CellValue::Null, |u| CellValue::Text(u.to_string())),
        Type::JSON | Type::JSONB => row
            .try_get::<_, Option<serde_json::Value>>(idx)
            .ok()
            .flatten()
            .map_or(CellValue::Null, |v| CellValue::Json(v.to_string())),
        Type::BYTEA => row
            .try_get::<_, Option<Vec<u8>>>(idx)
            .ok()
            .flatten()
            .map_or(CellValue::Null, CellValue::Binary),
        _ => row
            .try_get::<_, Option<String>>(idx)
            .ok()
            .flatten()
            .map_or(CellValue::Null, CellValue::Text),
    }
}
