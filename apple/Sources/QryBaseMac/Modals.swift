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

struct CreateConnectionSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var engine: ConnectionEngine = .postgres
    @State private var name = "Local PostgreSQL"
    @State private var host = "127.0.0.1"
    @State private var port = "5432"
    @State private var user = "postgres"
    @State private var password = ""
    @State private var database = "postgres"
    @State private var sqlitePath = ":memory:"
    @State private var env: ConnectionEnvironment = .local
    @State private var tlsMode = "prefer"
    @State private var testFeedback: String = ""
    @State private var testFailed: Bool = false

    private var t: QryBaseTheme { state.theme }

    private func buildItem() -> SavedConnectionItem {
        let trimmedHost = host.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedUser = user.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedDB = database.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedSQLite = sqlitePath.trimmingCharacters(in: .whitespacesAndNewlines)
        let resolvedPort = UInt16(port.trimmingCharacters(in: .whitespacesAndNewlines)) ?? engine.defaultPort
        let resolvedSQLitePath = trimmedSQLite.isEmpty ? ":memory:" : trimmedSQLite
        let resolvedDB: String
        switch engine {
        case .redis:
            resolvedDB = "db0"
        case .sqlite:
            resolvedDB = resolvedSQLitePath == ":memory:"
                ? "main"
                : URL(fileURLWithPath: resolvedSQLitePath).deletingPathExtension().lastPathComponent
        case .postgres:
            resolvedDB = trimmedDB.isEmpty ? "postgres" : trimmedDB
        }
        let subtitle: String
        switch engine {
        case .sqlite:   subtitle = resolvedSQLitePath
        case .postgres: subtitle = "\(trimmedHost):\(resolvedPort) : \(resolvedDB)"
        case .redis:    subtitle = "\(trimmedHost):\(resolvedPort) (Redis)"
        }
        return SavedConnectionItem(
            name: name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? engine.displayName : name.trimmingCharacters(in: .whitespacesAndNewlines),
            engine: engine,
            environment: env,
            subtitle: subtitle,
            host: trimmedHost.isEmpty ? "127.0.0.1" : trimmedHost,
            port: resolvedPort,
            username: trimmedUser,
            database: resolvedDB,
            sqlitePath: engine == .sqlite ? resolvedSQLitePath : nil,
            safeMode: env == .production ? "guarded" : (env == .staging ? "alert" : "off"),
            tlsMode: engine == .sqlite ? "disable" : tlsMode
        )
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Create Database Connection")
                .font(.headline)
                .foregroundStyle(t.text)

            Picker("Engine", selection: $engine) {
                ForEach(ConnectionEngine.allCases, id: \.self) { e in
                    Text(e.displayName).tag(e)
                }
            }
            .pickerStyle(.segmented)
            .onChange(of: engine) { _, next in
                port = String(next.defaultPort)
                tlsMode = (next == .postgres ? "prefer" : "disable")
                if next == .redis {
                    user = ""
                } else if next == .postgres && user.isEmpty {
                    user = "postgres"
                }
                let defaultNames: Set<String> = ["", "Local SQLite", "Local PostgreSQL", "Local Redis"]
                if defaultNames.contains(name.trimmingCharacters(in: .whitespacesAndNewlines)) {
                    if next == .sqlite { name = "Local SQLite" }
                    if next == .postgres { name = "Local PostgreSQL" }
                    if next == .redis { name = "Local Redis" }
                }
            }

            TextField("Connection Name", text: $name).textFieldStyle(.roundedBorder)

            if engine == .sqlite {
                HStack {
                    TextField("SQLite Path (:memory: or /path/to/db.sqlite)", text: $sqlitePath)
                        .textFieldStyle(.roundedBorder)
                    Button("Browse…") {
                        let panel = NSOpenPanel()
                        panel.title = "Choose SQLite Database File"
                        panel.canChooseFiles = true
                        if panel.runModal() == .OK, let url = panel.url {
                            sqlitePath = url.path
                            if name == "Local SQLite" {
                                name = url.deletingPathExtension().lastPathComponent
                            }
                        }
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                }
            } else {
                HStack {
                    TextField("Host", text: $host).textFieldStyle(.roundedBorder)
                    TextField("Port", text: $port).textFieldStyle(.roundedBorder).frame(width: 84)
                }
                if engine == .postgres {
                    TextField("Username", text: $user).textFieldStyle(.roundedBorder)
                    TextField("Database", text: $database).textFieldStyle(.roundedBorder)
                }
                SecureField("Password (kept in memory / E2EE vault, never plaintext)", text: $password)
                    .textFieldStyle(.roundedBorder)
                Picker("TLS Mode", selection: $tlsMode) {
                    Text("Prefer").tag("prefer")
                    Text("Require").tag("require")
                    Text("Verify Full").tag("verify_full")
                    Text("Disable").tag("disable")
                }
                .pickerStyle(.segmented)
            }

            Picker("Environment", selection: $env) {
                ForEach(ConnectionEnvironment.allCases, id: \.self) { e in
                    Text(e.label).tag(e)
                }
            }
            .pickerStyle(.segmented)

            if !testFeedback.isEmpty {
                Text(testFeedback)
                    .font(.system(size: 11.5))
                    .foregroundStyle(testFailed ? Color(hex: 0xE5484D) : QryBasePalette.brandEmerald)
            }

            HStack {
                Button("Test") {
                    switch state.testConnection(buildItem(), password: password) {
                    case .success(let msg):
                        testFeedback = msg
                        testFailed = false
                    case .failure(let err):
                        testFeedback = err.localizedDescription
                        testFailed = true
                    }
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))

                Spacer()
                Button("Cancel") { state.showCreateConnectionModal = false }
                Button("Save & Connect") {
                    let conn = buildItem()
                    state.addConnection(conn)
                    state.showCreateConnectionModal = false
                    state.openConnection(conn, password: password)
                }
                .buttonStyle(.borderedProminent)
                .tint(env.accent)
            }
        }
        .padding(20)
        .frame(width: 460)
        .background(t.panel)
    }
}

struct PasswordPromptSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var password: String = ""

    private var t: QryBaseTheme { state.theme }

    var body: some View {
        let conn = state.passwordPromptConnection
        VStack(alignment: .leading, spacing: 12) {
            Text("Authenticate \(conn?.name ?? "Database")")
                .font(.headline)
                .foregroundStyle(t.text)

            Text("Passwords are kept in memory / Suite qb1 E2EE vault and never persisted as plaintext.")
                .font(.system(size: 11.5))
                .foregroundStyle(t.muted)

            if let conn {
                Text("\(conn.engine.displayName) · \(conn.host):\(conn.port) · \(conn.username)")
                    .font(.system(size: 11.5, design: .monospaced))
                    .foregroundStyle(conn.environment.accent)
            }

            SecureField("Database Password", text: $password)
                .textFieldStyle(.roundedBorder)
                .onSubmit { submit() }

            HStack {
                Spacer()
                Button("Cancel") {
                    password = ""
                    state.showPasswordPromptModal = false
                    state.passwordPromptConnection = nil
                }
                Button("Connect") { submit() }
                    .buttonStyle(.borderedProminent)
                    .tint(conn?.environment.accent ?? QryBasePalette.brandEmerald)
            }
        }
        .padding(20)
        .frame(width: 420)
        .background(t.panel)
    }

    private func submit() {
        guard let conn = state.passwordPromptConnection else { return }
        let pw = password
        password = ""
        state.showPasswordPromptModal = false
        state.passwordPromptConnection = nil
        state.openConnection(conn, password: pw)
    }
}
