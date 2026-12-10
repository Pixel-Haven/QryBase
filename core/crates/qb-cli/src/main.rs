//! `qrybase` CLI — headless database querying, SQL formatting, TablePlus import, and MCP stdio server.

use qb_core::SafeModeLevel;
use qb_driver_sqlite::SqliteDriver;
use qb_export::{ExportFormat, export_result_set};
use qb_foreign_import::import_tableplus_plist_xml;
use qb_mcp::{JsonRpcRequest, handle_mcp_request};
use qb_sql::{SqlDialect, StatementSafetyClass, beautify_sql, evaluate_safe_mode};
use std::io::{self, BufRead, Write};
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
        "beautify" => {
            let sql = args.get(2).map(String::as_str).unwrap_or("");
            println!("{}", beautify_sql(sql, SqlDialect::Postgres));
            ExitCode::SUCCESS
        }
        "import-tableplus" => {
            let Some(path) = args.get(2) else {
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
        "query" => run_sqlite_query(&args[2..]),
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

fn run_sqlite_query(args: &[String]) -> ExitCode {
    let (Some(db_path), Some(sql)) = (args.first(), args.get(1)) else {
        eprintln!(
            "usage: qrybase query <sqlite-file> <sql> [--format csv|json|markdown|sql] [--safe-mode]"
        );
        return ExitCode::from(2);
    };
    let safe_mode = args.iter().any(|a| a == "--safe-mode");
    let format = args
        .windows(2)
        .find(|w| w[0] == "--format")
        .map(|w| w[1].as_str())
        .unwrap_or("markdown");

    if safe_mode {
        let assess = evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Sqlite);
        if assess.safety_class != StatementSafetyClass::ReadOnly {
            eprintln!("Safe Mode blocked write query: {}", assess.reason);
            return ExitCode::from(3);
        }
    }

    let drv = match SqliteDriver::open_file(Path::new(db_path)) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("open error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let rs = match drv.execute_query(sql, Some(1000)) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("query error: {e}");
            return ExitCode::FAILURE;
        }
    };

    let fmt = match format {
        "csv" => ExportFormat::Csv,
        "tsv" => ExportFormat::Tsv,
        "json" => ExportFormat::Json,
        "jsonl" => ExportFormat::Jsonl,
        "sql" => ExportFormat::SqlInsert,
        "html" => ExportFormat::Html,
        _ => ExportFormat::Markdown,
    };

    let stdout = io::stdout();
    if let Err(e) = export_result_set(&rs, fmt, "query_result", SqlDialect::Sqlite, stdout.lock()) {
        eprintln!("export error: {e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run_mcp_stdio(args: &[String]) -> ExitCode {
    let Some(db_path) = args.first() else {
        eprintln!("usage: qrybase mcp <sqlite-file>");
        return ExitCode::from(2);
    };
    let drv = match SqliteDriver::open_file(Path::new(db_path)) {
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
        if let Ok(req) = serde_json::from_str::<JsonRpcRequest>(&line) {
            let resp = handle_mcp_request(&drv, &req);
            if let Ok(out) = serde_json::to_string(&resp) {
                let _ = writeln!(stdout, "{out}");
                let _ = stdout.flush();
            }
        }
    }
    ExitCode::SUCCESS
}

fn print_usage() {
    println!("QryBase CLI (by PixelHaven)");
    println!("Usage: qrybase <command>");
    println!("  query <sqlite-file> <sql> [--format csv|json|markdown|sql] [--safe-mode]");
    println!("  beautify <sql>");
    println!("  import-tableplus <Connections.plist>");
    println!("  mcp <sqlite-file>");
    println!("  version");
}
