//! Clean-room native MySQL / MariaDB / SingleStore Tier-1 driver for QryBase (`qrybase-core`).
//!
//! Uses pure-Rust `mysql_async` over `rustls` (`aws-lc-rs`, TLS 1.2/1.3) with zero OpenSSL
//! dependency. Honors all 5 [`TlsMode`] levels (`Disable`, `Prefer`, `Require`, `VerifyCa`,
//! `VerifyFull`) plus optional custom CA `.pem` bundles.

use mysql_async::consts::ColumnType as MyColType;
use mysql_async::prelude::*;
use mysql_async::{Conn, OptsBuilder, SslOpts, TxOpts, Value};
use qb_core::{
    CellValue, ColumnInfo, ColumnMeta, ColumnType, ColumnarResultSet, DataModel, DatabaseInfo,
    DriverCapabilities, ErrorCode, ForeignKeyInfo, FunctionInfo, IndexInfo, QbError, QbResult,
    SchemaInfo, TableInfo, TableStats, TlsMode, ViewInfo,
};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

fn classify_mysql_error(err: &mysql_async::Error, context: &str, tls_required: bool) -> QbError {
    let detail = err.to_string();
    let lower = detail.to_ascii_lowercase();
    if lower.contains("access denied")
        || lower.contains("authentication")
        || lower.contains("using password")
        || lower.contains("caching_sha2_password")
    {
        return QbError::new(
            ErrorCode::AuthenticationFailed,
            format!("{context}: {detail}"),
        );
    }
    if lower.contains("certificate")
        || lower.contains("unknown issuer")
        || (tls_required
            && (lower.contains("tls") || lower.contains("ssl") || lower.contains("handshake")))
    {
        return QbError::new(
            ErrorCode::TlsVerificationFailed,
            format!("{context}: {detail}"),
        );
    }
    if lower.contains("syntax")
        || lower.contains("unknown column")
        || lower.contains("doesn't exist")
    {
        return QbError::new(ErrorCode::InvalidArgument, format!("{context}: {detail}"));
    }
    QbError::new(ErrorCode::TransportFailed, format!("{context}: {detail}"))
}

fn build_ssl_opts(tls_mode: TlsMode, tls_ca_path: Option<&Path>) -> QbResult<Option<SslOpts>> {
    if tls_mode == TlsMode::Disable {
        return Ok(None);
    }
    let mut opts = SslOpts::default();
    if let Some(ca_path) = tls_ca_path {
        if !ca_path.exists() {
            return Err(QbError::new(
                ErrorCode::TlsVerificationFailed,
                format!("CA certificate file does not exist: {}", ca_path.display()),
            ));
        }
        opts = opts.with_root_certs(vec![ca_path.to_path_buf().into()]);
    }
    let configured = match tls_mode {
        TlsMode::Disable => return Ok(None),
        TlsMode::Prefer | TlsMode::Require => {
            if tls_ca_path.is_some() {
                opts.with_danger_skip_domain_validation(true)
            } else {
                opts.with_danger_accept_invalid_certs(true)
                    .with_danger_skip_domain_validation(true)
            }
        }
        TlsMode::VerifyCa => opts.with_danger_skip_domain_validation(true),
        TlsMode::VerifyFull => opts,
    };
    Ok(Some(configured))
}

fn validate_mysql_identifier(raw: &str, label: &str) -> QbResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            format!("{label} must be between 1 and 64 characters"),
        ));
    }
    if trimmed.chars().any(|c| c == '\0' || c == '\n' || c == '\r') {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            format!("{label} contains illegal control characters"),
        ));
    }
    Ok(format!("`{}`", trimmed.replace('`', "``")))
}

fn validate_safe_option_token(raw: &str, label: &str) -> QbResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            format!("Invalid {label}: {trimmed}"),
        ));
    }
    Ok(trimmed.to_owned())
}

fn map_mysql_col_type(ty: MyColType) -> ColumnType {
    match ty {
        MyColType::MYSQL_TYPE_TINY
        | MyColType::MYSQL_TYPE_SHORT
        | MyColType::MYSQL_TYPE_LONG
        | MyColType::MYSQL_TYPE_LONGLONG
        | MyColType::MYSQL_TYPE_INT24
        | MyColType::MYSQL_TYPE_YEAR => ColumnType::Int64,
        MyColType::MYSQL_TYPE_FLOAT | MyColType::MYSQL_TYPE_DOUBLE => ColumnType::Float64,
        MyColType::MYSQL_TYPE_DECIMAL | MyColType::MYSQL_TYPE_NEWDECIMAL => ColumnType::Decimal,
        MyColType::MYSQL_TYPE_BIT => ColumnType::Bool,
        MyColType::MYSQL_TYPE_TIMESTAMP
        | MyColType::MYSQL_TYPE_TIMESTAMP2
        | MyColType::MYSQL_TYPE_DATE
        | MyColType::MYSQL_TYPE_NEWDATE
        | MyColType::MYSQL_TYPE_TIME
        | MyColType::MYSQL_TYPE_TIME2
        | MyColType::MYSQL_TYPE_DATETIME
        | MyColType::MYSQL_TYPE_DATETIME2 => ColumnType::Timestamp,
        MyColType::MYSQL_TYPE_JSON => ColumnType::Json,
        MyColType::MYSQL_TYPE_TINY_BLOB
        | MyColType::MYSQL_TYPE_MEDIUM_BLOB
        | MyColType::MYSQL_TYPE_LONG_BLOB
        | MyColType::MYSQL_TYPE_BLOB => ColumnType::Binary,
        _ => ColumnType::Text,
    }
}

fn mysql_col_type_name(ty: MyColType) -> &'static str {
    match ty {
        MyColType::MYSQL_TYPE_TINY => "tinyint",
        MyColType::MYSQL_TYPE_SHORT => "smallint",
        MyColType::MYSQL_TYPE_LONG => "int",
        MyColType::MYSQL_TYPE_LONGLONG => "bigint",
        MyColType::MYSQL_TYPE_INT24 => "mediumint",
        MyColType::MYSQL_TYPE_FLOAT => "float",
        MyColType::MYSQL_TYPE_DOUBLE => "double",
        MyColType::MYSQL_TYPE_DECIMAL | MyColType::MYSQL_TYPE_NEWDECIMAL => "decimal",
        MyColType::MYSQL_TYPE_BIT => "bit",
        MyColType::MYSQL_TYPE_DATE | MyColType::MYSQL_TYPE_NEWDATE => "date",
        MyColType::MYSQL_TYPE_TIME | MyColType::MYSQL_TYPE_TIME2 => "time",
        MyColType::MYSQL_TYPE_DATETIME | MyColType::MYSQL_TYPE_DATETIME2 => "datetime",
        MyColType::MYSQL_TYPE_TIMESTAMP | MyColType::MYSQL_TYPE_TIMESTAMP2 => "timestamp",
        MyColType::MYSQL_TYPE_YEAR => "year",
        MyColType::MYSQL_TYPE_JSON => "json",
        MyColType::MYSQL_TYPE_BLOB
        | MyColType::MYSQL_TYPE_TINY_BLOB
        | MyColType::MYSQL_TYPE_MEDIUM_BLOB
        | MyColType::MYSQL_TYPE_LONG_BLOB => "blob",
        MyColType::MYSQL_TYPE_VARCHAR | MyColType::MYSQL_TYPE_VAR_STRING => "varchar",
        MyColType::MYSQL_TYPE_STRING => "char",
        _ => "text",
    }
}

fn value_to_cell(val: &Value, expected_type: ColumnType) -> CellValue {
    match val {
        Value::NULL => CellValue::Null,
        Value::Int(i) => match expected_type {
            ColumnType::Int64 => CellValue::Int64(*i),
            ColumnType::Float64 => CellValue::Float64(*i as f64),
            ColumnType::Bool => CellValue::Bool(*i != 0),
            ColumnType::Decimal => CellValue::Decimal(i.to_string()),
            _ => CellValue::Text(i.to_string()),
        },
        Value::UInt(u) => match expected_type {
            ColumnType::Int64 => i64::try_from(*u)
                .map(CellValue::Int64)
                .unwrap_or_else(|_| CellValue::Text(u.to_string())),
            ColumnType::Float64 => CellValue::Float64(*u as f64),
            ColumnType::Bool => CellValue::Bool(*u != 0),
            ColumnType::Decimal => CellValue::Decimal(u.to_string()),
            _ => CellValue::Text(u.to_string()),
        },
        Value::Float(f) => CellValue::Float64(f64::from(*f)),
        Value::Double(d) => CellValue::Float64(*d),
        Value::Date(y, m, d, h, min, s, us) => {
            let formatted = if *h == 0 && *min == 0 && *s == 0 && *us == 0 {
                format!("{y:04}-{m:02}-{d:02}")
            } else if *us == 0 {
                format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}:{s:02}")
            } else {
                format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}:{s:02}.{us:06}")
            };
            CellValue::Timestamp(formatted)
        }
        Value::Time(neg, days, h, m, s, us) => {
            let sign = if *neg { "-" } else { "" };
            let total_hours = u64::from(*days) * 24 + u64::from(*h);
            let formatted = if *us == 0 {
                format!("{sign}{total_hours:02}:{m:02}:{s:02}")
            } else {
                format!("{sign}{total_hours:02}:{m:02}:{s:02}.{us:06}")
            };
            CellValue::Timestamp(formatted)
        }
        Value::Bytes(bytes) => match expected_type {
            ColumnType::Binary => match std::str::from_utf8(bytes) {
                Ok(text) => CellValue::Text(text.to_owned()),
                Err(_) => CellValue::Binary(bytes.clone()),
            },
            ColumnType::Json => CellValue::Json(String::from_utf8_lossy(bytes).into_owned()),
            ColumnType::Decimal => CellValue::Decimal(String::from_utf8_lossy(bytes).into_owned()),
            ColumnType::Timestamp => {
                CellValue::Timestamp(String::from_utf8_lossy(bytes).into_owned())
            }
            ColumnType::Int64 => {
                let s = String::from_utf8_lossy(bytes);
                s.trim()
                    .parse::<i64>()
                    .map(CellValue::Int64)
                    .unwrap_or_else(|_| CellValue::Text(s.into_owned()))
            }
            ColumnType::Float64 => {
                let s = String::from_utf8_lossy(bytes);
                s.trim()
                    .parse::<f64>()
                    .map(CellValue::Float64)
                    .unwrap_or_else(|_| CellValue::Text(s.into_owned()))
            }
            ColumnType::Bool => {
                let is_true = bytes.iter().any(|&b| b != 0 && b != b'0');
                CellValue::Bool(is_true)
            }
            ColumnType::Text => CellValue::Text(String::from_utf8_lossy(bytes).into_owned()),
        },
    }
}

/// Active MySQL / MariaDB / SingleStore database session.
pub struct MySqlDriver {
    conn: Mutex<Conn>,
    server_version: String,
    database: String,
    tls_active: bool,
}

impl std::fmt::Debug for MySqlDriver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MySqlDriver")
            .field("database", &self.database)
            .field("server_version", &self.server_version)
            .field("tls_active", &self.tls_active)
            .finish()
    }
}

impl MySqlDriver {
    /// Connect to a MySQL, MariaDB, or SingleStore server over TCP honoring [`TlsMode`] + optional CA PEM.
    pub async fn connect_tcp_with_tls(
        host: &str,
        port: u16,
        user: &str,
        password: Option<&str>,
        database: &str,
        tls_mode: TlsMode,
        tls_ca_path: Option<&Path>,
    ) -> QbResult<Self> {
        let db_opt = if database.trim().is_empty() {
            None
        } else {
            Some(database.trim().to_owned())
        };
        let build_opts = |ssl: Option<SslOpts>| -> OptsBuilder {
            let mut b = OptsBuilder::default()
                .ip_or_hostname(host)
                .tcp_port(port)
                .user(if user.is_empty() { None } else { Some(user) })
                .pass(password)
                .prefer_socket(false)
                .ssl_opts(ssl);
            if let Some(ref db) = db_opt {
                b = b.db_name(Some(db.as_str()));
            }
            b
        };

        let connect_timeout = Duration::from_secs(10);
        let (mut conn, tls_active) = match tls_mode {
            TlsMode::Disable => {
                let c = tokio::time::timeout(connect_timeout, Conn::new(build_opts(None)))
                    .await
                    .map_err(|_| {
                        QbError::new(
                            ErrorCode::TransportFailed,
                            format!("mysql connect timed out after 10s ({host}:{port})"),
                        )
                    })?
                    .map_err(|e| classify_mysql_error(&e, "mysql connect failed", false))?;
                (c, false)
            }
            TlsMode::Prefer => {
                let ssl = build_ssl_opts(TlsMode::Prefer, tls_ca_path)?;
                match tokio::time::timeout(connect_timeout, Conn::new(build_opts(ssl)))
                    .await
                    .map_err(|_| {
                        QbError::new(
                            ErrorCode::TransportFailed,
                            format!("mysql TLS connect timed out after 10s ({host}:{port})"),
                        )
                    })? {
                    Ok(c) => (c, true),
                    Err(e) => {
                        let msg = e.to_string().to_ascii_lowercase();
                        // Fall back to plaintext ONLY if the server explicitly does not support TLS.
                        if tls_ca_path.is_none()
                            && (msg.contains("doesn't support ssl")
                                || msg.contains("does not support ssl")
                                || msg.contains("tlsnotenabled")
                                || msg.contains("no tls"))
                        {
                            let c =
                                tokio::time::timeout(connect_timeout, Conn::new(build_opts(None)))
                                    .await
                                    .map_err(|_| {
                                        QbError::new(
                                            ErrorCode::TransportFailed,
                                            format!(
                                                "mysql connect timed out after 10s ({host}:{port})"
                                            ),
                                        )
                                    })?
                                    .map_err(|e2| {
                                        classify_mysql_error(&e2, "mysql connect failed", false)
                                    })?;
                            (c, false)
                        } else {
                            return Err(classify_mysql_error(
                                &e,
                                "mysql TLS connect failed",
                                false,
                            ));
                        }
                    }
                }
            }
            TlsMode::Require | TlsMode::VerifyCa | TlsMode::VerifyFull => {
                let ssl = build_ssl_opts(tls_mode, tls_ca_path)?;
                let c = tokio::time::timeout(connect_timeout, Conn::new(build_opts(ssl)))
                    .await
                    .map_err(|_| {
                        QbError::new(
                            ErrorCode::TransportFailed,
                            format!("mysql TLS connect timed out after 10s ({host}:{port})"),
                        )
                    })?
                    .map_err(|e| classify_mysql_error(&e, "mysql TLS connect failed", true))?;
                (c, true)
            }
        };

        let server_version: String = conn
            .query_first("SELECT VERSION()")
            .await
            .map_err(|e| classify_mysql_error(&e, "SELECT VERSION() failed", false))?
            .unwrap_or_else(|| "MySQL".to_owned());

        let resolved_db: String = if let Some(db) = db_opt {
            db
        } else {
            conn.query_first::<Option<String>, _>("SELECT DATABASE()")
                .await
                .ok()
                .flatten()
                .flatten()
                .unwrap_or_default()
        };

        Ok(Self {
            conn: Mutex::new(conn),
            server_version,
            database: resolved_db,
            tls_active,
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
            supports_cancel: false,
        }
    }

    #[must_use]
    pub fn server_version(&self) -> &str {
        &self.server_version
    }

    #[must_use]
    pub fn tls_active(&self) -> bool {
        self.tls_active
    }

    /// List accessible MySQL/MariaDB databases.
    pub async fn list_databases(&self) -> QbResult<Vec<DatabaseInfo>> {
        let mut conn = self.conn.lock().await;
        let rows: Vec<String> = conn
            .query("SHOW DATABASES")
            .await
            .map_err(|e| classify_mysql_error(&e, "SHOW DATABASES failed", false))?;
        let mut out = Vec::with_capacity(rows.len());
        for name in rows {
            out.push(DatabaseInfo {
                is_default: name == self.database,
                name,
                size_bytes: None,
            });
        }
        Ok(out)
    }

    /// Create a new database with optional character set and collation.
    pub async fn create_database(
        &self,
        name: &str,
        encoding: Option<&str>,
        collation: Option<&str>,
    ) -> QbResult<()> {
        let quoted = validate_mysql_identifier(name, "Database name")?;
        let mut sql = format!("CREATE DATABASE {quoted}");
        if let Some(enc) = encoding
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("default"))
        {
            let safe_enc = validate_safe_option_token(enc, "encoding")?;
            sql.push_str(&format!(" CHARACTER SET {safe_enc}"));
        }
        if let Some(col) = collation
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("default"))
        {
            let safe_col = validate_safe_option_token(col, "collation")?;
            sql.push_str(&format!(" COLLATE {safe_col}"));
        }
        let mut conn = self.conn.lock().await;
        conn.query_drop(sql)
            .await
            .map_err(|e| classify_mysql_error(&e, "CREATE DATABASE failed", false))
    }

    /// Introspect tables, columns, primary keys, indexes, foreign keys, views, and routines.
    pub async fn introspect_schema(&self, schema_name: &str) -> QbResult<SchemaInfo> {
        let target_db = if schema_name.trim().is_empty() {
            self.database.as_str()
        } else {
            schema_name.trim()
        };
        if target_db.is_empty() {
            return Ok(SchemaInfo {
                name: String::new(),
                tables: Vec::new(),
                views: Vec::new(),
                functions: Vec::new(),
            });
        }

        let mut conn = self.conn.lock().await;

        type TableRowTuple = (
            String,
            Option<u64>,
            Option<u64>,
            Option<u64>,
            Option<String>,
        );
        type ColumnRowTuple = (
            String,
            String,
            String,
            String,
            Option<String>,
            String,
            Option<String>,
            Option<String>,
        );

        let table_rows: Vec<TableRowTuple> = conn
            .exec(
                "SELECT TABLE_NAME, TABLE_ROWS, DATA_LENGTH, INDEX_LENGTH, TABLE_COMMENT
                 FROM information_schema.TABLES
                 WHERE TABLE_SCHEMA = ? AND TABLE_TYPE = 'BASE TABLE'
                 ORDER BY TABLE_NAME ASC",
                (target_db,),
            )
            .await
            .map_err(|e| classify_mysql_error(&e, "mysql tables introspection failed", false))?;

        let col_rows: Vec<ColumnRowTuple> = conn
            .exec(
                "SELECT TABLE_NAME, COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE,
                        COLUMN_DEFAULT, COLUMN_KEY, EXTRA, COLUMN_COMMENT
                 FROM information_schema.COLUMNS
                 WHERE TABLE_SCHEMA = ?
                 ORDER BY TABLE_NAME ASC, ORDINAL_POSITION ASC",
                (target_db,),
            )
            .await
            .map_err(|e| classify_mysql_error(&e, "mysql columns introspection failed", false))?;

        let mut cols_by_table: BTreeMap<String, Vec<ColumnInfo>> = BTreeMap::new();
        for (tbl, name, data_type, nullable, default_expr, col_key, extra, comment) in col_rows {
            cols_by_table.entry(tbl).or_default().push(ColumnInfo {
                name,
                data_type,
                nullable: nullable.eq_ignore_ascii_case("YES"),
                default_expr,
                is_primary_key: col_key.eq_ignore_ascii_case("PRI"),
                extra: extra.filter(|s| !s.is_empty()),
                comment: comment.filter(|s| !s.is_empty()),
            });
        }

        let idx_rows: Vec<(String, String, i64, String, String)> = conn
            .exec(
                "SELECT TABLE_NAME, INDEX_NAME, NON_UNIQUE, COLUMN_NAME, INDEX_TYPE
                 FROM information_schema.STATISTICS
                 WHERE TABLE_SCHEMA = ?
                 ORDER BY TABLE_NAME ASC, INDEX_NAME ASC, SEQ_IN_INDEX ASC",
                (target_db,),
            )
            .await
            .unwrap_or_default();

        let mut idxs_by_table: BTreeMap<String, BTreeMap<String, IndexInfo>> = BTreeMap::new();
        for (tbl, idx_name, non_unique, col_name, idx_type) in idx_rows {
            let entry = idxs_by_table
                .entry(tbl)
                .or_default()
                .entry(idx_name.clone())
                .or_insert_with(|| IndexInfo {
                    is_primary: idx_name.eq_ignore_ascii_case("PRIMARY"),
                    is_unique: non_unique == 0,
                    name: idx_name,
                    columns: Vec::new(),
                    index_type: idx_type,
                });
            entry.columns.push(col_name);
        }

        let fk_rows: Vec<(String, String, String, String, String, String)> = conn
            .exec(
                "SELECT TABLE_NAME, CONSTRAINT_NAME, COLUMN_NAME,
                        REFERENCED_TABLE_SCHEMA, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME
                 FROM information_schema.KEY_COLUMN_USAGE
                 WHERE TABLE_SCHEMA = ? AND REFERENCED_TABLE_NAME IS NOT NULL
                 ORDER BY TABLE_NAME ASC, CONSTRAINT_NAME ASC, ORDINAL_POSITION ASC",
                (target_db,),
            )
            .await
            .unwrap_or_default();

        let mut fks_by_table: BTreeMap<String, Vec<ForeignKeyInfo>> = BTreeMap::new();
        for (tbl, name, column, ref_schema, ref_table, ref_column) in fk_rows {
            fks_by_table.entry(tbl).or_default().push(ForeignKeyInfo {
                name,
                column,
                ref_schema,
                ref_table,
                ref_column,
                on_delete: None,
                on_update: None,
            });
        }

        let mut tables = Vec::with_capacity(table_rows.len());
        for (name, est_rows, data_len, idx_len, comment) in table_rows {
            let d_bytes = data_len.unwrap_or(0);
            let i_bytes = idx_len.unwrap_or(0);
            let indexes = idxs_by_table
                .remove(&name)
                .map(|m| m.into_values().collect())
                .unwrap_or_default();
            tables.push(TableInfo {
                schema: target_db.to_owned(),
                columns: cols_by_table.remove(&name).unwrap_or_default(),
                indexes,
                foreign_keys: fks_by_table.remove(&name).unwrap_or_default(),
                estimated_rows: est_rows,
                stats: Some(TableStats {
                    data_size_bytes: d_bytes,
                    index_size_bytes: i_bytes,
                    total_size_bytes: d_bytes.saturating_add(i_bytes),
                    comment: comment.filter(|s| !s.is_empty()),
                }),
                name,
            });
        }

        let view_rows: Vec<(String, Option<String>)> = conn
            .exec(
                "SELECT TABLE_NAME, VIEW_DEFINITION
                 FROM information_schema.VIEWS
                 WHERE TABLE_SCHEMA = ?
                 ORDER BY TABLE_NAME ASC",
                (target_db,),
            )
            .await
            .unwrap_or_default();

        let views = view_rows
            .into_iter()
            .map(|(name, definition)| ViewInfo {
                schema: target_db.to_owned(),
                name,
                definition,
            })
            .collect();

        let fn_rows: Vec<(String, String, Option<String>)> = conn
            .exec(
                "SELECT ROUTINE_NAME, ROUTINE_TYPE, DTD_IDENTIFIER
                 FROM information_schema.ROUTINES
                 WHERE ROUTINE_SCHEMA = ?
                 ORDER BY ROUTINE_NAME ASC",
                (target_db,),
            )
            .await
            .unwrap_or_default();

        let functions = fn_rows
            .into_iter()
            .map(|(name, routine_type, ret)| FunctionInfo {
                schema: target_db.to_owned(),
                name,
                arguments: routine_type.to_ascii_lowercase(),
                return_type: ret.unwrap_or_default(),
            })
            .collect();

        Ok(SchemaInfo {
            name: target_db.to_owned(),
            tables,
            views,
            functions,
        })
    }

    /// Execute a single SQL statement returning a typed [`ColumnarResultSet`].
    pub async fn execute_query(
        &self,
        sql: &str,
        max_rows: Option<usize>,
    ) -> QbResult<ColumnarResultSet> {
        let start = Instant::now();
        let mut conn = self.conn.lock().await;
        let mut result = conn
            .query_iter(sql)
            .await
            .map_err(|e| classify_mysql_error(&e, "mysql query failed", false))?;

        let cols_arc = result.columns();
        let col_metas: Vec<ColumnMeta> = cols_arc
            .as_ref()
            .map(|cols| {
                cols.iter()
                    .map(|c| {
                        let ctype = map_mysql_col_type(c.column_type());
                        ColumnMeta {
                            name: c.name_str().into_owned(),
                            type_name: mysql_col_type_name(c.column_type()).to_owned(),
                            col_type: ctype,
                            is_primary_key: c
                                .flags()
                                .contains(mysql_async::consts::ColumnFlags::PRI_KEY_FLAG),
                            foreign_key_table: None,
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();

        if col_metas.is_empty() {
            let affected = result.affected_rows();
            drop(result);
            let mut rs = ColumnarResultSet::new(Vec::new());
            rs.affected_rows = Some(affected);
            rs.execution_time_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
            return Ok(rs);
        }

        let mut rs = ColumnarResultSet::new(col_metas.clone());
        let rows: Vec<mysql_async::Row> = result
            .collect()
            .await
            .map_err(|e| classify_mysql_error(&e, "mysql row fetch failed", false))?;

        for row in rows {
            if let Some(limit) = max_rows
                && rs.row_count >= limit
            {
                rs.truncated = true;
                break;
            }
            let mut cells = Vec::with_capacity(col_metas.len());
            for (idx, meta) in col_metas.iter().enumerate() {
                let cell = row
                    .as_ref(idx)
                    .map(|v| value_to_cell(v, meta.col_type))
                    .unwrap_or(CellValue::Null);
                cells.push(cell);
            }
            rs.push_row(cells);
        }

        rs.execution_time_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
        Ok(rs)
    }

    /// Execute staged mutation SQL atomically in a MySQL transaction.
    pub async fn execute_transaction(&self, statements: &[String]) -> QbResult<u64> {
        let mut conn = self.conn.lock().await;
        let mut tx = conn
            .start_transaction(TxOpts::default())
            .await
            .map_err(|e| classify_mysql_error(&e, "mysql START TRANSACTION failed", false))?;
        let mut total_affected = 0u64;
        for stmt in statements {
            let res = tx.query_iter(stmt).await;
            match res {
                Ok(iter) => {
                    total_affected = total_affected.saturating_add(iter.affected_rows());
                    drop(iter);
                }
                Err(e) => {
                    let _ = tx.rollback().await;
                    return Err(classify_mysql_error(
                        &e,
                        "mysql commit statement failed",
                        false,
                    ));
                }
            }
        }
        tx.commit()
            .await
            .map_err(|e| classify_mysql_error(&e, "mysql COMMIT failed", false))?;
        Ok(total_affected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_mysql_database_identifiers_and_options() {
        assert_eq!(
            validate_mysql_identifier("billing_prod", "Database name").ok(),
            Some("`billing_prod`".to_owned())
        );
        assert_eq!(
            validate_mysql_identifier("app`db", "Database name").ok(),
            Some("`app``db`".to_owned())
        );
        assert!(validate_mysql_identifier("", "Database name").is_err());
        assert!(validate_mysql_identifier("bad\nname", "Database name").is_err());
        assert_eq!(
            validate_safe_option_token("utf8mb4_0900_ai_ci", "collation").ok(),
            Some("utf8mb4_0900_ai_ci".to_owned())
        );
        assert!(validate_safe_option_token("utf8mb4; DROP DATABASE x", "collation").is_err());
    }

    #[test]
    fn builds_ssl_opts_for_all_tls_modes() {
        assert!(
            build_ssl_opts(TlsMode::Disable, None)
                .ok()
                .flatten()
                .is_none()
        );
        assert!(
            build_ssl_opts(TlsMode::Prefer, None)
                .ok()
                .flatten()
                .is_some()
        );
        assert!(
            build_ssl_opts(TlsMode::Require, None)
                .ok()
                .flatten()
                .is_some()
        );
        assert!(
            build_ssl_opts(TlsMode::VerifyCa, None)
                .ok()
                .flatten()
                .is_some()
        );
        assert!(
            build_ssl_opts(TlsMode::VerifyFull, None)
                .ok()
                .flatten()
                .is_some()
        );
        assert!(build_ssl_opts(TlsMode::VerifyCa, Some(Path::new("/nonexistent/ca.pem"))).is_err());
    }
}
