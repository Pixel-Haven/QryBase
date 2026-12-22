import QryBaseKit
import CryptoKit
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

        let setupRes = try QryBaseCore.executeQuery(
            handle: h,
            sql: "CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT, zip TEXT, role TEXT); INSERT INTO users VALUES (1, 'maya@pixelhaven.dev', '01234', 'member');"
        )
        QryBaseCore.freeCursor(setupRes.result_handle)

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

        let csv = try QryBaseCore.exportResult(resultHandle: res.result_handle, format: "csv", table: "users", dialect: "sqlite")
        XCTAssertTrue(csv.contains("1,maya@pixelhaven.dev,02138,member"))
        XCTAssertThrowsError(try QryBaseCore.exportResult(resultHandle: 999_999_999, format: "csv", table: "users", dialect: "sqlite"))

        // Error diagnostics on failed open
        XCTAssertThrowsError(try QryBaseCore.openPostgres(host: "127.0.0.1", port: 1, user: "u", password: "", database: "db")) { err in
            XCTAssertFalse(err.localizedDescription.isEmpty)
        }

        // Composite foreign keys must yield distinct SwiftUI Identifiable IDs and decode on_delete
        let fkHandle = try QryBaseCore.openSQLite(path: ":memory:")
        defer { QryBaseCore.closeSession(fkHandle) }
        let fkSetup = try QryBaseCore.executeQuery(
            handle: fkHandle,
            sql: """
            CREATE TABLE tenant_users (tenant_id INT NOT NULL, user_id INT NOT NULL, PRIMARY KEY (tenant_id, user_id));
            CREATE TABLE tenant_orders (
                id INT PRIMARY KEY,
                tenant_id INT NOT NULL,
                user_id INT NOT NULL,
                FOREIGN KEY (tenant_id, user_id) REFERENCES tenant_users (tenant_id, user_id) ON DELETE CASCADE
            );
            """
        )
        QryBaseCore.freeCursor(fkSetup.result_handle)
        let fkSchema = try QryBaseCore.introspectSchema(handle: fkHandle)
        let childTable = try XCTUnwrap(fkSchema.tables.first(where: { $0.name == "tenant_orders" }))
        XCTAssertEqual(childTable.foreign_keys.count, 2)
        XCTAssertEqual(Set(childTable.foreign_keys.map(\.id)).count, 2, "Composite FK rows must have unique Identifiable IDs")
        XCTAssertEqual(childTable.foreign_keys.first?.on_delete, "CASCADE")
    }

    @MainActor
    func testAppStateEndToEndFeatures() throws {
        let state = QryBaseAppState(persistToDisk: false)
        XCTAssertFalse(state.connections.isEmpty)

        // Open built-in production demo sandbox (Safe Mode = guarded): starts on calm empty canvas
        // without eagerly loading all databases or auto-opening a tab!
        let prodDemo = try XCTUnwrap(state.connections.first)
        state.openConnection(prodDemo)
        XCTAssertNotEqual(state.sessionHandle, 0)
        XCTAssertTrue(state.tabs.isEmpty, "Initial connect must open calm empty canvas without auto-opening tabs")
        XCTAssertFalse(state.databasesLoaded, "All databases must load lazily when Open Database (⌘K) is opened")
        state.loadDatabasesIfNeeded()
        XCTAssertTrue(state.databasesLoaded)
        XCTAssertFalse(state.databases.isEmpty)
        state.openTableTab("users")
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

        // Clear filter & test sorting + primary-keyed staged edit surviving sort!
        state.showFilterBar = false
        state.toggleSort(column: "name")
        XCTAssertEqual(state.sortColumn, "name")
        XCTAssertFalse(state.sortDescending)

        // Stage edit on row 0, then reverse sort -> staged cell MUST follow the exact PK row!
        let editedPK = state.currentRows[0][0].text
        state.stageCellEdit(rowIndex: 0, colIndex: 2, newValue: "principal")
        XCTAssertEqual(state.pendingCount, 1)
        state.toggleSort(column: "name") // now DESC
        let movedRowIdx = try XCTUnwrap(state.currentRows.firstIndex(where: { $0[0].text == editedPK }))
        XCTAssertEqual(state.stagedCells[StagedCellKey(rowIndex: movedRowIdx, colName: "role")], "principal")

        // Undo + redo + commit via QryBaseAppState (Guarded Safe Mode enforces biometric verification!)
        state.undoStagedChange()
        XCTAssertEqual(state.pendingCount, 0)
        state.redoStagedChange()
        XCTAssertEqual(state.pendingCount, 1)
        state.openCommitPreview()
        XCTAssertTrue(state.showCommitPreviewModal)
        state.confirmCommitStaged() // unverified must be blocked on Guarded connection
        XCTAssertEqual(state.pendingCount, 1)
        XCTAssertTrue(state.isErrorStatus)
        state.confirmCommitStaged(biometricVerified: true)
        XCTAssertEqual(state.pendingCount, 0)
        XCTAssertFalse(state.isErrorStatus)

        // Switching tables MUST clear active Filter Bar cleanly (no "no such column" error!)
        state.showFilterBar = true
        state.filterColumn = "email"
        state.filterValue = "maya"
        state.openTableTab("orders")
        XCTAssertFalse(state.isErrorStatus, state.statusMessage)
        XCTAssertFalse(state.showFilterBar)
        XCTAssertEqual(state.currentRows.count, 3)
        state.openTableTab("users")

        // Safe Mode MUST intercept destructive raw SQL on guarded connection,
        // require biometric verification on require_biometric, and NOT overwrite multi-statement sqlText!
        let multiScript = "DELETE FROM users WHERE id = 'nonexistent';\nSELECT 1;"
        state.sqlText = multiScript
        state.runFirstStatementSQL()
        XCTAssertTrue(state.showRawSQLSafeModeModal)
        state.confirmPendingRawSQL(biometricVerified: false)
        XCTAssertTrue(state.showRawSQLSafeModeModal, "Guarded require_biometric must reject unverified confirmPendingRawSQL()")
        XCTAssertTrue(state.isErrorStatus)
        state.confirmPendingRawSQL(biometricVerified: true)
        XCTAssertFalse(state.showRawSQLSafeModeModal)
        XCTAssertEqual(state.sqlText, multiScript)

        state.sqlText = "DELETE FROM users;"
        state.runCurrentSQL()
        XCTAssertTrue(state.showRawSQLSafeModeModal)
        XCTAssertEqual(state.pendingRawSafeMode?.safety_class, "destructive")

        // Assistant respects privacy policy (.never, .ask consent gate, and .schemaOnly)
        state.aiPrompt = "count users by role"
        state.aiPrivacy = .never
        state.generateAssistantResponse()
        XCTAssertTrue(state.aiResponse.contains("Blocked"))
        XCTAssertFalse(state.aiResponseIsSQL)

        state.aiPrivacy = .ask
        state.aiSessionApproved = false
        state.generateAssistantResponse()
        XCTAssertTrue(state.aiResponse.contains("Confirmation required"))
        XCTAssertFalse(state.aiResponseIsSQL)

        state.aiSessionApproved = true
        state.generateAssistantResponse()
        XCTAssertTrue(state.aiResponseIsSQL)
        XCTAssertTrue(state.aiResponse.contains("FROM \"users\""))

        state.aiPrivacy = .schemaOnly
        state.generateAssistantResponse()
        XCTAssertTrue(state.aiResponseIsSQL)
        XCTAssertTrue(state.aiResponse.contains("SELECT"))
        XCTAssertTrue(state.aiResponse.contains("FROM \"users\""))

        // Deep links must reject non-qrybase schemes AND require explicit user approval before mutating state!
        let prevCount = state.connections.count
        state.handleDeepLink(URL(string: "https://evil.example/connect?url=sqlite:///:memory:")!)
        XCTAssertEqual(state.connections.count, prevCount)
        XCTAssertFalse(state.showDeepLinkApprovalModal)

        state.handleDeepLink(URL(string: "qrybase://share?token=abc123456789&origin=https://evil.internal")!)
        XCTAssertTrue(state.showDeepLinkApprovalModal)
        XCTAssertEqual(state.cloudOrigin, "https://api.qrybase.dev", "Deep link MUST NOT silently mutate cloudOrigin before approval")
        state.dismissPendingDeepLink()
        XCTAssertEqual(state.cloudOrigin, "https://api.qrybase.dev")

        // MySQL URL import is now natively supported via qb-driver-mysql; unknown schemes must still throw!
        try state.importURLString("mysql://root@127.0.0.1:3306/shop", name: "Imported MySQL")
        XCTAssertEqual(state.connections.first?.engine, .mysql)
        XCTAssertEqual(state.connections.first?.port, 3306)
        XCTAssertThrowsError(try state.importURLString("mongodb://admin@127.0.0.1:27017/app"))

        // Verify all 24 ConnectionEngine catalog entries have distinct badges & valid driver families
        XCTAssertEqual(ConnectionEngine.allCases.count, 24)
        XCTAssertEqual(Set(ConnectionEngine.allCases.map(\.badge)).count, 24)
        XCTAssertEqual(ConnectionEngine.kafka.driverFamily, .kafka)
        XCTAssertEqual(ConnectionEngine.redshift.driverFamily, .postgres)
        XCTAssertEqual(ConnectionEngine.cockroach.driverFamily, .postgres)
        XCTAssertEqual(ConnectionEngine.greenplum.driverFamily, .postgres)
        XCTAssertEqual(ConnectionEngine.mariadb.driverFamily, .mysql)
        state.addConnectionGroup("Production AWS")
        XCTAssertTrue(state.connectionGroups.contains("Production AWS"))

        // Import from URL + TablePlus plist (verifying tls_ca_path / sslrootcert forwarding)
        try state.importURLString("postgres://alice@127.0.0.1:5432/analytics?sslmode=verify-full&sslrootcert=/etc/ssl/acme-ca.pem", name: "Imported PG")
        XCTAssertEqual(state.connections.first?.name, "Imported PG")
        XCTAssertEqual(state.connections.first?.tlsMode, "verify_full")
        XCTAssertEqual(state.connections.first?.tlsCaPath, "/etc/ssl/acme-ca.pem")

        // Generate SQL backup (with CREATE TABLE DDL + INSERTs) and restore cleanly into empty :memory: DB
        let backup = try state.generateSQLBackup(for: prodDemo)
        XCTAssertTrue(backup.contains("CREATE TABLE IF NOT EXISTS"))
        XCTAssertTrue(backup.contains("INSERT INTO"))

        let restoreState = QryBaseAppState(persistToDisk: false)
        let restoreConn = SavedConnectionItem(
            name: "Restored Backup",
            engine: .sqlite,
            environment: .local,
            subtitle: ":memory:",
            database: "restored",
            sqlitePath: ":memory:",
            safeMode: "off"
        )
        restoreState.openConnection(restoreConn, seedDemoIfMemory: false)
        restoreState.sqlText = backup
        restoreState.runCurrentSQL(bypassSafeMode: true)
        XCTAssertFalse(restoreState.isErrorStatus, restoreState.statusMessage)
        restoreState.openTableTab("users")
        XCTAssertEqual(restoreState.currentRows.count, 6)
        restoreState.closeActiveSession()

        // Theme toggle & strict server origin validation (including IPv6 loopback & public IPv6!)
        XCTAssertTrue(state.theme.isDark)
        state.isDarkMode = false
        XCTAssertFalse(state.theme.isDark)
        XCTAssertEqual(QryBaseAppState.validateServerOrigin("https://qrybase.acme.internal/"), "https://qrybase.acme.internal")
        XCTAssertEqual(QryBaseAppState.validateServerOrigin("https://qrybase.acme.internal:443"), "https://qrybase.acme.internal")
        XCTAssertEqual(QryBaseAppState.validateServerOrigin("http://127.0.0.1:8080"), "http://127.0.0.1:8080")
        XCTAssertEqual(QryBaseAppState.validateServerOrigin("http://localhost:80"), "http://localhost")
        XCTAssertEqual(QryBaseAppState.validateServerOrigin("http://[::1]:8080"), "http://[::1]:8080")
        XCTAssertEqual(QryBaseAppState.validateServerOrigin("https://[2001:db8::1]:8443"), "https://[2001:db8::1]:8443")
        XCTAssertNil(QryBaseAppState.validateServerOrigin("http://[2001:db8::1]:8080"))
        XCTAssertNil(QryBaseAppState.validateServerOrigin("http://localhost.evil.com"))
        XCTAssertNil(QryBaseAppState.validateServerOrigin("https://127.0.0.%31"))
        XCTAssertNil(QryBaseAppState.validateServerOrigin("https://qrybase.acme.internal:0"))
        XCTAssertNil(QryBaseAppState.validateServerOrigin("javascript:alert(1)"))
        XCTAssertNil(QryBaseAppState.validateServerOrigin("https://qrybase.acme.internal/v2"))

        // Non-ASCII UTF-8 primary key staged edit & delete MUST align across Rust <-> Swift pk_key!
        let utf8State = QryBaseAppState(persistToDisk: false)
        let utf8Conn = SavedConnectionItem(
            name: "UTF-8 PK Test",
            engine: .sqlite,
            environment: .local,
            subtitle: ":memory:",
            database: "utf8",
            sqlitePath: ":memory:",
            safeMode: "off"
        )
        utf8State.openConnection(utf8Conn, seedDemoIfMemory: false)
        utf8State.sqlText = "CREATE TABLE tags (slug TEXT PRIMARY KEY, label TEXT); INSERT INTO tags VALUES ('café', 'coffee');"
        utf8State.runCurrentSQL()
        utf8State.openTableTab("tags")
        XCTAssertEqual(utf8State.currentRows.count, 1)
        utf8State.stageCellEdit(rowIndex: 0, colIndex: 1, newValue: "espresso")
        XCTAssertEqual(utf8State.pendingCount, 1)
        XCTAssertEqual(utf8State.stagedCells[StagedCellKey(rowIndex: 0, colName: "label")], "espresso", "UTF-8 PK staged edit must align with row 0")
        utf8State.confirmCommitStaged()
        XCTAssertEqual(utf8State.currentRows[0][1].text, "espresso")
        // Running SQL must populate sqlRows without contaminating table currentRows!
        utf8State.openSqlTab(withSQL: "SELECT 42 AS answer;")
        utf8State.runCurrentSQL()
        XCTAssertEqual(utf8State.sqlRows.first?.first?.text, "42")
        XCTAssertEqual(utf8State.currentRows[0][1].text, "espresso")
        // Failed loadTableData must clear currentRows (preventing staging against stale rows)
        utf8State.openTableTab("nonexistent_table_xyz")
        XCTAssertTrue(utf8State.isErrorStatus)
        XCTAssertTrue(utf8State.currentRows.isEmpty)
        utf8State.closeActiveSession()

        state.closeActiveSession()
        XCTAssertEqual(state.sessionHandle, 0)
    }

    @MainActor
    func testSQLiteFilePersistenceOnDisk() throws {
        let tmpDir = FileManager.default.temporaryDirectory.appendingPathComponent("qrybase-swift-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }
        let dbPath = tmpDir.appendingPathComponent("persisted.sqlite").path

        let conn = SavedConnectionItem(
            name: "Disk SQLite",
            engine: .sqlite,
            environment: .local,
            subtitle: dbPath,
            database: "persisted.sqlite",
            sqlitePath: dbPath,
            safeMode: "off"
        )

        // Session 1: Create table, insert row, stage edit, commit, close
        let s1 = QryBaseAppState(persistToDisk: false)
        s1.openConnection(conn)
        XCTAssertNotEqual(s1.sessionHandle, 0)
        s1.sqlText = "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL); INSERT INTO notes VALUES (1, 'hello');"
        s1.runCurrentSQL()
        s1.openTableTab("notes")
        XCTAssertEqual(s1.currentRows.count, 1)
        s1.stageCellEdit(rowIndex: 0, colIndex: 1, newValue: "persisted-world")
        s1.confirmCommitStaged()
        s1.closeActiveSession()

        // Session 2: Reopen exact file from disk and verify committed edit survived
        let s2 = QryBaseAppState(persistToDisk: false)
        s2.openConnection(conn)
        s2.openTableTab("notes")
        XCTAssertEqual(s2.currentRows.count, 1)
        XCTAssertEqual(s2.currentRows[0][1].text, "persisted-world")

        // Composite primary key inline edit MUST update ONLY the exact matching (team_id, user_id) row,
        // and tables with NO primary key MUST block inline editing!
        s2.sqlText = """
        CREATE TABLE memberships (team_id TEXT NOT NULL, user_id TEXT NOT NULL, role TEXT, PRIMARY KEY (team_id, user_id));
        INSERT INTO memberships VALUES ('t1', 'u1', 'editor'), ('t1', 'u2', 'viewer');
        CREATE TABLE no_pk_events (label TEXT);
        INSERT INTO no_pk_events VALUES ('evt-1'), ('evt-2');
        """
        s2.runCurrentSQL()
        s2.openTableTab("memberships")
        XCTAssertTrue(s2.canEditActiveTable)
        s2.stageCellEdit(rowIndex: 1, colIndex: 2, newValue: "NULL", isNull: false)
        s2.confirmCommitStaged()
        XCTAssertFalse(s2.isErrorStatus, s2.statusMessage)
        // Row 0 stays 'editor'; Row 1 became literal string "NULL" (not SQL NULL)!
        XCTAssertEqual(s2.currentRows[0][2].text, "editor")
        XCTAssertEqual(s2.currentRows[1][2].text, "NULL")
        XCTAssertFalse(s2.currentRows[1][2].null)

        s2.openTableTab("no_pk_events")
        XCTAssertFalse(s2.canEditActiveTable)
        s2.stageCellEdit(rowIndex: 0, colIndex: 0, newValue: "hijacked")
        XCTAssertTrue(s2.isErrorStatus)
        XCTAssertEqual(s2.pendingCount, 0)

        let dump = try s2.generateSQLBackup(for: conn)
        XCTAssertTrue(dump.contains("PRIMARY KEY (\"team_id\", \"user_id\")"), "Expected table-level composite PK in backup dump:\n\(dump)")
        let restoredPath = tmpDir.appendingPathComponent("restored.sqlite").path
        let restoreConn = SavedConnectionItem(
            name: "Restored SQLite",
            engine: .sqlite,
            environment: .local,
            subtitle: restoredPath,
            database: "restored.sqlite",
            sqlitePath: restoredPath,
            safeMode: "off"
        )
        let s3 = QryBaseAppState(persistToDisk: false)
        s3.openConnection(restoreConn)
        s3.sqlText = dump
        s3.runCurrentSQL()
        XCTAssertFalse(s3.isErrorStatus, "Restoring composite-PK backup failed: \(s3.statusMessage)")
        s3.openTableTab("memberships")
        XCTAssertEqual(s3.currentRows.count, 2)
        s3.closeActiveSession()

        // Assistant must quote identifiers safely.
        s2.aiPrivacy = .schemaOnly
        s2.aiPrompt = "count memberships"
        s2.generateAssistantResponse()
        XCTAssertTrue(s2.aiResponse.contains("\"memberships\""), "Expected quoted table identifier in assistant SQL: \(s2.aiResponse)")
        s2.closeActiveSession()
    }

    @MainActor
    func testLivePostgres18AndRedisThroughAppState() throws {
        // 1. Live PostgreSQL 18 (when TEST_PG_PORT is provided)
        if let pgPortStr = ProcessInfo.processInfo.environment["TEST_PG_PORT"],
           let pgPort = UInt16(pgPortStr) {
            let pgConn = SavedConnectionItem(
                name: "Live PG 18",
                engine: .postgres,
                environment: .production,
                subtitle: "127.0.0.1:\(pgPort) : qrybase_test",
                host: "127.0.0.1",
                port: pgPort,
                username: "qrybase",
                database: "qrybase_test",
                sqlitePath: nil,
                safeMode: "guarded"
            )
            let state = QryBaseAppState(persistToDisk: false)
            state.openConnection(pgConn, password: "qrybase_test_password")
            XCTAssertNotEqual(state.sessionHandle, 0, "Expected live PG 18 session: \(state.statusMessage)")
            XCTAssertFalse(state.databasesLoaded)
            state.loadDatabasesIfNeeded()
            XCTAssertTrue(state.databases.contains("qrybase_test"))
            XCTAssertTrue(state.databases.contains("postgres"))

            // Create table with PG 18 uuidv7(), TIMESTAMPTZ, DATE, NUMERIC(12,2), TEXT[], JSONB
            state.sqlText = """
            DROP TABLE IF EXISTS mac_app_pg18_test;
            CREATE TABLE mac_app_pg18_test (
                id UUID PRIMARY KEY DEFAULT uuidv7(),
                zip TEXT NOT NULL,
                score INT NOT NULL,
                price NUMERIC(12,2) NOT NULL,
                launch_date DATE NOT NULL,
                created_at TIMESTAMPTZ NOT NULL,
                tags TEXT[] NOT NULL,
                meta JSONB NOT NULL
            );
            INSERT INTO mac_app_pg18_test (zip, score, price, launch_date, created_at, tags, meta)
            VALUES
                ('02138', 100, 49.95, '2026-12-10', '2026-12-10 12:34:56Z', ARRAY['pg18','core'], '{"ok":true}'),
                ('94107', 200, -1234.50, '2026-01-15', '2026-01-15 08:00:00Z', ARRAY['billing'], '{"tier":"pro"}');
            """
            state.runCurrentSQL(bypassSafeMode: true)
            XCTAssertFalse(state.isErrorStatus, state.statusMessage)

            state.openTableTab("mac_app_pg18_test")
            XCTAssertEqual(state.currentRows.count, 2)
            // Verify rich PostgreSQL types decode accurately (never silent NULL!)
            let row0 = try XCTUnwrap(state.currentRows.first(where: { $0[1].text == "02138" }))
            XCTAssertEqual(row0[3].text, "49.95")
            XCTAssertEqual(row0[4].text, "2026-12-10")
            XCTAssertEqual(row0[5].text, "2026-12-10 12:34:56Z")
            XCTAssertEqual(row0[6].text, "{pg18,core}")
            XCTAssertEqual(row0[7].text, "{\"ok\": true}")

            // Filter Bar CONTAINS on INT column (must use ::text ILIKE on Postgres!)
            state.showFilterBar = true
            state.filterColumn = "score"
            state.filterOp = .contains
            state.filterValue = "20"
            state.loadTableData("mac_app_pg18_test")
            XCTAssertFalse(state.isErrorStatus, state.statusMessage)
            XCTAssertEqual(state.currentRows.count, 1)
            XCTAssertEqual(state.currentRows[0][1].text, "94107")

            // Stage edit preserving leading zero on PG TEXT column + Guarded commit check
            state.stageCellEdit(rowIndex: 0, colIndex: 1, newValue: "00700")
            XCTAssertEqual(state.pendingCount, 1)
            state.confirmCommitStaged()
            XCTAssertTrue(state.isErrorStatus)
            XCTAssertEqual(state.pendingCount, 1)
            state.confirmCommitStaged(biometricVerified: true)
            XCTAssertFalse(state.isErrorStatus, state.statusMessage)
            XCTAssertEqual(state.currentRows[0][1].text, "00700")

            // Safe Mode MUST intercept DROP TABLE on guarded PG 18 connection!
            state.sqlText = "DROP TABLE mac_app_pg18_test;"
            state.runCurrentSQL()
            XCTAssertTrue(state.showRawSQLSafeModeModal)

            // Real database switch on PostgreSQL!
            state.switchDatabase("postgres")
            XCTAssertEqual(state.activeDatabase, "postgres")
            XCTAssertNotEqual(state.sessionHandle, 0)
            state.closeActiveSession()
        }

        // 2. Live Redis 7 (when TEST_REDIS_PORT is provided)
        if let redisPortStr = ProcessInfo.processInfo.environment["TEST_REDIS_PORT"],
           let redisPort = UInt16(redisPortStr) {
            let rdConn = SavedConnectionItem(
                name: "Live Redis 7",
                engine: .redis,
                environment: .local,
                subtitle: "127.0.0.1:\(redisPort) (Redis)",
                host: "127.0.0.1",
                port: redisPort,
                username: "",
                database: "db0",
                sqlitePath: nil,
                safeMode: "off"
            )
            let state = QryBaseAppState(persistToDisk: false)
            state.openConnection(rdConn)
            XCTAssertNotEqual(state.sessionHandle, 0, "Expected live Redis session: \(state.statusMessage)")
            state.loadDatabasesIfNeeded()
            XCTAssertEqual(state.databases.count, 16)

            state.sqlText = "SET qrybase:live_test \"hello redis world\""
            state.runCurrentSQL(bypassSafeMode: true)
            XCTAssertFalse(state.isErrorStatus, state.statusMessage)

            state.sqlText = "GET qrybase:live_test"
            state.runCurrentSQL(bypassSafeMode: true)
            XCTAssertEqual(state.sqlRows.first?.first?.text, "hello redis world")

            // Scan keys table in db0
            state.openTableTab("keys")
            XCTAssertTrue(state.currentRows.contains { $0.first?.text == "qrybase:live_test" })

            // Switch to db1 via real Redis SELECT 1 and verify db isolation!
            state.switchDatabase("db1")
            XCTAssertEqual(state.activeDatabase, "db1")
            XCTAssertFalse(state.currentRows.contains { $0.first?.text == "qrybase:live_test" })
            state.sqlText = "SET qrybase:db1_key \"isolated db1\""
            state.runCurrentSQL(bypassSafeMode: true)
            state.openTableTab("keys")
            XCTAssertTrue(state.currentRows.contains { $0.first?.text == "qrybase:db1_key" })
            state.closeActiveSession()
        }
    }

    @MainActor
    func testConnectionSettingsUpsertReadOnlyAndAsyncTest() async throws {
        // 1. Legacy JSON decoding without new Connection Settings fields must succeed cleanly
        let legacyJSON = """
        {
          "id": "legacy-pg-1",
          "name": "Legacy RDS",
          "engine": "postgres",
          "engineBadge": "Pg",
          "engineColorHex": 3900150,
          "dialect": "postgres",
          "environment": "production",
          "subtitle": "rds.example.com:5432 : postgres",
          "host": "rds.example.com",
          "port": 5432,
          "username": "dbmasteruser",
          "database": "postgres",
          "safeMode": "guarded"
        }
        """
        let decoded = try JSONDecoder().decode(SavedConnectionItem.self, from: Data(legacyJSON.utf8))
        XCTAssertEqual(decoded.tlsMode, "prefer")
        XCTAssertTrue(decoded.savePasswordInKeychain)
        XCTAssertFalse(decoded.promptPasswordOnConnect)
        XCTAssertFalse(decoded.readOnly)
        XCTAssertTrue(decoded.allowAiSchema)
        XCTAssertEqual(decoded.connectTimeoutSeconds, 10)
        XCTAssertEqual(decoded.sshPort, 22)

        // 2. Upsert + Read-Only + Startup SQL + AI Policy + Async Probe
        let state = QryBaseAppState(persistToDisk: false)
        let conn = SavedConnectionItem(
            id: "ro-sqlite-1",
            name: "Read-Only Audit DB",
            engine: .sqlite,
            environment: .production,
            subtitle: ":memory:",
            database: "main",
            sqlitePath: ":memory:",
            safeMode: "off",
            readOnly: true,
            startupSql: "CREATE TEMP VIEW startup_check AS SELECT 42 AS answer;",
            allowAiSchema: false
        )
        state.addConnection(conn)
        let countAfterAdd = state.connections.count
        var updated = conn
        updated.name = "Read-Only Audit DB (Edited)"
        state.addConnection(updated)
        XCTAssertEqual(state.connections.count, countAfterAdd, "Upsert by ID must not duplicate connections")
        XCTAssertEqual(state.connections.first(where: { $0.id == "ro-sqlite-1" })?.name, "Read-Only Audit DB (Edited)")

        let probeResult = await state.testConnectionAsync(updated)
        if case .failure(let err) = probeResult {
            XCTFail("Expected async SQLite probe to succeed, got: \(err)")
        }

        state.openConnection(updated)
        XCTAssertNotEqual(state.sessionHandle, 0)
        XCTAssertFalse(state.canEditActiveTable, "Read-Only connection must disable inline grid editing")

        // Startup SQL ran automatically
        state.sqlText = "SELECT answer FROM startup_check;"
        state.runCurrentSQL(bypassSafeMode: true)
        XCTAssertFalse(state.isErrorStatus, state.statusMessage)
        XCTAssertEqual(state.sqlRows.first?.first?.text, "42")

        // Write SQL must be blocked on Read-Only connection
        state.sqlText = "DELETE FROM users;"
        state.runCurrentSQL(bypassSafeMode: true)
        XCTAssertTrue(state.isErrorStatus)
        XCTAssertTrue(state.statusMessage.contains("Read-Only"))

        // Connection-level AI Policy blocks Assistant when allowAiSchema == false
        state.aiPrivacy = .schemaOnly
        state.aiPrompt = "list users"
        state.generateAssistantResponse()
        XCTAssertFalse(state.aiResponseIsSQL)
        XCTAssertTrue(state.aiResponse.contains("Blocked by Connection AI Policy"))

        state.closeActiveSession()
    }

    @MainActor
    func testMultiDialectSyntaxHighlightingAndAsyncTabCaching() async throws {
        // 1. SQL dialects (Postgres, MySQL, SQLite, DuckDB, MSSQL, ClickHouse)
        let pgTokens = try QryBaseCore.highlightTokens(
            "SELECT u.email, count(o.id) FROM users u WHERE o.status = 'paid' AND o.total > 100 -- top",
            dialect: "postgres"
        )
        XCTAssertTrue(pgTokens.contains(where: { $0.kind == "keyword" }))
        XCTAssertTrue(pgTokens.contains(where: { $0.kind == "function" }))
        XCTAssertTrue(pgTokens.contains(where: { $0.kind == "string_literal" }))
        XCTAssertTrue(pgTokens.contains(where: { $0.kind == "number_literal" }))
        XCTAssertTrue(pgTokens.contains(where: { $0.kind == "comment" }))

        for sqlDialect in ["mysql", "sqlite", "duckdb", "mssql", "clickhouse"] {
            let toks = try QryBaseCore.highlightTokens("SELECT COUNT(*) FROM orders WHERE id = 42;", dialect: sqlDialect)
            XCTAssertTrue(toks.contains(where: { $0.kind == "keyword" }), "Missing keyword token for \(sqlDialect)")
            XCTAssertTrue(toks.contains(where: { $0.kind == "number_literal" }), "Missing number token for \(sqlDialect)")
        }

        // 2. Redis / Valkey CLI commands, keys, options, strings, numbers, comments
        let redisTokens = try QryBaseCore.highlightTokens("SET user:42 \"hello\" EX 60 # cache", dialect: "redis")
        XCTAssertTrue(redisTokens.contains(where: { $0.kind == "keyword" }))
        XCTAssertTrue(redisTokens.contains(where: { $0.kind == "parameter" }))
        XCTAssertTrue(redisTokens.contains(where: { $0.kind == "string_literal" }))
        XCTAssertTrue(redisTokens.contains(where: { $0.kind == "function" }))
        XCTAssertTrue(redisTokens.contains(where: { $0.kind == "number_literal" }))
        XCTAssertTrue(redisTokens.contains(where: { $0.kind == "comment" }))

        // 3. MongoDB MQL & Elasticsearch / DynamoDB JSON DSL
        let mongoTokens = try QryBaseCore.highlightTokens(
            "db.users.find({ \"status\": { \"$eq\": \"active\" }, \"active\": true })",
            dialect: "mongodb"
        )
        XCTAssertTrue(mongoTokens.contains(where: { $0.kind == "keyword" }))
        XCTAssertTrue(mongoTokens.contains(where: { $0.kind == "function" }))
        XCTAssertTrue(mongoTokens.contains(where: { $0.kind == "parameter" }))
        XCTAssertTrue(mongoTokens.contains(where: { $0.kind == "string_literal" }))

        let esTokens = try QryBaseCore.highlightTokens(
            "{ \"query\": { \"match\": { \"status\": \"paid\" } }, \"size\": 25 }",
            dialect: "elasticsearch"
        )
        XCTAssertTrue(esTokens.contains(where: { $0.kind == "parameter" }))
        XCTAssertTrue(esTokens.contains(where: { $0.kind == "string_literal" }))
        XCTAssertTrue(esTokens.contains(where: { $0.kind == "number_literal" }))

        // 4. ConnectionEngine dialects & legacy Redis syntaxDialect upgrade
        XCTAssertEqual(ConnectionEngine.redis.dialect, "redis")
        XCTAssertEqual(ConnectionEngine.mongodb.dialect, "mongodb")
        XCTAssertEqual(ConnectionEngine.elasticsearch.dialect, "elasticsearch")
        XCTAssertEqual(ConnectionEngine.dynamodb.dialect, "dynamodb")
        let legacyRedis = SavedConnectionItem(
            name: "Legacy Redis",
            engine: .redis,
            dialect: "postgres",
            environment: .local,
            subtitle: "127.0.0.1:6379"
        )
        XCTAssertEqual(legacyRedis.syntaxDialect, "redis")

        // 5. Async off-main-thread connection, lazy DB list, tab caching, and query execution
        let state = QryBaseAppState(persistToDisk: false)
        let localConn = try XCTUnwrap(state.connections.last)
        await state.openConnectionAsync(localConn)
        XCTAssertFalse(state.isBusy)
        XCTAssertNotEqual(state.sessionHandle, 0)
        XCTAssertTrue(state.tabs.isEmpty)
        XCTAssertFalse(state.databasesLoaded)

        await state.loadDatabasesAsync()
        XCTAssertTrue(state.databasesLoaded)
        XCTAssertFalse(state.isBusy)

        await state.openTableTabAsync("users")
        XCTAssertEqual(state.tabs.count, 1)
        XCTAssertEqual(state.activeTable, "users")
        let usersHandle1 = state.lastResultHandle
        XCTAssertNotEqual(usersHandle1, 0)

        await state.openTableTabAsync("orders")
        XCTAssertEqual(state.tabs.count, 2)
        XCTAssertEqual(state.activeTable, "orders")
        XCTAssertEqual(state.currentRows.count, 3)

        // Switching back to "users" must restore exact cached cursor handle with ZERO server calls!
        await state.openTableTabAsync("users")
        XCTAssertEqual(state.activeTable, "users")
        XCTAssertEqual(state.lastResultHandle, usersHandle1, "Tab switch must restore cached viewport with 0 server queries")
        XCTAssertEqual(state.currentRows.count, 6)

        // Closing active "users" tab restores cached "orders" tab cleanly
        let usersTabID = try XCTUnwrap(state.activeTabID)
        state.closeTab(usersTabID)
        XCTAssertEqual(state.tabs.count, 1)
        XCTAssertEqual(state.activeTable, "orders")
        XCTAssertEqual(state.currentRows.count, 3)

        // Async SQL execution
        state.openSqlTab(withSQL: "SELECT COUNT(*) AS cnt FROM users;")
        await state.runCurrentSQLAsync()
        XCTAssertFalse(state.isBusy)
        XCTAssertFalse(state.isErrorStatus, state.statusMessage)
        XCTAssertEqual(state.sqlRows.first?.first?.text, "6")

        state.closeActiveSession()
        XCTAssertFalse(state.isBusy)
    }

    @MainActor
    func testMultiProviderAiSettingsOAuthGuardsAndFFI() async throws {
        // 1. Sanctioned OAuth policy: OpenAI + Google Gemini allowed, Claude strictly API-key-only
        XCTAssertTrue(AiProviderChoice.openAI.supportsOAuth)
        XCTAssertTrue(AiProviderChoice.gemini.supportsOAuth)
        XCTAssertFalse(AiProviderChoice.anthropic.supportsOAuth)
        XCTAssertFalse(AiProviderChoice.ollama.supportsOAuth)

        // 2. Rust FFI rejects Claude OAuth on both completion and loopback OAuth start
        let blockedClaudeReq = CoreAiCompleteRequest(
            provider: "anthropic",
            authMode: "oauth_bearer",
            model: "claude-sonnet-4-6",
            baseURL: nil,
            credential: "tok",
            privacyPolicy: "always",
            userApprovedSession: true,
            dialect: "postgres",
            schema: nil,
            currentSQL: nil,
            question: "SELECT 1"
        )
        XCTAssertThrowsError(try QryBaseCore.aiComplete(blockedClaudeReq)) { err in
            let coreErr = err as? CoreError
            XCTAssertEqual(coreErr?.code, "permission_denied")
        }

        XCTAssertThrowsError(try QryBaseCore.aiOAuthStart(provider: "anthropic", clientID: "test_cid")) { err in
            let coreErr = err as? CoreError
            XCTAssertEqual(coreErr?.code, "permission_denied")
        }

        // 3. Official OpenAI & Google OAuth 2.0 PKCE loopback start & cancel
        let oaiStart = try QryBaseCore.aiOAuthStart(provider: "openai", clientID: "oaiapp_unit_test")
        XCTAssertNotEqual(oaiStart.flow_id, 0)
        XCTAssertTrue(oaiStart.authorize_url.hasPrefix("https://auth.openai.com/api/accounts/authorize?"))
        XCTAssertTrue(oaiStart.authorize_url.contains("chatgpt.tokens.use.direct"))
        QryBaseCore.aiOAuthCancel(flowID: oaiStart.flow_id)

        let gemStart = try QryBaseCore.aiOAuthStart(provider: "gemini", clientID: "12345.apps.googleusercontent.com")
        XCTAssertNotEqual(gemStart.flow_id, 0)
        XCTAssertTrue(gemStart.authorize_url.hasPrefix("https://accounts.google.com/o/oauth2/v2/auth?"))
        QryBaseCore.aiOAuthCancel(flowID: gemStart.flow_id)

        // 4. AppState enforces API-key-only on Claude, stores secrets cleanly, and surfaces actionable errors
        let state = QryBaseAppState(persistToDisk: false)
        XCTAssertFalse(state.isAiProviderConfigured(.anthropic))
        var badClaudeCfg = AiProviderSettings.defaults(for: .anthropic)
        badClaudeCfg.authMode = .oauth
        state.saveAiProviderConfig(provider: .anthropic, settings: badClaudeCfg, apiKey: "sk-ant-test-key", activate: true)
        XCTAssertEqual(state.aiSettings(for: .anthropic).authMode, .apiKey, "Claude must never allow OAuth mode")
        XCTAssertTrue(state.isAiProviderConfigured(.anthropic))
        XCTAssertEqual(state.loadAiApiKey(for: .anthropic), "sk-ant-test-key")

        // Cloudflare Workers AI requires BOTH Account ID and API token (and rejects missing Account ID cleanly)
        XCTAssertFalse(state.isAiProviderConfigured(.cloudflare))
        XCTAssertFalse(AiProviderChoice.cloudflare.supportsOAuth)
        let missingAcctCfReq = CoreAiCompleteRequest(
            provider: "cloudflare",
            authMode: "api_key",
            model: "@cf/qwen/qwen2.5-coder-32b-instruct",
            baseURL: nil,
            credential: "cf-tok",
            cloudflareAccountID: nil,
            privacyPolicy: "always",
            userApprovedSession: true,
            dialect: "postgres",
            schema: nil,
            currentSQL: nil,
            question: "SELECT 1"
        )
        XCTAssertThrowsError(try QryBaseCore.aiComplete(missingAcctCfReq)) { err in
            let coreErr = err as? CoreError
            XCTAssertEqual(coreErr?.code, "invalid_argument")
        }
        var cfCfg = AiProviderSettings.defaults(for: .cloudflare)
        cfCfg.cloudflareAccountID = "5768b5ec2604b920a7a522f44cbf0b56"
        state.saveAiProviderConfig(provider: .cloudflare, settings: cfCfg, apiKey: "cf-tok-test", activate: false)
        XCTAssertTrue(state.isAiProviderConfigured(.cloudflare))

        // Unconfigured OpenAI OAuth surfaces clean sign-in error without crashing or blocking
        var oaiOAuthCfg = AiProviderSettings.defaults(for: .openAI)
        oaiOAuthCfg.authMode = .oauth
        state.saveAiProviderConfig(provider: .openAI, settings: oaiOAuthCfg, apiKey: "", activate: true)
        XCTAssertFalse(state.isAiProviderConfigured(.openAI))
        state.aiPrompt = "list top 5 customers"
        await state.generateAssistantResponseAsync()
        XCTAssertFalse(state.aiIsLoading)
        XCTAssertTrue(state.aiErrorMessage.contains("Sign in with ChatGPT"), "Unexpected error: \(state.aiErrorMessage)")

        // Offline fallback still works seamlessly via generateAssistantResponseAsync
        let localConn = try XCTUnwrap(state.connections.last)
        await state.openConnectionAsync(localConn)
        state.aiProvider = .localOffline
        state.aiPrivacy = .schemaOnly
        state.aiPrompt = "count users by role"
        await state.generateAssistantResponseAsync()
        XCTAssertTrue(state.aiErrorMessage.isEmpty)
        XCTAssertTrue(state.aiResponseIsSQL)
        XCTAssertTrue(state.aiExtractedSQL.contains("FROM \"users\""))
        state.closeActiveSession()
    }

    func testOtaUpdateEd25519SignatureVerificationMatchesServerContract() throws {
        let privKey = Curve25519.Signing.PrivateKey()
        let pubRaw = privKey.publicKey.rawRepresentation
        let art = OtaUpdateArtifact(
            filename: "QryBase-0.2.0-macos-arm64.zip",
            download_url: "https://qrybase.dev/downloads/QryBase-0.2.0-macos-arm64.zip",
            sha256: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            size_bytes: 7_500_000,
            size_human: "7.2 MB",
            platform: "macos",
            arch: "arm64"
        )
        let payload = QryBaseUpdater.canonicalSigningPayload(version: "0.2.0", buildNumber: 3, artifact: art)
        let sigRaw = try privKey.signature(for: Data(payload.utf8))
        let sigB64Url = sigRaw.base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")

        let validResp = OtaUpdateCheckResponse(
            channel: "stable",
            current_version: "0.1.0",
            latest_version: "0.2.0",
            build_number: 3,
            commit: "abc1234",
            built_at: "2026-12-14T10:00:00Z",
            release_notes: "Signed OTA test",
            update_available: true,
            artifact: art,
            signature: OtaUpdateSignature(alg: "Ed25519", kid: "test-kid", sig_b64: sigB64Url)
        )
        XCTAssertTrue(try QryBaseUpdater.verifyEd25519Signature(response: validResp, publicKeyRaw: pubRaw))

        // Tampered download URL MUST fail signature verification
        let tamperedArt = OtaUpdateArtifact(
            filename: art.filename,
            download_url: "https://evil.example/QryBase.zip",
            sha256: art.sha256,
            size_bytes: art.size_bytes,
            size_human: art.size_human,
            platform: art.platform,
            arch: art.arch
        )
        let tamperedResp = OtaUpdateCheckResponse(
            channel: "stable",
            current_version: "0.1.0",
            latest_version: "0.2.0",
            build_number: 3,
            commit: "abc1234",
            built_at: "2026-12-14T10:00:00Z",
            release_notes: "Tampered",
            update_available: true,
            artifact: tamperedArt,
            signature: validResp.signature
        )
        XCTAssertFalse(try QryBaseUpdater.verifyEd25519Signature(response: tamperedResp, publicKeyRaw: pubRaw))
    }

    @MainActor
    func testConnectionBeforeAfterScriptsAndForceQuitWatchdog() async throws {
        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("qb-script-test-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }

        let beforeLog = tmpDir.appendingPathComponent("before.txt")
        let afterLog = tmpDir.appendingPathComponent("after.txt")

        // 1. Normal connect + disconnect runs Before then After with exact QRYBASE_* env vars
        let conn = SavedConnectionItem(
            name: "Tunnel Sandbox",
            engine: .sqlite,
            environment: .local,
            subtitle: ":memory:",
            host: "tunnel.internal",
            port: 15432,
            database: "main",
            sqlitePath: ":memory:",
            safeMode: "off",
            savePasswordInKeychain: false,
            preConnectScript: "echo \"$QRYBASE_PHASE|$QRYBASE_HOST|$QRYBASE_PORT\" > '\(beforeLog.path)'",
            postDisconnectScript: "echo \"$QRYBASE_PHASE|$QRYBASE_HOST|$QRYBASE_PORT\" > '\(afterLog.path)'",
            preConnectTimeoutSeconds: 15
        )
        let state = QryBaseAppState(persistToDisk: false)
        await state.openConnectionAsync(conn)
        XCTAssertNotEqual(state.sessionHandle, 0, state.statusMessage)
        let beforeText = try String(contentsOf: beforeLog, encoding: .utf8).trimmingCharacters(in: .whitespacesAndNewlines)
        XCTAssertEqual(beforeText, "pre_connect|tunnel.internal|15432")
        XCTAssertFalse(FileManager.default.fileExists(atPath: afterLog.path), "After script must NOT run until disconnect")

        state.closeActiveSession(waitForScripts: true)
        let afterText = try String(contentsOf: afterLog, encoding: .utf8).trimmingCharacters(in: .whitespacesAndNewlines)
        XCTAssertEqual(afterText, "post_disconnect|tunnel.internal|15432")

        // 2. Force Quit (SIGKILL) guarantee: arm watchdog watching a dummy child PID, SIGKILL it,
        //    and assert the detached watchdog fires the After script with post_disconnect_force_quit!
        let forceQuitLog = tmpDir.appendingPathComponent("force_quit.txt")
        let dummyProc = Process()
        dummyProc.executableURL = URL(fileURLWithPath: "/bin/sleep")
        dummyProc.arguments = ["60"]
        try dummyProc.run()
        let dummyPID = dummyProc.processIdentifier

        let ctx = ConnectionScriptContext(from: conn)
        let hook = ConnectionScriptRunner.armPostDisconnectScript(
            "echo \"$QRYBASE_PHASE|$QRYBASE_HOST\" > '\(forceQuitLog.path)'",
            context: ctx,
            watchedPID: dummyPID
        )
        XCTAssertNotNil(hook)

        // Simulate macOS Force Quit (SIGKILL) on the watched process
        _ = Darwin.kill(dummyPID, SIGKILL)
        dummyProc.waitUntilExit()

        var forceQuitText = ""
        for _ in 0..<20 {
            if let content = try? String(contentsOf: forceQuitLog, encoding: .utf8) {
                forceQuitText = content.trimmingCharacters(in: .whitespacesAndNewlines)
                if !forceQuitText.isEmpty { break }
            }
            try await Task.sleep(for: .milliseconds(200))
        }
        XCTAssertEqual(forceQuitText, "post_disconnect_force_quit|tunnel.internal")
    }

    @MainActor
    func testInlineSqlAiSelectionSplicingAndLiveEngineVerification() async throws {
        // Open an in-memory SQLite session seeded with sample tables (users, orders, etc.)
        let conn = SavedConnectionItem(
            id: "inline-ai-verify-test",
            name: "Inline AI Test DB",
            engine: .sqlite,
            environment: .local,
            subtitle: ":memory:",
            sqlitePath: ":memory:",
            savePasswordInKeychain: false
        )
        let state = QryBaseAppState(persistToDisk: false)
        await state.openConnectionAsync(conn)
        XCTAssertNotEqual(state.sessionHandle, 0)
        defer { state.closeActiveSession() }

        // Default unconfigured provider resolves to QryBase Free Daily Cloudflare AI
        XCTAssertEqual(state.aiProvider, .qryBaseFree)
        XCTAssertEqual(state.inlineAiEffectiveProvider, .qryBaseFree)
        XCTAssertFalse(state.hasPersonalAiProviderConfigured)

        // Selection context helpers: select ONLY the subquery inside a larger query
        let fullSQL = """
        SELECT u.email, t.total_cents
        FROM users u
        JOIN (SELECT customer_id, SUM(total_cents) AS total_cents FROM orders GROUP BY customer_id) t
          ON t.customer_id = u.id
        ORDER BY t.total_cents DESC;
        """
        let subRange = (fullSQL as NSString).range(of: "(SELECT customer_id, SUM(total_cents) AS total_cents FROM orders GROUP BY customer_id)")
        XCTAssertNotEqual(subRange.location, NSNotFound)

        let snippet = QryBaseAppState.selectedSQLSnippet(in: fullSQL, range: subRange)
        XCTAssertEqual(snippet, "(SELECT customer_id, SUM(total_cents) AS total_cents FROM orders GROUP BY customer_id)")
        let lines = QryBaseAppState.lineBounds(in: fullSQL, for: subRange)
        XCTAssertEqual(lines?.start, 3)
        XCTAssertEqual(lines?.end, 3)

        // Splice a refined subquery replacement and verify the WHOLE resulting query via live EXPLAIN QUERY PLAN
        let replacement = "(SELECT customer_id, SUM(total_cents) AS total_cents FROM orders WHERE status = 'paid' GROUP BY customer_id)"
        let spliced = QryBaseAppState.spliceSelection(fullSQL: fullSQL, range: subRange, replacement: replacement)
        XCTAssertTrue(spliced.contains("WHERE status = 'paid'"))
        XCTAssertTrue(spliced.contains("ORDER BY t.total_cents DESC;"))

        let goodCheck = QryBaseAppState.verifyCandidateQuery(
            fullSQL: spliced,
            dialect: "sqlite",
            driverFamily: .sqlite,
            sessionHandle: state.sessionHandle,
            engineLabel: "SQLite 3"
        )
        if case .verified(let eng, _, _) = goodCheck {
            XCTAssertEqual(eng, "SQLite 3")
        } else {
            XCTFail("Expected live EXPLAIN QUERY PLAN verification to succeed, got: \(goodCheck)")
        }

        // Invalid column must FAIL live engine verification with the real SQLite error message
        let badCheck = QryBaseAppState.verifyCandidateQuery(
            fullSQL: "SELECT nonexistent_column_xyz FROM orders;",
            dialect: "sqlite",
            driverFamily: .sqlite,
            sessionHandle: state.sessionHandle,
            engineLabel: "SQLite 3"
        )
        if case .failed(let msg) = badCheck {
            XCTAssertTrue(msg.lowercased().contains("nonexistent_column_xyz") || msg.lowercased().contains("no such column"), msg)
        } else {
            XCTFail("Expected invalid column query to fail EXPLAIN verification, got: \(badCheck)")
        }

        // Write queries must NEVER execute during verification — only static syntax check
        let writeCheck = QryBaseAppState.verifyCandidateQuery(
            fullSQL: "DELETE FROM orders WHERE id = 999999;",
            dialect: "sqlite",
            driverFamily: .sqlite,
            sessionHandle: state.sessionHandle,
            engineLabel: "SQLite 3"
        )
        if case .syntaxChecked(let detail) = writeCheck {
            XCTAssertTrue(detail.lowercased().contains("write"))
        } else {
            XCTFail("Expected write query to return syntaxChecked without executing, got: \(writeCheck)")
        }

        // Apply selection replacement through WorkspaceState
        state.sqlText = fullSQL
        state.inlineAiCandidateSQL = replacement
        state.inlineAiTargetRange = subRange
        state.inlineAiWasSelectionEdit = true
        state.applyInlineAiCandidate()
        XCTAssertEqual(state.sqlText, spliced)
        XCTAssertTrue(state.inlineAiCandidateSQL.isEmpty)

        // Explanation extraction below fenced block
        let expl = QryBaseAppState.extractExplanationAfterCodeBlock(
            from: "```sql\nSELECT 1;\n```\nFilters paid orders before aggregating per customer."
        )
        XCTAssertEqual(expl, "Filters paid orders before aggregating per customer.")
    }

    @MainActor
    func testKafkaHighlightingSafeModeAndUrlImport() throws {
        // 1. Multi-dialect syntax highlighting for Kafka commands
        let cmd = "PRODUCE orders PARTITION 0 KEY 'ord-1' VALUE '{\"ok\":true}'"
        let tokens = try QryBaseCore.highlightTokens(cmd, dialect: "kafka")
        XCTAssertTrue(tokens.contains(where: { $0.kind == "keyword" }))
        XCTAssertTrue(tokens.contains(where: { $0.kind == "function" }))
        XCTAssertTrue(tokens.contains(where: { $0.kind == "string_literal" }))
        XCTAssertTrue(tokens.contains(where: { $0.kind == "number_literal" }))

        // 2. Kafka Safe Mode gating across ReadOnly, Mutating, and Destructive commands
        let ro = try QryBaseCore.evaluateKafkaSafeMode(command: "CONSUME orders LIMIT 25", level: "guarded")
        XCTAssertEqual(ro.safety_class, "read_only")
        XCTAssertEqual(ro.action, "allow")

        let prod = try QryBaseCore.evaluateKafkaSafeMode(command: cmd, level: "alert")
        XCTAssertEqual(prod.safety_class, "mutating_with_where")
        XCTAssertEqual(prod.action, "confirm")

        let del = try QryBaseCore.evaluateKafkaSafeMode(command: "DELETE TOPIC orders", level: "guarded")
        XCTAssertEqual(del.safety_class, "destructive")
        XCTAssertEqual(del.action, "require_biometric")

        // 3. kafka:// and kafkas:// URL import
        let imported = try QryBaseCore.importConnectionURL("kafkas://alice:secret@broker.example.com:9092", name: "Prod Kafka")
        XCTAssertEqual(imported.engine, "kafka")
        XCTAssertEqual(imported.host, "broker.example.com")
        XCTAssertEqual(imported.port, 9092)
        XCTAssertEqual(imported.tls_mode, "verify_full")

        // 4. ConnectionEngine catalog metadata
        XCTAssertEqual(ConnectionEngine.kafka.driverFamily, .kafka)
        XCTAssertEqual(ConnectionEngine.kafka.badge, "Kf")
        XCTAssertEqual(ConnectionEngine.kafka.defaultPort, 9092)
        XCTAssertEqual(ConnectionEngine.kafka.dialect, "kafka")

        // 5. Redpanda, Lenses.io, and Kafka client.properties config importers via FFI + AppState
        let redpandaYaml = """
        kafka:
          brokers:
            - seed-1.cloud.redpanda.com:9092
          tls:
            enabled: true
          sasl:
            enabled: true
            username: rp-user
            password: secret
            mechanism: SCRAM-SHA-256
        """
        let state = QryBaseAppState(persistToDisk: false)
        let rpRes = try state.importKafkaConfig(redpandaYaml, format: "redpanda", defaultName: "Redpanda Prod")
        XCTAssertEqual(rpRes.count, 1)
        XCTAssertEqual(rpRes.sourceFormat, "redpanda")
        XCTAssertTrue(rpRes.hadPassword)
        XCTAssertEqual(state.connections.first?.engine, .kafka)
        XCTAssertEqual(state.connections.first?.saslMechanism, "SCRAM-SHA-256")
        XCTAssertEqual(state.connections.first?.tlsMode, "verify_full")

        let lensesJson = """
        {
          "name": "lenses-kafka",
          "templateName": "Kafka",
          "configuration": [
            {"key": "kafkaBootstrapServers", "value": "kafka.staging.internal:9094"},
            {"key": "protocol", "value": "SASL_SSL"},
            {"key": "saslMechanism", "value": "PLAIN"},
            {"key": "saslJaasConfig", "value": "org.apache.kafka.common.security.plain.PlainLoginModule required username=\\"lenses-bot\\" password=\\"pw\\";"}
          ]
        }
        """
        let lensesRes = try state.importKafkaConfig(lensesJson, format: "lenses")
        XCTAssertEqual(lensesRes.count, 1)
        XCTAssertEqual(lensesRes.sourceFormat, "lenses")
        XCTAssertEqual(state.connections.first?.host, "kafka.staging.internal")
        XCTAssertEqual(state.connections.first?.port, 9094)
        XCTAssertEqual(state.connections.first?.saslMechanism, "PLAIN")
        XCTAssertEqual(state.connections.first?.username, "lenses-bot")

        let props = """
        bootstrap.servers=pkc-01.confluent.cloud:9092
        security.protocol=SASL_SSL
        sasl.mechanism=SCRAM-SHA-512
        sasl.username=cf-key
        """
        let propsRes = try state.importKafkaConfig(props, format: "properties", defaultName: "Confluent")
        XCTAssertEqual(propsRes.count, 1)
        XCTAssertEqual(propsRes.sourceFormat, "properties")
        XCTAssertEqual(state.connections.first?.saslMechanism, "SCRAM-SHA-512")
    }

    func testOrgAndTeamSyncKeyDerivationDeviceKeysAndConnectionCoding() throws {
        let keys = try QryBaseCore.syncGenerateDeviceKeys()
        XCTAssertFalse(keys.dsk_pkcs8_b64.isEmpty)
        XCTAssertFalse(keys.dsk_public_b64url.isEmpty)
        XCTAssertFalse(keys.dek_public_b64url.isEmpty)
        XCTAssertNotNil(UUID(uuidString: keys.key_device_id))
        XCTAssertNotNil(UUID(uuidString: keys.install_id))

        let orgScope = "org:\(UUID().uuidString.lowercased())"
        let teamScope = "team:\(UUID().uuidString.lowercased())"
        let orgKey1 = try QryBaseCore.syncDeriveScopeKey(
            origin: "https://api.qrybase.dev",
            scope: orgScope,
            passphrase: "pixelhaven-vault-pass"
        )
        let orgKey2 = try QryBaseCore.syncDeriveScopeKey(
            origin: "https://api.qrybase.dev",
            scope: orgScope,
            passphrase: "pixelhaven-vault-pass"
        )
        let teamKey = try QryBaseCore.syncDeriveScopeKey(
            origin: "https://api.qrybase.dev",
            scope: teamScope,
            passphrase: "pixelhaven-vault-pass"
        )
        XCTAssertEqual(orgKey1, orgKey2)
        XCTAssertNotEqual(orgKey1, teamKey)

        let conn = SavedConnectionItem(
            name: "Shared Org Analytics",
            engine: .postgres,
            environment: .production,
            subtitle: "pg.internal:5432 : analytics",
            syncScope: orgScope,
            syncScopeLabel: "Org: PixelHaven",
            syncVersion: 3,
            syncSecretVersion: 2
        )
        let encoded = try JSONEncoder().encode(conn)
        let decoded = try JSONDecoder().decode(SavedConnectionItem.self, from: encoded)
        XCTAssertEqual(decoded.syncScope, orgScope)
        XCTAssertEqual(decoded.syncScopeLabel, "Org: PixelHaven")
        XCTAssertEqual(decoded.syncVersion, 3)
        XCTAssertEqual(decoded.syncSecretVersion, 2)
    }

    @MainActor
    func testSelfContainedSecretVaultRoundTripAndDuplicateConnection() throws {
        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("qrybase-swift-vault-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }

        XCTAssertNil(QryBaseSecretVault.load(namespace: "connections", account: "c1", vaultDir: tmpDir.path))
        XCTAssertTrue(QryBaseSecretVault.save("pg-secret-99!", namespace: "connections", account: "c1", vaultDir: tmpDir.path))
        XCTAssertEqual(
            QryBaseSecretVault.load(namespace: "connections", account: "c1", vaultDir: tmpDir.path),
            "pg-secret-99!"
        )
        XCTAssertEqual(
            QryBaseSecretVault.listAccounts(namespace: "connections", vaultDir: tmpDir.path),
            ["c1"]
        )
        // Verify zero plaintext leakage on disk
        let vaultFile = tmpDir.appendingPathComponent("secrets.qbvault")
        let raw = try String(contentsOf: vaultFile, encoding: .utf8)
        XCTAssertFalse(raw.contains("pg-secret-99!"))

        QryBaseSecretVault.delete(namespace: "connections", account: "c1", vaultDir: tmpDir.path)
        XCTAssertNil(QryBaseSecretVault.load(namespace: "connections", account: "c1", vaultDir: tmpDir.path))

        let state = QryBaseAppState(persistToDisk: false)
        let original = SavedConnectionItem(
            name: "Analytics Primary",
            engine: .postgres,
            environment: .staging,
            subtitle: "pg.internal:5432 : analytics",
            host: "pg.internal",
            port: 5432,
            username: "analyst",
            database: "analytics"
        )
        state.addConnection(original)
        let copy = state.duplicateConnection(original)
        XCTAssertNotEqual(copy.id, original.id)
        XCTAssertEqual(copy.name, "Analytics Primary (Copy)")
        XCTAssertEqual(copy.host, "pg.internal")
        XCTAssertEqual(copy.database, "analytics")
        XCTAssertTrue(state.connections.contains(where: { $0.id == copy.id }))
    }
}
