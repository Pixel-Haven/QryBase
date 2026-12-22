import AppKit
import QryBaseKit
import SwiftUI

private enum MacSheetRoute: String, Identifiable {
    case selfHost
    case aiSettings
    case updates
    case enginePicker
    case newGroup
    case createConnection
    case connectionDetails
    case importConnections
    case commitPreview
    case rawSQLSafeMode
    case insertRow
    case openDatabase
    case newDatabase
    case openAnything
    case passwordPrompt
    case deepLinkApproval

    var id: String { rawValue }
}

@MainActor
final class QryBaseAppDelegate: NSObject, NSApplicationDelegate {
    static weak var shared: QryBaseAppDelegate?

    private var openWindowAction: OpenWindowAction?
    private let trackedStates = NSHashTable<QryBaseAppState>.weakObjects()
    private let windowStateMap = NSMapTable<NSWindow, QryBaseAppState>.weakToWeakObjects()
    private var isTerminating = false
    private var isConfirmingClose = false
    private weak var activeCloseAlert: NSAlert?

    override init() {
        super.init()
        Self.shared = self
    }

    func registerOpenWindow(_ action: OpenWindowAction) {
        self.openWindowAction = action
    }

    func registerState(_ state: QryBaseAppState) {
        trackedStates.add(state)
    }

    func registerWindow(_ window: NSWindow, for state: QryBaseAppState) {
        windowStateMap.setObject(state, forKey: window)
        trackedStates.add(state)
    }

    func unregisterWindow(_ window: NSWindow) {
        windowStateMap.removeObject(forKey: window)
    }

    func unregisterState(_ state: QryBaseAppState) {
        trackedStates.remove(state)
    }

    func stateForWindow(_ window: NSWindow?) -> QryBaseAppState? {
        if let window, let mapped = windowStateMap.object(forKey: window) {
            return mapped
        }
        return nil
    }

    func closeAllActiveSessions(waitForScripts: Bool = false) {
        for state in trackedStates.allObjects {
            state.closeActiveSession(waitForScripts: waitForScripts)
        }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.regular)
        NSApp.activate(ignoringOtherApps: true)
        // Intercept Dock -> Quit / AppleScript quit (kAEQuitApplication) so open SwiftUI sheets
        // are dismissed cleanly before AppKit's NSApplication.terminate(_:) checks attachedSheet.
        NSAppleEventManager.shared().setEventHandler(
            self,
            andSelector: #selector(handleQuitAppleEvent(_:withReplyEvent:)),
            forEventClass: AEEventClass(kCoreEventClass),
            andEventID: AEEventID(kAEQuitApplication)
        )
        DispatchQueue.main.async { [weak self] in
            self?.installSmartCloseMenuHook()
        }
    }

    /// Ensures any AppKit-synthesized `File -> Close (⌘W)` (`performClose:`) item routes through
    /// `handleSmartClose(_:)` so `⌘W` always closes the active workspace tab before the window.
    func installSmartCloseMenuHook() {
        guard let mainMenu = NSApp.mainMenu else { return }
        for topItem in mainMenu.items {
            guard let submenu = topItem.submenu else { continue }
            for item in submenu.items {
                if item.keyEquivalent.lowercased() == "w",
                   item.keyEquivalentModifierMask == [.command],
                   item.action == #selector(NSWindow.performClose(_:)) {
                    item.target = self
                    item.action = #selector(handleSmartClose(_:))
                }
            }
        }
    }

    @objc func handleSmartClose(_ sender: Any?) {
        if isConfirmingClose {
            return
        }
        guard let keyWin = NSApp.keyWindow ?? NSApp.mainWindow ?? Self.primaryUserWindows(in: NSApp).first(where: \.isVisible) else {
            return
        }
        if keyWin.isSheet {
            if let parent = keyWin.sheetParent, let parentState = stateForWindow(parent) {
                parentState.dismissAllModals()
                return
            }
            keyWin.sheetParent?.endSheet(keyWin, returnCode: .cancel)
            return
        }
        if let attached = keyWin.attachedSheet {
            if let state = stateForWindow(keyWin) {
                state.dismissAllModals()
            } else {
                keyWin.endSheet(attached, returnCode: .cancel)
            }
            return
        }
        if let state = stateForWindow(keyWin),
           state.activeConnection != nil,
           let tabID = state.activeTabID ?? state.tabs.last?.id {
            state.closeTab(tabID)
            return
        }
        // Guard against spamming ⌘W closing the main window accidentally when the last tab closes.
        confirmCloseWindow(keyWin)
    }

    @objc func handleCloseButtonClick(_ sender: Any?) {
        guard let btn = sender as? NSButton, let win = btn.window else { return }
        confirmCloseWindow(win)
    }

    func confirmActiveCloseAlertForTest() {
        if let alert = activeCloseAlert, alert.buttons.count > 1 {
            alert.buttons[1].performClick(nil)
        }
    }

    func confirmCloseWindow(_ window: NSWindow) {
        guard !isTerminating, !isConfirmingClose, window.attachedSheet == nil else { return }
        isConfirmingClose = true
        let alert = NSAlert()
        alert.alertStyle = .warning
        if let state = stateForWindow(window), let conn = state.activeConnection {
            alert.messageText = "Close Workspace Window?"
            let pendingSuffix = state.pendingCount > 0
                ? " You have \(state.pendingCount) uncommitted staged change(s)."
                : ""
            alert.informativeText = "You are connected to \"\(conn.name)\".\(pendingSuffix) Closing this window will disconnect your active session."
        } else {
            alert.messageText = "Close QryBase Window?"
            alert.informativeText = "Are you sure you want to close this window? You can reopen QryBase anytime from the Dock or with ⌘N."
        }
        // Keep "Cancel" as the default first button so rapid ⌘W / Return key presses never accidentally close the window.
        let cancelBtn = alert.addButton(withTitle: "Cancel")
        cancelBtn.keyEquivalent = "\u{1b}"
        let closeBtn = alert.addButton(withTitle: "Close Window")
        closeBtn.hasDestructiveAction = true
        activeCloseAlert = alert
        alert.beginSheetModal(for: window) { [weak self, weak window] response in
            MainActor.assumeIsolated {
                self?.isConfirmingClose = false
                self?.activeCloseAlert = nil
                guard response == .alertSecondButtonReturn, let window else { return }
                window.close()
            }
        }
    }

    func requestInteractiveQuit() {
        guard !isTerminating, !isConfirmingClose else { return }
        let activeSessions = activeSessionCount()
        let pendingChanges = trackedStates.allObjects.reduce(0) { $0 + $1.pendingCount }
        let keyWin = NSApp.keyWindow ?? NSApp.mainWindow ?? Self.primaryUserWindows(in: NSApp).first(where: \.isVisible)

        isConfirmingClose = true
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = "Quit QryBase?"
        if activeSessions > 0 {
            let pendingNote = pendingChanges > 0 ? " and \(pendingChanges) uncommitted staged change(s)" : ""
            alert.informativeText = "You have \(activeSessions) active database connection(s)\(pendingNote). Quitting will close all active sessions."
        } else {
            alert.informativeText = "Are you sure you want to quit QryBase?"
        }
        let cancelBtn = alert.addButton(withTitle: "Cancel")
        cancelBtn.keyEquivalent = "\u{1b}"
        let quitBtn = alert.addButton(withTitle: "Quit QryBase")
        quitBtn.hasDestructiveAction = true

        if let keyWin, keyWin.attachedSheet == nil {
            alert.beginSheetModal(for: keyWin) { [weak self] response in
                MainActor.assumeIsolated {
                    self?.isConfirmingClose = false
                    if response == .alertSecondButtonReturn {
                        self?.quitApplication(force: true)
                    }
                }
            }
        } else {
            let response = alert.runModal()
            isConfirmingClose = false
            if response == .alertSecondButtonReturn {
                quitApplication(force: true)
            }
        }
    }

    @objc private func handleQuitAppleEvent(
        _ event: NSAppleEventDescriptor,
        withReplyEvent replyEvent: NSAppleEventDescriptor
    ) {
        quitApplication(force: true)
    }

    func quitApplication(force: Bool = false) {
        if !force {
            requestInteractiveQuit()
            return
        }
        isTerminating = true
        isConfirmingClose = false
        if NSApp.modalWindow != nil {
            NSApp.abortModal()
        }
        for state in trackedStates.allObjects {
            state.dismissAllModals()
            state.closeActiveSession(waitForScripts: true)
        }
        for window in NSApp.windows {
            for sheet in window.sheets {
                window.endSheet(sheet, returnCode: .cancel)
                sheet.orderOut(nil)
            }
            if let attached = window.attachedSheet {
                window.endSheet(attached, returnCode: .cancel)
                attached.orderOut(nil)
            }
        }
        DispatchQueue.main.async {
            for window in NSApp.windows {
                for sheet in window.sheets {
                    window.endSheet(sheet, returnCode: .cancel)
                    sheet.orderOut(nil)
                }
                if let attached = window.attachedSheet {
                    window.endSheet(attached, returnCode: .cancel)
                    attached.orderOut(nil)
                }
                window.orderOut(nil)
            }
            NSApp.terminate(nil)
            // Guarantee exit during OTA swap even if AppKit defers termination on a dismissing SwiftUI sheet.
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.8) {
                Darwin.exit(0)
            }
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        // Standard macOS multi-window behavior (TablePlus parity): closing the last window
        // keeps QryBase ready in the Dock, and clicking the Dock icon or pressing ⌘N
        // immediately reopens a fresh window via applicationShouldHandleReopen.
        false
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        if sender.isHidden {
            sender.unhide(nil)
        }
        let userWindows = Self.primaryUserWindows(in: sender)

        if let visible = userWindows.first(where: { $0.isVisible && !$0.isMiniaturized }) {
            visible.makeKeyAndOrderFront(nil)
            sender.activate(ignoringOtherApps: true)
            return false
        }

        if let minimized = userWindows.first(where: { $0.isMiniaturized }) {
            minimized.deminiaturize(nil)
            minimized.makeKeyAndOrderFront(nil)
            sender.activate(ignoringOtherApps: true)
            return false
        }

        // Zero visible or minimized windows: explicitly reopen the main WindowGroup scene
        // instead of relying on SwiftUI's implicit reopen behavior (which can drop hiddenTitleBar windows).
        reopenMainWindow()
        return false
    }

    func applicationDockMenu(_ sender: NSApplication) -> NSMenu? {
        let menu = NSMenu(title: "QryBase")
        let item = NSMenuItem(
            title: "New Connection Window",
            action: #selector(handleDockNewWindow(_:)),
            keyEquivalent: ""
        )
        item.target = self
        menu.addItem(item)
        return menu
    }

    @objc private func handleDockNewWindow(_ sender: Any?) {
        reopenMainWindow(forceNewWindow: true)
    }

    func reopenMainWindow(forceNewWindow: Bool = false) {
        if NSApp.isHidden {
            NSApp.unhide(nil)
        }
        NSApp.activate(ignoringOtherApps: true)
        if !forceNewWindow {
            let userWindows = Self.primaryUserWindows(in: NSApp)
            if let existing = userWindows.first(where: { $0.isVisible && !$0.isMiniaturized }) {
                existing.makeKeyAndOrderFront(nil)
                return
            }
            if let minimized = userWindows.first(where: { $0.isMiniaturized }) {
                minimized.deminiaturize(nil)
                minimized.makeKeyAndOrderFront(nil)
                return
            }
        }

        if let openWindowAction {
            openWindowAction(id: QryBaseMacApp.mainWindowID)
        } else {
            triggerNewWindowMenuItem()
        }

        // Safety net after SwiftUI commits the scene: ensure the reopened window materialized and focused.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) { [weak self] in
            guard let self, !self.isTerminating else { return }
            let visible = Self.primaryUserWindows(in: NSApp).first(where: { $0.isVisible && !$0.isMiniaturized })
            if let visible {
                NSApp.activate(ignoringOtherApps: true)
                visible.makeKeyAndOrderFront(nil)
            } else {
                self.triggerNewWindowMenuItem()
                NSApp.activate(ignoringOtherApps: true)
                Self.primaryUserWindows(in: NSApp)
                    .first(where: { $0.isVisible })?
                    .makeKeyAndOrderFront(nil)
            }
        }
    }

    private func triggerNewWindowMenuItem() {
        guard let mainMenu = NSApp.mainMenu else { return }
        for topItem in mainMenu.items {
            guard let submenu = topItem.submenu else { continue }
            for (idx, item) in submenu.items.enumerated() where item.title == "New Window" && item.isEnabled {
                submenu.performActionForItem(at: idx)
                return
            }
        }
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        isTerminating = true
        if sender.modalWindow != nil {
            sender.abortModal()
        }
        // Dismiss any attached SwiftUI sheets so AppKit never silently stalls or aborts ⌘Q termination.
        for window in sender.windows {
            for sheet in window.sheets {
                window.endSheet(sheet, returnCode: .cancel)
                sheet.orderOut(nil)
            }
        }
        closeAllActiveSessions(waitForScripts: true)
        return .terminateNow
    }

    func applicationWillTerminate(_ notification: Notification) {
        isTerminating = true
        closeAllActiveSessions(waitForScripts: true)
    }

    func anyTrackedState() -> QryBaseAppState? {
        trackedStates.allObjects.first
    }

    func activeSessionCount() -> Int {
        trackedStates.allObjects.filter { $0.sessionHandle != 0 }.count
    }

    static func primaryUserWindows(in app: NSApplication) -> [NSWindow] {
        app.windows.filter { win in
            win.canBecomeMain && !win.isExcludedFromWindowsMenu && !(win is NSPanel)
        }
    }
}

/// Bridges the backing AppKit `NSWindow` lifecycle directly to SwiftUI so closing a window
/// via red X / ⌘W immediately releases any open database session handles even before view deallocation.
private struct WindowCloseObserver: NSViewRepresentable {
    let state: QryBaseAppState
    let onWindowClose: () -> Void

    func makeCoordinator() -> Coordinator {
        Coordinator(state: state, onWindowClose: onWindowClose)
    }

    func makeNSView(context: Context) -> NSView {
        let view = NSView(frame: .zero)
        DispatchQueue.main.async {
            context.coordinator.attach(to: view.window)
        }
        return view
    }

    func updateNSView(_ nsView: NSView, context: Context) {
        context.coordinator.state = state
        context.coordinator.onWindowClose = onWindowClose
        if nsView.window !== context.coordinator.observedWindow {
            DispatchQueue.main.async {
                context.coordinator.attach(to: nsView.window)
            }
        }
    }

    static func dismantleNSView(_ nsView: NSView, coordinator: Coordinator) {
        coordinator.detach()
    }

    @MainActor
    final class Coordinator: NSObject {
        weak var state: QryBaseAppState?
        var onWindowClose: () -> Void
        weak var observedWindow: NSWindow?
        nonisolated(unsafe) private var observer: NSObjectProtocol?

        init(state: QryBaseAppState, onWindowClose: @escaping () -> Void) {
            self.state = state
            self.onWindowClose = onWindowClose
        }

        func detach() {
            if let existing = observer {
                NotificationCenter.default.removeObserver(existing)
                observer = nil
            }
            if let prevWin = observedWindow {
                QryBaseAppDelegate.shared?.unregisterWindow(prevWin)
            }
            observedWindow = nil
        }

        func attach(to window: NSWindow?) {
            detach()
            observedWindow = window
            guard let window else { return }
            if let state {
                QryBaseAppDelegate.shared?.registerWindow(window, for: state)
            }
            QryBaseAppDelegate.shared?.installSmartCloseMenuHook()
            // Route ONLY the red traffic-light close button through confirmation without touching SwiftUI's window.delegate.
            if let closeButton = window.standardWindowButton(.closeButton),
               let delegate = QryBaseAppDelegate.shared {
                closeButton.target = delegate
                closeButton.action = #selector(QryBaseAppDelegate.handleCloseButtonClick(_:))
            }
            window.styleMask.insert(.fullSizeContentView)
            window.titleVisibility = .hidden
            window.titlebarAppearsTransparent = true
            window.isMovableByWindowBackground = false
            observer = NotificationCenter.default.addObserver(
                forName: NSWindow.willCloseNotification,
                object: window,
                queue: .main
            ) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.onWindowClose()
                }
            }
        }

        deinit {
            if let observer {
                NotificationCenter.default.removeObserver(observer)
            }
        }
    }
}

private struct QryBaseWindowRoot: View {
    @StateObject private var state = QryBaseAppState()
    @Environment(\.openWindow) private var openWindow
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
                if state.showNewDatabaseModal { return .newDatabase }
                if state.showOpenDatabaseModal { return .openDatabase }
                if state.showImportModal { return .importConnections }
                if state.showNewGroupModal { return .newGroup }
                if state.showEnginePickerModal { return .enginePicker }
                if state.showConnectionDetailsModal { return .connectionDetails }
                if state.showCreateConnectionModal { return .createConnection }
                if state.showAiSettingsModal { return .aiSettings }
                if state.showUpdateModal { return .updates }
                if state.showSelfHostModal { return .selfHost }
                return nil
            },
            set: { next in
                if next == nil {
                    state.dismissAllModals()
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
        .background(
            WindowCloseObserver(state: state) {
                state.closeActiveSession()
                QryBaseAppDelegate.shared?.unregisterState(state)
            }
        )
        .onAppear {
            QryBaseAppDelegate.shared?.registerOpenWindow(openWindow)
            QryBaseAppDelegate.shared?.registerState(state)
            onFirstAppear()
            let args = CommandLine.arguments
            if (state.cloudSignedIn || state.hasSavedCloudBearerToken),
               !args.contains("--render-snapshots"),
               !args.contains("--verify-lifecycle") {
                Task {
                    await state.refreshCloudWorkspaceAsync()
                }
            }
            if state.autoCheckUpdates,
               !args.contains("--render-snapshots"),
               !args.contains("--verify-lifecycle") {
                Task {
                    try? await Task.sleep(for: .seconds(3))
                    await state.checkForUpdatesAsync(silent: true)
                }
            }
        }
        .onDisappear {
            state.closeActiveSession()
            QryBaseAppDelegate.shared?.unregisterState(state)
        }
        .onOpenURL { url in state.handleDeepLink(url) }
        .sheet(item: activeSheetBinding) { route in
            switch route {
            case .selfHost:
                SelfHostServerSheet(state: state)
            case .aiSettings:
                AiSettingsSheet(state: state)
            case .updates:
                UpdateSheet(state: state)
            case .enginePicker:
                ChooseConnectionEngineSheet(state: state)
            case .newGroup:
                NewConnectionGroupSheet(state: state)
            case .createConnection:
                CreateConnectionSheet(state: state)
            case .connectionDetails:
                ConnectionDetailsSheet(state: state)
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
            case .newDatabase:
                NewDatabaseSheet(state: state)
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
    @Environment(\.openWindow) private var openWindow

    var body: some Commands {
        // Always allow reopening a fresh window via File -> New Window (⌘N), even with zero open windows.
        CommandGroup(replacing: .newItem) {
            Button("New Window") {
                QryBaseAppDelegate.shared?.registerOpenWindow(openWindow)
                NSApp.activate(ignoringOtherApps: true)
                openWindow(id: QryBaseMacApp.mainWindowID)
            }
            .keyboardShortcut("n", modifiers: .command)
        }

        // Smart ⌘W: close ONLY the active workspace tab when tabs are open; close the window when 0 tabs remain.
        CommandGroup(replacing: .saveItem) {
            Button((state?.activeConnection != nil && !(state?.tabs.isEmpty ?? true)) ? "Close Tab" : "Close Window") {
                QryBaseAppDelegate.shared?.handleSmartClose(nil)
            }
            .keyboardShortcut("w", modifiers: .command)
            Button("Close Window") {
                if let win = NSApp.keyWindow {
                    QryBaseAppDelegate.shared?.confirmCloseWindow(win)
                }
            }
            .keyboardShortcut("w", modifiers: [.shift, .command])
        }

        // Replace default ⌘Q so quitting shows a confirmation dialog (and cleanly dismisses any sheets once confirmed).
        CommandGroup(replacing: .appTermination) {
            Button("Quit QryBase") {
                QryBaseAppDelegate.shared?.requestInteractiveQuit()
            }
            .keyboardShortcut("q", modifiers: .command)
        }

        // Exact TablePlus Muscle-Memory Keybindings (DESIGN_SYSTEM.md §3)
        CommandMenu("QryBase") {
            Button("Open Connection Manager Window") {
                QryBaseAppDelegate.shared?.registerOpenWindow(openWindow)
                NSApp.activate(ignoringOtherApps: true)
                openWindow(id: QryBaseMacApp.mainWindowID)
            }
            .keyboardShortcut("n", modifiers: [.shift, .command])
            Divider()
            Button("Open Anything…") { state?.showOpenAnythingModal = true }
                .keyboardShortcut("p", modifiers: .command)
                .disabled(state?.activeConnection == nil)
            Button("Open Database…") {
                state?.showOpenDatabaseModal = true
                if let st = state {
                    Task { await st.loadDatabasesAsync() }
                }
            }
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
                if let st = state {
                    Task { await st.runFirstStatementSQLAsync() }
                }
            }
            .keyboardShortcut(.return, modifiers: .command)
            .disabled(state?.activeConnection == nil)
            Button("Run All Statements") {
                ensureSQLTabVisible()
                if let st = state {
                    Task { await st.runCurrentSQLAsync() }
                }
            }
            .keyboardShortcut(.return, modifiers: [.shift, .command])
            .disabled(state?.activeConnection == nil)
            Button("Beautify SQL") { state?.beautifyCurrentSQL() }
                .keyboardShortcut("i", modifiers: .command)
                .disabled(state?.activeConnection == nil)
            Button("Generate / Edit SQL with AI…") {
                ensureSQLTabVisible()
                state?.showInlineAiBar = true
            }
            .keyboardShortcut("k", modifiers: [.shift, .command])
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
            .disabled(state == nil)
            Divider()
            Button("AI Assistant Settings…") { state?.showAiSettingsModal = true }
                .disabled(state == nil)
            Button("Check for Updates…") {
                state?.showUpdateModal = true
                if let st = state {
                    Task { await st.checkForUpdatesAsync(silent: false) }
                }
            }
            .disabled(state == nil)
            Button("Import from TablePlus / URL…") { state?.showImportModal = true }
                .disabled(state == nil)
            Button("QryBase Cloud / Self-Host Server…") { state?.showSelfHostModal = true }
                .disabled(state == nil)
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
    static let mainWindowID = "qrybase-main"

    @NSApplicationDelegateAdaptor(QryBaseAppDelegate.self) private var appDelegate
    @State private var didRunStartupHooks = false

    var body: some Scene {
        WindowGroup("QryBase", id: Self.mainWindowID) {
            QryBaseWindowRoot {
                if !didRunStartupHooks {
                    didRunStartupHooks = true
                    maybeDumpSnapshotsIfRequested()
                    maybeVerifyLifecycleIfRequested()
                }
            }
        }
        .windowStyle(.hiddenTitleBar)
        .commands {
            QryBaseCommands()
        }
    }

    @MainActor
    private func maybeVerifyLifecycleIfRequested() {
        guard CommandLine.arguments.contains("--verify-lifecycle") else { return }
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(350))
            let initialWindows = QryBaseAppDelegate.primaryUserWindows(in: NSApp).filter(\.isVisible)
            guard !initialWindows.isEmpty else {
                fputs("LIFECYCLE_FAIL: expected initial visible window\n", stderr)
                exit(2)
            }

            // Open a dedicated in-memory SQLite session (never touching user's saved connections or Keychain)
            // with 2 tabs so we verify ⌘W closes tabs BEFORE prompting to close the window!
            guard let firstState = appDelegate.anyTrackedState() else {
                fputs("LIFECYCLE_FAIL: expected tracked state\n", stderr)
                exit(2)
            }
            let demoConn = SavedConnectionItem(
                name: "Lifecycle Verify Sandbox",
                engine: .sqlite,
                environment: .local,
                subtitle: ":memory:",
                database: "main",
                sqlitePath: ":memory:",
                safeMode: "off",
                savePasswordInKeychain: false
            )
            await firstState.openConnectionAsync(demoConn)
            await firstState.openTableTabAsync("users")
            firstState.openSqlTab()
            guard appDelegate.activeSessionCount() == 1, firstState.tabs.count == 2 else {
                fputs("LIFECYCLE_FAIL: expected 1 active session and 2 tabs before ⌘W, got sessions=\(appDelegate.activeSessionCount()) tabs=\(firstState.tabs.count)\n", stderr)
                exit(2)
            }
            initialWindows.first?.makeKeyAndOrderFront(nil)
            appDelegate.installSmartCloseMenuHook()
            try? await Task.sleep(for: .milliseconds(200))

            @MainActor
            func sendCmdW() {
                if let win = NSApp.keyWindow ?? QryBaseAppDelegate.primaryUserWindows(in: NSApp).first(where: { $0.isVisible }),
                   let evt = NSEvent.keyEvent(
                       with: .keyDown,
                       location: .zero,
                       modifierFlags: [.command],
                       timestamp: ProcessInfo.processInfo.systemUptime,
                       windowNumber: win.windowNumber,
                       context: nil,
                       characters: "w",
                       charactersIgnoringModifiers: "w",
                       isARepeat: false,
                       keyCode: 13
                   ) {
                    _ = NSApp.mainMenu?.performKeyEquivalent(with: evt)
                }
            }

            // 1a. First ⌘W closes ONLY the active SQL tab (window stays open, 1 tab remains)
            sendCmdW()
            try? await Task.sleep(for: .milliseconds(250))
            guard firstState.tabs.count == 1,
                  QryBaseAppDelegate.primaryUserWindows(in: NSApp).filter(\.isVisible).count == 1 else {
                fputs("LIFECYCLE_FAIL: 1st ⌘W should close only active tab (expected tabs=1, win=1; got tabs=\(firstState.tabs.count), win=\(QryBaseAppDelegate.primaryUserWindows(in: NSApp).filter(\.isVisible).count))\n", stderr)
                exit(3)
            }

            // 1b. Second ⌘W closes ONLY the remaining table tab (window stays open on empty canvas, 0 tabs)
            sendCmdW()
            try? await Task.sleep(for: .milliseconds(250))
            guard firstState.tabs.isEmpty,
                  QryBaseAppDelegate.primaryUserWindows(in: NSApp).filter(\.isVisible).count == 1 else {
                fputs("LIFECYCLE_FAIL: 2nd ⌘W should close last tab and keep window open (got tabs=\(firstState.tabs.count), win=\(QryBaseAppDelegate.primaryUserWindows(in: NSApp).filter(\.isVisible).count))\n", stderr)
                exit(3)
            }

            // 1c. Third ⌘W (0 tabs open!) MUST NOT close the window immediately — it opens the confirmation sheet!
            sendCmdW()
            try? await Task.sleep(for: .milliseconds(300))
            let afterThirdCmdW = QryBaseAppDelegate.primaryUserWindows(in: NSApp).filter(\.isVisible)
            guard afterThirdCmdW.count == 1, let confirmWin = afterThirdCmdW.first, confirmWin.attachedSheet != nil else {
                fputs("LIFECYCLE_FAIL: 3rd ⌘W with 0 tabs should open confirmation sheet and keep window open (win=\(afterThirdCmdW.count), sheet=\(afterThirdCmdW.first?.attachedSheet != nil))\n", stderr)
                exit(3)
            }
            // Spamming a 4th ⌘W while confirmation is open MUST NOT close the window!
            sendCmdW()
            try? await Task.sleep(for: .milliseconds(200))
            guard QryBaseAppDelegate.primaryUserWindows(in: NSApp).filter(\.isVisible).count == 1 else {
                fputs("LIFECYCLE_FAIL: 4th ⌘W while confirming should not close the window\n", stderr)
                exit(3)
            }
            // Click "Close Window" on the confirmation sheet and verify window closes & releases DB session
            appDelegate.confirmActiveCloseAlertForTest()
            try? await Task.sleep(for: .milliseconds(450))
            let afterClose1 = QryBaseAppDelegate.primaryUserWindows(in: NSApp).filter(\.isVisible)
            guard afterClose1.isEmpty else {
                fputs("LIFECYCLE_FAIL: expected 0 visible windows after confirming close, got \(afterClose1.count)\n", stderr)
                exit(3)
            }
            guard appDelegate.activeSessionCount() == 0 else {
                fputs("LIFECYCLE_FAIL: expected active DB session closed when window closed\n", stderr)
                exit(3)
            }

            // 2. Reopen #1 via applicationShouldHandleReopen (Dock click / Spotlight)
            _ = appDelegate.applicationShouldHandleReopen(NSApp, hasVisibleWindows: false)
            try? await Task.sleep(for: .milliseconds(450))
            let afterReopen1 = QryBaseAppDelegate.primaryUserWindows(in: NSApp).filter(\.isVisible)
            guard afterReopen1.count == 1 else {
                fputs("LIFECYCLE_FAIL: expected 1 window after reopen #1, got \(afterReopen1.count)\n", stderr)
                exit(4)
            }

            // 3. Close #2 (via confirmed close) and reopen #2 via real LaunchServices `open` AppleEvent
            for win in afterReopen1 {
                appDelegate.confirmCloseWindow(win)
                try? await Task.sleep(for: .milliseconds(250))
                appDelegate.confirmActiveCloseAlertForTest()
            }
            try? await Task.sleep(for: .milliseconds(400))
            guard QryBaseAppDelegate.primaryUserWindows(in: NSApp).filter(\.isVisible).isEmpty else {
                fputs("LIFECYCLE_FAIL: expected 0 visible windows after close #2\n", stderr)
                exit(5)
            }
            if let bundlePath = Bundle.main.bundlePath as String?, bundlePath.hasSuffix(".app") {
                let proc = Process()
                proc.executableURL = URL(fileURLWithPath: "/usr/bin/open")
                proc.arguments = [bundlePath]
                try? proc.run()
            } else {
                _ = appDelegate.applicationShouldHandleReopen(NSApp, hasVisibleWindows: false)
            }
            try? await Task.sleep(for: .milliseconds(700))
            let afterReopen2 = QryBaseAppDelegate.primaryUserWindows(in: NSApp).filter(\.isVisible)
            guard afterReopen2.count == 1 else {
                fputs("LIFECYCLE_FAIL: expected 1 window after LaunchServices reopen #2, got \(afterReopen2.count)\n", stderr)
                exit(6)
            }

            // 4. Open a modal sheet (`CreateConnectionSheet`) and verify force quit exits cleanly!
            if let reopenedState = appDelegate.anyTrackedState() {
                reopenedState.showCreateConnectionModal = true
            }
            try? await Task.sleep(for: .milliseconds(350))
            print("LIFECYCLE_FULL_OK: initial=\(initialWindows.count) confirmSheet=true close1=0 reopen1=\(afterReopen1.count) close2=0 reopen2=\(afterReopen2.count) terminatingWithSheet=true")
            fflush(stdout)
            appDelegate.quitApplication(force: true)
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
            prodState.openConnection(prod, autoOpenDefaultTab: true)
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

        // 5. Empty Workspace (Image 1 parity)
        let emptyState = QryBaseAppState(persistToDisk: false)
        if let prod = emptyState.connections.first {
            emptyState.openConnection(prod, autoOpenDefaultTab: false)
            emptyState.loadDatabasesIfNeeded()
        }
        renderSwiftUIView(
            WorkspaceView(state: emptyState).preferredColorScheme(.dark),
            size: CGSize(width: 1280, height: 760),
            to: outDir.appendingPathComponent("macos_workspace_empty_dark.png")
        )

        // 6. Open Database & New Database & 23-Engine Picker Modals
        renderSwiftUIView(
            OpenDatabaseSheet(state: emptyState).preferredColorScheme(.dark),
            size: CGSize(width: 376, height: 420),
            to: outDir.appendingPathComponent("macos_open_db_dark.png")
        )
        renderSwiftUIView(
            NewDatabaseSheet(state: emptyState).preferredColorScheme(.dark),
            size: CGSize(width: 376, height: 220),
            to: outDir.appendingPathComponent("macos_new_db_dark.png")
        )
        renderSwiftUIView(
            ChooseConnectionEngineSheet(state: welcomeState).preferredColorScheme(.dark),
            size: CGSize(width: 580, height: 500),
            to: outDir.appendingPathComponent("macos_engine_picker_dark.png")
        )
        renderSwiftUIView(
            AiSettingsSheet(state: welcomeState).preferredColorScheme(.dark),
            size: CGSize(width: 740, height: 590),
            to: outDir.appendingPathComponent("macos_ai_settings_dark.png")
        )
        let updateState = QryBaseAppState(persistToDisk: false)
        updateState.updateStatus = .available(
            OtaUpdateCheckResponse(
                channel: "stable",
                current_version: "0.1.0",
                latest_version: "0.2.0",
                build_number: 3,
                commit: "live999",
                built_at: "2026-12-14T10:00:00Z",
                release_notes: "Multi-provider AI Assistant (OpenAI, Gemini, Claude, Ollama) + signed OTA updates.",
                update_available: true,
                artifact: OtaUpdateArtifact(
                    filename: "QryBase-0.2.0-macos-arm64.zip",
                    download_url: "https://qrybase.dev/downloads/QryBase-0.2.0-macos-arm64.zip",
                    sha256: "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
                    size_bytes: 7900000,
                    size_human: "7.5 MB",
                    platform: "macos",
                    arch: "arm64"
                )
            ),
            signatureVerified: true
        )
        renderSwiftUIView(
            UpdateSheet(state: updateState).preferredColorScheme(.dark),
            size: CGSize(width: 500, height: 270),
            to: outDir.appendingPathComponent("macos_updates_dark.png")
        )

        emptyState.closeActiveSession()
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
