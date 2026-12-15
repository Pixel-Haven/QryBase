//! `qrybase` CLI — headless database querying (SQLite & PostgreSQL), schema introspection,
//! SQL formatting, TablePlus import, and MCP stdio server.

use qb_core::{ColumnarResultSet, SafeModeLevel};
use qb_driver_kafka::{KafkaDriver, sasl::SaslMechanism};
use qb_driver_postgres::PostgresDriver;
use qb_driver_sqlite::SqliteDriver;
use qb_export::{ExportFormat, export_result_set};
use qb_foreign_import::{import_connection_url, import_kafka_config, import_tableplus_plist_xml};
use qb_mcp::{JsonRpcError, JsonRpcResponse, handle_mcp_json_value};
use qb_sql::{
    SqlDialect, StatementSafetyClass, beautify_sql, evaluate_kafka_safe_mode, evaluate_safe_mode,
    split_statements,
};
use serde_json::Value;
use std::io::{self, BufRead, Read, Write};
use std::path::Path;
use std::process::ExitCode;
use zeroize::Zeroizing;

const MAX_MCP_LINE_BYTES: usize = 2 * 1024 * 1024;
const DEFAULT_QUERY_LIMIT: usize = 1000;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        print_usage();
        return ExitCode::from(2);
    }

    match args[1].as_str() {
        "version" => {
            if args.len() > 2 {
                eprintln!("unexpected arguments to 'version'");
                return ExitCode::from(2);
            }
            println!("qrybase {} (by PixelHaven)", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        "beautify" => run_beautify(&args[2..]),
        "import-tableplus" => run_import_tableplus(&args[2..]),
        "import-kafka" => run_import_kafka(&args[2..]),
        "introspect" => run_introspect(&args[2..]),
        "query" => run_query(&args[2..]),
        "mcp" => run_mcp_stdio(&args[2..]),
        "-h" | "--help" | "help" => {
            print_usage();
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("unknown subcommand: {other}");
            print_usage();
            ExitCode::from(2)
        }
    }
}

fn parse_dialect(raw: &str) -> Result<SqlDialect, String> {
    match raw.to_ascii_lowercase().as_str() {
        "postgres" | "postgresql" => Ok(SqlDialect::Postgres),
        "sqlite" => Ok(SqlDialect::Sqlite),
        "mysql" => Ok(SqlDialect::Mysql),
        "duckdb" => Ok(SqlDialect::Duckdb),
        "mssql" => Ok(SqlDialect::Mssql),
        "clickhouse" => Ok(SqlDialect::Clickhouse),
        other => Err(format!(
            "unsupported dialect '{other}' (expected postgres|sqlite|mysql|duckdb|mssql|clickhouse)"
        )),
    }
}

fn parse_format(raw: &str) -> Result<ExportFormat, String> {
    match raw.to_ascii_lowercase().as_str() {
        "csv" => Ok(ExportFormat::Csv),
        "tsv" => Ok(ExportFormat::Tsv),
        "json" => Ok(ExportFormat::Json),
        "jsonl" => Ok(ExportFormat::Jsonl),
        "markdown" | "md" => Ok(ExportFormat::Markdown),
        "sql" => Ok(ExportFormat::SqlInsert),
        "html" => Ok(ExportFormat::Html),
        other => Err(format!(
            "unsupported format '{other}' (expected csv|tsv|json|jsonl|markdown|sql|html)"
        )),
    }
}

fn run_beautify(args: &[String]) -> ExitCode {
    let mut dialect = SqlDialect::Postgres;
    let mut positionals: Vec<&str> = Vec::new();
    let mut i = 0;
    let mut end_of_flags = false;
    while i < args.len() {
        let a = args[i].as_str();
        if !end_of_flags && a == "--" {
            end_of_flags = true;
            i += 1;
            continue;
        }
        if !end_of_flags && a == "--dialect" {
            let Some(val) = args.get(i + 1) else {
                eprintln!("--dialect requires a value");
                return ExitCode::from(2);
            };
            match parse_dialect(val) {
                Ok(d) => dialect = d,
                Err(e) => {
                    eprintln!("{e}");
                    return ExitCode::from(2);
                }
            }
            i += 2;
            continue;
        }
        if !end_of_flags && a.starts_with('-') && a != "-" {
            eprintln!("unknown flag for beautify: {a}");
            return ExitCode::from(2);
        }
        positionals.push(a);
        i += 1;
    }

    if positionals.len() > 1 {
        eprintln!(
            "usage: qrybase beautify [<sql>|'-'] [--dialect postgres|sqlite|mysql|duckdb|mssql|clickhouse]"
        );
        return ExitCode::from(2);
    }

    let sql = match positionals.first().copied() {
        Some(s) if s != "-" => s.to_owned(),
        _ => {
            let mut buf = String::new();
            if let Err(e) = io::stdin().read_to_string(&mut buf) {
                eprintln!("stdin read error: {e}");
                return ExitCode::FAILURE;
            }
            buf
        }
    };
    println!("{}", beautify_sql(&sql, dialect));
    ExitCode::SUCCESS
}

fn run_import_tableplus(args: &[String]) -> ExitCode {
    if args.len() != 1 || args[0].starts_with('-') {
        eprintln!("usage: qrybase import-tableplus <Connections.plist>");
        return ExitCode::from(2);
    }
    let path = &args[0];
    match std::fs::read_to_string(path).map_err(|e| e.to_string()) {
        Ok(xml) => match import_tableplus_plist_xml(&xml) {
            Ok(conns) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&conns).unwrap_or_default()
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("import error: {e}");
                ExitCode::FAILURE
            }
        },
        Err(e) => {
            eprintln!("read error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_import_kafka(args: &[String]) -> ExitCode {
    let mut format = "auto".to_owned();
    let mut file_path: Option<&str> = None;
    let mut i = 0usize;
    while i < args.len() {
        if args[i] == "--format" {
            let Some(val) = args.get(i + 1) else {
                eprintln!("--format requires auto|redpanda|lenses|properties");
                return ExitCode::from(2);
            };
            format = val.clone();
            i += 2;
            continue;
        }
        if args[i].starts_with('-') {
            eprintln!("unknown flag for import-kafka: {}", args[i]);
            return ExitCode::from(2);
        }
        if file_path.is_none() {
            file_path = Some(args[i].as_str());
        } else {
            eprintln!(
                "usage: qrybase import-kafka <config-file> [--format auto|redpanda|lenses|properties]"
            );
            return ExitCode::from(2);
        }
        i += 1;
    }
    let Some(path) = file_path else {
        eprintln!(
            "usage: qrybase import-kafka <config-file> [--format auto|redpanda|lenses|properties]"
        );
        return ExitCode::from(2);
    };
    match std::fs::read_to_string(path).map_err(|e| e.to_string()) {
        Ok(raw) => match import_kafka_config(&raw, &format, None) {
            Ok(conns) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&conns).unwrap_or_default()
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("import error: {e}");
                ExitCode::FAILURE
            }
        },
        Err(e) => {
            eprintln!("read error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn open_sqlite_target(target: &str, read_only: bool) -> Result<SqliteDriver, String> {
    if target == ":memory:" {
        if read_only {
            SqliteDriver::open_in_memory_read_only().map_err(|e| e.to_string())
        } else {
            SqliteDriver::open_in_memory().map_err(|e| e.to_string())
        }
    } else if read_only {
        SqliteDriver::open_file_read_only(Path::new(target)).map_err(|e| e.to_string())
    } else {
        SqliteDriver::open_file(Path::new(target)).map_err(|e| e.to_string())
    }
}

fn percent_decode(raw: &str) -> Zeroizing<String> {
    let bytes = raw.as_bytes();
    let mut out = Zeroizing::new(Vec::with_capacity(bytes.len()));
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && bytes[i + 1].is_ascii_hexdigit()
            && bytes[i + 2].is_ascii_hexdigit()
            && let Ok(hex) = core::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    Zeroizing::new(String::from_utf8_lossy(&out).into_owned())
}

fn resolve_postgres_password(url: &str) -> Option<Zeroizing<String>> {
    let url_pw = (|| {
        let rest = url.trim().split_once("://")?.1;
        let before_frag = rest.split_once('#').map_or(rest, |(b, _)| b);
        let before_query = before_frag.split_once('?').map_or(before_frag, |(b, _)| b);
        let authority = before_query
            .split_once('/')
            .map_or(before_query, |(a, _)| a);
        let userinfo = authority.rsplit_once('@')?.0;
        let (_, pw) = userinfo.split_once(':')?;
        if pw.is_empty() {
            None
        } else {
            Some(percent_decode(pw))
        }
    })();
    if url_pw.is_some() {
        return url_pw;
    }
    std::env::var("PGPASSWORD")
        .ok()
        .filter(|v| !v.is_empty())
        .map(Zeroizing::new)
}

fn is_postgres_target(target: &str) -> bool {
    let low = target.trim().to_ascii_lowercase();
    low.starts_with("postgres://") || low.starts_with("postgresql://")
}

fn is_kafka_target(target: &str) -> bool {
    let low = target.trim().to_ascii_lowercase();
    low.starts_with("kafka://") || low.starts_with("kafkas://") || low.starts_with("redpanda://")
}

fn resolve_kafka_sasl_and_password(url: &str) -> (SaslMechanism, Option<Zeroizing<String>>) {
    let pw = resolve_postgres_password(url).or_else(|| {
        std::env::var("KAFKA_PASSWORD")
            .ok()
            .filter(|v| !v.is_empty())
            .map(Zeroizing::new)
    });
    let mech_str = url
        .split_once('?')
        .map(|(_, q)| q.split('#').next().unwrap_or(q))
        .and_then(|q| {
            q.split('&')
                .filter_map(|p| p.split_once('='))
                .find(|(k, _)| {
                    k.eq_ignore_ascii_case("sasl")
                        || k.eq_ignore_ascii_case("sasl_mechanism")
                        || k.eq_ignore_ascii_case("mechanism")
                })
                .map(|(_, v)| v.to_owned())
        })
        .unwrap_or_default();
    let mech = SaslMechanism::parse(&mech_str).unwrap_or(SaslMechanism::None);
    (mech, pw)
}

fn run_introspect(args: &[String]) -> ExitCode {
    let mut schema_name = "public".to_owned();
    let mut positionals: Vec<&str> = Vec::new();
    let mut i = 0;
    let mut end_of_flags = false;
    while i < args.len() {
        let a = args[i].as_str();
        if !end_of_flags && a == "--" {
            end_of_flags = true;
            i += 1;
            continue;
        }
        if !end_of_flags && a == "--schema" {
            let Some(val) = args.get(i + 1) else {
                eprintln!("--schema requires a value");
                return ExitCode::from(2);
            };
            schema_name = val.clone();
            i += 2;
            continue;
        }
        if !end_of_flags && a.starts_with('-') {
            eprintln!("unknown flag for introspect: {a}");
            return ExitCode::from(2);
        }
        positionals.push(a);
        i += 1;
    }

    let target_owned: Zeroizing<String>;
    let target = match positionals.as_slice() {
        [t] => t.trim(),
        [] => match std::env::var("QRYBASE_DATABASE_URL") {
            Ok(v) if !v.trim().is_empty() => {
                target_owned = Zeroizing::new(v);
                target_owned.trim()
            }
            _ => {
                eprintln!(
                    "usage: qrybase introspect <sqlite-file|postgres://...> [--schema public]"
                );
                return ExitCode::from(2);
            }
        },
        _ => {
            eprintln!("usage: qrybase introspect <sqlite-file|postgres://...> [--schema public]");
            return ExitCode::from(2);
        }
    };

    if is_kafka_target(target) {
        let cfg = match import_connection_url(target, None) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("invalid Kafka connection URL: {e}");
                return ExitCode::from(2);
            }
        };
        let (sasl_mech, pw) = resolve_kafka_sasl_and_password(target);
        let Ok(rt) = tokio::runtime::Runtime::new() else {
            eprintln!("failed to start async runtime");
            return ExitCode::FAILURE;
        };
        let res = rt.block_on(async {
            let mut drv = KafkaDriver::connect_tcp_with_tls(
                &cfg.host,
                cfg.port,
                cfg.username.as_deref(),
                pw.as_deref().map(String::as_str),
                sasl_mech,
                cfg.tls_mode,
                cfg.tls_ca_path.as_deref().map(Path::new),
            )
            .await?;
            drv.introspect_schema().await
        });
        match res {
            Ok(schema) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&schema).unwrap_or_default()
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("introspect error: {e}");
                ExitCode::FAILURE
            }
        }
    } else if is_postgres_target(target) {
        let cfg = match import_connection_url(target, None) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("invalid PostgreSQL connection URL: {e}");
                return ExitCode::from(2);
            }
        };
        let pw = resolve_postgres_password(target);
        let Ok(rt) = tokio::runtime::Runtime::new() else {
            eprintln!("failed to start async runtime");
            return ExitCode::FAILURE;
        };
        let res = rt.block_on(async {
            let drv = PostgresDriver::connect_tcp_with_tls(
                &cfg.host,
                cfg.port,
                cfg.username.as_deref().unwrap_or("postgres"),
                pw.as_deref().map(String::as_str),
                cfg.database.as_deref().unwrap_or("postgres"),
                cfg.tls_mode,
                cfg.tls_ca_path.as_deref().map(Path::new),
            )
            .await?;
            drv.introspect_schema(&schema_name).await
        });
        match res {
            Ok(schema) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&schema).unwrap_or_default()
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("introspect error: {e}");
                ExitCode::FAILURE
            }
        }
    } else {
        match open_sqlite_target(target, true)
            .and_then(|d| d.introspect_schema().map_err(|e| e.to_string()))
        {
            Ok(schema) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&schema).unwrap_or_default()
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("introspect error: {e}");
                ExitCode::FAILURE
            }
        }
    }
}

fn run_query(args: &[String]) -> ExitCode {
    let mut safe_mode = false;
    let mut fmt = ExportFormat::Markdown;
    let mut max_rows = DEFAULT_QUERY_LIMIT;
    let mut positionals: Vec<&str> = Vec::new();
    let mut i = 0;
    let mut end_of_flags = false;
    while i < args.len() {
        let a = args[i].as_str();
        if !end_of_flags && a == "--" {
            end_of_flags = true;
            i += 1;
            continue;
        }
        if !end_of_flags && a == "--safe-mode" {
            safe_mode = true;
            i += 1;
            continue;
        }
        if !end_of_flags && a == "--format" {
            let Some(val) = args.get(i + 1) else {
                eprintln!("--format requires a value");
                return ExitCode::from(2);
            };
            match parse_format(val) {
                Ok(parsed) => fmt = parsed,
                Err(e) => {
                    eprintln!("{e}");
                    return ExitCode::from(2);
                }
            }
            i += 2;
            continue;
        }
        if !end_of_flags && a == "--limit" {
            let Some(val) = args.get(i + 1) else {
                eprintln!("--limit requires a positive integer");
                return ExitCode::from(2);
            };
            match val.parse::<usize>() {
                Ok(n) if n >= 1 => max_rows = n,
                _ => {
                    eprintln!("invalid --limit '{val}' (must be a positive integer)");
                    return ExitCode::from(2);
                }
            }
            i += 2;
            continue;
        }
        if !end_of_flags && a.starts_with('-') {
            eprintln!("unknown flag for query: {a}");
            return ExitCode::from(2);
        }
        positionals.push(a);
        i += 1;
    }

    let target_owned: Zeroizing<String>;
    let (target, sql) = match positionals.as_slice() {
        [t, s] => (t.trim(), *s),
        [s] => match std::env::var("QRYBASE_DATABASE_URL") {
            Ok(v) if !v.trim().is_empty() => {
                target_owned = Zeroizing::new(v);
                (target_owned.trim(), *s)
            }
            _ => {
                eprintln!(
                    "usage: qrybase query <sqlite-file|:memory:|postgres://...> <sql> [--format csv|tsv|json|jsonl|markdown|sql|html] [--limit N] [--safe-mode]"
                );
                return ExitCode::from(2);
            }
        },
        _ => {
            eprintln!(
                "usage: qrybase query <sqlite-file|:memory:|postgres://...> <sql> [--format csv|tsv|json|jsonl|markdown|sql|html] [--limit N] [--safe-mode]"
            );
            return ExitCode::from(2);
        }
    };

    let is_kafka = is_kafka_target(target);
    let is_pg = is_postgres_target(target);
    let dialect = if is_pg {
        SqlDialect::Postgres
    } else {
        SqlDialect::Sqlite
    };

    if safe_mode {
        let assess = if is_kafka {
            evaluate_kafka_safe_mode(sql, SafeModeLevel::Guarded)
        } else {
            evaluate_safe_mode(sql, SafeModeLevel::Guarded, dialect)
        };
        if assess.safety_class != StatementSafetyClass::ReadOnly {
            eprintln!("Safe Mode blocked write query: {}", assess.reason);
            return ExitCode::from(3);
        }
    }

    if is_kafka {
        let cfg = match import_connection_url(target, None) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("invalid Kafka connection URL: {e}");
                return ExitCode::from(2);
            }
        };
        let (sasl_mech, pw) = resolve_kafka_sasl_and_password(target);
        let Ok(rt) = tokio::runtime::Runtime::new() else {
            eprintln!("failed to start async runtime");
            return ExitCode::FAILURE;
        };
        let rs = match rt.block_on(async {
            let mut drv = KafkaDriver::connect_tcp_with_tls(
                &cfg.host,
                cfg.port,
                cfg.username.as_deref(),
                pw.as_deref().map(String::as_str),
                sasl_mech,
                cfg.tls_mode,
                cfg.tls_ca_path.as_deref().map(Path::new),
            )
            .await?;
            drv.execute_command(sql, max_rows).await
        }) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("query error: {e}");
                return ExitCode::FAILURE;
            }
        };
        let mut stdout = io::stdout().lock();
        match export_result_set(&rs, fmt, "kafka", SqlDialect::Postgres, &mut stdout) {
            Ok(()) => {
                let _ = stdout.flush();
                return ExitCode::SUCCESS;
            }
            Err(e) => {
                eprintln!("export error: {e}");
                return ExitCode::FAILURE;
            }
        }
    }

    let stmts = split_statements(sql, dialect);
    if stmts.is_empty() {
        if matches!(fmt, ExportFormat::Json | ExportFormat::Jsonl) {
            println!("{}", serde_json::json!({ "affected_rows": 0 }));
        }
        return ExitCode::SUCCESS;
    }

    let rs = if is_pg {
        let cfg = match import_connection_url(target, None) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("invalid PostgreSQL connection URL: {e}");
                return ExitCode::from(2);
            }
        };
        let pw = resolve_postgres_password(target);
        let Ok(rt) = tokio::runtime::Runtime::new() else {
            eprintln!("failed to start async runtime");
            return ExitCode::FAILURE;
        };
        match rt.block_on(async {
            let drv = PostgresDriver::connect_tcp_with_tls(
                &cfg.host,
                cfg.port,
                cfg.username.as_deref().unwrap_or("postgres"),
                pw.as_deref().map(String::as_str),
                cfg.database.as_deref().unwrap_or("postgres"),
                cfg.tls_mode,
                cfg.tls_ca_path.as_deref().map(Path::new),
            )
            .await?;
            if safe_mode {
                // Defense-in-depth: enforce PostgreSQL session-level AND explicit single READ ONLY
                // transaction so `set_config('default_transaction_read_only', 'off', false)` cannot
                // upgrade a subsequent statement in a multi-statement script.
                drv.execute_query("SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY", None)
                    .await?;
                drv.execute_query("BEGIN TRANSACTION READ ONLY", None)
                    .await?;
            }
            let exec_res = if stmts.len() == 1 {
                drv.execute_query(&stmts[0].text, Some(max_rows)).await
            } else {
                let mut last_rs = ColumnarResultSet::new(Vec::new());
                let mut total_affected = 0u64;
                let mut total_ms = 0u64;
                let mut err_out = None;
                for stmt in &stmts {
                    match drv.execute_query(&stmt.text, Some(max_rows)).await {
                        Ok(r) => {
                            total_affected += r.affected_rows.unwrap_or(0);
                            total_ms += r.execution_time_ms;
                            last_rs = r;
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
            };
            if safe_mode {
                let _ = drv.execute_query("ROLLBACK", None).await;
            }
            exec_res
        }) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("query error: {e}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        let drv = match open_sqlite_target(target, safe_mode) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("open error: {e}");
                return ExitCode::FAILURE;
            }
        };
        let res = if stmts.len() == 1 {
            drv.execute_query(&stmts[0].text, Some(max_rows))
        } else {
            let mut last_rs = ColumnarResultSet::new(Vec::new());
            let mut total_affected = 0u64;
            let mut total_ms = 0u64;
            let mut err_out = None;
            for stmt in &stmts {
                match drv.execute_query(&stmt.text, Some(max_rows)) {
                    Ok(r) => {
                        total_affected += r.affected_rows.unwrap_or(0);
                        total_ms += r.execution_time_ms;
                        last_rs = r;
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
        };
        match res {
            Ok(r) => r,
            Err(e) => {
                eprintln!("query error: {e}");
                return ExitCode::FAILURE;
            }
        }
    };

    if rs.truncated {
        eprintln!("warning: result truncated at {max_rows} rows (pass --limit <N> to fetch more)");
    }

    let stdout = io::stdout();
    if rs.columns.is_empty() && matches!(fmt, ExportFormat::Json | ExportFormat::Jsonl) {
        println!(
            "{}",
            serde_json::json!({ "affected_rows": rs.affected_rows.unwrap_or(0) })
        );
        return ExitCode::SUCCESS;
    }
    if let Err(e) = export_result_set(&rs, fmt, "query_result", dialect, stdout.lock()) {
        eprintln!("export error: {e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

enum BoundedLine {
    Ok(String),
    TooLong,
    InvalidUtf8(String),
}

fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
) -> io::Result<Option<BoundedLine>> {
    let mut buf = Vec::new();
    let mut limited = reader.by_ref().take((max_bytes + 1) as u64);
    let n = limited.read_until(b'\n', &mut buf)?;
    if n == 0 {
        return Ok(None);
    }
    if buf.len() > max_bytes && !buf.ends_with(b"\n") {
        // Drain remainder of the oversized line until newline or EOF.
        loop {
            let avail = reader.fill_buf()?;
            if avail.is_empty() {
                break;
            }
            if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
                reader.consume(pos + 1);
                break;
            }
            let len = avail.len();
            reader.consume(len);
        }
        return Ok(Some(BoundedLine::TooLong));
    }
    match String::from_utf8(buf) {
        Ok(text) => Ok(Some(BoundedLine::Ok(text))),
        Err(e) => Ok(Some(BoundedLine::InvalidUtf8(e.to_string()))),
    }
}

fn write_json_line(stdout: &mut io::Stdout, val: &Value) -> io::Result<()> {
    if let Ok(out) = serde_json::to_string(val) {
        writeln!(stdout, "{out}")?;
        stdout.flush()?;
    }
    Ok(())
}

fn run_mcp_stdio(args: &[String]) -> ExitCode {
    if args.len() != 1 || args[0].starts_with('-') {
        eprintln!("usage: qrybase mcp <sqlite-file|:memory:>");
        return ExitCode::from(2);
    }
    let db_path = &args[0];
    // Open SQLite strictly read-only for the MCP server (defense-in-depth alongside Safe Mode).
    let drv = match open_sqlite_target(db_path, true) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("open error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let mut stdout = io::stdout();
    loop {
        match read_bounded_line(&mut reader, MAX_MCP_LINE_BYTES) {
            Ok(None) => break,
            Ok(Some(BoundedLine::TooLong)) => {
                let err_resp = JsonRpcResponse {
                    jsonrpc: "2.0",
                    id: Value::Null,
                    result: None,
                    error: Some(JsonRpcError {
                        code: -32600,
                        message: format!(
                            "request exceeds {MAX_MCP_LINE_BYTES} byte stdio frame limit"
                        ),
                    }),
                };
                if let Ok(v) = serde_json::to_value(&err_resp)
                    && write_json_line(&mut stdout, &v).is_err()
                {
                    return ExitCode::FAILURE;
                }
            }
            Ok(Some(BoundedLine::InvalidUtf8(err))) => {
                let parse_err = JsonRpcResponse {
                    jsonrpc: "2.0",
                    id: Value::Null,
                    result: None,
                    error: Some(JsonRpcError {
                        code: -32700,
                        message: format!("parse error: invalid UTF-8 frame: {err}"),
                    }),
                };
                if let Ok(v) = serde_json::to_value(&parse_err)
                    && write_json_line(&mut stdout, &v).is_err()
                {
                    return ExitCode::FAILURE;
                }
            }
            Ok(Some(BoundedLine::Ok(line))) => {
                if line.trim().is_empty() {
                    continue;
                }
                match serde_json::from_str::<Value>(&line) {
                    Ok(raw) => {
                        if let Some(resp) = handle_mcp_json_value(&drv, &raw)
                            && write_json_line(&mut stdout, &resp).is_err()
                        {
                            return ExitCode::FAILURE;
                        }
                    }
                    Err(err) => {
                        let parse_err = JsonRpcResponse {
                            jsonrpc: "2.0",
                            id: Value::Null,
                            result: None,
                            error: Some(JsonRpcError {
                                code: -32700,
                                message: format!("parse error: {err}"),
                            }),
                        };
                        if let Ok(v) = serde_json::to_value(&parse_err)
                            && write_json_line(&mut stdout, &v).is_err()
                        {
                            return ExitCode::FAILURE;
                        }
                    }
                }
            }
            Err(e) => {
                eprintln!("stdin read error: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}

fn print_usage() {
    println!("QryBase CLI (by PixelHaven)");
    println!("Usage: qrybase <command>");
    println!(
        "  query <sqlite-file|:memory:|postgres://...|kafka://...> <sql|cmd> [--format csv|tsv|json|jsonl|markdown|sql|html] [--limit N] [--safe-mode]"
    );
    println!("  introspect <sqlite-file|postgres://...|kafka://...> [--schema public]");
    println!("  beautify [<sql>|'-'] [--dialect postgres|sqlite|mysql|duckdb|mssql|clickhouse]");
    println!("  import-tableplus <Connections.plist>");
    println!("  import-kafka <file> [--format auto|redpanda|lenses|properties]");
    println!("  mcp <sqlite-file|:memory:>");
    println!("  version");
}
