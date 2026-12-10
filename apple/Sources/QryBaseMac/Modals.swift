import QryBaseKit
import SwiftUI

struct SelfHostServerSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var customOrigin: String = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("QryBase Cloud / Self-Host Server")
                .font(.headline)
                .foregroundStyle(QryBasePalette.darkText)

            Text("QryBase defaults to PixelHaven Managed Cloud (api.qrybase.dev). Switch at runtime to any self-hosted qrybase-cloud HTTPS origin with zero binary rebuilds.")
                .font(.system(size: 12))
                .foregroundStyle(QryBasePalette.darkMuted)

            HStack {
                Button("Use QryBase Cloud") {
                    state.cloudOrigin = "https://api.qrybase.dev"
                    state.isSelfHosted = false
                    state.showSelfHostModal = false
                }
                .buttonStyle(NeutralOutlineButtonStyle())
            }

            TextField("https://qrybase.acme.internal", text: $customOrigin)
                .textFieldStyle(.roundedBorder)

            HStack {
                Spacer()
                Button("Cancel") { state.showSelfHostModal = false }
                Button("Connect Self-Hosted") {
                    let trimmed = customOrigin.trimmingCharacters(in: .whitespacesAndNewlines)
                    if !trimmed.isEmpty {
                        state.cloudOrigin = trimmed
                        state.isSelfHosted = true
                        state.showSelfHostModal = false
                    }
                }
                .buttonStyle(.borderedProminent)
                .tint(QryBasePalette.brandEmerald)
            }
        }
        .padding(20)
        .frame(width: 440)
        .background(QryBasePalette.darkPanel)
        .onAppear { customOrigin = state.isSelfHosted ? state.cloudOrigin : "" }
    }
}

struct CommitPreviewSheet: View {
    @ObservedObject var state: QryBaseAppState

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("SQL Preview & Safe Mode Gate")
                .font(.headline)
                .foregroundStyle(QryBasePalette.darkText)

            if let plan = state.previewPlan {
                HStack(spacing: 8) {
                    Image(systemName: "shield.lefthalf.filled")
                        .foregroundStyle(QryBasePalette.brandEmerald)
                    Text("Safe Mode: \(plan.strictest_safe_mode.action.uppercased()) — \(plan.strictest_safe_mode.reason)")
                        .font(.system(size: 11.5))
                        .foregroundStyle(QryBasePalette.darkMuted)
                }

                ScrollView {
                    Text(plan.statements.joined(separator: "\n"))
                        .font(.system(size: 12, design: .monospaced))
                        .foregroundStyle(QryBasePalette.darkText)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(10)
                }
                .frame(height: 180)
                .background(QryBasePalette.darkCanvas)
                .cornerRadius(6)
            }

            HStack {
                Button("Discard All") {
                    state.discardStagedChanges()
                    state.showCommitPreviewModal = false
                }
                Spacer()
                Button("Cancel") { state.showCommitPreviewModal = false }
                Button("Commit Transaction") { state.confirmCommitStaged() }
                    .buttonStyle(.borderedProminent)
                    .tint(state.activeConnection?.environment.accent ?? QryBasePalette.brandEmerald)
            }
        }
        .padding(20)
        .frame(width: 520)
        .background(QryBasePalette.darkPanel)
    }
}

struct OpenDatabaseSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var query: String = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Open database")
                .font(.headline)
                .foregroundStyle(QryBasePalette.darkText)
            TextField("Search for database...", text: $query)
                .textFieldStyle(.roundedBorder)
            List(state.databases.filter { query.isEmpty || $0.localizedCaseInsensitiveContains(query) }, id: \.self) { db in
                HStack {
                    Image(systemName: "cylinder.fill")
                        .foregroundStyle(state.activeConnection?.environment.accent ?? QryBasePalette.brandEmerald)
                    Text(db)
                    Spacer()
                }
                .contentShape(Rectangle())
                .onTapGesture {
                    state.activeDatabase = db
                    state.showOpenDatabaseModal = false
                }
            }
            .frame(height: 180)
            HStack {
                Button("Cancel") { state.showOpenDatabaseModal = false }
                Spacer()
            }
        }
        .padding(18)
        .frame(width: 380)
        .background(QryBasePalette.darkPanel)
    }
}

struct OpenAnythingSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var query: String = ""

    var body: some View {
        let tables = (state.schema?.tables ?? []).filter {
            query.isEmpty || $0.name.localizedCaseInsensitiveContains(query)
        }
        VStack(alignment: .leading, spacing: 12) {
            Text("Open Anything (⌘P)")
                .font(.headline)
                .foregroundStyle(QryBasePalette.darkText)
            TextField("Jump to table, view, or SQL editor...", text: $query)
                .textFieldStyle(.roundedBorder)
            List(tables) { tbl in
                HStack {
                    Image(systemName: "tablecells")
                    Text(tbl.name).font(.system(size: 12, design: .monospaced))
                    Spacer()
                    Text("\(tbl.columns.count) cols").font(.system(size: 11)).foregroundStyle(QryBasePalette.darkMuted)
                }
                .contentShape(Rectangle())
                .onTapGesture {
                    state.openTableTab(tbl.name)
                    state.showOpenAnythingModal = false
                }
            }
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
        .background(QryBasePalette.darkPanel)
    }
}

struct CreateConnectionSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var name = "Local PostgreSQL"
    @State private var host = "127.0.0.1"
    @State private var port = "5432"
    @State private var user = "postgres"
    @State private var password = ""
    @State private var database = "postgres"
    @State private var env: ConnectionEnvironment = .local

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Create PostgreSQL Connection")
                .font(.headline)
                .foregroundStyle(QryBasePalette.darkText)
            TextField("Connection Name", text: $name).textFieldStyle(.roundedBorder)
            HStack {
                TextField("Host", text: $host).textFieldStyle(.roundedBorder)
                TextField("Port", text: $port).textFieldStyle(.roundedBorder).frame(width: 80)
            }
            TextField("Username", text: $user).textFieldStyle(.roundedBorder)
            SecureField("Password (not stored in plaintext)", text: $password).textFieldStyle(.roundedBorder)
            TextField("Database", text: $database).textFieldStyle(.roundedBorder)
            Picker("Environment", selection: $env) {
                ForEach(ConnectionEnvironment.allCases, id: \.self) { e in
                    Text(e.label).tag(e)
                }
            }
            .pickerStyle(.segmented)

            HStack {
                Spacer()
                Button("Cancel") { state.showCreateConnectionModal = false }
                Button("Connect") {
                    let conn = SavedConnectionItem(
                        name: name,
                        engineBadge: "Pg",
                        engineColor: Color(hex: 0x3B82F6),
                        dialect: "postgres",
                        environment: env,
                        subtitle: "\(host):\(port) : \(database)",
                        host: host,
                        port: UInt16(port) ?? 5432,
                        username: user,
                        database: database,
                        sqlitePath: nil,
                        safeMode: env == .production ? "guarded" : "alert"
                    )
                    state.connections.insert(conn, at: 0)
                    state.showCreateConnectionModal = false
                    state.openConnection(conn, password: password)
                }
                .buttonStyle(.borderedProminent)
                .tint(env.accent)
            }
        }
        .padding(20)
        .frame(width: 420)
        .background(QryBasePalette.darkPanel)
    }
}
