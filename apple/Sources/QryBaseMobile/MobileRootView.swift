import QryBaseKit
import SwiftUI

/// Universal iOS & iPadOS 18+ SwiftUI shell sharing 100% of `QryBaseKit` and `qrybase-core`
/// (`PRD.md` §4 & `DESIGN_SYSTEM.md` §2.4).
public struct MobileRootView: View {
    @StateObject private var state = QryBaseAppState()

    public init() {}

    public var body: some View {
        NavigationSplitView {
            List(state.connections) { conn in
                Button {
                    state.openConnection(conn)
                } label: {
                    HStack(spacing: 12) {
                        RoundedRectangle(cornerRadius: 2)
                            .fill(conn.environment.accent)
                            .frame(width: 4, height: 34)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(conn.name)
                                .font(.system(size: 14, weight: .semibold))
                                .foregroundStyle(QryBasePalette.darkText)
                            Text(conn.subtitle)
                                .font(.system(size: 11, design: .monospaced))
                                .foregroundStyle(QryBasePalette.darkMuted)
                        }
                    }
                }
                .listRowBackground(QryBasePalette.darkPanel)
            }
            .navigationTitle("QryBase")
        } detail: {
            if let tbl = state.activeTable {
                VStack(spacing: 0) {
                    Text("\(state.activeConnection?.environment.label ?? "LOCAL") · \(tbl)")
                        .font(.system(size: 12, weight: .semibold, design: .monospaced))
                        .foregroundStyle(.white)
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 8)
                        .background(state.activeConnection?.environment.bannerBackground ?? QryBasePalette.brandEmerald)

                    List(Array(state.currentRows.enumerated()), id: \.offset) { idx, row in
                        VStack(alignment: .leading, spacing: 4) {
                            Text("Row #\(idx + 1)")
                                .font(.system(size: 11, weight: .semibold, design: .monospaced))
                                .foregroundStyle(QryBasePalette.darkMuted)
                            ForEach(Array(state.currentColumns.enumerated()), id: \.offset) { cIdx, col in
                                HStack {
                                    Text(col.name)
                                        .font(.system(size: 11.5, design: .monospaced))
                                        .foregroundStyle(QryBasePalette.darkMuted)
                                    Spacer()
                                    Text(cIdx < row.count ? row[cIdx].text : "NULL")
                                        .font(.system(size: 12, design: .monospaced))
                                        .foregroundStyle(QryBasePalette.darkText)
                                }
                            }
                        }
                        .listRowBackground(QryBasePalette.darkCanvas)
                    }
                }
                .background(QryBasePalette.darkCanvas)
            } else {
                Text("Select a database connection")
                    .foregroundStyle(QryBasePalette.darkMuted)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(QryBasePalette.darkCanvas)
            }
        }
        .preferredColorScheme(.dark)
    }
}
