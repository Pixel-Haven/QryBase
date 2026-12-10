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
use std::error::Error;
use std::time::Instant;
use tokio_postgres::types::{FromSql, Type};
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
        cfg.host(host)
            .port(port)
            .user(user)
            .dbname(database)
            .connect_timeout(std::time::Duration::from_secs(10));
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
                "SELECT datname,
                        CASE WHEN has_database_privilege(datname, 'CONNECT')
                             THEN pg_database_size(oid)::bigint
                             ELSE NULL
                        END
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
            let size: Option<i64> = row.get(1);
            out.push(DatabaseInfo {
                is_default: name == self.database,
                name,
                size_bytes: size.and_then(|s| u64::try_from(s).ok()),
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
                        COALESCE(pg_relation_size(c.oid), 0)::bigint,
                        COALESCE(pg_indexes_size(c.oid), 0)::bigint,
                        COALESCE(pg_total_relation_size(c.oid), 0)::bigint,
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
                              AND kcu.table_name = c.table_name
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
                "SELECT src_tbl.relname,
                        con.conname,
                        src_att.attname,
                        ref_ns.nspname,
                        ref_tbl.relname,
                        ref_att.attname,
                        CASE con.confdeltype
                            WHEN 'a' THEN 'NO ACTION'
                            WHEN 'r' THEN 'RESTRICT'
                            WHEN 'c' THEN 'CASCADE'
                            WHEN 'n' THEN 'SET NULL'
                            WHEN 'd' THEN 'SET DEFAULT'
                            ELSE NULL
                        END,
                        CASE con.confupdtype
                            WHEN 'a' THEN 'NO ACTION'
                            WHEN 'r' THEN 'RESTRICT'
                            WHEN 'c' THEN 'CASCADE'
                            WHEN 'n' THEN 'SET NULL'
                            WHEN 'd' THEN 'SET DEFAULT'
                            ELSE NULL
                        END
                 FROM pg_constraint con
                 JOIN pg_class src_tbl ON src_tbl.oid = con.conrelid
                 JOIN pg_namespace src_ns ON src_ns.oid = src_tbl.relnamespace
                 JOIN pg_class ref_tbl ON ref_tbl.oid = con.confrelid
                 JOIN pg_namespace ref_ns ON ref_ns.oid = ref_tbl.relnamespace
                 JOIN LATERAL unnest(con.conkey, con.confkey) WITH ORDINALITY AS cols(src_attnum, ref_attnum, ord) ON TRUE
                 JOIN pg_attribute src_att ON src_att.attrelid = src_tbl.oid AND src_att.attnum = cols.src_attnum
                 JOIN pg_attribute ref_att ON ref_att.attrelid = ref_tbl.oid AND ref_att.attnum = cols.ref_attnum
                 WHERE con.contype = 'f' AND src_ns.nspname = $1
                 ORDER BY src_tbl.relname ASC, con.conname ASC, cols.ord ASC",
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
                on_delete: row.get(6),
                on_update: row.get(7),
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
                "SELECT p.proname,
                        COALESCE(pg_get_function_identity_arguments(p.oid), ''),
                        COALESCE(pg_get_function_result(p.oid), 'void')
                 FROM pg_proc p
                 JOIN pg_namespace n ON n.oid = p.pronamespace
                 WHERE n.nspname = $1 AND p.prokind IN ('f', 'p', 'w')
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
        Type::INT2 | Type::INT4 | Type::INT8 | Type::OID => ColumnType::Int64,
        Type::FLOAT4 | Type::FLOAT8 => ColumnType::Float64,
        Type::BOOL => ColumnType::Bool,
        Type::BYTEA => ColumnType::Binary,
        Type::JSON | Type::JSONB => ColumnType::Json,
        Type::TIMESTAMP | Type::TIMESTAMPTZ | Type::DATE => ColumnType::Timestamp,
        Type::NUMERIC => ColumnType::Decimal,
        _ => ColumnType::Text,
    }
}

/// Universal PostgreSQL binary/text `FromSql` decoder that accepts ANY column type
/// (including `TIMESTAMP`, `TIMESTAMPTZ`, `DATE`, `TIME`, exact `NUMERIC`, `OID`,
/// arrays, custom `ENUM`s, `INET`, `JSONB`, `UUID`, and `BYTEA`) without silently turning
/// unsupported OIDs into `NULL`.
struct UniversalPgCell(CellValue);

impl<'a> FromSql<'a> for UniversalPgCell {
    fn from_sql(ty: &Type, raw: &'a [u8]) -> Result<Self, Box<dyn Error + Sync + Send>> {
        let val = match *ty {
            Type::BOOL => CellValue::Bool(<bool as FromSql>::from_sql(ty, raw)?),
            Type::INT2 => CellValue::Int64(i64::from(<i16 as FromSql>::from_sql(ty, raw)?)),
            Type::INT4 => CellValue::Int64(i64::from(<i32 as FromSql>::from_sql(ty, raw)?)),
            Type::INT8 => CellValue::Int64(<i64 as FromSql>::from_sql(ty, raw)?),
            Type::OID => CellValue::Int64(i64::from(<u32 as FromSql>::from_sql(ty, raw)?)),
            Type::FLOAT4 => CellValue::Float64(f64::from(<f32 as FromSql>::from_sql(ty, raw)?)),
            Type::FLOAT8 => CellValue::Float64(<f64 as FromSql>::from_sql(ty, raw)?),
            Type::UUID => CellValue::Text(<uuid::Uuid as FromSql>::from_sql(ty, raw)?.to_string()),
            Type::JSON | Type::JSONB => {
                CellValue::Json(<serde_json::Value as FromSql>::from_sql(ty, raw)?.to_string())
            }
            Type::BYTEA => CellValue::Binary(raw.to_vec()),
            Type::TIMESTAMP | Type::TIMESTAMPTZ => {
                let micros = read_i64_be(raw)?;
                CellValue::Timestamp(format_pg_timestamp(micros, *ty == Type::TIMESTAMPTZ))
            }
            Type::DATE => {
                let days = read_i32_be(raw)?;
                CellValue::Timestamp(format_pg_date(days))
            }
            Type::TIME => {
                let micros = read_i64_be(raw)?;
                CellValue::Timestamp(format_pg_time(micros))
            }
            Type::NUMERIC => CellValue::Decimal(decode_pg_numeric(raw)?),
            Type::INET | Type::CIDR => CellValue::Text(decode_pg_inet(raw)?),
            Type::TEXT_ARRAY | Type::VARCHAR_ARRAY => {
                let arr = <Vec<Option<String>> as FromSql>::from_sql(ty, raw)?;
                CellValue::Text(format_pg_text_array(arr.iter().map(|v| v.as_deref())))
            }
            Type::INT4_ARRAY => {
                let arr = <Vec<Option<i32>> as FromSql>::from_sql(ty, raw)?;
                let strs: Vec<Option<String>> =
                    arr.iter().map(|v| v.map(|n| n.to_string())).collect();
                CellValue::Text(format_pg_text_array(strs.iter().map(|v| v.as_deref())))
            }
            Type::INT8_ARRAY => {
                let arr = <Vec<Option<i64>> as FromSql>::from_sql(ty, raw)?;
                let strs: Vec<Option<String>> =
                    arr.iter().map(|v| v.map(|n| n.to_string())).collect();
                CellValue::Text(format_pg_text_array(strs.iter().map(|v| v.as_deref())))
            }
            Type::UUID_ARRAY => {
                let arr = <Vec<Option<uuid::Uuid>> as FromSql>::from_sql(ty, raw)?;
                let strs: Vec<Option<String>> =
                    arr.iter().map(|v| v.map(|u| u.to_string())).collect();
                CellValue::Text(format_pg_text_array(strs.iter().map(|v| v.as_deref())))
            }
            _ => match std::str::from_utf8(raw) {
                Ok(s) => CellValue::Text(s.to_owned()),
                Err(_) => CellValue::Binary(raw.to_vec()),
            },
        };
        Ok(Self(val))
    }

    fn accepts(_ty: &Type) -> bool {
        true
    }
}

fn extract_pg_cell(row: &tokio_postgres::Row, idx: usize, _ty: &Type) -> CellValue {
    match row.try_get::<_, Option<UniversalPgCell>>(idx) {
        Ok(Some(UniversalPgCell(cell))) => cell,
        Ok(None) | Err(_) => CellValue::Null,
    }
}

fn read_i32_be(raw: &[u8]) -> Result<i32, Box<dyn Error + Sync + Send>> {
    let bytes: [u8; 4] = raw
        .try_into()
        .map_err(|_| "invalid 4-byte PostgreSQL integer payload")?;
    Ok(i32::from_be_bytes(bytes))
}

fn read_i64_be(raw: &[u8]) -> Result<i64, Box<dyn Error + Sync + Send>> {
    let bytes: [u8; 8] = raw
        .try_into()
        .map_err(|_| "invalid 8-byte PostgreSQL integer payload")?;
    Ok(i64::from_be_bytes(bytes))
}

fn format_pg_text_array<'a>(items: impl Iterator<Item = Option<&'a str>>) -> String {
    let parts: Vec<String> = items
        .map(|opt| match opt {
            None => "NULL".to_owned(),
            Some(s) => {
                let needs_quote = s.is_empty()
                    || s.eq_ignore_ascii_case("NULL")
                    || s.chars()
                        .any(|c| matches!(c, ',' | '{' | '}' | '"' | '\\') || c.is_whitespace());
                if needs_quote {
                    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
                } else {
                    s.to_owned()
                }
            }
        })
        .collect();
    format!("{{{}}}", parts.join(","))
}

/// Decode PostgreSQL binary `INET` / `CIDR` (`[family, bits, is_cidr, addr_len, addr...]`).
fn decode_pg_inet(raw: &[u8]) -> Result<String, Box<dyn Error + Sync + Send>> {
    if raw.len() < 4 {
        return Err("truncated PostgreSQL INET header".into());
    }
    let family = raw[0];
    let bits = raw[1];
    let is_cidr = raw[2] != 0;
    let addr_len = usize::from(raw[3]);
    if raw.len() < 4 + addr_len {
        return Err("truncated PostgreSQL INET address bytes".into());
    }
    let addr_bytes = &raw[4..4 + addr_len];
    match (family, addr_len) {
        (2, 4) => {
            let ip =
                std::net::Ipv4Addr::new(addr_bytes[0], addr_bytes[1], addr_bytes[2], addr_bytes[3]);
            if is_cidr || bits != 32 {
                Ok(format!("{ip}/{bits}"))
            } else {
                Ok(ip.to_string())
            }
        }
        (3, 16) => {
            let arr: [u8; 16] = addr_bytes.try_into()?;
            let ip = std::net::Ipv6Addr::from(arr);
            if is_cidr || bits != 128 {
                Ok(format!("{ip}/{bits}"))
            } else {
                Ok(ip.to_string())
            }
        }
        _ => Err("unsupported PostgreSQL INET address family".into()),
    }
}

/// Convert civil days since Unix epoch (1970-01-01) to `(year, month, day)` (Howard Hinnant's algorithm).
fn civil_from_days(z_days: i64) -> (i64, u32, u32) {
    let z = z_days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year, m as u32, d as u32)
}

/// PostgreSQL epoch `2000-01-01` is `10_957` days after Unix epoch `1970-01-01`.
const PG_EPOCH_UNIX_DAYS: i64 = 10_957;

fn format_pg_date(pg_days: i32) -> String {
    if pg_days == i32::MAX {
        return "infinity".to_owned();
    }
    if pg_days == i32::MIN {
        return "-infinity".to_owned();
    }
    let (y, m, d) = civil_from_days(i64::from(pg_days) + PG_EPOCH_UNIX_DAYS);
    format!("{y:04}-{m:02}-{d:02}")
}

fn format_pg_time(micros: i64) -> String {
    let total_secs = micros.div_euclid(1_000_000);
    let frac = micros.rem_euclid(1_000_000);
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    let s = total_secs % 60;
    if frac == 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        let trimmed = format!("{frac:06}").trim_end_matches('0').to_owned();
        format!("{h:02}:{m:02}:{s:02}.{trimmed}")
    }
}

fn format_pg_timestamp(pg_micros: i64, with_tz: bool) -> String {
    if pg_micros == i64::MAX {
        return "infinity".to_owned();
    }
    if pg_micros == i64::MIN {
        return "-infinity".to_owned();
    }
    let day_micros: i64 = 86_400_000_000;
    let pg_days = pg_micros.div_euclid(day_micros);
    let time_micros = pg_micros.rem_euclid(day_micros);
    let (y, m, d) = civil_from_days(pg_days + PG_EPOCH_UNIX_DAYS);
    let time_part = format_pg_time(time_micros);
    let tz_suffix = if with_tz { "Z" } else { "" };
    format!("{y:04}-{m:02}-{d:02} {time_part}{tz_suffix}")
}

/// Decode PostgreSQL binary `NUMERIC` (base-10000 digits) with exact decimal precision.
fn decode_pg_numeric(raw: &[u8]) -> Result<String, Box<dyn Error + Sync + Send>> {
    if raw.len() < 8 {
        return Err("truncated PostgreSQL NUMERIC header".into());
    }
    let ndigits = u16::from_be_bytes([raw[0], raw[1]]) as usize;
    let weight = i16::from_be_bytes([raw[2], raw[3]]);
    let sign = u16::from_be_bytes([raw[4], raw[5]]);
    let dscale = u16::from_be_bytes([raw[6], raw[7]]) as usize;

    match sign {
        0xC000 => return Ok("NaN".to_owned()),
        0xD000 => return Ok("Infinity".to_owned()),
        0xF000 => return Ok("-Infinity".to_owned()),
        _ => {}
    }

    if raw.len() < 8 + ndigits * 2 {
        return Err("truncated PostgreSQL NUMERIC digits".into());
    }
    let mut digits = Vec::with_capacity(ndigits);
    for i in 0..ndigits {
        let off = 8 + i * 2;
        digits.push(u16::from_be_bytes([raw[off], raw[off + 1]]));
    }

    let mut out = String::new();
    if sign == 0x4000 {
        out.push('-');
    }

    if ndigits == 0 || weight < 0 {
        out.push('0');
    } else {
        for i in 0..=(weight as usize) {
            let group = digits.get(i).copied().unwrap_or(0);
            if i == 0 {
                out.push_str(&group.to_string());
            } else {
                out.push_str(&format!("{group:04}"));
            }
        }
    }

    if dscale > 0 {
        out.push('.');
        let mut frac = String::new();
        let leading_zero_groups = if weight < -1 {
            ((-i32::from(weight) - 1) as usize).min(dscale / 4 + 1)
        } else {
            0
        };
        for _ in 0..leading_zero_groups {
            frac.push_str("0000");
        }
        let start_idx = if weight >= 0 {
            (i32::from(weight) + 1) as usize
        } else {
            0
        };
        for &g in digits.iter().skip(start_idx) {
            frac.push_str(&format!("{g:04}"));
        }
        while frac.len() < dscale {
            frac.push('0');
        }
        frac.truncate(dscale);
        out.push_str(&frac);
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_pg_date_timestamp_and_exact_numeric() {
        assert_eq!(format_pg_date(0), "2000-01-01");
        assert_eq!(format_pg_date(9_840), "2026-12-10");
        assert_eq!(format_pg_timestamp(0, true), "2000-01-01 00:00:00Z");
        assert_eq!(
            format_pg_timestamp(3_661_500_000, false),
            "2000-01-01 01:01:01.5"
        );

        // -12345.67 => ndigits=3, weight=1, sign=0x4000 (-), dscale=2, digits=[1, 2345, 6700]
        let mut raw = Vec::new();
        raw.extend_from_slice(&3u16.to_be_bytes());
        raw.extend_from_slice(&1i16.to_be_bytes());
        raw.extend_from_slice(&0x4000u16.to_be_bytes());
        raw.extend_from_slice(&2u16.to_be_bytes());
        raw.extend_from_slice(&1u16.to_be_bytes());
        raw.extend_from_slice(&2345u16.to_be_bytes());
        raw.extend_from_slice(&6700u16.to_be_bytes());
        assert_eq!(decode_pg_numeric(&raw).unwrap(), "-12345.67");

        // 0.0042 => ndigits=1, weight=-1, sign=0, dscale=4, digits=[42]
        let mut small = Vec::new();
        small.extend_from_slice(&1u16.to_be_bytes());
        small.extend_from_slice(&(-1i16).to_be_bytes());
        small.extend_from_slice(&0u16.to_be_bytes());
        small.extend_from_slice(&4u16.to_be_bytes());
        small.extend_from_slice(&42u16.to_be_bytes());
        assert_eq!(decode_pg_numeric(&small).unwrap(), "0.0042");

        // Binary INET IPv4 host & CIDR subnet
        assert_eq!(
            decode_pg_inet(&[2, 32, 0, 4, 127, 0, 0, 1]).unwrap(),
            "127.0.0.1"
        );
        assert_eq!(
            decode_pg_inet(&[2, 24, 1, 4, 10, 0, 4, 0]).unwrap(),
            "10.0.4.0/24"
        );

        // Quoted TEXT[] formatting distinguishes SQL NULL vs string "NULL" and escapes commas/quotes
        let arr = format_pg_text_array(
            [Some("hello, world"), Some("NULL"), None, Some("a\"b")].into_iter(),
        );
        assert_eq!(arr, r#"{"hello, world","NULL",NULL,"a\"b"}"#);
    }
}
