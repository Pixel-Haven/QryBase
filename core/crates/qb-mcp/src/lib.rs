//! Clean-room local Model Context Protocol (MCP) JSON-RPC 2.0 server (`PRD.md` §5.1).
//!
//! Exposes `list_tables`, `describe_table`, and `run_read_query` to coding agents
//! (Claude Code, Cursor, Codex, Antigravity) while strictly blocking any mutating
//! SQL unless explicitly approved via QryBase's Safe Mode workflow.

use qb_core::SafeModeLevel;
use qb_driver_sqlite::SqliteDriver;
use qb_sql::{SqlDialect, StatementSafetyClass, evaluate_safe_mode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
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

/// Handle a single MCP JSON-RPC 2.0 message against an active database session.
/// Returns `None` for JSON-RPC notifications (messages without an `id`, such as
/// `notifications/initialized`) in accordance with the JSON-RPC 2.0 & MCP specifications.
#[must_use]
pub fn handle_mcp_message(driver: &SqliteDriver, req: &JsonRpcRequest) -> Option<JsonRpcResponse> {
    // Per JSON-RPC 2.0 §4.1, any message omitting `id` is a notification and MUST receive no response.
    req.id.as_ref()?;
    Some(handle_mcp_request(driver, req))
}

/// Handle a single MCP JSON-RPC 2.0 request against an active database session.
#[must_use]
pub fn handle_mcp_request(driver: &SqliteDriver, req: &JsonRpcRequest) -> JsonRpcResponse {
    let id = req.id.clone().unwrap_or(Value::Null);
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
                            "properties": { "table": { "type": "string" } }
                        }
                    },
                    {
                        "name": "run_read_query",
                        "description": "Execute a read-only SQL query. Mutating/DDL statements are blocked by Safe Mode.",
                        "inputSchema": {
                            "type": "object",
                            "required": ["sql"],
                            "properties": {
                                "sql": { "type": "string" },
                                "max_rows": { "type": "integer", "default": 100 }
                            }
                        }
                    }
                ]
            })),
            error: None,
        },
        "tools/call" => handle_tool_call(driver, id, &req.params),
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
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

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
            let tbl = args.get("table").and_then(Value::as_str).unwrap_or("");
            let normalized = tbl.strip_suffix(" (view)").unwrap_or(tbl);
            match driver.introspect_schema() {
                Ok(schema) => {
                    if let Some(info) = schema.tables.into_iter().find(|t| t.name == normalized) {
                        JsonRpcResponse {
                            jsonrpc: "2.0",
                            id,
                            result: Some(json!({
                                "content": [{ "type": "text", "text": serde_json::to_string_pretty(&info).unwrap_or_default() }]
                            })),
                            error: None,
                        }
                    } else if let Some(view) =
                        schema.views.into_iter().find(|v| v.name == normalized)
                    {
                        JsonRpcResponse {
                            jsonrpc: "2.0",
                            id,
                            result: Some(json!({
                                "content": [{ "type": "text", "text": serde_json::to_string_pretty(&view).unwrap_or_default() }]
                            })),
                            error: None,
                        }
                    } else {
                        rpc_err(id, -32004, format!("table or view not found: {tbl}"))
                    }
                }
                Err(e) => rpc_err(id, -32000, e.to_string()),
            }
        }
        "run_read_query" => {
            let sql = args.get("sql").and_then(Value::as_str).unwrap_or("");
            let max_rows = args
                .get("max_rows")
                .and_then(Value::as_u64)
                .map_or(100, |v| usize::try_from(v).unwrap_or(1000).clamp(1, 1000));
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
            match driver.execute_query(sql, Some(max_rows)) {
                Ok(rs) => {
                    let unique_keys = unique_mcp_column_keys(&rs.columns);
                    let mut rows_json = Vec::with_capacity(rs.row_count);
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
                            obj.insert(key.clone(), val);
                        }
                        rows_json.push(Value::Object(obj));
                    }
                    JsonRpcResponse {
                        jsonrpc: "2.0",
                        id,
                        result: Some(json!({
                            "content": [{ "type": "text", "text": serde_json::to_string_pretty(&rows_json).unwrap_or_default() }]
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
    let mut seen = std::collections::HashSet::with_capacity(columns.len());
    let mut out = Vec::with_capacity(columns.len());
    for col in columns {
        if seen.insert(col.name.clone()) {
            out.push(col.name.clone());
        } else {
            let mut n = 2usize;
            loop {
                let candidate = format!("{}_{n}", col.name);
                if seen.insert(candidate.clone()) {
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
            params: json!({ "name": "list_tables", "arguments": {} }),
        };
        let res = handle_mcp_request(&drv, &list_req);
        assert!(res.error.is_none());
        assert!(res.result.unwrap().to_string().contains("users"));

        let drop_req = JsonRpcRequest {
            jsonrpc: "2.0".to_owned(),
            id: Some(json!(2)),
            method: "tools/call".to_owned(),
            params: json!({ "name": "run_read_query", "arguments": { "sql": "DROP TABLE users;" } }),
        };
        let blocked = handle_mcp_request(&drv, &drop_req);
        assert_eq!(blocked.error.unwrap().code, -32003);

        // Multi-statement piggybacked DROP must ALSO be blocked!
        let piggy_req = JsonRpcRequest {
            jsonrpc: "2.0".to_owned(),
            id: Some(json!(3)),
            method: "tools/call".to_owned(),
            params: json!({ "name": "run_read_query", "arguments": { "sql": "SELECT 1; DROP TABLE users;" } }),
        };
        let piggy_blocked = handle_mcp_request(&drv, &piggy_req);
        assert_eq!(piggy_blocked.error.unwrap().code, -32003);

        // MCP notifications (no id) must produce NO response.
        let notif = JsonRpcRequest {
            jsonrpc: "2.0".to_owned(),
            id: None,
            method: "notifications/initialized".to_owned(),
            params: json!({}),
        };
        assert!(handle_mcp_message(&drv, &notif).is_none());

        // MCP ping returns empty object result.
        let ping = JsonRpcRequest {
            jsonrpc: "2.0".to_owned(),
            id: Some(json!(4)),
            method: "ping".to_owned(),
            params: json!({}),
        };
        assert!(handle_mcp_request(&drv, &ping).error.is_none());

        // describe_table must also support views listed by list_tables.
        let desc_view = JsonRpcRequest {
            jsonrpc: "2.0".to_owned(),
            id: Some(json!(5)),
            method: "tools/call".to_owned(),
            params: json!({ "name": "describe_table", "arguments": { "table": "active_users (view)" } }),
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

        // max_rows: 0 must clamp safely to 1 (never returning 0 rows unexpectedly).
        let read_zero = JsonRpcRequest {
            jsonrpc: "2.0".to_owned(),
            id: Some(json!(6)),
            method: "tools/call".to_owned(),
            params: json!({ "name": "run_read_query", "arguments": { "sql": "SELECT * FROM users;", "max_rows": 0 } }),
        };
        let read_res = handle_mcp_request(&drv, &read_zero);
        assert!(read_res.error.is_none());
        assert!(
            read_res
                .result
                .unwrap()
                .to_string()
                .contains("maya@pixelhaven.dev")
        );

        // Duplicate JOIN column names must be disambiguated instead of silently overwritten.
        let dup_req = JsonRpcRequest {
            jsonrpc: "2.0".to_owned(),
            id: Some(json!(7)),
            method: "tools/call".to_owned(),
            params: json!({
                "name": "run_read_query",
                "arguments": { "sql": "SELECT u1.id, u2.id FROM users u1 JOIN users u2 ON u1.id = u2.id;" }
            }),
        };
        let dup_res = handle_mcp_request(&drv, &dup_req);
        assert!(dup_res.error.is_none());
        let dup_text = dup_res.result.unwrap()["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(dup_text.contains("\"id\""));
        assert!(dup_text.contains("\"id_2\""));
    }
}
