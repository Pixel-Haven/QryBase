//! `qrybase` CLI — headless database querying (SQLite & PostgreSQL), schema introspection,
//! SQL formatting, TablePlus import, and MCP stdio server.

use qb_core::{ColumnarResultSet, SafeModeLevel};
use qb_driver_postgres::PostgresDriver;
use qb_driver_sqlite::SqliteDriver;
use qb_export::{ExportFormat, export_result_set};
use qb_foreign_import::{import_connection_url, import_tableplus_plist_xml};
use qb_mcp::{JsonRpcError, JsonRpcRequest, JsonRpcResponse, handle_mcp_message};
use qb_sql::{
    SqlDialect, StatementSafetyClass, beautify_sql, evaluate_safe_mode, split_statements,
};
use serde_json::Value;
use std::io::{self, BufRead, Read, Write};
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        print_usage();
        return ExitCode::from(2);
    }

    match args[1].as_str() {
        "version" => {
            println!("qrybase {} (by PixelHaven)", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        "beautify" => run_beautify(&args[2..]),
        "import-tableplus" => run_import_tableplus(&args[2..]),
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

fn parse_dialect_flag(args: &[String]) -> SqlDialect {
    let raw = args
        .windows(2)
        .find(|w| w[0] == "--dialect")
        .map(|w| w[1].as_str())
        .unwrap_or("postgres");
    match raw.to_ascii_lowercase().as_str() {
        "sqlite" => SqlDialect::Sqlite,
        "mysql" => SqlDialect::Mysql,
        "duckdb" => SqlDialect::Duckdb,
        "mssql" => SqlDialect::Mssql,
        "clickhouse" => SqlDialect::Clickhouse,
        _ => SqlDialect::Postgres,
    }
}

fn run_beautify(args: &[String]) -> ExitCode {
    let dialect = parse_dialect_flag(args);
    // Find first positional argument (skipping --dialect <val>)
    let mut positional: Option<&str> = None;
    let mut skip_next = false;
    for a in args {
        if skip_next {
            skip_next = false;
            continue;
        }
        if a == "--dialect" {
            skip_next = true;
            continue;
        }
        positional = Some(a.as_str());
        break;
    }

    let sql = match positional {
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
    let Some(path) = args.first() else {
        eprintln!("usage: qrybase import-tableplus <Connections.plist>");
        return ExitCode::from(2);
    };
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

fn open_sqlite_target(target: &str) -> Result<SqliteDriver, String> {
    if target == ":memory:" {
        SqliteDriver::open_in_memory().map_err(|e| e.to_string())
    } else {
        SqliteDriver::open_file(Path::new(target)).map_err(|e| e.to_string())
    }
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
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
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_postgres_password(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let before_query = rest.split_once('?').map_or(rest, |(b, _)| b);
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
}

fn run_introspect(args: &[String]) -> ExitCode {
    let Some(target) = args.first() else {
        eprintln!("usage: qrybase introspect <sqlite-file|postgres://...> [--schema public]");
        return ExitCode::from(2);
    };
    let schema_name = args
        .windows(2)
        .find(|w| w[0] == "--schema")
        .map(|w| w[1].as_str())
        .unwrap_or("public");

    let is_pg = target.to_ascii_lowercase().starts_with("postgres://")
        || target.to_ascii_lowercase().starts_with("postgresql://");
    if is_pg {
        let Ok(cfg) = import_connection_url(target, None) else {
            eprintln!("invalid PostgreSQL connection URL");
            return ExitCode::from(2);
        };
        let pw = parse_postgres_password(target);
        let Ok(rt) = tokio::runtime::Runtime::new() else {
            eprintln!("failed to start async runtime");
            return ExitCode::FAILURE;
        };
        let res = rt.block_on(async {
            let drv = PostgresDriver::connect_tcp(
                &cfg.host,
                cfg.port,
                cfg.username.as_deref().unwrap_or("postgres"),
                pw.as_deref(),
                cfg.database.as_deref().unwrap_or("postgres"),
            )
            .await?;
            drv.introspect_schema(schema_name).await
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
        match open_sqlite_target(target)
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
    let (Some(target), Some(sql)) = (args.first(), args.get(1)) else {
        eprintln!(
            "usage: qrybase query <sqlite-file|:memory:|postgres://...> <sql> [--format csv|tsv|json|jsonl|markdown|sql|html] [--safe-mode]"
        );
        return ExitCode::from(2);
    };
    let target_low = target.to_ascii_lowercase();
    let is_pg = target_low.starts_with("postgres://") || target_low.starts_with("postgresql://");
    let dialect = if is_pg {
        SqlDialect::Postgres
    } else {
        SqlDialect::Sqlite
    };
    let safe_mode = args.iter().any(|a| a == "--safe-mode");
    let format = args
        .windows(2)
        .find(|w| w[0] == "--format")
        .map(|w| w[1].as_str())
        .unwrap_or("markdown");

    if safe_mode {
        let assess = evaluate_safe_mode(sql, SafeModeLevel::Guarded, dialect);
        if assess.safety_class != StatementSafetyClass::ReadOnly {
            eprintln!("Safe Mode blocked write query: {}", assess.reason);
            return ExitCode::from(3);
        }
    }

    let stmts = split_statements(sql, dialect);
    let rs = if is_pg {
        let Ok(cfg) = import_connection_url(target, None) else {
            eprintln!("invalid PostgreSQL connection URL");
            return ExitCode::from(2);
        };
        let pw = parse_postgres_password(target);
        let Ok(rt) = tokio::runtime::Runtime::new() else {
            eprintln!("failed to start async runtime");
            return ExitCode::FAILURE;
        };
        match rt.block_on(async {
            let drv = PostgresDriver::connect_tcp(
                &cfg.host,
                cfg.port,
                cfg.username.as_deref().unwrap_or("postgres"),
                pw.as_deref(),
                cfg.database.as_deref().unwrap_or("postgres"),
            )
            .await?;
            if stmts.len() <= 1 {
                drv.execute_query(sql, Some(1000)).await
            } else {
                let mut last_rs = ColumnarResultSet::new(Vec::new());
                let mut total_affected = 0u64;
                let mut total_ms = 0u64;
                for stmt in &stmts {
                    let r = drv.execute_query(&stmt.text, Some(1000)).await?;
                    total_affected += r.affected_rows.unwrap_or(0);
                    total_ms += r.execution_time_ms;
                    last_rs = r;
                }
                last_rs.execution_time_ms = total_ms;
                if last_rs.columns.is_empty() {
                    last_rs.affected_rows = Some(total_affected);
                }
                Ok(last_rs)
            }
        }) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("query error: {e}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        let drv = match open_sqlite_target(target) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("open error: {e}");
                return ExitCode::FAILURE;
            }
        };
        let res = if stmts.len() <= 1 {
            drv.execute_query(sql, Some(1000))
        } else {
            let mut last_rs = ColumnarResultSet::new(Vec::new());
            let mut total_affected = 0u64;
            let mut total_ms = 0u64;
            let mut err_out = None;
            for stmt in &stmts {
                match drv.execute_query(&stmt.text, Some(1000)) {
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

    let fmt = match format.to_ascii_lowercase().as_str() {
        "csv" => ExportFormat::Csv,
        "tsv" => ExportFormat::Tsv,
        "json" => ExportFormat::Json,
        "jsonl" => ExportFormat::Jsonl,
        "sql" => ExportFormat::SqlInsert,
        "html" => ExportFormat::Html,
        _ => ExportFormat::Markdown,
    };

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

fn run_mcp_stdio(args: &[String]) -> ExitCode {
    let Some(db_path) = args.first() else {
        eprintln!("usage: qrybase mcp <sqlite-file|:memory:>");
        return ExitCode::from(2);
    };
    let drv = match open_sqlite_target(db_path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("open error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    for line in stdin.lock().lines().map_while(Result::ok) {
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<JsonRpcRequest>(&line) {
            Ok(req) => {
                if let Some(resp) = handle_mcp_message(&drv, &req)
                    && let Ok(out) = serde_json::to_string(&resp)
                {
                    let _ = writeln!(stdout, "{out}");
                    let _ = stdout.flush();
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
                if let Ok(out) = serde_json::to_string(&parse_err) {
                    let _ = writeln!(stdout, "{out}");
                    let _ = stdout.flush();
                }
            }
        }
    }
    ExitCode::SUCCESS
}

fn print_usage() {
    println!("QryBase CLI (by PixelHaven)");
    println!("Usage: qrybase <command>");
    println!(
        "  query <sqlite-file|:memory:|postgres://...> <sql> [--format csv|tsv|json|jsonl|markdown|sql|html] [--safe-mode]"
    );
    println!("  introspect <sqlite-file|postgres://...> [--schema public]");
    println!("  beautify <sql|-> [--dialect postgres|sqlite|mysql|duckdb|mssql|clickhouse]");
    println!("  import-tableplus <Connections.plist>");
    println!("  mcp <sqlite-file|:memory:>");
    println!("  version");
}
