//! Clean-room C ABI (`window_abi`) bridging `qrybase-core` directly to native
//! Swift/AppKit (`apple/`) and C#/WinUI 3 (`windows/`) shells with zero duplicated logic.

mod sync_ffi;

use qb_ai::{
    AiCompleteRequest, AiOAuthLoopbackFlow, AiProviderKind, complete_prompt, refresh_oauth_token,
    start_oauth_loopback,
};
use qb_compare::diff_schemas;
use qb_core::{
    CellValue, ColumnInfo, ColumnMeta, ColumnType, ColumnarResultSet, DatabaseInfo, SafeModeLevel,
    SchemaInfo, TableInfo, TlsMode,
};
use qb_driver_kafka::{KafkaDriver, sasl::SaslMechanism};
use qb_driver_mysql::MySqlDriver;
use qb_driver_postgres::PostgresDriver;
use qb_driver_redis::{RedisDriver, RespValue};
use qb_driver_sqlite::SqliteDriver;
use qb_export::{ExportFormat, export_result_set};
use qb_foreign_import::{import_connection_url, import_kafka_config, import_tableplus_plist_xml};
use qb_session::{
    CommitTarget, FilterRule, PendingChangeLedger, PrimaryKeyRef, TableBrowseQuery,
    try_build_table_browse_query,
};
use qb_sql::{
    SafeModeAction, SqlDialect, beautify_sql, complete_sql, evaluate_kafka_safe_mode,
    evaluate_redis_safe_mode, evaluate_safe_mode, split_statements, statement_at_cursor, tokenize,
    tokenize_json_dsl, tokenize_kafka, tokenize_redis,
};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::ffi::{CStr, CString, c_char, c_int};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::runtime::Runtime;
use zeroize::Zeroizing;

static NEXT_HANDLE: AtomicU64 = AtomicU64::new(1);
const MAX_OPEN_CURSORS: usize = 512;

enum ActiveDriver {
    Sqlite(SqliteDriver),
    Postgres(PostgresDriver),
    Mysql(MySqlDriver),
    Redis(RedisDriver),
    Kafka(KafkaDriver),
}

type TableKey = (String, String);

struct SessionState {
    dialect: SqlDialect,
    database: String,
    active_schema: String,
    active_table: String,
    read_only: bool,
    driver: ActiveDriver,
    /// Per-(schema, table) staged edit ledgers so edits on table A can never commit to table B.
    ledgers: BTreeMap<TableKey, PendingChangeLedger>,
    /// Per-(schema, table) schema column data types (`(schema, table) -> (col -> uppercase_type)`).
    table_column_types: HashMap<TableKey, HashMap<String, String>>,
}

impl SessionState {
    fn normalize_schema(&self, schema: &str) -> String {
        let trimmed = schema.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
        match &self.driver {
            ActiveDriver::Sqlite(_) => "main".to_owned(),
            ActiveDriver::Postgres(_) => "public".to_owned(),
            ActiveDriver::Mysql(_) | ActiveDriver::Redis(_) => self.database.clone(),
            ActiveDriver::Kafka(_) => "kafka".to_owned(),
        }
    }

    fn table_key(&self, schema: &str, table: &str) -> TableKey {
        (self.normalize_schema(schema), table.to_owned())
    }

    fn ledger_mut(&mut self, key: TableKey) -> &mut PendingChangeLedger {
        self.ledgers.entry(key).or_default()
    }

    /// Read-only ledger lookup returning both the matched key and ledger without mutating session state.
    fn resolve_ledger_ref_with_key(
        &self,
        schema: &str,
        table: &str,
    ) -> Option<(TableKey, &PendingChangeLedger)> {
        let key = self.table_key(schema, table);
        if let Some(ledger) = self.ledgers.get(&key)
            && (ledger.pending_count() > 0 || ledger.can_undo() || ledger.can_redo())
        {
            return Some((key, ledger));
        }
        if !table.is_empty() {
            let legacy_key = (key.0.clone(), String::new());
            if let Some(legacy) = self.ledgers.get(&legacy_key)
                && (legacy.pending_count() > 0 || legacy.can_undo() || legacy.can_redo())
            {
                return Some((legacy_key, legacy));
            }
        }
        self.ledgers.get(&key).map(|l| (key, l))
    }

    /// Read-only ledger lookup for snapshot/preview without mutating session state or ledgers.
    fn resolve_ledger_ref(&self, schema: &str, table: &str) -> Option<&PendingChangeLedger> {
        self.resolve_ledger_ref_with_key(schema, table)
            .map(|(_, l)| l)
    }

    /// Resolve a table's ledger for mutation/commit/undo/redo, falling back ONLY to the
    /// legacy untargeted `(schema, "")` bucket if `(schema, table)` has no edits or undo/redo history.
    fn resolve_ledger_mut(&mut self, schema: &str, table: &str) -> &mut PendingChangeLedger {
        let key = self.table_key(schema, table);
        let has_target = self
            .ledgers
            .get(&key)
            .is_some_and(|l| l.pending_count() > 0 || l.can_undo() || l.can_redo());
        if !has_target && !table.is_empty() {
            let legacy_key = (key.0.clone(), String::new());
            if self
                .ledgers
                .get(&legacy_key)
                .is_some_and(|l| l.pending_count() > 0 || l.can_undo() || l.can_redo())
                && let Some(legacy) = self.ledgers.remove(&legacy_key)
            {
                self.ledgers.insert(key.clone(), legacy);
            }
        }
        self.ledgers.entry(key).or_default()
    }

    fn column_type_for(&self, schema: &str, table: &str, col_name: &str) -> Option<&str> {
        let target_table = if table.is_empty() {
            self.active_table.as_str()
        } else {
            table
        };
        let norm_schema = if table.is_empty() && schema.is_empty() {
            self.normalize_schema(&self.active_schema)
        } else {
            self.normalize_schema(schema)
        };
        if !target_table.is_empty() {
            return self
                .table_column_types
                .get(&(norm_schema, target_table.to_owned()))
                .and_then(|cols| cols.get(col_name))
                .map(String::as_str);
        }
        // Fallback across introspected tables ONLY when no table name is known (legacy untargeted APIs).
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

struct StoredResult {
    owner_session: u64,
    rs: Arc<ColumnarResultSet>,
}

static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();
static SESSIONS: OnceLock<Mutex<HashMap<u64, Arc<Mutex<SessionState>>>>> = OnceLock::new();
static RESULTS: OnceLock<Mutex<HashMap<u64, StoredResult>>> = OnceLock::new();
static OAUTH_FLOWS: OnceLock<Mutex<HashMap<u64, AiOAuthLoopbackFlow>>> = OnceLock::new();

fn oauth_flows() -> &'static Mutex<HashMap<u64, AiOAuthLoopbackFlow>> {
    OAUTH_FLOWS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn parse_ai_provider(raw: &str) -> Result<AiProviderKind, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "anthropic" | "claude" => Ok(AiProviderKind::Anthropic),
        "openai" | "open_ai" => Ok(AiProviderKind::OpenAi),
        "gemini" | "google" | "google_gemini" => Ok(AiProviderKind::GoogleGemini),
        "cloudflare" | "cloudflare_workers_ai" => Ok(AiProviderKind::CloudflareWorkersAi),
        "qrybase_free" | "free_cloudflare" => Ok(AiProviderKind::QryBaseFree),
        "xai" | "x_ai" => Ok(AiProviderKind::XAi),
        "ollama" => Ok(AiProviderKind::Ollama),
        "openai_compatible" | "open_ai_compatible" => Ok(AiProviderKind::OpenAiCompatible),
        other => Err(format!("unsupported AI provider '{other}'")),
    }
}

fn qb_error_code_str(code: qb_core::ErrorCode) -> &'static str {
    match code {
        qb_core::ErrorCode::InvalidArgument => "invalid_argument",
        qb_core::ErrorCode::InvalidOrigin => "invalid_origin",
        qb_core::ErrorCode::UnsupportedFeature => "unsupported_feature",
        qb_core::ErrorCode::SafeModeBlocked => "safe_mode_blocked",
        qb_core::ErrorCode::TransportFailed => "transport_failed",
        qb_core::ErrorCode::TlsVerificationFailed => "tls_verification_failed",
        qb_core::ErrorCode::AuthenticationFailed => "authentication_failed",
        qb_core::ErrorCode::PermissionDenied => "permission_denied",
        qb_core::ErrorCode::NotFound => "not_found",
        qb_core::ErrorCode::Conflict => "conflict",
        qb_core::ErrorCode::CursorExpired => "cursor_expired",
        qb_core::ErrorCode::RateLimited => "rate_limited",
        qb_core::ErrorCode::CryptoFailed => "crypto_failed",
        qb_core::ErrorCode::StorageFailed => "storage_failed",
        qb_core::ErrorCode::Internal => "internal",
    }
}

thread_local! {
    static LAST_ERROR: RefCell<String> = const { RefCell::new(String::new()) };
}

fn runtime() -> Option<&'static Runtime> {
    RUNTIME
        .get_or_init(|| Runtime::new().map_err(|e| e.to_string()))
        .as_ref()
        .ok()
}

fn sessions() -> &'static Mutex<HashMap<u64, Arc<Mutex<SessionState>>>> {
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn get_session(handle: u64) -> Option<Arc<Mutex<SessionState>>> {
    sessions().lock().ok()?.get(&handle).cloned()
}

fn results() -> &'static Mutex<HashMap<u64, StoredResult>> {
    RESULTS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn set_last_error(msg: impl Into<String>) {
    let text = msg.into();
    LAST_ERROR.with(|slot| {
        *slot.borrow_mut() = text;
    });
}

fn clear_last_error() {
    set_last_error(String::new());
}

fn unix_now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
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

fn ffi_guard_ptr<F: FnOnce() -> *mut c_char>(f: F) -> *mut c_char {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(ptr) => ptr,
        Err(_) => json_err("internal_panic", "internal panic trapped at FFI boundary"),
    }
}

fn ffi_guard_u64<F: FnOnce() -> u64>(f: F) -> u64 {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(val) => val,
        Err(_) => {
            set_last_error("internal panic trapped at FFI boundary");
            0
        }
    }
}

fn ffi_guard_void<F: FnOnce()>(f: F) {
    let _ = catch_unwind(AssertUnwindSafe(f));
}

fn parse_dialect(raw: &str) -> SqlDialect {
    match raw.trim().to_ascii_lowercase().as_str() {
        "mysql" => SqlDialect::Mysql,
        "sqlite" => SqlDialect::Sqlite,
        "duckdb" => SqlDialect::Duckdb,
        "mssql" => SqlDialect::Mssql,
        "clickhouse" => SqlDialect::Clickhouse,
        _ => SqlDialect::Postgres,
    }
}

fn parse_safe_mode(raw: &str) -> SafeModeLevel {
    match raw.trim().to_ascii_lowercase().as_str() {
        "off" => SafeModeLevel::Off,
        "guarded" => SafeModeLevel::Guarded,
        _ => SafeModeLevel::Alert,
    }
}

fn parse_tls_mode(raw: &str) -> Result<TlsMode, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "prefer" | "preferred" | "allow" => Ok(TlsMode::Prefer),
        "disable" | "disabled" | "off" | "none" | "false" | "0" => Ok(TlsMode::Disable),
        "require" | "required" | "true" | "1" => Ok(TlsMode::Require),
        "verify_ca" | "verify-ca" => Ok(TlsMode::VerifyCa),
        "verify_full" | "verify-full" | "verify_identity" => Ok(TlsMode::VerifyFull),
        other => Err(format!("unsupported tls_mode '{other}'")),
    }
}

#[derive(Deserialize)]
struct PkColumnInput {
    col: String,
    #[serde(default)]
    val: Option<String>,
    #[serde(default)]
    is_null: bool,
}

fn parse_pk_pairs(
    sess: &SessionState,
    schema: &str,
    table: &str,
    pk_json: &str,
) -> Result<(PrimaryKeyRef, Vec<(String, CellValue)>), String> {
    let entries: Vec<PkColumnInput> =
        serde_json::from_str(pk_json).map_err(|e| format!("invalid primary key JSON: {e}"))?;
    if entries.is_empty() {
        return Err("primary key column list cannot be empty".to_owned());
    }
    let mut pairs = Vec::with_capacity(entries.len());
    for entry in entries {
        if entry.col.trim().is_empty() {
            return Err("primary key column name cannot be empty".to_owned());
        }
        let col_type = sess.column_type_for(schema, table, &entry.col);
        let cell = if entry.is_null || entry.val.is_none() {
            CellValue::Null
        } else {
            parse_typed_cell(entry.val.as_deref().unwrap_or(""), false, col_type)
        };
        pairs.push((entry.col, cell));
    }
    let pk_ref = PrimaryKeyRef::from_pairs(&pairs);
    Ok((pk_ref, pairs))
}

/// Free any string returned by `qb_*` FFI functions.
///
/// # Safety
/// `ptr` must be NULL or a pointer previously returned by a `qb_*` function and not yet freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_string_free(ptr: *mut c_char) {
    ffi_guard_void(|| {
        if !ptr.is_null() {
            // SAFETY: `ptr` was created via `CString::into_raw`.
            unsafe {
                let _ = CString::from_raw(ptr);
            }
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_core_version() -> *mut c_char {
    ffi_guard_ptr(|| to_c_string(env!("CARGO_PKG_VERSION").to_owned()))
}

/// Return the most recent thread-local error message from any FFI call.
/// Caller must free with `qb_string_free`.
#[unsafe(no_mangle)]
pub extern "C" fn qb_last_error() -> *mut c_char {
    ffi_guard_ptr(|| {
        let msg = LAST_ERROR.with(|slot| slot.borrow().clone());
        to_c_string(msg)
    })
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_sql_highlight_tokens_json(
    sql: *const c_char,
    dialect: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let s = c_str_to_rust(sql);
        let raw_dialect = c_str_to_rust(dialect);
        let tokens = match raw_dialect.trim().to_ascii_lowercase().as_str() {
            "redis" | "valkey" => tokenize_redis(&s),
            "kafka" | "redpanda" => tokenize_kafka(&s),
            "mongodb" | "mongo" | "elasticsearch" | "dynamodb" | "json" => tokenize_json_dsl(&s),
            _ => tokenize(&s, parse_dialect(&raw_dialect)),
        };
        json_ok(&tokens)
    })
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_sql_split_statements_json(
    sql: *const c_char,
    dialect: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let s = c_str_to_rust(sql);
        let d = parse_dialect(&c_str_to_rust(dialect));
        let stmts = split_statements(&s, d);
        json_ok(&stmts)
    })
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_sql_statement_at_cursor_json(
    sql: *const c_char,
    cursor_byte: usize,
    dialect: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let s = c_str_to_rust(sql);
        let d = parse_dialect(&c_str_to_rust(dialect));
        let stmt = statement_at_cursor(&s, cursor_byte, d);
        json_ok(&stmt)
    })
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_sql_beautify(
    sql: *const c_char,
    dialect: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let s = c_str_to_rust(sql);
        let d = parse_dialect(&c_str_to_rust(dialect));
        to_c_string(beautify_sql(&s, d))
    })
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_sql_evaluate_safe_mode_json(
    sql: *const c_char,
    level: *const c_char,
    dialect: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let s = c_str_to_rust(sql);
        let l = parse_safe_mode(&c_str_to_rust(level));
        let d = parse_dialect(&c_str_to_rust(dialect));
        let assessment = evaluate_safe_mode(&s, l, d);
        json_ok(&assessment)
    })
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_sql_evaluate_redis_safe_mode_json(
    command: *const c_char,
    level: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let cmd = c_str_to_rust(command);
        let l = parse_safe_mode(&c_str_to_rust(level));
        let owned = parse_redis_args(cmd.trim());
        let parts: Vec<&str> = owned.iter().map(String::as_str).collect();
        let assessment = evaluate_redis_safe_mode(&parts, l);
        json_ok(&assessment)
    })
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_sql_evaluate_kafka_safe_mode_json(
    command: *const c_char,
    level: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let cmd = c_str_to_rust(command);
        let l = parse_safe_mode(&c_str_to_rust(level));
        let assessment = evaluate_kafka_safe_mode(&cmd, l);
        json_ok(&assessment)
    })
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_sql_complete_json(
    sql: *const c_char,
    cursor_byte: usize,
    tables_json: *const c_char,
    dialect: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let s = c_str_to_rust(sql);
        let d = parse_dialect(&c_str_to_rust(dialect));
        let raw_tables = c_str_to_rust(tables_json);
        let tables: Vec<TableInfo> = if raw_tables.trim().is_empty() {
            Vec::new()
        } else {
            match serde_json::from_str(&raw_tables) {
                Ok(t) => t,
                Err(e) => {
                    return json_err("invalid_argument", &format!("invalid tables JSON: {e}"));
                }
            }
        };
        let items = complete_sql(&s, cursor_byte, &tables, d);
        json_ok(&items)
    })
}

fn open_sqlite_inner(path: *const c_char, read_only: bool) -> u64 {
    clear_last_error();
    let raw = c_str_to_rust(path);
    let drv = if raw.is_empty() || raw == ":memory:" {
        if read_only {
            SqliteDriver::open_in_memory_read_only()
        } else {
            SqliteDriver::open_in_memory()
        }
    } else if read_only {
        SqliteDriver::open_file_read_only(Path::new(&raw))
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
    let state = Arc::new(Mutex::new(SessionState {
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
        active_schema: "main".to_owned(),
        active_table: String::new(),
        read_only,
        driver: ActiveDriver::Sqlite(driver),
        ledgers: BTreeMap::new(),
        table_column_types: HashMap::new(),
    }));
    if let Ok(mut map) = sessions().lock() {
        map.insert(handle, state);
        handle
    } else {
        set_last_error("session lock poisoned");
        0
    }
}

/// # Safety
/// `path` must be null or point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_sqlite_open(path: *const c_char) -> u64 {
    ffi_guard_u64(|| open_sqlite_inner(path, false))
}

/// # Safety
/// `path` must be null or point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_sqlite_open_read_only(path: *const c_char) -> u64 {
    ffi_guard_u64(|| open_sqlite_inner(path, true))
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_postgres_open(
    host: *const c_char,
    port: u16,
    user: *const c_char,
    password: *const c_char,
    database: *const c_char,
) -> u64 {
    ffi_guard_u64(|| {
        open_postgres_inner(
            host,
            port,
            user,
            password,
            database,
            TlsMode::Prefer,
            std::ptr::null(),
        )
    })
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_postgres_open_tls(
    host: *const c_char,
    port: u16,
    user: *const c_char,
    password: *const c_char,
    database: *const c_char,
    tls_mode: *const c_char,
    ca_pem_path: *const c_char,
) -> u64 {
    ffi_guard_u64(|| {
        let mode = match parse_tls_mode(&c_str_to_rust(tls_mode)) {
            Ok(m) => m,
            Err(e) => {
                set_last_error(e);
                return 0;
            }
        };
        open_postgres_inner(host, port, user, password, database, mode, ca_pem_path)
    })
}

fn open_postgres_inner(
    host: *const c_char,
    port: u16,
    user: *const c_char,
    password: *const c_char,
    database: *const c_char,
    tls_mode: TlsMode,
    ca_pem_path: *const c_char,
) -> u64 {
    clear_last_error();
    let Some(rt) = runtime() else {
        set_last_error("tokio runtime unavailable");
        return 0;
    };
    let h = c_str_to_rust(host);
    let u = c_str_to_rust(user);
    let pw_raw = Zeroizing::new(c_str_to_rust(password));
    let db = c_str_to_rust(database);
    let ca_raw = c_str_to_rust(ca_pem_path);
    let ca_opt = if ca_raw.trim().is_empty() {
        None
    } else {
        Some(ca_raw.as_str())
    };

    let connect_res = {
        let pw = if pw_raw.is_empty() {
            None
        } else {
            Some(pw_raw.as_str())
        };
        rt.block_on(PostgresDriver::connect_tcp_with_tls(
            &h,
            port,
            &u,
            pw,
            &db,
            tls_mode,
            ca_opt.map(Path::new),
        ))
    };
    drop(pw_raw);

    let driver = match connect_res {
        Ok(d) => d,
        Err(e) => {
            set_last_error(e.message());
            return 0;
        }
    };
    let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
    let state = Arc::new(Mutex::new(SessionState {
        dialect: SqlDialect::Postgres,
        database: db,
        active_schema: "public".to_owned(),
        active_table: String::new(),
        read_only: false,
        driver: ActiveDriver::Postgres(driver),
        ledgers: BTreeMap::new(),
        table_column_types: HashMap::new(),
    }));
    if let Ok(mut map) = sessions().lock() {
        map.insert(handle, state);
        handle
    } else {
        set_last_error("session lock poisoned");
        0
    }
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_mysql_open_tls(
    host: *const c_char,
    port: u16,
    user: *const c_char,
    password: *const c_char,
    database: *const c_char,
    tls_mode: *const c_char,
    ca_pem_path: *const c_char,
) -> u64 {
    ffi_guard_u64(|| {
        clear_last_error();
        let mode = match parse_tls_mode(&c_str_to_rust(tls_mode)) {
            Ok(m) => m,
            Err(e) => {
                set_last_error(e);
                return 0;
            }
        };
        let Some(rt) = runtime() else {
            set_last_error("tokio runtime unavailable");
            return 0;
        };
        let h = c_str_to_rust(host);
        let u = c_str_to_rust(user);
        let pw_raw = Zeroizing::new(c_str_to_rust(password));
        let db = c_str_to_rust(database);
        let ca_raw = c_str_to_rust(ca_pem_path);
        let ca_opt = if ca_raw.trim().is_empty() {
            None
        } else {
            Some(ca_raw.as_str())
        };
        let connect_res = {
            let pw = if pw_raw.is_empty() {
                None
            } else {
                Some(pw_raw.as_str())
            };
            rt.block_on(MySqlDriver::connect_tcp_with_tls(
                &h,
                port,
                &u,
                pw,
                &db,
                mode,
                ca_opt.map(Path::new),
            ))
        };
        drop(pw_raw);
        let driver = match connect_res {
            Ok(d) => d,
            Err(e) => {
                set_last_error(e.message());
                return 0;
            }
        };
        let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
        let state = Arc::new(Mutex::new(SessionState {
            dialect: SqlDialect::Mysql,
            database: db.clone(),
            active_schema: db,
            active_table: String::new(),
            read_only: false,
            driver: ActiveDriver::Mysql(driver),
            ledgers: BTreeMap::new(),
            table_column_types: HashMap::new(),
        }));
        if let Ok(mut map) = sessions().lock() {
            map.insert(handle, state);
            handle
        } else {
            set_last_error("session lock poisoned");
            0
        }
    })
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_redis_open(
    host: *const c_char,
    port: u16,
    password: *const c_char,
) -> u64 {
    ffi_guard_u64(|| {
        open_redis_inner(
            host,
            port,
            std::ptr::null(),
            password,
            TlsMode::Disable,
            std::ptr::null(),
        )
    })
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_redis_open_tls(
    host: *const c_char,
    port: u16,
    username: *const c_char,
    password: *const c_char,
    tls_mode: *const c_char,
    ca_pem_path: *const c_char,
) -> u64 {
    ffi_guard_u64(|| {
        let mode = match parse_tls_mode(&c_str_to_rust(tls_mode)) {
            Ok(m) => m,
            Err(e) => {
                set_last_error(e);
                return 0;
            }
        };
        open_redis_inner(host, port, username, password, mode, ca_pem_path)
    })
}

fn open_redis_inner(
    host: *const c_char,
    port: u16,
    username: *const c_char,
    password: *const c_char,
    tls_mode: TlsMode,
    ca_pem_path: *const c_char,
) -> u64 {
    clear_last_error();
    let Some(rt) = runtime() else {
        set_last_error("tokio runtime unavailable");
        return 0;
    };
    let h = c_str_to_rust(host);
    let u_raw = c_str_to_rust(username);
    let pw_raw = Zeroizing::new(c_str_to_rust(password));
    let ca_raw = c_str_to_rust(ca_pem_path);

    let connect_res = {
        let user = if u_raw.is_empty() {
            None
        } else {
            Some(u_raw.as_str())
        };
        let pw = if pw_raw.is_empty() {
            None
        } else {
            Some(pw_raw.as_str())
        };
        let ca = if ca_raw.trim().is_empty() {
            None
        } else {
            Some(ca_raw.as_str())
        };
        rt.block_on(RedisDriver::connect_tcp_with_options(
            &h,
            port,
            user,
            pw,
            tls_mode,
            ca.map(Path::new),
        ))
    };
    drop(pw_raw);

    let driver = match connect_res {
        Ok(d) => d,
        Err(e) => {
            set_last_error(e.message());
            return 0;
        }
    };
    let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
    let state = Arc::new(Mutex::new(SessionState {
        dialect: SqlDialect::Postgres,
        database: "db0".to_owned(),
        active_schema: "db0".to_owned(),
        active_table: "keys".to_owned(),
        read_only: false,
        driver: ActiveDriver::Redis(driver),
        ledgers: BTreeMap::new(),
        table_column_types: HashMap::new(),
    }));
    if let Ok(mut map) = sessions().lock() {
        map.insert(handle, state);
        handle
    } else {
        set_last_error("session lock poisoned");
        0
    }
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_kafka_open_tls(
    host: *const c_char,
    port: u16,
    username: *const c_char,
    password: *const c_char,
    sasl_mechanism: *const c_char,
    tls_mode: *const c_char,
    ca_pem_path: *const c_char,
) -> u64 {
    ffi_guard_u64(|| {
        clear_last_error();
        let mode = match parse_tls_mode(&c_str_to_rust(tls_mode)) {
            Ok(m) => m,
            Err(e) => {
                set_last_error(e);
                return 0;
            }
        };
        let mech = match SaslMechanism::parse(&c_str_to_rust(sasl_mechanism)) {
            Ok(m) => m,
            Err(e) => {
                set_last_error(e.message());
                return 0;
            }
        };
        let Some(rt) = runtime() else {
            set_last_error("tokio runtime unavailable");
            return 0;
        };
        let h = c_str_to_rust(host);
        let u_raw = c_str_to_rust(username);
        let pw_raw = Zeroizing::new(c_str_to_rust(password));
        let ca_raw = c_str_to_rust(ca_pem_path);

        let connect_res = {
            let user = if u_raw.is_empty() {
                None
            } else {
                Some(u_raw.as_str())
            };
            let pw = if pw_raw.is_empty() {
                None
            } else {
                Some(pw_raw.as_str())
            };
            let ca = if ca_raw.trim().is_empty() {
                None
            } else {
                Some(ca_raw.as_str())
            };
            rt.block_on(KafkaDriver::connect_tcp_with_tls(
                &h,
                port,
                user,
                pw,
                mech,
                mode,
                ca.map(Path::new),
            ))
        };
        drop(pw_raw);

        let driver = match connect_res {
            Ok(d) => d,
            Err(e) => {
                set_last_error(e.message());
                return 0;
            }
        };
        let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
        let state = Arc::new(Mutex::new(SessionState {
            dialect: SqlDialect::Postgres,
            database: "kafka".to_owned(),
            active_schema: "kafka".to_owned(),
            active_table: String::new(),
            read_only: false,
            driver: ActiveDriver::Kafka(driver),
            ledgers: BTreeMap::new(),
            table_column_types: HashMap::new(),
        }));
        if let Ok(mut map) = sessions().lock() {
            map.insert(handle, state);
            handle
        } else {
            set_last_error("session lock poisoned");
            0
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_close(handle: u64) {
    ffi_guard_void(|| {
        if let Ok(mut map) = sessions().lock() {
            map.remove(&handle);
        }
        if let Ok(mut rmap) = results().lock() {
            rmap.retain(|_, stored| stored.owner_session != handle);
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_list_databases_json(handle: u64) -> *mut c_char {
    ffi_guard_ptr(|| {
        let Some(arc) = get_session(handle) else {
            return json_err("not_found", "invalid session handle");
        };
        let Ok(mut sess) = arc.lock() else {
            return json_err("internal", "session lock poisoned");
        };
        let res = match &mut sess.driver {
            ActiveDriver::Sqlite(d) => d.list_databases(),
            ActiveDriver::Postgres(d) => match runtime() {
                Some(rt) => rt.block_on(d.list_databases()),
                None => return json_err("internal", "tokio runtime unavailable"),
            },
            ActiveDriver::Mysql(d) => match runtime() {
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
            ActiveDriver::Kafka(d) => match runtime() {
                Some(rt) => rt.block_on(d.list_databases()),
                None => return json_err("internal", "tokio runtime unavailable"),
            },
        };
        match res {
            Ok(dbs) => json_ok(&dbs),
            Err(e) => json_err("query_failed", e.message()),
        }
    })
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_session_create_database_json(
    handle: u64,
    name: *const c_char,
    encoding: *const c_char,
    collation: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let db_name = c_str_to_rust(name);
        let enc_raw = c_str_to_rust(encoding);
        let col_raw = c_str_to_rust(collation);
        let enc_opt = if enc_raw.trim().is_empty() {
            None
        } else {
            Some(enc_raw.as_str())
        };
        let col_opt = if col_raw.trim().is_empty() {
            None
        } else {
            Some(col_raw.as_str())
        };
        let Some(arc) = get_session(handle) else {
            return json_err("not_found", "invalid session handle");
        };
        let Ok(mut sess) = arc.lock() else {
            return json_err("internal", "session lock poisoned");
        };
        if sess.read_only {
            return json_err(
                "read_only",
                "Cannot create database on a Read-Only connection",
            );
        }
        let res = match &mut sess.driver {
            ActiveDriver::Postgres(d) => match runtime() {
                Some(rt) => rt.block_on(d.create_database(&db_name, enc_opt, col_opt)),
                None => return json_err("internal", "tokio runtime unavailable"),
            },
            ActiveDriver::Mysql(d) => match runtime() {
                Some(rt) => rt.block_on(d.create_database(&db_name, enc_opt, col_opt)),
                None => return json_err("internal", "tokio runtime unavailable"),
            },
            ActiveDriver::Kafka(d) => match runtime() {
                Some(rt) => {
                    let parts = enc_opt.and_then(|s| s.parse::<i32>().ok()).unwrap_or(1);
                    let rep = col_opt.and_then(|s| s.parse::<i16>().ok()).unwrap_or(1);
                    rt.block_on(d.create_topic(&db_name, parts, rep))
                }
                None => return json_err("internal", "tokio runtime unavailable"),
            },
            ActiveDriver::Sqlite(_) => Err(qb_core::QbError::new(
                qb_core::ErrorCode::UnsupportedFeature,
                "SQLite uses one database per file; create a new SQLite file connection instead",
            )),
            ActiveDriver::Redis(_) => Err(qb_core::QbError::new(
                qb_core::ErrorCode::UnsupportedFeature,
                "Redis uses numbered logical databases (db0..db15)",
            )),
        };
        match res {
            Ok(()) => json_ok(&serde_json::json!({ "created": db_name.trim() })),
            Err(e) => json_err("create_database_failed", e.message()),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_server_info_json(handle: u64) -> *mut c_char {
    ffi_guard_ptr(|| {
        let Some(arc) = get_session(handle) else {
            return json_err("not_found", "invalid session handle");
        };
        let Ok(sess) = arc.lock() else {
            return json_err("internal", "session lock poisoned");
        };
        let (server_version, tls_active) = match &sess.driver {
            ActiveDriver::Postgres(d) => (d.server_version().to_owned(), d.tls_active()),
            ActiveDriver::Mysql(d) => (d.server_version().to_owned(), d.tls_active()),
            ActiveDriver::Sqlite(_) => ("SQLite 3".to_owned(), false),
            ActiveDriver::Redis(_) => ("Redis".to_owned(), false),
            ActiveDriver::Kafka(d) => (d.server_version().to_owned(), d.tls_active()),
        };
        json_ok(&serde_json::json!({
            "server_version": server_version,
            "tls_active": tls_active,
            "database": sess.database,
        }))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_list_schemas_json(handle: u64) -> *mut c_char {
    ffi_guard_ptr(|| {
        let Some(arc) = get_session(handle) else {
            return json_err("not_found", "invalid session handle");
        };
        let Ok(sess) = arc.lock() else {
            return json_err("internal", "session lock poisoned");
        };
        let res: qb_core::QbResult<Vec<String>> = match &sess.driver {
            ActiveDriver::Sqlite(_) => Ok(vec!["main".to_owned()]),
            ActiveDriver::Postgres(d) => match runtime() {
                Some(rt) => rt.block_on(d.list_schemas()),
                None => return json_err("internal", "tokio runtime unavailable"),
            },
            ActiveDriver::Mysql(_) | ActiveDriver::Redis(_) => Ok(vec![sess.database.clone()]),
            ActiveDriver::Kafka(_) => Ok(vec!["kafka".to_owned()]),
        };
        match res {
            Ok(schemas) => json_ok(&schemas),
            Err(e) => json_err("query_failed", e.message()),
        }
    })
}

/// # Safety
/// `schema` must be null or point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_session_introspect_schema_json(
    handle: u64,
    schema: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let schema_name = c_str_to_rust(schema);
        let Some(arc) = get_session(handle) else {
            return json_err("not_found", "invalid session handle");
        };
        let Ok(mut sess) = arc.lock() else {
            return json_err("internal", "session lock poisoned");
        };
        let sess_db = sess.database.clone();
        let res = match &mut sess.driver {
            ActiveDriver::Sqlite(d) => d.introspect_schema(),
            ActiveDriver::Postgres(d) => match runtime() {
                Some(rt) => rt.block_on(d.introspect_schema(if schema_name.is_empty() {
                    "public"
                } else {
                    &schema_name
                })),
                None => return json_err("internal", "tokio runtime unavailable"),
            },
            ActiveDriver::Mysql(d) => match runtime() {
                Some(rt) => rt.block_on(d.introspect_schema(if schema_name.is_empty() {
                    &sess_db
                } else {
                    &schema_name
                })),
                None => return json_err("internal", "tokio runtime unavailable"),
            },
            ActiveDriver::Kafka(d) => match runtime() {
                Some(rt) => rt.block_on(d.introspect_schema()),
                None => return json_err("internal", "tokio runtime unavailable"),
            },
            ActiveDriver::Redis(_) => Ok(SchemaInfo {
                name: sess_db.clone(),
                tables: vec![TableInfo {
                    schema: sess_db.clone(),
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
                let norm_schema = sess.normalize_schema(&info.name);
                if sess.active_schema != norm_schema {
                    sess.active_schema.clone_from(&norm_schema);
                    sess.active_table.clear();
                }
                // Replace only this schema's column types so multi-schema PG caches stay intact.
                sess.table_column_types
                    .retain(|(s, _), _| s != &norm_schema);
                for tbl in &info.tables {
                    let mut cols = HashMap::new();
                    for col in &tbl.columns {
                        cols.insert(col.name.clone(), col.data_type.to_ascii_uppercase());
                    }
                    let tbl_schema = sess.normalize_schema(&tbl.schema);
                    sess.table_column_types
                        .insert((tbl_schema, tbl.name.clone()), cols);
                }
                json_ok(&info)
            }
            Err(e) => json_err("introspect_failed", e.message()),
        }
    })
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
) -> qb_core::QbResult<(ColumnarResultSet, bool)> {
    let Some(rt) = runtime() else {
        return Err(qb_core::QbError::new(
            qb_core::ErrorCode::Internal,
            "tokio runtime unavailable",
        ));
    };
    let effective_limit = if max_rows == 0 {
        500
    } else {
        max_rows.clamp(1, 5000)
    };
    let trimmed = text.trim();
    let upper = trimmed.to_ascii_uppercase();
    // Intercept only GUI table-browse queries (`SELECT * FROM "keys"...`), NOT Redis `SELECT <db_index>`!
    if trimmed.is_empty() || upper.starts_with("SELECT * FROM") {
        let rs = rt.block_on(drv.scan_keys("*", effective_limit))?;
        return Ok((rs, false));
    }
    let owned_parts = parse_redis_args(trimmed);
    let parts: Vec<&str> = owned_parts.iter().map(String::as_str).collect();
    if parts.is_empty() {
        let rs = rt.block_on(drv.scan_keys("*", effective_limit))?;
        return Ok((rs, false));
    }
    let resp = rt.block_on(drv.command(&parts))?;
    let is_error = matches!(resp, RespValue::Error(_));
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
    Ok((rs, is_error))
}

fn format_resp_value(v: &RespValue) -> String {
    match v {
        RespValue::Simple(s) => s.clone(),
        RespValue::Error(e) => format!("ERR: {e}"),
        RespValue::Integer(i) => i.to_string(),
        RespValue::Bool(b) => b.to_string(),
        RespValue::Double(d) => d.to_string(),
        RespValue::Bulk(Some(b)) => String::from_utf8_lossy(b).into_owned(),
        RespValue::Bulk(None) | RespValue::NullArray => "(nil)".to_owned(),
        RespValue::Array(items) => items
            .iter()
            .map(format_resp_value)
            .collect::<Vec<_>>()
            .join(", "),
    }
}

fn store_result_cursor(owner_session: u64, rs: ColumnarResultSet) -> Result<u64, &'static str> {
    let result_handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
    // Lock `sessions()` BEFORE `results()` (same lock order as `qb_session_close`) so a
    // concurrent close can neither deadlock nor leave an orphaned result cursor behind.
    let Ok(smap) = sessions().lock() else {
        return Err("session lock poisoned");
    };
    if !smap.contains_key(&owner_session) {
        return Err("session closed while query was running");
    }
    let Ok(mut rmap) = results().lock() else {
        return Err("results lock poisoned");
    };
    if rmap.len() >= MAX_OPEN_CURSORS
        && let Some(oldest) = rmap.keys().copied().min()
    {
        rmap.remove(&oldest);
    }
    rmap.insert(
        result_handle,
        StoredResult {
            owner_session,
            rs: Arc::new(rs),
        },
    );
    Ok(result_handle)
}

/// # Safety
/// `sql` must be null or point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_session_execute_query_json(
    handle: u64,
    sql: *const c_char,
    max_rows: usize,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let sql_str = c_str_to_rust(sql);
        let limit = if max_rows == 0 { None } else { Some(max_rows) };

        let Some(arc) = get_session(handle) else {
            return json_err("not_found", "invalid session handle");
        };
        let Ok(mut sess) = arc.lock() else {
            return json_err("internal", "session lock poisoned");
        };

        let dialect = sess.dialect;
        let mut selected_redis_db: Option<String> = None;
        let res = match &mut sess.driver {
            ActiveDriver::Kafka(d) => match runtime() {
                Some(rt) => rt.block_on(d.execute_command(&sql_str, max_rows)),
                None => return json_err("internal", "tokio runtime unavailable"),
            },
            ActiveDriver::Redis(d) => match execute_redis_text(d, &sql_str, max_rows) {
                Ok((rs, is_err)) => {
                    if !is_err {
                        let parts = parse_redis_args(sql_str.trim());
                        if parts.len() == 2
                            && parts[0].eq_ignore_ascii_case("SELECT")
                            && let Ok(db_idx) = parts[1].parse::<u32>()
                        {
                            selected_redis_db = Some(format!("db{db_idx}"));
                        }
                    }
                    Ok(rs)
                }
                Err(e) => Err(e),
            },
            ActiveDriver::Sqlite(d) => {
                let stmts = split_statements(&sql_str, dialect);
                let ro = d.is_read_only();
                if stmts.is_empty() {
                    Ok(ColumnarResultSet::new(Vec::new()))
                } else if stmts.len() == 1 {
                    d.execute_query_bounded(&stmts[0].text, limit, None, ro)
                } else {
                    let mut last_rs = ColumnarResultSet::new(Vec::new());
                    let mut total_affected = 0u64;
                    let mut total_ms = 0u64;
                    let mut err_out = None;
                    for stmt in &stmts {
                        match d.execute_query_bounded(&stmt.text, limit, None, ro) {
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
            ActiveDriver::Mysql(d) => match runtime() {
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
            sess.database.clone_from(&new_db);
            sess.active_schema = new_db;
        }
        // Release per-session lock before locking `sessions()` -> `results()` in `store_result_cursor`.
        drop(sess);

        match res {
            Ok(rs) => {
                let columns = rs.columns.clone();
                let row_count = rs.row_count;
                let affected_rows = rs.affected_rows;
                let execution_time_ms = rs.execution_time_ms;
                let truncated = rs.truncated;
                let result_handle = match store_result_cursor(handle, rs) {
                    Ok(h) => h,
                    Err(msg) => return json_err("internal", msg),
                };
                let env = ExecuteResultEnvelope {
                    result_handle,
                    columns,
                    row_count,
                    affected_rows,
                    execution_time_ms,
                    truncated,
                };
                json_ok(&env)
            }
            Err(e) => json_err("query_failed", e.message()),
        }
    })
}

/// Build a dialect-safe paginated table browse query via `qb_session::try_build_table_browse_query`.
///
/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_session_build_browse_sql_json(
    handle: u64,
    schema: *const c_char,
    table: *const c_char,
    filters_json: *const c_char,
    raw_where: *const c_char,
    order_col: *const c_char,
    order_desc: c_int,
    limit: usize,
    offset: usize,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let Some(arc) = get_session(handle) else {
            return json_err("not_found", "invalid session handle");
        };
        let Ok(mut sess) = arc.lock() else {
            return json_err("internal", "session lock poisoned");
        };
        let sc = c_str_to_rust(schema);
        let tbl = c_str_to_rust(table);
        if tbl.trim().is_empty() {
            return json_err("invalid_argument", "table name cannot be empty");
        }
        sess.active_schema = sess.normalize_schema(&sc);
        sess.active_table.clone_from(&tbl);

        if matches!(sess.driver, ActiveDriver::Kafka(_)) {
            let lim = if limit == 0 { 100 } else { limit.min(5000) };
            let escaped = tbl.replace('"', "\\\"");
            let mut cmd = format!("CONSUME \"{escaped}\"");
            if offset > 0 {
                cmd.push_str(&format!(" OFFSET {offset}"));
            }
            cmd.push_str(&format!(" LIMIT {lim}"));
            return json_ok(&serde_json::json!({ "sql": cmd }));
        }

        let raw_filters = c_str_to_rust(filters_json);
        let filters: Vec<FilterRule> = if raw_filters.trim().is_empty() {
            Vec::new()
        } else {
            match serde_json::from_str(&raw_filters) {
                Ok(f) => f,
                Err(e) => {
                    return json_err("invalid_argument", &format!("invalid filters JSON: {e}"));
                }
            }
        };
        let rw = c_str_to_rust(raw_where);
        let oc = c_str_to_rust(order_col);
        match try_build_table_browse_query(&TableBrowseQuery {
            schema: if sc.trim().is_empty() {
                None
            } else {
                Some(&sc)
            },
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
        }) {
            Ok(sql) => json_ok(&serde_json::json!({ "sql": sql })),
            Err(e) => json_err("invalid_argument", e.message()),
        }
    })
}

/// Virtual viewport fetch (`window_abi`) returning only visible rows for 120 FPS native grids.
#[unsafe(no_mangle)]
pub extern "C" fn qb_cursor_fetch_viewport_json(
    result_handle: u64,
    row_start: usize,
    row_count: usize,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let rs = {
            let Ok(rmap) = results().lock() else {
                return json_err("internal", "results lock poisoned");
            };
            let Some(stored) = rmap.get(&result_handle) else {
                return json_err("not_found", "invalid result handle");
            };
            Arc::clone(&stored.rs)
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
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_cursor_free(result_handle: u64) {
    ffi_guard_void(|| {
        if let Ok(mut rmap) = results().lock() {
            rmap.remove(&result_handle);
        }
    });
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_session_stage_edit_json(
    handle: u64,
    pk_col: *const c_char,
    pk_val: *const c_char,
    col: *const c_char,
    old_val: *const c_char,
    new_val: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let Some(arc) = get_session(handle) else {
            return json_err("not_found", "invalid session handle");
        };
        let Ok(mut sess) = arc.lock() else {
            return json_err("internal", "session lock poisoned");
        };
        let pk_c = c_str_to_rust(pk_col);
        if pk_c.trim().is_empty() {
            return json_err(
                "invalid_argument",
                "primary key column name cannot be empty",
            );
        }
        let col_name = c_str_to_rust(col);
        if col_name.trim().is_empty() {
            return json_err("invalid_argument", "column name cannot be empty");
        }
        let pk_type = sess.column_type_for("", "", &pk_c).map(str::to_owned);
        let col_type = sess.column_type_for("", "", &col_name).map(str::to_owned);

        let pk_v = parse_typed_cell_legacy(&c_str_to_rust(pk_val), pk_type.as_deref());
        let pk = PrimaryKeyRef::single(&pk_c, &pk_v);
        let old_cell = parse_typed_cell_legacy(&c_str_to_rust(old_val), col_type.as_deref());
        let new_cell = parse_typed_cell_legacy(&c_str_to_rust(new_val), col_type.as_deref());
        let active_schema = sess.active_schema.clone();
        let active_table = sess.active_table.clone();
        let ledger = sess.resolve_ledger_mut(&active_schema, &active_table);
        ledger.stage_edit(pk, vec![(pk_c, pk_v)], col_name, old_cell, new_cell);
        json_ok(&ledger.staged_snapshot())
    })
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_session_stage_edit_pk_json(
    handle: u64,
    schema: *const c_char,
    table: *const c_char,
    pk_json: *const c_char,
    col: *const c_char,
    old_val: *const c_char,
    old_is_null: c_int,
    new_val: *const c_char,
    new_is_null: c_int,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let Some(arc) = get_session(handle) else {
            return json_err("not_found", "invalid session handle");
        };
        let Ok(mut sess) = arc.lock() else {
            return json_err("internal", "session lock poisoned");
        };
        let sc = c_str_to_rust(schema);
        let tbl = c_str_to_rust(table);
        if tbl.trim().is_empty() {
            return json_err("invalid_argument", "table name cannot be empty");
        }
        let col_name = c_str_to_rust(col);
        if col_name.trim().is_empty() {
            return json_err("invalid_argument", "column name cannot be empty");
        }
        let (pk_ref, pk_pairs) = match parse_pk_pairs(&sess, &sc, &tbl, &c_str_to_rust(pk_json)) {
            Ok(v) => v,
            Err(msg) => return json_err("invalid_argument", &msg),
        };
        let col_type = sess
            .column_type_for(&sc, &tbl, &col_name)
            .map(str::to_owned);
        let old_cell = parse_typed_cell(
            &c_str_to_rust(old_val),
            old_is_null != 0,
            col_type.as_deref(),
        );
        let new_cell = parse_typed_cell(
            &c_str_to_rust(new_val),
            new_is_null != 0,
            col_type.as_deref(),
        );

        let key = sess.table_key(&sc, &tbl);
        sess.active_schema.clone_from(&key.0);
        sess.active_table.clone_from(&key.1);
        let ledger = sess.ledger_mut(key);
        ledger.stage_edit(pk_ref, pk_pairs, col_name, old_cell, new_cell);
        json_ok(&ledger.staged_snapshot())
    })
}

fn stage_insert_for(
    sess: &mut SessionState,
    schema: &str,
    table: &str,
    temp_id: String,
    values_json: &str,
) -> *mut c_char {
    if temp_id.trim().is_empty() {
        return json_err("invalid_argument", "temp_id cannot be empty");
    }
    let raw_map: BTreeMap<String, Option<String>> = match serde_json::from_str(values_json) {
        Ok(m) => m,
        Err(e) => return json_err("invalid_argument", &format!("invalid insert values: {e}")),
    };
    let mut row = BTreeMap::new();
    for (k, v_opt) in raw_map {
        let col_type = sess.column_type_for(schema, table, &k).map(str::to_owned);
        let cell = match v_opt {
            None => CellValue::Null,
            Some(raw) => parse_typed_cell(&raw, false, col_type.as_deref()),
        };
        row.insert(k, cell);
    }
    let ledger = if table.is_empty() {
        let active_schema = sess.active_schema.clone();
        let active_table = sess.active_table.clone();
        sess.resolve_ledger_mut(&active_schema, &active_table)
    } else {
        let k = sess.table_key(schema, table);
        sess.active_schema.clone_from(&k.0);
        sess.active_table.clone_from(&k.1);
        sess.ledger_mut(k)
    };
    ledger.stage_insert(temp_id, row);
    json_ok(&ledger.staged_snapshot())
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_session_stage_insert_json(
    handle: u64,
    temp_id: *const c_char,
    values_json: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let Some(arc) = get_session(handle) else {
            return json_err("not_found", "invalid session handle");
        };
        let Ok(mut sess) = arc.lock() else {
            return json_err("internal", "session lock poisoned");
        };
        stage_insert_for(
            &mut sess,
            "",
            "",
            c_str_to_rust(temp_id),
            &c_str_to_rust(values_json),
        )
    })
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_session_stage_insert_table_json(
    handle: u64,
    schema: *const c_char,
    table: *const c_char,
    temp_id: *const c_char,
    values_json: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let Some(arc) = get_session(handle) else {
            return json_err("not_found", "invalid session handle");
        };
        let Ok(mut sess) = arc.lock() else {
            return json_err("internal", "session lock poisoned");
        };
        let sc = c_str_to_rust(schema);
        let tbl = c_str_to_rust(table);
        if tbl.trim().is_empty() {
            return json_err("invalid_argument", "table name cannot be empty");
        }
        stage_insert_for(
            &mut sess,
            &sc,
            &tbl,
            c_str_to_rust(temp_id),
            &c_str_to_rust(values_json),
        )
    })
}

fn parse_original_row(
    sess: &SessionState,
    schema: &str,
    table: &str,
    raw_json: &str,
) -> Result<BTreeMap<String, CellValue>, String> {
    if raw_json.trim().is_empty() {
        return Ok(BTreeMap::new());
    }
    let orig_raw: BTreeMap<String, Option<String>> =
        serde_json::from_str(raw_json).map_err(|e| format!("invalid original_row_json: {e}"))?;
    let mut orig = BTreeMap::new();
    for (k, v_opt) in orig_raw {
        let col_type = sess.column_type_for(schema, table, &k).map(str::to_owned);
        let cell = match v_opt {
            None => CellValue::Null,
            Some(raw) => parse_typed_cell(&raw, false, col_type.as_deref()),
        };
        orig.insert(k, cell);
    }
    Ok(orig)
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_session_stage_delete_json(
    handle: u64,
    pk_col: *const c_char,
    pk_val: *const c_char,
    original_row_json: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let Some(arc) = get_session(handle) else {
            return json_err("not_found", "invalid session handle");
        };
        let Ok(mut sess) = arc.lock() else {
            return json_err("internal", "session lock poisoned");
        };
        let pk_c = c_str_to_rust(pk_col);
        if pk_c.trim().is_empty() {
            return json_err(
                "invalid_argument",
                "primary key column name cannot be empty",
            );
        }
        let pk_type = sess.column_type_for("", "", &pk_c).map(str::to_owned);
        let pk_v = parse_typed_cell_legacy(&c_str_to_rust(pk_val), pk_type.as_deref());
        let pk = PrimaryKeyRef::single(&pk_c, &pk_v);
        let orig = match parse_original_row(&sess, "", "", &c_str_to_rust(original_row_json)) {
            Ok(m) => m,
            Err(msg) => return json_err("invalid_argument", &msg),
        };
        let active_schema = sess.active_schema.clone();
        let active_table = sess.active_table.clone();
        let ledger = sess.resolve_ledger_mut(&active_schema, &active_table);
        ledger.stage_delete(pk, vec![(pk_c, pk_v)], orig);
        json_ok(&ledger.staged_snapshot())
    })
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_session_stage_delete_pk_json(
    handle: u64,
    schema: *const c_char,
    table: *const c_char,
    pk_json: *const c_char,
    original_row_json: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let Some(arc) = get_session(handle) else {
            return json_err("not_found", "invalid session handle");
        };
        let Ok(mut sess) = arc.lock() else {
            return json_err("internal", "session lock poisoned");
        };
        let sc = c_str_to_rust(schema);
        let tbl = c_str_to_rust(table);
        if tbl.trim().is_empty() {
            return json_err("invalid_argument", "table name cannot be empty");
        }
        let (pk_ref, pk_pairs) = match parse_pk_pairs(&sess, &sc, &tbl, &c_str_to_rust(pk_json)) {
            Ok(v) => v,
            Err(msg) => return json_err("invalid_argument", &msg),
        };
        let orig = match parse_original_row(&sess, &sc, &tbl, &c_str_to_rust(original_row_json)) {
            Ok(m) => m,
            Err(msg) => return json_err("invalid_argument", &msg),
        };
        let key = sess.table_key(&sc, &tbl);
        sess.active_schema.clone_from(&key.0);
        sess.active_table.clone_from(&key.1);
        let ledger = sess.ledger_mut(key);
        ledger.stage_delete(pk_ref, pk_pairs, orig);
        json_ok(&ledger.staged_snapshot())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_undo_json(handle: u64) -> *mut c_char {
    ffi_guard_ptr(|| {
        let Some(arc) = get_session(handle) else {
            return json_err("not_found", "invalid session handle");
        };
        let Ok(mut sess) = arc.lock() else {
            return json_err("internal", "session lock poisoned");
        };
        let active_schema = sess.active_schema.clone();
        let active_table = sess.active_table.clone();
        let ledger = sess.resolve_ledger_mut(&active_schema, &active_table);
        let _ = ledger.undo();
        json_ok(&ledger.staged_snapshot())
    })
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_session_undo_table_json(
    handle: u64,
    schema: *const c_char,
    table: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let Some(arc) = get_session(handle) else {
            return json_err("not_found", "invalid session handle");
        };
        let Ok(mut sess) = arc.lock() else {
            return json_err("internal", "session lock poisoned");
        };
        let sc = c_str_to_rust(schema);
        let tbl = c_str_to_rust(table);
        let ledger = sess.resolve_ledger_mut(&sc, &tbl);
        let _ = ledger.undo();
        json_ok(&ledger.staged_snapshot())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_redo_json(handle: u64) -> *mut c_char {
    ffi_guard_ptr(|| {
        let Some(arc) = get_session(handle) else {
            return json_err("not_found", "invalid session handle");
        };
        let Ok(mut sess) = arc.lock() else {
            return json_err("internal", "session lock poisoned");
        };
        let active_schema = sess.active_schema.clone();
        let active_table = sess.active_table.clone();
        let ledger = sess.resolve_ledger_mut(&active_schema, &active_table);
        let _ = ledger.redo();
        json_ok(&ledger.staged_snapshot())
    })
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_session_redo_table_json(
    handle: u64,
    schema: *const c_char,
    table: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let Some(arc) = get_session(handle) else {
            return json_err("not_found", "invalid session handle");
        };
        let Ok(mut sess) = arc.lock() else {
            return json_err("internal", "session lock poisoned");
        };
        let sc = c_str_to_rust(schema);
        let tbl = c_str_to_rust(table);
        let ledger = sess.resolve_ledger_mut(&sc, &tbl);
        let _ = ledger.redo();
        json_ok(&ledger.staged_snapshot())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_staged_snapshot_json(handle: u64) -> *mut c_char {
    ffi_guard_ptr(|| {
        let Some(arc) = get_session(handle) else {
            return json_err("not_found", "invalid session handle");
        };
        let Ok(sess) = arc.lock() else {
            return json_err("internal", "session lock poisoned");
        };
        let snap = match sess.resolve_ledger_ref(&sess.active_schema, &sess.active_table) {
            Some(ledger) => ledger.staged_snapshot(),
            None => PendingChangeLedger::new().staged_snapshot(),
        };
        json_ok(&snap)
    })
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_session_staged_snapshot_table_json(
    handle: u64,
    schema: *const c_char,
    table: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let Some(arc) = get_session(handle) else {
            return json_err("not_found", "invalid session handle");
        };
        let Ok(sess) = arc.lock() else {
            return json_err("internal", "session lock poisoned");
        };
        let sc = c_str_to_rust(schema);
        let tbl = c_str_to_rust(table);
        let snap = sess.resolve_ledger_ref(&sc, &tbl).map_or_else(
            || PendingChangeLedger::new().staged_snapshot(),
            PendingChangeLedger::staged_snapshot,
        );
        json_ok(&snap)
    })
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_session_preview_sql_json(
    handle: u64,
    schema: *const c_char,
    table: *const c_char,
    safe_mode: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let Some(arc) = get_session(handle) else {
            return json_err("not_found", "invalid session handle");
        };
        let Ok(sess) = arc.lock() else {
            return json_err("internal", "session lock poisoned");
        };
        let sc = c_str_to_rust(schema);
        let tbl = c_str_to_rust(table);
        if tbl.trim().is_empty() {
            return json_err("invalid_argument", "table name cannot be empty");
        }
        let database = sess.database.clone();
        let dialect = sess.dialect;
        let level = parse_safe_mode(&c_str_to_rust(safe_mode));
        let empty_ledger = PendingChangeLedger::new();
        let ledger = sess.resolve_ledger_ref(&sc, &tbl).unwrap_or(&empty_ledger);
        let plan = ledger.build_commit_plan(
            CommitTarget {
                connection_id: "ffi-session",
                database_name: &database,
                schema: if sc.trim().is_empty() {
                    None
                } else {
                    Some(&sc)
                },
                table: &tbl,
                dialect,
                safe_mode: level,
            },
            unix_now_secs(),
        );
        json_ok(&plan)
    })
}

fn commit_staged_inner(
    handle: u64,
    schema: *const c_char,
    table: *const c_char,
    safe_mode: SafeModeLevel,
    confirmed: bool,
    biometric_verified: bool,
) -> *mut c_char {
    let Some(arc) = get_session(handle) else {
        return json_err("not_found", "invalid session handle");
    };
    let Ok(mut sess) = arc.lock() else {
        return json_err("internal", "session lock poisoned");
    };
    let sc = c_str_to_rust(schema);
    let tbl = c_str_to_rust(table);
    if tbl.trim().is_empty() {
        return json_err("invalid_argument", "table name cannot be empty");
    }
    if sess.read_only {
        return json_err(
            "permission_denied",
            "cannot commit staged changes on a read-only session",
        );
    }
    let database = sess.database.clone();
    let dialect = sess.dialect;
    let Some((matched_key, plan)) =
        sess.resolve_ledger_ref_with_key(&sc, &tbl)
            .map(|(k, ledger)| {
                let plan = ledger.build_commit_plan(
                    CommitTarget {
                        connection_id: "ffi-session",
                        database_name: &database,
                        schema: if sc.trim().is_empty() {
                            None
                        } else {
                            Some(&sc)
                        },
                        table: &tbl,
                        dialect,
                        safe_mode,
                    },
                    unix_now_secs(),
                );
                (k, plan)
            })
    else {
        return json_ok(&serde_json::json!({
            "committed_statements": 0,
            "affected_rows": 0,
            "rewind_entries": [],
        }));
    };

    if plan.statements.is_empty() {
        return json_ok(&serde_json::json!({
            "committed_statements": 0,
            "affected_rows": 0,
            "rewind_entries": [],
        }));
    }

    match plan.strictest_safe_mode.action {
        SafeModeAction::Allow => {}
        SafeModeAction::Confirm => {
            if !confirmed {
                return json_err(
                    "safe_mode_confirmation_required",
                    &plan.strictest_safe_mode.reason,
                );
            }
        }
        SafeModeAction::RequireBiometric => {
            if !biometric_verified {
                return json_err(
                    "safe_mode_biometric_required",
                    &plan.strictest_safe_mode.reason,
                );
            }
        }
    }

    let exec_res = match &mut sess.driver {
        ActiveDriver::Sqlite(d) => d.execute_transaction(&plan.statements),
        ActiveDriver::Postgres(d) => match runtime() {
            Some(rt) => rt.block_on(d.execute_transaction(&plan.statements)),
            None => return json_err("internal", "tokio runtime unavailable"),
        },
        ActiveDriver::Mysql(d) => match runtime() {
            Some(rt) => rt.block_on(d.execute_transaction(&plan.statements)),
            None => return json_err("internal", "tokio runtime unavailable"),
        },
        ActiveDriver::Redis(_) => {
            return json_err(
                "unsupported",
                "SQL transactional commits are not supported on Redis key-value sessions",
            );
        }
        ActiveDriver::Kafka(_) => {
            return json_err(
                "unsupported",
                "Use PRODUCE <topic> KEY '...' VALUE '...' to publish messages to Apache Kafka",
            );
        }
    };
    match exec_res {
        Ok(affected) => {
            if let Some(ledger) = sess.ledgers.get_mut(&matched_key) {
                ledger.discard_all();
            }
            json_ok(&serde_json::json!({
                "committed_statements": plan.statements.len(),
                "affected_rows": affected,
                "rewind_entries": plan.rewind_entries,
            }))
        }
        Err(e) => json_err("commit_failed", e.message()),
    }
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_session_commit_staged_json(
    handle: u64,
    schema: *const c_char,
    table: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| commit_staged_inner(handle, schema, table, SafeModeLevel::Off, true, true))
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_session_commit_staged_checked_json(
    handle: u64,
    schema: *const c_char,
    table: *const c_char,
    safe_mode: *const c_char,
    confirmed: c_int,
    biometric_verified: c_int,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let level = parse_safe_mode(&c_str_to_rust(safe_mode));
        commit_staged_inner(
            handle,
            schema,
            table,
            level,
            confirmed != 0,
            biometric_verified != 0,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn qb_session_discard_staged(handle: u64) {
    ffi_guard_void(|| {
        if let Some(arc) = get_session(handle)
            && let Ok(mut sess) = arc.lock()
        {
            sess.ledgers.clear();
        }
    });
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_session_discard_staged_table(
    handle: u64,
    schema: *const c_char,
    table: *const c_char,
) {
    ffi_guard_void(|| {
        if let Some(arc) = get_session(handle)
            && let Ok(mut sess) = arc.lock()
        {
            let sc = c_str_to_rust(schema);
            let tbl = c_str_to_rust(table);
            let key = sess.table_key(&sc, &tbl);
            let removed_had_data = sess
                .ledgers
                .remove(&key)
                .is_some_and(|l| l.pending_count() > 0 || l.can_undo() || l.can_redo());
            if !removed_had_data && !tbl.is_empty() {
                let legacy_key = (key.0, String::new());
                sess.ledgers.remove(&legacy_key);
            }
        }
    });
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_export_result(
    result_handle: u64,
    format: *const c_char,
    table: *const c_char,
    dialect: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let rs = {
            let Ok(rmap) = results().lock() else {
                return json_err("internal", "results lock poisoned");
            };
            let Some(stored) = rmap.get(&result_handle) else {
                return json_err("not_found", "invalid result handle");
            };
            Arc::clone(&stored.rs)
        };
        let fmt = match c_str_to_rust(format).trim().to_ascii_lowercase().as_str() {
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
            &rs,
            fmt,
            &c_str_to_rust(table),
            parse_dialect(&c_str_to_rust(dialect)),
            &mut out,
        ) {
            Ok(()) => to_c_string(String::from_utf8_lossy(&out).into_owned()),
            Err(e) => json_err("export_failed", e.message()),
        }
    })
}

/// # Safety
/// `xml` must be null or point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_import_tableplus_plist_json(xml: *const c_char) -> *mut c_char {
    ffi_guard_ptr(|| match import_tableplus_plist_xml(&c_str_to_rust(xml)) {
        Ok(conns) => json_ok(&conns),
        Err(e) => json_err("import_failed", e.message()),
    })
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_import_connection_url_json(
    url: *const c_char,
    name: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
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
    })
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_import_kafka_config_json(
    raw_content: *const c_char,
    format_hint: *const c_char,
    default_name: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let raw = c_str_to_rust(raw_content);
        let hint = c_str_to_rust(format_hint);
        let n = c_str_to_rust(default_name);
        let name_opt = if n.trim().is_empty() {
            None
        } else {
            Some(n.as_str())
        };
        match import_kafka_config(&raw, &hint, name_opt) {
            Ok(conns) => json_ok(&conns),
            Err(e) => json_err("import_failed", e.message()),
        }
    })
}

/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_compare_schemas_json(
    source_json: *const c_char,
    target_json: *const c_char,
    dialect: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let src: Vec<TableInfo> = match serde_json::from_str(&c_str_to_rust(source_json)) {
            Ok(v) => v,
            Err(e) => {
                return json_err(
                    "invalid_argument",
                    &format!("invalid source schema JSON: {e}"),
                );
            }
        };
        let dst: Vec<TableInfo> = match serde_json::from_str(&c_str_to_rust(target_json)) {
            Ok(v) => v,
            Err(e) => {
                return json_err(
                    "invalid_argument",
                    &format!("invalid target schema JSON: {e}"),
                );
            }
        };
        let plan = diff_schemas(&src, &dst, parse_dialect(&c_str_to_rust(dialect)));
        json_ok(&plan)
    })
}

/// Execute an AI prompt completion against Claude (API key only), OpenAI (API key or ChatGPT OAuth),
/// Google Gemini (AI Studio key or Google OAuth), Ollama, or an OpenAI-compatible endpoint.
///
/// # Safety
/// `req_json` must be null or point to a valid NUL-terminated UTF-8 C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_ai_complete_json(req_json: *const c_char) -> *mut c_char {
    ffi_guard_ptr(|| {
        clear_last_error();
        let Some(rt) = runtime() else {
            return json_err("internal", "tokio runtime unavailable");
        };
        let raw = Zeroizing::new(c_str_to_rust(req_json));
        let req: AiCompleteRequest = match serde_json::from_str(&raw) {
            Ok(r) => r,
            Err(e) => {
                return json_err("invalid_argument", &format!("invalid AI request JSON: {e}"));
            }
        };
        drop(raw);
        match rt.block_on(complete_prompt(&req)) {
            Ok(resp) => json_ok(&resp),
            Err(e) => json_err(qb_error_code_str(e.code()), e.message()),
        }
    })
}

#[derive(Serialize)]
struct OAuthStartResponse {
    flow_id: u64,
    authorize_url: String,
    redirect_uri: String,
}

/// Start a local loopback OAuth 2.0 PKCE (`S256`) browser sign-in flow for OpenAI or Google Gemini.
/// Explicitly rejects Anthropic/Claude.
///
/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_ai_oauth_start_json(
    provider: *const c_char,
    client_id: *const c_char,
    client_secret: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        clear_last_error();
        let Some(rt) = runtime() else {
            return json_err("internal", "tokio runtime unavailable");
        };
        let prov = match parse_ai_provider(&c_str_to_rust(provider)) {
            Ok(p) => p,
            Err(e) => return json_err("invalid_argument", &e),
        };
        let cid = c_str_to_rust(client_id);
        let secret_raw = Zeroizing::new(c_str_to_rust(client_secret));
        let secret_opt = if secret_raw.trim().is_empty() {
            None
        } else {
            Some(secret_raw.as_str())
        };
        let flow = match rt.block_on(start_oauth_loopback(prov, &cid, secret_opt, None)) {
            Ok(f) => f,
            Err(e) => return json_err(qb_error_code_str(e.code()), e.message()),
        };
        drop(secret_raw);

        let authorize_url = flow.authorize_url.clone();
        let redirect_uri = flow.redirect_uri.clone();
        let flow_id = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut map) = oauth_flows().lock() {
            map.insert(flow_id, flow);
        } else {
            return json_err("internal", "oauth flow map lock poisoned");
        }
        json_ok(&OAuthStartResponse {
            flow_id,
            authorize_url,
            redirect_uri,
        })
    })
}

/// Wait for the local OAuth callback and exchange the PKCE authorization code for tokens.
#[unsafe(no_mangle)]
pub extern "C" fn qb_ai_oauth_wait_json(flow_id: u64, timeout_secs: u64) -> *mut c_char {
    ffi_guard_ptr(|| {
        clear_last_error();
        let Some(rt) = runtime() else {
            return json_err("internal", "tokio runtime unavailable");
        };
        let flow = match oauth_flows().lock() {
            Ok(mut map) => map.remove(&flow_id),
            Err(_) => return json_err("internal", "oauth flow map lock poisoned"),
        };
        let Some(flow) = flow else {
            return json_err(
                "not_found",
                "OAuth sign-in flow was cancelled or already completed",
            );
        };
        match rt.block_on(flow.wait_and_exchange(timeout_secs)) {
            Ok(tok) => json_ok(&tok),
            Err(e) => json_err(qb_error_code_str(e.code()), e.message()),
        }
    })
}

/// Cancel an in-progress local loopback OAuth flow and close its listener socket.
#[unsafe(no_mangle)]
pub extern "C" fn qb_ai_oauth_cancel(flow_id: u64) {
    ffi_guard_void(|| {
        if let Ok(mut map) = oauth_flows().lock() {
            let _ = map.remove(&flow_id);
        }
    });
}

/// Refresh an expired OAuth access token using the stored refresh token.
///
/// # Safety
/// Every non-null `*const c_char` argument must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_ai_oauth_refresh_json(
    provider: *const c_char,
    client_id: *const c_char,
    client_secret: *const c_char,
    refresh_token: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        clear_last_error();
        let Some(rt) = runtime() else {
            return json_err("internal", "tokio runtime unavailable");
        };
        let prov = match parse_ai_provider(&c_str_to_rust(provider)) {
            Ok(p) => p,
            Err(e) => return json_err("invalid_argument", &e),
        };
        let cid = c_str_to_rust(client_id);
        let secret_raw = Zeroizing::new(c_str_to_rust(client_secret));
        let rtok_raw = Zeroizing::new(c_str_to_rust(refresh_token));
        let secret_opt = if secret_raw.trim().is_empty() {
            None
        } else {
            Some(secret_raw.as_str())
        };
        let res = rt.block_on(refresh_oauth_token(prov, &cid, secret_opt, &rtok_raw, None));
        drop(secret_raw);
        drop(rtok_raw);
        match res {
            Ok(tok) => json_ok(&tok),
            Err(e) => json_err(qb_error_code_str(e.code()), e.message()),
        }
    })
}

fn resolve_secret_vault_dir(
    vault_dir: *const c_char,
) -> Result<std::path::PathBuf, qb_core::QbError> {
    let raw = c_str_to_rust(vault_dir);
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        qb_storage::default_secret_vault_dir()
    } else {
        Ok(std::path::PathBuf::from(trimmed))
    }
}

/// Encrypt and persist a secret in QryBase's self-contained AES-256-GCM `secrets.qbvault`.
/// Passing an empty `vault_dir` uses QryBase's default local config directory.
///
/// # Safety
/// Pointer arguments must be valid NUL-terminated UTF-8 C strings (or NULL for `vault_dir`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_secret_set_json(
    vault_dir: *const c_char,
    namespace: *const c_char,
    account: *const c_char,
    value: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let dir = match resolve_secret_vault_dir(vault_dir) {
            Ok(d) => d,
            Err(e) => return json_err(qb_error_code_str(e.code()), e.message()),
        };
        let ns = c_str_to_rust(namespace);
        let acct = c_str_to_rust(account);
        let val = Zeroizing::new(c_str_to_rust(value));
        match qb_storage::save_local_secret(&dir, &ns, &acct, &val) {
            Ok(()) => json_ok(&serde_json::json!({ "ok": true })),
            Err(e) => json_err(qb_error_code_str(e.code()), e.message()),
        }
    })
}

/// Decrypt and retrieve a secret from QryBase's self-contained AES-256-GCM `secrets.qbvault`.
/// Returns `{"found":true,"value":"..."}` or `{"found":false,"value":null}`.
///
/// # Safety
/// Pointer arguments must be valid NUL-terminated UTF-8 C strings (or NULL for `vault_dir`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_secret_get_json(
    vault_dir: *const c_char,
    namespace: *const c_char,
    account: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let dir = match resolve_secret_vault_dir(vault_dir) {
            Ok(d) => d,
            Err(e) => return json_err(qb_error_code_str(e.code()), e.message()),
        };
        let ns = c_str_to_rust(namespace);
        let acct = c_str_to_rust(account);
        match qb_storage::load_local_secret(&dir, &ns, &acct) {
            Ok(Some(val)) => json_ok(&serde_json::json!({ "found": true, "value": val.as_str() })),
            Ok(None) => {
                json_ok(&serde_json::json!({ "found": false, "value": serde_json::Value::Null }))
            }
            Err(e) => json_err(qb_error_code_str(e.code()), e.message()),
        }
    })
}

/// Delete a secret entry from QryBase's self-contained AES-256-GCM `secrets.qbvault`.
///
/// # Safety
/// Pointer arguments must be valid NUL-terminated UTF-8 C strings (or NULL for `vault_dir`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_secret_delete_json(
    vault_dir: *const c_char,
    namespace: *const c_char,
    account: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let dir = match resolve_secret_vault_dir(vault_dir) {
            Ok(d) => d,
            Err(e) => return json_err(qb_error_code_str(e.code()), e.message()),
        };
        let ns = c_str_to_rust(namespace);
        let acct = c_str_to_rust(account);
        match qb_storage::delete_local_secret(&dir, &ns, &acct) {
            Ok(()) => json_ok(&serde_json::json!({ "ok": true })),
            Err(e) => json_err(qb_error_code_str(e.code()), e.message()),
        }
    })
}

/// List stored account keys under `namespace` in `secrets.qbvault` (returns account names only, never secret values).
///
/// # Safety
/// Pointer arguments must be valid NUL-terminated UTF-8 C strings (or NULL for `vault_dir`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_secret_list_accounts_json(
    vault_dir: *const c_char,
    namespace: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        let dir = match resolve_secret_vault_dir(vault_dir) {
            Ok(d) => d,
            Err(e) => return json_err(qb_error_code_str(e.code()), e.message()),
        };
        let ns = c_str_to_rust(namespace);
        match qb_storage::list_local_secret_accounts(&dir, &ns) {
            Ok(accounts) => json_ok(&serde_json::json!({ "accounts": accounts })),
            Err(e) => json_err(qb_error_code_str(e.code()), e.message()),
        }
    })
}

fn is_array_sql_type(ty: &str) -> bool {
    let trimmed = ty.trim();
    trimmed.ends_with("[]") || trimmed.starts_with('_') || trimmed.contains("ARRAY")
}

fn is_integer_sql_type(ty: &str) -> bool {
    if is_array_sql_type(ty) {
        return false;
    }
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

/// Legacy sentinel-based parser used only by older string-only FFI signatures where
/// callers cannot pass a separate `is_null` flag.
fn parse_typed_cell_legacy(raw: &str, col_type: Option<&str>) -> CellValue {
    parse_typed_cell(raw, raw == "NULL", col_type)
}

/// Convert a string cell input to a typed `CellValue` honoring introspected schema column types
/// and an explicit `is_null` boolean (so literal text `"NULL"` is preserved losslessly!).
fn parse_typed_cell(raw: &str, is_null: bool, col_type: Option<&str>) -> CellValue {
    if is_null {
        return CellValue::Null;
    }
    if let Some(ty) = col_type {
        if is_array_sql_type(ty) {
            return CellValue::Text(raw.to_owned());
        }
        if is_integer_sql_type(ty) {
            return match raw.parse::<i64>() {
                Ok(i) => CellValue::Int64(i),
                Err(_) => CellValue::Text(raw.to_owned()),
            };
        }
        if ty.contains("NUMERIC") || ty.contains("DECIMAL") {
            return CellValue::Decimal(raw.to_owned());
        }
        if ty.contains("REAL") || ty.contains("FLOAT") || ty.contains("DOUBLE") {
            return match raw.parse::<f64>() {
                Ok(f) if f.is_finite() => CellValue::Float64(f),
                _ => CellValue::Text(raw.to_owned()),
            };
        }
        if ty.contains("BOOL") {
            return match raw.to_ascii_lowercase().as_str() {
                "true" | "1" | "t" => CellValue::Bool(true),
                "false" | "0" | "f" => CellValue::Bool(false),
                _ => CellValue::Text(raw.to_owned()),
            };
        }
        // TEXT, VARCHAR, CHAR, UUID, TIMESTAMP, INTERVAL, POINT, JSON, etc. stay exact strings.
        return CellValue::Text(raw.to_owned());
    }

    // Fallback when schema has not been introspected yet: avoid stripping leading zeroes
    // ("01234", "-01234"), leading '+' (E.164 phone numbers like "+14155550199"), or "-0".
    let digits = raw.strip_prefix('-').unwrap_or(raw);
    let has_leading_zero = digits.len() > 1 && digits.starts_with('0');
    if !raw.starts_with('+')
        && raw != "-0"
        && !has_leading_zero
        && let Ok(i) = raw.parse::<i64>()
    {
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
        let h = unsafe { qb_sqlite_open(mem.as_ptr()) };
        assert_ne!(h, 0);

        // Multi-statement script execution
        let script = CString::new(
            "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT, zip TEXT, role TEXT);
             INSERT INTO users VALUES (1, 'Maya Lin', '01234', 'member');",
        )?;
        let p = unsafe { qb_session_execute_query_json(h, script.as_ptr(), 100) };
        unsafe { qb_string_free(p) };

        // Introspect schema so column_types caches zip=TEXT and id=INTEGER
        let empty = CString::new("")?;
        let intro = unsafe { qb_session_introspect_schema_json(h, empty.as_ptr()) };
        unsafe { qb_string_free(intro) };

        // Stage edit preserving leading zero on TEXT column `zip`
        let pk_col = CString::new("id")?;
        let pk_val = CString::new("1")?;
        let col = CString::new("zip")?;
        let old_v = CString::new("01234")?;
        let new_v = CString::new("02138")?;
        let st = unsafe {
            qb_session_stage_edit_json(
                h,
                pk_col.as_ptr(),
                pk_val.as_ptr(),
                col.as_ptr(),
                old_v.as_ptr(),
                new_v.as_ptr(),
            )
        };
        let st_str = c_str_to_rust(st);
        assert!(st_str.contains("\"pending_count\":1"));
        unsafe { qb_string_free(st) };

        let tbl = CString::new("users")?;
        let alert = CString::new("alert")?;
        let prev =
            unsafe { qb_session_preview_sql_json(h, empty.as_ptr(), tbl.as_ptr(), alert.as_ptr()) };
        let prev_str = c_str_to_rust(prev);
        assert!(
            prev_str.contains("'02138'"),
            "expected quoted zip '02138', got {prev_str}"
        );
        unsafe { qb_string_free(prev) };

        // Stage insert + undo + redo
        let tid = CString::new("tmp-1")?;
        let ins_vals = CString::new(r#"{"id":"2","name":"Liam","zip":"09999","role":"admin"}"#)?;
        let st_ins = unsafe { qb_session_stage_insert_json(h, tid.as_ptr(), ins_vals.as_ptr()) };
        assert!(c_str_to_rust(st_ins).contains("\"pending_count\":2"));
        unsafe { qb_string_free(st_ins) };

        let undo_p = qb_session_undo_json(h);
        assert!(c_str_to_rust(undo_p).contains("\"pending_count\":1"));
        unsafe { qb_string_free(undo_p) };

        let redo_p = qb_session_redo_json(h);
        assert!(c_str_to_rust(redo_p).contains("\"pending_count\":2"));
        unsafe { qb_string_free(redo_p) };

        // Safe Mode checked commit MUST refuse unconfirmed Alert commit!
        let blocked_commit = unsafe {
            qb_session_commit_staged_checked_json(
                h,
                empty.as_ptr(),
                tbl.as_ptr(),
                alert.as_ptr(),
                0,
                0,
            )
        };
        let blocked_str = c_str_to_rust(blocked_commit);
        assert!(
            blocked_str.contains("safe_mode_confirmation_required"),
            "expected Safe Mode block, got {blocked_str}"
        );
        unsafe { qb_string_free(blocked_commit) };

        // Commit both edit & insert atomically with explicit confirmation
        let commit_p = unsafe {
            qb_session_commit_staged_checked_json(
                h,
                empty.as_ptr(),
                tbl.as_ptr(),
                alert.as_ptr(),
                1,
                0,
            )
        };
        let commit_str = c_str_to_rust(commit_p);
        assert!(commit_str.contains("\"affected_rows\":2"));
        assert!(commit_str.contains("\"rewind_entries\""));
        unsafe { qb_string_free(commit_p) };

        // Stage delete & commit
        let pk2 = CString::new("2")?;
        let orig2 = CString::new(r#"{"id":"2","name":"Liam","zip":"09999","role":"admin"}"#)?;
        let del_p = unsafe {
            qb_session_stage_delete_json(h, pk_col.as_ptr(), pk2.as_ptr(), orig2.as_ptr())
        };
        assert!(c_str_to_rust(del_p).contains("\"pending_count\":1"));
        unsafe { qb_string_free(del_p) };

        let commit_del = unsafe { qb_session_commit_staged_json(h, empty.as_ptr(), tbl.as_ptr()) };
        assert!(c_str_to_rust(commit_del).contains("\"affected_rows\":1"));
        unsafe { qb_string_free(commit_del) };

        // Build browse SQL via qb_session
        let filters =
            CString::new(r#"[{"column":"zip","op":"contains","value":"021","join_or":false}]"#)?;
        let order_col = CString::new("id")?;
        let browse_p = unsafe {
            qb_session_build_browse_sql_json(
                h,
                empty.as_ptr(),
                tbl.as_ptr(),
                filters.as_ptr(),
                empty.as_ptr(),
                order_col.as_ptr(),
                1,
                50,
                0,
            )
        };
        let browse_str = c_str_to_rust(browse_p);
        assert!(browse_str.contains("ORDER BY \\\"id\\\" DESC LIMIT 50 OFFSET 0"));
        unsafe { qb_string_free(browse_p) };

        // Reject SQL injection in raw_where
        let evil_where = CString::new("1=1; DROP TABLE users")?;
        let evil_browse = unsafe {
            qb_session_build_browse_sql_json(
                h,
                empty.as_ptr(),
                tbl.as_ptr(),
                empty.as_ptr(),
                evil_where.as_ptr(),
                empty.as_ptr(),
                0,
                50,
                0,
            )
        };
        assert!(c_str_to_rust(evil_browse).contains("\"error\""));
        unsafe { qb_string_free(evil_browse) };

        // Read-only :memory: SQLite must reject writes (PRAGMA query_only = ON)!
        let ro_h = unsafe { qb_sqlite_open_read_only(mem.as_ptr()) };
        assert_ne!(ro_h, 0);
        let ro_write = CString::new("CREATE TABLE nope (id INT);")?;
        let ro_res = unsafe { qb_session_execute_query_json(ro_h, ro_write.as_ptr(), 10) };
        assert!(c_str_to_rust(ro_res).contains("\"error\""));
        unsafe { qb_string_free(ro_res) };
        qb_session_close(ro_h);

        // Verify qb_last_error captures bad open diagnostics & unknown tls_mode fails closed.
        let bad_host = CString::new("127.0.0.1")?;
        let bad_user = CString::new("nobody")?;
        let bad_db = CString::new("missing")?;
        let bad_tls = CString::new("verify-typo")?;
        let bad_tls_h = unsafe {
            qb_postgres_open_tls(
                bad_host.as_ptr(),
                5432,
                bad_user.as_ptr(),
                empty.as_ptr(),
                bad_db.as_ptr(),
                bad_tls.as_ptr(),
                empty.as_ptr(),
            )
        };
        assert_eq!(bad_tls_h, 0);
        let tls_err_p = qb_last_error();
        assert!(c_str_to_rust(tls_err_p).contains("unsupported tls_mode"));
        unsafe { qb_string_free(tls_err_p) };

        let bad_h = unsafe {
            qb_postgres_open(
                bad_host.as_ptr(),
                1,
                bad_user.as_ptr(),
                empty.as_ptr(),
                bad_db.as_ptr(),
            )
        };
        assert_eq!(bad_h, 0);
        let err_p = qb_last_error();
        assert!(!c_str_to_rust(err_p).is_empty());
        unsafe { qb_string_free(err_p) };

        qb_session_close(h);
        Ok(())
    }

    #[test]
    fn ffi_composite_pk_per_table_ledgers_and_literal_null_text()
    -> Result<(), Box<dyn std::error::Error>> {
        let mem = CString::new(":memory:")?;
        let h = unsafe { qb_sqlite_open(mem.as_ptr()) };
        assert_ne!(h, 0);

        let setup = CString::new(
            "CREATE TABLE memberships (org_id INTEGER, user_id INTEGER, label TEXT, PRIMARY KEY (org_id, user_id));
             CREATE TABLE audit (id INTEGER PRIMARY KEY, note TEXT);
             INSERT INTO memberships VALUES (10, 1, 'alpha'), (10, 2, 'beta');
             INSERT INTO audit VALUES (1, 'keep');",
        )?;
        let p = unsafe { qb_session_execute_query_json(h, setup.as_ptr(), 100) };
        unsafe { qb_string_free(p) };
        let empty = CString::new("")?;
        let intro = unsafe { qb_session_introspect_schema_json(h, empty.as_ptr()) };
        unsafe { qb_string_free(intro) };

        // Stage edit using composite PK and literal text value "NULL" (is_null = 0).
        let tbl_m = CString::new("memberships")?;
        let tbl_a = CString::new("audit")?;
        let pk_json = CString::new(
            r#"[{"col":"org_id","val":"10","is_null":false},{"col":"user_id","val":"2","is_null":false}]"#,
        )?;
        let col = CString::new("label")?;
        let old_v = CString::new("beta")?;
        let new_v = CString::new("NULL")?;
        let st = unsafe {
            qb_session_stage_edit_pk_json(
                h,
                empty.as_ptr(),
                tbl_m.as_ptr(),
                pk_json.as_ptr(),
                col.as_ptr(),
                old_v.as_ptr(),
                0,
                new_v.as_ptr(),
                0,
            )
        };
        assert!(c_str_to_rust(st).contains("\"pending_count\":1"));
        unsafe { qb_string_free(st) };

        // Preview on unrelated table `audit` MUST have 0 statements (no cross-table contamination!).
        let off = CString::new("off")?;
        let prev_a =
            unsafe { qb_session_preview_sql_json(h, empty.as_ptr(), tbl_a.as_ptr(), off.as_ptr()) };
        assert!(c_str_to_rust(prev_a).contains("\"statements\":[]"));
        unsafe { qb_string_free(prev_a) };

        // Preview on `memberships` MUST include BOTH PK columns and quoted literal `'NULL'`.
        let prev_m =
            unsafe { qb_session_preview_sql_json(h, empty.as_ptr(), tbl_m.as_ptr(), off.as_ptr()) };
        let prev_m_str = c_str_to_rust(prev_m);
        assert!(prev_m_str.contains("\\\"org_id\\\" = 10"));
        assert!(prev_m_str.contains("\\\"user_id\\\" = 2"));
        assert!(
            prev_m_str.contains("'NULL'"),
            "expected quoted literal 'NULL', got {prev_m_str}"
        );
        unsafe { qb_string_free(prev_m) };

        // Commit and verify only row (10, 2) updated to literal "NULL".
        let comm = unsafe { qb_session_commit_staged_json(h, empty.as_ptr(), tbl_m.as_ptr()) };
        assert!(c_str_to_rust(comm).contains("\"affected_rows\":1"));
        unsafe { qb_string_free(comm) };

        // Malformed JSON passed to compare_schemas MUST return error, never DROP TABLE.
        let bad_json = CString::new("{not-json")?;
        let empty_arr = CString::new("[]")?;
        let pg = CString::new("postgres")?;
        let cmp =
            unsafe { qb_compare_schemas_json(bad_json.as_ptr(), empty_arr.as_ptr(), pg.as_ptr()) };
        assert!(c_str_to_rust(cmp).contains("\"error\""));
        unsafe { qb_string_free(cmp) };

        qb_session_close(h);
        Ok(())
    }

    #[test]
    fn parse_typed_cell_preserves_numeric_precision_and_non_integer_types() {
        assert_eq!(
            parse_typed_cell("12345678901234567890.01", false, Some("NUMERIC(22,2)")),
            CellValue::Decimal("12345678901234567890.01".to_owned())
        );
        // Literal "NULL" with is_null=false stays Text("NULL")!
        assert_eq!(
            parse_typed_cell("NULL", false, Some("TEXT")),
            CellValue::Text("NULL".to_owned())
        );
        assert_eq!(
            parse_typed_cell("anything", true, Some("TEXT")),
            CellValue::Null
        );
        // Arrays, INTERVAL, POINT must stay Text, and signed leading zeroes stay Text.
        assert_eq!(
            parse_typed_cell("{1,2}", false, Some("INT4[]")),
            CellValue::Text("{1,2}".to_owned())
        );
        assert_eq!(
            parse_typed_cell("{1,2}", false, Some("_INT4")),
            CellValue::Text("{1,2}".to_owned())
        );
        assert_eq!(
            parse_typed_cell("42", false, Some("INTERVAL")),
            CellValue::Text("42".to_owned())
        );
        assert_eq!(
            parse_typed_cell("(1,2)", false, Some("POINT")),
            CellValue::Text("(1,2)".to_owned())
        );
        assert_eq!(
            parse_typed_cell("-01234", false, None),
            CellValue::Text("-01234".to_owned())
        );
        assert_eq!(
            parse_typed_cell("42", false, Some("INT4")),
            CellValue::Int64(42)
        );
        // Embedded NUL byte must not corrupt C string JSON return.
        let p = to_c_string("{\"ok\":\"a\0b\"}".to_owned());
        assert_eq!(c_str_to_rust(p), "{\"ok\":\"ab\"}");
        unsafe { qb_string_free(p) };
    }

    #[test]
    fn ffi_ai_blocks_claude_oauth_and_starts_cancels_openai_loopback()
    -> Result<(), Box<dyn std::error::Error>> {
        let blocked_json = CString::new(
            r#"{"provider":"anthropic","auth_mode":"oauth_bearer","model":"claude-sonnet-4-6","credential":"tok","privacy_policy":"always","user_approved_session":true,"dialect":"postgres","question":"ping"}"#,
        )?;
        let resp_p = unsafe { qb_ai_complete_json(blocked_json.as_ptr()) };
        let resp = c_str_to_rust(resp_p);
        unsafe { qb_string_free(resp_p) };
        assert!(
            resp.contains("permission_denied"),
            "expected Claude OAuth permission_denied, got {resp}"
        );

        let claude = CString::new("anthropic")?;
        let cid = CString::new("oaiapp_test123")?;
        let empty = CString::new("")?;
        let claude_oauth =
            unsafe { qb_ai_oauth_start_json(claude.as_ptr(), cid.as_ptr(), empty.as_ptr()) };
        let claude_oauth_str = c_str_to_rust(claude_oauth);
        unsafe { qb_string_free(claude_oauth) };
        assert!(
            claude_oauth_str.contains("permission_denied"),
            "expected Claude OAuth start rejection, got {claude_oauth_str}"
        );

        let openai = CString::new("openai")?;
        let oai_start =
            unsafe { qb_ai_oauth_start_json(openai.as_ptr(), cid.as_ptr(), empty.as_ptr()) };
        let oai_str = c_str_to_rust(oai_start);
        unsafe { qb_string_free(oai_start) };
        let parsed: serde_json::Value = serde_json::from_str(&oai_str)?;
        let flow_id = parsed["flow_id"].as_u64().unwrap_or(0);
        assert_ne!(flow_id, 0);
        assert!(
            parsed["authorize_url"]
                .as_str()
                .unwrap_or("")
                .starts_with("https://auth.openai.com/api/accounts/authorize?")
        );
        qb_ai_oauth_cancel(flow_id);
        Ok(())
    }

    #[test]
    fn ffi_secret_vault_roundtrips_lists_and_deletes() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!(
            "qrybase-ffi-secret-vault-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let dir_c = CString::new(dir.to_string_lossy().as_ref())?;
        let ns = CString::new("connections")?;
        let acct = CString::new("conn-42")?;
        let secret = CString::new("top-secret-pw")?;

        let set_p = unsafe {
            qb_secret_set_json(dir_c.as_ptr(), ns.as_ptr(), acct.as_ptr(), secret.as_ptr())
        };
        assert!(c_str_to_rust(set_p).contains("\"ok\":true"));
        unsafe { qb_string_free(set_p) };

        let get_p = unsafe { qb_secret_get_json(dir_c.as_ptr(), ns.as_ptr(), acct.as_ptr()) };
        let got: serde_json::Value = serde_json::from_str(&c_str_to_rust(get_p))?;
        unsafe { qb_string_free(get_p) };
        assert_eq!(got["found"].as_bool(), Some(true));
        assert_eq!(got["value"].as_str(), Some("top-secret-pw"));

        let list_p = unsafe { qb_secret_list_accounts_json(dir_c.as_ptr(), ns.as_ptr()) };
        let listed: serde_json::Value = serde_json::from_str(&c_str_to_rust(list_p))?;
        unsafe { qb_string_free(list_p) };
        assert_eq!(listed["accounts"], serde_json::json!(["conn-42"]));

        let del_p = unsafe { qb_secret_delete_json(dir_c.as_ptr(), ns.as_ptr(), acct.as_ptr()) };
        assert!(c_str_to_rust(del_p).contains("\"ok\":true"));
        unsafe { qb_string_free(del_p) };

        let get_after = unsafe { qb_secret_get_json(dir_c.as_ptr(), ns.as_ptr(), acct.as_ptr()) };
        let after_val: serde_json::Value = serde_json::from_str(&c_str_to_rust(get_after))?;
        unsafe { qb_string_free(get_after) };
        assert_eq!(after_val["found"].as_bool(), Some(false));

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}
