import Foundation
import SwiftUI

public enum ConnectionEngine: String, Codable, CaseIterable, Sendable {
    case postgres
    case sqlite
    case redis

    public var badge: String {
        switch self {
        case .postgres: return "Pg"
        case .sqlite:   return "Sq"
        case .redis:    return "Rd"
        }
    }

    public var displayName: String {
        switch self {
        case .postgres: return "PostgreSQL"
        case .sqlite:   return "SQLite"
        case .redis:    return "Redis / Valkey"
        }
    }

    public var dialect: String {
        switch self {
        case .postgres: return "postgres"
        case .sqlite:   return "sqlite"
        case .redis:    return "postgres"
        }
    }

    public var colorHex: UInt32 {
        switch self {
        case .postgres: return 0x3B82F6
        case .sqlite:   return 0x22C55E
        case .redis:    return 0xEF4444
        }
    }

    public var defaultPort: UInt16 {
        switch self {
        case .postgres: return 5432
        case .sqlite:   return 0
        case .redis:    return 6379
        }
    }
}

public struct SavedConnectionItem: Identifiable, Hashable, Codable, Sendable {
    public let id: String
    public var name: String
    public var engine: ConnectionEngine
    public var engineBadge: String
    public var engineColorHex: UInt32
    public var dialect: String
    public var environment: ConnectionEnvironment
    public var subtitle: String
    public var host: String
    public var port: UInt16
    public var username: String
    public var database: String
    public var sqlitePath: String?
    public var safeMode: String

    public var engineColor: Color { Color(hex: engineColorHex) }

    public init(
        id: String = UUID().uuidString,
        name: String,
        engine: ConnectionEngine = .sqlite,
        engineBadge: String? = nil,
        engineColorHex: UInt32? = nil,
        dialect: String? = nil,
        environment: ConnectionEnvironment,
        subtitle: String,
        host: String = "127.0.0.1",
        port: UInt16 = 5432,
        username: String = "postgres",
        database: String = "billing",
        sqlitePath: String? = nil,
        safeMode: String = "alert"
    ) {
        self.id = id
        self.name = name
        self.engine = engine
        self.engineBadge = engineBadge ?? engine.badge
        self.engineColorHex = engineColorHex ?? engine.colorHex
        self.dialect = dialect ?? engine.dialect
        self.environment = environment
        self.subtitle = subtitle
        self.host = host
        self.port = port
        self.username = username
        self.database = database
        self.sqlitePath = sqlitePath
        self.safeMode = safeMode
    }
}

public struct SavedQueryItem: Identifiable, Codable, Hashable, Sendable {
    public let id: String
    public var title: String
    public var sql: String

    public init(id: String = UUID().uuidString, title: String, sql: String) {
        self.id = id
        self.title = title
        self.sql = sql
    }
}

public enum WorkspaceTabKind: Equatable, Sendable {
    case tableData(table: String)
    case sqlEditor
}

public enum BottomTableMode: String, CaseIterable, Sendable {
    case data = "Data"
    case structure = "Structure"
    case index = "Index"
}

public enum LeftSidebarTab: String, CaseIterable, Sendable {
    case items = "Items"
    case queries = "Queries"
    case history = "History"
}

public enum RightInspectorTab: String, CaseIterable, Sendable {
    case details = "Details"
    case assistant = "Assistant"
}

public enum FilterOperatorChoice: String, CaseIterable, Sendable {
    case contains = "contains"
    case eq = "eq"
    case notEq = "not_eq"
    case gt = "gt"
    case lt = "lt"
    case isNull = "is_null"
    case isNotNull = "is_not_null"

    public var label: String {
        switch self {
        case .contains:  return "CONTAINS"
        case .eq:        return "="
        case .notEq:     return "!="
        case .gt:        return ">"
        case .lt:        return "<"
        case .isNull:    return "IS NULL"
        case .isNotNull: return "IS NOT NULL"
        }
    }

    public var needsValue: Bool {
        self != .isNull && self != .isNotNull
    }
}

public enum SafeModeChoice: String, CaseIterable, Sendable {
    case off = "off"
    case alert = "alert"
    case guarded = "guarded"

    public var label: String {
        switch self {
        case .off:     return "Off"
        case .alert:   return "Alert"
        case .guarded: return "Guarded"
        }
    }
}

public enum AiProviderChoice: String, CaseIterable, Sendable {
    case localOffline = "Local Schema Helper"
    case ollama = "Ollama (Local)"
    case anthropic = "Anthropic (BYOK)"
    case openAI = "OpenAI (BYOK)"
    case gemini = "Gemini (BYOK)"
}

public enum AiPrivacyChoice: String, CaseIterable, Sendable {
    case never = "Never"
    case ask = "Ask"
    case schemaOnly = "Schema Only"
}

public struct WorkspaceTab: Identifiable, Sendable {
    public let id = UUID()
    public var title: String
    public var kind: WorkspaceTabKind
}

public struct StagedCellKey: Hashable, Sendable {
    public let rowIndex: Int
    public let colName: String

    public init(rowIndex: Int, colName: String) {
        self.rowIndex = rowIndex
        self.colName = colName
    }
}

@MainActor
public final class QryBaseAppState: ObservableObject {
    // Theme (pure-neutral Dark & Light)
    @Published public var isDarkMode: Bool = true
    public var theme: QryBaseTheme { isDarkMode ? .dark : .light }

    // Runtime Cloud / Self-Host Server Switcher (AGENTS.md §5)
    @Published public var cloudOrigin: String = "https://api.qrybase.dev"
    @Published public var isSelfHosted: Bool = false
    @Published public var accountEmail: String? = nil

    // Saved connections (non-secret metadata persisted locally; zero plaintext passwords)
    @Published public var connections: [SavedConnectionItem] = []

    // Active Workspace State
    @Published public var activeConnection: SavedConnectionItem?
    @Published public var sessionHandle: UInt64 = 0
    @Published public var databases: [String] = []
    @Published public var activeDatabase: String = "main"
    @Published public var schema: CoreSchemaInfo?
    @Published public var expandedTables: Set<String> = ["orders"]
    @Published public var activeTable: String? = nil

    @Published public var showLeftSidebar: Bool = true
    @Published public var showRightInspector: Bool = true
    @Published public var leftTab: LeftSidebarTab = .items
    @Published public var rightTab: RightInspectorTab = .details
    @Published public var bottomMode: BottomTableMode = .data

    // Filter Bar, Sorting, Pagination & Column Visibility
    @Published public var showFilterBar: Bool = false
    @Published public var filterColumn: String = ""
    @Published public var filterOp: FilterOperatorChoice = .contains
    @Published public var filterValue: String = ""
    @Published public var sortColumn: String? = nil
    @Published public var sortDescending: Bool = false
    @Published public var pageSize: Int = 100
    @Published public var pageOffset: Int = 0
    @Published public var hiddenColumns: Set<String> = []
    @Published public var sqlRowLimit: Int = 500 // 0 = No limit

    @Published public var tabs: [WorkspaceTab] = []
    @Published public var activeTabID: UUID?

    // Grid Result & Staged Diffs (backed by Rust PendingChangeLedger)
    @Published public var currentColumns: [CoreColumnMeta] = []
    @Published public var currentRows: [[CoreViewportCell]] = []
    @Published public var selectedRowIndex: Int?
    @Published public var lastExecutionMs: UInt64 = 0
    @Published public var lastResultHandle: UInt64 = 0
    @Published public var pendingCount: Int = 0
    @Published public var canUndo: Bool = false
    @Published public var canRedo: Bool = false
    @Published public var stagedCells: [StagedCellKey: String] = [:]
    @Published public var deletedRowIndices: Set<Int> = []
    @Published public var stagedInsertedRows: [CoreStagedInsertEntry] = []

    // SQL Editor, Saved Queries, History & Assistant
    @Published public var sqlText: String = """
    SELECT u.email, count(o.id) AS orders, sum(o.total_cents) AS revenue
    FROM users u
    JOIN orders o ON o.customer_id = u.id
    WHERE o.status = 'paid'
    GROUP BY u.email
    ORDER BY revenue DESC;
    """
    @Published public var savedQueries: [SavedQueryItem] = [
        SavedQueryItem(
            title: "Revenue by Customer",
            sql: """
            SELECT u.email, count(o.id) AS orders, sum(o.total_cents) AS revenue
            FROM users u
            JOIN orders o ON o.customer_id = u.id
            WHERE o.status = 'paid'
            GROUP BY u.email
            ORDER BY revenue DESC;
            """
        ),
        SavedQueryItem(
            title: "Unverified / Pending Users",
            sql: "SELECT id, name, email, status FROM users WHERE verified_at IS NULL ORDER BY name;"
        ),
    ]
    @Published public var queryHistory: [String] = []
    @Published public var statusMessage: String = ""
    @Published public var isErrorStatus: Bool = false

    // Assistant State
    @Published public var aiProvider: AiProviderChoice = .localOffline
    @Published public var aiPrivacy: AiPrivacyChoice = .schemaOnly
    @Published public var aiSessionApproved: Bool = false
    @Published public var aiPrompt: String = ""
    @Published public var aiResponse: String = ""
    @Published public var aiResponseIsSQL: Bool = false

    // Modals & Safe Mode Gates
    @Published public var showOpenDatabaseModal: Bool = false
    @Published public var showOpenAnythingModal: Bool = false
    @Published public var showCommitPreviewModal: Bool = false
    @Published public var showSelfHostModal: Bool = false
    @Published public var showCreateConnectionModal: Bool = false
    @Published public var showImportModal: Bool = false
    @Published public var showInsertRowModal: Bool = false
    @Published public var showRawSQLSafeModeModal: Bool = false
    @Published public var showPasswordPromptModal: Bool = false
    @Published public var passwordPromptConnection: SavedConnectionItem? = nil
    @Published public var pendingRawSQL: String = ""
    @Published public var pendingRawSafeMode: CoreSafeModeAssessment? = nil
    @Published public var previewPlan: CoreCommitPlan? = nil

    // Ephemeral in-memory password for active PostgreSQL/Redis session (never written to disk)
    private var activeSessionPassword: String = ""
    private let persistenceEnabled: Bool

    public init(persistToDisk: Bool = true) {
        self.persistenceEnabled = persistToDisk
        if persistToDisk, let loaded = Self.loadSavedConnections(), !loaded.isEmpty {
            self.connections = loaded
        } else {
            self.connections = Self.defaultDemoConnections()
        }
    }

    public static func defaultDemoConnections() -> [SavedConnectionItem] {
        [
            SavedConnectionItem(
                name: "PixelHaven Prod (Demo)",
                engine: .sqlite,
                engineBadge: "Pg",
                engineColorHex: 0x3B82F6,
                dialect: "sqlite",
                environment: .production,
                subtitle: "10.0.4.12 : billing (built-in sandbox)",
                database: "billing",
                sqlitePath: ":memory:",
                safeMode: "guarded"
            ),
            SavedConnectionItem(
                name: "Billing Core (Demo)",
                engine: .sqlite,
                engineBadge: "My",
                engineColorHex: 0xEA580C,
                dialect: "sqlite",
                environment: .staging,
                subtitle: "db-mysql-stg.internal : billing (sandbox)",
                database: "billing",
                sqlitePath: ":memory:",
                safeMode: "alert"
            ),
            SavedConnectionItem(
                name: "QryBase Local",
                engine: .sqlite,
                engineBadge: "Sq",
                engineColorHex: 0x22C55E,
                dialect: "sqlite",
                environment: .local,
                subtitle: ":memory: (in-memory SQLite)",
                database: "main",
                sqlitePath: ":memory:",
                safeMode: "off"
            ),
        ]
    }

    // MARK: - Persistence (non-secret metadata only)
    private static var connectionsFileURL: URL? {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)
            .first?
            .appendingPathComponent("QryBase", isDirectory: true)
            .appendingPathComponent("connections.json")
    }

    private static func loadSavedConnections() -> [SavedConnectionItem]? {
        guard let url = connectionsFileURL,
              let data = try? Data(contentsOf: url) else { return nil }
        return try? JSONDecoder().decode([SavedConnectionItem].self, from: data)
    }

    public func persistConnections() {
        guard persistenceEnabled, let url = Self.connectionsFileURL else { return }
        do {
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            let data = try JSONEncoder().encode(connections)
            try data.write(to: url, options: .atomic)
            try? FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
        } catch {
            setError("Failed to save connections: \(error.localizedDescription)")
        }
    }

    public func addConnection(_ conn: SavedConnectionItem) {
        connections.insert(conn, at: 0)
        persistConnections()
    }

    public func deleteConnection(id: String) {
        connections.removeAll { $0.id == id }
        persistConnections()
    }

    public func setStatus(_ msg: String) {
        statusMessage = msg
        isErrorStatus = false
    }

    public func setError(_ msg: String) {
        statusMessage = msg
        isErrorStatus = true
    }

    // MARK: - Connection Lifecycle
    public func testConnection(_ item: SavedConnectionItem, password: String = "") -> Result<String, Error> {
        do {
            let handle: UInt64
            switch item.engine {
            case .sqlite:
                handle = try QryBaseCore.openSQLite(path: item.sqlitePath ?? ":memory:")
            case .postgres:
                handle = try QryBaseCore.openPostgres(
                    host: item.host,
                    port: item.port,
                    user: item.username,
                    password: password,
                    database: item.database
                )
            case .redis:
                handle = try QryBaseCore.openRedis(host: item.host, port: item.port, password: password)
            }
            defer { QryBaseCore.closeSession(handle) }
            let dbs = try QryBaseCore.listDatabases(handle: handle)
            return .success("Connected successfully (\(dbs.count) database(s) visible)")
        } catch {
            return .failure(error)
        }
    }

    public func openConnection(_ item: SavedConnectionItem, password: String = "", seedDemoIfMemory: Bool = true) {
        closeActiveSession()
        var openedHandle: UInt64 = 0
        do {
            switch item.engine {
            case .sqlite:
                let path = item.sqlitePath ?? ":memory:"
                openedHandle = try QryBaseCore.openSQLite(path: path)
                if seedDemoIfMemory && path == ":memory:" {
                    seedSampleBillingDatabase(handle: openedHandle)
                }
            case .postgres:
                openedHandle = try QryBaseCore.openPostgres(
                    host: item.host,
                    port: item.port,
                    user: item.username,
                    password: password,
                    database: item.database
                )
            case .redis:
                openedHandle = try QryBaseCore.openRedis(host: item.host, port: item.port, password: password)
            }

            let dbList = (try? QryBaseCore.listDatabases(handle: openedHandle)) ?? []
            let resolvedDatabases = dbList.isEmpty ? [item.database] : dbList.map(\.name)
            let resolvedActiveDB = dbList.first(where: \.is_default)?.name ?? item.database
            let introspected = try QryBaseCore.introspectSchema(handle: openedHandle)

            self.sessionHandle = openedHandle
            openedHandle = 0
            self.activeConnection = item
            self.activeSessionPassword = password
            self.databases = resolvedDatabases
            self.activeDatabase = resolvedActiveDB
            self.schema = introspected
            self.hiddenColumns = []
            self.sortColumn = nil
            self.sortDescending = false
            self.pageOffset = 0
            self.tabs = []

            let defaultTable = self.schema?.tables.first(where: { $0.name == "users" })?.name
                ?? self.schema?.tables.first?.name
            if let tbl = defaultTable {
                openTableTab(tbl)
            } else {
                openSqlTab()
            }
            setStatus("Connected via qrybase-core \(QryBaseCore.coreVersion())")
        } catch {
            if openedHandle != 0 {
                QryBaseCore.closeSession(openedHandle)
            }
            let msg = error.localizedDescription
            let lower = msg.lowercased()
            if (item.engine == .postgres || item.engine == .redis),
               password.isEmpty,
               (lower.contains("password") || lower.contains("auth") || lower.contains("noauth") || lower.contains("scram")) {
                passwordPromptConnection = item
                showPasswordPromptModal = true
            }
            setError("Connection failed: \(msg)")
        }
    }

    public func switchDatabase(_ dbName: String) {
        guard var conn = activeConnection, dbName != activeDatabase else { return }
        if conn.engine == .postgres {
            conn.database = dbName
            openConnection(conn, password: activeSessionPassword)
        } else if conn.engine == .redis {
            if dbName.hasPrefix("db"), let idx = Int(dbName.dropFirst(2)) {
                if let res = try? QryBaseCore.executeQuery(handle: sessionHandle, sql: "SELECT \(idx)", maxRows: 1) {
                    QryBaseCore.freeCursor(res.result_handle)
                }
                activeDatabase = dbName
                if let tbl = activeTable { loadTableData(tbl) }
                setStatus("Switched Redis to \(dbName)")
            }
        } else {
            activeDatabase = dbName
            refreshSchema()
        }
    }

    public func setActiveSafeMode(_ level: SafeModeChoice) {
        guard var conn = activeConnection else { return }
        conn.safeMode = level.rawValue
        activeConnection = conn
        if let idx = connections.firstIndex(where: { $0.id == conn.id }) {
            connections[idx].safeMode = level.rawValue
            persistConnections()
        }
        setStatus("Safe Mode set to \(level.label)")
    }

    public func refreshSchema() {
        guard sessionHandle != 0 else { return }
        if let refreshed = try? QryBaseCore.introspectSchema(handle: sessionHandle) {
            self.schema = refreshed
        }
    }

    public func closeActiveSession() {
        if lastResultHandle != 0 {
            QryBaseCore.freeCursor(lastResultHandle)
            lastResultHandle = 0
        }
        if sessionHandle != 0 {
            QryBaseCore.closeSession(sessionHandle)
            sessionHandle = 0
        }
        activeConnection = nil
        activeSessionPassword = ""
        aiSessionApproved = false
        aiResponse = ""
        aiResponseIsSQL = false
        activeTable = nil
        schema = nil
        tabs = []
        activeTabID = nil
        currentColumns = []
        currentRows = []
        selectedRowIndex = nil
        clearStagedUIState()
    }

    // MARK: - Tabs, Table Browsing, Sorting, Filtering & Pagination
    public func openTableTab(_ tableName: String) {
        if activeTable != tableName {
            if pendingCount > 0 {
                discardStagedChanges()
            }
            sortColumn = nil
            sortDescending = false
            pageOffset = 0
            hiddenColumns = []
            filterColumn = ""
            filterValue = ""
            showFilterBar = false
        }
        activeTable = tableName
        bottomMode = .data
        if let existing = tabs.first(where: { $0.kind == .tableData(table: tableName) }) {
            activeTabID = existing.id
        } else {
            let tab = WorkspaceTab(title: tableName, kind: .tableData(table: tableName))
            tabs.append(tab)
            activeTabID = tab.id
        }
        loadTableData(tableName)
    }

    public func openSqlTab(withSQL sql: String? = nil) {
        if let sql {
            sqlText = sql
        }
        let tab = WorkspaceTab(title: "SQL Query", kind: .sqlEditor)
        tabs.append(tab)
        activeTabID = tab.id
    }

    public func closeTab(_ id: UUID) {
        guard let idx = tabs.firstIndex(where: { $0.id == id }) else { return }
        tabs.remove(at: idx)
        if activeTabID == id {
            if let next = tabs.last {
                activeTabID = next.id
                if case .tableData(let tbl) = next.kind {
                    openTableTab(tbl)
                }
            } else {
                openSqlTab()
            }
        }
    }

    public func toggleSort(column: String) {
        if sortColumn == column {
            if sortDescending {
                sortColumn = nil
                sortDescending = false
            } else {
                sortDescending = true
            }
        } else {
            sortColumn = column
            sortDescending = false
        }
        pageOffset = 0
        if let tbl = activeTable {
            loadTableData(tbl)
        }
    }

    public func nextPage() {
        guard currentRows.count >= pageSize, let tbl = activeTable else { return }
        pageOffset += pageSize
        loadTableData(tbl)
    }

    public func previousPage() {
        guard pageOffset > 0, let tbl = activeTable else { return }
        pageOffset = max(0, pageOffset - pageSize)
        loadTableData(tbl)
    }

    public func loadTableData(_ tableName: String) {
        guard sessionHandle != 0 else { return }
        let tableInfo = schema?.tables.first(where: { $0.name == tableName })
        let tableSchema = (activeConnection?.engine == .postgres) ? (tableInfo?.schema ?? "public") : ""

        var filters: [CoreFilterRule] = []
        if showFilterBar, !filterColumn.trimmingCharacters(in: .whitespaces).isEmpty {
            if !filterOp.needsValue || !filterValue.isEmpty {
                filters.append(CoreFilterRule(
                    column: filterColumn.trimmingCharacters(in: .whitespaces),
                    op: filterOp.rawValue,
                    value: filterValue
                ))
            }
        }

        do {
            let sql = try QryBaseCore.buildBrowseSQL(
                handle: sessionHandle,
                schema: tableSchema,
                table: tableName,
                filters: filters,
                orderCol: sortColumn ?? "",
                orderDesc: sortDescending,
                limit: pageSize,
                offset: pageOffset
            )
            runQueryInternal(sql, maxRows: pageSize)
            if pendingCount > 0, let snap = try? QryBaseCore.stagedSnapshot(handle: sessionHandle) {
                applyStagedSnapshot(snap)
            }
        } catch {
            setError("Browse query error: \(error.localizedDescription)")
        }
    }

    // MARK: - SQL Editor with Safe Mode Gate & Auto Schema Refresh
    public func runCurrentSQL(bypassSafeMode: Bool = false) {
        runSQLText(sqlText, bypassSafeMode: bypassSafeMode)
    }

    public func runSQLText(_ rawSQL: String, bypassSafeMode: Bool = false) {
        guard sessionHandle != 0 else { return }
        let trimmed = rawSQL.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }

        let dialect = activeConnection?.dialect ?? "postgres"
        let smLevel = activeConnection?.safeMode ?? "alert"

        if !bypassSafeMode {
            if let assess = try? QryBaseCore.evaluateSafeMode(sql: trimmed, level: smLevel, dialect: dialect),
               assess.action != "allow" {
                pendingRawSQL = trimmed
                pendingRawSafeMode = assess
                showRawSQLSafeModeModal = true
                return
            }
        }

        if queryHistory.first != trimmed {
            queryHistory.insert(trimmed, at: 0)
        }
        let maxR = sqlRowLimit == 0 ? 0 : sqlRowLimit
        runQueryInternal(trimmed, maxRows: maxR)

        // Refresh schema automatically after DDL or mutating SQL statements
        if let assess = try? QryBaseCore.evaluateSafeMode(sql: trimmed, level: "alert", dialect: dialect),
           assess.safety_class != "read_only" {
            refreshSchema()
        }
    }

    public func confirmPendingRawSQL() {
        showRawSQLSafeModeModal = false
        let sql = pendingRawSQL
        pendingRawSQL = ""
        pendingRawSafeMode = nil
        guard !sql.isEmpty else { return }
        runSQLText(sql, bypassSafeMode: true)
    }

    public func beautifyCurrentSQL() {
        let dialect = activeConnection?.dialect ?? "postgres"
        sqlText = QryBaseCore.beautifySQL(sqlText, dialect: dialect)
    }

    public func saveCurrentQuery(title: String) {
        let trimmedTitle = title.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedSQL = sqlText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmedTitle.isEmpty, !trimmedSQL.isEmpty else { return }
        savedQueries.insert(SavedQueryItem(title: trimmedTitle, sql: trimmedSQL), at: 0)
        setStatus("Saved query \"\(trimmedTitle)\"")
    }

    public func deleteSavedQuery(id: String) {
        savedQueries.removeAll { $0.id == id }
    }

    public func clearQueryHistory() {
        queryHistory.removeAll()
        setStatus("Cleared query history")
    }

    public func runFirstStatementSQL() {
        guard sessionHandle != 0 else { return }
        let dialect = activeConnection?.dialect ?? "postgres"
        if let stmts = try? QryBaseCore.splitStatements(sqlText, dialect: dialect),
           let first = stmts.first {
            runSQLText(first.text)
            return
        }
        runCurrentSQL()
    }

    // MARK: - Staged Diffs (Edit, Insert, Delete, Undo, Redo, Preview, Commit, Discard)
    public func primaryKeyColumnIndex(for tableName: String?) -> Int {
        if let tblName = tableName,
           let pkColName = schema?.tables.first(where: { $0.name == tblName })?.columns.first(where: \.is_primary_key)?.name,
           let idx = currentColumns.firstIndex(where: { $0.name == pkColName }) {
            return idx
        }
        return 0
    }

    public func stageCellEdit(rowIndex: Int, colIndex: Int, newValue: String) {
        guard sessionHandle != 0,
              rowIndex < currentRows.count,
              colIndex < currentColumns.count else { return }
        let pkIdx = primaryKeyColumnIndex(for: activeTable)
        let pkCol = currentColumns[pkIdx].name
        let pkVal = pkIdx < currentRows[rowIndex].count ? currentRows[rowIndex][pkIdx].text : ""
        let colName = currentColumns[colIndex].name
        let oldVal = currentRows[rowIndex][colIndex].null ? "NULL" : currentRows[rowIndex][colIndex].text

        do {
            let snap = try QryBaseCore.stageEdit(
                handle: sessionHandle,
                pkCol: pkCol,
                pkVal: pkVal,
                col: colName,
                oldVal: oldVal,
                newVal: newValue
            )
            applyStagedSnapshot(snap)
            setStatus("\(pendingCount) pending change(s) · ⌘S to commit")
        } catch {
            setError("Stage error: \(error.localizedDescription)")
        }
    }

    public func stageNewRow(values: [String: String?]) {
        guard sessionHandle != 0 else { return }
        let tempId = "new-\(UUID().uuidString.prefix(8))"
        do {
            let snap = try QryBaseCore.stageInsert(handle: sessionHandle, tempId: tempId, values: values)
            applyStagedSnapshot(snap)
            setStatus("Staged new row · \(pendingCount) pending change(s)")
        } catch {
            setError("Stage insert error: \(error.localizedDescription)")
        }
    }

    /// Validate and normalize a QryBase Cloud / self-hosted server origin (`https://` or loopback `http://`).
    /// Rejects look-alike hosts like `http://localhost.evil.com`, embedded credentials, paths, queries, or fragments.
    public static func validateServerOrigin(_ raw: String) -> String? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty,
              let comps = URLComponents(string: trimmed),
              let scheme = comps.scheme?.lowercased(),
              let host = comps.host?.lowercased(),
              !host.isEmpty,
              comps.user == nil,
              comps.password == nil,
              comps.query == nil,
              comps.fragment == nil,
              comps.path.isEmpty || comps.path == "/" else {
            return nil
        }
        let isLoopback = host == "localhost" || host == "127.0.0.1" || host == "::1"
        guard scheme == "https" || (scheme == "http" && isLoopback) else {
            return nil
        }
        let hostPart = host.contains(":") ? "[\(host)]" : host
        if let port = comps.port {
            return "\(scheme)://\(hostPart):\(port)"
        }
        return "\(scheme)://\(hostPart)"
    }

    public func stageDeleteRow(rowIndex: Int) {
        guard sessionHandle != 0, rowIndex < currentRows.count, !currentColumns.isEmpty else { return }
        let pkIdx = primaryKeyColumnIndex(for: activeTable)
        let pkCol = currentColumns[pkIdx].name
        let pkVal = pkIdx < currentRows[rowIndex].count ? currentRows[rowIndex][pkIdx].text : ""
        var origRow: [String: String?] = [:]
        for (i, col) in currentColumns.enumerated() where i < currentRows[rowIndex].count {
            let cell = currentRows[rowIndex][i]
            origRow.updateValue(cell.null ? nil : cell.text, forKey: col.name)
        }
        do {
            let snap = try QryBaseCore.stageDelete(
                handle: sessionHandle,
                pkCol: pkCol,
                pkVal: pkVal,
                originalRow: origRow
            )
            applyStagedSnapshot(snap)
            setStatus("Staged row deletion · \(pendingCount) pending change(s)")
        } catch {
            setError("Stage delete error: \(error.localizedDescription)")
        }
    }

    public func undoStagedChange() {
        guard sessionHandle != 0 else { return }
        do {
            let snap = try QryBaseCore.undoStaged(handle: sessionHandle)
            applyStagedSnapshot(snap)
            setStatus("Undid staged change (\(pendingCount) pending)")
        } catch {
            setError("Undo failed: \(error.localizedDescription)")
        }
    }

    public func redoStagedChange() {
        guard sessionHandle != 0 else { return }
        do {
            let snap = try QryBaseCore.redoStaged(handle: sessionHandle)
            applyStagedSnapshot(snap)
            setStatus("Redid staged change (\(pendingCount) pending)")
        } catch {
            setError("Redo failed: \(error.localizedDescription)")
        }
    }

    private func activeTableSchemaName() -> String {
        guard activeConnection?.engine == .postgres,
              let tbl = activeTable,
              let info = schema?.tables.first(where: { $0.name == tbl }) else {
            return ""
        }
        return info.schema
    }

    public func openCommitPreview() {
        guard sessionHandle != 0, let tbl = activeTable, pendingCount > 0 else { return }
        let sm = activeConnection?.safeMode ?? "alert"
        do {
            previewPlan = try QryBaseCore.previewStagedSQL(
                handle: sessionHandle,
                schema: activeTableSchemaName(),
                table: tbl,
                safeMode: sm
            )
            showCommitPreviewModal = true
        } catch {
            setError("Preview error: \(error.localizedDescription)")
        }
    }

    public func confirmCommitStaged() {
        guard sessionHandle != 0, let tbl = activeTable else { return }
        do {
            let affected = try QryBaseCore.commitStaged(
                handle: sessionHandle,
                schema: activeTableSchemaName(),
                table: tbl
            )
            clearStagedUIState()
            showCommitPreviewModal = false
            refreshSchema()
            loadTableData(tbl)
            setStatus("Committed cleanly (\(affected) row(s) affected)")
        } catch {
            setError("Commit failed: \(error.localizedDescription)")
        }
    }

    public func discardStagedChanges() {
        guard sessionHandle != 0 else { return }
        QryBaseCore.discardStaged(handle: sessionHandle)
        clearStagedUIState()
        setStatus("Discarded all staged changes")
    }

    private func clearStagedUIState() {
        pendingCount = 0
        canUndo = false
        canRedo = false
        stagedCells = [:]
        deletedRowIndices = []
        stagedInsertedRows = []
    }

    private func applyStagedSnapshot(_ snap: CoreStagedSnapshot) {
        pendingCount = snap.pending_count
        canUndo = snap.can_undo
        canRedo = snap.can_redo
        stagedInsertedRows = snap.inserted_rows

        let pkIdx = primaryKeyColumnIndex(for: activeTable)
        let pkCol = pkIdx < currentColumns.count ? currentColumns[pkIdx].name : "id"

        var rowByPkKey: [String: Int] = [:]
        for (idx, row) in currentRows.enumerated() where pkIdx < row.count {
            rowByPkKey["\(pkCol)=\(row[pkIdx].text)"] = idx
        }

        var nextCells: [StagedCellKey: String] = [:]
        for e in snap.edits {
            if let rIdx = rowByPkKey[e.pk_key] {
                nextCells[StagedCellKey(rowIndex: rIdx, colName: e.column)] = e.new_value
            }
        }
        stagedCells = nextCells

        var nextDeleted: Set<Int> = []
        for pkKey in snap.deleted_pks {
            if let rIdx = rowByPkKey[pkKey] {
                nextDeleted.insert(rIdx)
            }
        }
        deletedRowIndices = nextDeleted
    }

    // MARK: - Export, Backup, Restore & Import
    public func exportCurrentResult(format: String) -> String? {
        guard lastResultHandle != 0 else { return nil }
        let tbl = activeTable ?? "query_result"
        let dialect = activeConnection?.dialect ?? "postgres"
        return QryBaseCore.exportResult(resultHandle: lastResultHandle, format: format, table: tbl, dialect: dialect)
    }

    public func generateSQLBackup(for conn: SavedConnectionItem, password: String = "") throws -> String {
        let handle: UInt64
        switch conn.engine {
        case .sqlite:
            let path = conn.sqlitePath ?? ":memory:"
            handle = try QryBaseCore.openSQLite(path: path)
            if path == ":memory:" {
                seedSampleBillingDatabase(handle: handle)
            }
        case .postgres:
            handle = try QryBaseCore.openPostgres(
                host: conn.host,
                port: conn.port,
                user: conn.username,
                password: password,
                database: conn.database
            )
        case .redis:
            throw CoreError(message: "SQL dump backup is only supported for SQL engines")
        }
        defer { QryBaseCore.closeSession(handle) }

        let sch = try QryBaseCore.introspectSchema(handle: handle)
        var lines: [String] = [
            "-- QryBase SQL Backup (\(conn.name))",
            "-- Generated by qrybase-core \(QryBaseCore.coreVersion())",
            "",
        ]
        for tbl in sch.tables {
            let escaped = tbl.name.replacingOccurrences(of: "\"", with: "\"\"")
            let qualified: String = {
                if conn.engine == .postgres && !tbl.schema.isEmpty && tbl.schema != "public" {
                    let schEsc = tbl.schema.replacingOccurrences(of: "\"", with: "\"\"")
                    return "\"\(schEsc)\".\"\(escaped)\""
                }
                return "\"\(escaped)\""
            }()
            let pkCols = tbl.columns.filter(\.is_primary_key)
            let inlinePK = pkCols.count == 1
            var defs = tbl.columns.map { col -> String in
                let colEsc = col.name.replacingOccurrences(of: "\"", with: "\"\"")
                var parts = ["\"\(colEsc)\"", col.data_type]
                if inlinePK && col.is_primary_key { parts.append("PRIMARY KEY") }
                if !col.nullable && !(inlinePK && col.is_primary_key) { parts.append("NOT NULL") }
                return parts.joined(separator: " ")
            }
            if pkCols.count > 1 {
                let pkList = pkCols
                    .map { "\"\($0.name.replacingOccurrences(of: "\"", with: "\"\""))\"" }
                    .joined(separator: ", ")
                defs.append("PRIMARY KEY (\(pkList))")
            }
            let colDefs = defs.joined(separator: ", ")
            lines.append("-- Table: \(tbl.name)")
            if conn.engine == .postgres && !tbl.schema.isEmpty && tbl.schema != "public" {
                let schEsc = tbl.schema.replacingOccurrences(of: "\"", with: "\"\"")
                lines.append("CREATE SCHEMA IF NOT EXISTS \"\(schEsc)\";")
                lines.append("SET search_path TO \"\(schEsc)\";")
            }
            if !colDefs.isEmpty {
                lines.append("CREATE TABLE IF NOT EXISTS \(qualified) (\(colDefs));")
            }
            let res = try QryBaseCore.executeQuery(handle: handle, sql: "SELECT * FROM \(qualified);", maxRows: 0)
            defer { QryBaseCore.freeCursor(res.result_handle) }
            let sqlInserts = QryBaseCore.exportResult(
                resultHandle: res.result_handle,
                format: "sql",
                table: tbl.name,
                dialect: conn.dialect
            )
            if !sqlInserts.isEmpty {
                lines.append(sqlInserts)
            }
            if conn.engine == .postgres && !tbl.schema.isEmpty && tbl.schema != "public" {
                lines.append("RESET search_path;")
            }
        }
        return lines.joined(separator: "\n")
    }

    public func importTablePlusXML(_ xml: String) throws -> Int {
        let imported = try QryBaseCore.importTablePlusPlist(xml)
        for item in imported {
            addConnection(mapImported(item))
        }
        setStatus("Imported \(imported.count) connection(s) from TablePlus")
        return imported.count
    }

    public func importURLString(_ rawURL: String, name: String = "") throws {
        let imported = try QryBaseCore.importConnectionURL(rawURL, name: name)
        addConnection(mapImported(imported))
        setStatus("Imported connection \"\(imported.name)\"")
    }

    private func mapImported(_ item: CoreImportedConnection) -> SavedConnectionItem {
        let engine: ConnectionEngine = {
            switch item.engine.lowercased() {
            case "postgres": return .postgres
            case "redis":    return .redis
            default:         return .sqlite
            }
        }()
        let env = ConnectionEnvironment(rawValue: item.environment.lowercased()) ?? .local
        let subtitle = item.file_path ?? "\(item.host):\(item.port) : \(item.database ?? "")"
        return SavedConnectionItem(
            id: item.id,
            name: item.name,
            engine: engine,
            environment: env,
            subtitle: subtitle,
            host: item.host.isEmpty ? "127.0.0.1" : item.host,
            port: item.port == 0 ? engine.defaultPort : item.port,
            username: item.username ?? "postgres",
            database: item.database ?? "postgres",
            sqlitePath: item.file_path,
            safeMode: env == .production ? "guarded" : (env == .staging ? "alert" : "off")
        )
    }

    // MARK: - Assistant (Local Schema-Aware Helper + Privacy Policy)
    public func generateAssistantResponse() {
        let q = aiPrompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return }
        if aiPrivacy == .never {
            aiResponse = "Blocked by AI Privacy Policy (`Never`). Switch policy to `Schema Only` to generate schema-aware SQL."
            aiResponseIsSQL = false
            return
        }
        if aiPrivacy == .ask && !aiSessionApproved {
            aiResponse = "Confirmation required (`Ask` policy): approve schema metadata sharing for this session before generating SQL."
            aiResponseIsSQL = false
            return
        }
        let tables = schema?.tables ?? []
        let lower = q.lowercased()
        let matchedTable = tables.first(where: { lower.contains($0.name.lowercased()) })
            ?? tables.first(where: { $0.name == activeTable })
            ?? tables.first

        guard let tbl = matchedTable else {
            aiResponse = "SELECT 1;"
            aiResponseIsSQL = true
            return
        }

        let quoteIdent: (String) -> String = { raw in
            "\"\(raw.replacingOccurrences(of: "\"", with: "\"\""))\""
        }
        let cols = tbl.columns.map(\.name)
        let colList = cols.isEmpty ? "*" : cols.prefix(6).map(quoteIdent).joined(separator: ", ")
        let qTable = quoteIdent(tbl.name)
        let generated: String
        if lower.contains("count") || lower.contains("group") {
            let groupCol = quoteIdent(tbl.columns.first(where: { !$0.is_primary_key })?.name ?? cols.first ?? "id")
            generated = "SELECT \(groupCol), COUNT(*) AS total\nFROM \(qTable)\nGROUP BY \(groupCol)\nORDER BY total DESC\nLIMIT 50;"
        } else if lower.contains("null") || lower.contains("missing") {
            let nullableCol = quoteIdent(tbl.columns.first(where: \.nullable)?.name ?? cols.last ?? "id")
            generated = "SELECT \(colList)\nFROM \(qTable)\nWHERE \(nullableCol) IS NULL\nLIMIT 100;"
        } else {
            let orderCol = quoteIdent(tbl.columns.first(where: \.is_primary_key)?.name ?? cols.first ?? "id")
            generated = "SELECT \(colList)\nFROM \(qTable)\nORDER BY \(orderCol) DESC\nLIMIT 100;"
        }
        aiResponse = QryBaseCore.beautifySQL(generated, dialect: activeConnection?.dialect ?? "postgres")
        aiResponseIsSQL = true
    }

    // MARK: - Deep Link Handling (`qrybase://share?token=...`, `qrybase://connect?...`)
    public func handleDeepLink(_ url: URL) {
        let scheme = url.scheme?.lowercased() ?? ""
        guard scheme == "qrybase" || scheme == "dev.qrybase" else { return }
        guard let comps = URLComponents(url: url, resolvingAgainstBaseURL: false) else { return }
        switch url.host?.lowercased() {
        case "share":
            if let token = comps.queryItems?.first(where: { $0.name == "token" })?.value,
               !token.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                if let rawOrigin = comps.queryItems?.first(where: { $0.name == "origin" })?.value,
                   let normalized = Self.validateServerOrigin(rawOrigin) {
                    cloudOrigin = normalized
                    isSelfHosted = (normalized != "https://api.qrybase.dev")
                }
                setStatus("Opened shared link token \(token.prefix(10))…")
                showSelfHostModal = false
            }
        case "connect":
            if let raw = comps.queryItems?.first(where: { $0.name == "url" })?.value {
                do {
                    try importURLString(raw)
                } catch {
                    setError("Invalid connect deep link: \(error.localizedDescription)")
                }
            }
        default:
            break
        }
    }

    // MARK: - Internal Query Runner
    private func runQueryInternal(_ sql: String, maxRows: Int) {
        do {
            if lastResultHandle != 0 {
                QryBaseCore.freeCursor(lastResultHandle)
                lastResultHandle = 0
            }
            let res = try QryBaseCore.executeQuery(handle: sessionHandle, sql: sql, maxRows: maxRows)
            lastResultHandle = res.result_handle
            currentColumns = res.columns
            lastExecutionMs = res.execution_time_ms
            if res.row_count > 0 {
                let page = try QryBaseCore.fetchViewport(resultHandle: res.result_handle, rowStart: 0, rowCount: res.row_count)
                currentRows = page.rows
            } else {
                currentRows = []
            }
            selectedRowIndex = nil
            if let affected = res.affected_rows, res.columns.isEmpty {
                setStatus("\(affected) row(s) affected in \(res.execution_time_ms) ms")
            } else {
                let trunc = res.truncated ? " (limit reached)" : ""
                setStatus("\(res.row_count) row(s)\(trunc) in \(res.execution_time_ms) ms")
            }
        } catch {
            setError("SQL Error: \(error.localizedDescription)")
        }
    }

    private func seedSampleBillingDatabase(handle: UInt64) {
        let statements = [
            "CREATE TABLE addresses (id INTEGER PRIMARY KEY, user_id TEXT, city TEXT, country TEXT);",
            "CREATE TABLE audit_logs (id INTEGER PRIMARY KEY, actor TEXT, action TEXT, created_at TEXT);",
            "CREATE TABLE invoices (id INTEGER PRIMARY KEY, customer_id TEXT, amount_cents INTEGER, status TEXT);",
            "CREATE TABLE ledger_entries (id INTEGER PRIMARY KEY, account TEXT, delta_cents INTEGER, created_at TEXT);",
            "CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id TEXT, status TEXT, total_cents INTEGER, created_at TEXT);",
            "CREATE TABLE organizations (id INTEGER PRIMARY KEY, name TEXT, plan TEXT);",
            "CREATE TABLE permissions (id INTEGER PRIMARY KEY, key TEXT, description TEXT);",
            "CREATE TABLE roles (id INTEGER PRIMARY KEY, name TEXT);",
            "CREATE TABLE sessions (id INTEGER PRIMARY KEY, user_id TEXT, ip TEXT);",
            "CREATE TABLE subscriptions (id INTEGER PRIMARY KEY, org_id TEXT, tier TEXT, seats INTEGER);",
            "CREATE TABLE users (id TEXT PRIMARY KEY, name TEXT NOT NULL, role TEXT NOT NULL, email TEXT NOT NULL, verified_at TEXT, status TEXT NOT NULL);",
            "CREATE VIEW active_users AS SELECT id, name, role, email FROM users WHERE status = 'active';",
            "INSERT INTO users VALUES ('019ae6e1-d1af', 'Maya Lin', 'owner', 'maya@pixelhaven.dev', '2026-12-04 01:02:30', 'active');",
            "INSERT INTO users VALUES ('019ae6e2-8b3c', 'Liam Vance', 'admin', 'liam@pixelhaven.dev', '2026-12-04 04:18:12', 'active');",
            "INSERT INTO users VALUES ('019ae6e3-4f90', 'Sora Takahashi', 'member', 'sora@pixelhaven.dev', '2026-12-05 09:41:05', 'active');",
            "INSERT INTO users VALUES ('019ae6e4-c217', 'Elena Rostova', 'member', 'elena@pixelhaven.dev', NULL, 'pending');",
            "INSERT INTO users VALUES ('019ae6e5-7e04', 'Marcus Cole', 'billing', 'marcus@pixelhaven.dev', '2026-12-06 14:22:48', 'active');",
            "INSERT INTO users VALUES ('019ae6e6-9a51', 'Nadia Okafor', 'viewer', 'nadia@pixelhaven.dev', NULL, 'invited');",
            "INSERT INTO orders VALUES (1, '019ae6e1-d1af', 'paid', 184200, '2026-12-01 09:10:00');",
            "INSERT INTO orders VALUES (2, '019ae6e2-8b3c', 'paid', 96500, '2026-12-02 11:20:00');",
            "INSERT INTO orders VALUES (3, '019ae6e3-4f90', 'paid', 54000, '2026-12-03 16:45:00');",
        ]
        for sql in statements {
            if let res = try? QryBaseCore.executeQuery(handle: handle, sql: sql, maxRows: 1) {
                QryBaseCore.freeCursor(res.result_handle)
            }
        }
    }
}
