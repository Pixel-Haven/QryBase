import CQryBaseFFI
import Foundation

public struct CoreError: Error, LocalizedError, Sendable {
    public let code: String?
    public let message: String
    public var errorDescription: String? { message }

    public init(code: String? = nil, message: String) {
        self.code = code
        self.message = message
    }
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

public struct CoreServerInfo: Codable, Sendable {
    public let server_version: String
    public let tls_active: Bool
    public let database: String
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
    public let is_null: Bool?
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

public struct CorePkColumnInput: Codable, Sendable {
    public let col: String
    public let val: String?
    public let is_null: Bool

    public init(col: String, val: String?, isNull: Bool) {
        self.col = col
        self.val = val
        self.is_null = isNull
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
    public let tls_mode: String?
    public let tls_ca_path: String?
    public let safe_mode: String?
    public let ai_policy: String?
    public let read_only: Bool?
}

public struct CoreImportedKafkaConnection: Codable, Sendable {
    public let config: CoreImportedConnection
    public let sasl_mechanism: String
    public let source_format: String
    public let had_password: Bool
}

public struct CoreAiCompleteRequest: Encodable, Sendable {
    public let provider: String
    public let auth_mode: String
    public let model: String
    public let base_url: String?
    public let credential: String
    public let google_project_id: String?
    public let cloudflare_account_id: String?
    public let privacy_policy: String
    public let user_approved_session: Bool
    public let dialect: String
    public let engine_version: String?
    public let schema: CoreSchemaInfo?
    public let current_sql: String?
    public let selected_sql: String?
    public let selection_start_line: UInt32?
    public let selection_end_line: UInt32?
    public let task_mode: String?
    public let previous_attempt_sql: String?
    public let verification_error: String?
    public let question: String

    public init(
        provider: String,
        authMode: String,
        model: String,
        baseURL: String?,
        credential: String,
        googleProjectID: String? = nil,
        cloudflareAccountID: String? = nil,
        privacyPolicy: String,
        userApprovedSession: Bool,
        dialect: String,
        engineVersion: String? = nil,
        schema: CoreSchemaInfo?,
        currentSQL: String?,
        selectedSQL: String? = nil,
        selectionStartLine: UInt32? = nil,
        selectionEndLine: UInt32? = nil,
        taskMode: String? = nil,
        previousAttemptSQL: String? = nil,
        verificationError: String? = nil,
        question: String
    ) {
        self.provider = provider
        self.auth_mode = authMode
        self.model = model
        self.base_url = baseURL
        self.credential = credential
        self.google_project_id = googleProjectID
        self.cloudflare_account_id = cloudflareAccountID
        self.privacy_policy = privacyPolicy
        self.user_approved_session = userApprovedSession
        self.dialect = dialect
        self.engine_version = engineVersion
        self.schema = schema
        self.current_sql = currentSQL
        self.selected_sql = selectedSQL
        self.selection_start_line = selectionStartLine
        self.selection_end_line = selectionEndLine
        self.task_mode = taskMode
        self.previous_attempt_sql = previousAttemptSQL
        self.verification_error = verificationError
        self.question = question
    }
}

public struct CoreAiCompleteResponse: Codable, Sendable {
    public let provider: String
    public let model: String
    public let text: String
    public let extracted_sql: String?
    public let input_tokens: UInt64?
    public let output_tokens: UInt64?
    public let daily_remaining: UInt64?
    public let daily_limit: UInt64?
}

public struct CoreAiOAuthStartResult: Codable, Sendable {
    public let flow_id: UInt64
    public let authorize_url: String
    public let redirect_uri: String
}

public struct CoreAiOAuthTokenResult: Codable, Sendable {
    public let access_token: String
    public let refresh_token: String?
    public let expires_at_unix: UInt64?
    public let email: String?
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
            throw CoreError(code: err["code"] as? String, message: msg)
        }
        return try JSONDecoder().decode(T.self, from: data)
    }

    public static func coreVersion() -> String {
        takeString(qb_core_version())
    }

    public static func lastError() -> String {
        takeString(qb_last_error())
    }

    public static func openSQLite(path: String, readOnly: Bool = false) throws -> UInt64 {
        let h = path.withCString { readOnly ? qb_sqlite_open_read_only($0) : qb_sqlite_open($0) }
        guard h != 0 else {
            let detail = lastError()
            throw CoreError(message: detail.isEmpty ? "Failed to open SQLite database at \(path)" : detail)
        }
        return h
    }

    public static func openPostgres(
        host: String,
        port: UInt16,
        user: String,
        password: String,
        database: String,
        tlsMode: String = "prefer",
        caPemPath: String = ""
    ) throws -> UInt64 {
        let h = host.withCString { hPtr in
            user.withCString { uPtr in
                password.withCString { pPtr in
                    database.withCString { dPtr in
                        tlsMode.withCString { tPtr in
                            caPemPath.withCString { cPtr in
                                qb_postgres_open_tls(hPtr, port, uPtr, pPtr, dPtr, tPtr, cPtr)
                            }
                        }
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

    public static func openMySQL(
        host: String,
        port: UInt16,
        user: String,
        password: String,
        database: String,
        tlsMode: String = "prefer",
        caPemPath: String = ""
    ) throws -> UInt64 {
        let h = host.withCString { hPtr in
            user.withCString { uPtr in
                password.withCString { pPtr in
                    database.withCString { dPtr in
                        tlsMode.withCString { tPtr in
                            caPemPath.withCString { cPtr in
                                qb_mysql_open_tls(hPtr, port, uPtr, pPtr, dPtr, tPtr, cPtr)
                            }
                        }
                    }
                }
            }
        }
        guard h != 0 else {
            let detail = lastError()
            throw CoreError(message: detail.isEmpty ? "Failed to connect to MySQL \(host):\(port)/\(database)" : detail)
        }
        return h
    }

    public static func openRedis(
        host: String,
        port: UInt16,
        username: String = "",
        password: String,
        tlsMode: String = "disable",
        caPemPath: String = ""
    ) throws -> UInt64 {
        let h = host.withCString { hPtr in
            username.withCString { uPtr in
                password.withCString { pPtr in
                    tlsMode.withCString { tPtr in
                        caPemPath.withCString { cPtr in
                            qb_redis_open_tls(hPtr, port, uPtr, pPtr, tPtr, cPtr)
                        }
                    }
                }
            }
        }
        guard h != 0 else {
            let detail = lastError()
            throw CoreError(message: detail.isEmpty ? "Failed to connect to Redis \(host):\(port)" : detail)
        }
        return h
    }

    public static func openKafka(
        host: String,
        port: UInt16,
        username: String = "",
        password: String = "",
        saslMechanism: String = "none",
        tlsMode: String = "prefer",
        caPemPath: String = ""
    ) throws -> UInt64 {
        let h = host.withCString { hPtr in
            username.withCString { uPtr in
                password.withCString { pPtr in
                    saslMechanism.withCString { sPtr in
                        tlsMode.withCString { tPtr in
                            caPemPath.withCString { cPtr in
                                qb_kafka_open_tls(hPtr, port, uPtr, pPtr, sPtr, tPtr, cPtr)
                            }
                        }
                    }
                }
            }
        }
        guard h != 0 else {
            let detail = lastError()
            throw CoreError(message: detail.isEmpty ? "Failed to connect to Kafka \(host):\(port)" : detail)
        }
        return h
    }

    public static func closeSession(_ handle: UInt64) {
        qb_session_close(handle)
    }

    public static func listDatabases(handle: UInt64) throws -> [CoreDatabaseInfo] {
        try decodeJSON(takeString(qb_session_list_databases_json(handle)))
    }

    public static func createDatabase(
        handle: UInt64,
        name: String,
        encoding: String = "",
        collation: String = ""
    ) throws {
        struct Res: Codable { let created: String }
        let raw = name.withCString { nPtr in
            encoding.withCString { ePtr in
                collation.withCString { cPtr in
                    takeString(qb_session_create_database_json(handle, nPtr, ePtr, cPtr))
                }
            }
        }
        let _: Res = try decodeJSON(raw)
    }

    public static func serverInfo(handle: UInt64) throws -> CoreServerInfo {
        try decodeJSON(takeString(qb_session_server_info_json(handle)))
    }

    public static func listSchemas(handle: UInt64) throws -> [String] {
        try decodeJSON(takeString(qb_session_list_schemas_json(handle)))
    }

    public static func introspectSchema(handle: UInt64, schema: String = "public") throws -> CoreSchemaInfo {
        let raw = schema.withCString { takeString(qb_session_introspect_schema_json(handle, $0)) }
        return try decodeJSON(raw)
    }

    public static func executeQuery(handle: UInt64, sql: String, maxRows: Int = 500) throws -> CoreExecuteResult {
        let safeMax = max(0, maxRows)
        let raw = sql.withCString { takeString(qb_session_execute_query_json(handle, $0, safeMax)) }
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
        let safeLimit = max(0, limit)
        let safeOffset = max(0, offset)
        let raw = schema.withCString { sc in
            table.withCString { tbl in
                filtersJSON.withCString { fj in
                    rawWhere.withCString { rw in
                        orderCol.withCString { oc in
                            takeString(qb_session_build_browse_sql_json(
                                handle, sc, tbl, fj, rw, oc, orderDesc ? 1 : 0, safeLimit, safeOffset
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
        try decodeJSON(takeString(qb_cursor_fetch_viewport_json(resultHandle, max(0, rowStart), max(0, rowCount))))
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

    public static func statementAtCursor(_ sql: String, cursorByte: Int, dialect: String = "postgres") throws -> CoreStatementSpan? {
        let raw = sql.withCString { sPtr in
            dialect.withCString { dPtr in
                takeString(qb_sql_statement_at_cursor_json(sPtr, max(0, cursorByte), dPtr))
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

    public static func evaluateRedisSafeMode(command: String, level: String) throws -> CoreSafeModeAssessment {
        let raw = command.withCString { cPtr in
            level.withCString { lPtr in
                takeString(qb_sql_evaluate_redis_safe_mode_json(cPtr, lPtr))
            }
        }
        return try decodeJSON(raw)
    }

    public static func evaluateKafkaSafeMode(command: String, level: String) throws -> CoreSafeModeAssessment {
        let raw = command.withCString { cPtr in
            level.withCString { lPtr in
                takeString(qb_sql_evaluate_kafka_safe_mode_json(cPtr, lPtr))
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

    public static func stageEditPK(
        handle: UInt64,
        schema: String,
        table: String,
        pkColumns: [CorePkColumnInput],
        col: String,
        oldVal: String,
        oldIsNull: Bool,
        newVal: String,
        newIsNull: Bool
    ) throws -> CoreStagedSnapshot {
        let pkData = try JSONEncoder().encode(pkColumns)
        let pkJSON = String(data: pkData, encoding: .utf8) ?? "[]"
        let raw = schema.withCString { sc in
            table.withCString { tbl in
                pkJSON.withCString { pj in
                    col.withCString { c in
                        oldVal.withCString { ov in
                            newVal.withCString { nv in
                                takeString(qb_session_stage_edit_pk_json(
                                    handle, sc, tbl, pj, c, ov, oldIsNull ? 1 : 0, nv, newIsNull ? 1 : 0
                                ))
                            }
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

    public static func stageInsertTable(
        handle: UInt64,
        schema: String,
        table: String,
        tempId: String,
        values: [String: String?]
    ) throws -> CoreStagedSnapshot {
        let data = try JSONEncoder().encode(values)
        let json = String(data: data, encoding: .utf8) ?? "{}"
        let raw = schema.withCString { sc in
            table.withCString { tbl in
                tempId.withCString { tid in
                    json.withCString { vj in
                        takeString(qb_session_stage_insert_table_json(handle, sc, tbl, tid, vj))
                    }
                }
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

    public static func stageDeletePK(
        handle: UInt64,
        schema: String,
        table: String,
        pkColumns: [CorePkColumnInput],
        originalRow: [String: String?]
    ) throws -> CoreStagedSnapshot {
        let pkData = try JSONEncoder().encode(pkColumns)
        let pkJSON = String(data: pkData, encoding: .utf8) ?? "[]"
        let rowData = try JSONEncoder().encode(originalRow)
        let rowJSON = String(data: rowData, encoding: .utf8) ?? "{}"
        let raw = schema.withCString { sc in
            table.withCString { tbl in
                pkJSON.withCString { pj in
                    rowJSON.withCString { oj in
                        takeString(qb_session_stage_delete_pk_json(handle, sc, tbl, pj, oj))
                    }
                }
            }
        }
        return try decodeJSON(raw)
    }

    public static func undoStaged(handle: UInt64) throws -> CoreStagedSnapshot {
        try decodeJSON(takeString(qb_session_undo_json(handle)))
    }

    public static func undoStagedTable(handle: UInt64, schema: String, table: String) throws -> CoreStagedSnapshot {
        let raw = schema.withCString { sc in
            table.withCString { tbl in
                takeString(qb_session_undo_table_json(handle, sc, tbl))
            }
        }
        return try decodeJSON(raw)
    }

    public static func redoStaged(handle: UInt64) throws -> CoreStagedSnapshot {
        try decodeJSON(takeString(qb_session_redo_json(handle)))
    }

    public static func redoStagedTable(handle: UInt64, schema: String, table: String) throws -> CoreStagedSnapshot {
        let raw = schema.withCString { sc in
            table.withCString { tbl in
                takeString(qb_session_redo_table_json(handle, sc, tbl))
            }
        }
        return try decodeJSON(raw)
    }

    public static func stagedSnapshot(handle: UInt64) throws -> CoreStagedSnapshot {
        try decodeJSON(takeString(qb_session_staged_snapshot_json(handle)))
    }

    public static func stagedSnapshotTable(handle: UInt64, schema: String, table: String) throws -> CoreStagedSnapshot {
        let raw = schema.withCString { sc in
            table.withCString { tbl in
                takeString(qb_session_staged_snapshot_table_json(handle, sc, tbl))
            }
        }
        return try decodeJSON(raw)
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

    public static func commitStagedChecked(
        handle: UInt64,
        schema: String,
        table: String,
        safeMode: String,
        confirmed: Bool,
        biometricVerified: Bool
    ) throws -> Int {
        struct Res: Codable { let committed_statements: Int; let affected_rows: UInt64 }
        let raw = schema.withCString { sc in
            table.withCString { tbl in
                safeMode.withCString { sm in
                    takeString(qb_session_commit_staged_checked_json(
                        handle, sc, tbl, sm, confirmed ? 1 : 0, biometricVerified ? 1 : 0
                    ))
                }
            }
        }
        let res: Res = try decodeJSON(raw)
        return Int(res.affected_rows)
    }

    public static func discardStaged(handle: UInt64) {
        qb_session_discard_staged(handle)
    }

    public static func discardStagedTable(handle: UInt64, schema: String, table: String) {
        schema.withCString { sc in
            table.withCString { tbl in
                qb_session_discard_staged_table(handle, sc, tbl)
            }
        }
    }

    public static func exportResult(resultHandle: UInt64, format: String, table: String, dialect: String) throws -> String {
        let raw = format.withCString { fPtr in
            table.withCString { tPtr in
                dialect.withCString { dPtr in
                    takeString(qb_export_result(resultHandle, fPtr, tPtr, dPtr))
                }
            }
        }
        if raw.hasPrefix("{\"error\":"),
           let data = raw.data(using: .utf8),
           let errObj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
           let err = errObj["error"] as? [String: Any],
           let msg = err["message"] as? String {
            throw CoreError(message: msg)
        }
        return raw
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

    public static func importKafkaConfig(
        _ rawContent: String,
        format: String = "auto",
        defaultName: String = ""
    ) throws -> [CoreImportedKafkaConnection] {
        let raw = rawContent.withCString { rPtr in
            format.withCString { fPtr in
                defaultName.withCString { nPtr in
                    takeString(qb_import_kafka_config_json(rPtr, fPtr, nPtr))
                }
            }
        }
        return try decodeJSON(raw)
    }

    public static func aiComplete(_ request: CoreAiCompleteRequest) throws -> CoreAiCompleteResponse {
        let data = try JSONEncoder().encode(request)
        guard let json = String(data: data, encoding: .utf8) else {
            throw CoreError(code: "invalid_argument", message: "Failed to encode AI request")
        }
        let raw = json.withCString { takeString(qb_ai_complete_json($0)) }
        return try decodeJSON(raw)
    }

    public static func aiOAuthStart(
        provider: String,
        clientID: String,
        clientSecret: String = ""
    ) throws -> CoreAiOAuthStartResult {
        let raw = provider.withCString { pPtr in
            clientID.withCString { cPtr in
                clientSecret.withCString { sPtr in
                    takeString(qb_ai_oauth_start_json(pPtr, cPtr, sPtr))
                }
            }
        }
        return try decodeJSON(raw)
    }

    public static func aiOAuthWait(flowID: UInt64, timeoutSecs: UInt64 = 180) throws -> CoreAiOAuthTokenResult {
        let raw = takeString(qb_ai_oauth_wait_json(flowID, timeoutSecs))
        return try decodeJSON(raw)
    }

    public static func aiOAuthCancel(flowID: UInt64) {
        qb_ai_oauth_cancel(flowID)
    }

    public static func aiOAuthRefresh(
        provider: String,
        clientID: String,
        clientSecret: String = "",
        refreshToken: String
    ) throws -> CoreAiOAuthTokenResult {
        let raw = provider.withCString { pPtr in
            clientID.withCString { cPtr in
                clientSecret.withCString { sPtr in
                    refreshToken.withCString { rPtr in
                        takeString(qb_ai_oauth_refresh_json(pPtr, cPtr, sPtr, rPtr))
                    }
                }
            }
        }
        return try decodeJSON(raw)
    }
}
