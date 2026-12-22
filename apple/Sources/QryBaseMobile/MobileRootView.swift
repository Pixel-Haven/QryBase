import LocalAuthentication
import QryBaseKit
import SwiftUI

/// Universal iOS & iPadOS 18+ SwiftUI shell sharing 100% of `QryBaseKit` and `qrybase-core`
/// (`PRD.md` §4 & `DESIGN_SYSTEM.md` §2.4).
public struct MobileRootView: View {
    @StateObject private var state = QryBaseAppState()
    @State private var preferredColumn: NavigationSplitViewColumn = .sidebar
    @State private var activeSection: MobileDetailMode = .data
    @State private var showServerSheet: Bool = false
    @State private var customOrigin: String = ""
    @State private var originError: String = ""
    @State private var showSelfHostDisclosure: Bool = false
    @State private var mobilePassword: String = ""
    @State private var authContext: LAContext? = nil
    @State private var authAttemptID: UUID? = nil
    @Environment(\.openURL) private var openURL

    private enum MobileDetailMode: String, CaseIterable {
        case data = "Data"
        case structure = "Structure"
        case sql = "SQL"
    }

    private var t: QryBaseTheme { state.theme }

    public init() {}

    public var body: some View {
        NavigationSplitView(preferredCompactColumn: $preferredColumn) {
            List {
                Section("Connections") {
                    ForEach(state.connections) { conn in
                        Button {
                            state.openConnection(conn)
                            if state.activeConnection?.id == conn.id && !state.isErrorStatus {
                                preferredColumn = .detail
                            }
                        } label: {
                            HStack(spacing: 12) {
                                RoundedRectangle(cornerRadius: 2)
                                    .fill(conn.environment.accent)
                                    .frame(width: 4, height: 34)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(conn.name)
                                        .font(.system(size: 14, weight: .semibold))
                                        .foregroundStyle(t.text)
                                    Text(conn.subtitle)
                                        .font(.system(size: 11, design: .monospaced))
                                        .foregroundStyle(t.muted)
                                }
                            }
                        }
                        .listRowBackground(t.panel)
                    }
                }

                if !state.statusMessage.isEmpty && (state.activeConnection == nil || state.isErrorStatus) {
                    Section {
                        Text(state.statusMessage)
                            .font(.system(size: 11.5, design: .monospaced))
                            .foregroundStyle(state.isErrorStatus ? Color(hex: 0xE5484D) : t.muted)
                    }
                    .listRowBackground(t.panel)
                }

                if let tables = state.schema?.tables, !tables.isEmpty {
                    Section("Tables (\(tables.count))") {
                        ForEach(tables) { tbl in
                            Button {
                                state.openTableTab(tbl.name, schema: tbl.schema)
                                activeSection = .data
                                preferredColumn = .detail
                            } label: {
                                HStack {
                                    Image(systemName: "tablecells")
                                        .foregroundStyle(
                                            state.activeTable == tbl.name
                                                && (state.activeConnection?.engine != .postgres || state.activeTableSchema == tbl.schema)
                                                ? QryBasePalette.brandEmerald
                                                : t.muted
                                        )
                                    Text(tbl.name)
                                        .font(.system(size: 13, design: .monospaced))
                                        .foregroundStyle(t.text)
                                    Spacer()
                                    Text("\(tbl.columns.count) cols")
                                        .font(.system(size: 11))
                                        .foregroundStyle(t.muted)
                                }
                            }
                            .listRowBackground(t.panel)
                        }
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(t.panel)
            .navigationTitle("QryBase")
            .toolbar {
                ToolbarItem {
                    Button {
                        customOrigin = state.cloudOrigin
                        showServerSheet = true
                    } label: {
                        Image(systemName: "cloud")
                    }
                }
                ToolbarItem {
                    Button {
                        state.isDarkMode.toggle()
                    } label: {
                        Image(systemName: state.isDarkMode ? "sun.max" : "moon")
                    }
                }
            }
        } detail: {
            if let conn = state.activeConnection {
                VStack(spacing: 0) {
                    Text("\(conn.environment.label) · \(conn.name) · \(state.activeTable ?? "SQL")")
                        .font(.system(size: 12, weight: .semibold, design: .monospaced))
                        .foregroundStyle(.white)
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 8)
                        .background(conn.environment.bannerBackground)

                    Picker("Mode", selection: $activeSection) {
                        ForEach(MobileDetailMode.allCases, id: \.self) { m in
                            Text(m.rawValue).tag(m)
                        }
                    }
                    .pickerStyle(.segmented)
                    .padding(10)

                    if !state.statusMessage.isEmpty && activeSection != .sql {
                        Text(state.statusMessage)
                            .font(.system(size: 11, design: .monospaced))
                            .foregroundStyle(state.isErrorStatus ? Color(hex: 0xE5484D) : t.muted)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, 12)
                            .padding(.bottom, 6)
                    }

                    switch activeSection {
                    case .data:
                        List(Array(state.currentRows.enumerated()), id: \.offset) { idx, row in
                            VStack(alignment: .leading, spacing: 4) {
                                Text("Row #\(idx + 1)")
                                    .font(.system(size: 11, weight: .semibold, design: .monospaced))
                                    .foregroundStyle(t.muted)
                                ForEach(Array(state.currentColumns.enumerated()), id: \.offset) { cIdx, col in
                                    let cell = cIdx < row.count ? row[cIdx] : nil
                                    let isNull = cell?.null ?? true
                                    HStack {
                                        Text(col.name)
                                            .font(.system(size: 11.5, design: .monospaced))
                                            .foregroundStyle(t.muted)
                                        Spacer()
                                        Text(isNull ? "NULL" : (cell?.text ?? ""))
                                            .font(.system(size: 12, design: .monospaced))
                                            .foregroundStyle(isNull ? t.nullText : t.text)
                                    }
                                }
                            }
                            .listRowBackground(t.canvas)
                        }
                        .scrollContentBackground(.hidden)
                        .background(t.canvas)
                    case .structure:
                        let cols = state.tableInfo(named: state.activeTable)?.columns ?? []
                        List(cols) { col in
                            HStack {
                                Text(col.name).font(.system(size: 12, design: .monospaced)).foregroundStyle(t.text)
                                Spacer()
                                Text(col.data_type).font(.system(size: 11, design: .monospaced)).foregroundStyle(t.muted)
                                if col.is_primary_key {
                                    Text("PK").font(.system(size: 10, weight: .bold)).foregroundStyle(Color(hex: 0xF59E0B))
                                }
                            }
                            .listRowBackground(t.canvas)
                        }
                        .scrollContentBackground(.hidden)
                        .background(t.canvas)
                    case .sql:
                        VStack(spacing: 8) {
                            TextEditor(text: $state.sqlText)
                                .font(.system(size: 13, design: .monospaced))
                                .autocorrectionDisabled(true)
                                .scrollContentBackground(.hidden)
                                .padding(8)
                                .frame(minHeight: 120, maxHeight: 200)
                                .background(t.panel)
                                .cornerRadius(8)
                            HStack {
                                Button("Beautify") { state.beautifyCurrentSQL() }
                                Spacer()
                                Button("Run SQL") { state.runCurrentSQL() }
                                    .buttonStyle(.borderedProminent)
                                    .tint(QryBasePalette.brandEmerald)
                            }
                            if !state.statusMessage.isEmpty {
                                Text(state.statusMessage)
                                    .font(.system(size: 11, design: .monospaced))
                                    .foregroundStyle(state.isErrorStatus ? Color(hex: 0xE5484D) : t.muted)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                            }
                            if !state.sqlRows.isEmpty {
                                List(Array(state.sqlRows.prefix(100).enumerated()), id: \.offset) { idx, row in
                                    VStack(alignment: .leading, spacing: 3) {
                                        Text("Result #\(idx + 1)")
                                            .font(.system(size: 10.5, weight: .semibold, design: .monospaced))
                                            .foregroundStyle(t.muted)
                                        ForEach(Array(state.sqlColumns.enumerated()), id: \.offset) { cIdx, col in
                                            let cell = cIdx < row.count ? row[cIdx] : nil
                                            let isNull = cell?.null ?? true
                                            HStack {
                                                Text(col.name)
                                                    .font(.system(size: 11, design: .monospaced))
                                                    .foregroundStyle(t.muted)
                                                Spacer()
                                                Text(isNull ? "NULL" : (cell?.text ?? ""))
                                                    .font(.system(size: 11.5, design: .monospaced))
                                                    .foregroundStyle(isNull ? t.nullText : t.text)
                                            }
                                        }
                                    }
                                    .listRowBackground(t.panel)
                                }
                                .scrollContentBackground(.hidden)
                                .background(t.canvas)
                            } else {
                                Spacer()
                            }
                        }
                        .padding(12)
                    }
                }
                .background(t.canvas)
            } else {
                Text("Select a database connection")
                    .foregroundStyle(t.muted)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(t.canvas)
            }
        }
        .preferredColorScheme(state.isDarkMode ? .dark : .light)
        .onOpenURL { url in state.handleDeepLink(url) }
        .alert("Approve External Link", isPresented: $state.showDeepLinkApprovalModal) {
            Button("Decline", role: .cancel) { state.dismissPendingDeepLink() }
            Button("Approve") { state.approvePendingDeepLink() }
        } message: {
            switch state.pendingDeepLink {
            case .share(let token, let origin):
                Text("Open share \(token.prefix(10))…\(origin.map { " and switch server origin to \($0)?" } ?? "?")")
            case .connect(_, let preview):
                Text("Add connection \(preview.name) (\(preview.subtitle))?")
            case nil:
                Text("Approve external QryBase link?")
            }
        }
        .alert("Safe Mode Confirmation", isPresented: $state.showRawSQLSafeModeModal) {
            Button("Cancel", role: .cancel) {
                authContext?.invalidate()
                authContext = nil
                authAttemptID = nil
                state.pendingRawSQL = ""
                state.pendingRawSafeMode = nil
            }
            Button("Execute Anyway", role: .destructive) {
                if state.pendingRawSafeMode?.action == "require_biometric" {
                    let targetSession = state.sessionHandle
                    let targetSQL = state.pendingRawSQL
                    let attemptID = UUID()
                    authContext?.invalidate()
                    let ctx = LAContext()
                    authContext = ctx
                    authAttemptID = attemptID
                    var authErr: NSError?
                    if ctx.canEvaluatePolicy(.deviceOwnerAuthentication, error: &authErr) {
                        ctx.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: "Authorize QryBase Guarded Safe Mode SQL execution") { ok, err in
                            let errMsg = err?.localizedDescription
                            Task { @MainActor in
                                guard authAttemptID == attemptID else { return }
                                authContext = nil
                                authAttemptID = nil
                                guard state.sessionHandle == targetSession,
                                      state.pendingRawSQL == targetSQL,
                                      !targetSQL.isEmpty else { return }
                                if ok {
                                    state.confirmPendingRawSQL(biometricVerified: true)
                                } else {
                                    state.pendingRawSQL = ""
                                    state.pendingRawSafeMode = nil
                                    state.setError(errMsg ?? "Authentication cancelled.")
                                }
                            }
                        }
                    } else {
                        authContext = nil
                        authAttemptID = nil
                        state.pendingRawSQL = ""
                        state.pendingRawSafeMode = nil
                        state.setError(authErr?.localizedDescription ?? "Device authentication unavailable; guarded execution blocked.")
                    }
                } else {
                    state.confirmPendingRawSQL(biometricVerified: false)
                }
            }
        } message: {
            let reason = state.pendingRawSafeMode?.reason ?? "Safe Mode requires confirmation."
            let snippet = String(state.pendingRawSQL.prefix(180))
            Text("\(reason)\n\nSQL:\n\(snippet)")
        }
        .sheet(isPresented: $showServerSheet) {
            VStack(spacing: 18) {
                HStack {
                    Spacer()
                    Button { showServerSheet = false } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 12, weight: .semibold))
                            .foregroundStyle(t.muted)
                            .frame(width: 28, height: 28)
                            .background(t.toolbar)
                            .clipShape(Circle())
                    }
                    .buttonStyle(.plain)
                }

                VStack(spacing: 8) {
                    Image(systemName: "cylinder.split.1x2.fill")
                        .font(.system(size: 26))
                        .foregroundStyle(QryBasePalette.brandEmerald)
                        .frame(width: 52, height: 52)
                        .background(t.canvas)
                        .overlay(RoundedRectangle(cornerRadius: 14).stroke(QryBasePalette.brandEmerald.opacity(0.4), lineWidth: 1))
                        .clipShape(RoundedRectangle(cornerRadius: 14))
                    Text(state.cloudSignedIn ? "QryBase Account" : "Sign in to QryBase")
                        .font(.system(size: 20, weight: .bold))
                        .foregroundStyle(t.text)
                    Text(state.cloudSignedIn ? (state.accountEmail ?? "Synced") : "Sync encrypted connections, saved queries, and team vaults across your devices.")
                        .font(.system(size: 13))
                        .foregroundStyle(t.muted)
                        .multilineTextAlignment(.center)
                }

                if !state.cloudSignedIn {
                    VStack(spacing: 10) {
                        Button {
                            if let u = state.beginCloudOAuthSignIn(provider: "google") { openURL(u) }
                        } label: {
                            Text("Continue with Google")
                                .font(.system(size: 14, weight: .semibold))
                                .foregroundStyle(Color(white: 0.08))
                                .frame(maxWidth: .infinity)
                                .frame(height: 44)
                                .background(Color(white: 0.95))
                                .clipShape(RoundedRectangle(cornerRadius: 10))
                        }
                        .buttonStyle(.plain)

                        Button {
                            if let u = state.beginCloudOAuthSignIn(provider: nil) { openURL(u) }
                        } label: {
                            Label("Continue with Email or Passkey", systemImage: "envelope.fill")
                                .font(.system(size: 14, weight: .semibold))
                                .foregroundStyle(t.text)
                                .frame(maxWidth: .infinity)
                                .frame(height: 44)
                                .background(t.canvas)
                                .overlay(RoundedRectangle(cornerRadius: 10).stroke(t.border, lineWidth: 1))
                                .clipShape(RoundedRectangle(cornerRadius: 10))
                        }
                        .buttonStyle(.plain)
                    }
                } else {
                    Button("Sign Out", role: .destructive) {
                        state.signOutCloud()
                        showServerSheet = false
                    }
                    .frame(maxWidth: .infinity)
                    .frame(height: 42)
                    .background(t.canvas)
                    .overlay(RoundedRectangle(cornerRadius: 10).stroke(t.border, lineWidth: 1))
                    .clipShape(RoundedRectangle(cornerRadius: 10))
                }

                DisclosureGroup("Self-hosted server", isExpanded: $showSelfHostDisclosure) {
                    VStack(alignment: .leading, spacing: 8) {
                        HStack(spacing: 8) {
                            TextField("https://qrybase.company.internal", text: $customOrigin)
                                .textFieldStyle(.plain)
                                .font(.system(size: 13, design: .monospaced))
                                .padding(.horizontal, 10)
                                .frame(height: 36)
                                .background(t.canvas)
                                .overlay(RoundedRectangle(cornerRadius: 8).stroke(t.border, lineWidth: 1))
                                .clipShape(RoundedRectangle(cornerRadius: 8))
                            Button("Connect") {
                                let trimmed = customOrigin.trimmingCharacters(in: .whitespacesAndNewlines)
                                guard let normalized = QryBaseAppState.validateServerOrigin(trimmed) else {
                                    originError = "Server URL must use https:// with no path."
                                    return
                                }
                                originError = ""
                                state.cloudOrigin = normalized
                                state.isSelfHosted = (normalized != "https://api.qrybase.dev")
                            }
                            .padding(.horizontal, 12)
                            .frame(height: 36)
                            .background(QryBasePalette.brandEmerald)
                            .foregroundStyle(Color(white: 0.06))
                            .font(.system(size: 13, weight: .semibold))
                            .clipShape(RoundedRectangle(cornerRadius: 8))
                        }
                        if !originError.isEmpty {
                            Text(originError)
                                .font(.system(size: 11.5))
                                .foregroundStyle(Color(hex: 0xE5484D))
                        }
                        if state.isSelfHosted {
                            Button("Reset to QryBase Cloud") {
                                originError = ""
                                customOrigin = "https://api.qrybase.dev"
                                state.cloudOrigin = "https://api.qrybase.dev"
                                state.isSelfHosted = false
                            }
                            .font(.system(size: 12))
                            .foregroundStyle(t.muted)
                        }
                    }
                    .padding(.top, 8)
                }
                .font(.system(size: 12.5, weight: .medium))
                .foregroundStyle(t.muted)

                Spacer()
            }
            .padding(20)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .background(t.panel)
        }
        .sheet(isPresented: $state.showPasswordPromptModal) {
            let conn = state.passwordPromptConnection
            VStack(alignment: .leading, spacing: 14) {
                Text("Authenticate \(conn?.name ?? "Database")")
                    .font(.system(size: 17, weight: .bold))
                    .foregroundStyle(t.text)
                Text("Passwords stay encrypted in memory and on your device.")
                    .font(.system(size: 12.5))
                    .foregroundStyle(t.muted)
                if let conn {
                    Text("\(conn.engine.displayName) · \(conn.host):\(conn.port) · \(conn.username)")
                        .font(.system(size: 11.5, design: .monospaced))
                        .foregroundStyle(conn.environment.accent)
                }
                SecureField("Database Password", text: $mobilePassword)
                    .textFieldStyle(.plain)
                    .padding(.horizontal, 12)
                    .frame(height: 40)
                    .background(t.canvas)
                    .overlay(RoundedRectangle(cornerRadius: 9).stroke(t.border, lineWidth: 1))
                    .clipShape(RoundedRectangle(cornerRadius: 9))
                HStack {
                    Button("Cancel") {
                        mobilePassword = ""
                        state.showPasswordPromptModal = false
                        state.passwordPromptConnection = nil
                    }
                    Spacer()
                    Button("Connect") {
                        guard let target = state.passwordPromptConnection else { return }
                        let pw = mobilePassword
                        mobilePassword = ""
                        state.showPasswordPromptModal = false
                        state.passwordPromptConnection = nil
                        state.openConnection(target, password: pw)
                        if state.activeConnection?.id == target.id && !state.isErrorStatus {
                            preferredColumn = .detail
                        }
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(conn?.environment.accent ?? t.emerald)
                }
            }
            .padding(20)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background(t.panel)
            .onDisappear {
                mobilePassword = ""
            }
        }
        .onDisappear {
            authContext?.invalidate()
            authContext = nil
            authAttemptID = nil
        }
    }
}
