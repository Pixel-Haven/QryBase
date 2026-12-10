import QryBaseKit
import SwiftUI

/// Exact 5-Zone TablePlus Workspace (`docs/DESIGN_SYSTEM.md` §2.2 & §2.3).
/// Pure neutral charcoal (`#191919`–`#232323`) with dynamic environment chrome.
struct WorkspaceView: View {
    @ObservedObject var state: QryBaseAppState
    @State private var itemSearch: String = ""
    @State private var fieldSearch: String = ""
    @State private var editingCell: StagedCellKey?
    @State private var editDraft: String = ""

    private var env: ConnectionEnvironment {
        state.activeConnection?.environment ?? .local
    }

    private var activeTab: WorkspaceTab? {
        state.tabs.first(where: { $0.id == state.activeTabID }) ?? state.tabs.first
    }

    var body: some View {
        VStack(spacing: 0) {
            // ZONE 1: Top Single-Row Toolbar (40px, #1D1D1D, full-width env banner)
            topToolbar

            Rectangle().fill(QryBasePalette.darkBorder).frame(height: 1)

            HStack(spacing: 0) {
                // ZONE 2: Far-Left Slim Vertical DB Rail (46px, #191919)
                databaseRail

                Rectangle().fill(QryBasePalette.darkBorder).frame(width: 1)

                // ZONE 3: Left Object Sidebar (215px, #222222, Items | Queries | History)
                if state.showLeftSidebar {
                    leftSidebar
                    Rectangle().fill(QryBasePalette.darkBorder).frame(width: 1)
                }

                // ZONE 4: Center Canvas (#1E1E1E)
                centerCanvas

                // ZONE 5: Right Inspector Sidebar (205px, #222222, Details | Assistant)
                if state.showRightInspector {
                    Rectangle().fill(QryBasePalette.darkBorder).frame(width: 1)
                    rightInspector
                }
            }
        }
        .background(QryBasePalette.darkCanvas)
        .frame(minWidth: 1120, minHeight: 680)
    }

    // MARK: - Zone 1: Top Toolbar
    private var topToolbar: some View {
        HStack(spacing: 10) {
            // Traffic-light breathing space on hiddenTitleBar
            Spacer().frame(width: 66)

            // Cluster 1: Sidebar & Safe Mode
            toolbarIcon("sidebar.left") { state.showLeftSidebar.toggle() }
            toolbarIcon("shield.lefthalf.filled") { state.openCommitPreview() }

            // Cluster 2: Staged Actions (Discard / Preview SQL / Commit)
            toolbarIcon("xmark.circle", disabled: state.pendingCount == 0) {
                state.discardStagedChanges()
            }
            toolbarIcon("eye", disabled: state.pendingCount == 0) {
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
                .foregroundStyle(state.pendingCount > 0 ? env.accent : QryBasePalette.darkMuted)
                .padding(.horizontal, 6)
                .frame(height: 24)
            }
            .buttonStyle(.plain)
            .disabled(state.pendingCount == 0)

            // Cluster 3: Connection / Open DB / New SQL
            toolbarIcon("powerplug") { state.closeActiveSession() }
            toolbarIcon("cylinder.split.1x2") { state.showOpenDatabaseModal = true }
            Button("SQL") { state.openSqlTab() }
                .font(.system(size: 10.5, weight: .bold, design: .monospaced))
                .foregroundStyle(QryBasePalette.darkText)
                .padding(.horizontal, 7)
                .frame(height: 22)
                .background(QryBasePalette.darkHover)
                .overlay(RoundedRectangle(cornerRadius: 4).stroke(QryBasePalette.darkBorder, lineWidth: 1))
                .cornerRadius(4)
                .buttonStyle(.plain)

            // Center Wide Solid Environment Banner
            HStack {
                Spacer(minLength: 4)
                Text("\(env.label) | \(state.activeConnection?.engineBadge ?? "DB") : TLSv1.3 : \(state.activeConnection?.name ?? "QryBase") : \(state.activeDatabase) : \(activeTab?.title ?? "")")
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
            toolbarIcon("arrow.clockwise") {
                if let t = state.activeTable { state.loadTableData(t) }
            }
            toolbarIcon("command") { state.showOpenAnythingModal = true }
            toolbarIcon("sidebar.right") { state.showRightInspector.toggle() }
        }
        .padding(.horizontal, 10)
        .frame(height: 40)
        .background(QryBasePalette.darkToolbar)
    }

    private func toolbarIcon(_ systemName: String, disabled: Bool = false, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: systemName)
                .font(.system(size: 13))
                .foregroundStyle(disabled ? QryBasePalette.darkNull : QryBasePalette.darkText.opacity(0.85))
                .frame(width: 24, height: 24)
        }
        .buttonStyle(.plain)
        .disabled(disabled)
    }

    // MARK: - Zone 2: Vertical DB Rail
    private var databaseRail: some View {
        VStack(spacing: 14) {
            ForEach(state.databases, id: \.self) { db in
                Button {
                    state.activeDatabase = db
                } label: {
                    VStack(spacing: 3) {
                        Image(systemName: "cylinder.fill")
                            .font(.system(size: 18))
                            .foregroundStyle(db == state.activeDatabase ? env.accent : env.accent.opacity(0.45))
                        Text(db)
                            .font(.system(size: 9))
                            .foregroundStyle(db == state.activeDatabase ? QryBasePalette.darkText : QryBasePalette.darkMuted)
                            .lineLimit(1)
                    }
                    .frame(width: 40, height: 42)
                    .background(db == state.activeDatabase ? QryBasePalette.darkHover : Color.clear)
                    .cornerRadius(6)
                }
                .buttonStyle(.plain)
            }
            Spacer()
            Button {
                state.showSelfHostModal = true
            } label: {
                Image(systemName: "line.3.horizontal.decrease")
                    .font(.system(size: 12))
                    .foregroundStyle(QryBasePalette.darkMuted)
            }
            .buttonStyle(.plain)
            .padding(.bottom, 10)
        }
        .padding(.top, 10)
        .frame(width: 46)
        .frame(maxHeight: .infinity)
        .background(QryBasePalette.darkRail)
    }

    // MARK: - Zone 3: Left Sidebar (Items | Queries | History)
    private var leftSidebar: some View {
        VStack(spacing: 0) {
            // Segmented Header
            HStack(spacing: 2) {
                ForEach(LeftSidebarTab.allCases, id: \.self) { tab in
                    Button(tab.rawValue) { state.leftTab = tab }
                        .font(.system(size: 11.5, weight: state.leftTab == tab ? .semibold : .regular))
                        .foregroundStyle(state.leftTab == tab ? QryBasePalette.darkText : QryBasePalette.darkMuted)
                        .frame(maxWidth: .infinity)
                        .frame(height: 22)
                        .background(state.leftTab == tab ? QryBasePalette.darkBorder : Color.clear)
                        .cornerRadius(5)
                        .buttonStyle(.plain)
                }
            }
            .padding(6)

            // Search input
            HStack(spacing: 6) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 11))
                    .foregroundStyle(QryBasePalette.darkMuted)
                TextField("Search for item...", text: $itemSearch)
                    .textFieldStyle(.plain)
                    .font(.system(size: 11.5))
                    .foregroundStyle(QryBasePalette.darkText)
            }
            .padding(.horizontal, 8)
            .frame(height: 24)
            .background(QryBasePalette.darkCanvas)
            .overlay(RoundedRectangle(cornerRadius: 5).stroke(QryBasePalette.darkBorder, lineWidth: 1))
            .cornerRadius(5)
            .padding(.horizontal, 8)
            .padding(.bottom, 8)

            // Sidebar body
            ScrollView {
                switch state.leftTab {
                case .items:
                    itemsTree
                case .queries:
                    VStack(alignment: .leading, spacing: 6) {
                        Button {
                            state.openSqlTab()
                        } label: {
                            Label("Revenue by Customer", systemImage: "doc.text")
                                .font(.system(size: 12))
                                .foregroundStyle(QryBasePalette.darkText)
                                .padding(.horizontal, 10)
                        }
                        .buttonStyle(.plain)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                case .history:
                    VStack(alignment: .leading, spacing: 6) {
                        ForEach(Array(state.queryHistory.enumerated()), id: \.offset) { _, sql in
                            Button {
                                state.sqlText = sql
                                state.openSqlTab()
                            } label: {
                                Text(sql)
                                    .font(.system(size: 11, design: .monospaced))
                                    .foregroundStyle(QryBasePalette.darkText)
                                    .lineLimit(2)
                                    .padding(.horizontal, 10)
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
            }

            Divider().overlay(QryBasePalette.darkBorder)

            // Bottom + footer
            HStack {
                Button {
                    state.openSqlTab()
                } label: {
                    Image(systemName: "plus")
                        .font(.system(size: 12))
                        .foregroundStyle(QryBasePalette.darkMuted)
                }
                .buttonStyle(.plain)
                Spacer()
            }
            .padding(.horizontal, 10)
            .frame(height: 28)
        }
        .frame(width: 215)
        .background(QryBasePalette.darkPanel)
    }

    private var itemsTree: some View {
        let tables = (state.schema?.tables ?? []).filter {
            itemSearch.isEmpty || $0.name.localizedCaseInsensitiveContains(itemSearch)
        }
        return LazyVStack(alignment: .leading, spacing: 2) {
            Text("⌄ Tables")
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(QryBasePalette.darkMuted)
                .padding(.horizontal, 10)
                .padding(.vertical, 4)

            ForEach(tables) { tbl in
                let isSelected = state.activeTable == tbl.name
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
                            .foregroundStyle(isSelected ? .white : QryBasePalette.darkMuted)
                            .frame(width: 14)
                    }
                    .buttonStyle(.plain)

                    Image(systemName: "tablecells")
                        .font(.system(size: 11))
                        .foregroundStyle(isSelected ? .white : Color(hex: 0x60A5FA))

                    Text(tbl.name)
                        .font(.system(size: 12, weight: isSelected ? .semibold : .regular))
                        .foregroundStyle(isSelected ? .white : QryBasePalette.darkText)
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
                    state.openTableTab(tbl.name)
                }

                // Signature TablePlus Inline Expandable Columns + Golden PK Key + Right-Aligned Types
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
                                .foregroundStyle(QryBasePalette.darkText.opacity(0.9))
                                .lineLimit(1)
                            Spacer()
                            Text(col.data_type)
                                .font(.system(size: 10.5, design: .monospaced))
                                .foregroundStyle(QryBasePalette.darkMuted)
                                .lineLimit(1)
                        }
                        .padding(.leading, 26)
                        .padding(.trailing, 10)
                        .frame(height: 20)
                    }
                }
            }
        }
    }

    // MARK: - Zone 4: Center Canvas
    private var centerCanvas: some View {
        VStack(spacing: 0) {
            // Tab Bar (30px)
            HStack(spacing: 6) {
                ForEach(state.tabs) { tab in
                    let active = tab.id == activeTab?.id
                    HStack(spacing: 6) {
                        Text(tab.title)
                            .font(.system(size: 11.5, weight: active ? .medium : .regular))
                            .foregroundStyle(active ? QryBasePalette.darkText : QryBasePalette.darkMuted)
                    }
                    .padding(.horizontal, 14)
                    .frame(height: 22)
                    .background(active ? QryBasePalette.darkBorder : QryBasePalette.darkPanel)
                    .cornerRadius(5)
                    .onTapGesture {
                        state.activeTabID = tab.id
                        if case .tableData(let tbl) = tab.kind {
                            state.openTableTab(tbl)
                        }
                    }
                }
                Spacer()
            }
            .padding(.horizontal, 10)
            .frame(height: 30)
            .background(QryBasePalette.darkToolbar)

            Rectangle().fill(QryBasePalette.darkBorder).frame(height: 1)

            if case .sqlEditor = activeTab?.kind {
                sqlEditorSplitView
            } else {
                tableWorkspaceView
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(QryBasePalette.darkCanvas)
    }

    private var tableWorkspaceView: some View {
        VStack(spacing: 0) {
            if state.showFilterBar {
                HStack(spacing: 8) {
                    TextField("Column", text: $state.filterColumn)
                        .textFieldStyle(.plain)
                        .frame(width: 120, height: 22)
                        .padding(.horizontal, 6)
                        .background(QryBasePalette.darkPanel)
                        .cornerRadius(4)
                    Text("CONTAINS")
                        .font(.system(size: 10.5, weight: .semibold, design: .monospaced))
                        .foregroundStyle(QryBasePalette.darkMuted)
                    TextField("Value...", text: $state.filterValue)
                        .textFieldStyle(.plain)
                        .frame(width: 180, height: 22)
                        .padding(.horizontal, 6)
                        .background(QryBasePalette.darkPanel)
                        .cornerRadius(4)
                    Button("Apply") {
                        if let t = state.activeTable { state.loadTableData(t) }
                    }
                    .buttonStyle(NeutralOutlineButtonStyle())
                    Spacer()
                }
                .padding(.horizontal, 10)
                .frame(height: 32)
                .background(QryBasePalette.darkToolbar)
                Rectangle().fill(QryBasePalette.darkBorder).frame(height: 1)
            }

            switch state.bottomMode {
            case .data:
                denseZebraGrid
            case .structure:
                structureGrid
            case .index:
                indexGrid
            }

            Rectangle().fill(QryBasePalette.darkBorder).frame(height: 1)

            // Exact Bottom Footer Bar (32px, #191919): [ Data ] Structure  Index  + Row | rows | Filters Columns < >
            HStack(spacing: 6) {
                ForEach(BottomTableMode.allCases, id: \.self) { mode in
                    let active = state.bottomMode == mode
                    Button(mode.rawValue) { state.bottomMode = mode }
                        .font(.system(size: 11.5, weight: active ? .semibold : .regular))
                        .foregroundStyle(active ? .white : QryBasePalette.darkMuted)
                        .padding(.horizontal, 10)
                        .frame(height: 22)
                        .background(active ? env.accent : Color.clear)
                        .cornerRadius(5)
                        .buttonStyle(.plain)
                }

                Button("+ Row") {
                    state.statusMessage = "Use SQL Editor or inline edit to insert/modify rows"
                }
                .buttonStyle(NeutralOutlineButtonStyle())

                Spacer()

                Text(
                    state.pendingCount > 0
                        ? "\(state.pendingCount) pending changes · ⌘S to commit"
                        : "1–\(state.currentRows.count) of \(state.currentRows.count) rows"
                )
                .font(.system(size: 11, design: .monospaced).monospacedDigit())
                .foregroundStyle(state.pendingCount > 0 ? env.accent : QryBasePalette.darkMuted)

                Spacer()

                Button {
                    state.showFilterBar.toggle()
                } label: {
                    Label("Filters", systemImage: "magnifyingglass")
                }
                .buttonStyle(NeutralOutlineButtonStyle())
            }
            .padding(.horizontal, 10)
            .frame(height: 32)
            .background(QryBasePalette.darkRail)
        }
    }

    private var denseZebraGrid: some View {
        ScrollView([.horizontal, .vertical]) {
            LazyVStack(alignment: .leading, spacing: 0) {
                // Header row
                HStack(spacing: 0) {
                    Text("#")
                        .font(.system(size: 11, weight: .semibold, design: .monospaced))
                        .foregroundStyle(QryBasePalette.darkMuted)
                        .frame(width: 38, height: 24)
                    Rectangle().fill(QryBasePalette.darkBorder).frame(width: 1, height: 24)
                    ForEach(state.currentColumns) { col in
                        Text(col.name)
                            .font(.system(size: 11.5, weight: .semibold, design: .monospaced))
                            .foregroundStyle(QryBasePalette.darkText)
                            .frame(width: 156, height: 24, alignment: .leading)
                            .padding(.horizontal, 8)
                        Rectangle().fill(QryBasePalette.darkBorder).frame(width: 1, height: 24)
                    }
                }
                .background(QryBasePalette.darkToolbar)
                Rectangle().fill(QryBasePalette.darkBorder).frame(height: 1)

                // Ultra-dense 24px zebra rows
                ForEach(Array(state.currentRows.enumerated()), id: \.offset) { rowIdx, row in
                    let isSelected = state.selectedRowIndex == rowIdx
                    let rowBg = isSelected
                        ? QryBasePalette.darkHover
                        : (rowIdx.isMultiple(of: 2) ? QryBasePalette.darkCanvas : QryBasePalette.darkZebra)

                    HStack(spacing: 0) {
                        Text("\(rowIdx + 1)")
                            .font(.system(size: 11, design: .monospaced).monospacedDigit())
                            .foregroundStyle(QryBasePalette.darkMuted)
                            .frame(width: 38, height: 24)
                        Rectangle().fill(QryBasePalette.darkBorder).frame(width: 1, height: 24)

                        ForEach(Array(row.enumerated()), id: \.offset) { colIdx, cell in
                            let colName = colIdx < state.currentColumns.count ? state.currentColumns[colIdx].name : ""
                            let key = StagedCellKey(rowIndex: rowIdx, colName: colName)
                            let stagedVal = state.stagedCells[key]
                            let cellBg = stagedVal != nil ? QryBasePalette.diffEditBg : Color.clear

                            Group {
                                if editingCell == key {
                                    TextField("", text: $editDraft, onCommit: {
                                        state.stageCellEdit(rowIndex: rowIdx, colIndex: colIdx, newValue: editDraft)
                                        editingCell = nil
                                    })
                                    .textFieldStyle(.plain)
                                    .font(.system(size: 12, design: .monospaced))
                                    .foregroundStyle(QryBasePalette.darkText)
                                } else {
                                    Text(stagedVal ?? cell.text)
                                        .font(.system(size: 12, design: .monospaced).monospacedDigit())
                                        .foregroundStyle(
                                            (stagedVal == nil && cell.null)
                                                ? QryBasePalette.darkNull
                                                : QryBasePalette.darkText
                                        )
                                        .lineLimit(1)
                                }
                            }
                            .frame(width: 156, height: 24, alignment: .leading)
                            .padding(.horizontal, 8)
                            .background(cellBg)
                            .contentShape(Rectangle())
                            .onTapGesture(count: 2) {
                                editDraft = stagedVal ?? cell.text
                                editingCell = key
                            }
                            .onTapGesture(count: 1) {
                                state.selectedRowIndex = rowIdx
                            }

                            Rectangle().fill(QryBasePalette.darkBorder).frame(width: 1, height: 24)
                        }
                    }
                    .background(rowBg)
                }
            }
        }
    }

    private var structureGrid: some View {
        let cols = state.schema?.tables.first(where: { $0.name == state.activeTable })?.columns ?? []
        return List(cols) { col in
            HStack {
                Text(col.name).font(.system(size: 12, design: .monospaced)).frame(width: 160, alignment: .leading)
                Text(col.data_type).font(.system(size: 12, design: .monospaced)).foregroundStyle(QryBasePalette.darkMuted).frame(width: 140, alignment: .leading)
                Text(col.nullable ? "NULL" : "NOT NULL").font(.system(size: 11, design: .monospaced)).frame(width: 90, alignment: .leading)
                Text(col.is_primary_key ? "PK" : "").font(.system(size: 11, weight: .bold)).foregroundStyle(Color(hex: 0xF59E0B))
                Spacer()
            }
            .listRowBackground(QryBasePalette.darkCanvas)
        }
        .scrollContentBackground(.hidden)
    }

    private var indexGrid: some View {
        let idxs = state.schema?.tables.first(where: { $0.name == state.activeTable })?.indexes ?? []
        return List(idxs) { idx in
            HStack {
                Text(idx.name).font(.system(size: 12, design: .monospaced)).frame(width: 200, alignment: .leading)
                Text(idx.columns.joined(separator: ", ")).font(.system(size: 12, design: .monospaced))
                Spacer()
                Text(idx.is_unique ? "UNIQUE" : idx.index_type).font(.system(size: 11, design: .monospaced)).foregroundStyle(QryBasePalette.darkMuted)
            }
            .listRowBackground(QryBasePalette.darkCanvas)
        }
        .scrollContentBackground(.hidden)
    }

    // MARK: - SQL Editor Split View (DESIGN_SYSTEM.md §2.3)
    private var sqlEditorSplitView: some View {
        VStack(spacing: 0) {
            TextEditor(text: $state.sqlText)
                .font(.system(size: 12.5, design: .monospaced))
                .scrollContentBackground(.hidden)
                .background(QryBasePalette.darkCanvas)
                .foregroundStyle(QryBasePalette.darkText)
                .padding(10)
                .frame(minHeight: 190)

            // Exact TablePlus Middle Action Divider (30px, #1D1D1D)
            HStack(spacing: 8) {
                Text(state.statusMessage.isEmpty ? "Ready" : state.statusMessage)
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(QryBasePalette.darkMuted)
                Spacer()
                Button("Beautify ⌘I") { state.beautifyCurrentSQL() }
                    .buttonStyle(NeutralOutlineButtonStyle())
                Button("Run Current ⌘↩") { state.runCurrentSQL() }
                    .buttonStyle(NeutralOutlineButtonStyle())
            }
            .padding(.horizontal, 10)
            .frame(height: 32)
            .background(QryBasePalette.darkToolbar)
            .overlay(Rectangle().fill(QryBasePalette.darkBorder).frame(height: 1), alignment: .top)
            .overlay(Rectangle().fill(QryBasePalette.darkBorder).frame(height: 1), alignment: .bottom)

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
                        .foregroundStyle(state.rightTab == tab ? QryBasePalette.darkText : QryBasePalette.darkMuted)
                        .frame(maxWidth: .infinity)
                        .frame(height: 22)
                        .background(state.rightTab == tab ? QryBasePalette.darkBorder : Color.clear)
                        .cornerRadius(5)
                        .buttonStyle(.plain)
                }
            }
            .padding(6)

            HStack(spacing: 6) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 11))
                    .foregroundStyle(QryBasePalette.darkMuted)
                TextField("Search for field...", text: $fieldSearch)
                    .textFieldStyle(.plain)
                    .font(.system(size: 11.5))
                    .foregroundStyle(QryBasePalette.darkText)
            }
            .padding(.horizontal, 8)
            .frame(height: 24)
            .background(QryBasePalette.darkCanvas)
            .overlay(RoundedRectangle(cornerRadius: 5).stroke(QryBasePalette.darkBorder, lineWidth: 1))
            .cornerRadius(5)
            .padding(.horizontal, 8)
            .padding(.bottom, 8)

            ScrollView {
                if state.rightTab == .details {
                    detailsInspectorBody
                } else {
                    assistantInspectorBody
                }
            }
        }
        .frame(width: 210)
        .background(QryBasePalette.darkPanel)
    }

    private var detailsInspectorBody: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let rowIdx = state.selectedRowIndex, rowIdx < state.currentRows.count {
                ForEach(Array(state.currentColumns.enumerated()), id: \.offset) { colIdx, col in
                    if fieldSearch.isEmpty || col.name.localizedCaseInsensitiveContains(fieldSearch) {
                        inspectorField(
                            label: col.name,
                            value: colIdx < state.currentRows[rowIdx].count ? state.currentRows[rowIdx][colIdx].text : "NULL"
                        )
                    }
                }
            } else if let tbl = state.schema?.tables.first(where: { $0.name == state.activeTable }), let st = tbl.stats {
                inspectorField(label: "data_size", value: ByteCountFormatter.string(fromByteCount: Int64(st.data_size_bytes), countStyle: .file))
                inspectorField(label: "index_size", value: ByteCountFormatter.string(fromByteCount: Int64(st.index_size_bytes), countStyle: .file))
                inspectorField(label: "total_size", value: ByteCountFormatter.string(fromByteCount: Int64(st.total_size_bytes), countStyle: .file))
                inspectorField(label: "comment", value: st.comment ?? "EMPTY", muted: st.comment == nil)
            } else {
                Text("No row selected")
                    .font(.system(size: 12))
                    .foregroundStyle(QryBasePalette.darkMuted)
                    .frame(maxWidth: .infinity, alignment: .center)
                    .padding(.top, 40)
            }
        }
        .padding(.horizontal, 10)
    }

    private func inspectorField(label: String, value: String, muted: Bool = false) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(label)
                .font(.system(size: 11, design: .monospaced))
                .foregroundStyle(QryBasePalette.darkMuted)
            Text(value)
                .font(.system(size: 12, design: .monospaced))
                .foregroundStyle(muted ? QryBasePalette.darkNull : QryBasePalette.darkText)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(6)
                .background(QryBasePalette.darkCanvas)
                .overlay(RoundedRectangle(cornerRadius: 4).stroke(QryBasePalette.darkBorder, lineWidth: 1))
                .cornerRadius(4)
        }
    }

    private var assistantInspectorBody: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("QryBase Assistant (BYOK)")
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(QryBasePalette.darkText)
            Text("Schema-only context · Zero row data sent without explicit consent.")
                .font(.system(size: 11))
                .foregroundStyle(QryBasePalette.darkMuted)
            Button("Insert Sample Revenue SQL") {
                state.openSqlTab()
            }
            .buttonStyle(NeutralOutlineButtonStyle())
        }
        .padding(10)
    }
}
