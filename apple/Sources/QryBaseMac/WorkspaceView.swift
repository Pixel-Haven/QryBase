import AppKit
import QryBaseKit
import SwiftUI
import UniformTypeIdentifiers

/// Enables smooth window dragging along the unified top toolbar without interfering with buttons/text fields.
private struct TitlebarDragRegion: NSViewRepresentable {
    final class DragView: NSView {
        override var mouseDownCanMoveWindow: Bool { true }
    }

    func makeNSView(context: Context) -> DragView {
        DragView(frame: .zero)
    }

    func updateNSView(_ nsView: DragView, context: Context) {}
}

/// Clean-room hover-aware rounded pill tab matching the unified QryBase workbench design.
private struct WorkspaceTabPill: View {
    let title: String
    let isSqlTab: Bool
    let isActive: Bool
    let envAccent: Color
    let theme: QryBaseTheme
    let onSelect: () -> Void
    let onClose: () -> Void
    @State private var isHovered: Bool = false

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: isSqlTab ? "terminal" : "tablecells")
                .font(.system(size: 10.5, weight: isActive ? .semibold : .regular))
                .foregroundStyle(isActive ? envAccent : theme.muted.opacity(0.85))
            Text(title)
                .font(.system(size: 11.5, weight: isActive ? .semibold : .regular))
                .foregroundStyle(isActive ? (theme.isDark ? Color.white : Color.black) : (isHovered ? theme.text : theme.muted))
                .lineLimit(1)
            Button(action: onClose) {
                Image(systemName: "xmark")
                    .font(.system(size: 8.5, weight: .semibold))
                    .foregroundStyle(isActive ? theme.text.opacity(0.65) : theme.muted.opacity(isHovered ? 0.85 : 0.55))
            }
            .buttonStyle(.plain)
        }
        .padding(.horizontal, 10)
        .frame(height: 25)
        .background(
            isActive
                ? (theme.isDark ? theme.panel : Color.white)
                : (isHovered ? theme.hover : Color.clear)
        )
        .overlay(alignment: .bottom) {
            if isActive {
                Rectangle()
                    .fill(envAccent)
                    .frame(height: 2)
            }
        }
        .overlay(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .stroke(isActive ? theme.border : Color.clear, lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
        .contentShape(Rectangle())
        .onHover { hovering in isHovered = hovering }
        .onTapGesture(perform: onSelect)
    }
}

/// Emerald primary button style for `Run Current ⌘↩` matching the unified workbench design.
private struct PrimaryEmeraldButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: 11.5, weight: .semibold))
            .foregroundStyle(Color(hex: 0x0D0D0D))
            .padding(.horizontal, 10)
            .frame(height: 24)
            .background(QryBasePalette.brandEmerald.opacity(configuration.isPressed ? 0.82 : 1.0))
            .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
    }
}

/// Subtle violet button style for `✦ AI ⌘⇧K` matching the unified workbench design.
private struct VioletAiButtonStyle: ButtonStyle {
    let isDark: Bool
    let isActive: Bool

    func makeBody(configuration: Configuration) -> some View {
        let fg = isDark ? Color(hex: 0xDDD6FE) : Color(hex: 0x5B21B6)
        let bgAlpha: Double = configuration.isPressed ? 0.28 : (isActive ? 0.22 : (isDark ? 0.14 : 0.09))
        let borderAlpha: Double = isActive ? 0.8 : (isDark ? 0.45 : 0.35)
        configuration.label
            .font(.system(size: 11.5, weight: .semibold))
            .foregroundStyle(fg)
            .padding(.horizontal, 9)
            .frame(height: 24)
            .background(Color(hex: 0xA78BFA).opacity(bgAlpha))
            .overlay(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .stroke(Color(hex: 0xA78BFA).opacity(borderAlpha), lineWidth: 1)
            )
            .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
    }
}

/// Clean-room PixelHaven Concept B stacked-layers isometric emblem for the calm empty workspace canvas.
private struct EmptyCanvasEmblem: View {
    let color: Color

    var body: some View {
        Canvas { ctx, size in
            let cx = size.width * 0.5
            let plateW = size.width * 0.68
            let plateH = size.height * 0.24
            let offsets: [CGFloat] = [size.height * 0.62, size.height * 0.45, size.height * 0.28]

            for (idx, cy) in offsets.enumerated() {
                var diamond = Path()
                diamond.move(to: CGPoint(x: cx, y: cy - plateH * 0.5))
                diamond.addLine(to: CGPoint(x: cx + plateW * 0.5, y: cy))
                diamond.addLine(to: CGPoint(x: cx, y: cy + plateH * 0.5))
                diamond.addLine(to: CGPoint(x: cx - plateW * 0.5, y: cy))
                diamond.closeSubpath()

                let fillOpacity = idx == 2 ? 0.14 : (idx == 1 ? 0.09 : 0.05)
                ctx.fill(diamond, with: .color(color.opacity(fillOpacity)))
                ctx.stroke(diamond, with: .color(color.opacity(idx == 2 ? 0.42 : 0.26)), lineWidth: 1.8)
            }
        }
        .frame(width: 124, height: 110)
    }
}

/// Clean-room macOS Database Workspace (`docs/DESIGN_SYSTEM.md`).
/// Pure neutral charcoal (`#191919`–`#232323`) & pure neutral light (`#FFFFFF`–`#DCDCDC`)
/// with dynamic environment chrome (`PRODUCTION`, `STAGING`, `LOCAL`).
struct WorkspaceView: View {
    @ObservedObject var state: QryBaseAppState
    @State private var itemSearch: String = ""
    @State private var fieldSearch: String = ""
    @State private var showFunctionsSection: Bool = true
    @State private var showTablesSection: Bool = true
    @State private var showViewsSection: Bool = true
    @State private var editingCell: StagedCellKey?
    @State private var editDraft: String = ""
    @FocusState private var isEditingCellFocused: Bool
    @FocusState private var inlineAiFieldFocused: Bool
    @State private var showColumnsPopover: Bool = false
    @State private var newQueryTitle: String = ""

    private var t: QryBaseTheme { state.theme }

    private var env: ConnectionEnvironment {
        state.activeConnection?.environment ?? .local
    }

    private var activeTab: WorkspaceTab? {
        state.tabs.first(where: { $0.id == state.activeTabID }) ?? state.tabs.first
    }

    private var displayColumns: [CoreColumnMeta] {
        isTableDataTab ? state.currentColumns : state.sqlColumns
    }

    private var displayRows: [[CoreViewportCell]] {
        isTableDataTab ? state.currentRows : state.sqlRows
    }

    private var displaySelectedRow: Int? {
        isTableDataTab ? state.selectedRowIndex : state.sqlSelectedRowIndex
    }

    private var visibleColumnIndices: [Int] {
        if isTableDataTab {
            return state.currentColumns.indices.filter { !state.hiddenColumns.contains(state.currentColumns[$0].name) }
        }
        return Array(state.sqlColumns.indices)
    }

    private var isTableDataTab: Bool {
        if case .tableData = activeTab?.kind {
            return true
        }
        return false
    }

    /// Only allow inline grid cell editing and row staging on writable SQL tables with primary keys.
    private var isEditableTableGrid: Bool {
        isTableDataTab && state.canEditActiveTable
    }

    var body: some View {
        VStack(spacing: 0) {
            // Unified Single-Row Titlebar + Toolbar (42px inline with traffic lights, zero top gap)
            topToolbar

            Rectangle().fill(t.border).frame(height: 1)

            HStack(spacing: 0) {
                // Left Object Sidebar (Items | Queries | History) — no cluttered all-databases rail
                if state.showLeftSidebar {
                    leftSidebar
                    Rectangle().fill(t.border).frame(width: 1)
                }

                // Center Canvas (calm empty state on initial connect; tabs open on demand)
                centerCanvas

                // Right Inspector Sidebar (Details | Assistant)
                if state.showRightInspector {
                    Rectangle().fill(t.border).frame(width: 1)
                    rightInspector
                }
            }
        }
        .background(t.canvas)
        .ignoresSafeArea(.all, edges: .top)
        .frame(minWidth: 1120, minHeight: 680)
        .onChange(of: state.activeTable) { editingCell = nil }
        .onChange(of: state.activeTableSchema) { editingCell = nil }
        .onChange(of: state.activeTabID) { editingCell = nil }
        .onChange(of: state.lastResultHandle) { editingCell = nil }
        .onChange(of: state.pageOffset) { editingCell = nil }
        .onChange(of: state.sortColumn) { editingCell = nil }
        .onChange(of: state.sortDescending) { editingCell = nil }
        .onChange(of: state.bottomMode) { editingCell = nil }
        .onChange(of: state.currentRows.count) { editingCell = nil }
        .onChange(of: state.deletedRowIndices) { editingCell = nil }
        .onChange(of: state.stagedCells) { editingCell = nil }
        .onChange(of: state.stagedNullCells) { editingCell = nil }
        .onChange(of: state.hiddenColumns) { editingCell = nil }
    }

    private var bannerTitleText: String {
        let enginePart: String = {
            let base = state.activeConnection?.engine.displayName ?? "DB"
            let ver = state.serverVersion
                .split(separator: " ")
                .first
                .map(String.init) ?? ""
            if !ver.isEmpty && !ver.localizedCaseInsensitiveContains(base) {
                return "\(base) \(ver)"
            }
            return base
        }()
        var segments: [String] = [enginePart]
        if state.sessionTlsActive {
            segments.append("TLS")
        }
        if let name = state.activeConnection?.name, !name.isEmpty {
            segments.append(name)
        }
        if !state.activeDatabase.isEmpty {
            segments.append(state.activeDatabase)
        }
        return "\(env.label)  |  \(segments.joined(separator: " : "))"
    }

    private func toolbarPillGroup<Content: View>(@ViewBuilder content: () -> Content) -> some View {
        HStack(spacing: 2) {
            content()
        }
        .padding(.horizontal, 4)
        .frame(height: 28)
        .background(t.panel)
        .overlay(
            Capsule()
                .stroke(t.border, lineWidth: 1)
        )
        .clipShape(Capsule())
    }

    // MARK: - Unified Titlebar + Toolbar (inline with macOS traffic lights)
    private var topToolbar: some View {
        ZStack {
            TitlebarDragRegion()
                .frame(maxWidth: .infinity, maxHeight: .infinity)

            HStack(spacing: 8) {
                // Exact macOS traffic-light clearance inline inside the 42pt titlebar (zero gap above)
                Spacer().frame(width: 68)

                // Pill Group 1: Left Sidebar Toggle & Safe Mode
                toolbarPillGroup {
                    toolbarIcon("sidebar.left", help: "Toggle Left Sidebar (⌘0)") {
                        state.showLeftSidebar.toggle()
                    }
                    Menu {
                        ForEach(SafeModeChoice.allCases, id: \.self) { level in
                            Button {
                                state.setActiveSafeMode(level)
                            } label: {
                                HStack {
                                    Text("Safe Mode: \(level.label)")
                                    if state.activeConnection?.safeMode == level.rawValue {
                                        Image(systemName: "checkmark")
                                    }
                                }
                            }
                        }
                        if let active = state.activeConnection {
                            Divider()
                            Button("Connection Settings…") {
                                state.editingConnection = active
                                state.showCreateConnectionModal = true
                            }
                        }
                    } label: {
                        Image(systemName: "shield.lefthalf.filled")
                            .font(.system(size: 12.5))
                            .foregroundStyle(state.activeConnection?.safeMode == "off" ? t.muted : env.accent)
                            .frame(width: 24, height: 24)
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                    .help("Safe Mode Level: \((state.activeConnection?.safeMode ?? "alert").uppercased())")
                }

                // Pill Group 2: Staged Actions (Discard / Preview SQL / Commit)
                toolbarPillGroup {
                    toolbarIcon("xmark.circle", disabled: state.pendingCount == 0, help: "Discard All Staged Changes (⇧⌘⌫)") {
                        state.discardStagedChanges()
                    }
                    toolbarIcon("eye", disabled: state.pendingCount == 0, help: "Preview Staged SQL") {
                        state.openCommitPreview()
                    }
                    Button {
                        state.openCommitPreview()
                    } label: {
                        HStack(spacing: 3) {
                            Image(systemName: "checkmark.circle")
                                .font(.system(size: 12.5))
                            if state.pendingCount > 0 {
                                Text("\(state.pendingCount)")
                                    .font(.system(size: 10, weight: .bold).monospacedDigit())
                            }
                        }
                        .foregroundStyle(state.pendingCount > 0 ? env.accent : t.nullText)
                        .padding(.horizontal, state.pendingCount > 0 ? 5 : 0)
                        .frame(minWidth: 24)
                        .frame(height: 24)
                    }
                    .buttonStyle(.plain)
                    .disabled(state.pendingCount == 0)
                    .help("Commit Staged Changes (⌘S)")
                }

                // Pill Group 3: Connection Manager / Open Database (⌘K) / SQL Tab
                toolbarPillGroup {
                    toolbarIcon("powerplug", help: "Connection Manager (⇧⌘K)") {
                        state.closeActiveSession()
                    }
                    toolbarIcon("cylinder.split.1x2", help: "Open Database (⌘K)") {
                        state.showOpenDatabaseModal = true
                        Task { await state.loadDatabasesAsync() }
                    }
                    Button("SQL") { state.openSqlTab() }
                        .font(.system(size: 10.5, weight: .bold, design: .monospaced))
                        .foregroundStyle(t.text)
                        .padding(.horizontal, 6)
                        .frame(height: 22)
                        .buttonStyle(.plain)
                        .help("New SQL Query Tab (⌘E)")
                }

                // Center Full-Width Rounded Environment Pill Banner (left-aligned crisp mono + subtle activity indicator)
                HStack(spacing: 6) {
                    Text(bannerTitleText)
                        .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                        .foregroundStyle(.white)
                        .lineLimit(1)
                        .truncationMode(.tail)
                    Spacer(minLength: 4)
                    if state.isBusy {
                        HStack(spacing: 5) {
                            ProgressView()
                                .controlSize(.mini)
                                .tint(.white)
                                .colorScheme(.dark)
                            if !state.backgroundActivityLabel.isEmpty {
                                Text(state.backgroundActivityLabel)
                                    .font(.system(size: 10.5, weight: .regular))
                                    .foregroundStyle(.white.opacity(0.82))
                                    .lineLimit(1)
                            }
                        }
                        .transition(.opacity)
                    }
                }
                .padding(.horizontal, 12)
                .frame(maxWidth: .infinity)
                .frame(height: 28)
                .background(env.bannerBackground)
                .overlay(
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .stroke(env.bannerBorder, lineWidth: 1)
                )
                .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                .onTapGesture(count: 2) {
                    state.showOpenDatabaseModal = true
                    Task { await state.loadDatabasesAsync() }
                }
                .help("Double-click to switch database (⌘K)")

                // Pill Group 4: Reload / Theme / Open Anything (⌘P)
                toolbarPillGroup {
                    toolbarIcon("arrow.clockwise", help: "Reload Schema & Active Table") {
                        let reloadTable = isTableDataTab ? state.activeTable : nil
                        let reloadSchema = state.activeTableSchema
                        Task {
                            await state.refreshSchemaAsync()
                            if let tbl = reloadTable {
                                await state.loadTableDataAsync(tbl, schema: reloadSchema)
                            }
                        }
                    }
                    toolbarIcon(state.isDarkMode ? "sun.max" : "moon", help: "Toggle Dark / Light Theme (⇧⌘L)") {
                        state.isDarkMode.toggle()
                    }
                    toolbarIcon("command", help: "Open Anything (⌘P)") {
                        state.showOpenAnythingModal = true
                    }
                }

                // Pill Group 5: Updates (when checking/available), Cloud/Self-Host & Right Inspector Toggle
                toolbarPillGroup {
                    if state.isCheckingForUpdates {
                        Button {
                            state.showUpdateModal = true
                        } label: {
                            ProgressView()
                                .controlSize(.mini)
                                .scaleEffect(0.8)
                                .frame(width: 24, height: 24)
                        }
                        .buttonStyle(.plain)
                        .help("Checking for updates…")
                    } else if let upd = state.availableUpdate {
                        Button {
                            state.showUpdateModal = true
                        } label: {
                            Image(systemName: "arrow.down.circle.fill")
                                .font(.system(size: 12.5))
                                .foregroundStyle(QryBasePalette.brandEmerald)
                                .frame(width: 24, height: 24)
                        }
                        .buttonStyle(.plain)
                        .help("QryBase v\(upd.latest_version) update available — click to install")
                    }
                    toolbarIcon("cloud", help: "QryBase Cloud / Self-Host Server") {
                        state.showSelfHostModal = true
                    }
                    toolbarIcon("sidebar.right", help: "Toggle Right Inspector") {
                        state.showRightInspector.toggle()
                    }
                }
            }
            .padding(.horizontal, 10)
        }
        .frame(height: 42)
        .background(t.toolbar)
    }

    private func toolbarIcon(_ systemName: String, disabled: Bool = false, help: String = "", action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: systemName)
                .font(.system(size: 12.5))
                .foregroundStyle(disabled ? t.nullText : t.text.opacity(0.88))
                .frame(width: 24, height: 24)
        }
        .buttonStyle(.plain)
        .disabled(disabled)
        .help(help)
    }

    // MARK: - Left Sidebar (Items | Queries | History)
    private var leftSidebar: some View {
        VStack(spacing: 0) {
            // Centered Pill Segmented Header
            HStack(spacing: 4) {
                ForEach(LeftSidebarTab.allCases, id: \.self) { tab in
                    Button(tab.rawValue) { state.leftTab = tab }
                        .font(.system(size: 11.5, weight: state.leftTab == tab ? .semibold : .regular))
                        .foregroundStyle(state.leftTab == tab ? t.text : t.muted)
                        .padding(.horizontal, 10)
                        .frame(height: 24)
                        .background(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .fill(state.leftTab == tab ? t.hover : Color.clear)
                        )
                        .buttonStyle(.plain)
                }
            }
            .padding(.top, 8)
            .padding(.bottom, 6)
            .padding(.horizontal, 8)

            // Pill Search Input + Filter icon
            HStack(spacing: 6) {
                HStack(spacing: 6) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 11))
                        .foregroundStyle(t.muted)
                    TextField("Search for item...", text: $itemSearch)
                        .textFieldStyle(.plain)
                        .font(.system(size: 11.5))
                        .foregroundStyle(t.text)
                }
                .padding(.horizontal, 9)
                .frame(height: 26)
                .background(t.canvas)
                .overlay(Capsule().stroke(t.border, lineWidth: 1))
                .clipShape(Capsule())

                Button {
                    Task { await state.refreshSchemaAsync() }
                } label: {
                    Image(systemName: "slider.horizontal.3")
                        .font(.system(size: 11.5))
                        .foregroundStyle(t.muted)
                        .frame(width: 22, height: 22)
                }
                .buttonStyle(.plain)
                .help("Refresh Objects")
            }
            .padding(.horizontal, 8)
            .padding(.bottom, 8)

            // Schema switcher for multi-schema PostgreSQL databases
            if state.schemas.count > 1 && state.leftTab == .items {
                HStack(spacing: 6) {
                    Text("Schema:")
                        .font(.system(size: 10.5))
                        .foregroundStyle(t.muted)
                    QBSelectMenu(title: state.activeSchema, icon: "square.stack.3d.up", theme: t, height: 24) {
                        ForEach(state.schemas, id: \.self) { sc in
                            Button(sc) {
                                Task { await state.switchSchemaAsync(sc) }
                            }
                        }
                    }
                }
                .padding(.horizontal, 8)
                .padding(.bottom, 6)
            }

            // Sidebar body
            ScrollView {
                switch state.leftTab {
                case .items:
                    itemsTree
                case .queries:
                    savedQueriesList
                case .history:
                    historyList
                }
            }

            Rectangle().fill(t.border).frame(height: 1)

            // Bottom + footer
            HStack {
                Button {
                    state.openSqlTab()
                } label: {
                    Image(systemName: "plus")
                        .font(.system(size: 12))
                        .foregroundStyle(t.muted)
                }
                .buttonStyle(.plain)
                .help("New SQL Tab")
                Spacer()
                Text("\(state.schema?.tables.count ?? 0) tables")
                    .font(.system(size: 10, design: .monospaced))
                    .foregroundStyle(t.muted)
            }
            .padding(.horizontal, 10)
            .frame(height: 26)

            Rectangle().fill(t.border).frame(height: 1)

            // Always-displayed bottom Team/Org Switcher + User / Sign In / Sign Up Panel
            QryBaseSidebarAccountFooter(state: state)
                .padding(8)
                .background(t.rail.opacity(t.isDark ? 0.55 : 0.45))
        }
        .frame(width: 224)
        .background(t.panel)
    }

    private var savedQueriesList: some View {
        let filtered = state.savedQueries.filter {
            itemSearch.isEmpty
                || $0.title.localizedCaseInsensitiveContains(itemSearch)
                || $0.sql.localizedCaseInsensitiveContains(itemSearch)
        }
        return VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 4) {
                TextField("Save current SQL as...", text: $newQueryTitle)
                    .textFieldStyle(.plain)
                    .font(.system(size: 11))
                    .padding(.horizontal, 6)
                    .frame(height: 22)
                    .background(t.canvas)
                    .overlay(RoundedRectangle(cornerRadius: 4).stroke(t.border, lineWidth: 1))
                    .cornerRadius(4)
                Button("Save") {
                    state.saveCurrentQuery(title: newQueryTitle)
                    newQueryTitle = ""
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                .disabled(newQueryTitle.trimmingCharacters(in: .whitespaces).isEmpty)
            }
            .padding(.horizontal, 8)

            ForEach(filtered) { item in
                HStack(spacing: 4) {
                    Button {
                        state.openSqlTab(withSQL: item.sql)
                    } label: {
                        VStack(alignment: .leading, spacing: 2) {
                            Label(item.title, systemImage: "doc.text")
                                .font(.system(size: 12, weight: .medium))
                                .foregroundStyle(t.text)
                                .lineLimit(1)
                            Text(item.sql.replacingOccurrences(of: "\n", with: " "))
                                .font(.system(size: 10, design: .monospaced))
                                .foregroundStyle(t.muted)
                                .lineLimit(1)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .buttonStyle(.plain)

                    Button {
                        state.deleteSavedQuery(id: item.id)
                    } label: {
                        Image(systemName: "trash")
                            .font(.system(size: 10))
                            .foregroundStyle(t.muted)
                    }
                    .buttonStyle(.plain)
                    .help("Delete Saved Query")
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 4)
            }
        }
    }

    private var historyList: some View {
        let filtered = state.queryHistory.filter {
            itemSearch.isEmpty || $0.localizedCaseInsensitiveContains(itemSearch)
        }
        return VStack(alignment: .leading, spacing: 6) {
            if !state.queryHistory.isEmpty {
                HStack {
                    Spacer()
                    Button("Clear History") { state.clearQueryHistory() }
                        .font(.system(size: 10.5))
                        .foregroundStyle(t.muted)
                        .buttonStyle(.plain)
                }
                .padding(.horizontal, 10)
            }
            if filtered.isEmpty {
                Text("No executed queries yet")
                    .font(.system(size: 11.5))
                    .foregroundStyle(t.muted)
                    .padding(.horizontal, 10)
                    .padding(.top, 12)
            }
            ForEach(Array(filtered.enumerated()), id: \.offset) { _, sql in
                Button {
                    state.openSqlTab(withSQL: sql)
                } label: {
                    Text(sql)
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(t.text)
                        .lineLimit(2)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 4)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .buttonStyle(.plain)
            }
        }
    }

    private var itemsTree: some View {
        let tables = (state.schema?.tables ?? []).filter {
            itemSearch.isEmpty || $0.name.localizedCaseInsensitiveContains(itemSearch)
        }
        let views = (state.schema?.views ?? []).filter {
            itemSearch.isEmpty || $0.name.localizedCaseInsensitiveContains(itemSearch)
        }
        let funcs = (state.schema?.functions ?? []).filter {
            itemSearch.isEmpty || $0.name.localizedCaseInsensitiveContains(itemSearch)
        }
        return LazyVStack(alignment: .leading, spacing: 2) {
            // Functions disclosure group (always visible cleanly like Image 1)
            Button {
                showFunctionsSection.toggle()
            } label: {
                HStack(spacing: 5) {
                    Image(systemName: showFunctionsSection ? "chevron.down" : "chevron.right")
                        .font(.system(size: 9, weight: .semibold))
                        .foregroundStyle(t.muted)
                        .frame(width: 12)
                    Text("Functions")
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundStyle(t.text.opacity(0.86))
                    if !funcs.isEmpty {
                        Text("(\(funcs.count))")
                            .font(.system(size: 10.5))
                            .foregroundStyle(t.muted)
                    }
                    Spacer()
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 4)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            if showFunctionsSection {
                ForEach(funcs) { f in
                    HStack(spacing: 6) {
                        Image(systemName: "function")
                            .font(.system(size: 10.5))
                            .foregroundStyle(t.muted)
                        Text("\(f.name)(\(f.arguments))")
                            .font(.system(size: 11, design: .monospaced))
                            .foregroundStyle(t.text)
                            .lineLimit(1)
                        Spacer()
                    }
                    .padding(.horizontal, 18)
                    .frame(height: 22)
                }
            }

            // Tables disclosure group
            Button {
                showTablesSection.toggle()
            } label: {
                HStack(spacing: 5) {
                    Image(systemName: showTablesSection ? "chevron.down" : "chevron.right")
                        .font(.system(size: 9, weight: .semibold))
                        .foregroundStyle(t.muted)
                        .frame(width: 12)
                    Text("Tables")
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundStyle(t.text.opacity(0.86))
                    if !tables.isEmpty {
                        Text("(\(tables.count))")
                            .font(.system(size: 10.5))
                            .foregroundStyle(t.muted)
                    }
                    Spacer()
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 4)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            if showTablesSection {
                ForEach(tables) { tbl in
                    let isSelected = !state.activeIsSqlTab
                        && state.activeTable == tbl.name
                        && (state.activeConnection?.engine.driverFamily != .postgres || state.activeTableSchema == tbl.schema)
                    let isExpanded = state.expandedTables.contains(tbl.name)

                    HStack(spacing: 4) {
                        Button {
                            if isExpanded {
                                state.expandedTables.remove(tbl.name)
                            } else {
                                state.expandedTables.insert(tbl.name)
                            }
                        } label: {
                            Image(systemName: isExpanded ? "chevron.down" : "chevron.right")
                                .font(.system(size: 9))
                                .foregroundStyle(isSelected ? .white : t.muted)
                                .frame(width: 14)
                        }
                        .buttonStyle(.plain)

                        Image(systemName: "tablecells")
                            .font(.system(size: 11))
                            .foregroundStyle(isSelected ? .white : Color(hex: 0x60A5FA))

                        Text(tbl.name)
                            .font(.system(size: 12, weight: isSelected ? .semibold : .regular))
                            .foregroundStyle(isSelected ? .white : t.text)
                            .lineLimit(1)

                        Spacer()

                        if !tbl.columns.isEmpty {
                            Text("\(tbl.columns.count)")
                                .font(.system(size: 10, design: .monospaced))
                                .foregroundStyle(isSelected ? Color.white.opacity(0.85) : t.muted)
                        }
                    }
                    .padding(.horizontal, 8)
                    .frame(height: 25)
                    .background(isSelected ? env.accent : Color.clear)
                    .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                    .padding(.horizontal, 6)
                    .contentShape(Rectangle())
                    .onTapGesture {
                        NSApp.keyWindow?.makeFirstResponder(nil)
                        Task { await state.openTableTabAsync(tbl.name, schema: tbl.schema) }
                    }

                    // Inline Expandable Columns + Golden PK Key + Right-Aligned Types
                    if isExpanded {
                        ForEach(tbl.columns) { col in
                            HStack(spacing: 5) {
                                if col.is_primary_key {
                                    Image(systemName: "key.fill")
                                        .font(.system(size: 9))
                                        .foregroundStyle(Color(hex: 0xF59E0B))
                                        .frame(width: 12)
                                } else {
                                    Spacer().frame(width: 12)
                                }
                                Text(col.name)
                                    .font(.system(size: 11.5, design: .monospaced))
                                    .foregroundStyle(t.text.opacity(0.9))
                                    .lineLimit(1)
                                Spacer()
                                Text(col.data_type)
                                    .font(.system(size: 10.5, design: .monospaced))
                                    .foregroundStyle(t.muted)
                                    .lineLimit(1)
                            }
                            .padding(.leading, 26)
                            .padding(.trailing, 10)
                            .frame(height: 20)
                        }
                    }
                }
            }

            if !views.isEmpty {
                Button {
                    showViewsSection.toggle()
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: showViewsSection ? "chevron.down" : "chevron.right")
                            .font(.system(size: 9, weight: .semibold))
                            .foregroundStyle(t.muted)
                            .frame(width: 12)
                        Text("Views (\(views.count))")
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(t.text.opacity(0.86))
                        Spacer()
                    }
                    .padding(.horizontal, 10)
                    .padding(.top, 6)
                    .padding(.bottom, 2)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)

                if showViewsSection {
                    ForEach(views) { v in
                        let isSelected = !state.activeIsSqlTab
                            && state.activeTable == v.name
                            && (state.activeConnection?.engine.driverFamily != .postgres || state.activeTableSchema == v.schema)
                        HStack(spacing: 6) {
                            Image(systemName: "eye")
                                .font(.system(size: 10.5))
                                .foregroundStyle(isSelected ? .white : QryBasePalette.brandEmerald)
                            Text(v.name)
                                .font(.system(size: 12))
                                .foregroundStyle(isSelected ? .white : t.text)
                                .lineLimit(1)
                            Spacer()
                        }
                        .padding(.horizontal, 12)
                        .frame(height: 25)
                        .background(isSelected ? env.accent : Color.clear)
                        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                        .padding(.horizontal, 6)
                        .contentShape(Rectangle())
                        .onTapGesture {
                            NSApp.keyWindow?.makeFirstResponder(nil)
                            Task { await state.openTableTabAsync(v.name, schema: v.schema) }
                        }
                    }
                }
            }
        }
    }

    // MARK: - Center Canvas
    private var centerCanvas: some View {
        VStack(spacing: 0) {
            if state.tabs.isEmpty {
                // Calm empty workspace canvas on initial connect (Image 1)
                VStack(spacing: 14) {
                    Spacer()
                    EmptyCanvasEmblem(color: t.text)
                    Text("Select a table or press ⌘E for SQL · ⌘K to open database")
                        .font(.system(size: 12))
                        .foregroundStyle(t.muted.opacity(0.75))
                    Spacer()
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(t.canvas)
            } else {
                // Rounded Pill Tab Bar (34px) with unmistakable active-tab selection & auto-scroll
                ScrollViewReader { proxy in
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            ForEach(state.tabs) { tab in
                                let active = tab.id == activeTab?.id
                                let isSqlTab: Bool = {
                                    if case .sqlEditor = tab.kind { return true }
                                    return false
                                }()
                                WorkspaceTabPill(
                                    title: tab.title,
                                    isSqlTab: isSqlTab,
                                    isActive: active,
                                    envAccent: env.accent,
                                    theme: t,
                                    onSelect: {
                                        NSApp.keyWindow?.makeFirstResponder(nil)
                                        if case .tableData(let sc, let tbl) = tab.kind {
                                            Task { await state.openTableTabAsync(tbl, schema: sc) }
                                        } else {
                                            state.activeTabID = tab.id
                                        }
                                    },
                                    onClose: { state.closeTab(tab.id) }
                                )
                                .id(tab.id)
                            }
                            Spacer()
                        }
                        .padding(.horizontal, 10)
                    }
                    .onChange(of: state.activeTabID) { _, newID in
                        if let newID {
                            withAnimation(.easeOut(duration: 0.15)) {
                                proxy.scrollTo(newID, anchor: .trailing)
                            }
                        }
                    }
                }
                .frame(height: 34)
                .background(t.toolbar)

                Rectangle().fill(t.border).frame(height: 1)

                if case .sqlEditor = activeTab?.kind {
                    sqlEditorSplitView
                } else {
                    tableWorkspaceView
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(t.canvas)
    }

    private var tableWorkspaceView: some View {
        VStack(spacing: 0) {
            if state.showFilterBar {
                let filterColumns: [String] = state.currentColumns.isEmpty
                    ? (state.tableInfo(named: state.activeTable)?.columns.map(\.name) ?? [])
                    : state.currentColumns.map(\.name)
                HStack(spacing: 8) {
                    QBSelectMenu(
                        title: state.filterColumn.isEmpty ? "Column…" : state.filterColumn,
                        theme: t,
                        width: 136,
                        height: 24
                    ) {
                        Button("Column…") { state.filterColumn = "" }
                        ForEach(Array(filterColumns.enumerated()), id: \.offset) { _, colName in
                            Button(colName) { state.filterColumn = colName }
                        }
                    }

                    QBSelectMenu(
                        title: state.filterOp.label,
                        theme: t,
                        width: 118,
                        height: 24
                    ) {
                        ForEach(FilterOperatorChoice.allCases, id: \.self) { op in
                            Button(op.label) { state.filterOp = op }
                        }
                    }

                    if state.filterOp.needsValue {
                        TextField("Value...", text: $state.filterValue)
                            .textFieldStyle(.plain)
                            .frame(width: 170, height: 22)
                            .padding(.horizontal, 6)
                            .background(t.panel)
                            .overlay(RoundedRectangle(cornerRadius: 4).stroke(t.border, lineWidth: 1))
                            .cornerRadius(4)
                            .onSubmit {
                                state.pageOffset = 0
                                if let tbl = state.activeTable {
                                    let sc = state.activeTableSchema
                                    Task { await state.loadTableDataAsync(tbl, schema: sc) }
                                }
                            }
                    }

                    Button("Apply") {
                        state.pageOffset = 0
                        if let tbl = state.activeTable {
                            let sc = state.activeTableSchema
                            Task { await state.loadTableDataAsync(tbl, schema: sc) }
                        }
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))

                    Button("Clear") {
                        state.filterColumn = ""
                        state.filterOp = .contains
                        state.filterValue = ""
                        state.pageOffset = 0
                        if let tbl = state.activeTable {
                            let sc = state.activeTableSchema
                            Task { await state.loadTableDataAsync(tbl, schema: sc) }
                        }
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))

                    Spacer()
                }
                .padding(.horizontal, 10)
                .frame(height: 34)
                .background(t.toolbar)
                Rectangle().fill(t.border).frame(height: 1)
            }

            switch state.bottomMode {
            case .data:
                denseZebraGrid
            case .structure:
                structureGrid
            case .index:
                indexGrid
            }

            Rectangle().fill(t.border).frame(height: 1)

            // Exact Bottom Footer Bar (32px): [ Data ] Structure Index + Row - Row | status | Export Columns Filters < >
            HStack(spacing: 5) {
                ForEach(BottomTableMode.allCases, id: \.self) { mode in
                    let active = state.bottomMode == mode
                    Button(mode.rawValue) { state.bottomMode = mode }
                        .font(.system(size: 11.5, weight: active ? .semibold : .regular))
                        .foregroundStyle(active ? .white : t.muted)
                        .padding(.horizontal, 8)
                        .frame(height: 22)
                        .background(active ? env.accent : Color.clear)
                        .cornerRadius(5)
                        .buttonStyle(.plain)
                }

                Button("+ Row") {
                    state.showInsertRowModal = true
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                .disabled(state.bottomMode != .data || !isEditableTableGrid)

                Button("- Row") {
                    if let idx = state.selectedRowIndex {
                        state.stageDeleteRow(rowIndex: idx)
                    }
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                .disabled(state.bottomMode != .data || !isEditableTableGrid || state.selectedRowIndex == nil)

                Spacer(minLength: 4)

                HStack(spacing: 5) {
                    if state.isBusy {
                        ProgressView()
                            .controlSize(.mini)
                    }
                    Text(state.isBusy && !state.backgroundActivityLabel.isEmpty ? state.backgroundActivityLabel : footerCenterLabel)
                        .font(.system(size: 11, design: .monospaced).monospacedDigit())
                        .foregroundStyle(state.isErrorStatus && !state.isBusy ? Color(hex: 0xE5484D) : (state.pendingCount > 0 && !state.isBusy ? env.accent : t.muted))
                        .lineLimit(1)
                }
                .layoutPriority(1)

                Spacer(minLength: 4)

                Menu("Export") {
                    Button("Export CSV…") { saveExport(format: "csv", ext: "csv") }
                    Button("Export JSON…") { saveExport(format: "json", ext: "json") }
                    Button("Export SQL INSERT…") { saveExport(format: "sql", ext: "sql") }
                    Button("Export Markdown…") { saveExport(format: "markdown", ext: "md") }
                }
                .menuStyle(.borderlessButton)
                .fixedSize()
                .disabled(state.lastResultHandle == 0)

                Button("Columns") {
                    showColumnsPopover.toggle()
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                .popover(isPresented: $showColumnsPopover) {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Visible Columns")
                            .font(.system(size: 12, weight: .semibold))
                        ForEach(Array(state.currentColumns.enumerated()), id: \.offset) { _, col in
                            Toggle(col.name, isOn: Binding(
                                get: { !state.hiddenColumns.contains(col.name) },
                                set: { show in
                                    if show { state.hiddenColumns.remove(col.name) }
                                    else { state.hiddenColumns.insert(col.name) }
                                }
                            ))
                            .font(.system(size: 11.5, design: .monospaced))
                        }
                    }
                    .padding(12)
                    .frame(minWidth: 180)
                }

                Button {
                    state.showFilterBar.toggle()
                    if state.showFilterBar {
                        if state.filterColumn.isEmpty,
                           let first = state.currentColumns.first?.name
                               ?? state.tableInfo(named: state.activeTable)?.columns.first?.name {
                            state.filterColumn = first
                        }
                    } else if (state.hasAppliedFilter || state.isErrorStatus),
                              let tbl = state.activeTable {
                        state.pageOffset = 0
                        let sc = state.activeTableSchema
                        Task { await state.loadTableDataAsync(tbl, schema: sc) }
                    }
                } label: {
                    Label("Filters", systemImage: "magnifyingglass")
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))

                HStack(spacing: 2) {
                    Button {
                        Task { await state.previousPageAsync() }
                    } label: {
                        Image(systemName: "chevron.left").frame(width: 20, height: 20)
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                    .disabled(state.pageOffset == 0)

                    Button {
                        Task { await state.nextPageAsync() }
                    } label: {
                        Image(systemName: "chevron.right").frame(width: 20, height: 20)
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                    .disabled(state.currentRows.count < state.pageSize)
                }
            }
            .padding(.horizontal, 10)
            .frame(height: 32)
            .background(t.rail)
        }
    }

    private var footerCenterLabel: String {
        if state.isErrorStatus {
            return state.statusMessage
        }
        if state.pendingCount > 0 {
            return "\(state.pendingCount) pending · ⌘S"
        }
        if state.currentRows.isEmpty {
            return "0 rows · \(state.lastExecutionMs) ms"
        }
        let start = state.pageOffset + 1
        let end = state.pageOffset + state.currentRows.count
        return "\(start)–\(end) rows · \(state.lastExecutionMs) ms"
    }

    private var denseZebraGrid: some View {
        ScrollView([.horizontal, .vertical]) {
            LazyVStack(alignment: .leading, spacing: 0) {
                // Header row (clickable to sort ASC/DESC)
                HStack(spacing: 0) {
                    Text("#")
                        .font(.system(size: 11, weight: .semibold, design: .monospaced))
                        .foregroundStyle(t.muted)
                        .frame(width: 38, height: 24)
                    Rectangle().fill(t.border).frame(width: 1, height: 24)
                    ForEach(visibleColumnIndices, id: \.self) { colIdx in
                        let col = displayColumns[colIdx]
                        Button {
                            if isTableDataTab {
                                let colName = col.name
                                Task { await state.toggleSortAsync(column: colName) }
                            }
                        } label: {
                            HStack(spacing: 4) {
                                Text(col.name)
                                    .font(.system(size: 11.5, weight: .semibold, design: .monospaced))
                                    .foregroundStyle(t.text)
                                    .lineLimit(1)
                                Spacer()
                                if isTableDataTab && state.sortColumn == col.name {
                                    Image(systemName: state.sortDescending ? "chevron.down" : "chevron.up")
                                        .font(.system(size: 9, weight: .bold))
                                        .foregroundStyle(env.accent)
                                }
                            }
                            .frame(width: 156, height: 24, alignment: .leading)
                            .padding(.horizontal, 8)
                        }
                        .buttonStyle(.plain)
                        Rectangle().fill(t.border).frame(width: 1, height: 24)
                    }
                }
                .background(t.toolbar)
                Rectangle().fill(t.border).frame(height: 1)

                // Ultra-dense 24px zebra rows
                ForEach(displayRows.indices, id: \.self) { rowIdx in
                    gridRowView(rowIdx: rowIdx, row: displayRows[rowIdx])
                }

                // Staged emerald INSERT rows (+ Row) — shown ONLY on table data tabs
                if isTableDataTab {
                    ForEach(state.stagedInsertedRows) { ins in
                        stagedInsertRowView(ins: ins)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func gridRowView(rowIdx: Int, row: [CoreViewportCell]) -> some View {
        let isSelected = displaySelectedRow == rowIdx
        let isDeleted = isTableDataTab && state.deletedRowIndices.contains(rowIdx)
        let rowBg: Color = isDeleted
            ? QryBasePalette.diffDeleteBg
            : (isSelected ? t.hover : (rowIdx.isMultiple(of: 2) ? t.canvas : t.zebra))
        let rowNum = isTableDataTab ? (state.pageOffset + rowIdx + 1) : (rowIdx + 1)

        HStack(spacing: 0) {
            Text("\(rowNum)")
                .font(.system(size: 11, design: .monospaced).monospacedDigit())
                .foregroundStyle(isDeleted ? Color(hex: 0xE5484D) : t.muted)
                .frame(width: 38, height: 24)
            Rectangle().fill(t.border).frame(width: 1, height: 24)

            ForEach(visibleColumnIndices, id: \.self) { colIdx in
                gridCellView(rowIdx: rowIdx, colIdx: colIdx, row: row, isDeleted: isDeleted)
                Rectangle().fill(t.border).frame(width: 1, height: 24)
            }
        }
        .background(rowBg)
        .contextMenu {
            if isEditableTableGrid {
                Button("Stage Delete Row", role: .destructive) {
                    state.stageDeleteRow(rowIndex: rowIdx)
                }
            }
            if state.pendingCount > 0 {
                Button("Preview Staged SQL (⌘S)") { state.openCommitPreview() }
            }
        }
    }

    @ViewBuilder
    private func gridCellView(rowIdx: Int, colIdx: Int, row: [CoreViewportCell], isDeleted: Bool) -> some View {
        let colName = displayColumns[colIdx].name
        let isGenerated = isTableDataTab && state.isGeneratedColumn(colName)
        let cell = colIdx < row.count ? row[colIdx] : CoreViewportCell(null: true, text: "NULL")
        let key = StagedCellKey(rowIndex: rowIdx, colName: colName)
        let stagedVal = isTableDataTab ? state.stagedCells[key] : nil
        let stagedIsNull = isTableDataTab && state.stagedNullCells.contains(key)
        let cellBg = (!isDeleted && stagedVal != nil) ? QryBasePalette.diffEditBg : Color.clear

        Group {
            if isEditableTableGrid && !isDeleted && !isGenerated && editingCell == key {
                TextField("", text: $editDraft)
                    .textFieldStyle(.plain)
                    .font(.system(size: 12, design: .monospaced))
                    .foregroundStyle(t.text)
                    .focused($isEditingCellFocused)
                    .onAppear { isEditingCellFocused = true }
                    .onSubmit {
                        guard editingCell == key else { return }
                        state.stageCellEdit(rowIndex: rowIdx, colIndex: colIdx, newValue: editDraft, isNull: false)
                        editingCell = nil
                    }
                    .onExitCommand { editingCell = nil }
            } else {
                Text(stagedIsNull ? "NULL" : (stagedVal ?? cell.text))
                    .font(.system(size: 12, design: .monospaced).monospacedDigit())
                    .strikethrough(isDeleted)
                    .foregroundStyle((stagedIsNull || (stagedVal == nil && cell.null)) ? t.nullText : t.text)
                    .lineLimit(1)
            }
        }
        .frame(width: 156, height: 24, alignment: .leading)
        .padding(.horizontal, 8)
        .background(cellBg)
        .contentShape(Rectangle())
        .onTapGesture(count: 2) {
            guard isEditableTableGrid, !isDeleted, !isGenerated else { return }
            editDraft = stagedIsNull ? "" : (stagedVal ?? (cell.null ? "" : cell.text))
            editingCell = key
        }
        .onTapGesture(count: 1) {
            if isTableDataTab {
                state.selectedRowIndex = rowIdx
            } else {
                state.sqlSelectedRowIndex = rowIdx
            }
        }
        .contextMenu {
            if isEditableTableGrid && !isDeleted {
                if !isGenerated {
                    Button("Set Cell to NULL") {
                        editingCell = nil
                        state.stageCellEdit(rowIndex: rowIdx, colIndex: colIdx, newValue: "", isNull: true)
                    }
                }
                Button("Stage Delete Row", role: .destructive) {
                    editingCell = nil
                    state.stageDeleteRow(rowIndex: rowIdx)
                }
            }
            if state.pendingCount > 0 {
                Button("Preview Staged SQL (⌘S)") { state.openCommitPreview() }
            }
        }
    }

    private func stagedInsertRowView(ins: CoreStagedInsertEntry) -> some View {
        HStack(spacing: 0) {
            Text("+")
                .font(.system(size: 11, weight: .bold, design: .monospaced))
                .foregroundStyle(QryBasePalette.brandEmerald)
                .frame(width: 38, height: 24)
            Rectangle().fill(t.border).frame(width: 1, height: 24)
            ForEach(visibleColumnIndices, id: \.self) { colIdx in
                let colName = state.currentColumns[colIdx].name
                let val = ins.values[colName] ?? "DEFAULT"
                Text(val)
                    .font(.system(size: 12, design: .monospaced))
                    .foregroundStyle(ins.values[colName] == nil ? t.nullText : t.text)
                    .lineLimit(1)
                    .frame(width: 156, height: 24, alignment: .leading)
                    .padding(.horizontal, 8)
                Rectangle().fill(t.border).frame(width: 1, height: 24)
            }
        }
        .background(QryBasePalette.diffInsertBg)
    }

    private var structureGrid: some View {
        let cols = state.tableInfo(named: state.activeTable)?.columns ?? []
        return List(cols) { col in
            HStack {
                Text(col.name).font(.system(size: 12, design: .monospaced)).foregroundStyle(t.text).frame(width: 160, alignment: .leading)
                Text(col.data_type).font(.system(size: 12, design: .monospaced)).foregroundStyle(t.muted).frame(width: 140, alignment: .leading)
                Text(col.nullable ? "NULL" : "NOT NULL").font(.system(size: 11, design: .monospaced)).foregroundStyle(t.text).frame(width: 90, alignment: .leading)
                Text(col.default_expr ?? "").font(.system(size: 11, design: .monospaced)).foregroundStyle(t.muted).frame(width: 120, alignment: .leading)
                Text(col.is_primary_key ? "PK" : "").font(.system(size: 11, weight: .bold)).foregroundStyle(Color(hex: 0xF59E0B))
                Spacer()
            }
            .listRowBackground(t.canvas)
        }
        .scrollContentBackground(.hidden)
    }

    private var indexGrid: some View {
        let tbl = state.tableInfo(named: state.activeTable)
        let idxs = tbl?.indexes ?? []
        let fks = tbl?.foreign_keys ?? []
        return List {
            Section("Indexes (\(idxs.count))") {
                ForEach(idxs) { idx in
                    HStack {
                        Text(idx.name).font(.system(size: 12, design: .monospaced)).foregroundStyle(t.text).frame(width: 200, alignment: .leading)
                        Text(idx.columns.joined(separator: ", ")).font(.system(size: 12, design: .monospaced)).foregroundStyle(t.text)
                        Spacer()
                        Text(idx.is_unique ? "UNIQUE" : idx.index_type).font(.system(size: 11, design: .monospaced)).foregroundStyle(t.muted)
                    }
                    .listRowBackground(t.canvas)
                }
            }
            if !fks.isEmpty {
                Section("Foreign Keys (\(fks.count))") {
                    ForEach(fks) { fk in
                        HStack {
                            Text(fk.name).font(.system(size: 12, design: .monospaced)).foregroundStyle(t.text).frame(width: 180, alignment: .leading)
                            Text("\(fk.column) → \(fk.ref_table).\(fk.ref_column)")
                                .font(.system(size: 12, design: .monospaced))
                                .foregroundStyle(t.muted)
                            Spacer()
                            if let onDel = fk.on_delete, !onDel.isEmpty {
                                Text("ON DELETE \(onDel)")
                                    .font(.system(size: 10.5, design: .monospaced))
                                    .foregroundStyle(t.muted)
                            }
                        }
                        .listRowBackground(t.canvas)
                    }
                }
            }
        }
        .scrollContentBackground(.hidden)
    }

    // MARK: - SQL Editor Split View (DESIGN_SYSTEM.md §2.3)
    private var sqlEditorSplitView: some View {
        VStack(spacing: 0) {
            if state.showInlineAiBar {
                inlineSqlAiBar
            }

            SyntaxHighlightedQueryEditor(
                text: $state.sqlText,
                selectedRange: $state.inlineAiSelectionRange,
                dialect: state.activeConnection?.syntaxDialect ?? "postgres",
                isDarkMode: state.isDarkMode,
                onAiEditSelection: {
                    state.showInlineAiBar = true
                    state.inlineAiUseSelection = true
                    inlineAiFieldFocused = true
                }
            )
            .frame(minHeight: 168)

            // Exact TablePlus Middle Action Divider (32px): status | Limit | Export | AI | Beautify ⌘I | Run Current ⌘↩
            HStack(spacing: 8) {
                if state.isBusy {
                    ProgressView()
                        .controlSize(.mini)
                }
                Text(state.isBusy && !state.backgroundActivityLabel.isEmpty
                     ? state.backgroundActivityLabel
                     : (state.statusMessage.isEmpty ? "Ready" : state.statusMessage))
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(state.isErrorStatus && !state.isBusy ? Color(hex: 0xE5484D) : t.muted)
                    .lineLimit(1)
                Spacer()

                QBSelectMenu(
                    title: state.sqlRowLimit == 0 ? "No limit" : "Limit \(state.sqlRowLimit)",
                    theme: t,
                    width: 102,
                    height: 24
                ) {
                    Button("No limit") { state.sqlRowLimit = 0 }
                    Button("Limit 100") { state.sqlRowLimit = 100 }
                    Button("Limit 500") { state.sqlRowLimit = 500 }
                    Button("Limit 5000") { state.sqlRowLimit = 5000 }
                }

                Menu("Export") {
                    Button("CSV…") { saveExport(format: "csv", ext: "csv") }
                    Button("JSON…") { saveExport(format: "json", ext: "json") }
                    Button("Markdown…") { saveExport(format: "markdown", ext: "md") }
                }
                .menuStyle(.borderlessButton)
                .fixedSize()
                .disabled(state.sqlResultHandle == 0)

                Button {
                    state.showInlineAiBar.toggle()
                    if state.showInlineAiBar {
                        inlineAiFieldFocused = true
                    }
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "sparkles")
                            .font(.system(size: 10.5))
                            .foregroundStyle(t.isDark ? Color(hex: 0xC084FC) : Color(hex: 0x6D28D9))
                        Text("AI ⌘⇧K")
                    }
                }
                .buttonStyle(VioletAiButtonStyle(isDark: t.isDark, isActive: state.showInlineAiBar))
                .help("Generate or edit selected SQL with AI (⌘⇧K)")

                Button("Beautify ⌘I") { state.beautifyCurrentSQL() }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                Button("Run Current ⌘↩") {
                    Task { await state.runFirstStatementSQLAsync() }
                }
                .buttonStyle(PrimaryEmeraldButtonStyle())
                .disabled(state.isBusy)
                Button("Run All ⇧⌘↩") {
                    Task { await state.runCurrentSQLAsync() }
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                .disabled(state.isBusy)
            }
            .padding(.horizontal, 10)
            .frame(height: 32)
            .background(t.toolbar)
            .overlay(Rectangle().fill(t.border).frame(height: 1), alignment: .top)
            .overlay(Rectangle().fill(t.border).frame(height: 1), alignment: .bottom)

            denseZebraGrid
        }
    }

    // MARK: - Inline SQL AI Query Composer (Selection Context + Verified Generation)
    @ViewBuilder
    private var inlineSqlAiBar: some View {
        let effectiveProvider = state.inlineAiEffectiveProvider
        let hasSelection = QryBaseAppState.selectedSQLSnippet(in: state.sqlText, range: state.inlineAiSelectionRange) != nil
        let selLines = hasSelection ? QryBaseAppState.lineBounds(in: state.sqlText, for: state.inlineAiSelectionRange) : nil
        let usingSelection = hasSelection && state.inlineAiUseSelection
        let engineName = state.activeConnection?.engine.displayName ?? "SQL"

        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 7) {
                Image(systemName: "sparkles")
                    .font(.system(size: 11.5, weight: .semibold))
                    .foregroundStyle(t.isDark ? Color(hex: 0xC084FC) : Color(hex: 0x6D28D9))

                if hasSelection, let lines = selLines {
                    Button {
                        state.inlineAiUseSelection.toggle()
                    } label: {
                        HStack(spacing: 4) {
                            Image(systemName: usingSelection ? "selection.pin.in.out" : "doc.text")
                                .font(.system(size: 9.5))
                            Text(usingSelection
                                 ? (lines.start == lines.end ? "Selection L\(lines.start)" : "Selection L\(lines.start)–\(lines.end)")
                                 : "Full Query")
                                .font(.system(size: 10.5, weight: .medium, design: .monospaced))
                        }
                        .foregroundStyle(usingSelection ? QryBasePalette.brandEmerald : t.muted)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 3)
                        .background(usingSelection ? QryBasePalette.brandEmerald.opacity(0.14) : t.canvas)
                        .overlay(
                            Capsule().stroke(
                                usingSelection ? QryBasePalette.brandEmerald.opacity(0.45) : t.border,
                                lineWidth: 1
                            )
                        )
                        .clipShape(Capsule())
                    }
                    .buttonStyle(.plain)
                    .help(usingSelection
                          ? "AI will update ONLY your highlighted SQL selection (click to switch to full query)"
                          : "Click to scope AI to your highlighted SQL selection")
                }

                TextField(
                    usingSelection
                        ? "Describe how to update the selected \(engineName) fragment…"
                        : "Describe the \(engineName) query you want (verified & simplified)…",
                    text: $state.inlineAiPrompt
                )
                .textFieldStyle(.plain)
                .font(.system(size: 12))
                .foregroundStyle(t.text)
                .focused($inlineAiFieldFocused)
                .onSubmit {
                    guard !state.inlineAiIsLoading else { return }
                    Task { await state.generateInlineSQLAsync() }
                }

                Button {
                    state.showAiSettingsModal = true
                } label: {
                    HStack(spacing: 4) {
                        Circle()
                            .fill(state.isAiProviderConfigured(effectiveProvider) ? QryBasePalette.brandEmerald : Color(hex: 0xD97706))
                            .frame(width: 6, height: 6)
                        if effectiveProvider == .qryBaseFree {
                            if let rem = state.inlineAiDailyRemaining, let lim = state.inlineAiDailyLimit {
                                Text("Free CF · \(rem)/\(lim)")
                            } else {
                                Text("Free CF Daily")
                            }
                        } else {
                            Text(effectiveProvider.shortName)
                        }
                    }
                    .font(.system(size: 10.5, weight: .medium, design: .monospaced))
                    .foregroundStyle(t.muted)
                    .padding(.horizontal, 7)
                    .padding(.vertical, 3)
                    .background(t.canvas)
                    .overlay(Capsule().stroke(t.border, lineWidth: 1))
                    .clipShape(Capsule())
                }
                .buttonStyle(.plain)
                .help(state.hasPersonalAiProviderConfigured
                      ? "Active AI provider: \(effectiveProvider.rawValue) (click to change)"
                      : "Defaulting to QryBase Free Daily Cloudflare AI — click to configure your own OpenAI, Gemini, Claude, Cloudflare, or Ollama key")

                if !state.hasPersonalAiProviderConfigured {
                    Button("Configure AI") {
                        state.showAiSettingsModal = true
                    }
                    .font(.system(size: 10.5, weight: .medium))
                    .foregroundStyle(QryBasePalette.brandEmerald)
                    .buttonStyle(.plain)
                    .help("Configure your own API key or OAuth login")
                }

                Button {
                    Task { await state.generateInlineSQLAsync() }
                } label: {
                    HStack(spacing: 4) {
                        if state.inlineAiIsLoading {
                            ProgressView().controlSize(.mini)
                            Text("Verifying…")
                        } else {
                            Text(usingSelection ? "Update Selection" : "Generate")
                        }
                    }
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                .disabled(state.inlineAiIsLoading || state.inlineAiPrompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .background(Color(hex: 0xA78BFA).opacity(t.isDark ? 0.08 : 0.06))
            .overlay(
                Rectangle().fill(Color(hex: 0xA78BFA).opacity(t.isDark ? 0.28 : 0.22)).frame(height: 1),
                alignment: .bottom
            )

            if !state.inlineAiError.isEmpty {
                HStack(spacing: 8) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.system(size: 11))
                        .foregroundStyle(Color(hex: 0xE5484D))
                    Text(state.inlineAiError)
                        .font(.system(size: 11))
                        .foregroundStyle(Color(hex: 0xE5484D))
                        .lineLimit(3)
                        .textSelection(.enabled)
                    Spacer()
                    if state.inlineAiNeedsConfigPrompt {
                        if state.inlineAiEffectiveProvider != .qryBaseFree {
                            Button("Use Free CF AI") {
                                state.aiProvider = .qryBaseFree
                                Task { await state.generateInlineSQLAsync(forceProvider: .qryBaseFree) }
                            }
                            .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                        }
                        Button("Configure AI…") {
                            state.showAiSettingsModal = true
                        }
                        .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                    }
                    Button {
                        state.inlineAiError = ""
                        state.inlineAiNeedsConfigPrompt = false
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 10))
                            .foregroundStyle(t.muted)
                    }
                    .buttonStyle(.plain)
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .background(t.panel)
                .overlay(Rectangle().fill(t.border).frame(height: 1), alignment: .top)
            }

            if !state.inlineAiCandidateSQL.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    HStack(spacing: 8) {
                        inlineVerificationBadge
                        if state.inlineAiWasSelectionEdit {
                            Text("Selection Replacement")
                                .font(.system(size: 10, weight: .semibold, design: .monospaced))
                                .foregroundStyle(t.muted)
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2)
                                .background(t.canvas)
                                .overlay(Capsule().stroke(t.border, lineWidth: 1))
                                .clipShape(Capsule())
                        }
                        Spacer()
                        if !state.inlineAiUsageNote.isEmpty {
                            Text(state.inlineAiUsageNote)
                                .font(.system(size: 10, design: .monospaced))
                                .foregroundStyle(t.muted)
                        }
                        Button {
                            state.discardInlineAiCandidate()
                        } label: {
                            Image(systemName: "xmark")
                                .font(.system(size: 10))
                                .foregroundStyle(t.muted)
                        }
                        .buttonStyle(.plain)
                        .help("Discard AI suggestion")
                    }

                    ScrollView {
                        Text(state.inlineAiCandidateSQL)
                            .font(.system(size: 11.5, design: .monospaced))
                            .foregroundStyle(t.text)
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(8)
                    }
                    .frame(maxHeight: 136)
                    .background(t.canvas)
                    .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous).stroke(t.border, lineWidth: 1))
                    .cornerRadius(6)

                    if !state.inlineAiExplanation.isEmpty {
                        Text(state.inlineAiExplanation)
                            .font(.system(size: 11))
                            .foregroundStyle(t.muted)
                            .lineLimit(3)
                            .textSelection(.enabled)
                    }

                    HStack(spacing: 7) {
                        Button {
                            state.applyInlineAiCandidate()
                        } label: {
                            HStack(spacing: 4) {
                                Image(systemName: "checkmark")
                                    .font(.system(size: 10.5, weight: .bold))
                                Text(state.inlineAiWasSelectionEdit ? "Replace Selection" : "Apply to Editor")
                                    .font(.system(size: 11.5, weight: .semibold))
                            }
                            .foregroundStyle(.white)
                            .padding(.horizontal, 10)
                            .frame(height: 24)
                            .background(QryBasePalette.brandEmerald)
                            .cornerRadius(5)
                        }
                        .buttonStyle(.plain)

                        if !state.inlineAiWasSelectionEdit {
                            Button("Apply & Run") {
                                state.applyInlineAiCandidate()
                                Task { await state.runCurrentSQLAsync() }
                            }
                            .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                        } else {
                            Button("Open in New Tab") {
                                let sql = state.inlineAiCandidateSQL
                                state.discardInlineAiCandidate()
                                state.openSqlTab(withSQL: sql)
                            }
                            .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                        }

                        if case .failed = state.inlineAiVerification {
                            Button("Retry Fix") {
                                Task { await state.generateInlineSQLAsync(taskMode: "fix") }
                            }
                            .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                        }

                        Button("Copy") {
                            NSPasteboard.general.clearContents()
                            NSPasteboard.general.setString(state.inlineAiCandidateSQL, forType: .string)
                            state.setStatus("Copied generated SQL to clipboard")
                        }
                        .buttonStyle(NeutralOutlineButtonStyle(theme: t))

                        Spacer()

                        Button("Discard") {
                            state.discardInlineAiCandidate()
                        }
                        .font(.system(size: 11))
                        .foregroundStyle(t.muted)
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 8)
                .background(t.panel)
                .overlay(Rectangle().fill(t.border).frame(height: 1), alignment: .top)
            }
        }
        .overlay(Rectangle().fill(t.border).frame(height: 1), alignment: .bottom)
    }

    @ViewBuilder
    private var inlineVerificationBadge: some View {
        switch state.inlineAiVerification {
        case .none:
            EmptyView()
        case .verifying:
            HStack(spacing: 5) {
                ProgressView().controlSize(.mini)
                Text("Verifying against live engine…")
                    .font(.system(size: 10.5, weight: .medium))
                    .foregroundStyle(t.muted)
            }
        case .verified(_, let detail, _):
            HStack(spacing: 4) {
                Image(systemName: "checkmark.seal.fill")
                    .font(.system(size: 11))
                    .foregroundStyle(QryBasePalette.brandEmerald)
                Text(detail)
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(QryBasePalette.brandEmerald)
            }
        case .syntaxChecked(let detail):
            HStack(spacing: 4) {
                Image(systemName: "checkmark.circle")
                    .font(.system(size: 11))
                    .foregroundStyle(Color(hex: 0xD97706))
                Text(detail)
                    .font(.system(size: 10.5, weight: .medium))
                    .foregroundStyle(Color(hex: 0xD97706))
            }
        case .failed(let msg):
            HStack(spacing: 4) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .font(.system(size: 11))
                    .foregroundStyle(Color(hex: 0xE5484D))
                Text("Engine check failed: \(msg)")
                    .font(.system(size: 10.5, weight: .medium))
                    .foregroundStyle(Color(hex: 0xE5484D))
                    .lineLimit(2)
            }
        }
    }

    // MARK: - Right Inspector (Details | Assistant)
    private var rightInspector: some View {
        VStack(spacing: 0) {
            HStack(spacing: 4) {
                ForEach(RightInspectorTab.allCases, id: \.self) { tab in
                    Button(tab.rawValue) { state.rightTab = tab }
                        .font(.system(size: 11.5, weight: state.rightTab == tab ? .semibold : .regular))
                        .foregroundStyle(state.rightTab == tab ? t.text : t.muted)
                        .padding(.horizontal, 12)
                        .frame(height: 24)
                        .background(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .fill(state.rightTab == tab ? t.hover : Color.clear)
                        )
                        .buttonStyle(.plain)
                }
            }
            .padding(.top, 8)
            .padding(.bottom, 6)
            .padding(.horizontal, 8)

            if state.rightTab == .details {
                HStack(spacing: 6) {
                    HStack(spacing: 6) {
                        Image(systemName: "magnifyingglass")
                            .font(.system(size: 11))
                            .foregroundStyle(t.muted)
                        TextField("Search for field...", text: $fieldSearch)
                            .textFieldStyle(.plain)
                            .font(.system(size: 11.5))
                            .foregroundStyle(t.text)
                    }
                    .padding(.horizontal, 9)
                    .frame(height: 26)
                    .background(t.canvas)
                    .overlay(Capsule().stroke(t.border, lineWidth: 1))
                    .clipShape(Capsule())

                    Image(systemName: "slider.horizontal.3")
                        .font(.system(size: 11.5))
                        .foregroundStyle(t.muted)
                        .frame(width: 20, height: 20)
                }
                .padding(.horizontal, 8)
                .padding(.bottom, 8)
            }

            if state.rightTab == .details && displaySelectedRow == nil && (!isTableDataTab || state.tableInfo(named: state.activeTable)?.stats == nil) {
                Spacer()
                Text("No row selected")
                    .font(.system(size: 12.5))
                    .foregroundStyle(t.muted)
                Spacer()
            } else {
                ScrollView {
                    if state.rightTab == .details {
                        detailsInspectorBody
                    } else {
                        assistantInspectorBody
                    }
                }
            }
        }
        .frame(width: 228)
        .background(t.panel)
    }

    private var detailsInspectorBody: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let rowIdx = displaySelectedRow, rowIdx < displayRows.count {
                ForEach(displayColumns.indices, id: \.self) { colIdx in
                    let col = displayColumns[colIdx]
                    if fieldSearch.isEmpty || col.name.localizedCaseInsensitiveContains(fieldSearch) {
                        let key = StagedCellKey(rowIndex: rowIdx, colName: col.name)
                        let stagedVal = isTableDataTab ? state.stagedCells[key] : nil
                        let stagedIsNull = isTableDataTab && state.stagedNullCells.contains(key)
                        let cell = colIdx < displayRows[rowIdx].count
                            ? displayRows[rowIdx][colIdx]
                            : CoreViewportCell(null: true, text: "NULL")
                        inspectorField(
                            label: (stagedVal != nil || stagedIsNull) ? "\(col.name) (staged)" : col.name,
                            value: stagedIsNull ? "NULL" : (stagedVal ?? cell.text),
                            muted: stagedIsNull || (stagedVal == nil && cell.null),
                            staged: stagedVal != nil || stagedIsNull
                        )
                    }
                }
            } else if isTableDataTab, let tbl = state.tableInfo(named: state.activeTable), let st = tbl.stats {
                inspectorField(label: "table", value: tbl.name)
                inspectorField(label: "columns", value: "\(tbl.columns.count)")
                inspectorField(label: "data_size", value: ByteCountFormatter.string(fromByteCount: Int64(clamping: st.data_size_bytes), countStyle: .file))
                inspectorField(label: "index_size", value: ByteCountFormatter.string(fromByteCount: Int64(clamping: st.index_size_bytes), countStyle: .file))
                inspectorField(label: "total_size", value: ByteCountFormatter.string(fromByteCount: Int64(clamping: st.total_size_bytes), countStyle: .file))
                inspectorField(label: "comment", value: st.comment ?? "EMPTY", muted: st.comment == nil)
            } else {
                Text("Select a row to inspect fields")
                    .font(.system(size: 12))
                    .foregroundStyle(t.muted)
                    .frame(maxWidth: .infinity, alignment: .center)
                    .padding(.top, 40)
            }
        }
        .padding(.horizontal, 10)
    }

    private func inspectorField(label: String, value: String, muted: Bool = false, staged: Bool = false) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(label)
                .font(.system(size: 11, design: .monospaced))
                .foregroundStyle(staged ? Color(hex: 0xD97706) : t.muted)
            Text(value)
                .font(.system(size: 12, design: .monospaced))
                .foregroundStyle(muted ? t.nullText : t.text)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(6)
                .background(staged ? QryBasePalette.diffEditBg : t.canvas)
                .overlay(RoundedRectangle(cornerRadius: 4).stroke(t.border, lineWidth: 1))
                .cornerRadius(4)
        }
    }

    private var assistantInspectorBody: some View {
        let activeSettings = state.aiSettings(for: state.aiProvider)
        let configured = state.isAiProviderConfigured(state.aiProvider)

        return VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 6) {
                Circle()
                    .fill(configured ? t.emerald : Color(hex: 0xD97706))
                    .frame(width: 7, height: 7)
                VStack(alignment: .leading, spacing: 1) {
                    Text(state.aiProvider.shortName)
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(t.text)
                        .lineLimit(1)
                    Text(state.aiProvider == .localOffline
                         ? "Offline schema helper"
                         : "\(activeSettings.model)\(activeSettings.authMode == .oauth && state.aiProvider.supportsOAuth ? " · OAuth" : "")")
                        .font(.system(size: 10, design: .monospaced))
                        .foregroundStyle(t.muted)
                        .lineLimit(1)
                }
                Spacer()
                Button {
                    state.showAiSettingsModal = true
                } label: {
                    Image(systemName: "gearshape")
                        .font(.system(size: 12))
                        .foregroundStyle(t.muted)
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                .help("Configure AI Providers, API Keys & Browser Sign-In")
            }

            HStack(spacing: 6) {
                QBSelectMenu(title: state.aiProvider.shortName, icon: "sparkles", theme: t, height: 26) {
                    ForEach(AiProviderChoice.allCases, id: \.self) { p in
                        Button(p.shortName) { state.aiProvider = p }
                    }
                }

                QBSelectMenu(title: state.aiPrivacy.rawValue, icon: "lock.shield", theme: t, height: 26) {
                    ForEach(AiPrivacyChoice.allCases, id: \.self) { p in
                        Button(p.rawValue) { state.aiPrivacy = p }
                    }
                }
            }

            if !configured {
                HStack(spacing: 8) {
                    Text(state.aiProvider == .anthropic
                         ? "Add Anthropic API key to use Claude."
                         : "Add API key or sign in to use \(state.aiProvider.shortName).")
                        .font(.system(size: 10.5))
                        .foregroundStyle(t.muted)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 4)
                    Button("Setup") {
                        state.showAiSettingsModal = true
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                }
                .padding(8)
                .background(t.canvas)
                .overlay(RoundedRectangle(cornerRadius: 5).stroke(t.border, lineWidth: 1))
                .cornerRadius(5)
            }

            if state.aiPrivacy == .ask {
                Toggle("Allow schema metadata for this session", isOn: $state.aiSessionApproved)
                    .toggleStyle(.checkbox)
                    .font(.system(size: 11))
                    .foregroundStyle(t.muted)
            }

            HStack(spacing: 5) {
                Button("Fix SQL") {
                    state.aiPrompt = "Fix any syntax or logic issues in my current query and return corrected SQL."
                    Task { await state.generateAssistantResponseAsync(includeCurrentSQL: true) }
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                .disabled(state.aiIsLoading || state.sqlText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)

                Button("Explain") {
                    state.aiPrompt = "Explain what my current query does and suggest any index or performance improvements."
                    Task { await state.generateAssistantResponseAsync(includeCurrentSQL: true) }
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                .disabled(state.aiIsLoading || state.sqlText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)

                Button("Optimize") {
                    state.aiPrompt = "Optimize my current query for this database schema."
                    Task { await state.generateAssistantResponseAsync(includeCurrentSQL: true) }
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                .disabled(state.aiIsLoading || state.sqlText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }

            TextField("Ask for SQL (e.g. top customers by revenue)", text: $state.aiPrompt, axis: .vertical)
                .textFieldStyle(.plain)
                .font(.system(size: 11.5))
                .padding(7)
                .frame(minHeight: 56, alignment: .topLeading)
                .background(t.canvas)
                .overlay(RoundedRectangle(cornerRadius: 5).stroke(t.border, lineWidth: 1))
                .cornerRadius(5)

            HStack(spacing: 8) {
                Button {
                    Task {
                        await state.generateAssistantResponseAsync(includeCurrentSQL: state.activeIsSqlTab)
                    }
                } label: {
                    HStack(spacing: 5) {
                        if state.aiIsLoading {
                            ProgressView().controlSize(.mini)
                        } else {
                            Image(systemName: "sparkles")
                                .font(.system(size: 11))
                        }
                        Text(state.aiIsLoading ? "Thinking…" : "Ask \(state.aiProvider.shortName)")
                    }
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                .disabled(state.aiIsLoading || state.aiPrompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)

                Spacer()

                if !state.aiResponse.isEmpty || !state.aiErrorMessage.isEmpty {
                    Button {
                        state.aiResponse = ""
                        state.aiExtractedSQL = ""
                        state.aiErrorMessage = ""
                        state.aiUsageSummary = ""
                        state.aiResponseIsSQL = false
                    } label: {
                        Text("Clear")
                            .font(.system(size: 10.5))
                            .foregroundStyle(t.muted)
                    }
                    .buttonStyle(.plain)
                }
            }

            if !state.aiErrorMessage.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Text(state.aiErrorMessage)
                        .font(.system(size: 11))
                        .foregroundStyle(Color(hex: 0xE5484D))
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                    Button("Open AI Settings…") {
                        state.showAiSettingsModal = true
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                }
                .padding(8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(t.canvas)
                .overlay(RoundedRectangle(cornerRadius: 5).stroke(Color(hex: 0xE5484D).opacity(0.45), lineWidth: 1))
                .cornerRadius(5)
            }

            if !state.aiExtractedSQL.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Text(state.aiExtractedSQL)
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(t.text)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(8)
                        .background(t.canvas)
                        .overlay(RoundedRectangle(cornerRadius: 5).stroke(t.border, lineWidth: 1))
                        .cornerRadius(5)

                    HStack(spacing: 6) {
                        if state.activeIsSqlTab && state.inlineAiSelectionRange.length > 0 {
                            Button("Replace Selection") {
                                state.sqlText = QryBaseAppState.spliceSelection(
                                    fullSQL: state.sqlText,
                                    range: state.inlineAiSelectionRange,
                                    replacement: state.aiExtractedSQL
                                )
                                state.setStatus("Replaced selected SQL from Assistant")
                            }
                            .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                        }
                        Button("Open in SQL Editor") {
                            state.openSqlTab(withSQL: state.aiExtractedSQL)
                        }
                        .buttonStyle(NeutralOutlineButtonStyle(theme: t))

                        Button("Copy") {
                            NSPasteboard.general.clearContents()
                            NSPasteboard.general.setString(state.aiExtractedSQL, forType: .string)
                            state.setStatus("Copied SQL to clipboard")
                        }
                        .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                    }
                }
            }

            if !state.aiResponse.isEmpty && state.aiResponse != state.aiExtractedSQL {
                Text(state.aiResponse)
                    .font(.system(size: 11.5))
                    .foregroundStyle(t.text.opacity(0.92))
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(8)
                    .background(t.canvas)
                    .overlay(RoundedRectangle(cornerRadius: 5).stroke(t.border, lineWidth: 1))
                    .cornerRadius(5)
            }

            if !state.aiUsageSummary.isEmpty {
                Text(state.aiUsageSummary)
                    .font(.system(size: 10, design: .monospaced))
                    .foregroundStyle(t.muted)
            }
        }
        .padding(10)
    }

    private func saveExport(format: String, ext: String) {
        guard let output = state.exportCurrentResult(format: format) else { return }
        let panel = NSSavePanel()
        panel.title = "Export Result as \(format.uppercased())"
        let baseName = state.activeIsSqlTab ? "query_result" : (state.activeTable ?? "query_result")
        panel.nameFieldStringValue = "\(baseName).\(ext)"
        switch format {
        case "csv":
            panel.allowedContentTypes = [.commaSeparatedText]
        case "json":
            panel.allowedContentTypes = [.json]
        default:
            panel.allowedContentTypes = [UTType(filenameExtension: ext) ?? .plainText]
        }
        if panel.runModal() == .OK, let url = panel.url {
            do {
                try output.write(to: url, atomically: true, encoding: .utf8)
                state.setStatus("Exported \(format.uppercased()) to \(url.lastPathComponent)")
            } catch {
                state.setError("Export failed: \(error.localizedDescription)")
            }
        }
    }
}
