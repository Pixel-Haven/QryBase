import AppKit
import QryBaseKit
import SwiftUI
import UniformTypeIdentifiers

/// Exact 5-Zone TablePlus Workspace (`docs/DESIGN_SYSTEM.md` §2.2 & §2.3).
/// Pure neutral charcoal (`#191919`–`#232323`) & pure neutral light (`#FFFFFF`–`#DCDCDC`)
/// with dynamic environment chrome (`PRODUCTION`, `STAGING`, `LOCAL`).
struct WorkspaceView: View {
    @ObservedObject var state: QryBaseAppState
    @State private var itemSearch: String = ""
    @State private var fieldSearch: String = ""
    @State private var editingCell: StagedCellKey?
    @State private var editDraft: String = ""
    @FocusState private var isEditingCellFocused: Bool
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
            // ZONE 1: Top Single-Row Toolbar (40px, full-width env banner)
            topToolbar

            Rectangle().fill(t.border).frame(height: 1)

            HStack(spacing: 0) {
                // ZONE 2: Far-Left Slim Vertical DB Rail (46px)
                databaseRail

                Rectangle().fill(t.border).frame(width: 1)

                // ZONE 3: Left Object Sidebar (220px, Items | Queries | History)
                if state.showLeftSidebar {
                    leftSidebar
                    Rectangle().fill(t.border).frame(width: 1)
                }

                // ZONE 4: Center Canvas
                centerCanvas

                // ZONE 5: Right Inspector Sidebar (220px, Details | Assistant)
                if state.showRightInspector {
                    Rectangle().fill(t.border).frame(width: 1)
                    rightInspector
                }
            }
        }
        .background(t.canvas)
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

    // MARK: - Zone 1: Top Toolbar
    private var topToolbar: some View {
        HStack(spacing: 8) {
            // Traffic-light breathing space on hiddenTitleBar
            Spacer().frame(width: 66)

            // Cluster 1: Sidebar & Safe Mode Selector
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
                    .font(.system(size: 13))
                    .foregroundStyle(state.activeConnection?.safeMode == "off" ? t.muted : env.accent)
                    .frame(width: 24, height: 24)
            }
            .menuStyle(.borderlessButton)
            .fixedSize()
            .help("Safe Mode Level: \((state.activeConnection?.safeMode ?? "alert").uppercased())")

            // Cluster 2: Staged Actions (Undo / Redo / Discard / Preview SQL / Commit)
            toolbarIcon("arrow.uturn.backward", disabled: !state.canUndo, help: "Undo Staged Change (⌥⌘Z)") {
                state.undoStagedChange()
            }
            toolbarIcon("arrow.uturn.forward", disabled: !state.canRedo, help: "Redo Staged Change (⇧⌥⌘Z)") {
                state.redoStagedChange()
            }
            toolbarIcon("xmark.circle", disabled: state.pendingCount == 0, help: "Discard All Staged Changes (⇧⌘⌫)") {
                state.discardStagedChanges()
            }
            toolbarIcon("eye", disabled: state.pendingCount == 0, help: "Preview Staged SQL") {
                state.openCommitPreview()
            }
            Button {
                state.openCommitPreview()
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: "checkmark.circle")
                    if state.pendingCount > 0 {
                        Text("\(state.pendingCount)")
                            .font(.system(size: 10, weight: .bold).monospacedDigit())
                    }
                }
                .foregroundStyle(state.pendingCount > 0 ? env.accent : t.muted)
                .padding(.horizontal, 6)
                .frame(height: 24)
            }
            .buttonStyle(.plain)
            .disabled(state.pendingCount == 0)
            .help("Commit Staged Changes (⌘S)")

            // Cluster 3: Back to Connections / Open DB / New SQL
            toolbarIcon("powerplug", help: "Connection Manager (⇧⌘K)") {
                state.closeActiveSession()
            }
            toolbarIcon("cylinder.split.1x2", help: "Switch Database (⌘K)") {
                state.showOpenDatabaseModal = true
            }
            Button("SQL") { state.openSqlTab() }
                .font(.system(size: 10.5, weight: .bold, design: .monospaced))
                .foregroundStyle(t.text)
                .padding(.horizontal, 7)
                .frame(height: 22)
                .background(t.hover)
                .overlay(RoundedRectangle(cornerRadius: 4).stroke(t.border, lineWidth: 1))
                .cornerRadius(4)
                .buttonStyle(.plain)
                .help("New SQL Query Tab (⌘E)")

            // Center Wide Solid Environment Banner
            HStack {
                Spacer(minLength: 4)
                Text("\(env.label) | \(state.activeConnection?.engineBadge ?? "DB") : \(state.activeConnection?.name ?? "QryBase") : \(state.activeDatabase) : \(activeTab?.title ?? "")")
                    .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                    .foregroundStyle(.white)
                    .lineLimit(1)
                Spacer(minLength: 4)
            }
            .frame(maxWidth: .infinity)
            .frame(height: 26)
            .background(env.bannerBackground)
            .overlay(RoundedRectangle(cornerRadius: 6).stroke(env.bannerBorder, lineWidth: 1))
            .cornerRadius(6)

            // Far-Right Utility Cluster
            toolbarIcon("arrow.clockwise", help: "Reload Schema & Table") {
                state.refreshSchema()
                if isTableDataTab, let tbl = state.activeTable {
                    state.loadTableData(tbl, schema: state.activeTableSchema)
                }
            }
            toolbarIcon(state.isDarkMode ? "sun.max" : "moon", help: "Toggle Dark / Light Theme (⇧⌘L)") {
                state.isDarkMode.toggle()
            }
            toolbarIcon("command", help: "Open Anything (⌘P)") {
                state.showOpenAnythingModal = true
            }
            toolbarIcon("sidebar.right", help: "Toggle Right Inspector") {
                state.showRightInspector.toggle()
            }
        }
        .padding(.horizontal, 10)
        .frame(height: 40)
        .background(t.toolbar)
    }

    private func toolbarIcon(_ systemName: String, disabled: Bool = false, help: String = "", action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: systemName)
                .font(.system(size: 13))
                .foregroundStyle(disabled ? t.nullText : t.text.opacity(0.88))
                .frame(width: 24, height: 24)
        }
        .buttonStyle(.plain)
        .disabled(disabled)
        .help(help)
    }

    // MARK: - Zone 2: Vertical DB Rail
    private var databaseRail: some View {
        VStack(spacing: 12) {
            ScrollView(.vertical, showsIndicators: false) {
                VStack(spacing: 10) {
                    ForEach(state.databases, id: \.self) { db in
                        Button {
                            state.switchDatabase(db)
                        } label: {
                            VStack(spacing: 3) {
                                Image(systemName: "cylinder.fill")
                                    .font(.system(size: 17))
                                    .foregroundStyle(db == state.activeDatabase ? env.accent : env.accent.opacity(0.45))
                                Text(db)
                                    .font(.system(size: 8.5))
                                    .foregroundStyle(db == state.activeDatabase ? t.text : t.muted)
                                    .lineLimit(1)
                            }
                            .frame(width: 40, height: 42)
                            .background(db == state.activeDatabase ? t.hover : Color.clear)
                            .cornerRadius(6)
                        }
                        .buttonStyle(.plain)
                        .help("Switch to database \(db)")
                    }
                }
            }
            Spacer()
            Button {
                state.showSelfHostModal = true
            } label: {
                Image(systemName: "cloud")
                    .font(.system(size: 13))
                    .foregroundStyle(state.isSelfHosted ? QryBasePalette.brandEmerald : t.muted)
            }
            .buttonStyle(.plain)
            .help("QryBase Cloud / Self-Host Server")
            .padding(.bottom, 10)
        }
        .padding(.top, 10)
        .frame(width: 46)
        .frame(maxHeight: .infinity)
        .background(t.rail)
    }

    // MARK: - Zone 3: Left Sidebar (Items | Queries | History)
    private var leftSidebar: some View {
        VStack(spacing: 0) {
            // Segmented Header
            HStack(spacing: 2) {
                ForEach(LeftSidebarTab.allCases, id: \.self) { tab in
                    Button(tab.rawValue) { state.leftTab = tab }
                        .font(.system(size: 11.5, weight: state.leftTab == tab ? .semibold : .regular))
                        .foregroundStyle(state.leftTab == tab ? t.text : t.muted)
                        .frame(maxWidth: .infinity)
                        .frame(height: 22)
                        .background(state.leftTab == tab ? t.border : Color.clear)
                        .cornerRadius(5)
                        .buttonStyle(.plain)
                }
            }
            .padding(6)

            // Search input
            HStack(spacing: 6) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 11))
                    .foregroundStyle(t.muted)
                TextField("Search for item...", text: $itemSearch)
                    .textFieldStyle(.plain)
                    .font(.system(size: 11.5))
                    .foregroundStyle(t.text)
            }
            .padding(.horizontal, 8)
            .frame(height: 24)
            .background(t.canvas)
            .overlay(RoundedRectangle(cornerRadius: 5).stroke(t.border, lineWidth: 1))
            .cornerRadius(5)
            .padding(.horizontal, 8)
            .padding(.bottom, 8)

            // Schema switcher for multi-schema PostgreSQL databases
            if state.schemas.count > 1 && state.leftTab == .items {
                HStack(spacing: 6) {
                    Text("Schema:")
                        .font(.system(size: 10.5))
                        .foregroundStyle(t.muted)
                    Picker("Schema", selection: Binding(
                        get: { state.activeSchema },
                        set: { state.switchSchema($0) }
                    )) {
                        ForEach(state.schemas, id: \.self) { sc in
                            Text(sc).tag(sc)
                        }
                    }
                    .labelsHidden()
                    .frame(maxWidth: .infinity)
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
            .frame(height: 28)
        }
        .frame(width: 220)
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
            Text("⌄ Tables (\(tables.count))")
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(t.muted)
                .padding(.horizontal, 10)
                .padding(.vertical, 4)

            ForEach(tables) { tbl in
                let isSelected = state.activeTable == tbl.name
                    && (state.activeConnection?.engine != .postgres || state.activeTableSchema == tbl.schema)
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
                }
                .padding(.horizontal, 8)
                .frame(height: 24)
                .background(isSelected ? env.accent : Color.clear)
                .cornerRadius(5)
                .padding(.horizontal, 6)
                .contentShape(Rectangle())
                .onTapGesture {
                    state.openTableTab(tbl.name, schema: tbl.schema)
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

            if !views.isEmpty {
                Text("⌄ Views (\(views.count))")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(t.muted)
                    .padding(.horizontal, 10)
                    .padding(.top, 8)
                    .padding(.bottom, 2)
                ForEach(views) { v in
                    let isSelected = state.activeTable == v.name
                        && (state.activeConnection?.engine != .postgres || state.activeTableSchema == v.schema)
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
                    .frame(height: 24)
                    .background(isSelected ? env.accent : Color.clear)
                    .cornerRadius(5)
                    .padding(.horizontal, 6)
                    .contentShape(Rectangle())
                    .onTapGesture { state.openTableTab(v.name, schema: v.schema) }
                }
            }

            if !funcs.isEmpty {
                Text("⌄ Functions (\(funcs.count))")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(t.muted)
                    .padding(.horizontal, 10)
                    .padding(.top, 8)
                    .padding(.bottom, 2)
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
                    .padding(.horizontal, 12)
                    .frame(height: 22)
                }
            }
        }
    }

    // MARK: - Zone 4: Center Canvas
    private var centerCanvas: some View {
        VStack(spacing: 0) {
            // Tab Bar (30px) with Close buttons
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(state.tabs) { tab in
                        let active = tab.id == activeTab?.id
                        HStack(spacing: 6) {
                            Text(tab.title)
                                .font(.system(size: 11.5, weight: active ? .medium : .regular))
                                .foregroundStyle(active ? t.text : t.muted)
                            Button {
                                state.closeTab(tab.id)
                            } label: {
                                Image(systemName: "xmark")
                                    .font(.system(size: 8.5, weight: .semibold))
                                    .foregroundStyle(t.muted)
                            }
                            .buttonStyle(.plain)
                        }
                        .padding(.horizontal, 10)
                        .frame(height: 22)
                        .background(active ? t.border : t.panel)
                        .cornerRadius(5)
                        .onTapGesture {
                            if case .tableData(let sc, let tbl) = tab.kind {
                                state.openTableTab(tbl, schema: sc)
                            } else {
                                state.activeTabID = tab.id
                            }
                        }
                    }
                    Spacer()
                }
                .padding(.horizontal, 10)
            }
            .frame(height: 30)
            .background(t.toolbar)

            Rectangle().fill(t.border).frame(height: 1)

            if case .sqlEditor = activeTab?.kind {
                sqlEditorSplitView
            } else {
                tableWorkspaceView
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
                    Picker("Column", selection: $state.filterColumn) {
                        Text("Column…").tag("")
                        ForEach(Array(filterColumns.enumerated()), id: \.offset) { _, colName in
                            Text(colName).tag(colName)
                        }
                    }
                    .labelsHidden()
                    .frame(width: 130)

                    Picker("Operator", selection: $state.filterOp) {
                        ForEach(FilterOperatorChoice.allCases, id: \.self) { op in
                            Text(op.label).tag(op)
                        }
                    }
                    .labelsHidden()
                    .frame(width: 115)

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
                                if let tbl = state.activeTable { state.loadTableData(tbl) }
                            }
                    }

                    Button("Apply") {
                        state.pageOffset = 0
                        if let tbl = state.activeTable { state.loadTableData(tbl) }
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))

                    Button("Clear") {
                        state.filterColumn = ""
                        state.filterOp = .contains
                        state.filterValue = ""
                        state.pageOffset = 0
                        if let tbl = state.activeTable { state.loadTableData(tbl, schema: state.activeTableSchema) }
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

                Text(footerCenterLabel)
                    .font(.system(size: 11, design: .monospaced).monospacedDigit())
                    .foregroundStyle(state.isErrorStatus ? Color(hex: 0xE5484D) : (state.pendingCount > 0 ? env.accent : t.muted))
                    .lineLimit(1)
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
                        state.loadTableData(tbl, schema: state.activeTableSchema)
                    }
                } label: {
                    Label("Filters", systemImage: "magnifyingglass")
                }
                .buttonStyle(NeutralOutlineButtonStyle(theme: t))

                HStack(spacing: 2) {
                    Button {
                        state.previousPage()
                    } label: {
                        Image(systemName: "chevron.left").frame(width: 20, height: 20)
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                    .disabled(state.pageOffset == 0)

                    Button {
                        state.nextPage()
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
                                state.toggleSort(column: col.name)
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
            TextEditor(text: $state.sqlText)
                .font(.system(size: 12.5, design: .monospaced))
                .autocorrectionDisabled(true)
                .scrollContentBackground(.hidden)
                .background(t.canvas)
                .foregroundStyle(t.text)
                .padding(10)
                .frame(minHeight: 190)

            // Exact TablePlus Middle Action Divider (32px): status | Limit | Export | Beautify ⌘I | Run Current ⌘↩
            HStack(spacing: 8) {
                Text(state.statusMessage.isEmpty ? "Ready" : state.statusMessage)
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(state.isErrorStatus ? Color(hex: 0xE5484D) : t.muted)
                    .lineLimit(1)
                Spacer()

                Picker("Limit", selection: $state.sqlRowLimit) {
                    Text("No limit").tag(0)
                    Text("Limit 100").tag(100)
                    Text("Limit 500").tag(500)
                    Text("Limit 5000").tag(5000)
                }
                .labelsHidden()
                .frame(width: 96)

                Menu("Export") {
                    Button("CSV…") { saveExport(format: "csv", ext: "csv") }
                    Button("JSON…") { saveExport(format: "json", ext: "json") }
                    Button("Markdown…") { saveExport(format: "markdown", ext: "md") }
                }
                .menuStyle(.borderlessButton)
                .fixedSize()
                .disabled(state.sqlResultHandle == 0)

                Button("Beautify ⌘I") { state.beautifyCurrentSQL() }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                Button("Run Current ⌘↩") { state.runFirstStatementSQL() }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                Button("Run All ⇧⌘↩") { state.runCurrentSQL() }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
            }
            .padding(.horizontal, 10)
            .frame(height: 32)
            .background(t.toolbar)
            .overlay(Rectangle().fill(t.border).frame(height: 1), alignment: .top)
            .overlay(Rectangle().fill(t.border).frame(height: 1), alignment: .bottom)

            denseZebraGrid
        }
    }

    // MARK: - Zone 5: Right Inspector (Details | Assistant)
    private var rightInspector: some View {
        VStack(spacing: 0) {
            HStack(spacing: 2) {
                ForEach(RightInspectorTab.allCases, id: \.self) { tab in
                    Button(tab.rawValue) { state.rightTab = tab }
                        .font(.system(size: 11.5, weight: state.rightTab == tab ? .semibold : .regular))
                        .foregroundStyle(state.rightTab == tab ? t.text : t.muted)
                        .frame(maxWidth: .infinity)
                        .frame(height: 22)
                        .background(state.rightTab == tab ? t.border : Color.clear)
                        .cornerRadius(5)
                        .buttonStyle(.plain)
                }
            }
            .padding(6)

            if state.rightTab == .details {
                HStack(spacing: 6) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 11))
                        .foregroundStyle(t.muted)
                    TextField("Search for field...", text: $fieldSearch)
                        .textFieldStyle(.plain)
                        .font(.system(size: 11.5))
                        .foregroundStyle(t.text)
                }
                .padding(.horizontal, 8)
                .frame(height: 24)
                .background(t.canvas)
                .overlay(RoundedRectangle(cornerRadius: 5).stroke(t.border, lineWidth: 1))
                .cornerRadius(5)
                .padding(.horizontal, 8)
                .padding(.bottom, 8)
            }

            ScrollView {
                if state.rightTab == .details {
                    detailsInspectorBody
                } else {
                    assistantInspectorBody
                }
            }
        }
        .frame(width: 220)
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
        VStack(alignment: .leading, spacing: 10) {
            Text("QryBase Assistant (BYOK)")
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(t.text)

            Picker("Provider", selection: $state.aiProvider) {
                ForEach(AiProviderChoice.allCases, id: \.self) { p in
                    Text(p.rawValue).tag(p)
                }
            }
            .labelsHidden()

            HStack {
                Text("Privacy:")
                    .font(.system(size: 10.5))
                    .foregroundStyle(t.muted)
                Picker("Privacy", selection: $state.aiPrivacy) {
                    ForEach(AiPrivacyChoice.allCases, id: \.self) { p in
                        Text(p.rawValue).tag(p)
                    }
                }
                .labelsHidden()
            }

            if state.aiPrivacy == .ask {
                Toggle("Allow schema metadata for this session", isOn: $state.aiSessionApproved)
                    .toggleStyle(.checkbox)
                    .font(.system(size: 11))
                    .foregroundStyle(t.muted)
            }

            TextField("Ask for SQL (e.g. count users by role)", text: $state.aiPrompt, axis: .vertical)
                .textFieldStyle(.plain)
                .font(.system(size: 11.5))
                .padding(6)
                .frame(minHeight: 54, alignment: .topLeading)
                .background(t.canvas)
                .overlay(RoundedRectangle(cornerRadius: 5).stroke(t.border, lineWidth: 1))
                .cornerRadius(5)

            Button("Generate SQL") {
                state.generateAssistantResponse()
            }
            .buttonStyle(NeutralOutlineButtonStyle(theme: t))
            .disabled(state.aiPrompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)

            if !state.aiResponse.isEmpty {
                Text(state.aiResponse)
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(t.text)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(8)
                    .background(t.canvas)
                    .overlay(RoundedRectangle(cornerRadius: 5).stroke(t.border, lineWidth: 1))
                    .cornerRadius(5)

                if state.aiResponseIsSQL {
                    Button("Open in SQL Editor") {
                        state.openSqlTab(withSQL: state.aiResponse)
                    }
                    .buttonStyle(NeutralOutlineButtonStyle(theme: t))
                }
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
