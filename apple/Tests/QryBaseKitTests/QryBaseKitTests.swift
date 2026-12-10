import QryBaseKit
import XCTest

final class QryBaseKitTests: XCTestCase {
    func testSwiftCallsLiveRustCoreFFI() throws {
        XCTAssertFalse(QryBaseCore.coreVersion().isEmpty)

        // SQL Beautify & Safe Mode (including multi-statement piggyback protection!)
        let formatted = QryBaseCore.beautifySQL("select id, email from users where status = 'active';", dialect: "postgres")
        XCTAssertTrue(formatted.contains("SELECT id, email"))
        XCTAssertTrue(formatted.contains("\nFROM users"))

        let safe = try QryBaseCore.evaluateSafeMode(sql: "SELECT 1; DROP TABLE users;", level: "guarded", dialect: "postgres")
        XCTAssertEqual(safe.safety_class, "destructive")
        XCTAssertEqual(safe.action, "require_biometric")

        // Live SQLite session, multi-statement execution, leading-zero TEXT preservation,
        // staged edit + insert + delete + undo/redo, SQL preview, atomic commit, export
        let h = try QryBaseCore.openSQLite(path: ":memory:")
        defer { QryBaseCore.closeSession(h) }

        _ = try QryBaseCore.executeQuery(
            handle: h,
            sql: "CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT, zip TEXT, role TEXT); INSERT INTO users VALUES (1, 'maya@pixelhaven.dev', '01234', 'member');"
        )

        let schema = try QryBaseCore.introspectSchema(handle: h)
        XCTAssertEqual(schema.tables.first?.name, "users")
        XCTAssertEqual(schema.tables.first?.columns.first?.is_primary_key, true)

        let snap1 = try QryBaseCore.stageEdit(
            handle: h,
            pkCol: "id",
            pkVal: "1",
            col: "zip",
            oldVal: "01234",
            newVal: "02138"
        )
        XCTAssertEqual(snap1.pending_count, 1)
        XCTAssertTrue(snap1.can_undo)

        let snap2 = try QryBaseCore.stageInsert(
            handle: h,
            tempId: "tmp-1",
            values: ["id": "2", "email": "liam@pixelhaven.dev", "zip": "09999", "role": "admin"]
        )
        XCTAssertEqual(snap2.pending_count, 2)

        let undone = try QryBaseCore.undoStaged(handle: h)
        XCTAssertEqual(undone.pending_count, 1)
        XCTAssertTrue(undone.can_redo)

        let redone = try QryBaseCore.redoStaged(handle: h)
        XCTAssertEqual(redone.pending_count, 2)

        let plan = try QryBaseCore.previewStagedSQL(handle: h, schema: "", table: "users", safeMode: "alert")
        XCTAssertEqual(plan.statements.count, 2)
        XCTAssertTrue(plan.statements[0].contains("'02138'"))

        let affected = try QryBaseCore.commitStaged(handle: h, schema: "", table: "users")
        XCTAssertEqual(affected, 2)

        let res = try QryBaseCore.executeQuery(handle: h, sql: "SELECT id, email, zip, role FROM users ORDER BY id;")
        defer { QryBaseCore.freeCursor(res.result_handle) }
        let page = try QryBaseCore.fetchViewport(resultHandle: res.result_handle, rowStart: 0, rowCount: 10)
        XCTAssertEqual(page.rows.count, 2)
        XCTAssertEqual(page.rows[0][2].text, "02138")

        let csv = QryBaseCore.exportResult(resultHandle: res.result_handle, format: "csv", table: "users", dialect: "sqlite")
        XCTAssertTrue(csv.contains("1,maya@pixelhaven.dev,02138,member"))

        // Error diagnostics on failed open
        XCTAssertThrowsError(try QryBaseCore.openPostgres(host: "127.0.0.1", port: 1, user: "u", password: "", database: "db")) { err in
            XCTAssertFalse(err.localizedDescription.isEmpty)
        }
    }

    @MainActor
    func testAppStateEndToEndFeatures() throws {
        let state = QryBaseAppState(persistToDisk: false)
        XCTAssertFalse(state.connections.isEmpty)

        // Open built-in production demo sandbox (Safe Mode = guarded)
        let prodDemo = try XCTUnwrap(state.connections.first)
        state.openConnection(prodDemo)
        XCTAssertNotEqual(state.sessionHandle, 0)
        XCTAssertFalse(state.databases.isEmpty)
        XCTAssertEqual(state.activeTable, "users")
        XCTAssertGreaterThan(state.currentRows.count, 0)
        XCTAssertFalse(state.schema?.views.isEmpty ?? true)

        // Filter Bar using Rust buildBrowseSQL
        state.showFilterBar = true
        state.filterColumn = "role"
        state.filterOp = .eq
        state.filterValue = "owner"
        state.loadTableData("users")
        XCTAssertEqual(state.currentRows.count, 1)
        XCTAssertEqual(state.currentRows[0][1].text, "Maya Lin")

        // Clear filter & test sorting
        state.showFilterBar = false
        state.toggleSort(column: "name")
        XCTAssertEqual(state.sortColumn, "name")
        XCTAssertFalse(state.sortDescending)

        // Stage edit + undo + redo + commit via QryBaseAppState
        state.stageCellEdit(rowIndex: 0, colIndex: 2, newValue: "principal")
        XCTAssertEqual(state.pendingCount, 1)
        state.undoStagedChange()
        XCTAssertEqual(state.pendingCount, 0)
        state.redoStagedChange()
        XCTAssertEqual(state.pendingCount, 1)
        state.openCommitPreview()
        XCTAssertTrue(state.showCommitPreviewModal)
        state.confirmCommitStaged()
        XCTAssertEqual(state.pendingCount, 0)
        XCTAssertFalse(state.isErrorStatus)

        // Safe Mode MUST intercept destructive raw SQL on guarded connection!
        state.sqlText = "DELETE FROM users;"
        state.runCurrentSQL()
        XCTAssertTrue(state.showRawSQLSafeModeModal)
        XCTAssertEqual(state.pendingRawSafeMode?.safety_class, "destructive")

        // Assistant respects privacy policy & generates valid schema-aware SQL
        state.aiPrompt = "count users by role"
        state.aiPrivacy = .never
        state.generateAssistantResponse()
        XCTAssertTrue(state.aiResponse.contains("Blocked"))

        state.aiPrivacy = .schemaOnly
        state.generateAssistantResponse()
        XCTAssertTrue(state.aiResponse.contains("SELECT"))
        XCTAssertTrue(state.aiResponse.contains("FROM users"))

        // Import from URL + TablePlus plist
        try state.importURLString("postgres://alice@127.0.0.1:5432/analytics", name: "Imported PG")
        XCTAssertEqual(state.connections.first?.name, "Imported PG")

        // Generate SQL backup
        let backup = try state.generateSQLBackup(for: prodDemo)
        XCTAssertTrue(backup.contains("INSERT INTO"))

        // Theme toggle
        XCTAssertTrue(state.theme.isDark)
        state.isDarkMode = false
        XCTAssertFalse(state.theme.isDark)

        state.closeActiveSession()
        XCTAssertEqual(state.sessionHandle, 0)
    }
}
