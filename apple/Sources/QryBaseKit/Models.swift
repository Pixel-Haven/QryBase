import Foundation
import SwiftUI

public struct SavedConnectionItem: Identifiable, Hashable, Sendable {
    public let id: String
    public var name: String
    public var engineBadge: String
    public var engineColor: Color
    public var dialect: String
    public var environment: ConnectionEnvironment
    public var subtitle: String
    public var host: String
    public var port: UInt16
    public var username: String
    public var database: String
    public var sqlitePath: String?
    public var safeMode: String

    public init(
        id: String = UUID().uuidString,
        name: String,
        engineBadge: String,
        engineColor: Color,
        dialect: String,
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
        self.engineBadge = engineBadge
        self.engineColor = engineColor
        self.dialect = dialect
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
    // Runtime Cloud / Self-Host Server Switcher (AGENTS.md §5)
    @Published public var cloudOrigin: String = "https://api.qrybase.dev"
    @Published public var isSelfHosted: Bool = false

    // Saved connections matching ui-welcome-connection-manager.jpg
    @Published public var connections: [SavedConnectionItem] = [
        SavedConnectionItem(
            name: "PixelHaven Prod (Demo)",
            engineBadge: "Pg",
            engineColor: Color(hex: 0x3B82F6),
            dialect: "sqlite",
            environment: .production,
            subtitle: "10.0.4.12 : billing (built-in sandbox)",
            database: "billing",
            sqlitePath: ":memory:",
            safeMode: "guarded"
        ),
        SavedConnectionItem(
            name: "Billing Core",
            engineBadge: "My",
            engineColor: Color(hex: 0xEA580C),
            dialect: "sqlite",
            environment: .production,
            subtitle: "db-mysql-prod.internal : billing",
            database: "billing",
            sqlitePath: ":memory:",
            safeMode: "guarded"
        ),
        SavedConnectionItem(
            name: "Analytics Stg",
            engineBadge: "Ch",
            engineColor: Color(hex: 0xEAB308),
            dialect: "sqlite",
            environment: .staging,
            subtitle: "clickhouse.stg.internal : events",
            database: "events",
            sqlitePath: ":memory:",
            safeMode: "alert"
        ),
        SavedConnectionItem(
            name: "QryBase Local",
            engineBadge: "Sq",
            engineColor: Color(hex: 0x22C55E),
            dialect: "sqlite",
            environment: .local,
            subtitle: "./dev-local.sqlite (in-memory)",
            database: "billing",
            sqlitePath: ":memory:",
            safeMode: "off"
        ),
    ]

    // Active Workspace State
    @Published public var activeConnection: SavedConnectionItem?
    @Published public var sessionHandle: UInt64 = 0
    @Published public var databases: [String] = ["defaultdb", "billing"]
    @Published public var activeDatabase: String = "billing"
    @Published public var schema: CoreSchemaInfo?
    @Published public var expandedTables: Set<String> = ["orders"]
    @Published public var activeTable: String? = "users"

    @Published public var showLeftSidebar: Bool = true
    @Published public var showRightInspector: Bool = true
    @Published public var leftTab: LeftSidebarTab = .items
    @Published public var rightTab: RightInspectorTab = .details
    @Published public var bottomMode: BottomTableMode = .data
    @Published public var showFilterBar: Bool = false
    @Published public var filterColumn: String = ""
    @Published public var filterValue: String = ""

    @Published public var tabs: [WorkspaceTab] = []
    @Published public var activeTabID: UUID?

    // Grid Result & Staged Diffs
    @Published public var currentColumns: [CoreColumnMeta] = []
    @Published public var currentRows: [[CoreViewportCell]] = []
    @Published public var selectedRowIndex: Int?
    @Published public var lastExecutionMs: UInt64 = 0
    @Published public var lastResultHandle: UInt64 = 0
    @Published public var pendingCount: Int = 0
    @Published public var stagedCells: [StagedCellKey: String] = [:]

    // SQL Editor & History
    @Published public var sqlText: String = """
    SELECT u.email, count(o.id) AS orders, sum(o.total_cents) AS revenue
    FROM users u
    JOIN orders o ON o.customer_id = u.id
    WHERE o.status = 'paid'
    GROUP BY u.email
    ORDER BY revenue DESC;
    """
    @Published public var queryHistory: [String] = []
    @Published public var statusMessage: String = ""

    // Modals
    @Published public var showOpenDatabaseModal: Bool = false
    @Published public var showOpenAnythingModal: Bool = false
    @Published public var showCommitPreviewModal: Bool = false
    @Published public var showSelfHostModal: Bool = false
    @Published public var showCreateConnectionModal: Bool = false
    @Published public var previewPlan: CoreCommitPlan?

    public init() {}

    public func openConnection(_ item: SavedConnectionItem, password: String = "") {
        closeActiveSession()
        do {
            let handle: UInt64
            if let path = item.sqlitePath {
                handle = try QryBaseCore.openSQLite(path: path)
                if path == ":memory:" {
                    seedSampleBillingDatabase(handle: handle)
                }
            } else {
                handle = try QryBaseCore.openPostgres(
                    host: item.host,
                    port: item.port,
                    user: item.username,
                    password: password,
                    database: item.database
                )
            }
            self.sessionHandle = handle
            self.activeConnection = item
            self.activeDatabase = item.database
            self.schema = try QryBaseCore.introspectSchema(handle: handle)

            let defaultTable = self.schema?.tables.first(where: { $0.name == "users" })?.name
                ?? self.schema?.tables.first?.name
            self.tabs = []
            if let tbl = defaultTable {
                openTableTab(tbl)
            } else {
                openSqlTab()
            }
            self.statusMessage = "Connected via qrybase-core \(QryBaseCore.coreVersion())"
        } catch {
            self.statusMessage = "Error: \(error.localizedDescription)"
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
        pendingCount = 0
        stagedCells = [:]
    }

    public func openTableTab(_ tableName: String) {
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

    public func openSqlTab() {
        let tab = WorkspaceTab(title: "SQL Query", kind: .sqlEditor)
        tabs.append(tab)
        activeTabID = tab.id
    }

    public func loadTableData(_ tableName: String) {
        guard sessionHandle != 0 else { return }
        let escaped = tableName.replacingOccurrences(of: "\"", with: "\"\"")
        var sql = "SELECT * FROM \"\(escaped)\""
        if showFilterBar, !filterColumn.isEmpty, !filterValue.isEmpty {
            let colEsc = filterColumn.replacingOccurrences(of: "\"", with: "\"\"")
            let valEsc = filterValue.replacingOccurrences(of: "'", with: "''")
            sql += " WHERE \"\(colEsc)\" LIKE '%\(valEsc)%'"
        }
        sql += " LIMIT 500;"
        runQueryInternal(sql)
    }

    public func runCurrentSQL() {
        guard sessionHandle != 0 else { return }
        let trimmed = sqlText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        queryHistory.insert(trimmed, at: 0)
        runQueryInternal(trimmed)
    }

    public func beautifyCurrentSQL() {
        let dialect = activeConnection?.dialect ?? "postgres"
        sqlText = QryBaseCore.beautifySQL(sqlText, dialect: dialect)
    }

    public func stageCellEdit(rowIndex: Int, colIndex: Int, newValue: String) {
        guard sessionHandle != 0,
              rowIndex < currentRows.count,
              colIndex < currentColumns.count else { return }
        let pkCol = currentColumns.first?.name ?? "id"
        let pkVal = currentRows[rowIndex].first?.text ?? ""
        let colName = currentColumns[colIndex].name
        let oldVal = currentRows[rowIndex][colIndex].text

        do {
            pendingCount = try QryBaseCore.stageEdit(
                handle: sessionHandle,
                pkCol: pkCol,
                pkVal: pkVal,
                col: colName,
                oldVal: oldVal,
                newVal: newValue
            )
            stagedCells[StagedCellKey(rowIndex: rowIndex, colName: colName)] = newValue
            statusMessage = "\(pendingCount) pending change(s) · ⌘S to commit"
        } catch {
            statusMessage = "Stage error: \(error.localizedDescription)"
        }
    }

    public func openCommitPreview() {
        guard sessionHandle != 0, let tbl = activeTable, pendingCount > 0 else { return }
        let sm = activeConnection?.safeMode ?? "alert"
        do {
            previewPlan = try QryBaseCore.previewStagedSQL(
                handle: sessionHandle,
                schema: "",
                table: tbl,
                safeMode: sm
            )
            showCommitPreviewModal = true
        } catch {
            statusMessage = "Preview error: \(error.localizedDescription)"
        }
    }

    public func confirmCommitStaged() {
        guard sessionHandle != 0, let tbl = activeTable else { return }
        do {
            let affected = try QryBaseCore.commitStaged(handle: sessionHandle, schema: "", table: tbl)
            pendingCount = 0
            stagedCells = [:]
            showCommitPreviewModal = false
            loadTableData(tbl)
            statusMessage = "Committed cleanly (\(affected) row(s) updated)"
        } catch {
            statusMessage = "Commit failed: \(error.localizedDescription)"
        }
    }

    public func discardStagedChanges() {
        guard sessionHandle != 0 else { return }
        QryBaseCore.discardStaged(handle: sessionHandle)
        pendingCount = 0
        stagedCells = [:]
        statusMessage = "Discarded all staged changes"
    }

    private func runQueryInternal(_ sql: String) {
        do {
            if lastResultHandle != 0 {
                QryBaseCore.freeCursor(lastResultHandle)
                lastResultHandle = 0
            }
            let res = try QryBaseCore.executeQuery(handle: sessionHandle, sql: sql, maxRows: 500)
            lastResultHandle = res.result_handle
            currentColumns = res.columns
            lastExecutionMs = res.execution_time_ms
            if res.row_count > 0 {
                let page = try QryBaseCore.fetchViewport(resultHandle: res.result_handle, rowStart: 0, rowCount: 500)
                currentRows = page.rows
            } else {
                currentRows = []
            }
            selectedRowIndex = nil
            statusMessage = "\(res.row_count) rows in \(res.execution_time_ms) ms"
        } catch {
            statusMessage = "SQL Error: \(error.localizedDescription)"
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
            _ = try? QryBaseCore.executeQuery(handle: handle, sql: sql, maxRows: 1)
        }
    }
}
