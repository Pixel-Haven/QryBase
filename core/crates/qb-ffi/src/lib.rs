//! Clean-room C ABI (`window_abi`) bridging `qrybase-core` directly to native
//! Swift/AppKit (`apple/`) and C#/WinUI 3 (`windows/`) shells with zero duplicated logic.

use qb_compare::diff_schemas;
use qb_core::{CellValue, ColumnarResultSet, SafeModeLevel, TableInfo};
use qb_driver_postgres::PostgresDriver;
use qb_driver_sqlite::SqliteDriver;
use qb_export::{ExportFormat, export_result_set};
use qb_foreign_import::import_tableplus_plist_xml;
use qb_session::{CommitTarget, PendingChangeLedger, PrimaryKeyRef};
use qb_sql::{
    SqlDialect, beautify_sql, complete_sql, evaluate_safe_mode, split_statements, tokenize,
};
use serde::Serialize;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use tokio::runtime::Runtime;

static NEXT_HANDLE: AtomicU64 = AtomicU64::new(1);

enum ActiveDriver {
    Sqlite(SqliteDriver),
    Postgres(PostgresDriver),
}

struct SessionState {
    dialect: SqlDialect,
    database: String,
    driver: ActiveDriver,
    ledger: PendingChangeLedger,
}

static RUNTIME: OnceLock<Runtime> = OnceLock::new();
static SESSIONS: OnceLock<Mutex<HashMap<u64, SessionState>>> = OnceLock::new();
static RESULTS: OnceLock<Mutex<HashMap<u64, ColumnarResultSet>>> = OnceLock::new();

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
    match CString::new(s) {
        Ok(cs) => cs.into_raw(),
        Err(_) => CString::new("{}").map_or(std::ptr::null_mut(), CString::into_raw),
    }
}

fn json_ok<T: Serialize>(val: &T) -> *mut c_char {
    to_c_string(serde_json::to_string(val).unwrap_or_else(|_| "{}".to_owned()))
}

fn json_err(code: &str, msg: &str) -> *mut c_char {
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
    let raw = c_str_to_rust(path);
    let drv = if raw.is_empty() || raw == ":memory:" {
        SqliteDriver::open_in_memory()
    } else {
        SqliteDriver::open_file(Path::new(&raw))
    };
    let Ok(driver) = drv else {
        return 0;
    };
    let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut map) = sessions().lock() {
        map.insert(
            handle,
            SessionState {
                dialect: SqlDialect::Sqlite,
                database: if raw.is_empty() {
                    "main".to_owned()
                } else {
                    raw
                },
                driver: ActiveDriver::Sqlite(driver),
                ledger: PendingChangeLedger::new(),
            },
        );
        handle
    } else {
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
    let Some(rt) = runtime() else {
        return 0;
    };
    let h = c_str_to_rust(host);
    let u = c_str_to_rust(user);
    let pw_raw = c_str_to_rust(password);
    let pw = if pw_raw.is_empty() {
        None
    } else {
        Some(pw_raw.as_str())
    };
    let db = c_str_to_rust(database);

    let Ok(driver) = rt.block_on(PostgresDriver::connect_tcp(&h, port, &u, pw, &db)) else {
        return 0;
    };
    let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut map) = sessions().lock() {
        map.insert(
            handle,
            SessionState {
                dialect: SqlDialect::Postgres,
                database: db,
                driver: ActiveDriver::Postgres(driver),
                ledger: PendingChangeLedger::new(),
            },
        );
        handle
    } else {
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
    let Ok(map) = sessions().lock() else {
        return json_err("internal", "session lock poisoned");
    };
    let Some(sess) = map.get(&handle) else {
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
    };
    match res {
        Ok(info) => json_ok(&info),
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

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_execute_query_json(
    handle: u64,
    sql: *const c_char,
    max_rows: usize,
) -> *mut c_char {
    let sql_str = c_str_to_rust(sql);
    let limit = if max_rows == 0 { None } else { Some(max_rows) };

    let Ok(map) = sessions().lock() else {
        return json_err("internal", "session lock poisoned");
    };
    let Some(sess) = map.get(&handle) else {
        return json_err("not_found", "invalid session handle");
    };

    let res = match &sess.driver {
        ActiveDriver::Sqlite(d) => d.execute_query(&sql_str, limit),
        ActiveDriver::Postgres(d) => match runtime() {
            Some(rt) => rt.block_on(d.execute_query(&sql_str, limit)),
            None => return json_err("internal", "tokio runtime unavailable"),
        },
    };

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
            if let Ok(mut rmap) = results().lock() {
                rmap.insert(result_handle, rs);
            }
            json_ok(&env)
        }
        Err(e) => json_err("query_failed", e.message()),
    }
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
    let pk_v = parse_simple_cell(&c_str_to_rust(pk_val));
    let pk = PrimaryKeyRef::single(&pk_c, &pk_v);
    sess.ledger.stage_edit(
        pk,
        vec![(pk_c, pk_v)],
        c_str_to_rust(col),
        parse_simple_cell(&c_str_to_rust(old_val)),
        parse_simple_cell(&c_str_to_rust(new_val)),
    );
    json_ok(&serde_json::json!({ "pending_count": sess.ledger.pending_count() }))
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_preview_sql_json(
    handle: u64,
    schema: *const c_char,
    table: *const c_char,
    safe_mode: *const c_char,
) -> *mut c_char {
    let Ok(map) = sessions().lock() else {
        return json_err("internal", "session lock poisoned");
    };
    let Some(sess) = map.get(&handle) else {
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
    let exec_res = match &mut sess.driver {
        ActiveDriver::Sqlite(d) => d.execute_transaction(&plan.statements),
        ActiveDriver::Postgres(d) => match runtime() {
            Some(rt) => rt.block_on(d.execute_transaction(&plan.statements)),
            None => return json_err("internal", "tokio runtime unavailable"),
        },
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

fn parse_simple_cell(raw: &str) -> CellValue {
    if raw == "NULL" {
        CellValue::Null
    } else if let Ok(i) = raw.parse::<i64>() {
        CellValue::Int64(i)
    } else {
        CellValue::Text(raw.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_sqlite_lifecycle_viewport_and_staged_commit() {
        let mem = CString::new(":memory:").unwrap();
        let h = qb_sqlite_open(mem.as_ptr());
        assert_ne!(h, 0);

        let create =
            CString::new("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT, role TEXT)")
                .unwrap();
        let p = qb_session_execute_query_json(h, create.as_ptr(), 100);
        unsafe { qb_string_free(p) };

        let ins = CString::new("INSERT INTO users VALUES (1, 'Maya Lin', 'member')").unwrap();
        let p = qb_session_execute_query_json(h, ins.as_ptr(), 100);
        unsafe { qb_string_free(p) };

        // Stage edit via FFI -> preview SQL -> commit atomically!
        let pk_col = CString::new("id").unwrap();
        let pk_val = CString::new("1").unwrap();
        let col = CString::new("role").unwrap();
        let old_v = CString::new("member").unwrap();
        let new_v = CString::new("owner").unwrap();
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

        let empty = CString::new("").unwrap();
        let tbl = CString::new("users").unwrap();
        let commit_p = qb_session_commit_staged_json(h, empty.as_ptr(), tbl.as_ptr());
        let commit_str = c_str_to_rust(commit_p);
        assert!(commit_str.contains("\"affected_rows\":1"));
        unsafe { qb_string_free(commit_p) };

        // Query & fetch viewport through window_abi.
        let sel = CString::new("SELECT id, name, role FROM users").unwrap();
        let q_p = qb_session_execute_query_json(h, sel.as_ptr(), 100);
        let q_json: serde_json::Value = serde_json::from_str(&c_str_to_rust(q_p)).unwrap();
        unsafe { qb_string_free(q_p) };
        let rh = q_json["result_handle"].as_u64().unwrap();

        let vp_p = qb_cursor_fetch_viewport_json(rh, 0, 50);
        let vp_str = c_str_to_rust(vp_p);
        assert!(vp_str.contains("owner"));
        unsafe { qb_string_free(vp_p) };

        qb_cursor_free(rh);
        qb_session_close(h);
    }
}
