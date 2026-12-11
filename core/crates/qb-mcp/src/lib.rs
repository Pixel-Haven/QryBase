//! Clean-room local Model Context Protocol (MCP) JSON-RPC 2.0 server (`PRD.md` §5.1).
//!
//! Exposes `list_tables`, `describe_table`, and `run_read_query` to coding agents
//! (Claude Code, Cursor, Codex, Antigravity) while strictly blocking any mutating
//! SQL unless explicitly approved via QryBase's Safe Mode workflow.

use qb_core::SafeModeLevel;
use qb_driver_sqlite::SqliteDriver;
use qb_sql::{SqlDialect, StatementSafetyClass, evaluate_safe_mode, split_statements};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::mpsc;
use std::time::Duration;

/// Maximum serialized JSON payload returned by a single MCP query tool call (2 MiB).
pub const MAX_MCP_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
/// Maximum wall-clock duration allowed for a single read-only MCP SQL query before interruption.
pub const MAX_MCP_QUERY_TIMEOUT: Duration = Duration::from_secs(5);
/// Maximum number of rows permitted per MCP `run_read_query` call.
pub const MAX_MCP_ROWS: usize = 1000;

/// Maximum number of entries allowed in a single JSON-RPC 2.0 batch request.
pub const MAX_MCP_BATCH_ITEMS: usize = 64;

fn deserialize_explicit_value<'de, D>(deserializer: D) -> Result<Option<Value>, D::Error>
where
    D: Deserializer<'de>,
{
    Value::deserialize(deserializer).map(Some)
}

#[derive(Debug, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    /// `None` when `"id"` is omitted (JSON-RPC notification).
    /// `Some(Value::Null)` when `"id": null` is explicitly present (request).
    #[serde(default, deserialize_with = "deserialize_explicit_value")]
    pub id: Option<Value>,
    pub method: String,
    /// `None` when `"params"` is omitted; `Some(Value::Null)` when `"params": null` was
    /// explicitly supplied (invalid per JSON-RPC 2.0 §4.2, which requires Object or Array).
    #[serde(default, deserialize_with = "deserialize_explicit_value")]
    pub params: Option<Value>,
}

#[derive(Debug, Serialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: &'static str,
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

#[derive(Debug, Serialize)]
pub struct JsonRpcError {
    pub code: i32,
    pub message: String,
}

fn is_valid_jsonrpc_id(id: &Value) -> bool {
    matches!(id, Value::Null | Value::String(_) | Value::Number(_))
}

fn is_valid_params_shape(params: Option<&Value>) -> bool {
    match params {
        None => true,
        Some(Value::Object(_) | Value::Array(_)) => true,
        Some(_) => false,
    }
}

/// Handle a raw parsed JSON-RPC 2.0 JSON value (single object or batch array) cleanly,
/// returning `-32600 Invalid Request` for schema-invalid requests instead of `-32700 Parse error`.
#[must_use]
pub fn handle_mcp_json_value(driver: &SqliteDriver, raw: &Value) -> Option<Value> {
    match raw {
        Value::Object(_) => {
            let resp = dispatch_single_value(driver, raw)?;
            serde_json::to_value(resp).ok()
        }
        Value::Array(items) => {
            if items.is_empty() {
                return serde_json::to_value(rpc_err(
                    Value::Null,
                    -32600,
                    "invalid request: empty JSON-RPC batch".to_owned(),
                ))
                .ok();
            }
            if items.len() > MAX_MCP_BATCH_ITEMS {
                return serde_json::to_value(rpc_err(
                    Value::Null,
                    -32600,
                    format!(
                        "invalid request: JSON-RPC batch exceeds {MAX_MCP_BATCH_ITEMS} item limit"
                    ),
                ))
                .ok();
            }
            let mut responses = Vec::new();
            let mut batch_bytes = 2usize;
            for item in items {
                if let Some(resp) = dispatch_single_value(driver, item)
                    && let Ok(v) = serde_json::to_value(resp)
                {
                    let entry_len = serde_json::to_string(&v).map_or(0, |s| s.len() + 1);
                    batch_bytes = batch_bytes.saturating_add(entry_len);
                    if batch_bytes > MAX_MCP_RESPONSE_BYTES {
                        return serde_json::to_value(rpc_err(
                            Value::Null,
                            -32000,
                            format!(
                                "MCP batch response exceeds {MAX_MCP_RESPONSE_BYTES} byte safety limit"
                            ),
                        ))
                        .ok();
                    }
                    responses.push(v);
                }
            }
            if responses.is_empty() {
                None
            } else {
                Some(Value::Array(responses))
            }
        }
        _ => serde_json::to_value(rpc_err(
            Value::Null,
            -32600,
            "invalid request: expected JSON object or batch array".to_owned(),
        ))
        .ok(),
    }
}

fn dispatch_single_value(driver: &SqliteDriver, item: &Value) -> Option<JsonRpcResponse> {
    let Some(obj) = item.as_object() else {
        return Some(rpc_err(
            Value::Null,
            -32600,
            "invalid request: expected JSON object".to_owned(),
        ));
    };
    let raw_id = obj.get("id");
    let response_id = raw_id
        .filter(|v| is_valid_jsonrpc_id(v))
        .cloned()
        .unwrap_or(Value::Null);
    if let Some(id_val) = raw_id
        && !is_valid_jsonrpc_id(id_val)
    {
        return Some(rpc_err(
            Value::Null,
            -32600,
            "invalid request: id must be string, number, or null".to_owned(),
        ));
    }
    let req: JsonRpcRequest = match serde_json::from_value(item.clone()) {
        Ok(r) => r,
        Err(e) => {
            return Some(rpc_err(
                response_id,
                -32600,
                format!("invalid request: {e}"),
            ));
        }
    };
    handle_mcp_message(driver, &req)
}

/// Handle a single MCP JSON-RPC 2.0 message against an active database session.
/// Returns `None` for JSON-RPC notifications (messages without an `id`, such as
/// `notifications/initialized`) in accordance with the JSON-RPC 2.0 & MCP specifications.
#[must_use]
pub fn handle_mcp_message(driver: &SqliteDriver, req: &JsonRpcRequest) -> Option<JsonRpcResponse> {
    if req.jsonrpc != "2.0" {
        let id = req
            .id
            .as_ref()
            .filter(|v| is_valid_jsonrpc_id(v))
            .cloned()
            .unwrap_or(Value::Null);
        return Some(rpc_err(
            id,
            -32600,
            format!(
                "invalid request: unsupported jsonrpc version '{}'",
                req.jsonrpc
            ),
        ));
    }
    if let Some(id_val) = &req.id
        && !is_valid_jsonrpc_id(id_val)
    {
        return Some(rpc_err(
            Value::Null,
            -32600,
            "invalid request: id must be string, number, or null".to_owned(),
        ));
    }
    if !is_valid_params_shape(req.params.as_ref()) {
        let id = req.id.clone().unwrap_or(Value::Null);
        return Some(rpc_err(
            id,
            -32600,
            "invalid request: params must be an object or array".to_owned(),
        ));
    }
    // Per JSON-RPC 2.0 §4.1, any message omitting `id` is a notification and MUST receive no response.
    req.id.as_ref()?;
    Some(handle_mcp_request(driver, req))
}

/// Handle a single MCP JSON-RPC 2.0 request against an active database session.
#[must_use]
pub fn handle_mcp_request(driver: &SqliteDriver, req: &JsonRpcRequest) -> JsonRpcResponse {
    let raw_id = req.id.clone().unwrap_or(Value::Null);
    if !is_valid_jsonrpc_id(&raw_id) {
        return rpc_err(
            Value::Null,
            -32600,
            "invalid request: id must be string, number, or null".to_owned(),
        );
    }
    if req.jsonrpc != "2.0" {
        return rpc_err(
            raw_id,
            -32600,
            format!(
                "invalid request: unsupported jsonrpc version '{}'",
                req.jsonrpc
            ),
        );
    }
    if !is_valid_params_shape(req.params.as_ref()) {
        return rpc_err(
            raw_id,
            -32600,
            "invalid request: params must be an object or array".to_owned(),
        );
    }
    let id = raw_id;
    match req.method.as_str() {
        "initialize" => JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: Some(json!({
                "protocolVersion": "2025-03-26",
                "serverInfo": { "name": "qrybase-mcp", "version": "0.1.0" },
                "capabilities": { "tools": {} }
            })),
            error: None,
        },
        "ping" => JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: Some(json!({})),
            error: None,
        },
        "tools/list" => JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: Some(json!({
                "tools": [
                    {
                        "name": "list_tables",
                        "description": "List all tables and views in the active QryBase session.",
                        "inputSchema": { "type": "object", "properties": {} }
                    },
                    {
                        "name": "describe_table",
                        "description": "Inspect columns, primary keys, indexes, and foreign keys for a table.",
                        "inputSchema": {
                            "type": "object",
                            "required": ["table"],
                            "properties": { "table": { "type": "string", "minLength": 1 } }
                        }
                    },
                    {
                        "name": "run_read_query",
                        "description": "Execute a single read-only SQL query. Mutating/DDL statements are blocked by Safe Mode.",
                        "inputSchema": {
                            "type": "object",
                            "required": ["sql"],
                            "properties": {
                                "sql": { "type": "string", "minLength": 1 },
                                "max_rows": { "type": "integer", "minimum": 1, "maximum": 1000, "default": 100 }
                            }
                        }
                    }
                ]
            })),
            error: None,
        },
        "tools/call" => handle_tool_call(driver, id, req.params.as_ref().unwrap_or(&Value::Null)),
        _ => JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: None,
            error: Some(JsonRpcError {
                code: -32601,
                message: format!("method not found: {}", req.method),
            }),
        },
    }
}

fn handle_tool_call(driver: &SqliteDriver, id: Value, params: &Value) -> JsonRpcResponse {
    let Some(params_obj) = params.as_object() else {
        return rpc_err(id, -32602, "params must be an object".to_owned());
    };
    let Some(name) = params_obj.get("name").and_then(Value::as_str) else {
        return rpc_err(
            id,
            -32602,
            "missing or non-string required parameter 'name'".to_owned(),
        );
    };
    let args = match params_obj.get("arguments") {
        None | Some(Value::Null) => serde_json::Map::new(),
        Some(Value::Object(map)) => map.clone(),
        Some(_) => {
            return rpc_err(
                id,
                -32602,
                "parameter 'arguments' must be a JSON object".to_owned(),
            );
        }
    };

    match name {
        "list_tables" => match driver.introspect_schema() {
            Ok(schema) => {
                let mut names: Vec<String> = schema.tables.into_iter().map(|t| t.name).collect();
                for v in schema.views {
                    names.push(format!("{} (view)", v.name));
                }
                JsonRpcResponse {
                    jsonrpc: "2.0",
                    id,
                    result: Some(json!({
                        "content": [{ "type": "text", "text": serde_json::to_string_pretty(&names).unwrap_or_default() }]
                    })),
                    error: None,
                }
            }
            Err(e) => rpc_err(id, -32000, e.to_string()),
        },
        "describe_table" => {
            let Some(tbl) = args.get("table").and_then(Value::as_str) else {
                return rpc_err(
                    id,
                    -32602,
                    "missing or non-string required argument 'table'".to_owned(),
                );
            };
            if tbl.trim().is_empty() {
                return rpc_err(id, -32602, "argument 'table' must not be empty".to_owned());
            }
            match driver.introspect_schema() {
                Ok(schema) => {
                    // Exact match on tables/views first so a real table ending with " (view)" still resolves.
                    if let Some(info) = schema.tables.iter().find(|t| t.name == tbl) {
                        return JsonRpcResponse {
                            jsonrpc: "2.0",
                            id,
                            result: Some(json!({
                                "content": [{ "type": "text", "text": serde_json::to_string_pretty(info).unwrap_or_default() }]
                            })),
                            error: None,
                        };
                    }
                    if let Some(view) = schema.views.iter().find(|v| v.name == tbl) {
                        return JsonRpcResponse {
                            jsonrpc: "2.0",
                            id,
                            result: Some(json!({
                                "content": [{ "type": "text", "text": serde_json::to_string_pretty(view).unwrap_or_default() }]
                            })),
                            error: None,
                        };
                    }
                    if let Some(stripped) = tbl.strip_suffix(" (view)") {
                        if let Some(view) = schema.views.iter().find(|v| v.name == stripped) {
                            return JsonRpcResponse {
                                jsonrpc: "2.0",
                                id,
                                result: Some(json!({
                                    "content": [{ "type": "text", "text": serde_json::to_string_pretty(view).unwrap_or_default() }]
                                })),
                                error: None,
                            };
                        }
                        if let Some(info) = schema.tables.iter().find(|t| t.name == stripped) {
                            return JsonRpcResponse {
                                jsonrpc: "2.0",
                                id,
                                result: Some(json!({
                                    "content": [{ "type": "text", "text": serde_json::to_string_pretty(info).unwrap_or_default() }]
                                })),
                                error: None,
                            };
                        }
                    }
                    rpc_err(id, -32004, format!("table or view not found: {tbl}"))
                }
                Err(e) => rpc_err(id, -32000, e.to_string()),
            }
        }
        "run_read_query" => {
            let Some(sql) = args.get("sql").and_then(Value::as_str) else {
                return rpc_err(
                    id,
                    -32602,
                    "missing or non-string required argument 'sql'".to_owned(),
                );
            };
            if sql.trim().is_empty() {
                return rpc_err(id, -32602, "argument 'sql' must not be empty".to_owned());
            }
            let max_rows = match args.get("max_rows") {
                None | Some(Value::Null) => 100usize,
                Some(v) => match v.as_u64() {
                    Some(n) if n >= 1 => {
                        usize::try_from(n).unwrap_or(MAX_MCP_ROWS).min(MAX_MCP_ROWS)
                    }
                    _ => {
                        return rpc_err(
                            id,
                            -32602,
                            "argument 'max_rows' must be a positive integer".to_owned(),
                        );
                    }
                },
            };

            let stmts = split_statements(sql, SqlDialect::Sqlite);
            if stmts.is_empty() {
                return rpc_err(
                    id,
                    -32602,
                    "argument 'sql' contains no executable statement".to_owned(),
                );
            }
            if stmts.len() > 1 {
                return rpc_err(
                    id,
                    -32003,
                    "Safe Mode blocked multi-statement MCP query: only a single read-only statement is allowed".to_owned(),
                );
            }

            let assessment = evaluate_safe_mode(sql, SafeModeLevel::Guarded, SqlDialect::Sqlite);
            if assessment.safety_class != StatementSafetyClass::ReadOnly {
                return rpc_err(
                    id,
                    -32003,
                    format!(
                        "Safe Mode blocked mutating MCP query ({}): explicit user write approval required",
                        assessment.reason
                    ),
                );
            }

            // Guard against runaway recursive CTEs / cross-joins with a bounded SQLite interrupt
            // watchdog that keeps pulsing `interrupt()` until execution exits, plus SQLite-level
            // read-only authorizer & streaming byte cap (`execute_query_bounded`).
            let interrupt = driver.interrupt_handle();
            let (done_tx, done_rx) = mpsc::channel::<()>();
            let watchdog = match std::thread::Builder::new()
                .name("qb-mcp-watchdog".to_owned())
                .spawn(move || {
                    if done_rx.recv_timeout(MAX_MCP_QUERY_TIMEOUT)
                        == Err(mpsc::RecvTimeoutError::Timeout)
                    {
                        loop {
                            interrupt.interrupt();
                            match done_rx.recv_timeout(Duration::from_millis(50)) {
                                Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                                Err(mpsc::RecvTimeoutError::Timeout) => {}
                            }
                        }
                    }
                }) {
                Ok(handle) => handle,
                Err(e) => {
                    return rpc_err(
                        id,
                        -32000,
                        format!("failed to start query timeout watchdog: {e}"),
                    );
                }
            };
            let exec_res = driver.execute_query_bounded(
                &stmts[0].text,
                Some(max_rows),
                Some(MAX_MCP_RESPONSE_BYTES),
                true,
            );
            let _ = done_tx.send(());
            let _ = watchdog.join();

            match exec_res {
                Ok(rs) => {
                    let unique_keys = unique_mcp_column_keys(&rs.columns);
                    let mut rows_json = Vec::with_capacity(rs.row_count);
                    let mut approx_bytes = 2usize;
                    for r in 0..rs.row_count {
                        let mut obj = serde_json::Map::new();
                        for (c, key) in unique_keys.iter().enumerate() {
                            let val = rs.cell(r, c).map_or(Value::Null, |v| {
                                if v.is_null() {
                                    Value::Null
                                } else {
                                    Value::String(v.display_text())
                                }
                            });
                            approx_bytes = approx_bytes
                                .saturating_add(key.len() + 6)
                                .saturating_add(match &val {
                                    Value::String(s) => s.len(),
                                    _ => 4,
                                });
                            if approx_bytes > MAX_MCP_RESPONSE_BYTES {
                                return rpc_err(
                                    id,
                                    -32000,
                                    format!(
                                        "MCP query response exceeds {MAX_MCP_RESPONSE_BYTES} byte safety limit; narrow your SELECT or lower max_rows"
                                    ),
                                );
                            }
                            obj.insert(key.clone(), val);
                        }
                        rows_json.push(Value::Object(obj));
                    }
                    let serialized = serde_json::to_string_pretty(&rows_json).unwrap_or_default();
                    if serialized.len() > MAX_MCP_RESPONSE_BYTES {
                        return rpc_err(
                            id,
                            -32000,
                            format!(
                                "MCP query response exceeds {MAX_MCP_RESPONSE_BYTES} byte safety limit; narrow your SELECT or lower max_rows"
                            ),
                        );
                    }
                    JsonRpcResponse {
                        jsonrpc: "2.0",
                        id,
                        result: Some(json!({
                            "content": [{ "type": "text", "text": serialized }]
                        })),
                        error: None,
                    }
                }
                Err(e) => rpc_err(id, -32000, e.to_string()),
            }
        }
        _ => rpc_err(id, -32602, format!("unknown tool: {name}")),
    }
}

fn unique_mcp_column_keys(columns: &[qb_core::ColumnMeta]) -> Vec<String> {
    // Reserve every explicit column name first so disambiguating duplicates never collides with
    // a later column that is genuinely named `<col>_2`.
    let reserved: HashSet<&str> = columns.iter().map(|c| c.name.as_str()).collect();
    let mut used: HashSet<String> = HashSet::with_capacity(columns.len());
    let mut out = Vec::with_capacity(columns.len());
    for col in columns {
        if used.insert(col.name.clone()) {
            out.push(col.name.clone());
        } else {
            let mut n = 2usize;
            loop {
                let candidate = format!("{}_{n}", col.name);
                if !reserved.contains(candidate.as_str()) && used.insert(candidate.clone()) {
                    out.push(candidate);
                    break;
                }
                n += 1;
            }
        }
    }
    out
}

fn rpc_err(id: Value, code: i32, message: String) -> JsonRpcResponse {
    JsonRpcResponse {
        jsonrpc: "2.0",
        id,
        result: None,
        error: Some(JsonRpcError { code, message }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_lists_tables_and_blocks_mutating_writes() {
        let mut drv = SqliteDriver::open_in_memory().unwrap();
        drv.execute_transaction(&[
            "CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT)".to_owned(),
            "CREATE VIEW active_users AS SELECT id, email FROM users".to_owned(),
            "INSERT INTO users VALUES (1, 'maya@pixelhaven.dev')".to_owned(),
        ])
        .unwrap();

        let list_req = JsonRpcRequest {
            jsonrpc: "2.0".to_owned(),
            id: Some(json!(1)),
            method: "tools/call".to_owned(),
            params: Some(json!({ "name": "list_tables", "arguments": {} })),
        };
        let res = handle_mcp_request(&drv, &list_req);
        assert!(res.error.is_none());
        assert!(res.result.unwrap().to_string().contains("users"));

        let drop_req = JsonRpcRequest {
            jsonrpc: "2.0".to_owned(),
            id: Some(json!(2)),
            method: "tools/call".to_owned(),
            params: Some(
                json!({ "name": "run_read_query", "arguments": { "sql": "DROP TABLE users;" } }),
            ),
        };
        let blocked = handle_mcp_request(&drv, &drop_req);
        assert_eq!(blocked.error.unwrap().code, -32003);

        // Multi-statement piggybacked DROP must ALSO be blocked!
        let piggy_req = JsonRpcRequest {
            jsonrpc: "2.0".to_owned(),
            id: Some(json!(3)),
            method: "tools/call".to_owned(),
            params: Some(
                json!({ "name": "run_read_query", "arguments": { "sql": "SELECT 1; DROP TABLE users;" } }),
            ),
        };
        let piggy_blocked = handle_mcp_request(&drv, &piggy_req);
        assert_eq!(piggy_blocked.error.unwrap().code, -32003);

        // PRAGMA write via function-call syntax must be blocked!
        let pragma_req = JsonRpcRequest {
            jsonrpc: "2.0".to_owned(),
            id: Some(json!(30)),
            method: "tools/call".to_owned(),
            params: Some(
                json!({ "name": "run_read_query", "arguments": { "sql": "PRAGMA journal_mode(wal);" } }),
            ),
        };
        assert_eq!(
            handle_mcp_request(&drv, &pragma_req).error.unwrap().code,
            -32003
        );

        // Explicit `"params": null` must be rejected with -32600 per JSON-RPC 2.0 §4.2.
        let null_params = json!({"jsonrpc": "2.0", "id": 31, "method": "ping", "params": null});
        assert_eq!(
            handle_mcp_json_value(&drv, &null_params).unwrap()["error"]["code"],
            -32600
        );

        // SQLite pragma_* TVF side-effect query blocked by Safe Mode AND SQLite authorizer!
        let pragma_tvf = JsonRpcRequest {
            jsonrpc: "2.0".to_owned(),
            id: Some(json!(32)),
            method: "tools/call".to_owned(),
            params: Some(
                json!({ "name": "run_read_query", "arguments": { "sql": "SELECT * FROM pragma_optimize();" } }),
            ),
        };
        assert_eq!(
            handle_mcp_request(&drv, &pragma_tvf).error.unwrap().code,
            -32003
        );

        // Huge single-cell blob allocation capped BEFORE materialization by SQLite limits!
        let huge_blob = JsonRpcRequest {
            jsonrpc: "2.0".to_owned(),
            id: Some(json!(33)),
            method: "tools/call".to_owned(),
            params: Some(
                json!({ "name": "run_read_query", "arguments": { "sql": "SELECT zeroblob(5000000);" } }),
            ),
        };
        assert_eq!(
            handle_mcp_request(&drv, &huge_blob).error.unwrap().code,
            -32000
        );

        // MCP notifications (omitted id) must produce NO response.
        let notif: JsonRpcRequest = serde_json::from_value(
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        )
        .unwrap();
        assert!(handle_mcp_message(&drv, &notif).is_none());

        // Explicit `"id": null` is NOT a notification per JSON-RPC 2.0.
        let null_id_val = json!({"jsonrpc": "2.0", "id": null, "method": "ping"});
        let null_id_resp = handle_mcp_json_value(&drv, &null_id_val).unwrap();
        assert_eq!(null_id_resp["id"], Value::Null);
        assert!(null_id_resp.get("error").is_none());

        // Bad jsonrpc version or invalid id type returns -32600.
        let bad_ver = json!({"jsonrpc": "1.0", "id": 1, "method": "ping"});
        assert_eq!(
            handle_mcp_json_value(&drv, &bad_ver).unwrap()["error"]["code"],
            -32600
        );
        let bad_id = json!({"jsonrpc": "2.0", "id": [1, 2], "method": "ping"});
        assert_eq!(
            handle_mcp_json_value(&drv, &bad_id).unwrap()["error"]["code"],
            -32600
        );

        // describe_table must support views listed by list_tables.
        let desc_view = JsonRpcRequest {
            jsonrpc: "2.0".to_owned(),
            id: Some(json!(5)),
            method: "tools/call".to_owned(),
            params: Some(
                json!({ "name": "describe_table", "arguments": { "table": "active_users (view)" } }),
            ),
        };
        let view_res = handle_mcp_request(&drv, &desc_view);
        assert!(view_res.error.is_none());
        assert!(
            view_res
                .result
                .unwrap()
                .to_string()
                .contains("active_users")
        );

        // Invalid max_rows (0, negative, non-integer) returns -32602.
        for bad_max in [json!(0), json!(-5), json!("ten")] {
            let bad_req = JsonRpcRequest {
                jsonrpc: "2.0".to_owned(),
                id: Some(json!(6)),
                method: "tools/call".to_owned(),
                params: Some(
                    json!({ "name": "run_read_query", "arguments": { "sql": "SELECT * FROM users;", "max_rows": bad_max } }),
                ),
            };
            assert_eq!(
                handle_mcp_request(&drv, &bad_req).error.unwrap().code,
                -32602
            );
        }

        // Duplicate JOIN column names must be disambiguated without colliding with explicit `id_2`.
        let dup_req = JsonRpcRequest {
            jsonrpc: "2.0".to_owned(),
            id: Some(json!(7)),
            method: "tools/call".to_owned(),
            params: Some(json!({
                "name": "run_read_query",
                "arguments": { "sql": "SELECT u1.id AS id, u2.id AS id, 99 AS id_2 FROM users u1 JOIN users u2 ON u1.id = u2.id;" }
            })),
        };
        let dup_res = handle_mcp_request(&drv, &dup_req);
        assert!(dup_res.error.is_none());
        let dup_text = dup_res.result.unwrap()["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned();
        let parsed: Vec<serde_json::Map<String, Value>> = serde_json::from_str(&dup_text).unwrap();
        assert_eq!(parsed[0].get("id_2").and_then(Value::as_str), Some("99"));
        assert_eq!(parsed[0].get("id_3").and_then(Value::as_str), Some("1"));

        // JSON-RPC batch array returns array of responses (skipping notifications).
        let batch = json!([
            {"jsonrpc": "2.0", "method": "notifications/initialized"},
            {"jsonrpc": "2.0", "id": 11, "method": "ping"}
        ]);
        let batch_out = handle_mcp_json_value(&drv, &batch).unwrap();
        assert_eq!(batch_out.as_array().unwrap().len(), 1);
        assert_eq!(batch_out[0]["id"], json!(11));
    }
}
