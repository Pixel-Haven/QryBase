import AppKit
import QryBaseKit
import SwiftUI
import UniformTypeIdentifiers

/// Compact 2-column Welcome / Connection Manager matching `brand/mockups/ui-welcome-connection-manager.jpg`.
struct WelcomeView: View {
    @ObservedObject var state: QryBaseAppState
    @State private var searchText: String = ""
    @State private var selectedConnID: String? = nil
    @State private var dropHoverGroup: String? = nil

    private var t: QryBaseTheme { state.theme }

    private var filtered: [SavedConnectionItem] {
        let vaultScoped: [SavedConnectionItem]
        if state.selectedVaultFilter == "all" {
            vaultScoped = state.connections
        } else {
            vaultScoped = state.connections.filter { $0.syncScope == state.selectedVaultFilter }
        }
        guard !searchText.trimmingCharacters(in: .whitespaces).isEmpty else {
            return vaultScoped
        }
        return vaultScoped.filter {
            $0.name.localizedCaseInsensitiveContains(searchText)
                || $0.subtitle.localizedCaseInsensitiveContains(searchText)
                || $0.engine.displayName.localizedCaseInsensitiveContains(searchText)
                || $0.syncScopeLabel.localizedCaseInsensitiveContains(searchText)
        }
    }

    var body: some View {
        HStack(spacing: 0) {
            // Left Pane (~36%, pure neutral #1E1E1E / #FFFFFF)
            VStack(spacing: 10) {
                Spacer(minLength: 18)

                // Concept B Isometric Stacked Q glyph emblem
                ZStack {
                    RoundedRectangle(cornerRadius: 18, style: .continuous)
                        .fill(t.isDark ? Color(hex: 0x1A1A1A) : Color(hex: 0xF5F5F5))
                        .overlay(
                            RoundedRectangle(cornerRadius: 18, style: .continuous)
                                .stroke(t.border, lineWidth: 1.5)
                        )
                        .frame(width: 72, height: 72)
                    Image(systemName: "square.3.layers.3d")
                        .font(.system(size: 32, weight: .semibold))
                        .foregroundStyle(QryBasePalette.brandEmerald)
                }

                Text("QryBase")
                    .font(.system(size: 22, weight: .bold))
                    .foregroundStyle(t.text)

                Button {
                    if let url = URL(string: "https://pixelhaven.mv/") {
                        NSWorkspace.shared.open(url)
                    }
                } label: {
                    HStack(spacing: 5) {
                        PixelHavenLogoMark()
                            .frame(width: 14, height: 14)
                        Text("by")
                            .foregroundStyle(t.muted)
                        Text("Pixel Haven")
                            .fontWeight(.semibold)
                            .foregroundStyle(t.text)
                    }
                    .font(.system(size: 11.5))
                    .padding(.horizontal, 9)
                    .padding(.vertical, 3)
                    .background(t.panel)
                    .overlay(Capsule().stroke(t.border, lineWidth: 1))
                    .clipShape(Capsule())
                }
                .buttonStyle(.plain)
                .help("Visit pixelhaven.mv")

                Text("Version \(QryBaseUpdater.currentAppVersion) (build \(QryBaseUpdater.currentAppBuild))")
                    .font(.system(size: 10.5))
                    .foregroundStyle(t.muted)

                if state.isCheckingForUpdates {
                    Button {
                        state.showUpdateModal = true
                    } label: {
                        HStack(spacing: 6) {
                            ProgressView()
                                .controlSize(.mini)
                            Text("Checking for updates…")
                                .font(.system(size: 11, weight: .medium))
                        }
                        .foregroundStyle(t.muted)
                        .padding(.horizontal, 9)
                        .padding(.vertical, 3)
                        .background(t.panel)
                        .overlay(Capsule().stroke(t.border, lineWidth: 1))
                        .clipShape(Capsule())
                    }
                    .buttonStyle(.plain)
                    .help("Checking \(state.cloudOrigin) for software updates…")
                } else if let upd = state.availableUpdate {
                    Button {
                        state.showUpdateModal = true
                    } label: {
                        HStack(spacing: 5) {
                            Image(systemName: "arrow.down.circle.fill")
                                .font(.system(size: 10.5))
                            Text("Update v\(upd.latest_version) ready")
                                .font(.system(size: 11, weight: .semibold))
                        }
                        .foregroundStyle(QryBasePalette.brandEmerald)
                        .padding(.horizontal, 9)
                        .padding(.vertical, 3)
                        .background(QryBasePalette.brandEmerald.opacity(0.14))
                        .overlay(Capsule().stroke(QryBasePalette.brandEmerald.opacity(0.4), lineWidth: 1))
                        .clipShape(Capsule())
                    }
                    .buttonStyle(.plain)
                }

                Text(state.isSelfHosted ? "Self-Hosted (\(state.cloudOrigin))" : "QryBase Cloud (api.qrybase.dev)")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(QryBasePalette.brandEmerald)
                    .lineLimit(1)

                HStack(spacing: 6) {
                    Button {
                        state.showAiSettingsModal = true
                    } label: {
                        Label("AI Settings", systemImage: "sparkles")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                    .help("AI Assistant Settings (OpenAI, Gemini, Claude, Ollama)")
                }

                HStack(spacing: 8) {
                    Text("Open Source · Apache-2.0")
                        .font(.system(size: 10.5))
                        .foregroundStyle(QryBasePalette.brandEmerald.opacity(0.9))
                    Button {
                        state.showUpdateModal = true
                    } label: {
                        if state.isCheckingForUpdates {
                            ProgressView()
                                .controlSize(.mini)
                                .scaleEffect(0.75)
                                .frame(width: 12, height: 12)
                        } else {
                            Image(systemName: "arrow.down.circle")
                                .font(.system(size: 11))
                                .foregroundStyle(state.availableUpdate != nil ? QryBasePalette.brandEmerald : t.muted)
                        }
                    }
                    .buttonStyle(.plain)
                    .help(state.isCheckingForUpdates ? "Checking for updates…" : "Check for Software Updates")
                    Button {
                        state.isDarkMode.toggle()
                    } label: {
                        Image(systemName: state.isDarkMode ? "sun.max" : "moon")
                            .font(.system(size: 11))
                            .foregroundStyle(t.muted)
                    }
                    .buttonStyle(.plain)
                    .help("Toggle Dark / Light Theme")
                }

                Spacer(minLength: 8)

                VStack(spacing: 6) {
                    Button {
                        state.showImportModal = true
                    } label: {
                        Label("Import Connections", systemImage: "square.and.arrow.down")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                    .help("Import from TablePlus, Redpanda, Lenses.io, Kafka .properties, or URL")

                    HStack(spacing: 6) {
                        Button {
                            performBackupDatabase()
                        } label: {
                            Label("Backup", systemImage: "externaldrive.badge.plus")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(NeutralOutlineButtonStyle(theme: t))

                        Button {
                            performRestoreDatabase()
                        } label: {
                            Label("Restore", systemImage: "clock.arrow.circlepath")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                    }

                    Button {
                        state.editingConnection = nil
                        state.showEnginePickerModal = true
                    } label: {
                        Label("Create Connection", systemImage: "powerplug")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                }

                Divider().overlay(t.border).padding(.vertical, 2)

                // Always-displayed bottom Team/Org Switcher + User / Sign In / Sign Up Panel
                QryBaseSidebarAccountFooter(state: state)
            }
            .padding(16)
            .frame(width: 262)
            .frame(maxHeight: .infinity)
            .background(t.canvas)

            Rectangle()
                .fill(t.border)
                .frame(width: 1)

            // Right Pane (~64%, pure neutral #1A1A1A / #F5F5F5)
            VStack(spacing: 0) {
                HStack(spacing: 8) {
                    Button {
                        state.editingConnection = nil
                        state.showEnginePickerModal = true
                    } label: {
                        Image(systemName: "plus")
                            .frame(width: 22, height: 22)
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                    .help("New Connection")

                    Button {
                        state.showNewGroupModal = true
                    } label: {
                        Image(systemName: "folder.badge.plus")
                            .frame(width: 22, height: 22)
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                    .help("New Connection Group")

                    HStack(spacing: 6) {
                        Image(systemName: "magnifyingglass")
                            .foregroundStyle(t.muted)
                            .font(.system(size: 12))
                        TextField("Search for connection...", text: $searchText)
                            .textFieldStyle(.plain)
                            .font(.system(size: 12))
                            .foregroundStyle(t.text)
                    }
                    .padding(.horizontal, 10)
                    .frame(height: 28)
                    .background(t.panel)
                    .overlay(
                        Capsule()
                            .stroke(t.border, lineWidth: 1)
                    )
                    .clipShape(Capsule())

                    if state.cloudSignedIn {
                        Button {
                            Task { await state.syncAllVaultsAsync() }
                        } label: {
                            if state.isSyncingCloud {
                                ProgressView()
                                    .controlSize(.mini)
                                    .frame(width: 22, height: 22)
                            } else {
                                Image(systemName: "arrow.triangle.2.circlepath")
                                    .frame(width: 22, height: 22)
                            }
                        }
                        .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                        .help("Sync Personal, Organization & Team E2EE Vaults")
                        .disabled(state.isSyncingCloud)
                    }
                }
                .padding(.top, 12)
                .padding(.horizontal, 12)
                .padding(.bottom, 10)

                // Prominent Workspace / Organization / Team Switcher Bar
                HStack(spacing: 8) {
                    Menu {
                        Button {
                            state.selectedVaultFilter = "all"
                        } label: {
                            Label(
                                state.selectedVaultFilter == "all" ? "✓ All Vaults" : "All Vaults",
                                systemImage: "square.stack.3d.up"
                            )
                        }

                        Button {
                            state.selectedVaultFilter = "personal"
                        } label: {
                            Label(
                                state.selectedVaultFilter == "personal" ? "✓ Personal Vault" : "Personal Vault",
                                systemImage: "person.crop.circle"
                            )
                        }

                        if !state.cloudOrganizations.isEmpty {
                            Divider()
                            Section("Organizations") {
                                ForEach(state.cloudOrganizations) { org in
                                    let scope = org.sync_scope
                                    Button {
                                        state.selectedVaultFilter = scope
                                    } label: {
                                        Label(
                                            state.selectedVaultFilter == scope ? "✓ \(org.name) (\(org.role))" : "\(org.name) (\(org.role))",
                                            systemImage: "building.2"
                                        )
                                    }
                                }
                            }
                        }

                        if !state.cloudTeams.isEmpty {
                            Divider()
                            Section("Teams") {
                                ForEach(state.cloudTeams) { team in
                                    let scope = team.syncScope
                                    Button {
                                        state.selectedVaultFilter = scope
                                    } label: {
                                        Label(
                                            state.selectedVaultFilter == scope ? "✓ \(team.name)" : team.name,
                                            systemImage: "person.3"
                                        )
                                    }
                                }
                            }
                        }

                        Divider()
                        if state.cloudSignedIn {
                            Button {
                                Task { await state.refreshCloudWorkspaceAsync() }
                            } label: {
                                Label("Refresh Orgs & Teams", systemImage: "arrow.triangle.2.circlepath")
                            }
                        }
                        Button {
                            state.showSelfHostModal = true
                        } label: {
                            Label(
                                state.cloudSignedIn ? "Manage Organizations & Teams…" : "Sign In for Org & Team Vaults…",
                                systemImage: "slider.horizontal.3"
                            )
                        }
                    } label: {
                        HStack(spacing: 6) {
                            Image(systemName: activeWorkspaceIcon)
                                .font(.system(size: 11.5, weight: .semibold))
                                .foregroundStyle(QryBasePalette.brandEmerald)
                            Text(activeWorkspaceLabel)
                                .font(.system(size: 12, weight: .semibold))
                                .foregroundStyle(t.text)
                                .lineLimit(1)
                            Image(systemName: "chevron.up.chevron.down")
                                .font(.system(size: 9.5, weight: .semibold))
                                .foregroundStyle(t.muted)
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 5)
                        .background(t.panel)
                        .overlay(
                            RoundedRectangle(cornerRadius: 7)
                                .stroke(t.border, lineWidth: 1)
                        )
                        .clipShape(RoundedRectangle(cornerRadius: 7))
                    }
                    .menuStyle(.borderlessButton)
                    .fixedSize()
                    .help("Switch between Personal, Organization, and Team vaults")

                    Text("\(filtered.count) connection\(filtered.count == 1 ? "" : "s")")
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(t.muted)

                    Spacer()

                    if !state.cloudIncomingInvitations.isEmpty {
                        Button {
                            state.showSelfHostModal = true
                        } label: {
                            Text("\(state.cloudIncomingInvitations.count) invite\(state.cloudIncomingInvitations.count == 1 ? "" : "s")")
                                .font(.system(size: 10.5, weight: .semibold))
                                .foregroundStyle(QryBasePalette.brandEmerald)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 3)
                                .background(QryBasePalette.brandEmerald.opacity(0.14))
                                .overlay(Capsule().stroke(QryBasePalette.brandEmerald.opacity(0.38), lineWidth: 1))
                                .clipShape(Capsule())
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 12)
                .padding(.bottom, 8)

                Rectangle().fill(t.border).frame(height: 1)

                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 14) {
                        // Custom User Connection Groups (drag & drop target; hold ⌃ Control to duplicate into group)
                        ForEach(state.connectionGroups, id: \.self) { groupTitle in
                            let groupItems = filtered.filter { $0.groupName == groupTitle }
                            let isDropTarget = dropHoverGroup == groupTitle
                            VStack(alignment: .leading, spacing: 4) {
                                HStack(spacing: 6) {
                                    Image(systemName: "folder.fill")
                                        .font(.system(size: 10.5))
                                        .foregroundStyle(QryBasePalette.brandEmerald)
                                    Text(groupTitle.uppercased())
                                        .font(.system(size: 10.5, weight: .semibold))
                                        .foregroundStyle(t.text)
                                    Text("\(groupItems.count)")
                                        .font(.system(size: 10, design: .monospaced))
                                        .foregroundStyle(t.muted)
                                    Spacer()
                                    Button {
                                        state.removeConnectionGroup(groupTitle)
                                    } label: {
                                        Image(systemName: "xmark")
                                            .font(.system(size: 9))
                                            .foregroundStyle(t.muted)
                                    }
                                    .buttonStyle(.plain)
                                    .help("Remove Group (keeps connections)")
                                }
                                .padding(.horizontal, 12)

                                if groupItems.isEmpty {
                                    Text("Drop a connection here (hold ⌃ Control while dropping to duplicate)")
                                        .font(.system(size: 11))
                                        .foregroundStyle(t.muted)
                                        .padding(.horizontal, 12)
                                        .padding(.vertical, 8)
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                } else {
                                    ForEach(groupItems) { conn in
                                        connectionRow(for: conn)
                                    }
                                }
                            }
                            .padding(.vertical, 4)
                            .background(
                                RoundedRectangle(cornerRadius: 8, style: .continuous)
                                    .fill(isDropTarget ? QryBasePalette.brandEmerald.opacity(0.10) : Color.clear)
                            )
                            .overlay(
                                RoundedRectangle(cornerRadius: 8, style: .continuous)
                                    .stroke(isDropTarget ? QryBasePalette.brandEmerald : Color.clear, lineWidth: 1.5)
                            )
                            .padding(.horizontal, 4)
                            .dropDestination(for: String.self) { items, _ in
                                let dup = NSEvent.modifierFlags.contains(.control) || NSEvent.modifierFlags.contains(.option)
                                for connId in items {
                                    state.moveOrDuplicateConnection(id: connId, toGroup: groupTitle, duplicate: dup)
                                }
                                return !items.isEmpty
                            } isTargeted: { targeted in
                                dropHoverGroup = targeted ? groupTitle : (dropHoverGroup == groupTitle ? nil : dropHoverGroup)
                            }
                            .contextMenu {
                                Button("Remove Group") {
                                    state.removeConnectionGroup(groupTitle)
                                }
                            }
                        }

                        // Ungrouped Connections grouped by Environment (drop here to ungroup)
                        ForEach(ConnectionEnvironment.allCases, id: \.self) { env in
                            let group = filtered.filter { $0.groupName.isEmpty && $0.environment == env }
                            if !group.isEmpty {
                                VStack(alignment: .leading, spacing: 4) {
                                    HStack(spacing: 6) {
                                        Image(systemName: "chevron.down")
                                            .font(.system(size: 9, weight: .semibold))
                                            .foregroundStyle(t.muted)
                                        Circle()
                                            .fill(env.accent)
                                            .frame(width: 7, height: 7)
                                        Text(env.label)
                                            .font(.system(size: 10.5, weight: .semibold))
                                            .foregroundStyle(t.muted)
                                    }
                                    .padding(.horizontal, 12)

                                    ForEach(group) { conn in
                                        connectionRow(for: conn)
                                    }
                                }
                                .dropDestination(for: String.self) { items, _ in
                                    let dup = NSEvent.modifierFlags.contains(.control) || NSEvent.modifierFlags.contains(.option)
                                    for connId in items {
                                        state.moveOrDuplicateConnection(id: connId, toGroup: "", duplicate: dup)
                                    }
                                    return !items.isEmpty
                                }
                            }
                        }
                    }
                    .padding(.vertical, 10)
                    .frame(maxWidth: .infinity, minHeight: 360, alignment: .topLeading)
                }
                .contextMenu {
                    Button {
                        state.editingConnection = nil
                        state.showEnginePickerModal = true
                    } label: {
                        Label("New Connection…", systemImage: "plus")
                    }
                    Button {
                        state.showNewGroupModal = true
                    } label: {
                        Label("New Connection Group…", systemImage: "folder.badge.plus")
                    }
                    Button {
                        state.showImportModal = true
                    } label: {
                        Label("Import Connections…", systemImage: "square.and.arrow.down")
                    }
                    if state.cloudSignedIn {
                        Divider()
                        Button {
                            Task { await state.syncAllVaultsAsync() }
                        } label: {
                            Label("Sync All Vaults", systemImage: "arrow.triangle.2.circlepath")
                        }
                    }
                }

                if state.isBusy || !state.statusMessage.isEmpty {
                    Rectangle().fill(t.border).frame(height: 1)
                    HStack(spacing: 6) {
                        if state.isBusy {
                            ProgressView()
                                .controlSize(.mini)
                            Text(state.backgroundActivityLabel.isEmpty ? "Working…" : state.backgroundActivityLabel)
                                .font(.system(size: 11, design: .monospaced))
                                .foregroundStyle(t.muted)
                                .lineLimit(1)
                        } else {
                            Image(systemName: state.isErrorStatus ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
                                .font(.system(size: 11))
                                .foregroundStyle(state.isErrorStatus ? Color(hex: 0xE5484D) : QryBasePalette.brandEmerald)
                            Text(state.statusMessage)
                                .font(.system(size: 11, design: .monospaced))
                                .foregroundStyle(state.isErrorStatus ? Color(hex: 0xE5484D) : t.muted)
                                .lineLimit(2)
                        }
                        Spacer()
                        if !state.isBusy {
                            Button {
                                state.statusMessage = ""
                            } label: {
                                Image(systemName: "xmark")
                                    .font(.system(size: 10))
                                    .foregroundStyle(t.muted)
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 7)
                    .background(t.toolbar)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(t.welcomeRight)
        }
        .ignoresSafeArea(.all, edges: .top)
        .frame(minWidth: 720, minHeight: 500)
    }

    @ViewBuilder
    private func connectionRow(for conn: SavedConnectionItem) -> some View {
        ConnectionRowView(
            conn: conn,
            theme: t,
            isSelected: selectedConnID == conn.id,
            onSelect: { selectedConnID = conn.id },
            onInspect: {
                state.inspectingConnection = conn
                state.showConnectionDetailsModal = true
            },
            onOpen: {
                Task { await state.openConnectionAsync(conn) }
            },
            onOpenWithPassword: {
                state.passwordPromptConnection = conn
                state.showPasswordPromptModal = true
            },
            onEdit: {
                state.editingConnection = conn
                state.showCreateConnectionModal = true
            },
            onDuplicate: {
                let copy = state.duplicateConnection(conn)
                selectedConnID = copy.id
            },
            onDelete: { state.deleteConnection(id: conn.id) }
        )
        .draggable(conn.id)
    }

    private var activeWorkspaceLabel: String {
        if state.selectedVaultFilter == "all" {
            return "All Vaults"
        }
        if state.selectedVaultFilter == "personal" {
            return "Personal"
        }
        if let org = state.cloudOrganizations.first(where: { $0.sync_scope == state.selectedVaultFilter }) {
            return org.name
        }
        if let team = state.cloudTeams.first(where: { $0.syncScope == state.selectedVaultFilter }) {
            return team.name
        }
        if let found = state.availableSyncVaults.first(where: { $0.scope == state.selectedVaultFilter }) {
            return found.label
        }
        return "All Vaults"
    }

    private var activeWorkspaceIcon: String {
        if state.selectedVaultFilter == "all" { return "square.stack.3d.up" }
        if state.selectedVaultFilter == "personal" { return "person.crop.circle" }
        if state.selectedVaultFilter.hasPrefix("org:") { return "building.2" }
        if state.selectedVaultFilter.hasPrefix("team:") { return "person.3" }
        return "square.stack.3d.up"
    }

    private func performBackupDatabase() {
        let target = state.connections.first(where: { $0.id == selectedConnID }) ?? state.connections.first
        guard let conn = target else {
            state.setError("No connection selected to back up.")
            return
        }
        var backupPassword = ""
        if conn.engine.driverFamily == .postgres || conn.engine.driverFamily == .mysql {
            let storedPw = conn.savePasswordInKeychain && !conn.promptPasswordOnConnect
                ? state.loadKeychainPassword(for: conn.id)
                : ""
            if !storedPw.isEmpty {
                backupPassword = storedPw
            } else {
                let alert = NSAlert()
                alert.messageText = "Authenticate Backup for \(conn.name)"
                alert.informativeText = "Enter password for \(conn.username)@\(conn.host):\(conn.port)/\(conn.database) (leave blank if passwordless)."
                alert.addButton(withTitle: "Continue")
                alert.addButton(withTitle: "Cancel")
                let pwField = NSSecureTextField(frame: NSRect(x: 0, y: 0, width: 260, height: 24))
                alert.accessoryView = pwField
                guard alert.runModal() == .alertFirstButtonReturn else { return }
                backupPassword = pwField.stringValue
                pwField.stringValue = ""
            }
        }
        let panel = NSSavePanel()
        panel.title = "Backup \(conn.name) to SQL Dump"
        panel.nameFieldStringValue = "\(conn.database)-backup.sql"
        panel.allowedContentTypes = [UTType(filenameExtension: "sql") ?? .plainText]
        if panel.runModal() == .OK, let url = panel.url {
            let pw = backupPassword
            Task {
                do {
                    let dump = try await state.generateSQLBackupAsync(for: conn, password: pw)
                    try dump.write(to: url, atomically: true, encoding: .utf8)
                    state.setStatus("Backed up \(conn.name) to \(url.lastPathComponent)")
                } catch {
                    state.setError("Backup failed: \(error.localizedDescription)")
                }
            }
        }
    }

    private func performRestoreDatabase() {
        let panel = NSOpenPanel()
        panel.title = "Restore SQLite Database or Execute SQL Backup"
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        if panel.runModal() == .OK, let url = panel.url {
            let ext = url.pathExtension.lowercased()
            if ext == "sql" {
                Task {
                    do {
                        let script = try String(contentsOf: url, encoding: .utf8)
                        let restoredConn = SavedConnectionItem(
                            name: "Restored (\(url.deletingPathExtension().lastPathComponent))",
                            engine: .sqlite,
                            environment: .local,
                            subtitle: ":memory: (restored from \(url.lastPathComponent))",
                            database: url.deletingPathExtension().lastPathComponent,
                            sqlitePath: ":memory:",
                            safeMode: "off"
                        )
                        await state.openConnectionAsync(restoredConn, seedDemoIfMemory: false)
                        state.sqlText = script
                        await state.runCurrentSQLAsync(bypassSafeMode: true)
                        if state.isErrorStatus {
                            return
                        }
                        if let firstTbl = state.schema?.tables.first?.name {
                            await state.openTableTabAsync(firstTbl)
                        }
                        state.setStatus("Restored SQL backup from \(url.lastPathComponent)")
                    } catch {
                        state.setError("Restore failed: \(error.localizedDescription)")
                    }
                }
            } else {
                let fileConn = SavedConnectionItem(
                    name: url.deletingPathExtension().lastPathComponent,
                    engine: .sqlite,
                    environment: .local,
                    subtitle: url.path,
                    database: url.deletingPathExtension().lastPathComponent,
                    sqlitePath: url.path,
                    safeMode: "off"
                )
                state.addConnection(fileConn)
                Task { await state.openConnectionAsync(fileConn) }
            }
        }
    }
}

private struct ConnectionRowView: View {
    let conn: SavedConnectionItem
    let theme: QryBaseTheme
    let isSelected: Bool
    let onSelect: () -> Void
    let onInspect: () -> Void
    let onOpen: () -> Void
    let onOpenWithPassword: () -> Void
    let onEdit: () -> Void
    let onDuplicate: () -> Void
    let onDelete: () -> Void
    @State private var isHovered = false

    private func iconAction(
        _ systemName: String,
        help: String,
        tint: Color? = nil,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            Image(systemName: systemName)
                .font(.system(size: 11.5, weight: .medium))
                .foregroundStyle(tint ?? theme.muted)
                .frame(width: 26, height: 26)
                .background(theme.panel)
                .overlay(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .stroke(theme.border, lineWidth: 1)
                )
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
        }
        .buttonStyle(.plain)
        .focusEffectDisabled()
        .help(help)
    }

    var body: some View {
        HStack(spacing: 12) {
            ZStack {
                Circle()
                    .fill(conn.engineColor)
                    .frame(width: 30, height: 30)
                Text(conn.engineBadge)
                    .font(.system(size: 12, weight: .bold))
                    .foregroundStyle(.white)
            }
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 5) {
                    Text(conn.name)
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(theme.text)
                        .lineLimit(1)
                    Text("(\(conn.environment.rawValue))")
                        .font(.system(size: 11.5))
                        .foregroundStyle(conn.environment.accent)
                    if conn.syncScope != "personal" {
                        Text(conn.syncScope.hasPrefix("org:") ? "ORG · \(conn.syncScopeLabel.replacingOccurrences(of: "Org: ", with: ""))" : "TEAM · \(conn.syncScopeLabel.replacingOccurrences(of: "Team: ", with: ""))")
                            .font(.system(size: 9.5, weight: .semibold, design: .monospaced))
                            .foregroundStyle(QryBasePalette.brandEmerald)
                            .padding(.horizontal, 5)
                            .padding(.vertical, 1.5)
                            .background(QryBasePalette.brandEmerald.opacity(0.12))
                            .overlay(Capsule().stroke(QryBasePalette.brandEmerald.opacity(0.35), lineWidth: 1))
                            .clipShape(Capsule())
                    }
                }
                Text(conn.subtitle)
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(theme.muted)
                    .lineLimit(1)
            }
            Spacer(minLength: 8)
            HStack(spacing: 5) {
                iconAction("info.circle", help: "View Connection Details", action: onInspect)
                iconAction("slider.horizontal.3", help: "Edit Connection Settings", action: onEdit)
                iconAction("plus.square.on.square", help: "Duplicate Connection", action: onDuplicate)
                iconAction("trash", help: "Delete Connection", tint: Color(hex: 0xE5484D), action: onDelete)
                Button(action: onOpen) {
                    Image(systemName: "play.fill")
                        .font(.system(size: 10.5, weight: .semibold))
                        .foregroundStyle(Color(hex: 0x0D0D0D))
                        .frame(width: 28, height: 26)
                        .background(QryBasePalette.brandEmerald)
                        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                }
                .buttonStyle(.plain)
                .focusEffectDisabled()
                .help("Connect to \(conn.name)")
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 7)
        .background((isHovered || isSelected) ? theme.hover : Color.clear)
        .contentShape(Rectangle())
        .onTapGesture { onSelect() }
        .contextMenu {
            Button("Connect") { onOpen() }
            if conn.engine.driverFamily == .postgres || conn.engine.driverFamily == .mysql || conn.engine.driverFamily == .redis || conn.engine.driverFamily == .kafka {
                Button("Connect with Password…") { onOpenWithPassword() }
            }
            Divider()
            Button("View Details…") { onInspect() }
            Button("Edit Connection…") { onEdit() }
            Button("Duplicate Connection") { onDuplicate() }
            Divider()
            Button("Delete Connection", role: .destructive) { onDelete() }
        }
        .onHover { isHovered = $0 }
    }
}

struct ConnectionDetailsSheet: View {
    @ObservedObject var state: QryBaseAppState
    @State private var revealPassword = false

    private var t: QryBaseTheme { state.theme }

    private var conn: SavedConnectionItem? {
        guard let target = state.inspectingConnection else { return nil }
        return state.connections.first(where: { $0.id == target.id }) ?? target
    }

    private func detailRow(_ label: String, _ value: String, mono: Bool = true) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(label)
                .font(.system(size: 11.5, weight: .medium))
                .foregroundStyle(t.muted)
                .frame(width: 118, alignment: .leading)
            Text(value)
                .font(.system(size: 12, design: mono ? .monospaced : .default))
                .foregroundStyle(t.text)
                .textSelection(.enabled)
                .lineLimit(2)
            Spacer()
        }
        .padding(.vertical, 5)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            if let conn {
                let savedPw = conn.savePasswordInKeychain && !conn.promptPasswordOnConnect
                    ? state.loadKeychainPassword(for: conn.id)
                    : ""

                HStack(spacing: 12) {
                    ZStack {
                        Circle()
                            .fill(conn.engineColor)
                            .frame(width: 38, height: 38)
                        Text(conn.engineBadge)
                            .font(.system(size: 14, weight: .bold))
                            .foregroundStyle(.white)
                    }
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 8) {
                            Text(conn.name)
                                .font(.system(size: 16, weight: .bold))
                                .foregroundStyle(t.text)
                            Text(conn.environment.rawValue.uppercased())
                                .font(.system(size: 9.5, weight: .bold, design: .monospaced))
                                .foregroundStyle(conn.environment.accent)
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2)
                                .background(conn.environment.accent.opacity(0.14))
                                .overlay(Capsule().stroke(conn.environment.accent.opacity(0.4), lineWidth: 1))
                                .clipShape(Capsule())
                        }
                        Text("\(conn.engine.displayName) · \(conn.syncScopeLabel)")
                            .font(.system(size: 11.5))
                            .foregroundStyle(t.muted)
                    }
                    Spacer()
                    QBModalCloseButton(theme: t) {
                        state.showConnectionDetailsModal = false
                        state.inspectingConnection = nil
                    }
                }

                VStack(alignment: .leading, spacing: 0) {
                    if conn.engine.isFileBased {
                        detailRow("File Path", conn.sqlitePath ?? ":memory:")
                    } else {
                        detailRow("Host & Port", "\(conn.host):\(conn.port)")
                        detailRow("Database", conn.database.isEmpty ? "—" : conn.database)
                        detailRow("Username", conn.username.isEmpty ? "—" : conn.username)
                    }
                    Divider().overlay(t.border)
                    detailRow("SSL / TLS Mode", conn.tlsMode.uppercased())
                    if conn.engine == .kafka {
                        detailRow("SASL Mechanism", conn.saslMechanism.uppercased())
                    }
                    if conn.sshEnabled {
                        detailRow("SSH Tunnel", "\(conn.sshUser)@\(conn.sshHost):\(conn.sshPort)")
                    }
                    Divider().overlay(t.border)
                    detailRow("Safe Mode", conn.safeMode.uppercased())
                    detailRow("Access Mode", conn.readOnly ? "Read-Only" : "Read / Write")
                    detailRow("Vault Scope", conn.syncScopeLabel, mono: false)
                    if !conn.groupName.isEmpty {
                        detailRow("Group", conn.groupName, mono: false)
                    }
                    Divider().overlay(t.border)
                    HStack(alignment: .center, spacing: 12) {
                        Text("Stored Secret")
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(t.muted)
                            .frame(width: 118, alignment: .leading)
                        if savedPw.isEmpty {
                            Text(conn.promptPasswordOnConnect ? "Prompt on connect" : "None stored")
                                .font(.system(size: 12, design: .monospaced))
                                .foregroundStyle(t.muted)
                        } else {
                            Text(revealPassword ? savedPw : "••••••••••••  (AES-256-GCM secrets.qbvault)")
                                .font(.system(size: 12, design: .monospaced))
                                .foregroundStyle(QryBasePalette.brandEmerald)
                                .textSelection(.enabled)
                                .lineLimit(1)
                            Spacer()
                            Button {
                                revealPassword.toggle()
                            } label: {
                                Image(systemName: revealPassword ? "eye.slash" : "eye")
                                    .font(.system(size: 11))
                                    .foregroundStyle(t.muted)
                            }
                            .buttonStyle(.plain)
                            .help(revealPassword ? "Hide Secret" : "Reveal Secret")
                            Button {
                                NSPasteboard.general.clearContents()
                                NSPasteboard.general.setString(savedPw, forType: .string)
                                state.setStatus("Copied secret for \(conn.name) to clipboard")
                            } label: {
                                Image(systemName: "doc.on.doc")
                                    .font(.system(size: 11))
                                    .foregroundStyle(t.muted)
                            }
                            .buttonStyle(.plain)
                            .help("Copy Secret")
                        }
                        if savedPw.isEmpty { Spacer() }
                    }
                    .padding(.vertical, 5)
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .background(t.canvas)
                .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(t.border, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))

                HStack(spacing: 8) {
                    Button {
                        let id = conn.id
                        state.showConnectionDetailsModal = false
                        state.inspectingConnection = nil
                        state.deleteConnection(id: id)
                    } label: {
                        Label("Delete", systemImage: "trash")
                            .foregroundStyle(Color(hex: 0xE5484D))
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                    .help("Delete Connection")

                    Button {
                        _ = state.duplicateConnection(conn)
                        state.showConnectionDetailsModal = false
                        state.inspectingConnection = nil
                    } label: {
                        Label("Duplicate", systemImage: "plus.square.on.square")
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))

                    Spacer()

                    Button {
                        state.showConnectionDetailsModal = false
                        state.inspectingConnection = nil
                        state.editingConnection = conn
                        state.showCreateConnectionModal = true
                    } label: {
                        Label("Edit", systemImage: "slider.horizontal.3")
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))

                    Button {
                        state.showConnectionDetailsModal = false
                        state.inspectingConnection = nil
                        Task { await state.openConnectionAsync(conn) }
                    } label: {
                        Label("Connect", systemImage: "play.fill")
                    }
                    .buttonStyle(QBPrimaryEmeraldButtonStyle())
                }
            } else {
                Text("Connection not found.")
                    .foregroundStyle(t.muted)
            }
        }
        .padding(18)
        .frame(width: 500)
        .background(t.panel)
    }
}

struct NeutralOutlineButtonStyle: ButtonStyle {
    var theme: QryBaseTheme = .dark

    func makeBody(configuration: Configuration) -> some View {
        NeutralOutlineBody(configuration: configuration, theme: theme)
    }

    private struct NeutralOutlineBody: View {
        let configuration: Configuration
        let theme: QryBaseTheme
        @State private var isHovered = false

        var body: some View {
            configuration.label
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(theme.text)
                .padding(.horizontal, 11)
                .padding(.vertical, 6)
                .background(
                    configuration.isPressed
                        ? theme.hover
                        : (isHovered ? theme.hover.opacity(0.85) : theme.panel)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .stroke(isHovered ? theme.muted.opacity(0.6) : theme.border, lineWidth: 1)
                )
                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                .onHover { isHovered = $0 }
                .focusEffectDisabled()
        }
    }
}

struct QBPrimaryEmeraldButtonStyle: ButtonStyle {
    var accent: Color = QryBasePalette.brandEmerald
    var foreground: Color = Color(red: 0x0D / 255.0, green: 0x0D / 255.0, blue: 0x0D / 255.0)

    func makeBody(configuration: Configuration) -> some View {
        QBPrimaryBody(configuration: configuration, accent: accent, foreground: foreground)
    }

    private struct QBPrimaryBody: View {
        let configuration: Configuration
        let accent: Color
        let foreground: Color
        @State private var isHovered = false

        var body: some View {
            configuration.label
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(foreground)
                .padding(.horizontal, 13)
                .padding(.vertical, 6)
                .background(accent.opacity(configuration.isPressed ? 0.80 : (isHovered ? 0.92 : 1.0)))
                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                .onHover { isHovered = $0 }
                .focusEffectDisabled()
        }
    }
}

struct QBModalCloseButton: View {
    let theme: QryBaseTheme
    let action: () -> Void
    @State private var isHovered = false

    var body: some View {
        Button(action: action) {
            Image(systemName: "xmark")
                .font(.system(size: 10.5, weight: .semibold))
                .foregroundStyle(isHovered ? theme.text : theme.muted)
                .frame(width: 26, height: 26)
                .background(isHovered ? theme.hover : theme.toolbar.opacity(0.85))
                .overlay(Circle().stroke(theme.border.opacity(isHovered ? 0.95 : 0.6), lineWidth: 1))
                .clipShape(Circle())
        }
        .buttonStyle(.plain)
        .focusEffectDisabled()
        .keyboardShortcut(.cancelAction)
        .onHover { isHovered = $0 }
        .help("Close (Esc)")
    }
}

struct QBGoogleLogoMark: View {
    var size: CGFloat = 15

    var body: some View {
        Canvas { ctx, canvasSize in
            let s = min(canvasSize.width, canvasSize.height) / 24.0
            let ox = (canvasSize.width - 24 * s) / 2
            let oy = (canvasSize.height - 24 * s) / 2
            let cx = ox + 12 * s
            let cy = oy + 12 * s
            let radius = 8.4 * s
            let strokeW = 3.7 * s

            func arc(_ startDeg: Double, _ endDeg: Double, color: Color) {
                var p = Path()
                p.addArc(
                    center: CGPoint(x: cx, y: cy),
                    radius: radius,
                    startAngle: .degrees(startDeg),
                    endAngle: .degrees(endDeg),
                    clockwise: false
                )
                ctx.stroke(p, with: .color(color), style: StrokeStyle(lineWidth: strokeW, lineCap: .butt))
            }

            arc(-42, 42, color: Color(red: 0.259, green: 0.522, blue: 0.957))
            arc(42, 152, color: Color(red: 0.204, green: 0.659, blue: 0.325))
            arc(152, 215, color: Color(red: 0.984, green: 0.737, blue: 0.020))
            arc(215, 318, color: Color(red: 0.918, green: 0.263, blue: 0.208))

            var bar = Path()
            bar.addRect(CGRect(x: cx, y: cy - strokeW * 0.48, width: radius + strokeW * 0.48, height: strokeW * 0.96))
            ctx.fill(bar, with: .color(Color(red: 0.259, green: 0.522, blue: 0.957)))
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

struct QryBaseAppMark: View {
    var size: CGFloat = 46

    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: size * 0.26, style: .continuous)
                .fill(
                    LinearGradient(
                        colors: [Color(white: 0.16), Color(white: 0.10)],
                        startPoint: .topLeading,
                        endPoint: .bottomTrailing
                    )
                )
                .overlay(
                    RoundedRectangle(cornerRadius: size * 0.26, style: .continuous)
                        .stroke(QryBasePalette.brandEmerald.opacity(0.45), lineWidth: 1.2)
                )
                .shadow(color: QryBasePalette.brandEmerald.opacity(0.18), radius: 10, y: 3)
            Image(systemName: "cylinder.split.1x2.fill")
                .font(.system(size: size * 0.42, weight: .semibold))
                .foregroundStyle(QryBasePalette.brandEmerald)
        }
        .frame(width: size, height: size)
    }
}

struct QBSelectMenu<MenuContent: View>: View {
    let title: String
    var icon: String? = nil
    let theme: QryBaseTheme
    var width: CGFloat? = nil
    var height: CGFloat = 30
    @ViewBuilder let menuContent: () -> MenuContent
    @State private var isHovered = false

    var body: some View {
        Menu {
            menuContent()
        } label: {
            HStack(spacing: 5) {
                if let icon {
                    Image(systemName: icon)
                        .font(.system(size: 10.5))
                        .foregroundStyle(theme.muted)
                }
                Text(title)
                    .font(.system(size: 11.5, weight: .medium))
                    .foregroundStyle(theme.text)
                    .lineLimit(1)
                Spacer(minLength: 4)
                Image(systemName: "chevron.up.chevron.down")
                    .font(.system(size: 8.5, weight: .semibold))
                    .foregroundStyle(theme.muted)
            }
            .padding(.horizontal, 9)
            .frame(height: height)
            .frame(maxWidth: width == nil ? .infinity : width)
            .background(isHovered ? theme.hover : theme.canvas)
            .overlay(
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .stroke(isHovered ? theme.muted.opacity(0.6) : theme.border, lineWidth: 1)
            )
            .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
        }
        .menuStyle(.borderlessButton)
        .menuIndicator(.hidden)
        .focusEffectDisabled()
        .frame(width: width)
        .onHover { isHovered = $0 }
    }
}

struct QBTextInputField: View {
    let placeholder: String
    @Binding var text: String
    var icon: String? = nil
    var isSecure: Bool = false
    var mono: Bool = false
    var disabled: Bool = false
    let theme: QryBaseTheme
    var onSubmit: (() -> Void)? = nil
    @FocusState private var isFocused: Bool

    var body: some View {
        HStack(spacing: 8) {
            if let icon {
                Image(systemName: icon)
                    .font(.system(size: 11.5))
                    .foregroundStyle(isFocused ? QryBasePalette.brandEmerald : theme.muted)
            }
            Group {
                if isSecure {
                    SecureField(placeholder, text: $text)
                } else {
                    TextField(placeholder, text: $text)
                }
            }
            .textFieldStyle(.plain)
            .font(.system(size: 12.5, design: mono ? .monospaced : .default))
            .foregroundStyle(disabled ? theme.muted : theme.text)
            .disabled(disabled)
            .focused($isFocused)
            .onSubmit { onSubmit?() }
        }
        .padding(.horizontal, 10)
        .frame(height: 34)
        .background(theme.canvas)
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .stroke(
                    isFocused ? QryBasePalette.brandEmerald.opacity(0.85) : theme.border,
                    lineWidth: isFocused ? 1.5 : 1
                )
        )
        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
    }
}

/// Shared bottom-of-sidebar Team/Org Vault Switcher + Always-Displayed User / Sign In / Sign Up card.
/// Keeps QryBase and TermBase 100% consistent across Welcome & active Workspace views.
struct QryBaseSidebarAccountFooter: View {
    @ObservedObject var state: QryBaseAppState

    private var t: QryBaseTheme { state.theme }

    private var activeVaultLabel: String {
        if state.selectedVaultFilter == "all" { return "All Vaults" }
        return state.syncVaultDisplayLabel(for: state.selectedVaultFilter)
    }

    private var activeVaultIcon: String {
        if state.selectedVaultFilter == "all" { return "square.stack.3d.up" }
        if state.selectedVaultFilter.hasPrefix("org:") { return "building.2" }
        if state.selectedVaultFilter.hasPrefix("team:") { return "person.3" }
        return "lock.shield"
    }

    private func initials(for email: String) -> String {
        let parts = email.split(whereSeparator: { $0 == "@" || $0 == "." || $0 == " " }).prefix(2)
        let str = parts.compactMap { $0.first.map(String.init) }.joined().uppercased()
        return str.isEmpty ? "QB" : str
    }

    var body: some View {
        VStack(spacing: 7) {
            // 1. Organization / Team / Vault Switcher
            Menu {
                Button {
                    state.selectedVaultFilter = "all"
                } label: {
                    Label(state.selectedVaultFilter == "all" ? "✓ All Vaults" : "All Vaults", systemImage: "square.stack.3d.up")
                }
                Button {
                    state.selectedVaultFilter = "personal"
                } label: {
                    Label(state.selectedVaultFilter == "personal" ? "✓ Personal Vault" : "Personal Vault", systemImage: "person.crop.circle")
                }
                if !state.cloudOrganizations.isEmpty {
                    Divider()
                    Section("Organizations") {
                        ForEach(state.cloudOrganizations) { org in
                            let scope = org.sync_scope
                            Button {
                                state.selectedVaultFilter = scope
                            } label: {
                                Label(state.selectedVaultFilter == scope ? "✓ \(org.name) (\(org.role))" : "\(org.name) (\(org.role))", systemImage: "building.2")
                            }
                        }
                    }
                }
                if !state.cloudTeams.isEmpty {
                    Divider()
                    Section("Teams") {
                        ForEach(state.cloudTeams) { team in
                            let scope = team.syncScope
                            Button {
                                state.selectedVaultFilter = scope
                            } label: {
                                Label(state.selectedVaultFilter == scope ? "✓ \(team.name)" : team.name, systemImage: "person.3")
                            }
                        }
                    }
                }
                Divider()
                if state.cloudSignedIn {
                    Button {
                        Task { await state.refreshCloudWorkspaceAsync() }
                    } label: {
                        Label("Refresh Orgs & Teams", systemImage: "arrow.triangle.2.circlepath")
                    }
                }
                Button {
                    state.showSelfHostModal = true
                } label: {
                    Label(state.cloudSignedIn ? "Manage Orgs & Teams…" : "Sign In for Team Vaults…", systemImage: "slider.horizontal.3")
                }
            } label: {
                HStack(spacing: 8) {
                    ZStack {
                        RoundedRectangle(cornerRadius: 5, style: .continuous)
                            .fill(QryBasePalette.brandEmerald.opacity(0.14))
                            .frame(width: 22, height: 22)
                        Image(systemName: activeVaultIcon)
                            .font(.system(size: 10.5, weight: .semibold))
                            .foregroundStyle(QryBasePalette.brandEmerald)
                    }
                    VStack(alignment: .leading, spacing: 1) {
                        Text(activeVaultLabel)
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(t.text)
                            .lineLimit(1)
                        Text(state.cloudOrganizations.isEmpty ? "Vault Scope" : "\(state.cloudOrganizations.count) org · \(state.cloudTeams.count) team")
                            .font(.system(size: 9.5))
                            .foregroundStyle(t.muted)
                            .lineLimit(1)
                    }
                    Spacer(minLength: 4)
                    Image(systemName: "chevron.up.chevron.down")
                        .font(.system(size: 9.5, weight: .semibold))
                        .foregroundStyle(t.muted)
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 6)
                .background(t.panel)
                .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).stroke(t.border, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .help("Switch Personal, Organization, or Team Vault")

            // 2. Always-Displayed User / Sign In / Sign Up Account Card
            if state.cloudSignedIn {
                let email = state.accountEmail ?? "Signed In"
                Menu {
                    Button("Account, Orgs & Sync…") { state.showSelfHostModal = true }
                    Button("Sync All Vaults Now") { Task { await state.syncAllVaultsAsync() } }
                    Button("Open Web Account Portal ↗") {
                        let urlStr = state.isSelfHosted ? "\(state.cloudOrigin)/portal.html" : "https://account.qrybase.dev"
                        if let u = URL(string: urlStr) { NSWorkspace.shared.open(u) }
                    }
                    Divider()
                    Button("Sign Out", role: .destructive) { state.signOutCloud() }
                } label: {
                    HStack(spacing: 8) {
                        ZStack {
                            Circle()
                                .fill(QryBasePalette.brandEmerald.opacity(0.20))
                                .frame(width: 26, height: 26)
                            Text(initials(for: email))
                                .font(.system(size: 10.5, weight: .bold))
                                .foregroundStyle(QryBasePalette.brandEmerald)
                        }
                        VStack(alignment: .leading, spacing: 1) {
                            HStack(spacing: 4) {
                                Text(email)
                                    .font(.system(size: 11, weight: .semibold))
                                    .foregroundStyle(t.text)
                                    .lineLimit(1)
                                if !state.cloudIncomingInvitations.isEmpty {
                                    Text("\(state.cloudIncomingInvitations.count)")
                                        .font(.system(size: 9, weight: .bold))
                                        .foregroundStyle(.black)
                                        .padding(.horizontal, 4)
                                        .padding(.vertical, 0.5)
                                        .background(QryBasePalette.brandEmerald)
                                        .clipShape(Capsule())
                                }
                            }
                            Text(state.isSelfHosted ? state.cloudOrigin : "QryBase Cloud · E2EE")
                                .font(.system(size: 9.5, design: .monospaced))
                                .foregroundStyle(QryBasePalette.brandEmerald)
                                .lineLimit(1)
                        }
                        Spacer(minLength: 2)
                        Image(systemName: "ellipsis")
                            .font(.system(size: 11))
                            .foregroundStyle(t.muted)
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 6)
                    .background(t.panel)
                    .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).stroke(t.border, lineWidth: 1))
                    .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
            } else {
                VStack(alignment: .leading, spacing: 7) {
                    HStack(spacing: 7) {
                        ZStack {
                            Circle()
                                .fill(t.toolbar)
                                .frame(width: 24, height: 24)
                            Image(systemName: "person")
                                .font(.system(size: 11, weight: .medium))
                                .foregroundStyle(t.muted)
                        }
                        VStack(alignment: .leading, spacing: 1) {
                            Text("Not signed in")
                                .font(.system(size: 11.5, weight: .semibold))
                                .foregroundStyle(t.text)
                            Text("Local Mode")
                                .font(.system(size: 9.5, design: .monospaced))
                                .foregroundStyle(t.muted)
                        }
                        Spacer()
                    }
                    HStack(spacing: 6) {
                        Button {
                            state.showSelfHostModal = true
                        } label: {
                            Text("Sign In")
                                .font(.system(size: 11.5, weight: .semibold))
                                .foregroundStyle(Color(hex: 0x0D0D0D))
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 5)
                                .background(QryBasePalette.brandEmerald)
                                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                        }
                        .buttonStyle(.plain)

                        Button {
                            let urlStr = state.isSelfHosted ? "\(state.cloudOrigin)/portal.html" : "https://account.qrybase.dev/?mode=register"
                            if let u = URL(string: urlStr) {
                                NSWorkspace.shared.open(u)
                            } else {
                                state.showSelfHostModal = true
                            }
                        } label: {
                            Text("Sign Up")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                    }
                }
                .padding(8)
                .background(t.panel)
                .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(t.border, lineWidth: 1))
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
        }
    }
}

/// Official Pixel Haven geometric pixel emblem (`https://pixelhaven.mv/brand/pixel-haven-logo.svg`).
struct PixelHavenLogoMark: View {
    var body: some View {
        Canvas { ctx, size in
            let s = min(size.width, size.height) / 148.0
            let ox = (size.width - 148.0 * s) / 2.0 - 26.0 * s
            let oy = (size.height - 148.0 * s) / 2.0 - 26.0 * s

            func rect(_ x: Double, _ y: Double, _ w: Double, _ h: Double, _ hex: UInt32) {
                let r = CGRect(x: ox + x * s, y: oy + y * s, width: w * s, height: h * s)
                ctx.fill(Path(r), with: .color(Color(hex: hex)))
            }
            func tri(_ p1: (Double, Double), _ p2: (Double, Double), _ p3: (Double, Double), _ hex: UInt32) {
                var p = Path()
                p.move(to: CGPoint(x: ox + p1.0 * s, y: oy + p1.1 * s))
                p.addLine(to: CGPoint(x: ox + p2.0 * s, y: oy + p2.1 * s))
                p.addLine(to: CGPoint(x: ox + p3.0 * s, y: oy + p3.1 * s))
                p.closeSubpath()
                ctx.fill(p, with: .color(Color(hex: hex)))
            }

            rect(86.7, 46.8, 26.65, 26.65, 0xFF3366)
            tri((86.7, 46.8), (86.7, 73.45), (60.05, 73.45), 0xFF6663)
            rect(60.05, 73.45, 26.65, 26.65, 0xFF9968)
            rect(33.4, 100.1, 26.65, 26.65, 0xFFCB30)
            rect(140.0, 73.45, 26.65, 26.65, 0x32CCFE)
            rect(113.35, 100.1, 26.65, 26.65, 0x2DD7CE)
            rect(86.7, 126.75, 26.65, 26.65, 0x21AA52)
            tri((113.35, 126.75), (140.0, 126.75), (113.35, 153.4), 0x1FB79F)
        }
    }
}
