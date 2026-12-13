import AppKit
import LocalAuthentication
import QryBaseKit
import SwiftUI

private func isDeviceAuthAvailable() -> Bool {
    LAContext().canEvaluatePolicy(.deviceOwnerAuthentication, error: nil)
}

@discardableResult
private func requestBiometricOrDeviceAuth(reason: String, completion: @escaping @MainActor (Bool, String?) -> Void) -> LAContext? {
    let ctx = LAContext()
    var authError: NSError?
    if ctx.canEvaluatePolicy(.deviceOwnerAuthentication, error: &authError) {
        ctx.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason) { success, err in
            Task { @MainActor in
                completion(success, err?.localizedDescription)
            }
        }
        return ctx
    } else {
        Task { @MainActor in
            completion(false, authError?.localizedDescription ?? "Biometric/device authentication unavailable; type CONFIRM below.")
        }
        return nil
    }
}

struct SelfHostServerSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var customOrigin: String = ""
    @State private var emailDraft: String = ""
    @State private var validationError: String = ""

    private var t: QryBaseTheme { state.theme }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("QryBase Account & Cloud Server")
                .font(.headline)
                .foregroundStyle(t.text)

            Text("Defaults to PixelHaven Managed Cloud (https://api.qrybase.dev). Switch at runtime to any self-hosted qrybase-cloud HTTPS/loopback origin with zero binary rebuilds.")
                .font(.system(size: 12))
                .foregroundStyle(t.muted)

            HStack {
                Button("Use QryBase Cloud (api.qrybase.dev)") {
                    state.cloudOrigin = "https://api.qrybase.dev"
                    state.isSelfHosted = false
                    state.setStatus("Switched to QryBase Cloud (api.qrybase.dev)")
                    state.showSelfHostModal = false
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))

                Spacer()

                Button("Open Web Portal") {
                    let portalURLString = state.isSelfHosted
                        ? "\(state.cloudOrigin)/portal.html"
                        : "https://account.qrybase.dev"
                    if let url = URL(string: portalURLString) {
                        NSWorkspace.shared.open(url)
                    }
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
            }

            TextField("Self-hosted origin (e.g. https://qrybase.acme.internal)", text: $customOrigin)
                .textFieldStyle(.roundedBorder)

            TextField("Account Email (optional local identity label)", text: $emailDraft)
                .textFieldStyle(.roundedBorder)

            if !validationError.isEmpty {
                Text(validationError)
                    .font(.system(size: 11.5))
                    .foregroundStyle(Color(hex: 0xE5484D))
            }

            HStack {
                Spacer()
                Button("Cancel") { state.showSelfHostModal = false }
                Button("Save & Apply") {
                    let trimmed = customOrigin.trimmingCharacters(in: .whitespacesAndNewlines)
                    let email = emailDraft.trimmingCharacters(in: .whitespacesAndNewlines)
                    var normalizedOrigin: String? = nil
                    if !trimmed.isEmpty {
                        guard let normalized = QryBaseAppState.validateServerOrigin(trimmed) else {
                            validationError = "Origin must be https://host[:port] (or http://localhost / http://127.0.0.1 for dev) with no path."
                            return
                        }
                        normalizedOrigin = normalized
                    }
                    validationError = ""
                    state.accountEmail = email.isEmpty ? nil : email
                    if let normalized = normalizedOrigin {
                        state.cloudOrigin = normalized
                        state.isSelfHosted = (normalized != "https://api.qrybase.dev")
                        state.setStatus(state.isSelfHosted
                            ? "Connected to self-hosted \(normalized)"
                            : "Switched to QryBase Cloud (api.qrybase.dev)")
                    }
                    state.showSelfHostModal = false
                }
                .buttonStyle(.borderedProminent)
                .tint(QryBasePalette.brandEmerald)
            }
        }
        .padding(20)
        .frame(width: 460)
        .background(t.panel)
        .onAppear {
            customOrigin = state.isSelfHosted ? state.cloudOrigin : ""
            emailDraft = state.accountEmail ?? ""
        }
    }
}

struct ImportConnectionsSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var urlInput: String = ""
    @State private var customName: String = ""
    @State private var plistXML: String = ""
    @State private var feedback: String = ""
    @State private var isError: Bool = false

    private var t: QryBaseTheme { state.theme }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Import Connections (TablePlus / Database URL)")
                .font(.headline)
                .foregroundStyle(t.text)

            Text("Passwords and SSH private keys are never written into plaintext JSON.")
                .font(.system(size: 11.5))
                .foregroundStyle(t.muted)

            // 1. Direct URL import
            VStack(alignment: .leading, spacing: 6) {
                Text("Import by Connection URL (postgres://, sqlite://, redis://)")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(t.text)
                HStack(spacing: 8) {
                    TextField("postgres://user@127.0.0.1:5432/billing", text: $urlInput)
                        .textFieldStyle(.roundedBorder)
                    TextField("Name (optional)", text: $customName)
                        .textFieldStyle(.roundedBorder)
                        .frame(width: 140)
                    Button("Add URL") {
                        do {
                            try state.importURLString(urlInput, name: customName)
                            feedback = "Imported URL cleanly."
                            isError = false
                            urlInput = ""
                            customName = ""
                        } catch {
                            feedback = error.localizedDescription
                            isError = true
                        }
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                }
            }

            Divider()

            // 2. TablePlus Connections.plist import
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text("Import TablePlus Connections.plist")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(t.text)
                    Spacer()
                    Button("Choose Connections.plist…") {
                        let panel = NSOpenPanel()
                        panel.title = "Select TablePlus Connections.plist"
                        panel.canChooseFiles = true
                        panel.canChooseDirectories = false
                        if panel.runModal() == .OK, let url = panel.url {
                            if let xml = try? String(contentsOf: url, encoding: .utf8) {
                                plistXML = xml
                            } else {
                                feedback = "Unable to read XML plist file."
                                isError = true
                            }
                        }
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                }
                TextEditor(text: $plistXML)
                    .font(.system(size: 11, design: .monospaced))
                    .frame(height: 120)
                    .scrollContentBackground(.hidden)
                    .background(t.canvas)
                    .overlay(RoundedRectangle(cornerRadius: 6).stroke(t.border, lineWidth: 1))
                    .cornerRadius(6)
            }

            if !feedback.isEmpty {
                Text(feedback)
                    .font(.system(size: 11.5))
                    .foregroundStyle(isError ? Color(hex: 0xE5484D) : QryBasePalette.brandEmerald)
            }

            HStack {
                Spacer()
                Button("Close") { state.showImportModal = false }
                Button("Import Plist XML") {
                    do {
                        let count = try state.importTablePlusXML(plistXML)
                        feedback = "Imported \(count) connection(s)."
                        isError = false
                        if count > 0 { state.showImportModal = false }
                    } catch {
                        feedback = error.localizedDescription
                        isError = true
                    }
                }
                .buttonStyle(.borderedProminent)
                .tint(QryBasePalette.brandEmerald)
                .disabled(plistXML.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .padding(20)
        .frame(width: 560)
        .background(t.panel)
    }
}

struct CommitPreviewSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var typedConfirm: String = ""
    @State private var authFeedback: String = ""
    @State private var authContext: LAContext? = nil
    @State private var authAttemptID: UUID? = nil
    @State private var isAuthenticating: Bool = false

    private var t: QryBaseTheme { state.theme }

    private var requiresBiometric: Bool {
        state.previewPlan?.strictest_safe_mode.action == "require_biometric"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("SQL Preview & Safe Mode Gate")
                .font(.headline)
                .foregroundStyle(t.text)

            if let plan = state.previewPlan {
                HStack(spacing: 8) {
                    Image(systemName: "shield.lefthalf.filled")
                        .foregroundStyle(plan.strictest_safe_mode.action == "allow" ? t.emerald : Color(hex: 0xD97706))
                    Text("Safe Mode: \(plan.strictest_safe_mode.action.uppercased()) — \(plan.strictest_safe_mode.reason)")
                        .font(.system(size: 11.5))
                        .foregroundStyle(t.muted)
                }

                ScrollView {
                    Text(plan.statements.joined(separator: "\n"))
                        .font(.system(size: 12, design: .monospaced))
                        .foregroundStyle(t.text)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(10)
                }
                .frame(height: 180)
                .background(t.canvas)
                .overlay(RoundedRectangle(cornerRadius: 6).stroke(t.border, lineWidth: 1))
                .cornerRadius(6)
            }

            if requiresBiometric && !isDeviceAuthAvailable() {
                TextField("Device authentication unavailable — type CONFIRM to authorize", text: $typedConfirm)
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 12, design: .monospaced))
            }

            if !authFeedback.isEmpty {
                Text(authFeedback)
                    .font(.system(size: 11.5))
                    .foregroundStyle(Color(hex: 0xE5484D))
            } else if state.isErrorStatus && !state.statusMessage.isEmpty {
                Text(state.statusMessage)
                    .font(.system(size: 11.5))
                    .foregroundStyle(Color(hex: 0xE5484D))
            }

            HStack {
                Button("Discard All") {
                    authContext?.invalidate()
                    authContext = nil
                    authAttemptID = nil
                    isAuthenticating = false
                    state.discardStagedChanges()
                    state.showCommitPreviewModal = false
                }
                Spacer()
                Button("Cancel") {
                    authContext?.invalidate()
                    authContext = nil
                    authAttemptID = nil
                    isAuthenticating = false
                    state.showCommitPreviewModal = false
                }
                if requiresBiometric {
                    let canAuth = isDeviceAuthAvailable()
                    Button(canAuth ? "Authenticate & Commit" : "Commit (Confirmed)") {
                        if canAuth {
                            guard !isAuthenticating else { return }
                            let targetSession = state.sessionHandle
                            let targetTable = state.activeTable
                            let targetSchema = state.activeTableSchema
                            let attemptID = UUID()
                            authContext?.invalidate()
                            authAttemptID = attemptID
                            isAuthenticating = true
                            authContext = requestBiometricOrDeviceAuth(reason: "Authorize QryBase Guarded Safe Mode commit") { ok, errMsg in
                                guard authAttemptID == attemptID else { return }
                                isAuthenticating = false
                                authContext = nil
                                authAttemptID = nil
                                guard state.showCommitPreviewModal,
                                      state.sessionHandle == targetSession,
                                      state.activeTable == targetTable,
                                      state.activeTableSchema == targetSchema else { return }
                                if ok {
                                    authFeedback = ""
                                    state.confirmCommitStaged(biometricVerified: true)
                                } else {
                                    authFeedback = errMsg ?? "Authentication cancelled."
                                }
                            }
                        } else if typedConfirm.trimmingCharacters(in: .whitespaces) == "CONFIRM" {
                            authFeedback = ""
                            state.confirmCommitStaged(biometricVerified: true)
                        } else {
                            authFeedback = "Type CONFIRM above to authorize this guarded commit."
                        }
                    }
                    .disabled(isAuthenticating)
                    .buttonStyle(.borderedProminent)
                    .tint(Color(hex: 0xE5484D))
                } else {
                    Button("Commit Transaction") { state.confirmCommitStaged(biometricVerified: false) }
                        .buttonStyle(.borderedProminent)
                        .tint(state.activeConnection?.environment.accent ?? t.emerald)
                }
            }
        }
        .padding(20)
        .frame(width: 540)
        .background(t.panel)
        .onDisappear {
            authContext?.invalidate()
            authContext = nil
            authAttemptID = nil
            isAuthenticating = false
        }
    }
}

struct RawSQLSafeModeSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var typedConfirm: String = ""
    @State private var authFeedback: String = ""
    @State private var authContext: LAContext? = nil
    @State private var authAttemptID: UUID? = nil
    @State private var isAuthenticating: Bool = false

    private var t: QryBaseTheme { state.theme }

    private var requiresBiometric: Bool {
        state.pendingRawSafeMode?.action == "require_biometric"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 8) {
                Image(systemName: "exclamationmark.shield.fill")
                    .font(.system(size: 18))
                    .foregroundStyle(Color(hex: 0xE5484D))
                Text("Safe Mode Blocked Raw SQL Mutation")
                    .font(.headline)
                    .foregroundStyle(t.text)
            }

            if let assess = state.pendingRawSafeMode {
                Text("\(assess.action.uppercased()) · \(assess.safety_class.uppercased()) — \(assess.reason)")
                    .font(.system(size: 12))
                    .foregroundStyle(Color(hex: 0xD97706))
            }

            ScrollView {
                Text(state.pendingRawSQL)
                    .font(.system(size: 12, design: .monospaced))
                    .foregroundStyle(t.text)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(10)
            }
            .frame(height: 150)
            .background(t.canvas)
            .overlay(RoundedRectangle(cornerRadius: 6).stroke(t.border, lineWidth: 1))
            .cornerRadius(6)

            if requiresBiometric && !isDeviceAuthAvailable() {
                TextField("Device authentication unavailable — type CONFIRM to authorize", text: $typedConfirm)
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 12, design: .monospaced))
            }

            if !authFeedback.isEmpty {
                Text(authFeedback)
                    .font(.system(size: 11.5))
                    .foregroundStyle(Color(hex: 0xE5484D))
            }

            HStack {
                Spacer()
                Button("Cancel") {
                    authContext?.invalidate()
                    authContext = nil
                    authAttemptID = nil
                    isAuthenticating = false
                    state.showRawSQLSafeModeModal = false
                    state.pendingRawSQL = ""
                    state.pendingRawSafeMode = nil
                }
                if requiresBiometric {
                    let canAuth = isDeviceAuthAvailable()
                    Button(canAuth ? "Authenticate & Execute" : "Execute (Confirmed)") {
                        if canAuth {
                            guard !isAuthenticating else { return }
                            let targetSession = state.sessionHandle
                            let targetSQL = state.pendingRawSQL
                            let attemptID = UUID()
                            authContext?.invalidate()
                            authAttemptID = attemptID
                            isAuthenticating = true
                            authContext = requestBiometricOrDeviceAuth(reason: "Authorize QryBase Guarded Safe Mode SQL execution") { ok, errMsg in
                                guard authAttemptID == attemptID else { return }
                                isAuthenticating = false
                                authContext = nil
                                authAttemptID = nil
                                guard state.showRawSQLSafeModeModal,
                                      state.sessionHandle == targetSession,
                                      state.pendingRawSQL == targetSQL,
                                      !targetSQL.isEmpty else { return }
                                if ok {
                                    authFeedback = ""
                                    state.confirmPendingRawSQL(biometricVerified: true)
                                } else {
                                    authFeedback = errMsg ?? "Authentication cancelled."
                                }
                            }
                        } else if typedConfirm.trimmingCharacters(in: .whitespaces) == "CONFIRM" {
                            authFeedback = ""
                            state.confirmPendingRawSQL(biometricVerified: true)
                        } else {
                            authFeedback = "Type CONFIRM above to authorize this guarded SQL execution."
                        }
                    }
                    .disabled(isAuthenticating)
                    .buttonStyle(.borderedProminent)
                    .tint(Color(hex: 0xE5484D))
                } else {
                    Button("Approve & Execute") {
                        state.confirmPendingRawSQL(biometricVerified: false)
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(Color(hex: 0xE5484D))
                }
            }
        }
        .padding(20)
        .frame(width: 520)
        .background(t.panel)
        .onDisappear {
            authContext?.invalidate()
            authContext = nil
            authAttemptID = nil
            isAuthenticating = false
        }
    }
}

struct DeepLinkApprovalSheet: View {
    @ObservedObject var state: QryBaseAppState

    private var t: QryBaseTheme { state.theme }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 8) {
                Image(systemName: "link.badge.plus")
                    .font(.system(size: 18))
                    .foregroundStyle(t.emerald)
                Text("Approve External QryBase Link")
                    .font(.headline)
                    .foregroundStyle(t.text)
            }

            switch state.pendingDeepLink {
            case .share(let token, let origin):
                Text("An external link wants to open shared snapshot \(token.prefix(12))…")
                    .font(.system(size: 12))
                    .foregroundStyle(t.text)
                if let origin {
                    Text("This link also requests switching your QryBase Cloud server origin to:\n\(origin)")
                        .font(.system(size: 11.5, design: .monospaced))
                        .foregroundStyle(Color(hex: 0xD97706))
                }
            case .connect(_, let preview):
                Text("An external link wants to add a database connection:")
                    .font(.system(size: 12))
                    .foregroundStyle(t.text)
                Text("\(preview.name) · \(preview.engine.displayName) · \(preview.subtitle)")
                    .font(.system(size: 11.5, design: .monospaced))
                    .foregroundStyle(t.muted)
            case nil:
                EmptyView()
            }

            HStack {
                Spacer()
                Button("Decline") { state.dismissPendingDeepLink() }
                Button("Approve") { state.approvePendingDeepLink() }
                    .buttonStyle(.borderedProminent)
                    .tint(t.emerald)
            }
        }
        .padding(20)
        .frame(width: 460)
        .background(t.panel)
    }
}

struct InsertRowSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var fieldDrafts: [String: String] = [:]
    @State private var nullColumns: Set<String> = []
    @State private var validationError: String = ""

    private var t: QryBaseTheme { state.theme }

    private var columns: [CoreColumnInfo] {
        state.tableInfo(named: state.activeTable)?.columns ?? []
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Stage New Row (+ Row) — \(state.activeTable ?? "")")
                .font(.headline)
                .foregroundStyle(t.text)

            Text("Row stages locally in emerald until explicit ⌘S commit. Toggle NULL for explicit SQL NULL or leave blank to use column DEFAULT.")
                .font(.system(size: 11.5))
                .foregroundStyle(t.muted)

            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(columns) { col in
                        let isGenerated = col.extra?.uppercased().contains("GENERATED") == true
                        HStack(spacing: 8) {
                            HStack(spacing: 4) {
                                if col.is_primary_key {
                                    Image(systemName: "key.fill")
                                        .font(.system(size: 9))
                                        .foregroundStyle(Color(hex: 0xF59E0B))
                                }
                                Text(col.name)
                                    .font(.system(size: 12, design: .monospaced))
                                    .foregroundStyle(isGenerated ? t.muted : t.text)
                            }
                            .frame(width: 130, alignment: .leading)

                            TextField(
                                isGenerated
                                    ? "GENERATED (computed by database)"
                                    : (nullColumns.contains(col.name) ? "NULL" : "\(col.data_type)\(col.nullable ? " (nullable)" : " NOT NULL")"),
                                text: Binding(
                                    get: { fieldDrafts[col.name] ?? "" },
                                    set: {
                                        fieldDrafts[col.name] = $0
                                        if !$0.isEmpty { nullColumns.remove(col.name) }
                                    }
                                )
                            )
                            .textFieldStyle(.roundedBorder)
                            .font(.system(size: 12, design: .monospaced))
                            .disabled(isGenerated || nullColumns.contains(col.name))

                            if col.nullable && !isGenerated {
                                Toggle("NULL", isOn: Binding(
                                    get: { nullColumns.contains(col.name) },
                                    set: { isNull in
                                        if isNull {
                                            nullColumns.insert(col.name)
                                            fieldDrafts[col.name] = ""
                                        } else {
                                            nullColumns.remove(col.name)
                                        }
                                    }
                                ))
                                .toggleStyle(.checkbox)
                                .font(.system(size: 10.5, design: .monospaced))
                                .foregroundStyle(t.muted)
                            }
                        }
                    }
                }
            }
            .frame(maxHeight: 260)

            if !validationError.isEmpty {
                Text(validationError)
                    .font(.system(size: 11.5))
                    .foregroundStyle(Color(hex: 0xE5484D))
            }

            HStack {
                Spacer()
                Button("Cancel") { state.showInsertRowModal = false }
                Button("Stage Row") {
                    var values: [String: String?] = [:]
                    for col in columns {
                        if col.extra?.uppercased().contains("GENERATED") == true {
                            continue
                        }
                        if nullColumns.contains(col.name) {
                            values.updateValue(nil, forKey: col.name)
                            continue
                        }
                        let raw = fieldDrafts[col.name] ?? ""
                        if !raw.isEmpty {
                            values.updateValue(raw, forKey: col.name)
                        }
                    }
                    guard !values.isEmpty else {
                        validationError = "Enter at least one column value or mark a column NULL to stage a row."
                        return
                    }
                    validationError = ""
                    state.stageNewRow(values: values)
                    state.showInsertRowModal = false
                }
                .buttonStyle(.borderedProminent)
                .tint(QryBasePalette.brandEmerald)
            }
        }
        .padding(20)
        .frame(width: 520)
        .background(t.panel)
    }
}

struct OpenDatabaseSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var query: String = ""

    private var t: QryBaseTheme { state.theme }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Open database (⌘K)")
                .font(.headline)
                .foregroundStyle(t.text)
            TextField("Search for database...", text: $query)
                .textFieldStyle(.roundedBorder)
            List(state.databases.filter { query.isEmpty || $0.localizedCaseInsensitiveContains(query) }, id: \.self) { db in
                HStack {
                    Image(systemName: "cylinder.fill")
                        .foregroundStyle(state.activeConnection?.environment.accent ?? QryBasePalette.brandEmerald)
                    Text(db)
                    Spacer()
                    if db == state.activeDatabase {
                        Text("ACTIVE")
                            .font(.system(size: 10, weight: .semibold, design: .monospaced))
                            .foregroundStyle(QryBasePalette.brandEmerald)
                    }
                }
                .listRowBackground(t.panel)
                .contentShape(Rectangle())
                .onTapGesture {
                    state.switchDatabase(db)
                    state.showOpenDatabaseModal = false
                }
            }
            .scrollContentBackground(.hidden)
            .background(t.canvas)
            .frame(height: 180)
            HStack {
                Button("Cancel") { state.showOpenDatabaseModal = false }
                Spacer()
            }
        }
        .padding(18)
        .frame(width: 380)
        .background(t.panel)
    }
}

struct OpenAnythingSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var query: String = ""

    private var t: QryBaseTheme { state.theme }

    var body: some View {
        let tables = (state.schema?.tables ?? []).filter {
            query.isEmpty || $0.name.localizedCaseInsensitiveContains(query)
        }
        let views = (state.schema?.views ?? []).filter {
            query.isEmpty || $0.name.localizedCaseInsensitiveContains(query)
        }
        VStack(alignment: .leading, spacing: 12) {
            Text("Open Anything (⌘P)")
                .font(.headline)
                .foregroundStyle(t.text)
            TextField("Jump to table, view, or SQL editor...", text: $query)
                .textFieldStyle(.roundedBorder)
            List {
                ForEach(tables) { tbl in
                    HStack {
                        Image(systemName: "tablecells")
                        Text(tbl.name).font(.system(size: 12, design: .monospaced))
                        Spacer()
                        Text("\(tbl.columns.count) cols").font(.system(size: 11)).foregroundStyle(t.muted)
                    }
                    .listRowBackground(t.panel)
                    .contentShape(Rectangle())
                    .onTapGesture {
                        state.openTableTab(tbl.name, schema: tbl.schema)
                        state.showOpenAnythingModal = false
                    }
                }
                ForEach(views) { v in
                    HStack {
                        Image(systemName: "eye")
                        Text(v.name).font(.system(size: 12, design: .monospaced))
                        Spacer()
                        Text("VIEW").font(.system(size: 10)).foregroundStyle(t.muted)
                    }
                    .listRowBackground(t.panel)
                    .contentShape(Rectangle())
                    .onTapGesture {
                        state.openTableTab(v.name, schema: v.schema)
                        state.showOpenAnythingModal = false
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(t.canvas)
            .frame(height: 220)
            HStack {
                Button("New SQL Tab") {
                    state.openSqlTab()
                    state.showOpenAnythingModal = false
                }
                Spacer()
                Button("Close") { state.showOpenAnythingModal = false }
            }
        }
        .padding(18)
        .frame(width: 440)
        .background(t.panel)
    }
}

private enum ConnectionSettingsSection: String, CaseIterable, Identifiable {
    case general = "General"
    case sshProxies = "SSH & Proxies"
    case sslTls = "SSL/TLS"
    case appearance = "Appearance"
    case safeMode = "Safe Mode"
    case aiMcp = "AI & MCP"
    case startup = "Startup"
    case advanced = "Advanced"

    var id: String { rawValue }

    var icon: String {
        switch self {
        case .general: return "gearshape"
        case .sshProxies: return "globe"
        case .sslTls: return "lock.shield"
        case .appearance: return "paintpalette"
        case .safeMode: return "shield"
        case .aiMcp: return "sparkles"
        case .startup: return "terminal"
        case .advanced: return "slider.horizontal.3"
        }
    }
}

private enum ConnectionAddressMode: String, CaseIterable {
    case hostAndPort = "Host and Port"
    case connectionURL = "Connection URL"
}

struct CreateConnectionSheet: View {
    @ObservedObject var state: QryBaseAppState

    @State private var selectedSection: ConnectionSettingsSection = .general
    @State private var connectionID: String = UUID().uuidString
    @State private var engine: ConnectionEngine = .postgres
    @State private var name: String = "Local PostgreSQL"
    @State private var env: ConnectionEnvironment = .local

    // Connection
    @State private var addressMode: ConnectionAddressMode = .hostAndPort
    @State private var connectionURLInput: String = ""
    @State private var host: String = "127.0.0.1"
    @State private var port: String = "5432"
    @State private var database: String = "postgres"
    @State private var sqliteInMemory: Bool = false
    @State private var sqlitePath: String = ":memory:"

    // Authentication
    @State private var promptPasswordOnConnect: Bool = false
    @State private var user: String = "postgres"
    @State private var savePasswordInKeychain: Bool = true
    @State private var password: String = ""
    @State private var showPassword: Bool = false

    // SSL/TLS
    @State private var tlsMode: String = "prefer"
    @State private var tlsCaPath: String = ""

    // SSH & Proxies
    @State private var sshEnabled: Bool = false
    @State private var sshHost: String = ""
    @State private var sshPort: String = "22"
    @State private var sshUser: String = ""
    @State private var sshKeyPath: String = ""

    // Safe Mode, AI & MCP, Startup, Advanced
    @State private var safeMode: String = "off"
    @State private var userCustomizedSafeMode: Bool = false
    @State private var readOnly: Bool = false
    @State private var allowAiSchema: Bool = true
    @State private var allowMcpReadOnly: Bool = true
    @State private var startupSql: String = ""
    @State private var connectTimeoutSeconds: Int = 10

    // Test status
    @State private var isTesting: Bool = false
    @State private var testFeedback: String = ""
    @State private var testFailed: Bool = false
    @State private var testTask: Task<Void, Never>? = nil
    @State private var didLoadInitialState: Bool = false

    private var t: QryBaseTheme { state.theme }
    private var isEditing: Bool { state.editingConnection != nil }

    private var headerTitle: String {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? "New Connection" : trimmed
    }

    private var tlsModeDisplay: String {
        switch tlsMode {
        case "prefer": return "Prefer"
        case "require": return "Require"
        case "verify_ca": return "Verify CA"
        case "verify_full": return "Verify Full"
        case "disable": return "Disable"
        default: return tlsMode
        }
    }

    private var safeModeDisplay: String {
        switch safeMode {
        case "off": return "Off"
        case "alert": return "Alert"
        case "guarded": return "Guarded"
        default: return safeMode.capitalized
        }
    }

    private var environmentDisplay: String {
        switch env {
        case .production: return "Production"
        case .staging: return "Staging"
        case .local: return "Local"
        }
    }

    private func loadInitialStateIfNeeded() {
        guard !didLoadInitialState else { return }
        didLoadInitialState = true
        guard let existing = state.editingConnection else { return }
        connectionID = existing.id
        engine = existing.engine
        name = existing.name
        env = existing.environment
        host = existing.host
        port = String(existing.port == 0 ? existing.engine.defaultPort : existing.port)
        database = existing.database
        let path = existing.sqlitePath ?? ":memory:"
        sqlitePath = path
        sqliteInMemory = (path == ":memory:")
        user = existing.username
        savePasswordInKeychain = existing.savePasswordInKeychain
        promptPasswordOnConnect = existing.promptPasswordOnConnect
        if existing.savePasswordInKeychain && !existing.promptPasswordOnConnect {
            password = state.loadKeychainPassword(for: existing.id)
        } else {
            password = ""
        }
        tlsMode = existing.tlsMode
        tlsCaPath = existing.tlsCaPath ?? ""
        sshEnabled = existing.sshEnabled
        sshHost = existing.sshHost
        sshPort = String(existing.sshPort)
        sshUser = existing.sshUser
        sshKeyPath = existing.sshKeyPath
        safeMode = existing.safeMode
        userCustomizedSafeMode = true
        readOnly = existing.readOnly
        allowAiSchema = existing.allowAiSchema
        allowMcpReadOnly = existing.allowMcpReadOnly
        startupSql = existing.startupSql
        connectTimeoutSeconds = existing.connectTimeoutSeconds
    }

    private func switchEngine(to next: ConnectionEngine) {
        let prev = engine
        engine = next
        guard prev != next else { return }
        port = String(next.defaultPort)
        if next == .postgres {
            if tlsMode == "disable" { tlsMode = "prefer" }
            if user.isEmpty { user = "postgres" }
            if database.isEmpty || database == "db0" || database == "main" { database = "postgres" }
        } else if next == .redis {
            tlsMode = "disable"
            if user == "postgres" { user = "" }
            if database.isEmpty || database == "postgres" || database == "main" { database = "db0" }
        } else if next == .sqlite {
            tlsMode = "disable"
            if sqlitePath.isEmpty { sqlitePath = ":memory:"; sqliteInMemory = true }
        }
        let defaultNames: Set<String> = ["", "Local SQLite", "Local PostgreSQL", "Local Redis"]
        if defaultNames.contains(name.trimmingCharacters(in: .whitespacesAndNewlines)) {
            switch next {
            case .sqlite: name = "Local SQLite"
            case .postgres: name = "Local PostgreSQL"
            case .redis: name = "Local Redis"
            }
        }
        testFeedback = ""
        testFailed = false
    }

    private func buildItem() -> SavedConnectionItem {
        let trimmedHost = host.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedUser = user.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedDB = database.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedSQLite = sqliteInMemory ? ":memory:" : sqlitePath.trimmingCharacters(in: .whitespacesAndNewlines)
        let resolvedPort = UInt16(port.trimmingCharacters(in: .whitespacesAndNewlines)) ?? engine.defaultPort
        let resolvedSQLitePath = trimmedSQLite.isEmpty ? ":memory:" : trimmedSQLite
        let resolvedDB: String
        switch engine {
        case .redis:
            resolvedDB = trimmedDB.isEmpty ? "db0" : trimmedDB
        case .sqlite:
            resolvedDB = resolvedSQLitePath == ":memory:"
                ? "main"
                : URL(fileURLWithPath: resolvedSQLitePath).deletingPathExtension().lastPathComponent
        case .postgres:
            resolvedDB = trimmedDB.isEmpty ? "postgres" : trimmedDB
        }
        let resolvedHost = trimmedHost.isEmpty ? "127.0.0.1" : trimmedHost
        let subtitle: String
        switch engine {
        case .sqlite:   subtitle = resolvedSQLitePath
        case .postgres: subtitle = "\(resolvedHost):\(resolvedPort) : \(resolvedDB)"
        case .redis:    subtitle = "\(resolvedHost):\(resolvedPort) (\(resolvedDB))"
        }
        let trimmedCA = tlsCaPath.trimmingCharacters(in: .whitespacesAndNewlines)
        let resolvedSshPort = UInt16(sshPort.trimmingCharacters(in: .whitespacesAndNewlines)) ?? 22
        return SavedConnectionItem(
            id: connectionID,
            name: name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                ? engine.displayName
                : name.trimmingCharacters(in: .whitespacesAndNewlines),
            engine: engine,
            environment: env,
            subtitle: subtitle,
            host: resolvedHost,
            port: resolvedPort,
            username: trimmedUser,
            database: resolvedDB,
            sqlitePath: engine == .sqlite ? resolvedSQLitePath : nil,
            safeMode: safeMode,
            tlsMode: engine == .sqlite ? "disable" : tlsMode,
            tlsCaPath: (engine == .sqlite || trimmedCA.isEmpty) ? nil : trimmedCA,
            savePasswordInKeychain: savePasswordInKeychain,
            promptPasswordOnConnect: promptPasswordOnConnect,
            readOnly: readOnly,
            startupSql: startupSql,
            allowAiSchema: allowAiSchema,
            allowMcpReadOnly: allowMcpReadOnly,
            connectTimeoutSeconds: connectTimeoutSeconds,
            sshEnabled: sshEnabled,
            sshHost: sshHost.trimmingCharacters(in: .whitespacesAndNewlines),
            sshPort: resolvedSshPort,
            sshUser: sshUser.trimmingCharacters(in: .whitespacesAndNewlines),
            sshKeyPath: sshKeyPath.trimmingCharacters(in: .whitespacesAndNewlines)
        )
    }

    private func applyConnectionURL(_ raw: String) {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            testFeedback = "Enter a connection URL first."
            testFailed = true
            return
        }
        do {
            let parsed = try QryBaseCore.importConnectionURL(trimmed, name: name)
            switch parsed.engine.lowercased() {
            case "postgres", "postgresql": engine = .postgres
            case "redis", "valkey": engine = .redis
            case "sqlite", "sqlite3": engine = .sqlite
            default:
                testFeedback = "Unsupported engine in URL: \(parsed.engine)"
                testFailed = true
                return
            }
            if !parsed.name.isEmpty && (name.isEmpty || name == "Local PostgreSQL" || name == "Local SQLite" || name == "Local Redis") {
                name = parsed.name
            }
            host = parsed.host.isEmpty ? "127.0.0.1" : parsed.host
            port = String(parsed.port == 0 ? engine.defaultPort : parsed.port)
            if let u = parsed.username { user = u }
            if let db = parsed.database { database = db }
            if let fp = parsed.file_path {
                sqlitePath = fp
                sqliteInMemory = (fp == ":memory:")
            }
            if let tls = parsed.tls_mode { tlsMode = tls }
            if let ca = parsed.tls_ca_path { tlsCaPath = ca }
            if let ro = parsed.read_only { readOnly = ro }
            if let comps = URLComponents(string: trimmed), let pw = comps.password, !pw.isEmpty {
                password = pw
                promptPasswordOnConnect = false
            }
            addressMode = .hostAndPort
            testFeedback = "Parsed URL into connection fields."
            testFailed = false
        } catch {
            testFeedback = error.localizedDescription
            testFailed = true
        }
    }

    private func resetToDefaults() {
        port = String(engine.defaultPort)
        tlsMode = (engine == .postgres ? "prefer" : "disable")
        tlsCaPath = ""
        safeMode = env == .production ? "guarded" : (env == .staging ? "alert" : "off")
        userCustomizedSafeMode = false
        readOnly = false
        allowAiSchema = true
        allowMcpReadOnly = true
        startupSql = ""
        connectTimeoutSeconds = 10
        sshEnabled = false
        sshHost = ""
        sshPort = "22"
        sshUser = ""
        sshKeyPath = ""
        testFeedback = ""
        testFailed = false
    }

    private func runConnectionTest() {
        testTask?.cancel()
        if addressMode == .connectionURL && !connectionURLInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            applyConnectionURL(connectionURLInput)
            if testFailed { return }
        }
        let item = buildItem()
        let pw = promptPasswordOnConnect ? "" : password
        isTesting = true
        testFailed = false
        testFeedback = ""
        testTask = Task {
            let result = await state.testConnectionAsync(item, password: pw)
            guard !Task.isCancelled else { return }
            isTesting = false
            switch result {
            case .success(let msg):
                testFeedback = msg
                testFailed = false
            case .failure(let err):
                testFeedback = err.localizedDescription
                testFailed = true
            }
        }
    }

    private func saveConnection(connectImmediately: Bool) {
        if addressMode == .connectionURL && !connectionURLInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            applyConnectionURL(connectionURLInput)
            if testFailed { return }
        }
        let conn = buildItem()
        let pw = promptPasswordOnConnect ? "" : password
        let wasEditing = isEditing
        state.addConnection(conn, password: pw)
        if state.activeConnection?.id == conn.id {
            state.activeConnection = conn
        }
        state.editingConnection = nil
        state.showCreateConnectionModal = false
        if connectImmediately {
            state.openConnection(conn, password: pw)
        } else {
            state.setStatus(wasEditing ? "Updated connection \"\(conn.name)\"" : "Saved connection \"\(conn.name)\" — double-click or click Connect to open")
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            // Main 2-Pane Split (Left recessed sidebar card + Right grouped settings cards)
            HStack(alignment: .top, spacing: 16) {
                sidebarPane
                detailPane
            }
            .padding(.horizontal, 14)
            .padding(.top, 14)
            .padding(.bottom, 12)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(t.canvas)

            // Inline test status strip when active or reported
            if isTesting || !testFeedback.isEmpty {
                Rectangle().fill(t.border).frame(height: 1)
                testFeedbackBanner
            }

            Rectangle().fill(t.border).frame(height: 1)

            // Bottom Action Footer
            footerBar
        }
        .frame(width: 740, height: 570)
        .background(t.canvas)
        .onAppear { loadInitialStateIfNeeded() }
        .onDisappear { testTask?.cancel() }
    }

    // MARK: - Left Recessed Sidebar Card
    private var sidebarPane: some View {
        VStack(alignment: .leading, spacing: 3) {
            ForEach(ConnectionSettingsSection.allCases) { section in
                let isSelected = (selectedSection == section)
                Button {
                    selectedSection = section
                } label: {
                    HStack(spacing: 9) {
                        Image(systemName: section.icon)
                            .font(.system(size: 13, weight: isSelected ? .semibold : .regular))
                            .foregroundStyle(isSelected ? env.accent : t.text.opacity(0.88))
                            .frame(width: 18, alignment: .center)
                        Text(section.rawValue)
                            .font(.system(size: 13, weight: isSelected ? .medium : .regular))
                            .foregroundStyle(isSelected ? env.accent : t.text)
                        Spacer()
                        if section == .sslTls && engine != .sqlite && tlsMode != "disable" {
                            Circle()
                                .fill(t.emerald)
                                .frame(width: 6, height: 6)
                        } else if section == .safeMode && readOnly {
                            Text("RO")
                                .font(.system(size: 9, weight: .bold, design: .monospaced))
                                .foregroundStyle(env.accent)
                        }
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 7)
                    .background(
                        RoundedRectangle(cornerRadius: 7, style: .continuous)
                            .fill(isSelected ? env.accent.opacity(t.isDark ? 0.16 : 0.13) : Color.clear)
                    )
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            Spacer()
        }
        .padding(8)
        .frame(width: 196)
        .frame(maxHeight: .infinity)
        .background(t.rail)
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .stroke(t.border, lineWidth: 1)
        )
        .cornerRadius(10)
    }

    // MARK: - Right Scrollable Grouped Form Pane
    private var detailPane: some View {
        VStack(alignment: .leading, spacing: 0) {
            // Live Connection Header
            VStack(alignment: .leading, spacing: 2) {
                Text(headerTitle)
                    .font(.system(size: 15, weight: .bold))
                    .foregroundStyle(t.text)
                    .lineLimit(1)
                Text(engine.displayName)
                    .font(.system(size: 12))
                    .foregroundStyle(t.muted)
            }
            .padding(.top, 2)
            .padding(.bottom, 14)
            .padding(.horizontal, 2)

            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    switch selectedSection {
                    case .general:
                        generalTabContent
                    case .sshProxies:
                        sshProxiesTabContent
                    case .sslTls:
                        sslTlsTabContent
                    case .appearance:
                        appearanceTabContent
                    case .safeMode:
                        safeModeTabContent
                    case .aiMcp:
                        aiMcpTabContent
                    case .startup:
                        startupTabContent
                    case .advanced:
                        advancedTabContent
                    }
                }
                .padding(.bottom, 10)
                .padding(.trailing, 4)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    // MARK: - Tab 1: General
    @ViewBuilder
    private var generalTabContent: some View {
        // Identity Card
        settingsCard {
            settingsRow("Name") {
                TextField("Connection Name", text: $name)
                    .textFieldStyle(.plain)
                    .multilineTextAlignment(.trailing)
                    .font(.system(size: 13))
                    .foregroundStyle(t.text)
                    .frame(maxWidth: .infinity)
            }
            settingsDivider
            settingsRow("Type") {
                HStack(spacing: 8) {
                    ZStack {
                        RoundedRectangle(cornerRadius: 5, style: .continuous)
                            .fill(Color(hex: engine.colorHex))
                            .frame(width: 22, height: 22)
                        Text(engine.badge)
                            .font(.system(size: 10.5, weight: .bold))
                            .foregroundStyle(.white)
                    }
                    Text(engine.displayName)
                        .font(.system(size: 13))
                        .foregroundStyle(t.text)
                    Menu {
                        ForEach(ConnectionEngine.allCases, id: \.self) { candidate in
                            Button {
                                switchEngine(to: candidate)
                            } label: {
                                HStack {
                                    Text(candidate.displayName)
                                    if candidate == engine { Image(systemName: "checkmark") }
                                }
                            }
                        }
                    } label: {
                        Text("Change...")
                            .font(.system(size: 12, weight: .medium))
                            .foregroundStyle(t.text)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 4)
                            .background(t.hover)
                            .overlay(
                                RoundedRectangle(cornerRadius: 6, style: .continuous)
                                    .stroke(t.border, lineWidth: 1)
                            )
                            .cornerRadius(6)
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                }
            }
            settingsDivider
            settingsRow("Environment") {
                Menu {
                    ForEach(ConnectionEnvironment.allCases, id: \.self) { item in
                        Button {
                            env = item
                            if !userCustomizedSafeMode {
                                safeMode = item == .production ? "guarded" : (item == .staging ? "alert" : "off")
                            }
                        } label: {
                            HStack {
                                Text(item == .production ? "Production" : (item == .staging ? "Staging" : "Local"))
                                if item == env { Image(systemName: "checkmark") }
                            }
                        }
                    }
                } label: {
                    HStack(spacing: 6) {
                        Circle()
                            .fill(env.accent)
                            .frame(width: 7, height: 7)
                        Text(environmentDisplay)
                            .font(.system(size: 13))
                            .foregroundStyle(t.text)
                        Image(systemName: "chevron.up.chevron.down")
                            .font(.system(size: 9.5, weight: .semibold))
                            .foregroundStyle(t.muted)
                    }
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
            }
        }

        // Connection Section
        settingsSectionHeader("Connection")
        settingsCard {
            if engine == .sqlite {
                settingsRow("Storage") {
                    Menu {
                        Button {
                            sqliteInMemory = false
                            if sqlitePath == ":memory:" { sqlitePath = "" }
                        } label: {
                            HStack {
                                Text("File on Disk")
                                if !sqliteInMemory { Image(systemName: "checkmark") }
                            }
                        }
                        Button {
                            sqliteInMemory = true
                            sqlitePath = ":memory:"
                        } label: {
                            HStack {
                                Text("In-Memory (:memory:)")
                                if sqliteInMemory { Image(systemName: "checkmark") }
                            }
                        }
                    } label: {
                        inlineMenuLabel(sqliteInMemory ? "In-Memory (:memory:)" : "File on Disk")
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                }
                if !sqliteInMemory {
                    settingsDivider
                    settingsRow("File Path") {
                        HStack(spacing: 8) {
                            TextField("/path/to/database.sqlite", text: $sqlitePath)
                                .textFieldStyle(.plain)
                                .multilineTextAlignment(.trailing)
                                .font(.system(size: 12.5, design: .monospaced))
                                .foregroundStyle(t.text)
                            Button("Browse…") {
                                let panel = NSOpenPanel()
                                panel.title = "Choose SQLite Database File"
                                panel.canChooseFiles = true
                                panel.canChooseDirectories = false
                                if panel.runModal() == .OK, let url = panel.url {
                                    sqlitePath = url.path
                                    if name == "Local SQLite" || name.isEmpty {
                                        name = url.deletingPathExtension().lastPathComponent
                                    }
                                }
                            }
                            .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                        }
                    }
                }
            } else {
                settingsRow("Address") {
                    Menu {
                        ForEach(ConnectionAddressMode.allCases, id: \.self) { mode in
                            Button {
                                addressMode = mode
                            } label: {
                                HStack {
                                    Text(mode.rawValue)
                                    if mode == addressMode { Image(systemName: "checkmark") }
                                }
                            }
                        }
                    } label: {
                        inlineMenuLabel(addressMode.rawValue)
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                }
                if addressMode == .hostAndPort {
                    settingsDivider
                    settingsRow("Host") {
                        TextField("127.0.0.1", text: $host)
                            .textFieldStyle(.plain)
                            .multilineTextAlignment(.trailing)
                            .font(.system(size: 13))
                            .foregroundStyle(t.text)
                            .frame(maxWidth: .infinity)
                    }
                    settingsDivider
                    settingsRow("Port") {
                        TextField(String(engine.defaultPort), text: $port)
                            .textFieldStyle(.plain)
                            .multilineTextAlignment(.trailing)
                            .font(.system(size: 13).monospacedDigit())
                            .foregroundStyle(t.text)
                            .frame(width: 90)
                    }
                    settingsDivider
                    settingsRow("Database") {
                        TextField(engine == .redis ? "db0" : "postgres", text: $database)
                            .textFieldStyle(.plain)
                            .multilineTextAlignment(.trailing)
                            .font(.system(size: 13))
                            .foregroundStyle(t.text)
                            .frame(maxWidth: .infinity)
                    }
                } else {
                    settingsDivider
                    settingsRow("URL") {
                        TextField(
                            engine == .redis
                                ? "rediss://default:pass@host:6379/0"
                                : "postgres://user:pass@host:5432/postgres?sslmode=require",
                            text: $connectionURLInput
                        )
                        .textFieldStyle(.plain)
                        .multilineTextAlignment(.trailing)
                        .font(.system(size: 12, design: .monospaced))
                        .foregroundStyle(t.text)
                        .frame(maxWidth: .infinity)
                    }
                    settingsDivider
                    settingsRow("Parse URL") {
                        Button("Apply into Fields") {
                            applyConnectionURL(connectionURLInput)
                        }
                        .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                    }
                }
            }
        }

        // Authentication Section (PostgreSQL & Redis)
        if engine != .sqlite {
            settingsSectionHeader("Authentication")
            settingsCard {
                settingsRow("Method") {
                    inlineMenuLabel("Password")
                }
                settingsDivider
                settingsRow("Credentials") {
                    Menu {
                        Button {
                            promptPasswordOnConnect = false
                        } label: {
                            HStack {
                                Text("Enter Below")
                                if !promptPasswordOnConnect { Image(systemName: "checkmark") }
                            }
                        }
                        Button {
                            promptPasswordOnConnect = true
                        } label: {
                            HStack {
                                Text("Prompt on Connect")
                                if promptPasswordOnConnect { Image(systemName: "checkmark") }
                            }
                        }
                    } label: {
                        inlineMenuLabel(promptPasswordOnConnect ? "Prompt on Connect" : "Enter Below")
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                }
                settingsDivider
                settingsRow("Username") {
                    TextField(engine == .redis ? "default (optional)" : "postgres", text: $user)
                        .textFieldStyle(.plain)
                        .multilineTextAlignment(.trailing)
                        .font(.system(size: 13))
                        .foregroundStyle(t.text)
                        .frame(maxWidth: .infinity)
                }
                if !promptPasswordOnConnect {
                    settingsDivider
                    settingsRow("Save Password") {
                        Menu {
                            Button {
                                savePasswordInKeychain = true
                            } label: {
                                HStack {
                                    Text("In Keychain")
                                    if savePasswordInKeychain { Image(systemName: "checkmark") }
                                }
                            }
                            Button {
                                savePasswordInKeychain = false
                            } label: {
                                HStack {
                                    Text("Session Only")
                                    if !savePasswordInKeychain { Image(systemName: "checkmark") }
                                }
                            }
                        } label: {
                            inlineMenuLabel(savePasswordInKeychain ? "In Keychain" : "Session Only")
                        }
                        .menuStyle(.borderlessButton)
                        .fixedSize()
                    }
                    settingsDivider
                    settingsRow("Password") {
                        HStack(spacing: 8) {
                            Group {
                                if showPassword {
                                    TextField("Password", text: $password)
                                } else {
                                    SecureField("Password", text: $password)
                                }
                            }
                            .textFieldStyle(.plain)
                            .multilineTextAlignment(.trailing)
                            .font(.system(size: 13))
                            .foregroundStyle(t.text)
                            .frame(maxWidth: .infinity)

                            Button {
                                showPassword.toggle()
                            } label: {
                                Image(systemName: showPassword ? "eye.slash" : "eye")
                                    .font(.system(size: 13))
                                    .foregroundStyle(t.muted)
                            }
                            .buttonStyle(.plain)
                            .help(showPassword ? "Hide Password" : "Show Password")
                        }
                    }
                }
            }
        }
    }

    // MARK: - Tab 2: SSH & Proxies
    @ViewBuilder
    private var sshProxiesTabContent: some View {
        settingsCard {
            settingsRow("SSH Tunnel") {
                Toggle("", isOn: $sshEnabled)
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .controlSize(.small)
                    .tint(env.accent)
            }
            if sshEnabled {
                settingsDivider
                settingsRow("SSH Host") {
                    TextField("bastion.example.com", text: $sshHost)
                        .textFieldStyle(.plain)
                        .multilineTextAlignment(.trailing)
                        .font(.system(size: 13))
                        .foregroundStyle(t.text)
                        .frame(maxWidth: .infinity)
                }
                settingsDivider
                settingsRow("SSH Port") {
                    TextField("22", text: $sshPort)
                        .textFieldStyle(.plain)
                        .multilineTextAlignment(.trailing)
                        .font(.system(size: 13).monospacedDigit())
                        .foregroundStyle(t.text)
                        .frame(width: 80)
                }
                settingsDivider
                settingsRow("SSH Username") {
                    TextField("ubuntu", text: $sshUser)
                        .textFieldStyle(.plain)
                        .multilineTextAlignment(.trailing)
                        .font(.system(size: 13))
                        .foregroundStyle(t.text)
                        .frame(maxWidth: .infinity)
                }
                settingsDivider
                settingsRow("Private Key") {
                    HStack(spacing: 8) {
                        TextField("~/.ssh/id_ed25519", text: $sshKeyPath)
                            .textFieldStyle(.plain)
                            .multilineTextAlignment(.trailing)
                            .font(.system(size: 12, design: .monospaced))
                            .foregroundStyle(t.text)
                        Button("Browse…") {
                            let panel = NSOpenPanel()
                            panel.title = "Choose SSH Private Key"
                            panel.canChooseFiles = true
                            panel.showsHiddenFiles = true
                            if panel.runModal() == .OK, let url = panel.url {
                                sshKeyPath = url.path
                            }
                        }
                        .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                    }
                }
            }
        }
        settingsFootnote(
            "SSH bastion settings are stored securely with this connection profile. Direct TCP/TLS transport is used when connecting directly; SSH keys are never written to plaintext config files."
        )
    }

    // MARK: - Tab 3: SSL/TLS
    @ViewBuilder
    private var sslTlsTabContent: some View {
        if engine == .sqlite {
            settingsCard {
                settingsRow("Transport Encryption") {
                    Text("Not applicable (Local SQLite)")
                        .font(.system(size: 12.5))
                        .foregroundStyle(t.muted)
                }
            }
        } else {
            settingsCard {
                settingsRow("TLS Mode") {
                    Menu {
                        ForEach(["prefer", "require", "verify_ca", "verify_full", "disable"], id: \.self) { mode in
                            Button {
                                tlsMode = mode
                            } label: {
                                HStack {
                                    Text(labelForTlsMode(mode))
                                    if mode == tlsMode { Image(systemName: "checkmark") }
                                }
                            }
                        }
                    } label: {
                        inlineMenuLabel(tlsModeDisplay)
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                }
                settingsDivider
                settingsRow("CA Certificate (.pem)") {
                    HStack(spacing: 8) {
                        Text(tlsCaPath.isEmpty ? "System Roots (Default)" : URL(fileURLWithPath: tlsCaPath).lastPathComponent)
                            .font(.system(size: 12.5, design: tlsCaPath.isEmpty ? .default : .monospaced))
                            .foregroundStyle(tlsCaPath.isEmpty ? t.muted : t.text)
                            .lineLimit(1)
                            .truncationMode(.middle)
                        Button("Choose…") {
                            let panel = NSOpenPanel()
                            panel.title = "Choose CA Certificate Bundle (.pem / .crt)"
                            panel.canChooseFiles = true
                            if panel.runModal() == .OK, let url = panel.url {
                                tlsCaPath = url.path
                            }
                        }
                        .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                        if !tlsCaPath.isEmpty {
                            Button("Clear") { tlsCaPath = "" }
                                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                        }
                    }
                }
            }
            settingsFootnote(
                "Require & Prefer encrypt the connection with TLS 1.2/1.3 and work out of the box with AWS Lightsail/RDS, Supabase, and Neon without requiring a custom CA bundle. Use Verify CA or Verify Full with a custom .pem CA file for strict certificate pinning."
            )
        }
    }

    // MARK: - Tab 4: Appearance
    @ViewBuilder
    private var appearanceTabContent: some View {
        settingsCard {
            settingsRow("Environment") {
                Menu {
                    ForEach(ConnectionEnvironment.allCases, id: \.self) { item in
                        Button {
                            env = item
                            if !userCustomizedSafeMode {
                                safeMode = item == .production ? "guarded" : (item == .staging ? "alert" : "off")
                            }
                        } label: {
                            HStack {
                                Text(item == .production ? "Production" : (item == .staging ? "Staging" : "Local"))
                                if item == env { Image(systemName: "checkmark") }
                            }
                        }
                    }
                } label: {
                    HStack(spacing: 6) {
                        Circle().fill(env.accent).frame(width: 8, height: 8)
                        Text(environmentDisplay)
                            .font(.system(size: 13))
                            .foregroundStyle(t.text)
                        Image(systemName: "chevron.up.chevron.down")
                            .font(.system(size: 9.5, weight: .semibold))
                            .foregroundStyle(t.muted)
                    }
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
            }
        }

        settingsSectionHeader("Workspace Banner Preview")
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Spacer(minLength: 6)
                Text("\(env.label) | \(engine.badge) : \(headerTitle) : \(database.isEmpty ? "postgres" : database)")
                    .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                    .foregroundStyle(.white)
                    .lineLimit(1)
                Spacer(minLength: 6)
            }
            .frame(maxWidth: .infinity)
            .frame(height: 28)
            .background(env.bannerBackground)
            .overlay(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .stroke(env.bannerBorder, lineWidth: 1)
            )
            .cornerRadius(6)
        }
        .padding(14)
        .background(t.panel)
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .stroke(t.border, lineWidth: 1)
        )
        .cornerRadius(10)
    }

    // MARK: - Tab 5: Safe Mode
    @ViewBuilder
    private var safeModeTabContent: some View {
        settingsCard {
            settingsRow("Protection Level") {
                Menu {
                    ForEach(["off", "alert", "guarded"], id: \.self) { level in
                        Button {
                            safeMode = level
                            userCustomizedSafeMode = true
                        } label: {
                            HStack {
                                Text(level.capitalized)
                                if level == safeMode { Image(systemName: "checkmark") }
                            }
                        }
                    }
                } label: {
                    inlineMenuLabel(safeModeDisplay)
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
            }
            settingsDivider
            settingsRow("Read-Only Connection") {
                Toggle("", isOn: $readOnly)
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .controlSize(.small)
                    .tint(env.accent)
            }
        }
        settingsFootnote(
            "Guarded requires Touch ID / device authentication for destructive SQL and staged commits. Alert previews and confirms writes. Read-Only enforces read-only sessions and blocks grid edits and write/DDL statements."
        )
    }

    // MARK: - Tab 6: AI & MCP
    @ViewBuilder
    private var aiMcpTabContent: some View {
        settingsCard {
            settingsRow("Share Schema with AI Assistant") {
                Toggle("", isOn: $allowAiSchema)
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .controlSize(.small)
                    .tint(env.accent)
            }
            settingsDivider
            settingsRow("Allow Read-Only Local MCP") {
                Toggle("", isOn: $allowMcpReadOnly)
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .controlSize(.small)
                    .tint(env.accent)
            }
        }
        settingsFootnote(
            "QryBase never transmits table rows or credentials to AI providers. Disabling schema sharing blocks Assistant SQL generation for this connection."
        )
    }

    // MARK: - Tab 7: Startup
    @ViewBuilder
    private var startupTabContent: some View {
        settingsCard {
            settingsRow("Default Database") {
                TextField(engine == .redis ? "db0" : "postgres", text: $database)
                    .textFieldStyle(.plain)
                    .multilineTextAlignment(.trailing)
                    .font(.system(size: 13))
                    .foregroundStyle(t.text)
                    .frame(maxWidth: .infinity)
            }
        }

        if engine != .redis {
            settingsSectionHeader("Startup SQL (Optional)")
            VStack(spacing: 0) {
                TextEditor(text: $startupSql)
                    .font(.system(size: 12, design: .monospaced))
                    .foregroundStyle(t.text)
                    .scrollContentBackground(.hidden)
                    .frame(height: 110)
                    .padding(10)
            }
            .background(t.panel)
            .overlay(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .stroke(t.border, lineWidth: 1)
            )
            .cornerRadius(10)
            settingsFootnote(
                "Executed once immediately after opening the session (e.g. SET search_path TO public;)."
            )
        }
    }

    // MARK: - Tab 8: Advanced
    @ViewBuilder
    private var advancedTabContent: some View {
        settingsCard {
            settingsRow("Connect Timeout") {
                Menu {
                    ForEach([5, 10, 15, 30, 60], id: \.self) { secs in
                        Button {
                            connectTimeoutSeconds = secs
                        } label: {
                            HStack {
                                Text("\(secs) seconds")
                                if connectTimeoutSeconds == secs { Image(systemName: "checkmark") }
                            }
                        }
                    }
                } label: {
                    inlineMenuLabel("\(connectTimeoutSeconds) seconds")
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
            }
            settingsDivider
            settingsRow("Import from Clipboard URL") {
                Button("Paste & Parse URL") {
                    if let clip = NSPasteboard.general.string(forType: .string) {
                        applyConnectionURL(clip)
                    } else {
                        testFeedback = "Clipboard does not contain text."
                        testFailed = true
                    }
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
            }
            settingsDivider
            settingsRow("Reset Defaults") {
                Button("Reset Settings") {
                    resetToDefaults()
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
            }
        }
    }

    // MARK: - Test Feedback Banner & Footer
    private var testFeedbackBanner: some View {
        HStack(spacing: 8) {
            if isTesting {
                ProgressView()
                    .controlSize(.small)
                Text("Testing connection to \(engine == .sqlite ? sqlitePath : "\(host):\(port)")…")
                    .font(.system(size: 12))
                    .foregroundStyle(t.muted)
            } else {
                Image(systemName: testFailed ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
                    .font(.system(size: 12.5))
                    .foregroundStyle(testFailed ? Color(hex: 0xE5484D) : t.emerald)
                Text(testFeedback)
                    .font(.system(size: 12))
                    .foregroundStyle(testFailed ? Color(hex: 0xE5484D) : t.emerald)
                    .lineLimit(3)
                    .textSelection(.enabled)
            }
            Spacer(minLength: 8)
            if !isTesting && testFailed && engine != .sqlite && tlsMode == "disable" {
                let lower = testFeedback.lowercased()
                if lower.contains("no encryption") || lower.contains("ssl is required") || lower.contains("pg_hba.conf") {
                    Button("Use TLS Require & Retry") {
                        tlsMode = "require"
                        runConnectionTest()
                    }
                    .font(.system(size: 11.5, weight: .semibold))
                    .foregroundStyle(.white)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 4)
                    .background(t.emerald)
                    .cornerRadius(6)
                    .buttonStyle(.plain)
                }
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .background(t.rail)
    }

    private var footerBar: some View {
        HStack(spacing: 10) {
            Menu {
                Button("Paste Connection URL from Clipboard") {
                    if let clip = NSPasteboard.general.string(forType: .string) {
                        applyConnectionURL(clip)
                    }
                }
                Button("Save & Connect Now") {
                    saveConnection(connectImmediately: true)
                }
                Divider()
                Button("Reset Settings to Defaults") {
                    resetToDefaults()
                }
            } label: {
                Image(systemName: "ellipsis")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(t.text)
                    .frame(width: 28, height: 28)
                    .background(t.panel)
                    .overlay(Circle().stroke(t.border, lineWidth: 1))
                    .clipShape(Circle())
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .fixedSize()
            .help("More Connection Actions")

            Button(isTesting ? "Testing…" : "Test Connection") {
                runConnectionTest()
            }
            .buttonStyle(NeutralOutlineButtonStyle(theme: t))
            .disabled(isTesting)

            Spacer()

            Button("Cancel") {
                testTask?.cancel()
                state.editingConnection = nil
                state.showCreateConnectionModal = false
            }
            .buttonStyle(NeutralOutlineButtonStyle(theme: t))
            .keyboardShortcut(.cancelAction)

            Button("Save") {
                saveConnection(connectImmediately: false)
            }
            .font(.system(size: 12.5, weight: .semibold))
            .foregroundStyle(.white)
            .padding(.horizontal, 16)
            .padding(.vertical, 6)
            .background(env.accent)
            .cornerRadius(6)
            .buttonStyle(.plain)
            .keyboardShortcut(.defaultAction)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .background(t.toolbar)
    }

    // MARK: - Pure-Neutral Settings Card Primitives
    private func settingsCard<Content: View>(@ViewBuilder content: () -> Content) -> some View {
        VStack(spacing: 0) {
            content()
        }
        .background(t.panel)
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .stroke(t.border, lineWidth: 1)
        )
        .cornerRadius(10)
    }

    private func settingsRow<Control: View>(_ label: String, @ViewBuilder control: () -> Control) -> some View {
        HStack(spacing: 12) {
            Text(label)
                .font(.system(size: 13))
                .foregroundStyle(t.text)
                .fixedSize(horizontal: true, vertical: false)
            Spacer(minLength: 12)
            control()
        }
        .padding(.horizontal, 14)
        .frame(minHeight: 38)
    }

    private var settingsDivider: some View {
        Rectangle()
            .fill(t.border.opacity(0.75))
            .frame(height: 1)
            .padding(.leading, 14)
    }

    private func settingsSectionHeader(_ title: String) -> some View {
        Text(title)
            .font(.system(size: 12.5, weight: .semibold))
            .foregroundStyle(t.text)
            .padding(.top, 16)
            .padding(.bottom, 7)
            .padding(.leading, 2)
    }

    private func settingsFootnote(_ text: String) -> some View {
        Text(text)
            .font(.system(size: 11.5))
            .foregroundStyle(t.muted)
            .padding(.top, 8)
            .padding(.horizontal, 4)
    }

    private func inlineMenuLabel(_ title: String) -> some View {
        HStack(spacing: 6) {
            Text(title)
                .font(.system(size: 13))
                .foregroundStyle(t.text)
            Image(systemName: "chevron.up.chevron.down")
                .font(.system(size: 9.5, weight: .semibold))
                .foregroundStyle(t.muted)
        }
    }

    private func labelForTlsMode(_ mode: String) -> String {
        switch mode {
        case "prefer": return "Prefer (TLS if available)"
        case "require": return "Require (Encrypt — AWS RDS / Cloud)"
        case "verify_ca": return "Verify CA"
        case "verify_full": return "Verify Full (CA + Hostname)"
        case "disable": return "Disable (Plaintext)"
        default: return mode
        }
    }
}

struct PasswordPromptSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var password: String = ""
    @State private var showPassword: Bool = false
    @State private var saveInKeychain: Bool = false

    private var t: QryBaseTheme { state.theme }

    var body: some View {
        let conn = state.passwordPromptConnection
        VStack(alignment: .leading, spacing: 12) {
            Text("Authenticate \(conn?.name ?? "Database")")
                .font(.headline)
                .foregroundStyle(t.text)

            Text("Passwords stay in memory or your encrypted macOS Keychain — never stored in plaintext JSON.")
                .font(.system(size: 11.5))
                .foregroundStyle(t.muted)

            if let conn {
                Text("\(conn.engine.displayName) · \(conn.host):\(conn.port) · \(conn.username)")
                    .font(.system(size: 11.5, design: .monospaced))
                    .foregroundStyle(conn.environment.accent)
            }

            HStack(spacing: 8) {
                Group {
                    if showPassword {
                        TextField("Database Password", text: $password)
                    } else {
                        SecureField("Database Password", text: $password)
                    }
                }
                .textFieldStyle(.roundedBorder)
                .onSubmit { submit() }

                Button {
                    showPassword.toggle()
                } label: {
                    Image(systemName: showPassword ? "eye.slash" : "eye")
                        .font(.system(size: 13))
                        .foregroundStyle(t.muted)
                }
                .buttonStyle(.plain)
            }

            Toggle("Save password in macOS Keychain", isOn: $saveInKeychain)
                .font(.system(size: 12))
                .foregroundStyle(t.text)

            HStack {
                Spacer()
                Button("Cancel") {
                    password = ""
                    state.showPasswordPromptModal = false
                    state.passwordPromptConnection = nil
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                Button("Connect") { submit() }
                    .buttonStyle(.borderedProminent)
                    .tint(conn?.environment.accent ?? QryBasePalette.brandEmerald)
            }
        }
        .padding(20)
        .frame(width: 440)
        .background(t.panel)
        .onAppear {
            if let conn = state.passwordPromptConnection {
                saveInKeychain = conn.savePasswordInKeychain && !conn.promptPasswordOnConnect
            }
        }
    }

    private func submit() {
        guard var conn = state.passwordPromptConnection else { return }
        let pw = password
        password = ""
        if saveInKeychain && !pw.isEmpty {
            conn.savePasswordInKeychain = true
            conn.promptPasswordOnConnect = false
            state.addConnection(conn, password: pw)
        }
        state.showPasswordPromptModal = false
        state.passwordPromptConnection = nil
        state.openConnection(conn, password: pw)
    }
}
