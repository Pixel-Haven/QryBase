import CQryBaseFFI
import Foundation

public struct CoreError: Error, LocalizedError, Sendable {
    public let message: String
    public var errorDescription: String? { message }
}

public struct CoreSchemaInfo: Codable, Sendable {
    public let name: String
    public let tables: [CoreTableInfo]
    public let views: [CoreViewInfo]
    public let functions: [CoreFunctionInfo]
}

public struct CoreTableInfo: Codable, Identifiable, Sendable {
    public var id: String { "\(schema).\(name)" }
    public let schema: String
    public let name: String
    public let estimated_rows: UInt64?
    public let columns: [CoreColumnInfo]
    public let indexes: [CoreIndexInfo]
    public let foreign_keys: [CoreForeignKeyInfo]
    public let stats: CoreTableStats?
}

public struct CoreColumnInfo: Codable, Identifiable, Sendable {
    public var id: String { name }
    public let name: String
    public let data_type: String
    public let nullable: Bool
    public let default_expr: String?
    public let is_primary_key: Bool
    public let extra: String?
    public let comment: String?
}

public struct CoreIndexInfo: Codable, Identifiable, Sendable {
    public var id: String { name }
    public let name: String
    public let columns: [String]
    public let is_unique: Bool
    public let is_primary: Bool
    public let index_type: String
}

public struct CoreForeignKeyInfo: Codable, Identifiable, Sendable {
    public var id: String { "\(name).\(column).\(ref_table).\(ref_column)" }
    public let name: String
    public let column: String
    public let ref_schema: String
    public let ref_table: String
    public let ref_column: String
    public let on_delete: String?
    public let on_update: String?
}

public struct CoreTableStats: Codable, Sendable {
    public let data_size_bytes: UInt64
    public let index_size_bytes: UInt64
    public let total_size_bytes: UInt64
    public let comment: String?
}

public struct CoreViewInfo: Codable, Identifiable, Sendable {
    public var id: String { "\(schema).\(name)" }
    public let schema: String
    public let name: String
    public let definition: String?
}

public struct CoreFunctionInfo: Codable, Identifiable, Sendable {
    public var id: String { "\(schema).\(name)(\(arguments))" }
    public let schema: String
    public let name: String
    public let arguments: String
    public let return_type: String
}

public struct CoreDatabaseInfo: Codable, Identifiable, Sendable {
    public var id: String { name }
    public let name: String
    public let size_bytes: UInt64?
    public let is_default: Bool
}

public struct CoreColumnMeta: Codable, Identifiable, Sendable {
    public var id: String { name }
    public let name: String
    public let type_name: String
    public let is_primary_key: Bool
}

public struct CoreExecuteResult: Codable, Sendable {
    public let result_handle: UInt64
    public let columns: [CoreColumnMeta]
    public let row_count: Int
    public let affected_rows: UInt64?
    public let execution_time_ms: UInt64
    public let truncated: Bool
}

public struct CoreViewportCell: Codable, Sendable {
    public let null: Bool
    public let text: String

    public init(null: Bool, text: String) {
        self.null = null
        self.text = text
    }
}

public struct CoreViewportPage: Codable, Sendable {
    public let row_start: Int
    public let total_rows: Int
    public let rows: [[CoreViewportCell]]
}

public struct CoreSafeModeAssessment: Codable, Sendable {
    public let safety_class: String
    public let action: String
    public let reason: String
}

public struct CoreCommitPlan: Codable, Sendable {
    public let statements: [String]
    public let strictest_safe_mode: CoreSafeModeAssessment
}

public struct CoreStagedEditEntry: Codable, Sendable {
    public let pk_key: String
    public let column: String
    public let new_value: String
}

public struct CoreStagedInsertEntry: Codable, Identifiable, Sendable {
    public var id: String { temp_id }
    public let temp_id: String
    public let values: [String: String]
}

public struct CoreStagedSnapshot: Codable, Sendable {
    public let pending_count: Int
    public let can_undo: Bool
    public let can_redo: Bool
    public let edits: [CoreStagedEditEntry]
    public let deleted_pks: [String]
    public let inserted_rows: [CoreStagedInsertEntry]
}

public struct CoreSqlToken: Codable, Sendable {
    public let kind: String
    public let byte_start: Int
    public let byte_end: Int
    public let utf16_start: Int
    public let utf16_len: Int
}

public struct CoreStatementSpan: Codable, Sendable {
    public let byte_start: Int
    public let byte_end: Int
    public let text: String
}

public struct CoreFilterRule: Codable, Sendable {
    public let column: String
    public let op: String
    public let value: String
    public let join_or: Bool

    public init(column: String, op: String, value: String, joinOr: Bool = false) {
        self.column = column
        self.op = op
        self.value = value
        self.join_or = joinOr
    }
}

public struct CoreImportedConnection: Codable, Identifiable, Sendable {
    public let id: String
    public let name: String
    public let engine: String
    public let environment: String
    public let host: String
    public let port: UInt16
    public let database: String?
    public let username: String?
    public let file_path: String?
}

/// Thin Swift bridge directly calling Rust `libqb_ffi` (`qrybase-core`).
public enum QryBaseCore {
    private static func takeString(_ ptr: UnsafeMutablePointer<CChar>?) -> String {
        guard let ptr else { return "" }
        defer { qb_string_free(ptr) }
        return String(cString: ptr)
    }

    private static func decodeJSON<T: Decodable>(_ raw: String) throws -> T {
        guard let data = raw.data(using: .utf8) else {
            throw CoreError(message: "Invalid UTF-8 returned from qrybase-core")
        }
        if let errObj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
           let err = errObj["error"] as? [String: Any],
           let msg = err["message"] as? String {
            throw CoreError(message: msg)
        }
        return try JSONDecoder().decode(T.self, from: data)
    }

    public static func coreVersion() -> String {
        takeString(qb_core_version())
    }

    public static func lastError() -> String {
        takeString(qb_last_error())
    }

    public static func openSQLite(path: String) throws -> UInt64 {
        let h = path.withCString { qb_sqlite_open($0) }
        guard h != 0 else {
            let detail = lastError()
            throw CoreError(message: detail.isEmpty ? "Failed to open SQLite database at \(path)" : detail)
        }
        return h
    }

    public static func openPostgres(host: String, port: UInt16, user: String, password: String, database: String) throws -> UInt64 {
        let h = host.withCString { hPtr in
            user.withCString { uPtr in
                password.withCString { pPtr in
                    database.withCString { dPtr in
                        qb_postgres_open(hPtr, port, uPtr, pPtr, dPtr)
                    }
                }
            }
        }
        guard h != 0 else {
            let detail = lastError()
            throw CoreError(message: detail.isEmpty ? "Failed to connect to PostgreSQL \(host):\(port)/\(database)" : detail)
        }
        return h
    }

    public static func openRedis(host: String, port: UInt16, password: String) throws -> UInt64 {
        let h = host.withCString { hPtr in
            password.withCString { pPtr in
                qb_redis_open(hPtr, port, pPtr)
            }
        }
        guard h != 0 else {
            let detail = lastError()
            throw CoreError(message: detail.isEmpty ? "Failed to connect to Redis \(host):\(port)" : detail)
        }
        return h
    }

    public static func closeSession(_ handle: UInt64) {
        qb_session_close(handle)
    }

    public static func listDatabases(handle: UInt64) throws -> [CoreDatabaseInfo] {
        try decodeJSON(takeString(qb_session_list_databases_json(handle)))
    }

    public static func introspectSchema(handle: UInt64, schema: String = "public") throws -> CoreSchemaInfo {
        let raw = schema.withCString { takeString(qb_session_introspect_schema_json(handle, $0)) }
        return try decodeJSON(raw)
    }

    public static func executeQuery(handle: UInt64, sql: String, maxRows: Int = 500) throws -> CoreExecuteResult {
        let raw = sql.withCString { takeString(qb_session_execute_query_json(handle, $0, maxRows)) }
        return try decodeJSON(raw)
    }

    public static func buildBrowseSQL(
        handle: UInt64,
        schema: String,
        table: String,
        filters: [CoreFilterRule],
        rawWhere: String = "",
        orderCol: String = "",
        orderDesc: Bool = false,
        limit: Int = 500,
        offset: Int = 0
    ) throws -> String {
        struct Res: Codable { let sql: String }
        let filtersData = try JSONEncoder().encode(filters)
        let filtersJSON = String(data: filtersData, encoding: .utf8) ?? "[]"
        let raw = schema.withCString { sc in
            table.withCString { tbl in
                filtersJSON.withCString { fj in
                    rawWhere.withCString { rw in
                        orderCol.withCString { oc in
                            takeString(qb_session_build_browse_sql_json(
                                handle, sc, tbl, fj, rw, oc, orderDesc ? 1 : 0, limit, offset
                            ))
                        }
                    }
                }
            }
        }
        let parsed: Res = try decodeJSON(raw)
        return parsed.sql
    }

    public static func fetchViewport(resultHandle: UInt64, rowStart: Int, rowCount: Int) throws -> CoreViewportPage {
        try decodeJSON(takeString(qb_cursor_fetch_viewport_json(resultHandle, rowStart, rowCount)))
    }

    public static func freeCursor(_ resultHandle: UInt64) {
        qb_cursor_free(resultHandle)
    }

    public static func beautifySQL(_ sql: String, dialect: String = "postgres") -> String {
        sql.withCString { sPtr in
            dialect.withCString { dPtr in
                takeString(qb_sql_beautify(sPtr, dPtr))
            }
        }
    }

    public static func splitStatements(_ sql: String, dialect: String = "postgres") throws -> [CoreStatementSpan] {
        let raw = sql.withCString { sPtr in
            dialect.withCString { dPtr in
                takeString(qb_sql_split_statements_json(sPtr, dPtr))
            }
        }
        return try decodeJSON(raw)
    }

    public static func highlightTokens(_ sql: String, dialect: String = "postgres") throws -> [CoreSqlToken] {
        let raw = sql.withCString { sPtr in
            dialect.withCString { dPtr in
                takeString(qb_sql_highlight_tokens_json(sPtr, dPtr))
            }
        }
        return try decodeJSON(raw)
    }

    public static func evaluateSafeMode(sql: String, level: String, dialect: String = "postgres") throws -> CoreSafeModeAssessment {
        let raw = sql.withCString { sPtr in
            level.withCString { lPtr in
                dialect.withCString { dPtr in
                    takeString(qb_sql_evaluate_safe_mode_json(sPtr, lPtr, dPtr))
                }
            }
        }
        return try decodeJSON(raw)
    }

    public static func stageEdit(
        handle: UInt64,
        pkCol: String,
        pkVal: String,
        col: String,
        oldVal: String,
        newVal: String
    ) throws -> CoreStagedSnapshot {
        let raw = pkCol.withCString { pkc in
            pkVal.withCString { pkv in
                col.withCString { c in
                    oldVal.withCString { ov in
                        newVal.withCString { nv in
                            takeString(qb_session_stage_edit_json(handle, pkc, pkv, c, ov, nv))
                        }
                    }
                }
            }
        }
        return try decodeJSON(raw)
    }

    public static func stageInsert(
        handle: UInt64,
        tempId: String,
        values: [String: String?]
    ) throws -> CoreStagedSnapshot {
        let data = try JSONEncoder().encode(values)
        let json = String(data: data, encoding: .utf8) ?? "{}"
        let raw = tempId.withCString { tid in
            json.withCString { vj in
                takeString(qb_session_stage_insert_json(handle, tid, vj))
            }
        }
        return try decodeJSON(raw)
    }

    public static func stageDelete(
        handle: UInt64,
        pkCol: String,
        pkVal: String,
        originalRow: [String: String?]
    ) throws -> CoreStagedSnapshot {
        let data = try JSONEncoder().encode(originalRow)
        let json = String(data: data, encoding: .utf8) ?? "{}"
        let raw = pkCol.withCString { pkc in
            pkVal.withCString { pkv in
                json.withCString { oj in
                    takeString(qb_session_stage_delete_json(handle, pkc, pkv, oj))
                }
            }
        }
        return try decodeJSON(raw)
    }

    public static func undoStaged(handle: UInt64) throws -> CoreStagedSnapshot {
        try decodeJSON(takeString(qb_session_undo_json(handle)))
    }

    public static func redoStaged(handle: UInt64) throws -> CoreStagedSnapshot {
        try decodeJSON(takeString(qb_session_redo_json(handle)))
    }

    public static func stagedSnapshot(handle: UInt64) throws -> CoreStagedSnapshot {
        try decodeJSON(takeString(qb_session_staged_snapshot_json(handle)))
    }

    public static func previewStagedSQL(handle: UInt64, schema: String, table: String, safeMode: String) throws -> CoreCommitPlan {
        let raw = schema.withCString { sc in
            table.withCString { tbl in
                safeMode.withCString { sm in
                    takeString(qb_session_preview_sql_json(handle, sc, tbl, sm))
                }
            }
        }
        return try decodeJSON(raw)
    }

    public static func commitStaged(handle: UInt64, schema: String, table: String) throws -> Int {
        struct Res: Codable { let committed_statements: Int; let affected_rows: UInt64 }
        let raw = schema.withCString { sc in
            table.withCString { tbl in
                takeString(qb_session_commit_staged_json(handle, sc, tbl))
            }
        }
        let res: Res = try decodeJSON(raw)
        return Int(res.affected_rows)
    }

    public static func discardStaged(handle: UInt64) {
        qb_session_discard_staged(handle)
    }

    public static func exportResult(resultHandle: UInt64, format: String, table: String, dialect: String) -> String {
        format.withCString { fPtr in
            table.withCString { tPtr in
                dialect.withCString { dPtr in
                    takeString(qb_export_result(resultHandle, fPtr, tPtr, dPtr))
                }
            }
        }
    }

    public static func importTablePlusPlist(_ xml: String) throws -> [CoreImportedConnection] {
        let raw = xml.withCString { takeString(qb_import_tableplus_plist_json($0)) }
        return try decodeJSON(raw)
    }

    public static func importConnectionURL(_ url: String, name: String = "") throws -> CoreImportedConnection {
        let raw = url.withCString { uPtr in
            name.withCString { nPtr in
                takeString(qb_import_connection_url_json(uPtr, nPtr))
            }
        }
        return try decodeJSON(raw)
    }
}
