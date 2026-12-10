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
            .preferredColorScheme(.dark)
            .sheet(isPresented: $state.showSelfHostModal) {
                SelfHostServerSheet(state: state)
            }
            .sheet(isPresented: $state.showCreateConnectionModal) {
                CreateConnectionSheet(state: state)
            }
            .sheet(isPresented: $state.showCommitPreviewModal) {
                CommitPreviewSheet(state: state)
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
                Button("Open Database…") { state.showOpenDatabaseModal = true }
                    .keyboardShortcut("k", modifiers: .command)
                Button("New SQL Query Tab") { state.openSqlTab() }
                    .keyboardShortcut("e", modifiers: .command)
                Divider()
                Button("Commit Staged Changes") { state.openCommitPreview() }
                    .keyboardShortcut("s", modifiers: .command)
                    .disabled(state.pendingCount == 0)
                Button("Discard Staged Changes") { state.discardStagedChanges() }
                    .keyboardShortcut(.delete, modifiers: [.shift, .command])
                    .disabled(state.pendingCount == 0)
                Divider()
                Button("Run Current Query") { state.runCurrentSQL() }
                    .keyboardShortcut(.return, modifiers: .command)
                Button("Beautify SQL") { state.beautifyCurrentSQL() }
                    .keyboardShortcut("i", modifiers: .command)
                Divider()
                Button("Toggle Left Sidebar") { state.showLeftSidebar.toggle() }
                    .keyboardShortcut("0", modifiers: .command)
                Button("Data View") { state.bottomMode = .data }
                    .keyboardShortcut("[", modifiers: [.control, .command])
                Button("Structure View") { state.bottomMode = .structure }
                    .keyboardShortcut("]", modifiers: [.control, .command])
                Button("Back to Connection Manager") { state.closeActiveSession() }
                    .keyboardShortcut("k", modifiers: [.shift, .command])
            }
        }
    }
}
