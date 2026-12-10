import QryBaseKit
import SwiftUI

/// Compact 2-column Welcome / Connection Manager matching `brand/mockups/ui-welcome-connection-manager.jpg`.
struct WelcomeView: View {
    @ObservedObject var state: QryBaseAppState
    @State private var searchText: String = ""

    private var filtered: [SavedConnectionItem] {
        guard !searchText.trimmingCharacters(in: .whitespaces).isEmpty else {
            return state.connections
        }
        return state.connections.filter {
            $0.name.localizedCaseInsensitiveContains(searchText)
                || $0.subtitle.localizedCaseInsensitiveContains(searchText)
        }
    }

    var body: some View {
        HStack(spacing: 0) {
            // Left Pane (~36%, pure neutral #1E1E1E)
            VStack(spacing: 12) {
                Spacer(minLength: 24)

                // Concept B Isometric Stacked Q glyph emblem
                ZStack {
                    RoundedRectangle(cornerRadius: 18, style: .continuous)
                        .fill(Color(hex: 0x1A1A1A))
                        .overlay(
                            RoundedRectangle(cornerRadius: 18, style: .continuous)
                                .stroke(Color(hex: 0x6E6E6E), lineWidth: 1.5)
                        )
                        .frame(width: 72, height: 72)
                    Image(systemName: "square.3.layers.3d")
                        .font(.system(size: 32, weight: .semibold))
                        .foregroundStyle(QryBasePalette.brandEmerald)
                }

                Text("QryBase")
                    .font(.system(size: 22, weight: .bold))
                    .foregroundStyle(QryBasePalette.darkText)

                Text("Version \(QryBaseCore.coreVersion()) · by PixelHaven")
                    .font(.system(size: 11))
                    .foregroundStyle(QryBasePalette.darkMuted)

                Text(state.isSelfHosted ? "Self-Hosted (\(state.cloudOrigin))" : "QryBase Cloud (api.qrybase.dev)")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(QryBasePalette.brandEmerald)
                    .lineLimit(1)

                HStack(spacing: 8) {
                    Button("Account") { state.showSelfHostModal = true }
                        .buttonStyle(NeutralOutlineButtonStyle())
                    Button("Self-Host") { state.showSelfHostModal = true }
                        .buttonStyle(NeutralOutlineButtonStyle())
                }

                Text("Open Source · Apache-2.0")
                    .font(.system(size: 10.5))
                    .foregroundStyle(QryBasePalette.brandEmerald.opacity(0.85))

                Spacer()

                VStack(spacing: 8) {
                    Button {
                        state.statusMessage = "Backup flow ready"
                    } label: {
                        Label("Backup Database", systemImage: "externaldrive.badge.plus")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(NeutralOutlineButtonStyle())

                    Button {
                        state.statusMessage = "Restore flow ready"
                    } label: {
                        Label("Restore Database", systemImage: "clock.arrow.circlepath")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(NeutralOutlineButtonStyle())

                    Button {
                        state.showCreateConnectionModal = true
                    } label: {
                        Label("Create Connection", systemImage: "powerplug")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(NeutralOutlineButtonStyle())
                }
            }
            .padding(20)
            .frame(width: 248)
            .frame(maxHeight: .infinity)
            .background(QryBasePalette.darkCanvas)

            Rectangle()
                .fill(QryBasePalette.darkBorder)
                .frame(width: 1)

            // Right Pane (~64%, pure neutral #1A1A1A)
            VStack(spacing: 0) {
                HStack(spacing: 8) {
                    Button {
                        state.showCreateConnectionModal = true
                    } label: {
                        Image(systemName: "plus")
                            .frame(width: 26, height: 26)
                    }
                    .buttonStyle(NeutralOutlineButtonStyle())

                    HStack(spacing: 6) {
                        Image(systemName: "magnifyingglass")
                            .foregroundStyle(QryBasePalette.darkMuted)
                            .font(.system(size: 12))
                        TextField("Search for connection...", text: $searchText)
                            .textFieldStyle(.plain)
                            .font(.system(size: 12))
                            .foregroundStyle(QryBasePalette.darkText)
                    }
                    .padding(.horizontal, 10)
                    .frame(height: 28)
                    .background(QryBasePalette.darkPanel)
                    .overlay(
                        RoundedRectangle(cornerRadius: 6)
                            .stroke(QryBasePalette.darkBorder, lineWidth: 1)
                    )
                    .cornerRadius(6)
                }
                .padding(12)

                Divider().overlay(QryBasePalette.darkBorder)

                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 14) {
                        ForEach(ConnectionEnvironment.allCases, id: \.self) { env in
                            let group = filtered.filter { $0.environment == env }
                            if !group.isEmpty {
                                VStack(alignment: .leading, spacing: 4) {
                                    HStack(spacing: 6) {
                                        Image(systemName: "chevron.down")
                                            .font(.system(size: 9, weight: .semibold))
                                            .foregroundStyle(QryBasePalette.darkMuted)
                                        Circle()
                                            .fill(env.accent)
                                            .frame(width: 7, height: 7)
                                        Text(env.label)
                                            .font(.system(size: 10.5, weight: .semibold))
                                            .foregroundStyle(QryBasePalette.darkMuted)
                                    }
                                    .padding(.horizontal, 12)

                                    ForEach(group) { conn in
                                        ConnectionRowView(conn: conn) {
                                            state.openConnection(conn)
                                        }
                                    }
                                }
                            }
                        }
                    }
                    .padding(.vertical, 10)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(QryBasePalette.darkWelcomeRight)
        }
        .frame(minWidth: 680, minHeight: 480)
    }
}

private struct ConnectionRowView: View {
    let conn: SavedConnectionItem
    let onOpen: () -> Void
    @State private var isHovered = false

    var body: some View {
        Button(action: onOpen) {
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
                            .foregroundStyle(QryBasePalette.darkText)
                        Text("(\(conn.environment.rawValue))")
                            .font(.system(size: 11.5))
                            .foregroundStyle(conn.environment.accent)
                    }
                    Text(conn.subtitle)
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(QryBasePalette.darkMuted)
                }
                Spacer()
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 7)
            .background(isHovered ? QryBasePalette.darkHover : Color.clear)
        }
        .buttonStyle(.plain)
        .onHover { isHovered = $0 }
    }
}

struct NeutralOutlineButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: 12, weight: .medium))
            .foregroundStyle(QryBasePalette.darkText)
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
            .background(configuration.isPressed ? QryBasePalette.darkHover : QryBasePalette.darkPanel)
            .overlay(
                RoundedRectangle(cornerRadius: 6)
                    .stroke(QryBasePalette.darkBorder, lineWidth: 1)
            )
            .cornerRadius(6)
    }
}
