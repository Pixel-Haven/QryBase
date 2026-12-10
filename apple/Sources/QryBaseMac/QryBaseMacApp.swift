import QryBaseKit
import SwiftUI

@main
struct QryBaseMacApp: App {
    @StateObject private var state = QryBaseAppState()

    var body: some Scene {
        WindowGroup("QryBase") {
            Group {
                if state.activeConnection != nil {
                    WorkspaceView(state: state)
                } else {
                    WelcomeView(state: state)
                }
            }
            .preferredColorScheme(state.isDarkMode ? .dark : .light)
            .onOpenURL { url in
                state.handleDeepLink(url)
            }
            .sheet(isPresented: $state.showSelfHostModal) {
                SelfHostServerSheet(state: state)
            }
            .sheet(isPresented: $state.showCreateConnectionModal) {
                CreateConnectionSheet(state: state)
            }
            .sheet(isPresented: $state.showImportModal) {
                ImportConnectionsSheet(state: state)
            }
            .sheet(isPresented: $state.showCommitPreviewModal) {
                CommitPreviewSheet(state: state)
            }
            .sheet(isPresented: $state.showRawSQLSafeModeModal) {
                RawSQLSafeModeSheet(state: state)
            }
            .sheet(isPresented: $state.showInsertRowModal) {
                InsertRowSheet(state: state)
            }
            .sheet(isPresented: $state.showOpenDatabaseModal) {
                OpenDatabaseSheet(state: state)
            }
            .sheet(isPresented: $state.showOpenAnythingModal) {
                OpenAnythingSheet(state: state)
            }
        }
        .windowStyle(.hiddenTitleBar)
        .commands {
            // Exact TablePlus Muscle-Memory Keybindings (DESIGN_SYSTEM.md §3)
            CommandMenu("QryBase") {
                Button("Open Anything…") { state.showOpenAnythingModal = true }
                    .keyboardShortcut("p", modifiers: .command)
                    .disabled(state.activeConnection == nil)
                Button("Open Database…") { state.showOpenDatabaseModal = true }
                    .keyboardShortcut("k", modifiers: .command)
                    .disabled(state.activeConnection == nil)
                Button("New SQL Query Tab") { state.openSqlTab() }
                    .keyboardShortcut("e", modifiers: .command)
                    .disabled(state.activeConnection == nil)
                Divider()
                Button("Commit Staged Changes") { state.openCommitPreview() }
                    .keyboardShortcut("s", modifiers: .command)
                    .disabled(state.pendingCount == 0)
                Button("Discard Staged Changes") { state.discardStagedChanges() }
                    .keyboardShortcut(.delete, modifiers: [.shift, .command])
                    .disabled(state.pendingCount == 0)
                Button("Undo Staged Grid Change") { state.undoStagedChange() }
                    .keyboardShortcut("z", modifiers: .command)
                    .disabled(!state.canUndo)
                Button("Redo Staged Grid Change") { state.redoStagedChange() }
                    .keyboardShortcut("z", modifiers: [.shift, .command])
                    .disabled(!state.canRedo)
                Divider()
                Button("Run Current Query") { state.runFirstStatementSQL() }
                    .keyboardShortcut(.return, modifiers: .command)
                    .disabled(state.activeConnection == nil)
                Button("Run All Statements") { state.runCurrentSQL() }
                    .keyboardShortcut(.return, modifiers: [.shift, .command])
                    .disabled(state.activeConnection == nil)
                Button("Beautify SQL") { state.beautifyCurrentSQL() }
                    .keyboardShortcut("i", modifiers: .command)
                    .disabled(state.activeConnection == nil)
                Divider()
                Button("Toggle Left Sidebar") { state.showLeftSidebar.toggle() }
                    .keyboardShortcut("0", modifiers: .command)
                    .disabled(state.activeConnection == nil)
                Button("Quick-Look Row Inspector") { state.showRightInspector.toggle() }
                    .keyboardShortcut(.space, modifiers: [.option])
                    .disabled(state.activeConnection == nil)
                Button("Data View") { state.bottomMode = .data }
                    .keyboardShortcut("[", modifiers: [.control, .command])
                    .disabled(state.activeConnection == nil)
                Button("Structure View") { state.bottomMode = .structure }
                    .keyboardShortcut("]", modifiers: [.control, .command])
                    .disabled(state.activeConnection == nil)
                Button(state.isDarkMode ? "Switch to Pure-Neutral Light Mode" : "Switch to Pure-Neutral Dark Mode") {
                    state.isDarkMode.toggle()
                }
                .keyboardShortcut("l", modifiers: [.shift, .command])
                Divider()
                Button("Import from TablePlus / URL…") { state.showImportModal = true }
                Button("QryBase Cloud / Self-Host Server…") { state.showSelfHostModal = true }
                Button("Back to Connection Manager") { state.closeActiveSession() }
                    .keyboardShortcut("k", modifiers: [.shift, .command])
                    .disabled(state.activeConnection == nil)
            }
        }
    }
}
