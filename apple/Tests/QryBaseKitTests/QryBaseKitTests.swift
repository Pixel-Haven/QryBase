import QryBaseKit
import XCTest

final class QryBaseKitTests: XCTestCase {
    func testSwiftCallsLiveRustCoreFFI() throws {
        XCTAssertFalse(QryBaseCore.coreVersion().isEmpty)

        // SQL Beautify & Safe Mode via Rust libqb_ffi
        let formatted = QryBaseCore.beautifySQL("select id, email from users where status = 'active';", dialect: "postgres")
        XCTAssertTrue(formatted.contains("SELECT id, email"))
        XCTAssertTrue(formatted.contains("\nFROM users"))

        let safe = try QryBaseCore.evaluateSafeMode(sql: "DELETE FROM users;", level: "guarded", dialect: "postgres")
        XCTAssertEqual(safe.safety_class, "destructive")
        XCTAssertEqual(safe.action, "require_biometric")

        // Live SQLite session, staged edit, SQL preview, atomic commit, viewport fetch, CSV export
        let h = try QryBaseCore.openSQLite(path: ":memory:")
        defer { QryBaseCore.closeSession(h) }

        _ = try QryBaseCore.executeQuery(handle: h, sql: "CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT, role TEXT);")
        _ = try QryBaseCore.executeQuery(handle: h, sql: "INSERT INTO users VALUES (1, 'maya@pixelhaven.dev', 'member');")

        let schema = try QryBaseCore.introspectSchema(handle: h)
        XCTAssertEqual(schema.tables.first?.name, "users")
        XCTAssertEqual(schema.tables.first?.columns.first?.is_primary_key, true)

        let pending = try QryBaseCore.stageEdit(
            handle: h,
            pkCol: "id",
            pkVal: "1",
            col: "role",
            oldVal: "member",
            newVal: "owner"
        )
        XCTAssertEqual(pending, 1)

        let plan = try QryBaseCore.previewStagedSQL(handle: h, schema: "", table: "users", safeMode: "alert")
        XCTAssertEqual(plan.statements.count, 1)
        XCTAssertTrue(plan.statements[0].contains("UPDATE"))

        let affected = try QryBaseCore.commitStaged(handle: h, schema: "", table: "users")
        XCTAssertEqual(affected, 1)

        let res = try QryBaseCore.executeQuery(handle: h, sql: "SELECT id, email, role FROM users;")
        defer { QryBaseCore.freeCursor(res.result_handle) }
        let page = try QryBaseCore.fetchViewport(resultHandle: res.result_handle, rowStart: 0, rowCount: 10)
        XCTAssertEqual(page.rows.first?[2].text, "owner")

        let csv = QryBaseCore.exportResult(resultHandle: res.result_handle, format: "csv", table: "users", dialect: "sqlite")
        XCTAssertTrue(csv.contains("1,maya@pixelhaven.dev,owner"))
    }
}
