import AppKit
import QryBaseKit
import SwiftUI

private enum MacSheetRoute: String, Identifiable {
    case selfHost
    case createConnection
    case importConnections
    case commitPreview
    case rawSQLSafeMode
    case insertRow
    case openDatabase
    case openAnything
    case passwordPrompt
    case deepLinkApproval

    var id: String { rawValue }
}

private struct QryBaseWindowRoot: View {
    @StateObject private var state = QryBaseAppState()
    let onFirstAppear: () -> Void

    private var activeSheetBinding: Binding<MacSheetRoute?> {
        Binding(
            get: {
                if state.showDeepLinkApprovalModal { return .deepLinkApproval }
                if state.showRawSQLSafeModeModal { return .rawSQLSafeMode }
                if state.showCommitPreviewModal { return .commitPreview }
                if state.showPasswordPromptModal { return .passwordPrompt }
                if state.showInsertRowModal { return .insertRow }
                if state.showOpenAnythingModal { return .openAnything }
                if state.showOpenDatabaseModal { return .openDatabase }
                if state.showImportModal { return .importConnections }
                if state.showCreateConnectionModal { return .createConnection }
                if state.showSelfHostModal { return .selfHost }
                return nil
            },
            set: { next in
                if next == nil {
                    state.showDeepLinkApprovalModal = false
                    state.pendingDeepLink = nil
                    state.showRawSQLSafeModeModal = false
                    state.pendingRawSQL = ""
                    state.pendingRawSafeMode = nil
                    state.showCommitPreviewModal = false
                    state.previewPlan = nil
                    state.showPasswordPromptModal = false
                    state.passwordPromptConnection = nil
                    state.showInsertRowModal = false
                    state.showOpenAnythingModal = false
                    state.showOpenDatabaseModal = false
                    state.showImportModal = false
                    state.showCreateConnectionModal = false
                    state.editingConnection = nil
                    state.showSelfHostModal = false
                }
            }
        )
    }

    var body: some View {
        Group {
            if state.activeConnection != nil {
                WorkspaceView(state: state)
            } else {
                WelcomeView(state: state)
            }
        }
        .preferredColorScheme(state.isDarkMode ? .dark : .light)
        .focusedSceneObject(state)
        .onAppear { onFirstAppear() }
        .onOpenURL { url in state.handleDeepLink(url) }
        .sheet(item: activeSheetBinding) { route in
            switch route {
            case .selfHost:
                SelfHostServerSheet(state: state)
            case .createConnection:
                CreateConnectionSheet(state: state)
            case .importConnections:
                ImportConnectionsSheet(state: state)
            case .commitPreview:
                CommitPreviewSheet(state: state)
            case .rawSQLSafeMode:
                RawSQLSafeModeSheet(state: state)
            case .insertRow:
                InsertRowSheet(state: state)
            case .openDatabase:
                OpenDatabaseSheet(state: state)
            case .openAnything:
                OpenAnythingSheet(state: state)
            case .passwordPrompt:
                PasswordPromptSheet(state: state)
            case .deepLinkApproval:
                DeepLinkApprovalSheet(state: state)
            }
        }
    }
}

private struct QryBaseCommands: Commands {
    @FocusedObject private var state: QryBaseAppState?

    var body: some Commands {
        // Exact TablePlus Muscle-Memory Keybindings (DESIGN_SYSTEM.md §3)
        CommandMenu("QryBase") {
            Button("Open Anything…") { state?.showOpenAnythingModal = true }
                .keyboardShortcut("p", modifiers: .command)
                .disabled(state?.activeConnection == nil)
            Button("Open Database…") { state?.showOpenDatabaseModal = true }
                .keyboardShortcut("k", modifiers: .command)
                .disabled(state?.activeConnection == nil)
            Button("New SQL Query Tab") { state?.openSqlTab() }
                .keyboardShortcut("e", modifiers: .command)
                .disabled(state?.activeConnection == nil)
            Divider()
            Button("Commit Staged Changes") { state?.openCommitPreview() }
                .keyboardShortcut("s", modifiers: .command)
                .disabled((state?.pendingCount ?? 0) == 0)
            Button("Discard Staged Changes") { state?.discardStagedChanges() }
                .keyboardShortcut(.delete, modifiers: [.shift, .command])
                .disabled((state?.pendingCount ?? 0) == 0)
            Button("Undo Staged Grid Change") { state?.undoStagedChange() }
                .keyboardShortcut("z", modifiers: [.option, .command])
                .disabled(!(state?.canUndo ?? false))
            Button("Redo Staged Grid Change") { state?.redoStagedChange() }
                .keyboardShortcut("z", modifiers: [.shift, .option, .command])
                .disabled(!(state?.canRedo ?? false))
            Divider()
            Button("Run Current Query") {
                ensureSQLTabVisible()
                state?.runFirstStatementSQL()
            }
            .keyboardShortcut(.return, modifiers: .command)
            .disabled(state?.activeConnection == nil)
            Button("Run All Statements") {
                ensureSQLTabVisible()
                state?.runCurrentSQL()
            }
            .keyboardShortcut(.return, modifiers: [.shift, .command])
            .disabled(state?.activeConnection == nil)
            Button("Beautify SQL") { state?.beautifyCurrentSQL() }
                .keyboardShortcut("i", modifiers: .command)
                .disabled(state?.activeConnection == nil)
            Divider()
            Button("Toggle Left Sidebar") { state?.showLeftSidebar.toggle() }
                .keyboardShortcut("0", modifiers: .command)
                .disabled(state?.activeConnection == nil)
            Button("Quick-Look Row Inspector") { state?.showRightInspector.toggle() }
                .keyboardShortcut(.space, modifiers: [.option])
                .disabled(state?.activeConnection == nil)
            Button("Data View") { state?.bottomMode = .data }
                .keyboardShortcut("[", modifiers: [.control, .command])
                .disabled(state?.activeConnection == nil)
            Button("Structure View") { state?.bottomMode = .structure }
                .keyboardShortcut("]", modifiers: [.control, .command])
                .disabled(state?.activeConnection == nil)
            Button((state?.isDarkMode ?? true) ? "Switch to Pure-Neutral Light Mode" : "Switch to Pure-Neutral Dark Mode") {
                state?.isDarkMode.toggle()
            }
            .keyboardShortcut("l", modifiers: [.shift, .command])
            Divider()
            Button("Import from TablePlus / URL…") { state?.showImportModal = true }
            Button("QryBase Cloud / Self-Host Server…") { state?.showSelfHostModal = true }
            Button("Back to Connection Manager") { state?.closeActiveSession() }
                .keyboardShortcut("k", modifiers: [.shift, .command])
                .disabled(state?.activeConnection == nil)
        }
    }

    @MainActor
    private func ensureSQLTabVisible() {
        guard let state else { return }
        if let active = state.tabs.first(where: { $0.id == state.activeTabID }),
           case .sqlEditor = active.kind {
            return
        }
        if let existingSQL = state.tabs.first(where: { $0.kind == .sqlEditor }) {
            state.activeTabID = existingSQL.id
        } else {
            state.openSqlTab()
        }
    }
}

@main
struct QryBaseMacApp: App {
    @State private var snapshotsDumped = false

    var body: some Scene {
        WindowGroup("QryBase") {
            QryBaseWindowRoot {
                if !snapshotsDumped {
                    snapshotsDumped = true
                    maybeDumpSnapshotsIfRequested()
                }
            }
        }
        .windowStyle(.hiddenTitleBar)
        .commands {
            QryBaseCommands()
        }
    }

    @MainActor
    private func maybeDumpSnapshotsIfRequested() {
        let args = CommandLine.arguments
        guard let idx = args.firstIndex(of: "--render-snapshots"), idx + 1 < args.count else {
            return
        }
        let outDir = URL(fileURLWithPath: args[idx + 1], isDirectory: true)
        try? FileManager.default.createDirectory(at: outDir, withIntermediateDirectories: true)

        // 1. WelcomeView (Dark)
        let welcomeState = QryBaseAppState(persistToDisk: false)
        renderSwiftUIView(
            WelcomeView(state: welcomeState).preferredColorScheme(.dark),
            size: CGSize(width: 780, height: 520),
            to: outDir.appendingPathComponent("macos_welcome_dark.png")
        )

        // 2. WorkspaceView (PRODUCTION Data Grid with staged amber edit & emerald insert)
        let prodState = QryBaseAppState(persistToDisk: false)
        if let prod = prodState.connections.first {
            prodState.openConnection(prod)
            prodState.selectedRowIndex = 0
            prodState.stageCellEdit(rowIndex: 2, colIndex: 2, newValue: "principal")
            prodState.stageNewRow(values: [
                "id": "019ae6e7-2c10",
                "name": "Ari Patel",
                "role": "member",
                "email": "ari@pixelhaven.dev",
                "verified_at": nil,
                "status": "active",
            ])
        }
        renderSwiftUIView(
            WorkspaceView(state: prodState).preferredColorScheme(.dark),
            size: CGSize(width: 1280, height: 760),
            to: outDir.appendingPathComponent("macos_workspace_prod_dark.png")
        )

        // 3. WorkspaceView (SQL Editor + LOCAL emerald chrome)
        let localState = QryBaseAppState(persistToDisk: false)
        if let local = localState.connections.last {
            localState.openConnection(local)
            localState.openSqlTab()
            localState.runCurrentSQL()
        }
        renderSwiftUIView(
            WorkspaceView(state: localState).preferredColorScheme(.dark),
            size: CGSize(width: 1280, height: 760),
            to: outDir.appendingPathComponent("macos_workspace_sql_local_dark.png")
        )

        // 4. WorkspaceView (Pure-Neutral Light Mode)
        prodState.isDarkMode = false
        renderSwiftUIView(
            WorkspaceView(state: prodState).preferredColorScheme(.light),
            size: CGSize(width: 1280, height: 760),
            to: outDir.appendingPathComponent("macos_workspace_light.png")
        )

        prodState.closeActiveSession()
        localState.closeActiveSession()
        NSApplication.shared.terminate(nil)
    }

    @MainActor
    private func renderSwiftUIView<V: View>(_ view: V, size: CGSize, to url: URL) {
        let hosting = NSHostingView(rootView: view.frame(width: size.width, height: size.height))
        hosting.frame = CGRect(origin: .zero, size: size)
        let win = NSWindow(
            contentRect: CGRect(origin: CGPoint(x: -4000, y: -4000), size: size),
            styleMask: [.borderless],
            backing: .buffered,
            defer: false
        )
        win.contentView = hosting
        win.orderFront(nil)
        hosting.layoutSubtreeIfNeeded()
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.15))
        hosting.layoutSubtreeIfNeeded()
        if let rep = hosting.bitmapImageRepForCachingDisplay(in: hosting.bounds) {
            hosting.cacheDisplay(in: hosting.bounds, to: rep)
            if let data = rep.representation(using: .png, properties: [:]) {
                try? data.write(to: url)
            }
        }
        win.orderOut(nil)
    }
}
