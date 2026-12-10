//! Clean-room C ABI (`window_abi`) bridging `qrybase-core` directly to native
//! Swift/AppKit (`apple/`) and C#/WinUI 3 (`windows/`) shells with zero duplicated logic.

use qb_compare::diff_schemas;
use qb_core::{
    CellValue, ColumnInfo, ColumnMeta, ColumnType, ColumnarResultSet, DatabaseInfo, SafeModeLevel,
    SchemaInfo, TableInfo,
};
use qb_driver_postgres::PostgresDriver;
use qb_driver_redis::{RedisDriver, RespValue};
use qb_driver_sqlite::SqliteDriver;
use qb_export::{ExportFormat, export_result_set};
use qb_foreign_import::{import_connection_url, import_tableplus_plist_xml};
use qb_session::{
    CommitTarget, FilterRule, PendingChangeLedger, PrimaryKeyRef, TableBrowseQuery,
    build_table_browse_query,
};
use qb_sql::{
    SqlDialect, beautify_sql, complete_sql, evaluate_safe_mode, split_statements, tokenize,
};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::ffi::{CStr, CString, c_char};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use tokio::runtime::Runtime;
use zeroize::Zeroize;

static NEXT_HANDLE: AtomicU64 = AtomicU64::new(1);

enum ActiveDriver {
    Sqlite(SqliteDriver),
    Postgres(PostgresDriver),
    Redis(RedisDriver),
}

struct SessionState {
    dialect: SqlDialect,
    database: String,
    active_table: String,
    driver: ActiveDriver,
    ledger: PendingChangeLedger,
    /// Per-table schema column data types (`table_name -> (col_name -> uppercase_type)`) so
    /// shared column names like `users.id TEXT` vs `orders.id INTEGER` never collide.
    table_column_types: HashMap<String, HashMap<String, String>>,
}

impl SessionState {
    fn column_type(&self, col_name: &str) -> Option<&str> {
        if !self.active_table.is_empty()
            && let Some(cols) = self.table_column_types.get(&self.active_table)
            && let Some(ty) = cols.get(col_name)
        {
            return Some(ty.as_str());
        }
        // Fallback only when column type is unambiguous across introspected tables.
        let mut found: Option<&str> = None;
        for cols in self.table_column_types.values() {
            if let Some(ty) = cols.get(col_name) {
                match found {
                    None => found = Some(ty.as_str()),
                    Some(prev) if prev == ty.as_str() => {}
                    Some(_) => return None,
                }
            }
        }
        found
    }
}

static RUNTIME: OnceLock<Runtime> = OnceLock::new();
static SESSIONS: OnceLock<Mutex<HashMap<u64, SessionState>>> = OnceLock::new();
static RESULTS: OnceLock<Mutex<HashMap<u64, ColumnarResultSet>>> = OnceLock::new();
static LAST_ERROR: OnceLock<Mutex<String>> = OnceLock::new();

fn runtime() -> Option<&'static Runtime> {
    if let Some(rt) = RUNTIME.get() {
        return Some(rt);
    }
    if let Ok(rt) = Runtime::new() {
        let _ = RUNTIME.set(rt);
    }
    RUNTIME.get()
}

fn sessions() -> &'static Mutex<HashMap<u64, SessionState>> {
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn results() -> &'static Mutex<HashMap<u64, ColumnarResultSet>> {
    RESULTS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn set_last_error(msg: impl Into<String>) {
    if let Ok(mut guard) = LAST_ERROR.get_or_init(|| Mutex::new(String::new())).lock() {
        *guard = msg.into();
    }
}

fn clear_last_error() {
    set_last_error(String::new());
}

fn c_str_to_rust(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: Caller passes a valid NUL-terminated C string across the C ABI.
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

fn to_c_string(s: String) -> *mut c_char {
    let clean = if s.as_bytes().contains(&0) {
        s.replace('\0', "")
    } else {
        s
    };
    match CString::new(clean) {
        Ok(cs) => cs.into_raw(),
        Err(_) => CString::new("{}").map_or(std::ptr::null_mut(), CString::into_raw),
    }
}

fn json_ok<T: Serialize>(val: &T) -> *mut c_char {
    to_c_string(serde_json::to_string(val).unwrap_or_else(|_| "{}".to_owned()))
}

fn json_err(code: &str, msg: &str) -> *mut c_char {
    set_last_error(msg);
    to_c_string(serde_json::json!({ "error": { "code": code, "message": msg } }).to_string())
}

fn parse_dialect(raw: &str) -> SqlDialect {
    match raw.to_ascii_lowercase().as_str() {
        "mysql" => SqlDialect::Mysql,
        "sqlite" => SqlDialect::Sqlite,
        "duckdb" => SqlDialect::Duckdb,
        "mssql" => SqlDialect::Mssql,
        "clickhouse" => SqlDialect::Clickhouse,
        _ => SqlDialect::Postgres,
    }
}

fn parse_safe_mode(raw: &str) -> SafeModeLevel {
    match raw.to_ascii_lowercase().as_str() {
        "off" => SafeModeLevel::Off,
        "guarded" => SafeModeLevel::Guarded,
        _ => SafeModeLevel::Alert,
    }
}

/// Free any string returned by `qb_*` FFI functions.
///
/// # Safety
/// `ptr` must be NULL or a pointer previously returned by a `qb_*` function and not yet freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_string_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        // SAFETY: `ptr` was created via `CString::into_raw`.
        unsafe {
            let _ = CString::from_raw(ptr);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_core_version() -> *mut c_char {
    to_c_string(env!("CARGO_PKG_VERSION").to_owned())
}

/// Return the most recent error message from `qb_sqlite_open`, `qb_postgres_open`,
/// `qb_redis_open`, or any FFI call. Caller must free with `qb_string_free`.
#[unsafe(no_mangle)]
pub extern "C" fn qb_last_error() -> *mut c_char {
    let msg = LAST_ERROR
        .get_or_init(|| Mutex::new(String::new()))
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    to_c_string(msg)
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_sql_highlight_tokens_json(
    sql: *const c_char,
    dialect: *const c_char,
) -> *mut c_char {
    let s = c_str_to_rust(sql);
    let d = parse_dialect(&c_str_to_rust(dialect));
    let tokens = tokenize(&s, d);
    json_ok(&tokens)
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_sql_split_statements_json(
    sql: *const c_char,
    dialect: *const c_char,
) -> *mut c_char {
    let s = c_str_to_rust(sql);
    let d = parse_dialect(&c_str_to_rust(dialect));
    let stmts = split_statements(&s, d);
    json_ok(&stmts)
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_sql_beautify(sql: *const c_char, dialect: *const c_char) -> *mut c_char {
    let s = c_str_to_rust(sql);
    let d = parse_dialect(&c_str_to_rust(dialect));
    to_c_string(beautify_sql(&s, d))
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_sql_evaluate_safe_mode_json(
    sql: *const c_char,
    level: *const c_char,
    dialect: *const c_char,
) -> *mut c_char {
    let s = c_str_to_rust(sql);
    let l = parse_safe_mode(&c_str_to_rust(level));
    let d = parse_dialect(&c_str_to_rust(dialect));
    let assessment = evaluate_safe_mode(&s, l, d);
    json_ok(&assessment)
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_sql_complete_json(
    sql: *const c_char,
    cursor_byte: usize,
    tables_json: *const c_char,
    dialect: *const c_char,
) -> *mut c_char {
    let s = c_str_to_rust(sql);
    let d = parse_dialect(&c_str_to_rust(dialect));
    let tables: Vec<TableInfo> =
        serde_json::from_str(&c_str_to_rust(tables_json)).unwrap_or_default();
    let items = complete_sql(&s, cursor_byte, &tables, d);
    json_ok(&items)
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_sqlite_open(path: *const c_char) -> u64 {
    clear_last_error();
    let raw = c_str_to_rust(path);
    let drv = if raw.is_empty() || raw == ":memory:" {
        SqliteDriver::open_in_memory()
    } else {
        SqliteDriver::open_file(Path::new(&raw))
    };
    let driver = match drv {
        Ok(d) => d,
        Err(e) => {
            set_last_error(e.message());
            return 0;
        }
    };
    let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut map) = sessions().lock() {
        map.insert(
            handle,
            SessionState {
                dialect: SqlDialect::Sqlite,
                database: if raw.is_empty() || raw == ":memory:" {
                    "main".to_owned()
                } else {
                    Path::new(&raw)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&raw)
                        .to_owned()
                },
                active_table: String::new(),
                driver: ActiveDriver::Sqlite(driver),
                ledger: PendingChangeLedger::new(),
                table_column_types: HashMap::new(),
            },
        );
        handle
    } else {
        set_last_error("session lock poisoned");
        0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_postgres_open(
    host: *const c_char,
    port: u16,
    user: *const c_char,
    password: *const c_char,
    database: *const c_char,
) -> u64 {
    clear_last_error();
    let Some(rt) = runtime() else {
        set_last_error("tokio runtime unavailable");
        return 0;
    };
    let h = c_str_to_rust(host);
    let u = c_str_to_rust(user);
    let mut pw_raw = c_str_to_rust(password);
    let db = c_str_to_rust(database);

    let connect_res = {
        let pw = if pw_raw.is_empty() {
            None
        } else {
            Some(pw_raw.as_str())
        };
        rt.block_on(PostgresDriver::connect_tcp(&h, port, &u, pw, &db))
    };
    pw_raw.zeroize();

    let driver = match connect_res {
        Ok(d) => d,
        Err(e) => {
            set_last_error(e.message());
            return 0;
        }
    };
    let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut map) = sessions().lock() {
        map.insert(
            handle,
            SessionState {
                dialect: SqlDialect::Postgres,
                database: db,
                active_table: String::new(),
                driver: ActiveDriver::Postgres(driver),
                ledger: PendingChangeLedger::new(),
                table_column_types: HashMap::new(),
            },
        );
        handle
    } else {
        set_last_error("session lock poisoned");
        0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_redis_open(host: *const c_char, port: u16, password: *const c_char) -> u64 {
    clear_last_error();
    let Some(rt) = runtime() else {
        set_last_error("tokio runtime unavailable");
        return 0;
    };
    let h = c_str_to_rust(host);
    let mut pw_raw = c_str_to_rust(password);

    let connect_res = {
        let pw = if pw_raw.is_empty() {
            None
        } else {
            Some(pw_raw.as_str())
        };
        rt.block_on(RedisDriver::connect_tcp(&h, port, pw))
    };
    pw_raw.zeroize();

    let driver = match connect_res {
        Ok(d) => d,
        Err(e) => {
            set_last_error(e.message());
            return 0;
        }
    };
    let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut map) = sessions().lock() {
        map.insert(
            handle,
            SessionState {
                dialect: SqlDialect::Postgres,
                database: "db0".to_owned(),
                active_table: "keys".to_owned(),
                driver: ActiveDriver::Redis(driver),
                ledger: PendingChangeLedger::new(),
                table_column_types: HashMap::new(),
            },
        );
        handle
    } else {
        set_last_error("session lock poisoned");
        0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_close(handle: u64) {
    if let Ok(mut map) = sessions().lock() {
        map.remove(&handle);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_list_databases_json(handle: u64) -> *mut c_char {
    let Ok(map) = sessions().lock() else {
        return json_err("internal", "session lock poisoned");
    };
    let Some(sess) = map.get(&handle) else {
        return json_err("not_found", "invalid session handle");
    };
    let res = match &sess.driver {
        ActiveDriver::Sqlite(d) => d.list_databases(),
        ActiveDriver::Postgres(d) => match runtime() {
            Some(rt) => rt.block_on(d.list_databases()),
            None => return json_err("internal", "tokio runtime unavailable"),
        },
        ActiveDriver::Redis(_) => Ok((0..16)
            .map(|i| DatabaseInfo {
                name: format!("db{i}"),
                size_bytes: None,
                is_default: i == 0,
            })
            .collect()),
    };
    match res {
        Ok(dbs) => json_ok(&dbs),
        Err(e) => json_err("query_failed", e.message()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_introspect_schema_json(
    handle: u64,
    schema: *const c_char,
) -> *mut c_char {
    let schema_name = c_str_to_rust(schema);
    let Ok(mut map) = sessions().lock() else {
        return json_err("internal", "session lock poisoned");
    };
    let Some(sess) = map.get_mut(&handle) else {
        return json_err("not_found", "invalid session handle");
    };
    let res = match &sess.driver {
        ActiveDriver::Sqlite(d) => d.introspect_schema(),
        ActiveDriver::Postgres(d) => match runtime() {
            Some(rt) => rt.block_on(d.introspect_schema(if schema_name.is_empty() {
                "public"
            } else {
                &schema_name
            })),
            None => return json_err("internal", "tokio runtime unavailable"),
        },
        ActiveDriver::Redis(_) => Ok(SchemaInfo {
            name: sess.database.clone(),
            tables: vec![TableInfo {
                schema: sess.database.clone(),
                name: "keys".to_owned(),
                estimated_rows: None,
                columns: vec![
                    ColumnInfo {
                        name: "key".to_owned(),
                        data_type: "string".to_owned(),
                        nullable: false,
                        default_expr: None,
                        is_primary_key: true,
                        extra: None,
                        comment: None,
                    },
                    ColumnInfo {
                        name: "type".to_owned(),
                        data_type: "string".to_owned(),
                        nullable: false,
                        default_expr: None,
                        is_primary_key: false,
                        extra: None,
                        comment: None,
                    },
                    ColumnInfo {
                        name: "ttl".to_owned(),
                        data_type: "int64".to_owned(),
                        nullable: false,
                        default_expr: None,
                        is_primary_key: false,
                        extra: None,
                        comment: None,
                    },
                ],
                indexes: Vec::new(),
                foreign_keys: Vec::new(),
                stats: None,
            }],
            views: Vec::new(),
            functions: Vec::new(),
        }),
    };
    match res {
        Ok(info) => {
            sess.table_column_types.clear();
            for tbl in &info.tables {
                let mut cols = HashMap::new();
                for col in &tbl.columns {
                    cols.insert(col.name.clone(), col.data_type.to_ascii_uppercase());
                }
                sess.table_column_types.insert(tbl.name.clone(), cols);
            }
            json_ok(&info)
        }
        Err(e) => json_err("introspect_failed", e.message()),
    }
}

#[derive(Serialize)]
struct ExecuteResultEnvelope {
    result_handle: u64,
    columns: Vec<qb_core::ColumnMeta>,
    row_count: usize,
    affected_rows: Option<u64>,
    execution_time_ms: u64,
    truncated: bool,
}

fn parse_redis_args(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut in_token = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        match quote {
            Some(q) => {
                if ch == '\\'
                    && let Some(&next) = chars.peek()
                    && (next == q || next == '\\')
                {
                    current.push(next);
                    chars.next();
                    continue;
                }
                if ch == q {
                    quote = None;
                } else {
                    current.push(ch);
                }
            }
            None => {
                if ch == '"' || ch == '\'' {
                    quote = Some(ch);
                    in_token = true;
                } else if ch.is_whitespace() {
                    if in_token {
                        args.push(std::mem::take(&mut current));
                        in_token = false;
                    }
                } else {
                    current.push(ch);
                    in_token = true;
                }
            }
        }
    }
    if in_token {
        args.push(current);
    }
    args
}

fn execute_redis_text(
    drv: &mut RedisDriver,
    text: &str,
    max_rows: usize,
) -> qb_core::QbResult<ColumnarResultSet> {
    let Some(rt) = runtime() else {
        return Err(qb_core::QbError::new(
            qb_core::ErrorCode::Internal,
            "tokio runtime unavailable",
        ));
    };
    let trimmed = text.trim();
    let upper = trimmed.to_ascii_uppercase();
    // Intercept only GUI table-browse queries (`SELECT * FROM "keys"...`), NOT Redis `SELECT <db_index>`!
    if trimmed.is_empty() || upper.starts_with("SELECT * FROM") {
        return rt.block_on(drv.scan_keys("*", max_rows.clamp(1, 500)));
    }
    let owned_parts = parse_redis_args(trimmed);
    let parts: Vec<&str> = owned_parts.iter().map(String::as_str).collect();
    if parts.is_empty() {
        return rt.block_on(drv.scan_keys("*", max_rows.clamp(1, 500)));
    }
    let resp = rt.block_on(drv.command(&parts))?;
    let mut rs = ColumnarResultSet::new(vec![ColumnMeta {
        name: "response".to_owned(),
        type_name: "text".to_owned(),
        col_type: ColumnType::Text,
        is_primary_key: false,
        foreign_key_table: None,
    }]);
    match resp {
        RespValue::Array(items) => {
            for item in items {
                rs.push_row(vec![CellValue::Text(format_resp_value(&item))]);
            }
        }
        other => rs.push_row(vec![CellValue::Text(format_resp_value(&other))]),
    }
    Ok(rs)
}

fn format_resp_value(v: &RespValue) -> String {
    match v {
        RespValue::Simple(s) => s.clone(),
        RespValue::Error(e) => format!("ERR: {e}"),
        RespValue::Integer(i) => i.to_string(),
        RespValue::Bulk(Some(b)) => String::from_utf8_lossy(b).into_owned(),
        RespValue::Bulk(None) => "(nil)".to_owned(),
        RespValue::Array(items) => items
            .iter()
            .map(format_resp_value)
            .collect::<Vec<_>>()
            .join(", "),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_execute_query_json(
    handle: u64,
    sql: *const c_char,
    max_rows: usize,
) -> *mut c_char {
    let sql_str = c_str_to_rust(sql);
    let limit = if max_rows == 0 { None } else { Some(max_rows) };

    let Ok(mut map) = sessions().lock() else {
        return json_err("internal", "session lock poisoned");
    };
    let Some(sess) = map.get_mut(&handle) else {
        return json_err("not_found", "invalid session handle");
    };

    let dialect = sess.dialect;
    let mut selected_redis_db: Option<String> = None;
    let res = match &mut sess.driver {
        ActiveDriver::Redis(d) => {
            let r = execute_redis_text(d, &sql_str, max_rows.max(100));
            if r.is_ok() {
                let parts = parse_redis_args(sql_str.trim());
                if parts.len() == 2
                    && parts[0].eq_ignore_ascii_case("SELECT")
                    && let Ok(db_idx) = parts[1].parse::<u32>()
                {
                    selected_redis_db = Some(format!("db{db_idx}"));
                }
            }
            r
        }
        ActiveDriver::Sqlite(d) => {
            let stmts = split_statements(&sql_str, dialect);
            if stmts.is_empty() {
                Ok(ColumnarResultSet::new(Vec::new()))
            } else if stmts.len() == 1 {
                d.execute_query(&stmts[0].text, limit)
            } else {
                let mut last_rs = ColumnarResultSet::new(Vec::new());
                let mut total_affected = 0u64;
                let mut total_ms = 0u64;
                let mut err_out = None;
                for stmt in &stmts {
                    match d.execute_query(&stmt.text, limit) {
                        Ok(rs) => {
                            total_affected += rs.affected_rows.unwrap_or(0);
                            total_ms += rs.execution_time_ms;
                            last_rs = rs;
                        }
                        Err(e) => {
                            err_out = Some(e);
                            break;
                        }
                    }
                }
                if let Some(e) = err_out {
                    Err(e)
                } else {
                    last_rs.execution_time_ms = total_ms;
                    if last_rs.columns.is_empty() {
                        last_rs.affected_rows = Some(total_affected);
                    }
                    Ok(last_rs)
                }
            }
        }
        ActiveDriver::Postgres(d) => match runtime() {
            Some(rt) => {
                let stmts = split_statements(&sql_str, dialect);
                if stmts.is_empty() {
                    Ok(ColumnarResultSet::new(Vec::new()))
                } else if stmts.len() == 1 {
                    rt.block_on(d.execute_query(&stmts[0].text, limit))
                } else {
                    let mut last_rs = ColumnarResultSet::new(Vec::new());
                    let mut total_affected = 0u64;
                    let mut total_ms = 0u64;
                    let mut err_out = None;
                    for stmt in &stmts {
                        match rt.block_on(d.execute_query(&stmt.text, limit)) {
                            Ok(rs) => {
                                total_affected += rs.affected_rows.unwrap_or(0);
                                total_ms += rs.execution_time_ms;
                                last_rs = rs;
                            }
                            Err(e) => {
                                err_out = Some(e);
                                break;
                            }
                        }
                    }
                    if let Some(e) = err_out {
                        Err(e)
                    } else {
                        last_rs.execution_time_ms = total_ms;
                        if last_rs.columns.is_empty() {
                            last_rs.affected_rows = Some(total_affected);
                        }
                        Ok(last_rs)
                    }
                }
            }
            None => return json_err("internal", "tokio runtime unavailable"),
        },
    };

    if let Some(new_db) = selected_redis_db {
        sess.database = new_db;
    }

    match res {
        Ok(rs) => {
            let result_handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
            let env = ExecuteResultEnvelope {
                result_handle,
                columns: rs.columns.clone(),
                row_count: rs.row_count,
                affected_rows: rs.affected_rows,
                execution_time_ms: rs.execution_time_ms,
                truncated: rs.truncated,
            };
            let Ok(mut rmap) = results().lock() else {
                return json_err("internal", "results lock poisoned");
            };
            rmap.insert(result_handle, rs);
            json_ok(&env)
        }
        Err(e) => json_err("query_failed", e.message()),
    }
}

/// Build a dialect-safe paginated table browse query via `qb_session::build_table_browse_query`.
#[unsafe(no_mangle)]
pub extern "C" fn qb_session_build_browse_sql_json(
    handle: u64,
    schema: *const c_char,
    table: *const c_char,
    filters_json: *const c_char,
    raw_where: *const c_char,
    order_col: *const c_char,
    order_desc: i32,
    limit: usize,
    offset: usize,
) -> *mut c_char {
    let Ok(mut map) = sessions().lock() else {
        return json_err("internal", "session lock poisoned");
    };
    let Some(sess) = map.get_mut(&handle) else {
        return json_err("not_found", "invalid session handle");
    };
    let sc = c_str_to_rust(schema);
    let tbl = c_str_to_rust(table);
    sess.active_table = tbl.clone();
    let filters: Vec<FilterRule> =
        serde_json::from_str(&c_str_to_rust(filters_json)).unwrap_or_default();
    let rw = c_str_to_rust(raw_where);
    let oc = c_str_to_rust(order_col);
    let sql = build_table_browse_query(&TableBrowseQuery {
        schema: if sc.is_empty() { None } else { Some(&sc) },
        table: &tbl,
        filters: &filters,
        raw_where: if rw.trim().is_empty() {
            None
        } else {
            Some(&rw)
        },
        order_by: if oc.trim().is_empty() {
            None
        } else {
            Some((&oc, order_desc != 0))
        },
        limit: if limit == 0 { 500 } else { limit },
        offset,
        dialect: sess.dialect,
    });
    json_ok(&serde_json::json!({ "sql": sql }))
}

/// Virtual viewport fetch (`window_abi`) returning only visible rows for 120 FPS native grids.
#[unsafe(no_mangle)]
pub extern "C" fn qb_cursor_fetch_viewport_json(
    result_handle: u64,
    row_start: usize,
    row_count: usize,
) -> *mut c_char {
    let Ok(rmap) = results().lock() else {
        return json_err("internal", "results lock poisoned");
    };
    let Some(rs) = rmap.get(&result_handle) else {
        return json_err("not_found", "invalid result handle");
    };
    let end = (row_start.saturating_add(row_count)).min(rs.row_count);
    let mut rows = Vec::with_capacity(end.saturating_sub(row_start));
    for r in row_start..end {
        let mut cells = Vec::with_capacity(rs.columns.len());
        for c in 0..rs.columns.len() {
            let cell = rs.cell(r, c).unwrap_or(CellValue::Null);
            cells.push(serde_json::json!({
                "null": cell.is_null(),
                "text": cell.display_text(),
            }));
        }
        rows.push(cells);
    }
    json_ok(&serde_json::json!({
        "row_start": row_start,
        "total_rows": rs.row_count,
        "rows": rows,
    }))
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_cursor_free(result_handle: u64) {
    if let Ok(mut rmap) = results().lock() {
        rmap.remove(&result_handle);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_stage_edit_json(
    handle: u64,
    pk_col: *const c_char,
    pk_val: *const c_char,
    col: *const c_char,
    old_val: *const c_char,
    new_val: *const c_char,
) -> *mut c_char {
    let Ok(mut map) = sessions().lock() else {
        return json_err("internal", "session lock poisoned");
    };
    let Some(sess) = map.get_mut(&handle) else {
        return json_err("not_found", "invalid session handle");
    };
    let pk_c = c_str_to_rust(pk_col);
    let col_name = c_str_to_rust(col);
    let pk_type = sess.column_type(&pk_c).map(str::to_owned);
    let col_type = sess.column_type(&col_name).map(str::to_owned);

    let pk_v = parse_typed_cell(&c_str_to_rust(pk_val), pk_type.as_deref());
    let pk = PrimaryKeyRef::single(&pk_c, &pk_v);
    sess.ledger.stage_edit(
        pk,
        vec![(pk_c, pk_v)],
        col_name,
        parse_typed_cell(&c_str_to_rust(old_val), col_type.as_deref()),
        parse_typed_cell(&c_str_to_rust(new_val), col_type.as_deref()),
    );
    json_ok(&sess.ledger.staged_snapshot())
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_stage_insert_json(
    handle: u64,
    temp_id: *const c_char,
    values_json: *const c_char,
) -> *mut c_char {
    let Ok(mut map) = sessions().lock() else {
        return json_err("internal", "session lock poisoned");
    };
    let Some(sess) = map.get_mut(&handle) else {
        return json_err("not_found", "invalid session handle");
    };
    let raw_map: BTreeMap<String, Option<String>> =
        match serde_json::from_str(&c_str_to_rust(values_json)) {
            Ok(m) => m,
            Err(e) => return json_err("invalid_argument", &format!("invalid insert values: {e}")),
        };
    let mut row = BTreeMap::new();
    for (k, v_opt) in raw_map {
        let col_type = sess.column_type(&k).map(str::to_owned);
        let cell = match v_opt {
            None => CellValue::Null,
            Some(raw) => parse_typed_cell(&raw, col_type.as_deref()),
        };
        row.insert(k, cell);
    }
    sess.ledger.stage_insert(c_str_to_rust(temp_id), row);
    json_ok(&sess.ledger.staged_snapshot())
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_stage_delete_json(
    handle: u64,
    pk_col: *const c_char,
    pk_val: *const c_char,
    original_row_json: *const c_char,
) -> *mut c_char {
    let Ok(mut map) = sessions().lock() else {
        return json_err("internal", "session lock poisoned");
    };
    let Some(sess) = map.get_mut(&handle) else {
        return json_err("not_found", "invalid session handle");
    };
    let pk_c = c_str_to_rust(pk_col);
    let pk_type = sess.column_type(&pk_c).map(str::to_owned);
    let pk_v = parse_typed_cell(&c_str_to_rust(pk_val), pk_type.as_deref());
    let pk = PrimaryKeyRef::single(&pk_c, &pk_v);

    let orig_raw: BTreeMap<String, Option<String>> =
        serde_json::from_str(&c_str_to_rust(original_row_json)).unwrap_or_default();
    let mut orig = BTreeMap::new();
    for (k, v_opt) in orig_raw {
        let col_type = sess.column_type(&k).map(str::to_owned);
        let cell = match v_opt {
            None => CellValue::Null,
            Some(raw) => parse_typed_cell(&raw, col_type.as_deref()),
        };
        orig.insert(k, cell);
    }
    sess.ledger.stage_delete(pk, vec![(pk_c, pk_v)], orig);
    json_ok(&sess.ledger.staged_snapshot())
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_undo_json(handle: u64) -> *mut c_char {
    let Ok(mut map) = sessions().lock() else {
        return json_err("internal", "session lock poisoned");
    };
    let Some(sess) = map.get_mut(&handle) else {
        return json_err("not_found", "invalid session handle");
    };
    let _ = sess.ledger.undo();
    json_ok(&sess.ledger.staged_snapshot())
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_redo_json(handle: u64) -> *mut c_char {
    let Ok(mut map) = sessions().lock() else {
        return json_err("internal", "session lock poisoned");
    };
    let Some(sess) = map.get_mut(&handle) else {
        return json_err("not_found", "invalid session handle");
    };
    let _ = sess.ledger.redo();
    json_ok(&sess.ledger.staged_snapshot())
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_staged_snapshot_json(handle: u64) -> *mut c_char {
    let Ok(map) = sessions().lock() else {
        return json_err("internal", "session lock poisoned");
    };
    let Some(sess) = map.get(&handle) else {
        return json_err("not_found", "invalid session handle");
    };
    json_ok(&sess.ledger.staged_snapshot())
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_preview_sql_json(
    handle: u64,
    schema: *const c_char,
    table: *const c_char,
    safe_mode: *const c_char,
) -> *mut c_char {
    let Ok(mut map) = sessions().lock() else {
        return json_err("internal", "session lock poisoned");
    };
    let Some(sess) = map.get_mut(&handle) else {
        return json_err("not_found", "invalid session handle");
    };
    let sc = c_str_to_rust(schema);
    let tbl = c_str_to_rust(table);
    sess.active_table = tbl.clone();
    let plan = sess.ledger.build_commit_plan(
        CommitTarget {
            connection_id: "ffi-session",
            database_name: &sess.database,
            schema: if sc.is_empty() { None } else { Some(&sc) },
            table: &tbl,
            dialect: sess.dialect,
            safe_mode: parse_safe_mode(&c_str_to_rust(safe_mode)),
        },
        0,
    );
    json_ok(&plan)
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_commit_staged_json(
    handle: u64,
    schema: *const c_char,
    table: *const c_char,
) -> *mut c_char {
    let Ok(mut map) = sessions().lock() else {
        return json_err("internal", "session lock poisoned");
    };
    let Some(sess) = map.get_mut(&handle) else {
        return json_err("not_found", "invalid session handle");
    };
    let sc = c_str_to_rust(schema);
    let tbl = c_str_to_rust(table);
    let plan = sess.ledger.build_commit_plan(
        CommitTarget {
            connection_id: "ffi-session",
            database_name: &sess.database,
            schema: if sc.is_empty() { None } else { Some(&sc) },
            table: &tbl,
            dialect: sess.dialect,
            safe_mode: SafeModeLevel::Off,
        },
        0,
    );
    if plan.statements.is_empty() {
        return json_ok(&serde_json::json!({ "committed_statements": 0, "affected_rows": 0 }));
    }
    let exec_res = match &mut sess.driver {
        ActiveDriver::Sqlite(d) => d.execute_transaction(&plan.statements),
        ActiveDriver::Postgres(d) => match runtime() {
            Some(rt) => rt.block_on(d.execute_transaction(&plan.statements)),
            None => return json_err("internal", "tokio runtime unavailable"),
        },
        ActiveDriver::Redis(_) => {
            return json_err(
                "unsupported",
                "SQL transactional commits are not supported on Redis key-value sessions",
            );
        }
    };
    match exec_res {
        Ok(affected) => {
            sess.ledger.discard_all();
            json_ok(
                &serde_json::json!({ "committed_statements": plan.statements.len(), "affected_rows": affected }),
            )
        }
        Err(e) => json_err("commit_failed", e.message()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_discard_staged(handle: u64) {
    if let Ok(mut map) = sessions().lock()
        && let Some(sess) = map.get_mut(&handle)
    {
        sess.ledger.discard_all();
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_export_result(
    result_handle: u64,
    format: *const c_char,
    table: *const c_char,
    dialect: *const c_char,
) -> *mut c_char {
    let Ok(rmap) = results().lock() else {
        return json_err("internal", "results lock poisoned");
    };
    let Some(rs) = rmap.get(&result_handle) else {
        return json_err("not_found", "invalid result handle");
    };
    let fmt = match c_str_to_rust(format).to_ascii_lowercase().as_str() {
        "csv" => ExportFormat::Csv,
        "tsv" => ExportFormat::Tsv,
        "json" => ExportFormat::Json,
        "jsonl" => ExportFormat::Jsonl,
        "sql" => ExportFormat::SqlInsert,
        "html" => ExportFormat::Html,
        _ => ExportFormat::Markdown,
    };
    let mut out = Vec::new();
    match export_result_set(
        rs,
        fmt,
        &c_str_to_rust(table),
        parse_dialect(&c_str_to_rust(dialect)),
        &mut out,
    ) {
        Ok(()) => to_c_string(String::from_utf8_lossy(&out).into_owned()),
        Err(e) => json_err("export_failed", e.message()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_import_tableplus_plist_json(xml: *const c_char) -> *mut c_char {
    match import_tableplus_plist_xml(&c_str_to_rust(xml)) {
        Ok(conns) => json_ok(&conns),
        Err(e) => json_err("import_failed", e.message()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_import_connection_url_json(
    url: *const c_char,
    name: *const c_char,
) -> *mut c_char {
    let n = c_str_to_rust(name);
    let opt = if n.trim().is_empty() {
        None
    } else {
        Some(n.as_str())
    };
    match import_connection_url(&c_str_to_rust(url), opt) {
        Ok(conn) => json_ok(&conn),
        Err(e) => json_err("import_failed", e.message()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_compare_schemas_json(
    source_json: *const c_char,
    target_json: *const c_char,
    dialect: *const c_char,
) -> *mut c_char {
    let src: Vec<TableInfo> = serde_json::from_str(&c_str_to_rust(source_json)).unwrap_or_default();
    let dst: Vec<TableInfo> = serde_json::from_str(&c_str_to_rust(target_json)).unwrap_or_default();
    let plan = diff_schemas(&src, &dst, parse_dialect(&c_str_to_rust(dialect)));
    json_ok(&plan)
}

fn is_integer_sql_type(ty: &str) -> bool {
    let base = ty.split(['(', ' ']).next().unwrap_or("").trim();
    matches!(
        base,
        "INT"
            | "INT2"
            | "INT4"
            | "INT8"
            | "INTEGER"
            | "BIGINT"
            | "SMALLINT"
            | "TINYINT"
            | "MEDIUMINT"
            | "SERIAL"
            | "BIGSERIAL"
            | "SMALLSERIAL"
    )
}

/// Convert a string cell input to a typed `CellValue` honoring introspected schema column types.
/// Never strips leading zeros or coerces string/UUID/TEXT/INTERVAL/POINT columns to integers,
/// and preserves exact arbitrary-precision values for `NUMERIC`/`DECIMAL`.
fn parse_typed_cell(raw: &str, col_type: Option<&str>) -> CellValue {
    if raw == "NULL" {
        return CellValue::Null;
    }
    if let Some(ty) = col_type {
        if is_integer_sql_type(ty) {
            if let Ok(i) = raw.parse::<i64>() {
                return CellValue::Int64(i);
            }
        } else if ty.contains("NUMERIC") || ty.contains("DECIMAL") {
            return CellValue::Decimal(raw.to_owned());
        } else if ty.contains("REAL") || ty.contains("FLOAT") || ty.contains("DOUBLE") {
            if let Ok(f) = raw.parse::<f64>()
                && f.is_finite()
            {
                return CellValue::Float64(f);
            }
        } else if ty.contains("BOOL") {
            match raw.to_ascii_lowercase().as_str() {
                "true" | "1" | "t" => return CellValue::Bool(true),
                "false" | "0" | "f" => return CellValue::Bool(false),
                _ => {}
            }
        } else {
            // TEXT, VARCHAR, CHAR, UUID, TIMESTAMP, INTERVAL, POINT, JSON, etc. stay exact strings.
            return CellValue::Text(raw.to_owned());
        }
    }

    // Fallback when schema has not been introspected yet: avoid stripping leading zeroes like "01234".
    let has_leading_zero = raw.len() > 1 && raw.starts_with('0');
    if !has_leading_zero && let Ok(i) = raw.parse::<i64>() {
        return CellValue::Int64(i);
    }
    CellValue::Text(raw.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_sqlite_lifecycle_insert_delete_undo_redo_and_browse_sql()
    -> Result<(), Box<dyn std::error::Error>> {
        let mem = CString::new(":memory:")?;
        let h = qb_sqlite_open(mem.as_ptr());
        assert_ne!(h, 0);

        // Multi-statement script execution
        let script = CString::new(
            "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT, zip TEXT, role TEXT);
             INSERT INTO users VALUES (1, 'Maya Lin', '01234', 'member');",
        )?;
        let p = qb_session_execute_query_json(h, script.as_ptr(), 100);
        unsafe { qb_string_free(p) };

        // Introspect schema so column_types caches zip=TEXT and id=INTEGER
        let empty = CString::new("")?;
        let intro = qb_session_introspect_schema_json(h, empty.as_ptr());
        unsafe { qb_string_free(intro) };

        // Stage edit preserving leading zero on TEXT column `zip`
        let pk_col = CString::new("id")?;
        let pk_val = CString::new("1")?;
        let col = CString::new("zip")?;
        let old_v = CString::new("01234")?;
        let new_v = CString::new("02138")?;
        let st = qb_session_stage_edit_json(
            h,
            pk_col.as_ptr(),
            pk_val.as_ptr(),
            col.as_ptr(),
            old_v.as_ptr(),
            new_v.as_ptr(),
        );
        let st_str = c_str_to_rust(st);
        assert!(st_str.contains("\"pending_count\":1"));
        unsafe { qb_string_free(st) };

        let tbl = CString::new("users")?;
        let alert = CString::new("alert")?;
        let prev = qb_session_preview_sql_json(h, empty.as_ptr(), tbl.as_ptr(), alert.as_ptr());
        let prev_str = c_str_to_rust(prev);
        assert!(
            prev_str.contains("'02138'"),
            "expected quoted zip '02138', got {prev_str}"
        );
        unsafe { qb_string_free(prev) };

        // Stage insert + undo + redo
        let tid = CString::new("tmp-1")?;
        let ins_vals = CString::new(r#"{"id":"2","name":"Liam","zip":"09999","role":"admin"}"#)?;
        let st_ins = qb_session_stage_insert_json(h, tid.as_ptr(), ins_vals.as_ptr());
        assert!(c_str_to_rust(st_ins).contains("\"pending_count\":2"));
        unsafe { qb_string_free(st_ins) };

        let undo_p = qb_session_undo_json(h);
        assert!(c_str_to_rust(undo_p).contains("\"pending_count\":1"));
        unsafe { qb_string_free(undo_p) };

        let redo_p = qb_session_redo_json(h);
        assert!(c_str_to_rust(redo_p).contains("\"pending_count\":2"));
        unsafe { qb_string_free(redo_p) };

        // Commit both edit & insert atomically
        let commit_p = qb_session_commit_staged_json(h, empty.as_ptr(), tbl.as_ptr());
        let commit_str = c_str_to_rust(commit_p);
        assert!(commit_str.contains("\"affected_rows\":2"));
        unsafe { qb_string_free(commit_p) };

        // Stage delete & commit
        let pk2 = CString::new("2")?;
        let orig2 = CString::new(r#"{"id":"2","name":"Liam","zip":"09999","role":"admin"}"#)?;
        let del_p = qb_session_stage_delete_json(h, pk_col.as_ptr(), pk2.as_ptr(), orig2.as_ptr());
        assert!(c_str_to_rust(del_p).contains("\"pending_count\":1"));
        unsafe { qb_string_free(del_p) };

        let commit_del = qb_session_commit_staged_json(h, empty.as_ptr(), tbl.as_ptr());
        assert!(c_str_to_rust(commit_del).contains("\"affected_rows\":1"));
        unsafe { qb_string_free(commit_del) };

        // Build browse SQL via qb_session
        let filters =
            CString::new(r#"[{"column":"zip","op":"contains","value":"021","join_or":false}]"#)?;
        let order_col = CString::new("id")?;
        let browse_p = qb_session_build_browse_sql_json(
            h,
            empty.as_ptr(),
            tbl.as_ptr(),
            filters.as_ptr(),
            empty.as_ptr(),
            order_col.as_ptr(),
            1,
            50,
            0,
        );
        let browse_str = c_str_to_rust(browse_p);
        assert!(browse_str.contains("ORDER BY \\\"id\\\" DESC LIMIT 50 OFFSET 0"));
        unsafe { qb_string_free(browse_p) };

        // Verify qb_last_error captures bad open diagnostics
        let bad_host = CString::new("127.0.0.1")?;
        let bad_user = CString::new("nobody")?;
        let bad_db = CString::new("missing")?;
        let bad_h = qb_postgres_open(
            bad_host.as_ptr(),
            1,
            bad_user.as_ptr(),
            empty.as_ptr(),
            bad_db.as_ptr(),
        );
        assert_eq!(bad_h, 0);
        let err_p = qb_last_error();
        assert!(!c_str_to_rust(err_p).is_empty());
        unsafe { qb_string_free(err_p) };

        qb_session_close(h);
        Ok(())
    }

    #[test]
    fn parse_typed_cell_preserves_numeric_precision_and_non_integer_types() {
        assert_eq!(
            parse_typed_cell("12345678901234567890.01", Some("NUMERIC(22,2)")),
            CellValue::Decimal("12345678901234567890.01".to_owned())
        );
        // INTERVAL and POINT contain "INT" substring but MUST stay Text!
        assert_eq!(
            parse_typed_cell("42", Some("INTERVAL")),
            CellValue::Text("42".to_owned())
        );
        assert_eq!(
            parse_typed_cell("(1,2)", Some("POINT")),
            CellValue::Text("(1,2)".to_owned())
        );
        assert_eq!(parse_typed_cell("42", Some("INT4")), CellValue::Int64(42));
        // Embedded NUL byte must not corrupt C string JSON return.
        let p = to_c_string("{\"ok\":\"a\0b\"}".to_owned());
        assert_eq!(c_str_to_rust(p), "{\"ok\":\"ab\"}");
        unsafe { qb_string_free(p) };
    }
}
